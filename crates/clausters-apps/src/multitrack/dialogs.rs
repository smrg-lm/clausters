//! **The multitrack editor's dialogs**: the path a multitrack is saved under,
//! the multitrack to open, the files an import brings in and what it does
//! with them, and the numbers a repeat and a strip of silence ask -- forms of the shared mechanism ([`crate::forms`]), the audio
//! editor's Save as and Open for a multitrack.

use crate::forms::{self, FileRequest, Spec};

/// **One of the forms.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// The path the multitrack is written to, from now on.
    SaveAs,
    /// The multitrack file to open in this window, chosen in the host's
    /// file dialog.
    Open,
    /// The sound files File > Import > Audio file... brings in, chosen in
    /// the host's file dialog, several at once.
    ImportAudio,
    /// The MIDI files File > Import > MIDI file... brings in.
    ImportMidi,
    /// **What an import of sound files does with them**: read where they
    /// are, or copied into the multitrack's folder. Asked once the files are
    /// chosen, of a multitrack that has a folder.
    AudioOptions,
    /// **What an import of MIDI files does with them**: a track for each
    /// MIDI track or one box, and whose tempo map the multitrack's ruler
    /// follows.
    MidiOptions,
    /// **Whether to save over a file that would lose something by it**
    /// ([`crate::on_disk`]): another name, or over it all the same.
    Over,
    /// **Which to keep of a file another program changed while the window
    /// had unsaved work in it** ([`crate::on_disk::CHANGED`]): the file read
    /// again, or this window's under another name.
    Changed,
    /// **How many times the boxes held are repeated**, and whether the
    /// copies are linked.
    Repeat,
    /// **What a strip of silence takes as silent**: the threshold, the
    /// shortest silence and the pad kept at each edge of what stays.
    Strip,
}

/// The repeat's fields: how many copies, and whether they are linked.
pub const TIMES: &str = "times";
/// The repeat's field of what the copies are.
pub const COPIES: &str = "copies";
/// Copies of their own.
pub const INDEPENDENT: &str = "Independent";
/// Copies linked to the boxes they repeat.
pub const LINKED: &str = "Linked";
/// The strip's threshold, in decibels.
pub const THRESHOLD: &str = "threshold";
/// The strip's shortest silence, in milliseconds.
pub const SHORTEST: &str = "shortest";
/// The strip's pad, in milliseconds.
pub const PAD: &str = "pad";

/// The audio options' field: where the files are read from.
pub const FILES: &str = "files";
/// Read where they are, the user's file never written.
pub const REFERENCED: &str = "Read where they are";
/// Copied into the multitrack's folder, which its file then names.
pub const COPIED: &str = "Copied into the multitrack's folder";
/// The audio options' field: whether the files are placed.
pub const PLACE: &str = "place";
/// Placed on the tracks, at the mark: an import's default.
pub const ON_TRACKS: &str = "On the tracks, at the mark";
/// Only the multitrack's sources, which its list shows to place later.
pub const SOURCES_ONLY: &str = "In the sources only";
/// The MIDI options' field: how the file's tracks are placed.
pub const TRACKS: &str = "tracks";
/// Each MIDI track that holds notes on a track of its own.
pub const SPLIT: &str = "A track for each MIDI track";
/// The whole file, one box.
pub const WHOLE: &str = "One box for the whole file";
/// The MIDI options' field: whose tempo map the ruler follows.
pub const TEMPO: &str = "tempo";
/// The multitrack's tempo map, as it is.
pub const KEEP_TEMPO: &str = "The multitrack's own";
/// The file's tempo map, taken into the multitrack.
pub const FILE_TEMPO: &str = "The file's";

impl Spec for Form {
    fn prefix(self) -> &'static str {
        match self {
            Form::SaveAs => "file",
            Form::Open => "open",
            // the two choosers are one host dialog, asked what each asks
            Form::ImportAudio | Form::ImportMidi => "import",
            Form::AudioOptions => "import_audio",
            Form::MidiOptions => "import_midi",
            Form::Over => "over",
            Form::Changed => "changed",
            Form::Repeat => "repeat",
            Form::Strip => "strip_silence",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Form::SaveAs => "Save as",
            Form::Open => "Open",
            Form::ImportAudio | Form::AudioOptions => "Import audio files",
            Form::ImportMidi | Form::MidiOptions => "Import MIDI files",
            Form::Over => crate::closing::OVER.title,
            Form::Changed => crate::on_disk::CHANGED.title,
            Form::Repeat => "Repeat",
            Form::Strip => "Strip silence",
        }
    }

    fn fields(self) -> Vec<(&'static str, &'static str)> {
        match self {
            Form::AudioOptions => vec![(FILES, "The files are"), (PLACE, "They go")],
            Form::MidiOptions => vec![(TRACKS, "Its tracks"), (TEMPO, "The ruler follows")],
            Form::Repeat => vec![(TIMES, "Times"), (COPIES, "The copies are")],
            Form::Strip => vec![
                (THRESHOLD, "Threshold (dB)"),
                (SHORTEST, "Shortest silence (ms)"),
                (PAD, "Pad (ms)"),
            ],
            _ => Vec::new(),
        }
    }

    /// The multitrack to open is chosen in the host's file dialog, one file,
    /// and the file to save as in it too; the files an import brings in,
    /// several at once.
    fn file(self) -> Option<FileRequest> {
        Some(match self {
            Form::Open => FileRequest::open(MULTITRACKS, false),
            Form::SaveAs => FileRequest::save(MULTITRACKS),
            Form::ImportAudio => FileRequest::open(crate::kinds::AUDIO, true),
            Form::ImportMidi => FileRequest::open(MIDI, true),
            Form::AudioOptions
            | Form::MidiOptions
            | Form::Over
            | Form::Changed
            | Form::Repeat
            | Form::Strip => return None,
        })
    }

    fn options(self, name: &str) -> Option<&'static [&'static str]> {
        match (self, name) {
            (Form::AudioOptions, FILES) => Some(&[REFERENCED, COPIED]),
            (Form::AudioOptions, PLACE) => Some(&[ON_TRACKS, SOURCES_ONLY]),
            (Form::MidiOptions, TRACKS) => Some(&[SPLIT, WHOLE]),
            (Form::MidiOptions, TEMPO) => Some(&[KEEP_TEMPO, FILE_TEMPO]),
            (Form::Repeat, COPIES) => Some(&[INDEPENDENT, LINKED]),
            _ => None,
        }
    }

    fn question(self) -> Option<(crate::closing::Question<'static>, &'static str)> {
        match self {
            Form::Over => Some((crate::closing::OVER, "")),
            Form::Changed => Some((crate::on_disk::CHANGED, "")),
            _ => None,
        }
    }

    fn accept(self) -> &'static str {
        match self {
            Form::Open => "Open",
            Form::SaveAs => "Save",
            Form::ImportAudio | Form::ImportMidi => "Choose",
            Form::AudioOptions | Form::MidiOptions => "Import",
            Form::Over | Form::Changed => "OK",
            Form::Repeat => "Repeat",
            Form::Strip => "Strip",
        }
    }
}

/// **The kinds of file an import of MIDI reads**: a Standard MIDI File and
/// a MIDI 2.0 Clip File.
pub const MIDI: &[crate::forms::FileType] =
    &[crate::kinds::SMF, crate::kinds::CLIP, crate::kinds::EVENTS];

/// The kind of file a multitrack opens and saves ([`crate::kinds`]).
pub use crate::kinds::MULTITRACKS;

/// The forms the window holds, in the order of their pages.
const FORMS: [Form; 10] = [
    Form::SaveAs,
    Form::Open,
    Form::ImportAudio,
    Form::ImportMidi,
    Form::AudioOptions,
    Form::MidiOptions,
    Form::Over,
    Form::Changed,
    Form::Repeat,
    Form::Strip,
];

/// **Every widget of the dialogs, by name**, for a caller to number.
#[must_use]
pub fn names() -> Vec<String> {
    let mut names = forms::names(&FORMS);
    // the list of the sources and its inspector, numbered with them
    names.extend(super::editor::sources_panel_names());
    // the inspector of the boxes held
    names.extend(super::editor::inspector_panel_names());
    // the effects' panel
    names.extend(super::editor::effects_names());
    // the mixer
    names.extend(super::editor::mixer_names());
    names
}

/// The forms the window holds, in the order of their pages.
#[must_use]
pub fn forms() -> &'static [Form] {
    &FORMS
}

/// **The window's dialogs**, held whole ([`forms::Dialogs`]).
pub type Dialogs = forms::Dialogs<Form>;
