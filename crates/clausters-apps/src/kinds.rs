//! **The kinds of file each application opens and writes**, as its file
//! requests offer them ([`crate::forms::FileType`]).
//!
//! They are here, under every application, because a component every
//! window is composed of names them too: the File menu's Open Recent asks
//! the host for the files of the kinds its Open opens
//! ([`crate::chrome`]). The applications' dialogs offer them under their
//! own names.

use crate::forms::FileType;
use clausters_core::dsp::dither::Dither;
use serde::{Deserialize, Serialize};

/// A WAV file: what a take is written as.
pub const WAV: FileType = FileType::new("WAV", &["wav", "wave"]);
/// A Sony Wave64 file, which holds more than 4 GB.
pub const W64: FileType = FileType::new("Wave64", &["w64"]);
/// An RF64 file, a WAV that holds more than 4 GB.
pub const RF64: FileType = FileType::new("RF64", &["rf64"]);

/// **The kinds of file an audio editor opens**: what a `SoundFile` reads
/// -- WAV and its two containers for files past 4 GB, W64 (Sony Wave64)
/// and RF64, which a take is read from in place as a WAV is; FLAC, Ogg
/// Vorbis, MP3, MP4/AAC (and ALAC in it), AIFF and CAF, which are decoded.
pub const AUDIO: &[FileType] = &[
    WAV,
    W64,
    RF64,
    FileType::new("FLAC", &["flac"]),
    FileType::new("Ogg Vorbis", &["ogg", "oga"]),
    FileType::new("MP3", &["mp3"]),
    FileType::new("MP4 audio", &["m4a", "mp4", "aac"]),
    FileType::new("AIFF", &["aif", "aiff", "aifc"]),
    FileType::new("CAF", &["caf"]),
];

/// **The kinds of file sound is written in**: a take saved, a render to files.
pub const AUDIO_WRITES: &[FileType] = &[WAV, W64, RF64];
/// What a field of the kind of file shows, in the order of [`AUDIO_WRITES`].
pub const CONTAINER_NAMES: [&str; 3] = [WAV.name, W64.name, RF64.name];

/// The extension of the kind of sound file a field shows as `word`, a WAV's
/// for any other.
#[must_use]
pub fn container_of(word: &str) -> &'static str {
    let held = AUDIO_WRITES.iter().find(|kind| kind.name == word);
    held.unwrap_or(&WAV).extensions[0]
}

/// **A multitrack's file**: its own, JSON in the envelope every
/// application's file is, under an extension of its own so a dialog, Open
/// Recent and the desktop tell it from any other JSON.
pub const MULTITRACK: FileType = FileType::new("Multitrack", &["clmt"]);

/// **The kind of file a multitrack opens and saves.**
pub const MULTITRACKS: &[FileType] = &[MULTITRACK];

/// **A track template**: a track with nothing placed on it and the buses
/// it names, JSON under an extension of its own
/// (`clausters_document::multitrack::templates`).
pub const TRACK_TEMPLATE: FileType = FileType::new("Track template", &["cltrack"]);
/// The kinds a track template is saved and opened as.
pub const TRACK_TEMPLATES: &[FileType] = &[TRACK_TEMPLATE];

/// A sequence for the server in its own file: what one is written as, since
/// no file of the field says its defs and their keys. JSON in the envelope,
/// under an extension of its own, as a multitrack's.
pub const EVENTS: FileType = FileType::new("Sequence of events", &["clseq"]);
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

/// A Plaine & Easie incipit, read as a score.
pub const PAE: FileType = FileType::new("Plaine & Easie", &["pae"]);

/// **What a roll is saved as**, each kind named with what it keeps: the
/// sequence's own file first, then the ones a copy is written in.
pub const SEQUENCE_SAVES: &[FileType] = &[
    FileType::new("Sequence", EVENTS.extensions),
    FileType::new("MIDI file", SMF.extensions),
    FileType::new("MIDI 2.0 clip", CLIP.extensions),
    FileType::new("MEI", MEI.extensions),
];
/// The same for a roll of a MIDI file, saved as one.
pub const SMF_SAVES: &[FileType] = &[
    SEQUENCE_SAVES[1],
    SEQUENCE_SAVES[2],
    SEQUENCE_SAVES[0],
    SEQUENCE_SAVES[3],
];
/// The same for a roll of a MIDI 2.0 clip, saved as one.
pub const CLIP_SAVES: &[FileType] = &[
    SEQUENCE_SAVES[2],
    SEQUENCE_SAVES[1],
    SEQUENCE_SAVES[0],
    SEQUENCE_SAVES[3],
];

/// **The kinds of file a roll opens**: a sequence's own, a MIDI file and a
/// score.
pub const ROLLS: &[FileType] = &[SMF, CLIP, EVENTS, MEI, MUSICXML, ABC, PAE];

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

/// What a bit-depth field shows, in the order of [`FORMATS`].
pub const FORMAT_NAMES: [&str; 6] = [
    FORMATS[0].0,
    FORMATS[1].0,
    FORMATS[2].0,
    FORMATS[3].0,
    FORMATS[4].0,
    FORMATS[5].0,
];

/// The words of the depths that take a dither.
pub const DITHERED: [&str; 2] = [FORMATS[4].0, FORMATS[5].0];

/// **Whether a file is written in `format`**, a save's name of it.
#[must_use]
pub fn writes(format: &str) -> bool {
    FORMATS.iter().any(|(_, f)| *f == format)
}

/// Why `format` is none a file is written in.
#[must_use]
pub fn not_written(format: &str) -> String {
    let names: Vec<&str> = FORMATS.iter().map(|(_, f)| *f).collect();
    format!("'{format}' is not a sample format ({})", names.join(", "))
}

/// **The sample format a bit-depth field shows as `word`**, as a save names
/// it.
///
/// # Errors
/// When it is no word of [`FORMATS`].
pub fn format_of(word: &str) -> Result<&'static str, String> {
    let held = FORMATS.iter().find(|(name, _)| *name == word.trim());
    held.map(|(_, format)| *format).ok_or_else(|| {
        format!(
            "a file is written in {}, not {word:?}",
            FORMAT_NAMES.join(", ")
        )
    })
}

/// **The rate typed as `text`**, in whole hertz: a file states its rate so,
/// any of them.
///
/// # Errors
/// When it is no whole number from 1.
pub fn rate_of(text: &str) -> Result<f64, String> {
    let typed = text.trim().replace(',', ".");
    (typed.parse::<u32>().ok())
        .filter(|r| *r >= 1)
        .map(f64::from)
        .ok_or_else(|| format!("a rate is a whole number of hertz from 1, not {typed:?}"))
}

/// `rate` as one a file states, or why it is none.
pub(crate) fn whole_rate(rate: Option<f64>) -> Result<f64, String> {
    rate.filter(|r| *r >= 1.0 && *r <= f64::from(u32::MAX) && r.fract() == 0.0)
        .ok_or_else(|| "a rate is a whole number of hertz from 1".into())
}

/// **What a request says its file is written in.** What it leaves out is of
/// what is written: a take's rate and the depth it was converted to, a render's
/// rate, and 32-bit float with no dither where nothing says another.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileFormat {
    /// The sample format (`int16`, `int24`, `float`).
    pub format: Option<String>,
    /// The sample rate, in hertz.
    pub sample_rate: Option<f64>,
    /// What 16 and 8 bits are rounded with.
    pub dither: Dither,
}

impl FileFormat {
    /// `format` at the take's own rate, with no dither.
    #[must_use]
    pub fn of(format: &str) -> FileFormat {
        FileFormat {
            format: Some(format.into()),
            ..FileFormat::default()
        }
    }
}

/// **What a depth of 16 or 8 bits is rounded with**, as every form that
/// chooses a depth shows it ([`clausters_core::dsp::dither`]).
pub const DITHERS: [(&str, Dither); 3] = [
    ("None", Dither::None),
    ("Triangular", Dither::Triangular),
    ("Noise shaped", Dither::Shaped),
];
/// What a dither's field says under the pointer: it waits for these depths.
pub const DITHER_TIP: &str = "For 16 and 8 bits";
/// The words of [`DITHERS`].
pub const DITHER_WORDS: [&str; 3] = [DITHERS[0].0, DITHERS[1].0, DITHERS[2].0];

/// The dither a form's field shows as `word`, and none for any other.
#[must_use]
pub fn dither_of(word: &str) -> Dither {
    let held = DITHERS.iter().find(|(w, _)| *w == word);
    held.map_or(Dither::None, |(_, dither)| *dither)
}

/// The words a form's field shows `dither` as.
#[must_use]
pub fn dither_word(dither: Dither) -> &'static str {
    let held = DITHERS.iter().find(|(_, d)| *d == dither);
    held.map_or(DITHERS[0].0, |(word, _)| word)
}

/// The 32-bit float sample format, as a save names it.
pub const FLOAT: &str = "float";

/// **The kinds of file a score editor opens**: what it reads as text --
/// MEI, MusicXML, ABC and Plaine & Easie.
pub const SCORES: &[FileType] = &[MEI, MUSICXML, ABC, PAE];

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
/// MIDI, a multitrack and a sequence of events. Every other file is text.
#[must_use]
pub fn applications() -> Vec<FileType> {
    [AUDIO, SCORES, MIDI, MULTITRACKS, &[EVENTS]].concat()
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
    /// A text editor, as everything no application opens.
    Text,
}

/// **What opens the file at `path`**, by its extension: sound the audio
/// editor, a score the score editor (which a roll opens too), MIDI and a
/// sequence of events the roll, a multitrack's file the multitrack.
#[must_use]
pub fn opens(path: &str) -> Opens {
    let app = |name: &str| Opens::App(name.into());
    if is_of(path, AUDIO) {
        app("audio")
    } else if is_of(path, SCORES) {
        app("score")
    } else if is_of(path, MIDI) || is_of(path, &[EVENTS]) {
        app("notes")
    } else if is_of(path, MULTITRACKS) {
        app("multitrack")
    } else {
        Opens::Text
    }
}

/// **What a file written in `format` was cut by**, `peak` being the loudest
/// sample of what it holds: a depth of integers holds nothing past full
/// scale, so what is louder is written at it. `None` where nothing was.
pub fn cut_at_full_scale(peak: f64, format: &str) -> Option<String> {
    (format.starts_with("int") && peak > 1.0).then(|| {
        let over = clausters_core::analysis::statistics::db(peak);
        let depth = FORMATS.iter().find(|(_, f)| *f == format);
        format!(
            "what passed full scale (by {over:.1} dB) was cut at it, as {} holds no more",
            depth.map_or(format, |(name, _)| *name)
        )
    })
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
            ("/w/song.clmt", app("multitrack")),
            ("/w/line.clseq", app("notes")),
            ("/w/song.json", Opens::Text),
            ("/w/clausters-project.json", Opens::Text),
            ("/w/main.py", Opens::Text),
            ("/w.mid/README", Opens::Text),
        ] {
            assert_eq!(opens(path), what, "{path}");
        }
    }
}
