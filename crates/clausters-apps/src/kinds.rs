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
/// -- WAV, FLAC, Ogg Vorbis, MP3, MP4/AAC (and ALAC in it), AIFF and CAF.
pub const AUDIO: &[FileType] = &[
    WAV,
    FileType::new("FLAC", &["flac"]),
    FileType::new("Ogg Vorbis", &["ogg", "oga"]),
    FileType::new("MP3", &["mp3"]),
    FileType::new("MP4 audio", &["m4a", "mp4", "aac"]),
    FileType::new("AIFF", &["aif", "aiff", "aifc"]),
    FileType::new("CAF", &["caf"]),
];

/// **The kinds of file an audio editor writes**: a take is saved as WAV.
pub const AUDIO_WRITES: &[FileType] = &[WAV];

/// **The kind of file a multitrack opens and saves**: a session, written
/// as JSON.
pub const SESSIONS: &[FileType] = &[FileType::new("Multitrack session", &["json"])];

/// A Standard MIDI File: what MIDI 1.0, MPE and a sequence for the server
/// are written as, and a score exported for MIDI 1.0.
pub const SMF: FileType = FileType::new("MIDI file", &["mid", "midi", "smf"]);
/// A MIDI 2.0 Clip File: what MIDI 2.0 is written as, and a score
/// exported for MIDI 2.0.
pub const CLIP: FileType = FileType::new("MIDI 2.0 clip", &["midi2"]);
/// An MEI file: what a page and a score are written as.
pub const MEI: FileType = FileType::new("MEI", &["mei"]);
/// A MusicXML file, as the score editor reads it.
pub const MUSICXML: FileType = FileType::new("MusicXML", &["musicxml", "xml"]);
/// A MusicXML file as a roll reads it: the score editor's kind, with the
/// compressed extension beside.
pub const ROLL_MUSICXML: FileType = FileType::new("MusicXML", &["musicxml", "xml", "mxl"]);
/// An ABC file, read as a score.
pub const ABC: FileType = FileType::new("ABC", &["abc"]);

/// **The kinds of file a roll opens**, a MIDI file and a score.
pub const ROLLS: &[FileType] = &[SMF, CLIP, MEI, ROLL_MUSICXML, ABC];

/// **The kinds of file a score editor opens**: what it reads as text --
/// MEI, MusicXML and ABC.
pub const SCORES: &[FileType] = &[MEI, MUSICXML, ABC];
