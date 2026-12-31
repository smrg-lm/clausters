//! **The multitrack editor's dialogs**: the path a multitrack is saved under,
//! the multitrack to open, the files an import brings in and what it does
//! with them, the numbers a repeat and a strip of silence ask, and a
//! render's axes and where it writes -- forms of the shared mechanism
//! ([`crate::forms`]), the audio editor's Save as and Open for a multitrack.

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
    /// The sound file a source reads that is not where it was.
    FindAudio,
    /// The file of notes one reads that is not where it was.
    FindNotes,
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
    /// **Whether what is gone from the disk is saved again**
    /// ([`crate::on_disk::GONE_FILES`]), or left as it is.
    Gone,
    /// **How many times the boxes held are repeated**, and whether the
    /// copies are linked.
    Repeat,
    /// **What a strip of silence takes as silent**: the threshold, the
    /// shortest silence and the pad kept at each edge of what stays.
    Strip,
    /// **A render's axes** ([`clausters_document::multitrack::render`]):
    /// what it takes in, where the sound is taken, where it goes, what
    /// becomes of what it rendered, the tail and the sample format.
    Render,
    /// The file a render to one file writes, chosen in the host's file
    /// dialog.
    RenderFile,
    /// The folder a render to a file per track or per box writes into.
    RenderFolder,
    /// **Whether a render into a folder replaces files that are there**, which
    /// the folder's dialog cannot know: it names them.
    RenderOver,
    /// **Whether a source boxes read is taken out of the multitrack**, and
    /// the boxes with it.
    RemoveSources,
    /// **Whether sources no box reads are taken out of it**, which no undo
    /// brings back.
    RemoveUnused,
    /// **The device inputs a track records**, typed from one.
    RecordInputs,
    /// The file a track's template is saved to.
    SaveTemplate,
    /// The template a new track is made from.
    OpenTemplate,
}

/// The record inputs' field.
pub const INPUTS: &str = "inputs";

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

/// The render's field of what it takes in.
pub const SCOPE: &str = "scope";
/// The render's field of where the sound is taken.
pub const TAP: &str = "tap";
/// The render's field of where it goes.
pub const DESTINATION: &str = "destination";
/// The render's field of what becomes of what it rendered.
pub const ORIGINALS: &str = "originals";
/// The render's tail, in seconds.
pub const TAIL: &str = "tail";
/// Where the tail starts, among the values the render's form opens with: the
/// end of the multitrack, in seconds.
pub const TAIL_FROM: &str = "tail_from";
/// The render's field of the kind of the files it writes.
pub const CONTAINER: &str = "container";
/// The render's field of the sample rate of the files it writes.
pub const RATE: &str = "rate";
/// The render's field of the bit depth of the files it writes.
pub const FORMAT: &str = "format";
/// The render's field of what a depth of 16 or 8 bits is rounded with.
pub const DITHER: &str = "dither";
/// The render's field of which tier reads a box whose pitch is not its
/// speed.
pub const TIER: &str = "tier";
/// The tiers, as the form words them, in the order of `Tier`'s kinds: as
/// heard (the phase vocoder's real-time variant, or WSOLA, as the
/// multitrack plays), or the phase vocoder's offline variant.
pub const TIERS: &[&str] = &["Real-time", "Offline"];
/// What a render takes in, as the form words it, in the order of
/// `clausters_document::multitrack::render::Scope`'s kinds.
pub const SCOPES: &[&str] = &[
    "Entire multitrack",
    "Time range",
    "Selected tracks",
    "Selected boxes",
];
/// Where in its path the sound is taken, in the order of `render::Tap`.
pub const TAPS: &[&str] = &[
    "Dry sources",
    "Boxes with effects",
    "Tracks pre-fader",
    "Tracks post-fader",
    "Tracks through master",
    "Master",
];
/// Where it goes, in the order of `render::Destination`.
pub const DESTINATIONS: &[&str] = &[
    "Single file",
    "File per track",
    "File per box",
    "In place",
    "New track",
    "New take lane",
];
/// The destinations that write files, whose format is asked.
const TO_FILES: [&str; 3] = [DESTINATIONS[0], DESTINATIONS[1], DESTINATIONS[2]];
/// What becomes of what it rendered, in the order of `render::Originals`.
pub const ORIGINALS_KEPT: &[&str] = &["Keep", "Mute", "Remove"];
/// The audio options' field: where the files are read from.
pub const FILES: &str = "files";
/// Read where they are, the user's file never written.
pub const REFERENCED: &str = "Reference in place";
/// Copied into the multitrack's folder, which its file then names.
pub const COPIED: &str = "Copy to multitrack folder";
/// The audio options' field: whether the files are placed.
pub const PLACE: &str = "place";
/// Placed on the tracks, at the mark: an import's default.
pub const ON_TRACKS: &str = "Tracks, at position cursor";
/// Only the multitrack's sources, which its list shows to place later.
pub const SOURCES_ONLY: &str = "Sources only";
/// The MIDI options' field: how the file's tracks are placed.
pub const TRACKS: &str = "tracks";
/// Each MIDI track that holds notes on a track of its own.
pub const SPLIT: &str = "One track per MIDI track";
/// The whole file, one box.
pub const WHOLE: &str = "Single box";
/// The MIDI options' field: whose tempo map the ruler follows.
pub const TEMPO: &str = "tempo";
/// The multitrack's tempo map, as it is.
pub const KEEP_TEMPO: &str = "Multitrack";
/// The file's tempo map, taken into the multitrack.
pub const FILE_TEMPO: &str = "File";

impl Spec for Form {
    fn prefix(self) -> &'static str {
        match self {
            Form::SaveAs => "file",
            Form::Open => "open",
            // the two choosers are one host dialog, asked what each asks
            Form::ImportAudio | Form::ImportMidi => "import",
            Form::FindAudio | Form::FindNotes => "find_source",
            Form::AudioOptions => "import_audio",
            Form::MidiOptions => "import_midi",
            Form::Over => "over",
            Form::Changed => "changed",
            Form::Gone => "gone",
            Form::Repeat => "repeat",
            Form::Strip => "strip_silence",
            Form::Render => "render",
            Form::RenderFile => "render_file",
            Form::RenderFolder => "render_folder",
            Form::RenderOver => "render_over",
            Form::RemoveSources => "remove_sources",
            Form::RemoveUnused => "remove_unused",
            Form::RecordInputs => "record_inputs",
            Form::SaveTemplate | Form::OpenTemplate => "template",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Form::SaveAs => "Save as",
            Form::Open => "Open",
            Form::ImportAudio | Form::AudioOptions => "Import audio files",
            Form::ImportMidi | Form::MidiOptions => "Import MIDI files",
            Form::FindAudio | Form::FindNotes => "Find missing file",
            Form::Over => crate::closing::OVER.title,
            Form::Changed => crate::on_disk::CHANGED.title,
            Form::Gone => crate::on_disk::GONE_FILES.title,
            Form::Repeat => "Repeat",
            Form::Strip => "Strip silence",
            Form::Render => "Render",
            Form::RenderFile => "Render to file",
            Form::RenderFolder => "Render to folder",
            Form::RenderOver => crate::closing::REPLACED.title,
            Form::RemoveSources => IN_USE.title,
            Form::RemoveUnused => UNUSED.title,
            Form::RecordInputs => "Record inputs",
            Form::SaveTemplate => "Save track as template",
            Form::OpenTemplate => "New track from template",
        }
    }

    fn fields(self) -> Vec<(&'static str, &'static str)> {
        match self {
            Form::AudioOptions => vec![(FILES, "Files"), (PLACE, "Placement")],
            Form::MidiOptions => vec![(TRACKS, "MIDI tracks"), (TEMPO, "Tempo map")],
            Form::Repeat => vec![(TIMES, "Repetitions"), (COPIES, "Copies")],
            Form::Strip => vec![
                (THRESHOLD, "Threshold (dB)"),
                (SHORTEST, "Minimum silence (ms)"),
                (PAD, "Pad (ms)"),
            ],
            Form::RecordInputs => vec![(INPUTS, "Inputs")],
            Form::Render => vec![
                (SCOPE, "Range"),
                (TAP, "Signal"),
                (DESTINATION, "Destination"),
                (ORIGINALS, "Originals"),
                (TAIL, "Tail"),
                (CONTAINER, "File type"),
                (RATE, "Sample rate (Hz)"),
                (FORMAT, "Bit depth"),
                (DITHER, "Dither"),
                (TIER, "Stretch mode"),
            ],
            _ => Vec::new(),
        }
    }

    fn tip(self, name: &str) -> Option<&'static str> {
        Some(match (self, name) {
            (Form::RecordInputs, INPUTS) => "Numbered from 1, with commas between them",
            (Form::Render, TAP) => "Where in the signal path the sound is taken",
            (Form::Render, ORIGINALS) => "What becomes of what is rendered",
            (Form::Render, TAIL) => "How long it goes on past the end",
            (Form::Render, DITHER) => crate::kinds::DITHER_TIP,
            (Form::Render, TIER) => {
                "How stretched boxes are read: as they are heard, or by the \
                 phase vocoder's offline variant"
            }
            _ => return None,
        })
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
            Form::FindAudio => FileRequest::open(crate::kinds::AUDIO, false),
            Form::FindNotes => FileRequest::open(crate::kinds::ROLLS, false),
            Form::RenderFile => FileRequest::save(crate::kinds::AUDIO_WRITES),
            Form::RenderFolder => FileRequest::folder(),
            Form::SaveTemplate => FileRequest::save(crate::kinds::TRACK_TEMPLATES),
            Form::OpenTemplate => FileRequest::open(crate::kinds::TRACK_TEMPLATES, false),
            Form::AudioOptions
            | Form::MidiOptions
            | Form::Over
            | Form::Changed
            | Form::Gone
            | Form::Repeat
            | Form::Strip
            | Form::Render
            | Form::RenderOver
            | Form::RemoveSources
            | Form::RemoveUnused
            | Form::RecordInputs => return None,
        })
    }

    fn options(self, name: &str) -> Option<&'static [&'static str]> {
        match (self, name) {
            (Form::AudioOptions, FILES) => Some(&[REFERENCED, COPIED]),
            (Form::AudioOptions, PLACE) => Some(&[ON_TRACKS, SOURCES_ONLY]),
            (Form::MidiOptions, TRACKS) => Some(&[SPLIT, WHOLE]),
            (Form::MidiOptions, TEMPO) => Some(&[KEEP_TEMPO, FILE_TEMPO]),
            (Form::Repeat, COPIES) => Some(&[INDEPENDENT, LINKED]),
            (Form::Render, SCOPE) => Some(SCOPES),
            (Form::Render, TAP) => Some(TAPS),
            (Form::Render, DESTINATION) => Some(DESTINATIONS),
            (Form::Render, ORIGINALS) => Some(ORIGINALS_KEPT),
            (Form::Render, CONTAINER) => Some(&crate::kinds::CONTAINER_NAMES),
            (Form::Render, FORMAT) => Some(&crate::kinds::FORMAT_NAMES),
            (Form::Render, DITHER) => Some(&crate::kinds::DITHER_WORDS),
            (Form::Render, TIER) => Some(TIERS),
            _ => None,
        }
    }

    /// A format is of a file, and only 16 and 8 bits take a dither.
    fn needs(self, name: &str) -> Option<(&'static str, &'static [&'static str])> {
        match (self, name) {
            (Form::Render, CONTAINER | RATE | FORMAT) => Some((DESTINATION, &TO_FILES)),
            (Form::Render, DITHER) => Some((FORMAT, &crate::kinds::DITHERED)),
            _ => None,
        }
    }

    fn time(self, name: &str) -> Option<forms::Time> {
        (self == Form::Render && name == TAIL).then_some(forms::Time::From(TAIL_FROM))
    }

    fn question(self) -> Option<(crate::closing::Question<'static>, &'static str)> {
        match self {
            Form::Over => Some((crate::closing::OVER, "")),
            Form::RenderOver => Some((crate::closing::REPLACED, "")),
            Form::Changed => Some((crate::on_disk::CHANGED, "")),
            Form::Gone => Some((crate::on_disk::GONE_FILES, "")),
            Form::RemoveSources => Some((IN_USE, "")),
            Form::RemoveUnused => Some((UNUSED, "")),
            _ => None,
        }
    }

    fn accept(self) -> &'static str {
        match self {
            Form::Open => "Open",
            Form::SaveAs => "Save",
            Form::ImportAudio | Form::ImportMidi | Form::FindAudio | Form::FindNotes => "Choose",
            Form::AudioOptions | Form::MidiOptions => "Import",
            Form::Over
            | Form::Changed
            | Form::Gone
            | Form::RenderOver
            | Form::RemoveSources
            | Form::RemoveUnused => "OK",
            Form::Repeat => "Repeat",
            Form::Strip => "Strip",
            Form::Render => "Render",
            Form::RenderFile | Form::RenderFolder => "Choose",
            Form::RecordInputs => "Set",
            Form::SaveTemplate => "Save",
            Form::OpenTemplate => "Add track",
        }
    }
}

/// **The kinds of file an import of MIDI reads**: a Standard MIDI File and
/// a MIDI 2.0 Clip File.
pub const MIDI: &[crate::forms::FileType] =
    &[crate::kinds::SMF, crate::kinds::CLIP, crate::kinds::EVENTS];

/// The extensions of the files a sequence of notes is read from.
#[must_use]
pub fn of_notes() -> Vec<&'static str> {
    let kinds = crate::kinds::ROLLS.iter();
    kinds.flat_map(|kind| kind.extensions).copied().collect()
}

/// **What is asked before a source in use is taken out**: the boxes that read
/// it go with it, or are held for the hand to see which they are.
const IN_USE: crate::closing::Question = crate::closing::Question {
    title: "Remove sources in use?",
    accept: "Remove with boxes",
    apart: Some("Select boxes"),
    cancel: "Cancel",
    loses: crate::closing::Loses::Accept,
};

/// **What is asked before sources nothing reads are taken out**, or they are
/// chosen in the list for the hand to see which they are.
const UNUSED: crate::closing::Question = crate::closing::Question {
    title: "Remove unused sources?",
    accept: "Remove",
    apart: Some("Select in list"),
    cancel: "Cancel",
    loses: crate::closing::Loses::Accept,
};

/// The kind of file a multitrack opens and saves ([`crate::kinds`]).
pub use crate::kinds::MULTITRACKS;

/// The forms the window holds, in the order of their pages.
const FORMS: [Form; 22] = [
    Form::SaveAs,
    Form::Open,
    Form::ImportAudio,
    Form::ImportMidi,
    Form::FindAudio,
    Form::FindNotes,
    Form::AudioOptions,
    Form::MidiOptions,
    Form::Over,
    Form::Changed,
    Form::Gone,
    Form::Repeat,
    Form::Strip,
    Form::Render,
    Form::RenderFile,
    Form::RenderFolder,
    Form::RenderOver,
    Form::RemoveSources,
    Form::RemoveUnused,
    Form::RecordInputs,
    Form::SaveTemplate,
    Form::OpenTemplate,
];

/// **Every widget of the dialogs, by name**, for a caller to number.
#[must_use]
pub fn names() -> Vec<String> {
    let mut names = forms::names(&FORMS);
    // the list of the sources and its inspector, numbered with them
    names.extend(super::editor::sources_panel_names());
    names.extend(super::editor::tracks_panel_names());
    // the inspector of the boxes held
    names.extend(super::editor::inspector_panel_names());
    // the effects' panel
    names.extend(super::editor::effects_names());
    // the mixer
    names.extend(super::editor::mixer_names());
    // the arrangement: sections, the chain, snapshots and take lanes
    names.extend(super::editor::arrange_names());
    // the panels themselves, which report their close marks
    names.extend(crate::panels::names(super::editor::PANELS));
    names.push(crate::overview::NAME.into());
    names.push(crate::ruler::list::NAME.into());
    names.push(crate::history_list::NAME.into());
    names.extend(crate::tempo_panel::names());
    names
}

/// The forms the window holds, in the order of their pages.
#[must_use]
pub fn forms() -> &'static [Form] {
    &FORMS
}

/// **The window's dialogs**, held whole ([`forms::Dialogs`]).
pub type Dialogs = forms::Dialogs<Form>;
