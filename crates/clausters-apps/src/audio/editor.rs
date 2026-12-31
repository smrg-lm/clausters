//! **The audio editor's turns**: the window over a take made of parts, what one
//! message from the host does to the list, and the steps that make what the
//! list now names.
//!
//! The shape is the samples editor's -- a message read by the conversation, a
//! gesture read in its vocabulary, an acknowledgement, and an entry for the
//! history the caller keeps -- with one difference in what comes back: not a
//! write into the take, but the **steps** that render a new file where a turn
//! needs one ([`Outcome::steps`]); the application's own reader feeds its
//! engine the new list. The window is told the new list by reference (`segments`, through
//! [`crate::audio::shared`]). Each entry names the takes before and after it
//! by number and states the files each reads, so the history holds them for
//! as long as it can walk to them.
//!
//! **How the window shows the take: views, and the layers of each.** Four
//! words, kept apart because each answers a different question:
//!
//! - A **view** is one picture of the take on a lane of its own: the
//!   waveform or the spectrogram. Views of one take share its time axis, its
//!   selection and its play cursor, never its vertical.
//! - A **visualization layer** is one measure drawn *inside* a view, over the
//!   view's one vertical: peak and RMS in the waveform, the preview of an
//!   unapplied process over them. They are the view's [`Stack`].
//! - An **edit layer** is what a hand edits, superposed on a view in the
//!   take's `pane`: the take itself, or the gain envelope over it. One is in
//!   hand at a time and it rules the vertical (`edit_layer`).
//! - The views are placed in one of two ways, never superposed: as
//!   **alternatives** in the one lane, one shown at a time
//!   ([`Views::Waveform`], [`Views::Spectrogram`]), or **stacked**, one lane
//!   under the other on the shared axis ([`Views::Stacked`]).
//!
//! **These are the defaults the menu offers, not limits of the mechanism.**
//! The menu superposes edit layers (the envelope over the take) and the
//! visualization layers of one quantity (RMS in its peaks), and places two
//! views measuring different quantities as alternatives or lanes. A script
//! still writes any stack through the `layers` verb -- a spectrogram with the
//! traces in boxes over it included -- so long as one quantity claims the
//! vertical.

use clausters_core::dsp::dither::Dither;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::view::NOT_AN_EDIT;
use crate::view::layers::Stack;
use clausters_core::timing::tempoclock::{samples_to_secs, secs_to_samples};
use clausters_document::clipboard::{Clipboard, Content, HeldCopy, SegmentPart};
use clausters_document::file::Part;
use clausters_document::parts::{self, PARTS};
use clausters_document::{Lifetime, Opaque, Range, SourceId, SourceRef};
use clausters_editing::apply::{Step, steps_json};
use clausters_editing::conversation::{self, Answer, Conversation, Correction, Message};
use clausters_editing::pass::{Pass, space};
use clausters_editing::samples;
use clausters_editing::verbs::{self, ActionState, ActionTarget, PasteTarget};

use crate::application::resources::ServerInstance;
use crate::audio::dialogs;
use crate::audio::renders;
use crate::audio::settings;
use crate::audio::shared;
use crate::audio::shift::Shift;
use crate::on_disk::same_file;
use crate::samples::{MeterAt, Window, props, window};
use crate::turn::{self, Converse, Event, Kind, Leg, Record, int, number, text};
use sources::{FileSource, Moved, Sources};

/// **Which views of the take the window shows, and how they are placed**
/// (the module's vocabulary): one of the two alternatives in the take's lane,
/// or both, stacked in two lanes on one axis. A view state, outside the
/// history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Views {
    /// The waveform alone, in the take's lane.
    #[default]
    Waveform,
    /// The spectrogram alone, in the take's lane.
    Spectrogram,
    /// The waveform in the take's lane and the spectrogram in a lane under
    /// it, on the take's axis.
    Stacked,
}

impl Views {
    /// How many lanes the window holds: what a change between two views has
    /// to redefine the window for.
    fn lanes(self) -> usize {
        match self {
            Views::Stacked => 2,
            _ => 1,
        }
    }
}

/// The most values one write carries when the caller has not said.
pub const DEFAULT_CHUNK: usize = 8192;

/// **Why an edit is refused while its file plays**: a file is not edited
/// while it is heard; stopping it is what makes it editable again.
pub(crate) const PLAYING: &str = "the file is playing: stop it to edit";

/// **Why an operation over a render that went is refused**: the working
/// folder was deleted under the window, and the samples an edit wrote went
/// with it, which nothing makes again; the take before that edit is whole.
pub const GONE: &str =
    "the samples an edit wrote went with the working folder: undo past that edit";

/// **The step that measures the whole of `file` into its peaks**: what an
/// open does, and a window coming back for peaks that went.
fn measured(file: &FileSource, label: &str) -> Step {
    let whole = SegmentPart {
        path: file.path.clone(),
        start: 0,
        frames: file.frames,
        fade_in: 0,
        fade_out: 0,
        fade_in_shape: Default::default(),
        fade_out_shape: Default::default(),
        channels: None,
        source_channels: file.channels,
        source_frames: file.frames,
        source_rate: file.rate,
    };
    renders::measure(&whole, &file.peaks, label)
}

/// **The frames one piece of a reverse reads**, 2^23: about three minutes
/// at 48 kHz, 64 MiB of stereo float held while it renders.
const REVERSE_PIECE: u64 = 1 << 23;

/// **Whether `verb` changes what a file holds**: the edits, and the walks
/// through its history. A copy, a selection, a view and a save do not.
pub(crate) fn edits_contents(verb: &str) -> bool {
    matches!(
        verb,
        "undo"
            | "redo"
            | clausters_document::history::GO_TO_STATE
            | "cut"
            | "paste"
            | "mix"
            | "delete"
            | "draw"
            | "apply"
            | "gain"
            | "normalize"
            | "reverse"
            | "swap_channels"
            | "to_mono"
            | "channel_matrix"
            | "resample"
            | "convert_bit_depth"
            | "paint"
    ) || crate::audio::spectral::EDITS
        .iter()
        .any(|(name, ..)| *name == verb)
}

/// **The file in focus, as its playback sounds it**: its identity, its
/// shape and whether a window shows it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PlaybackFile {
    /// The file, as the editor numbers its open files.
    pub id: i64,
    /// How many channels it is.
    pub channels: u32,
    /// How many frames it comes to, at its own rate.
    pub frames: u64,
    /// Its rate.
    pub rate: f64,
    /// Whether a window shows it.
    pub active: bool,
}

/// **A file played again after an edit**: the file, and whether the window
/// is told so.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PlaybackUpdate {
    /// The file.
    pub file: PlaybackFile,
    /// Whether the edit was the file in view's.
    pub publish: bool,
}

/// What a window asks of a file in the editor's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileVerb {
    /// The file comes into focus.
    FocusFile,
    /// The file is closed.
    CloseFile,
}

/// **A file of the list the window named**: what it asks, and the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct FileAction {
    /// What it asks.
    pub verb: FileVerb,
    /// The file.
    pub file: i64,
}

/// Files the window asked to open, each read by its caller.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OpenFiles {
    /// Their paths.
    pub paths: Vec<String>,
}

/// **A new file's shape**, as the New form says it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Shape {
    /// How many channels.
    pub channels: u32,
    /// How many frames.
    pub frames: u64,
    /// Its rate.
    pub rate: f64,
    /// The sample format it is made in, and saved in
    /// ([`crate::kinds::FORMATS`]).
    pub format: &'static str,
}

/// **An edit that waited for something of the take to be made first**, over
/// the file it was of and at the revision it was then: a cut once its copy is
/// on the clipboard, a normalize once the span is measured, and the edit a
/// form asked for once the form is down.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verb", rename = "continue", rename_all = "camelCase")]
pub struct Continued {
    /// The file it is of.
    pub file: i64,
    /// Its revision when what it waits for was asked.
    pub before_revision: u64,
    /// The edit, as a gesture's tag.
    pub gesture: String,
    /// The gesture's values.
    pub values: Vec<Value>,
    /// The gesture's message.
    pub seq: i64,
}

/// **What one turn came to.**
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// What kind of turn the message was.
    pub turn: Kind,
    /// A view change, also returned when no window is open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layers: Option<Value>,
    /// Playback update for the original object, independent of current focus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playback_update: Option<PlaybackUpdate>,
    /// This completion's effects were selected by the operation coordinator.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub prepared_complete: bool,
    /// New file binding published only after opening has completed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binding: Option<Value>,
    /// Whether confirmation focused another file.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub focus_changed: bool,
    /// **What the status bar is to say of what was done**, which was done.
    #[serde(skip)]
    pub notice: Option<String>,
    /// **Why an operation that ended changed nothing**, as the status bar is
    /// to say it.
    #[serde(skip)]
    pub declined: Option<String>,
    /// Destination and shape of the successfully written snapshot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<Value>,
    /// **Where a read wrote the take**, and its shape and version: a write
    /// that changed nothing of the document (`Command::Write`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub written: Option<Value>,
    /// Internal marker used when a draft decodes a window save.
    #[serde(skip)]
    pub(crate) save_requested: bool,
    /// Internal marker: the turn applied the gain curve, which the view puts
    /// away once the change commits.
    #[serde(skip)]
    pub(crate) put_away: bool,
    /// The effect in hand whose plugin's own editor is asked for.
    #[serde(skip)]
    pub(crate) plugin_editor: Option<u64>,
    /// **An effect's settings to keep by name**, in the data folder.
    #[serde(skip)]
    pub(crate) preset: Option<Box<clausters_document::multitrack::presets::Preset>>,
    /// Internal marker: the list of effects the turn rendered, which is the
    /// one in hand once the change commits.
    #[serde(skip)]
    pub(crate) processed: Option<Vec<clausters_document::multitrack::Effect>>,
    /// What to send the host, `silent` for nothing.
    pub answer: Option<Answer>,
    /// The stamp a [`Kind::Step`] is answered with.
    pub seq: i64,
    /// Whether a [`Kind::Step`] walks forward.
    pub redo: bool,
    /// The state a [`Kind::Step`] goes to, when it names one: how many
    /// entries of the history are done there.
    #[serde(rename = "toState", skip_serializing_if = "Option::is_none")]
    pub to_state: Option<usize>,
    /// The entry to record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record: Option<Record>,
    /// Whether the take changed.
    pub changed: bool,
    /// The version after the turn.
    pub version: i64,
    /// **The steps to carry out**, in the JSON a runner walks: the renders
    /// that make the new files a turn's list reads. The answer asks the
    /// window to read the list again, so it is sent once these have landed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<Value>,
    /// Prepared I/O whose delta is still unpublished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation: Option<crate::application::operations::Prepared>,
    /// Typed steps retained for application preparation, without a JSON round trip.
    #[serde(skip)]
    pub(crate) planned_steps: Vec<Step>,
    /// Where the position cursor was placed, in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locate: Option<f64>,
    /// The selection a sweep left, in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<Value>,
    /// **What the space bar asks of the playback**: the caller stops it,
    /// going back to `back`, if it is rolling, and plays `start`..`pass`
    /// otherwise -- the playback is the caller's, and so is whether it rolls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play: Option<Play>,
    /// **What a transport button asks of the playback** (the play tool's
    /// pause, the stop tool), with [`Outcome::play`] the pass a play from a
    /// stop plays and where a stop goes back to.
    #[serde(skip)]
    pub transport: Option<crate::transport::Asked>,
    /// **What `L` asks of a pass in progress**: how it ends now, read off the
    /// view as a play's is -- the caller changes the pass of what is playing,
    /// and a stopped playback reads the switch on its next play.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pass: Option<Pass>,
    /// **What a selection redrawn asks of a loop in progress**: the span it
    /// repeats over now -- the caller hands it to the playback
    /// (`AudioEditorPlayback::follow`), which answers nothing unless this
    /// take is looping.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow: Option<Follow>,
    /// **Where the position cursor now stands**, in frames of the take: the
    /// caller cues the playback there, so the play cursor goes with it while
    /// nothing plays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cue: Option<u64>,
    /// **Whether to close the window** ([`crate::closing`]): a close asked of
    /// it, with nothing to lose or nothing to ask in.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub close: bool,
    /// **The window holds other widgets now**: the client draws it again
    /// (`window`) and publishes it, and the host keeps what is its own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restructure: bool,
    /// **A new file was asked for** in the window (`newFile`): `{channels,
    /// frames, rate}`, for the client to open -- a file is the client's to hold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_file: Option<Shape>,
    /// **A file was asked to be opened** in the window (`openFile`):
    /// `{path}`, for the client to open as it opens a new one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_file: Option<OpenFiles>,
    /// The file binding the client focuses or closes, chosen by the app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_action: Option<FileAction>,
    /// **The files to read again**, each closed and opened from its path,
    /// which another program changed while they had nothing unsaved.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub read_again: Vec<(i64, String)>,
    /// **Open files to close**, one after another, once the file a
    /// `file_action` beside them names is in view.
    pub close_files: Vec<i64>,
    /// **Open files to save over their own**, each with the sample format it
    /// is written in, one after another, the one in view staying in view.
    pub save_files: Vec<(i64, FileFormat)>,
    /// **The files a closed file leaves to delete**: its renders, its
    /// history gone with it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub delete_files: Vec<String>,
    /// Whether the editor holds no file now.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub empty: bool,
    /// **A copy**: the clipboard document naming the copy the application
    /// keeps, for the caller to put on the host's clipboard
    /// (`/gui_clipboard`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clipboard: Option<String>,
    /// The producing operation has published this document in its composition.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub clipboard_ready: bool,
    /// The edit that goes on from this one, once what it did has succeeded: a
    /// copy published, a span measured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continued: Option<Continued>,
}

turn::turned!(Outcome);

impl Converse for AudioEditor {
    type Outcome = Outcome;

    fn conversation(&mut self) -> &mut Conversation {
        &mut self.window_state.conversation
    }

    fn window_id(&self) -> Option<i32> {
        self.window_state.window
    }

    fn closed(&mut self) {
        self.window_state.window = None;
        self.window_state.active = false;
        self.window_state.binding_generation += 1;
        self.window_state.dialogs.closed();
        self.stays();
    }

    fn asks_to_close(&self) -> bool {
        self.window_state.asks
    }

    fn has_close_form(&self) -> bool {
        self.has_dialogs()
    }

    fn asking(&self) -> bool {
        self.window_state.dialogs.up().is_some()
    }

    /// The file in view first, then the others the window holds.
    fn on_disk(&mut self) -> Vec<&mut crate::on_disk::OnDisk> {
        if !self.open_files.open {
            return Vec::new();
        }
        let parked = self.open_files.parked.values_mut().map(|s| &mut s.disk);
        std::iter::once(&mut self.file.disk)
            .chain(parked)
            .flatten()
            .collect()
    }

    /// **Whether the file at `path` has changes**: each file of the window
    /// has its own.
    fn unsaved_in(&self, path: &str) -> bool {
        self.file_on_disk(path)
            .is_some_and(|file| file.dirty && !self.window_state.let_go.contains(&file.id.0))
    }

    /// **The file at `path` read again**: closed, and opened as the window
    /// opens a file, a new history with it.
    fn read_changed(&mut self, path: &str, out: &mut Outcome) {
        if let Some(file) = self.file_on_disk(path) {
            out.read_again.push((file.id.0, path.to_string()));
        }
    }

    /// **What went with the working folder**, deleted while the window was
    /// open: the peaks of a file still there are a cache, measured again as
    /// an open measures them, the folder made again, and the host draws the
    /// take from its samples until they land; a render is samples, which
    /// nothing makes again, so a take that reads one is said, once, and an
    /// operation over it refuses ([`GONE`]) until an undo goes past it. A file
    /// opened and gone is kept there (`set_aside`) unless the window
    /// asks about it.
    fn came_back(&mut self, out: &mut Outcome) -> Option<String> {
        use clausters_core::platform::files;
        if !self.open_files.open {
            return None;
        }
        self.follow_moves();
        let asks =
            (self.window_state.dialogs.up()).is_some_and(|open| open.form == dialogs::Form::Gone);
        if !asks {
            self.set_aside(out);
        }
        let held = std::iter::once(&self.file).chain(self.open_files.parked.values());
        let mut lost = Vec::new();
        for file in held {
            let read = file.contents.parts.sources();
            for (id, source) in &file.sources {
                if !files::exists(&source.path) {
                    // what the hand is asked about is not lost
                    if (source.render || !asks)
                        && read.contains(id)
                        && self.window_state.gone.insert(source.path.clone())
                    {
                        lost.push(file.take_name().unwrap_or_else(|| "untitled".into()));
                    }
                    continue;
                }
                self.window_state.gone.remove(&source.path);
                if source.frames > 0 && !files::exists(&source.peaks) {
                    out.planned_steps
                        .push(measured(source, &renders::operation("open_file")));
                }
            }
        }
        if !out.planned_steps.is_empty()
            && let Some(folder) = &self.window_state.workspace
        {
            let _ = files::create_dir_all(folder);
        }
        lost.dedup();
        (!lost.is_empty()).then(|| format!("{}: {GONE}", lost.join(", ")))
    }

    /// **The question of which to keep**, asked of the file in view: one the
    /// window has parked is said, and its Save asks before it writes over
    /// the change.
    fn ask_on_disk(&mut self, asked: &crate::on_disk::Asked) -> (Option<String>, Vec<Correction>) {
        use crate::on_disk::Asked;
        let (form, asks) = match asked {
            Asked::Changed(path) => (
                dialogs::Form::Changed,
                self.file.disk.as_ref().is_some_and(|d| d.path() == path),
            ),
            Asked::Gone(_) => (dialogs::Form::Gone, true),
        };
        if !asks || !self.has_dialogs() {
            return (asked.told(), Vec::new());
        }
        let says = [(crate::forms::SAYS.to_string(), asked.says())].into();
        (
            None,
            crate::forms::corrections(self.window_state.dialogs.open(form, says)),
        )
    }

    /// Any file of the window with changes, but those the hand already said
    /// to let go of on the way out.
    fn unsaved(&self) -> bool {
        self.next_unsaved().is_some()
    }

    /// Close file lets only the file in focus go.
    fn loses(&self, _change: &crate::closing::FileChange) -> bool {
        self.open_files.open && self.file.dirty
    }

    /// **The form up for what goes.** A window holds several files, and the
    /// question is about the one it shows: a close brings forward each file
    /// with changes in turn.
    fn ask_before(
        &mut self,
        leaving: crate::closing::Leaving,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.has_dialogs() {
            return (
                Some(
                    "this window has changes that are not saved, and no form to ask about them"
                        .into(),
                ),
                Vec::new(),
            );
        }
        if leaving == crate::closing::Leaving::Window
            && let Some(file) = self.next_unsaved().filter(|file| *file != self.file.id.0)
        {
            out.file_action = Some(FileAction {
                verb: FileVerb::FocusFile,
                file,
            });
        }
        self.window_state.leaving = Some(leaving);
        self.open_form(dialogs::Form::Close)
    }

    fn change_now(&mut self, _change: crate::closing::FileChange, out: &mut Outcome) {
        out.file_action = Some(FileAction {
            verb: FileVerb::CloseFile,
            file: self.file.id.0,
        });
    }

    fn is_button(&self, widget: i64) -> bool {
        self.window_state.dialogs.is_button(widget)
    }

    fn history_list(&self) -> Option<i32> {
        self.window_state
            .dialogs
            .ids
            .get(crate::history_list::NAME)
            .copied()
    }

    fn owns(&self, widget: i64, _tag: &str) -> bool {
        self.window_state
            .widget
            .into_iter()
            .chain(self.window_state.files_widget)
            .chain(self.window_state.pane)
            .chain(self.window_state.envelope_widget)
            .chain(self.window_state.lane)
            .chain(self.window_state.ruler)
            .chain(self.window_state.value_rulers.0)
            .chain(self.window_state.value_rulers.1)
            .any(|w| i64::from(w) == widget)
            || self.dialog_name(widget).is_some()
            || self.listened(widget).is_some()
    }

    fn resync(&mut self, widget: i64) -> Vec<Correction> {
        if self.window_state.envelope_widget.map(i64::from) == Some(widget) {
            self.envelope_corrections()
        } else if self.pictures().any(|w| i64::from(w) == widget) {
            self.redrawn(widget)
        } else {
            resync(widget)
        }
    }

    fn route(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        // a panel's close mark, recorded as its verb would be
        if let Some(name) =
            crate::panels::named(&self.window_state.dialogs.ids, widget).map(str::to_string)
        {
            return crate::panels::reported(self, &name, tag, values, out);
        }
        if let Some(listened) = self.listened(widget) {
            return self.listening_event(listened, tag, values);
        }
        if let Some(name) = self.dialog_name(widget) {
            // the inspector's tables are read, and its button asks a measure
            // ([`Self::command_for`])
            if name.starts_with(crate::inspector::PREFIX) {
                return (None, Vec::new());
            }
            if name.starts_with(settings::PREFIX) {
                let value = values.first().cloned().unwrap_or_else(|| json!(tag));
                return self.settings_event(&name, &value);
            }
            if name.starts_with(crate::audio::spectral::PREFIX) {
                let value = values.first().cloned().unwrap_or_else(|| json!(tag));
                return self.spectral_event(&name, &value);
            }
            if let Some(said) = self.processes_event(&name, tag, values, out) {
                return said;
            }
            if let Some(said) = self.in_hand_event(&name, tag, values, out) {
                return said;
            }
            return self.form_event(&name, tag, values, out);
        }
        if !self.open_files.open {
            return (Some(NO_FILE_OPEN.into()), Vec::new());
        }
        self.gesture(widget, tag, values, out)
    }

    /// **Sound files let go over the take or the list of open files** are
    /// opened as the Open form's are, each one more open file.
    fn dropped(
        &mut self,
        widget: i64,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<Option<String>> {
        [
            self.window_state.widget,
            self.window_state.lane,
            self.window_state.files_widget,
        ]
        .into_iter()
        .flatten()
        .any(|id| i64::from(id) == widget)
        .then(|| files::open_paths(&crate::kinds::dropped_files(values), out))
    }

    fn window_verb(&mut self, message: &Message, args: &[Value], out: &mut Outcome) -> bool {
        // **A file chosen in the list is navigation, not an edit**: it names
        // no data a gesture was made against, so it is never stale: a hand
        // clicking down the list faster than the answers come back still
        // lands on the file it clicked last.
        if message.addr == "/gui_event"
            && self.window_state.files_widget.map(i64::from) == Some(message.widget)
        {
            out.turn = Kind::Route;
            let corrections = match message.tag.as_str() {
                "select" | "activate" if self.open_files.open => {
                    self.choose_files(args.get(4..).unwrap_or_default(), out)
                }
                _ => Vec::new(),
            };
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                None,
                corrections,
            ));
            return true;
        }
        if message.addr != "/gui_event" || !message.is_window {
            return false;
        }
        // **With no file open** the window's own verbs are all it answers:
        // whatever would act on a file is refused, and says why.
        if !self.open_files.open && !is_window_s(&message.tag) {
            out.turn = Kind::Route;
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                Some(NO_FILE_OPEN.into()),
                Vec::new(),
            ));
            return true;
        }
        if let Some(asked) = crate::panels::turn(self, &message.tag, out) {
            out.turn = Kind::Route;
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                asked.0,
                asked.1,
            ));
            return true;
        }
        if message.tag == crate::effects::PLUGIN_MOVED {
            out.turn = Kind::Route;
            let corrections = self.plugin_moved(args.get(4).unwrap_or(&Value::Null));
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                None,
                corrections,
            ));
            return true;
        }
        // measured by its operation ([`Self::command_for`]), and refused here
        // with no region to measure
        let regional = match message.tag.as_str() {
            "hear_region" => Some(self.hear_region(None)),
            "measure_region" => Some((Some(region::NOTHING_TO_MEASURE.into()), Vec::new())),
            _ => None,
        };
        if let Some(asked) = regional.or_else(|| self.in_hand_act(&message.tag, None, out)) {
            out.turn = Kind::Route;
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                asked.0,
                asked.1,
            ));
            return true;
        }
        if message.tag == files::CLOSE_UNCHANGED_VERB {
            out.turn = Kind::Route;
            out.close_files = self.unchanged_files();
            let none = out.close_files.is_empty();
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                none.then(|| files::NONE_UNCHANGED.into()),
                Vec::new(),
            ));
            return true;
        }
        if matches!(message.tag.as_str(), "envelope" | "close_file") {
            out.turn = Kind::Route;
            let asked = if message.tag == "envelope" {
                self.show_envelope(!self.envelope_panel(), out)
            } else {
                self.close_chosen(out)
            };
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                asked.0,
                asked.1,
            ));
            return true;
        }
        // A channel's menu entry carries the channel after its verb.
        if let Some((verb, channel)) = message.tag.split_once(':')
            && matches!(verb, "fold_channel" | "solo_channel" | "edit_channel")
        {
            out.turn = Kind::Route;
            let channel = channel.parse::<u64>().ok().map(Value::from);
            let values: Vec<Value> = channel.into_iter().collect();
            let (reason, corrections) = self.gesture(message.widget, verb, &values, out);
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                reason,
                corrections,
            ));
            return true;
        }
        // **What the window's time ruler counts in**: the window's own, so
        // nothing is recorded and the window is drawn again; a take has no
        // tempo, so no bars and beats
        // **How the views follow the playing cursor**: the window's own too,
        // stated on its time ruler
        if let Some(follow) = crate::follow::Follow::of_verb(&message.tag) {
            out.turn = Kind::Route;
            self.window_state.follow = follow;
            out.restructure = true;
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                None,
                Vec::new(),
            ));
            return true;
        }
        if message.tag == crate::overview::VERB {
            out.turn = Kind::Route;
            self.window_state.overview = !self.window_state.overview;
            out.restructure = true;
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                None,
                Vec::new(),
            ));
            return true;
        }
        // **What the value ruler counts in**: an amplitude's unit, the
        // window's own, and a frequency's scale, one of the spectrogram's
        // settings
        let vertical = if let Some(unit) = crate::ruler::ValueUnit::of_verb(&message.tag) {
            self.window_state.value_unit = unit;
            Some((None, self.vertical_corrections()))
        } else {
            crate::ruler::scale_of_verb(&message.tag)
                .map(|scale| self.set_spectrogram(&json!({ "scale": scale })))
        };
        if let Some((reason, corrections)) = vertical {
            out.turn = Kind::Route;
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                reason,
                corrections,
            ));
            return true;
        }
        if let Some(unit) = crate::ruler::Unit::of_verb(&message.tag) {
            out.turn = Kind::Route;
            let reason = if unit == crate::ruler::Unit::Beats {
                Some(NO_BEATS.to_string())
            } else {
                self.window_state.ruler_unit = unit;
                out.restructure = true;
                None
            };
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                reason,
                Vec::new(),
            ));
            return true;
        }
        if matches!(
            message.tag.as_str(),
            "view_wave"
                | "view_spectrogram"
                | "view_both"
                | "next_view"
                | "view_rms"
                | "reverse"
                | "swap_channels"
                | "to_mono"
                | "show_all_channels"
                | "edit_all_channels"
        ) || message.tag.starts_with("spectral_")
            || message.tag.starts_with("tool_")
            || message.tag.starts_with("brush_")
        {
            out.turn = Kind::Route;
            let (reason, corrections) = self.gesture(message.widget, &message.tag, &[], out);
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                reason,
                corrections,
            ));
            return true;
        }
        // **a file of Open Recent** is opened as the Open form's are: the
        // client opens it, beside the ones it has
        if message.is_window
            && let Some(path) = crate::chrome::recent_pick(args)
        {
            out.turn = Kind::Route;
            let reason = files::open_paths(&[path], out);
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                reason,
                Vec::new(),
            ));
            return true;
        }
        // **Ctrl+S over the window is a save**, the window's own verb: it names
        // no widget, changes nothing the history holds, and is answered with
        // the steps that write the file.
        if matches!(
            message.tag.as_str(),
            "save"
                | "save_as"
                | "new_file"
                | "open_file"
                | "gain"
                | "normalize"
                | "channel_matrix"
                | "resample"
                | "convert_bit_depth"
        ) {
            out.turn = Kind::Route;
            let (reason, corrections) = match message.tag.as_str() {
                "save" => self.save_from_window(out),
                "save_as" => self.open_form(dialogs::Form::SaveAs),
                "open_file" => self.open_form(dialogs::Form::Open),
                "gain" => self.open_form(dialogs::Form::Gain),
                "normalize" => self.open_form(dialogs::Form::Normalize),
                "channel_matrix" => self.open_form(dialogs::Form::Matrix),
                "resample" => self.open_form(dialogs::Form::Resample),
                "convert_bit_depth" => self.open_form(dialogs::Form::Convert),
                _ => self.open_form(dialogs::Form::New),
            };
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                reason,
                corrections,
            ));
            return true;
        }
        // **The space bar over the window is a play**, the window's own verb
        // and the application's to read (the window says `plays`): what it
        // asks of the playback, with the loop switch the host sends beside it.
        // a take always ends with its last frame and is counted in none, so
        // it has no switch of its playback's
        let asked = crate::transport::asked(&message.tag).filter(|asked| !asked.is_switch());
        if asked.is_some() || message.tag == "play" || message.tag == "loop" {
            out.turn = Kind::Route;
            // the loop switch the host sends beside the space bar and `L`;
            // the transport's buttons read the take's own
            let looping = if asked.is_some() {
                self.file.presentation.looping
            } else {
                args.get(4).is_some_and(|v| int(v) != 0)
            };
            self.file.presentation.looping = looping;
            // The space bar plays or stops; `L` changes the pass in progress;
            // the play tool plays or pauses and the stop tool stops.
            if asked.is_some() {
                out.transport = asked;
                out.play = Some(self.play(looping));
            } else if message.tag == "play" {
                out.play = Some(self.play(looping));
            } else {
                out.pass = Some(self.play(looping).pass);
            }
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                None,
                Vec::new(),
            ));
            return true;
        }
        false
    }
}

/// **A press of the space bar over the take**, read off the view: where a
/// pass starts, how it ends, and where a stop goes back to -- all frames of
/// the take.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Play {
    /// The frame the pass starts on.
    pub start: u64,
    /// How it ends: a loop, or an end mark and its return.
    pub pass: Pass,
    /// Where a stop goes back to: the position cursor.
    pub back: u64,
}

/// **The span a loop in progress repeats over**, after a selection was
/// redrawn: frames of the take, half-open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Follow {
    /// The first frame of the span.
    pub from: u64,
    /// The first frame past it.
    pub to: u64,
    /// Whether the head goes to `from`: once, when the sweep is let go, and
    /// not while it is drawn -- a locate per move is a retrigger per move.
    pub place: bool,
}

/// **Whether `verb` is the window's own**, which an editor with no file open
/// still answers: every application's
/// ([`NEEDS_NO_FILE`](crate::chrome::NEEDS_NO_FILE)), its ruler, and its
/// panels that need no file: the file list and the settings.
fn is_window_s(verb: &str) -> bool {
    const ALSO: &[&str] = &[
        "ruler_beats",
        "ruler_time",
        "ruler_samples",
        crate::overview::VERB,
        crate::preferences::SETTINGS_DEFAULT,
    ];
    crate::chrome::NEEDS_NO_FILE.contains(&verb)
        || ALSO.contains(&verb)
        || crate::follow::Follow::of_verb(verb).is_some()
        || crate::ruler::ValueUnit::of_verb(verb).is_some()
        || crate::ruler::scale_of_verb(verb).is_some()
        || [
            crate::panels::SHOW,
            crate::panels::HIDE,
            crate::panels::TOGGLE,
        ]
        .contains(&verb)
        || crate::panels::asked(verb).is_some_and(|a| WINDOW_PANELS.contains(&a.name))
}

/// The panels an editor with no file open still shows and hides.
const WINDOW_PANELS: &[&str] = &[FILES_PANEL, SETTINGS_PANEL];

/// Every panel of the window, by name.
const PANELS: &[&str] = &[
    FILES_PANEL,
    SETTINGS_PANEL,
    SPECTRAL_PANEL,
    PROCESSES_PANEL,
    ENVELOPE_PANEL,
    crate::ruler::list::PANEL,
    crate::history_list::PANEL,
];

/// The file list's panel, beside the editing view.
pub const FILES_PANEL: &str = "files";
/// The spectrogram's settings beside the take.
pub const SETTINGS_PANEL: &str = "spectrogram_settings";
/// How an edit of a region of the spectrum is made, beside the take.
pub const SPECTRAL_PANEL: &str = "spectral_edit";
/// The processes' panel beside the take.
pub const PROCESSES_PANEL: &str = "processes";
/// The gain curve's panel, shown with the curve over the take.
pub const ENVELOPE_PANEL: &str = "gain_envelope";

/// **The audio editor's panels**: the file list, the spectrogram's
/// settings, the processes, the gain curve's and the ruler's markers.
impl crate::panels::Panels for AudioEditor {
    type Out = Outcome;

    fn panels(&self) -> Vec<(&'static str, bool)> {
        vec![
            (FILES_PANEL, self.window_state.files_visible),
            (SETTINGS_PANEL, self.window_state.settings_visible),
            (SPECTRAL_PANEL, self.window_state.spectral_visible),
            (PROCESSES_PANEL, self.processes_panel()),
            (ENVELOPE_PANEL, self.envelope_panel()),
            (crate::ruler::list::PANEL, self.window_state.markers_visible),
            (
                crate::history_list::PANEL,
                self.window_state.history_visible,
            ),
        ]
    }

    fn show_panel(
        &mut self,
        name: &str,
        shown: bool,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        match name {
            FILES_PANEL => self.window_state.files_visible = shown,
            SETTINGS_PANEL => self.window_state.settings_visible = shown,
            SPECTRAL_PANEL => self.window_state.spectral_visible = shown,
            PROCESSES_PANEL => {
                self.set_processes_shown(shown);
                out.restructure = true;
                return (None, self.pane_correction().into_iter().collect());
            }
            ENVELOPE_PANEL => return self.show_envelope(shown, out),
            crate::ruler::list::PANEL => self.window_state.markers_visible = shown,
            crate::history_list::PANEL => self.window_state.history_visible = shown,
            _ => return (Some(crate::panels::no_panel(name)), Vec::new()),
        }
        out.restructure = true;
        (None, Vec::new())
    }
}

/// Why a take's ruler counts no bars and beats.
const NO_BEATS: &str = "a take has no tempo: its ruler counts seconds or samples";

/// The JSON verbs an editor with no file open answers.
const EMPTY_VERBS: &[&str] = &[
    "sync",
    "window",
    "attach_view",
    "detach_view",
    "dialogs",
    "file",
    "files",
    "binding",
    "playback",
    "add_file",
    "open_file",
    "focus_file",
    "close_file",
    "spectrogram",
    "set_spectrogram",
    "spectral",
    "listening",
    "set_listening",
    "panels",
    "playing",
    "props",
    "event",
];

/// Why a verb that acts on a file is refused when none is open.
const NO_FILE_OPEN: &str = "no file is open";

/// What an audio editor is put back to when a step it took part in is
/// refused elsewhere ([`AudioEditor::before_step`]).
pub(crate) struct Kept(parts::Take, u64);

/// Where a change leaves the position cursor, and the stretch selected there.
type Stands = (u64, Option<(u64, u64)>);

/// **An audio editor**: the take it opened, the list of parts it is now, and
/// one view's end of the conversation.
#[derive(Clone, Debug)]
pub struct AudioEditor {
    file: AudioFileState,
    window_state: AudioWindowState,
    open_files: AudioFiles,
}

/// An open file's identity in its editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub(crate) struct FileId(i64);

#[derive(Clone, Debug)]
// Contents and sample-storage facts for one open object. No widget or
// conversation belongs here, so this state can occupy the active slot or the
// inactive collection without carrying a second window.
pub(crate) struct AudioFileState {
    id: FileId,
    presentation: AudioFileViewState,
    channels: u32,
    // How many it was opened with: what a take that says none is.
    opened_channels: u32,
    rate: f64,
    // The rate it was opened at: what a take that says none is counted at.
    opened_rate: f64,
    // Where a save writes: the file's path, or empty for a file not named
    // yet, whose first save asks for one.
    target: String,
    // The file the take was opened from, one of `sources`; none for a file
    // not written yet.
    opened: Option<SourceId>,
    // The files the list reads, and their rates as the list counts them.
    sources: Sources,
    rates: BTreeMap<SourceId, f64>,
    // A new file, which the open writes as silence before anything is put
    // in it.
    silence: bool,
    // A file a part cannot read in place (a compressed one), which the open
    // decodes into the file the take reads before anything else.
    decoded_from: Option<String>,
    contents: parts::Take,
    dirty: bool,
    revision: u64,
    next_revision: u64,
    saved_revision: u64,
    written_format: Option<String>,
    // The depth an edit took it to, which the next save writes; none once it
    // was saved. And the one a save wrote before any edit did.
    depth: Option<String>,
    unconverted: Option<String>,
    // The rate the last save wrote it at, where it is not the take's, and
    // what it rounded 16 or 8 bits with: what the next one does too.
    written_rate: Option<f64>,
    dither: Dither,
    codec: Option<String>,
    sample_format: Option<String>,
    name: Option<String>,
    // The file on disk the take came from or was last saved to, as it was
    // then: what a window coming back and a save over it look at. None for a
    // file the editor made and has not written yet.
    disk: Option<crate::on_disk::OnDisk>,
    /// **What the file's header said when it was opened**: its codec, its
    /// depth and its tags, which the inspector shows of a file the core
    /// cannot read the header of itself.
    said: crate::inspector::Said,
    /// **Its statistics, as a measure left them**, with the revision of the
    /// take they were measured over: shown while the take is still that.
    statistics: Option<(u64, clausters_core::analysis::statistics::Report)>,
    /// **The region selected rendered alone** ([`alone`]), and the one a
    /// render was asked for last, so one that failed is not asked again.
    alone: Option<alone::Alone>,
    alone_asked: Option<alone::Key>,
}

#[derive(Clone, Debug)]
// Presentation restored with a file, outside the content history. Host-local
// navigation is projected through the existing window and navigation groups.
struct AudioFileViewState {
    looping: bool,
    layers: Stack,
    views: Views,
    /// **Whether a waveform shows the signal's level inside its peaks**:
    /// what the next view of the waveform draws too.
    rms: bool,
    edit_layer: String,
    /// The position cursor, a frame of the take: always somewhere, the
    /// first frame when a file opens, as in any audio editor.
    cursor: u64,
    selection: Option<(u64, u64)>,
    /// The selection the last step of the history made, until an edit is made
    /// of it: the next step's, or none, takes its place, where one a hand made
    /// stays.
    stepped: Option<(u64, u64)>,
    /// The region of the spectrum the selection was swept with.
    region: Option<region::Region>,
    viewport: Option<(f64, f64)>,
    vertical: BTreeMap<String, (f64, f64)>,
    folded: BTreeSet<u32>,
    /// The channels an edit acts on; empty for every one.
    edited: BTreeSet<u32>,
}

impl AudioFileViewState {
    /// The stack a waveform is drawn as: the peaks, and the level inside
    /// them where it is shown.
    fn waveform(&self) -> Result<Stack, String> {
        Stack::checked(&match self.rms {
            true => json!(["peak", "rms"]),
            false => json!(["peak"]),
        })
    }
}

#[derive(Clone, Debug)]
// One view's conversation and component identities survive every file switch.
struct AudioWindowState {
    active: bool,
    // Diagnostic binding identity; content-event validation uses Editing's
    // version and Conversation, not a second wire staleness mechanism.
    binding_generation: u64,
    meter_widget: Option<i32>,
    envelope_widget: Option<i32>,
    // The working folder the editor's renders and the peaks of what it
    // opened are written to; the client's, made when the editor opens.
    workspace: Option<String>,
    /// The endpoint incarnation the editor's buffers are on.
    server: crate::application::resources::ServerInstance,
    chunk: usize,
    lane: Option<i32>,
    /// **The window's time ruler** ([`crate::ruler`]), under the take, when
    /// the caller numbered it, and what it counts in: the window's own,
    /// seconds until another is chosen.
    ruler: Option<i32>,
    ruler_unit: crate::ruler::Unit,
    /// What the take's value ruler counts an amplitude in, the window's own
    /// too.
    value_unit: crate::ruler::ValueUnit,
    /// **How the views follow the playing cursor** ([`crate::follow`]): the
    /// window's own, not at all until another is chosen.
    follow: crate::follow::Follow,
    /// Whether the window shows its overview ([`crate::overview`]).
    overview: bool,
    /// **The value rulers on the right of the views**, the take's and the
    /// spectrogram lane's, when the caller numbered them.
    value_rulers: (Option<i32>, Option<i32>),
    title: String,
    size: (i64, i64),
    bare: bool,
    window: Option<i32>,
    widget: Option<i32>,
    pane: Option<i32>,
    meters: Option<(i32, usize)>,
    dialogs: dialogs::Dialogs,
    /// **Whether the window is the work's only holder**, so unsaved work asks
    /// before it goes ([`crate::closing`]). A client holds its file and loses
    /// nothing, so by default no.
    asks: bool,
    /// What the close form is up for, until what waits for a save is done.
    leaving: Option<crate::closing::Leaving>,
    /// The files with changes the hand said to let go of, on the way out of a
    /// close that goes through them in turn.
    let_go: std::collections::BTreeSet<i64>,
    /// The files with changes a close of several still asks about.
    to_close: std::collections::VecDeque<i64>,
    /// The files the hand chose in the list, when it chose several.
    files_chosen: BTreeSet<i64>,
    /// **The renders found gone** as the window came back, by path: said
    /// once, as a file gone is ([`crate::on_disk`]), and refused by every
    /// render that would read one ([`GONE`]).
    gone: BTreeSet<String>,
    conversation: Conversation,
    files_widget: Option<i32>,
    files_visible: bool,
    /// **The spectrogram's settings**, the window's whatever file is in focus,
    /// and whether their panel stands beside the take.
    settings: settings::Settings,
    /// **Every analysis the settings came to**, the first one included:
    /// the summaries a take's views asked to be made beside its peaks,
    /// which go with them ([`sources::FileSource::files`]).
    analyses: Vec<clausters_core::analysis::spectra::Analysis>,
    settings_visible: bool,
    /// **The tool over the spectrogram and how its edits are made**, and
    /// whether their panel stands beside the take.
    spectral: crate::audio::spectral::Spectral,
    spectral_visible: bool,
    /// **How the take is listened to**, whatever file is in focus, and the
    /// ids its window's parameters have.
    listening: crate::audio::listening::Listening,
    /// While a hand is on the speed's control, the last value it passed, which
    /// is the speed once it lets go.
    speeding: Option<Option<f64>>,
    parameter_ids: crate::parameters::Ids,
    /// Whether the region selected is heard alone, whether a hand is still
    /// sweeping a selection, and what the panel was last told of the region
    /// ([`alone`]).
    alone: bool,
    sweeping: bool,
    region_told: Value,
    /// **The list of effects** the processes' panel edits and *Apply*
    /// renders while it is in hand, the panel's
    /// browser and chain, whether it stands beside the take, and whether
    /// the catalog it browses is still to be read.
    processes: Vec<clausters_document::multitrack::Effect>,
    fx: crate::effects::Effects,
    processes_visible: bool,
    /// Whether the last step of the history asks for the gain curve to be
    /// shown, or put away ([`AudioEditor::curve_walked`]).
    curve_walked: Option<bool>,
    /// Whether the last step of the history gave the take another width or
    /// order of channels, so the window is drawn again.
    reshaped: bool,
    // Whether a step took the take to another rate since the window was told
    // where its cursor, its selection and its view are: frames of the old one.
    restand: bool,
    /// Whether the process in hand is heard as the take plays
    /// ([`Self::in_hand`](AudioEditor::in_hand)).
    hearing: bool,
    /// **What the list of effects was last applied over**, the file and its
    /// span, while Hear is off for it ([`AudioEditor::heard_again`]).
    applied_over: Option<(i64, (u64, u64))>,
    /// The nodes the effects in hand are heard as ([`AudioEditor::set_heard_nodes`]).
    heard_nodes: Vec<(u64, i32)>,
    /// What they say of their gain ([`AudioEditor::set_heard_readings`]).
    heard_readings: Vec<clausters_editing::playback::EffectReading>,
    /// Whether the list of the ruler's markers is shown
    /// ([`crate::ruler::list`]).
    markers_visible: bool,
    /// Whether the list of the history is ([`crate::history_list`]).
    history_visible: bool,
    wants_catalog: bool,
    /// The effects in hand a hand gave a plugin's state, not yet put in the
    /// node that plays each.
    states_given: Vec<u64>,
    playing: Option<i64>,
    // What its lists, copies and history entries are kept under: its
    // context's, once a context holds it.
    shared: shared::Shared,
}

#[derive(Clone, Debug)]
// Ordered list projection and inactive file states. The editor's `file` is
// the active slot; these states never recursively hold another AudioEditor.
struct AudioFiles {
    rows: Vec<Value>,
    parked: BTreeMap<FileId, AudioFileState>,
    open: bool,
    next_id: i64,
}

/// A part reading frames `start..end` of `buffer`.
fn part(source: SourceId, start: u64, end: u64) -> Part {
    Part {
        source: SourceRef {
            source,
            lifetime: Lifetime::Temporary,
            generation: 0,
            range: Some(Range { start, end }),
        },
        fade_in: 0,
        fade_out: 0,
        fade_in_shape: Default::default(),
        fade_out_shape: Default::default(),
        channels: None,
    }
}

impl AudioEditor {
    /// An editor over the file `opened` (none for a file not written yet),
    /// `channels` wide at `rate`, measured by `layers`, whose history is at
    /// `version`; or the reason the stack is refused.
    pub(crate) fn new(
        opened: Option<FileSource>,
        channels: u32,
        rate: f64,
        layers: Stack,
        version: i64,
    ) -> Result<Self, String> {
        let mut editor = Self {
            file: AudioFileState {
                id: FileId(1),
                presentation: AudioFileViewState {
                    looping: false,
                    layers,
                    views: Views::Waveform,
                    rms: true,
                    edit_layer: "take".into(),
                    cursor: 0,
                    selection: None,
                    stepped: None,
                    region: None,
                    viewport: None,
                    vertical: BTreeMap::new(),
                    folded: BTreeSet::new(),
                    edited: BTreeSet::new(),
                },
                channels: channels.max(1),
                opened_channels: channels.max(1),
                rate: if rate > 0.0 { rate } else { 48_000.0 },
                opened_rate: if rate > 0.0 { rate } else { 48_000.0 },
                target: String::new(),
                opened: None,
                sources: Sources::new(),
                rates: BTreeMap::new(),
                silence: false,
                decoded_from: None,
                contents: parts::Take::default(),
                dirty: false,
                revision: 1,
                next_revision: 1,
                saved_revision: 1,
                written_format: None,
                depth: None,
                unconverted: None,
                written_rate: None,
                dither: Dither::None,
                codec: None,
                sample_format: None,
                name: None,
                disk: None,
                said: Default::default(),
                statistics: None,
                alone: None,
                alone_asked: None,
            },
            window_state: AudioWindowState {
                active: true,
                binding_generation: 0,
                meter_widget: None,
                envelope_widget: None,
                workspace: None,
                server: Default::default(),
                chunk: DEFAULT_CHUNK,
                lane: None,
                ruler: None,
                ruler_unit: crate::ruler::Unit::Time,
                value_unit: crate::ruler::ValueUnit::Norm,
                follow: crate::follow::Follow::Off,
                overview: true,
                value_rulers: (None, None),
                title: "Audio".into(),
                size: (1100, 520),
                bare: false,
                window: None,
                widget: None,
                pane: None,
                meters: None,
                dialogs: dialogs::Dialogs::default(),
                asks: false,
                leaving: None,
                let_go: std::collections::BTreeSet::new(),
                to_close: std::collections::VecDeque::new(),
                files_chosen: BTreeSet::new(),
                gone: BTreeSet::new(),
                conversation: Conversation::new(version),
                files_widget: None,
                files_visible: true,
                settings: settings::Settings::default(),
                analyses: vec![settings::Settings::default().analysis()],
                settings_visible: false,
                spectral: Default::default(),
                spectral_visible: false,
                listening: Default::default(),
                speeding: None,
                parameter_ids: Default::default(),
                alone: false,
                sweeping: false,
                region_told: Value::Null,
                processes: Vec::new(),
                fx: crate::effects::Effects::default(),
                processes_visible: false,
                curve_walked: None,
                reshaped: false,
                restand: false,
                hearing: true,
                applied_over: None,
                heard_nodes: Vec::new(),
                heard_readings: Vec::new(),
                markers_visible: false,
                history_visible: false,
                wants_catalog: false,
                states_given: Vec::new(),
                playing: None,
                shared: shared::Shared::default(),
            },
            open_files: AudioFiles {
                rows: Vec::new(),
                parked: BTreeMap::new(),
                open: true,
                next_id: 2,
            },
        };
        if let Some(file) = opened {
            editor.file.target = if file.render {
                String::new()
            } else {
                file.path.clone()
            };
            editor.reopen(file);
        }
        editor.ensure_envelope();
        Ok(editor)
    }

    /// Starts over on `file`: the list is the whole of it.
    fn reopen(&mut self, file: FileSource) {
        let id = self.add_source(file);
        let frames = self.file.sources[&id].frames;
        self.file.opened = Some(id);
        self.file.contents.parts = self.tree_of(&[part(id, 0, frames)]);
    }

    /// **A file the list may read**, added to the table under its id: what
    /// a render the editor wrote, a file it opened or a file a paste names
    /// becomes. Answers the id.
    pub(crate) fn add_source(&mut self, file: FileSource) -> SourceId {
        let id = self.window_state.shared.id_of(&file.path);
        self.add_source_as(id, file);
        id
    }

    /// [`Self::add_source`] for a file whose id is known: what a copy names.
    pub(crate) fn add_source_as(&mut self, id: SourceId, mut file: FileSource) {
        if let Some((path, peaks)) = self.window_state.shared.place(id) {
            (file.path, file.peaks) = (path, peaks);
        }
        // whatever the take's is, which an edit may take to another
        self.file.rates.insert(id, file.rate);
        if file.version == 0 {
            file.version = clausters_core::platform::files::version(&file.path);
        }
        self.file.sources.entry(id).or_insert(file);
    }

    /// **The working folder**, or why an edit that writes a file cannot.
    fn workspace(&self) -> Result<&str, String> {
        self.window_state
            .workspace
            .as_deref()
            .ok_or_else(|| "the editor has no working folder to write a render into".into())
    }

    /// **A new file in the working folder**, for what this edit renders:
    /// named after the file, its next revision and `what`, so two edits never
    /// write one file.
    fn render_output(&self, what: &str, verb: &str) -> Result<renders::Output, String> {
        let path = format!(
            "{}/{}-{}-{what}.w64",
            self.workspace()?,
            self.file.id.0,
            self.file.next_revision + 1
        );
        Ok(renders::Output {
            peaks: sources::peaks_beside(&path),
            statistics: String::new(),
            path,
            format: "float".into(),
            label: renders::operation(verb),
        })
    }

    /// The list a render reads: the span `from..to` of the take, at its rate.
    fn render_list(&self, from: u64, to: u64) -> Result<renders::List, String> {
        let span = self.file.contents.parts.span(from, to, &self.rates_of())?;
        // **a render reads no render that went**, found gone as the window
        // came back: said for what it is, not as the error a read raises
        let gone = span
            .sources()
            .iter()
            .filter_map(|id| self.file.sources.get(id))
            .any(|source| {
                self.window_state.gone.contains(&source.path)
                    && !clausters_core::platform::files::exists(&source.path)
            });
        if gone {
            return Err(GONE.to_string());
        }
        Ok(sources::list(
            &span.to_vec(),
            &self.file.sources,
            self.file.channels,
            self.file.rate,
        ))
    }

    /// **A render, as the source it makes**: the file `out` names, `frames`
    /// long at `rate`, written by this editor.
    fn rendered(&mut self, out: &renders::Output, frames: u64, rate: f64) -> SourceId {
        self.rendered_as(out, frames, rate, self.file.channels)
    }

    /// [`Self::rendered`], of a file `channels` wide: what an edit of chosen
    /// channels makes before it goes over them.
    fn rendered_as(
        &mut self,
        out: &renders::Output,
        frames: u64,
        rate: f64,
        channels: u32,
    ) -> SourceId {
        self.add_source(FileSource {
            path: out.path.clone(),
            peaks: out.peaks.clone(),
            frames,
            channels,
            rate,
            render: true,
            version: 0,
        })
    }

    /// The list the take is now, flat.
    pub fn list(&self) -> Vec<Part> {
        self.file.contents.parts.to_vec()
    }

    /// **What its lists, copies and history entries are kept under**: its
    /// context's ([`shared::Shared`]).
    pub fn shared(&self) -> &shared::Shared {
        &self.window_state.shared
    }

    /// Keeps what it hands on by reference under `shared`: its context's.
    pub(crate) fn share(&mut self, shared: shared::Shared) {
        self.window_state.shared = shared;
        self.adopt_ids();
    }

    /// **The files of a take opened now, under their ids in this context**:
    /// it was made before it was in one, where a path's id is its own.
    pub(crate) fn adopt_ids(&mut self) {
        let shared = self.window_state.shared.clone();
        let renamed: std::collections::BTreeMap<SourceId, SourceId> = self
            .file
            .sources
            .iter()
            .map(|(id, source)| (*id, shared.id_of(&source.path)))
            .filter(|(was, is)| was != is)
            .collect();
        if renamed.is_empty() {
            return;
        }
        let named = |id: SourceId| renamed.get(&id).copied().unwrap_or(id);
        self.file.sources = std::mem::take(&mut self.file.sources)
            .into_iter()
            .map(|(id, source)| (named(id), source))
            .collect();
        self.file.rates = std::mem::take(&mut self.file.rates)
            .into_iter()
            .map(|(id, rate)| (named(id), rate))
            .collect();
        self.file.opened = self.file.opened.map(named);
        let mut parts = self.file.contents.parts.to_vec();
        for part in &mut parts {
            part.source.source = named(part.source.source);
        }
        self.file.contents.parts = self.tree_of(&parts);
    }

    /// **The files a save moved, read where they went**: answers the open
    /// files whose takes read one of them.
    pub(crate) fn follow_moves(&mut self) -> Vec<i64> {
        let shared = self.window_state.shared.clone();
        let mut changed = Vec::new();
        for file in std::iter::once(&mut self.file).chain(self.open_files.parked.values_mut()) {
            let mut followed = false;
            for (id, source) in &mut file.sources {
                if let Some((path, peaks)) = shared.place(*id)
                    && source.path != path
                {
                    (source.path, source.peaks) = (path, peaks);
                    followed = true;
                }
            }
            if followed {
                changed.push(file.id.0);
            }
        }
        changed
    }

    /// The take's parts as they are held: a tree, shared.
    pub(crate) fn tree_of(&self, parts: &[Part]) -> parts::Tree {
        parts::Tree::from_parts(parts, &self.rates_of()).unwrap_or_default()
    }

    /// **The file each part of the list reads**, by the stem of its path:
    /// what a test reads of the list without knowing the ids.
    #[cfg(test)]
    pub(crate) fn part_files(&self) -> Vec<String> {
        self.file
            .contents
            .parts
            .iter()
            .filter_map(|placed| self.file.sources.get(&placed.part.source.source))
            .map(|source| {
                std::path::Path::new(&source.path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            })
            .collect()
    }

    /// **A request for a file to add, in this editor's folder**: a file
    /// added writes its renders where the editor's do, unless the request
    /// names its own, and a file it makes is named after the number it will
    /// be open under.
    pub(crate) fn with_folder(&self, request: &Value) -> Value {
        let mut request = request.clone();
        if request.get("workspace").is_none_or(Value::is_null) {
            request["workspace"] = json!(self.window_state.workspace);
        }
        // the number the file will be open under, which names a file it makes
        request["serial"] = json!(self.open_files.next_id);
        request
    }

    /// How many frames the take is now.
    pub fn length(&self) -> u64 {
        self.file.contents.parts.frames()
    }

    /// [`Self::rates_of`] for the list `payload` states, at its own rate.
    fn rates_in(&self, payload: &Value) -> parts::Rates<'_> {
        parts::Rates {
            join: payload["rate"].as_f64().unwrap_or(self.file.opened_rate),
            of: &self.file.rates,
        }
    }

    /// How the list counts its takes: at the editor's rate, and each take
    /// at another rate at its own.
    fn rates_of(&self) -> parts::Rates<'_> {
        parts::Rates {
            join: self.file.rate,
            of: &self.file.rates,
        }
    }

    /// The canonical array of layers, back to front.
    pub fn layers(&self) -> Value {
        self.file.presentation.layers.to_value()
    }

    /// Set a stack of names, through the shared validator.
    pub fn set_layers(&mut self, stack: &[String]) -> Result<(), String> {
        self.file.presentation.layers = Stack::checked(&json!(stack))?;
        Ok(())
    }

    fn edit_layer(&mut self, name: &str) -> Result<Vec<Correction>, String> {
        if !matches!(name, "take" | "placement")
            && !(matches!(name, "points" | "points:0")
                && self.window_state.envelope_widget.is_some())
        {
            return Err(format!("this pane has no '{name}' body"));
        }
        self.file.presentation.edit_layer = name.into();
        Ok(self
            .window_state
            .pane
            .into_iter()
            .map(|id| Correction {
                widget: i64::from(id),
                props: json!({"layer": name}),
            })
            .chain(self.value_menu_correction())
            .collect())
    }

    fn layer_corrections(&self) -> Vec<Correction> {
        self.window_state
            .widget
            .into_iter()
            .map(|widget| Correction {
                widget: i64::from(widget),
                props: json!({"layers": self.file.presentation.layers.to_wire()}),
            })
            .chain(self.vertical_corrections())
            .chain(self.picture_corrections())
            .collect()
    }

    /// **What the take's vertical is told**: the unit of an amplitude, where
    /// one is on it, and its ruler the menu of what it rules now.
    fn vertical_corrections(&self) -> Vec<Correction> {
        let unit = self.window_state.value_unit;
        let props =
            crate::samples::amplitude(&self.file.presentation.layers, unit, self.bit_depth());
        self.window_state
            .widget
            .filter(|_| !props.is_empty())
            .map(|widget| Correction {
                widget: i64::from(widget),
                props: Value::Object(props),
            })
            .into_iter()
            .chain(self.value_menu_correction())
            .collect()
    }

    /// The menu of the take's value ruler, where the window has one.
    fn value_menu_correction(&self) -> Option<Correction> {
        let shown = &self.file.presentation;
        let menu = crate::samples::value_menu(&shown.layers, &shown.edit_layer);
        self.window_state.value_rulers.0.map(|id| Correction {
            widget: i64::from(id),
            props: json!({ "item_menu": menu }),
        })
    }

    /// What every picture of the take is told of the tool in hand and of the
    /// region selected ([`Self::tooled`]).
    fn picture_corrections(&self) -> Vec<Correction> {
        self.pictures()
            .map(|widget| Correction {
                widget: i64::from(widget),
                props: Value::Object(self.tooled(widget)),
            })
            .collect()
    }

    /// **The three views**, each with its verb and the icon the button that
    /// goes round them shows while it stands.
    const VIEWS: [(Views, &'static str, &'static str); 3] = [
        (Views::Waveform, "view_wave", "audio-waveform"),
        (
            Views::Spectrogram,
            "view_spectrogram",
            "chart-no-axes-column",
        ),
        (Views::Stacked, "view_both", "rows-2"),
    ];

    /// Where the view shown is among [`Self::VIEWS`].
    fn view_at(&self) -> usize {
        let shown = self.file.presentation.views;
        let at = Self::VIEWS.iter().position(|view| view.0 == shown);
        at.unwrap_or(0)
    }

    /// The icon of the view shown.
    fn view_icon(&self) -> &'static str {
        Self::VIEWS[self.view_at()].2
    }

    fn layer_verb(&mut self, verb: &str, request: &Value) -> Result<Outcome, String> {
        let verb = match verb {
            "next_view" => Self::VIEWS[(self.view_at() + 1) % Self::VIEWS.len()].1,
            verb => verb,
        };
        let next = match verb {
            "layers" => match request.get("stack") {
                Some(stack) => Stack::checked(stack)?,
                None => self.file.presentation.layers.clone(),
            },
            // The two alternatives in the take's lane, and both stacked: the
            // waveform in the take's lane over the spectrogram's own.
            "view_wave" | "view_both" => self.file.presentation.waveform()?,
            "view_spectrogram" => Stack::checked(&json!(["spectrogram"]))?,
            // the level inside the peaks, on or off: the other way with
            // nothing said, and kept for the next view of the waveform where
            // what is drawn is none
            "view_rms" => {
                let on = request
                    .get("on")
                    .and_then(Value::as_bool)
                    .unwrap_or(!self.file.presentation.rms);
                self.file.presentation.rms = on;
                let layers = &self.file.presentation.layers;
                match (layers.shows("peak"), on) {
                    (false, _) => layers.clone(),
                    (true, true) => layers.edit("rms", "show_layer", None)?,
                    (true, false) if layers.holds("rms") => {
                        layers.edit("rms", "hide_layer", None)?
                    }
                    (true, false) => layers.clone(),
                }
            }
            _ => self.file.presentation.layers.edit(
                request
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                verb,
                request.get("alpha").and_then(Value::as_f64),
            )?,
        };
        // a stack written by hand says whether the waveform shows its level
        if next.shows("peak") {
            self.file.presentation.rms = next.shows("rms");
        }
        self.file.presentation.layers = next;
        let before = self.file.presentation.views;
        self.file.presentation.views = match verb {
            "view_wave" => Views::Waveform,
            "view_spectrogram" => Views::Spectrogram,
            "view_both" => Views::Stacked,
            _ => self.file.presentation.views,
        };
        Ok(Outcome {
            turn: Kind::Route,
            restructure: before.lanes() != self.file.presentation.views.lanes(),
            layers: Some(self.layers()),
            answer: Some(conversation::answer(0, 0, None, self.layer_corrections())),
            ..Outcome::default()
        })
    }

    /// **The takes this editor cannot let go of**: the one it opened, which is
    /// the caller's, and every take the list reads now.
    pub fn rooted(&self) -> Vec<SourceId> {
        if !self.open_files.open {
            return Vec::new();
        }
        let mut out = self.file.rooted();
        out.extend(
            self.open_files
                .parked
                .values()
                .flat_map(|file| file.rooted()),
        );
        out
    }

    /// Scope remote references to this endpoint incarnation.
    pub(crate) fn set_server(&mut self, server: crate::application::resources::ServerInstance) {
        self.window_state.server = server;
    }

    /// **The files to delete now that nothing names `source`**: a render of
    /// this editor's that no open file's list reads any more (the history
    /// that let go of it said so), its peaks and the spectral summary beside
    /// them. Nothing for a file the user
    /// owns, or one a list still reads.
    pub(crate) fn release(&mut self, source: SourceId) -> Vec<String> {
        // a take a history entry named, kept for it
        if self.window_state.shared.let_go_take(source.0) {
            return Vec::new();
        }
        if self.rooted().contains(&source) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for file in std::iter::once(&mut self.file).chain(self.open_files.parked.values_mut()) {
            if let Some(gone) = file.sources.remove(&source) {
                file.rates.remove(&source);
                if gone.render && !out.contains(&gone.path) {
                    let spectra = sources::spectra_beside(&gone.peaks, &self.window_state.analyses);
                    out.push(gone.path);
                    out.push(gone.peaks);
                    out.extend(spectra);
                }
            }
        }
        out
    }

    /// **Saving: the take as the edits have left it, written where it belongs**,
    /// its markers as the file's cue points.
    ///
    /// With no `to` it is written **over the file the take was opened
    /// from**. With a `to` it is a save-as, which a later save then writes
    /// over. The list is rendered
    /// into the file through its parts, so what lands is exactly what is
    /// heard (`renders::consolidate`).
    ///
    /// **A file a take reads is never written while it is read**, this
    /// editor's or another's of the context: the take is rendered into the
    /// working folder, and the render takes the file's place, the file kept
    /// there and every list naming it where it now is ([`Step::Replace`]). So
    /// an undo past the save still has the frames it reads, and so does a take
    /// it was pasted into. A file open in another window is not saved over at
    /// all.
    fn save_steps(
        &mut self,
        to: Option<String>,
        written: &format::Written,
    ) -> Result<(Vec<Step>, Vec<Moved>), String> {
        let format = written.format.as_str();
        let path = self.save_target(to, format)?;
        let frames = self.length();
        let mut moved = Vec::new();
        // the file the take was opened from is gone: what it held goes where
        // the take is worked on, and is read there from now on
        let back = self.put_back_aside(self.file.id, &mut moved)?;
        let list = self.render_list(0, frames)?;
        let elsewhere = self.window_state.shared.elsewhere();
        if let Some(why) = elsewhere.refuses(&path) {
            return Err(why);
        }
        let read = (self.file.sources.iter())
            .chain(elsewhere.read.iter().map(|(id, source)| (id, source)))
            .filter(|(_, source)| same_file(&source.path, &path))
            .map(|(id, source)| (*id, source.clone()))
            .collect::<Vec<_>>();
        let mut steps = if !read.is_empty() {
            let held = format!(
                "{}/{}-{}-replaced.w64",
                self.workspace()?,
                self.file.id.0,
                self.file.next_revision + 1
            );
            let fresh = format!("{held}.saving");
            let out = renders::Output {
                path: fresh.clone(),
                peaks: sources::peaks_beside(&fresh),
                statistics: String::new(),
                format: format.into(),
                label: renders::operation("save"),
            };
            // The list reads the file it replaces where it now is: the
            // source keeps its id, so every list the history holds reads the
            // moved file too, and it is a render of this editor's from now
            // on, which goes when nothing names it.
            for (id, mut source) in read {
                let from = std::mem::replace(&mut source.path, held.clone());
                source.peaks = sources::peaks_beside(&held);
                source.render = true;
                if let Some(own) = self.file.sources.get_mut(&id) {
                    *own = source.clone();
                }
                moved.push((id, from, source));
            }
            let mut steps = vec![written.made(renders::consolidate(&list, &out))];
            steps.extend(self.mark_step(&fresh, written.rate));
            steps.push(Step::Replace {
                from: fresh,
                to: path.clone(),
                held,
            });
            steps
        } else {
            let mut steps = vec![written.made(self.write_step(&list, &path, format, "save"))];
            steps.extend(self.mark_step(&path, written.rate));
            steps
        };
        steps.splice(0..0, back);
        self.file.target = path;
        Ok((steps, moved))
    }

    /// **The file on disk the open file `of` reads, once it is gone**: the
    /// step that puts what it held in the working folder, and every list that
    /// names it reading it there from now on, by the rule of a file a save
    /// takes the place of. None while the file is there, for a take that does
    /// not read it, and where nothing holds what it had.
    fn put_back_aside(
        &mut self,
        of: FileId,
        moved: &mut Vec<Moved>,
    ) -> Result<Option<Step>, String> {
        let elsewhere = self.window_state.shared.elsewhere();
        let folder = self.workspace().map(str::to_string);
        let file = if of == self.file.id {
            &mut self.file
        } else if let Some(parked) = self.open_files.parked.get_mut(&of) {
            parked
        } else {
            return Ok(None);
        };
        let Some(disk) = &file.disk else {
            return Ok(None);
        };
        let gone = disk.look() == crate::on_disk::Found::Gone;
        let Some(kept) = disk.kept().filter(|kept| gone && kept.holds()).cloned() else {
            return Ok(None);
        };
        let from = disk.path().to_string();
        let read: Vec<_> = (file.sources.iter())
            .chain(elsewhere.read.iter().map(|(id, source)| (id, source)))
            .filter(|(_, source)| same_file(&source.path, &from))
            .map(|(id, source)| (*id, source.clone()))
            .collect();
        if read.is_empty() {
            return Ok(None);
        }
        let held = format!(
            "{}/{}-{}-gone.{}",
            folder?,
            file.id.0,
            file.next_revision + 1,
            (std::path::Path::new(&from).extension())
                .and_then(|extension| extension.to_str())
                .unwrap_or("wav")
        );
        for (id, mut source) in read {
            let was = std::mem::replace(&mut source.path, held.clone());
            source.render = true;
            if let Some(own) = file.sources.get_mut(&id) {
                *own = source.clone();
            }
            moved.push((id, was, source));
        }
        Ok(Some(Step::PutBack { path: held, kept }))
    }

    /// **What every open file gone from the disk held, kept in the working
    /// folder**, where the takes go on reading it: they are edited, played and
    /// saved as before. What a window does with files gone when they are not
    /// saved again where they were.
    pub(super) fn set_aside(&mut self, out: &mut Outcome) {
        let open: Vec<FileId> = std::iter::once(self.file.id)
            .chain(self.open_files.parked.keys().copied())
            .collect();
        let mut moved = Vec::new();
        for file in open {
            // with no working folder there is nowhere, and an edit says so
            if let Ok(Some(step)) = self.put_back_aside(file, &mut moved) {
                out.planned_steps.push(step);
            }
        }
        for (id, from, source) in moved {
            self.window_state.shared.moved(id, &from, &source);
            // nothing reads it until it is there
            self.window_state.gone.insert(source.path);
        }
    }

    /// **What writing the take in `format` cuts**, in the words the status bar says: a
    /// depth of integers holds nothing past full scale, so what is louder is
    /// written at it. Read off the peaks the window draws, and nothing for a
    /// format of floats.
    fn cut_by(&self, format: &str) -> Option<String> {
        use clausters_core::analysis::{envelope::Envelope, peaks::MultiPyramid};
        if !format.starts_with("int") {
            return None;
        }
        let list = self.render_list(0, self.length()).ok()?;
        let mut held = std::collections::HashMap::new();
        let loudest = list.parts.iter().fold(0.0f32, |loudest, part| {
            let peaks = held.entry(part.path.as_str()).or_insert_with(|| {
                let source = self.file.sources.values().find(|s| s.path == part.path)?;
                MultiPyramid::read_cache(&source.peaks).ok()?
            });
            let from = part.start as f64;
            let to = from + part.frames as f64 * part.source_rate / list.rate;
            let peak = peaks.as_ref().map(|p| Envelope::of(p, from, to).peak());
            loudest.max(peak.unwrap_or(0.0))
        });
        crate::kinds::cut_at_full_scale(f64::from(loudest), format)
    }

    /// **The step that writes the take's markers into the file at `path`**
    /// a save has just written at `rate`, as its cue points; none for a take with no
    /// markers.
    fn mark_step(&self, path: &str, rate: f64) -> Option<Step> {
        let points = self.cue_points(rate);
        (!points.is_empty()).then(|| Step::Mark {
            path: path.to_string(),
            points,
        })
    }

    /// **The step that writes the take, as `list` reads it, to `path`** in
    /// `format`: a save's where it moves no file, and a read's, which is
    /// written under the operation `label`.
    pub(super) fn write_step(
        &self,
        list: &renders::List,
        path: &str,
        format: &str,
        label: &str,
    ) -> Step {
        let out = renders::Output {
            path: path.to_string(),
            peaks: String::new(),
            statistics: String::new(),
            format: format.into(),
            label: renders::operation(label),
        };
        renders::consolidate(list, &out)
    }

    /// **Where a save writes**, `to` or the file the take was opened from,
    /// checked: a known format, and a path.
    pub(super) fn save_target(&self, to: Option<String>, format: &str) -> Result<String, String> {
        let to = to.unwrap_or_else(|| self.file.target.clone());
        if !super::dialogs::writes(format) {
            return Err(super::dialogs::not_written(format));
        }
        if to.is_empty() {
            return Err("a file is saved under a path".into());
        }
        Ok(to)
    }

    /// The file a save writes over; empty for a file not named yet.
    pub fn target(&self) -> &str {
        &self.file.target
    }

    /// **Opening: the file read for its peaks.**
    ///
    /// Nothing of the file is read but its header (the caller's, before the
    /// editor exists) and, once, its samples into its peaks, which are kept in
    /// the working folder: the file measured in blocks ([`Step::Measure`]). A new file
    /// is written as silence first.
    pub fn open(&mut self) -> Result<Value, String> {
        self.open_steps().map(|steps| steps_json(&steps))
    }

    fn open_steps(&mut self) -> Result<Vec<Step>, String> {
        let mut steps = Vec::new();
        let opened = self
            .file
            .opened
            .and_then(|id| self.file.sources.get(&id).cloned());
        let silence = std::mem::take(&mut self.file.silence);
        // a file decoded once is not again: one opened from what a program
        // left has its samples in the folder it left
        let from = self.file.decoded_from.clone();
        if let (Some(from), Some(file)) = (from, opened.as_ref())
            && !clausters_core::platform::files::exists(&file.path)
        {
            let out = renders::Output {
                path: file.path.clone(),
                peaks: file.peaks.clone(),
                statistics: String::new(),
                format: "float".into(),
                label: renders::operation("open_file"),
            };
            steps.push(renders::decode(
                &from,
                file.channels,
                file.frames,
                file.rate,
                &out,
            ));
            return Ok(steps);
        }
        if let (true, Some(file)) = (silence, opened.as_ref()) {
            let out = renders::Output {
                path: file.path.clone(),
                peaks: file.peaks.clone(),
                statistics: String::new(),
                format: "float".into(),
                label: renders::operation("new_file"),
            };
            steps.push(renders::silence(
                file.frames,
                file.channels,
                file.rate,
                &out,
            ));
            return Ok(steps);
        }
        if let Some(file) = opened.filter(|f| f.frames > 0) {
            steps.push(measured(&file, &renders::operation("open_file")));
        }
        Ok(steps)
    }

    /// **The list the window draws**: the take's parts as they are held,
    /// handed to the host by reference ([`shared::Shared::say`]) and named here by
    /// the number it is kept under, with its shape -- so what an edit tells
    /// the window is the same few bytes whatever the take's length -- and
    /// with the file it is the take of, which says an edit from another file.
    pub(crate) fn segments(&self) -> Value {
        let list = self.file_list(&self.file.contents.parts);
        let frames = list.tree.frames();
        json!({"shared": self.window_state.shared.say(list), "channels": self.file.channels,
               "sample_rate": self.file.rate, "frames": frames, "take": self.file.id.0})
    }

    /// **`tree` as its readers read it**, over the files of this file's
    /// table it names.
    pub(crate) fn file_list(&self, tree: &parts::Tree) -> parts::FileList {
        sources::file_list(tree, &self.file.sources, self.file.channels, self.file.rate)
    }

    /// **The window**, numbered with the take widget's id, drawing the list.
    ///
    /// `meter` is the id the level meter is drawn under. The meter is part
    /// of the window from the start, whatever the file's work: until a
    /// playback says where it writes ([`Self::set_meters`]) it reads no bus,
    /// and the answer that says so corrects it (`Self::meter_corrections`).
    pub fn window(&mut self, widget: i32, meter: Option<i32>) -> Value {
        self.window_state.widget = Some(widget);
        let (bus, channels) = self
            .window_state
            .meters
            .unwrap_or((-1, self.file.channels as usize));
        let meter = meter.filter(|_| self.open_files.open).map(|id| MeterAt {
            widget: id,
            bus,
            channels,
            file: self.file.id.0,
        });
        // only a meter the window draws is corrected afterwards
        self.window_state.meter_widget = meter.map(|m| m.widget);
        let segments = self.segments();
        let spectrogram = self.window_state.settings.props();
        let tooled = |widget: Option<i32>| widget.map(|w| self.tooled(w)).unwrap_or_default();
        let hands = (tooled(Some(widget)), tooled(self.window_state.lane));
        let mut tree = window(&Window {
            channels: self.file.channels,
            layers: &self.file.presentation.layers,
            rate: self.file.rate,
            widget,
            pane: self.window_state.pane,
            cursor: self.file.presentation.cursor,
            playhead_at: self.playhead_anchor(),
            listening: self.listening_controls(),
            brush: crate::audio::spectral::brush_menu(),
            layer: &self.file.presentation.edit_layer,
            title: &self.window_state.title,
            size: self.window_state.size,
            meter,
            bare: self.window_state.bare,
            dialogs: self.window_state.dialogs.dialogs_over(
                dialogs::forms(),
                dialogs::matrix_of(self.file.channels).unwrap_or_default(),
            ),
            folded: &self.folded(),
            edited: &self.chosen().unwrap_or_default(),
            lane: self
                .window_state
                .lane
                .filter(|_| self.file.presentation.views == Views::Stacked),
            empty: !self.open_files.open,
            segments: &segments,
            spectrogram: Some(&spectrogram),
            hands: (&hands.0, &hands.1),
            ruler: self.window_state.ruler,
            unit: self.window_state.ruler_unit,
            follow: self.window_state.follow,
            overview: self.overview(),
            markers: &self.file.contents.markers,
            value_rulers: self.window_state.value_rulers,
            value_unit: self.window_state.value_unit,
            bit_depth: self.bit_depth(),
        });
        self.compose_envelope(&mut tree);
        self.refresh_files();
        self.compose_panels(&mut tree);
        if let Some(root) = tree.as_object_mut() {
            root.insert("ask_close".into(), json!(crate::closing::window_asks(self)));
            if let Some(params) = self.listening_declared() {
                root.insert("params".into(), params);
            }
        }
        tree
    }

    /// **The window's overview**, over the pane or the picture: none while it
    /// is hidden, with no file open, or in a window with no chrome.
    fn overview(&self) -> Option<crate::overview::Overview> {
        let state = &self.window_state;
        let view = state.pane.or(state.widget)?;
        (state.overview && !state.bare && self.open_files.open)
            .then(|| crate::overview::Overview::of(&state.dialogs.ids, view))?
    }

    /// **The panels around the take**: the file list and its inspector on
    /// the left, the spectrogram's settings, the processes' list, the
    /// gain envelope and the markers on the right, each shown as the window says.
    fn compose_panels(&self, tree: &mut Value) {
        use crate::panels::{Edge, Panel, WIDTH};
        let ids = &self.window_state.dialogs.ids;
        let open = self.open_files.open;
        let settings = (self.window_state.settings_visible && open)
            .then(|| self.window_state.settings.contents(ids))
            .flatten()
            .map(|mut contents| {
                contents.extend(crate::preferences::default_button());
                contents
            });
        let panels = [
            Panel::beside(FILES_PANEL, "Files", Edge::Left, WIDTH)
                .fixed()
                .showing(self.files_contents()),
            Panel::beside(SETTINGS_PANEL, settings::TITLE, Edge::Right, WIDTH).showing(settings),
            Panel::beside(
                SPECTRAL_PANEL,
                crate::audio::spectral::TITLE,
                Edge::Right,
                WIDTH,
            )
            .showing(
                (self.window_state.spectral_visible && open)
                    .then(|| {
                        let heard = (self.hearing_region(), self.hearable());
                        let spectral = &self.window_state.spectral;
                        spectral.contents(ids, heard, self.region_rows())
                    })
                    .flatten(),
            ),
            Panel::beside(PROCESSES_PANEL, "Processes", Edge::Right, WIDTH)
                .showing(self.processes_contents()),
            Panel::beside(ENVELOPE_PANEL, envelope::PANEL, Edge::Right, WIDTH)
                .showing(self.envelope_contents()),
            crate::ruler::list::panel(
                ids,
                self.window_state.ruler,
                self.window_state.markers_visible && open,
            ),
            crate::history_list::panel(ids, self.window_state.history_visible && open),
        ];
        crate::panels::dock_work(tree, &[], &panels, ids, false);
    }

    /// The spectrogram's settings.
    pub fn spectrogram(&self) -> &settings::Settings {
        &self.window_state.settings
    }

    /// **Changes the spectrogram's settings** a request names: the pictures
    /// of the take are told their props, and the panel, when it is up, what
    /// it shows.
    pub(super) fn set_spectrogram(&mut self, request: &Value) -> (Option<String>, Vec<Correction>) {
        if let Err(why) = self.window_state.settings.set(request) {
            return (Some(why), Vec::new());
        }
        self.analyzed();
        (None, self.settings_corrections(true))
    }

    /// Notes the analysis the settings come to now among those a take's
    /// summaries may have been made of.
    fn analyzed(&mut self) {
        let analysis = self.window_state.settings.analysis();
        if !self.window_state.analyses.contains(&analysis) {
            self.window_state.analyses.push(analysis);
        }
    }

    /// The analyses a take's summaries may have been made of.
    pub(crate) fn analyses(&self) -> &[clausters_core::analysis::spectra::Analysis] {
        &self.window_state.analyses
    }

    /// **A report from the settings panel**: the setting it changes, and the
    /// pictures told. The panel already shows what the hand did.
    fn settings_event(&mut self, name: &str, value: &Value) -> (Option<String>, Vec<Correction>) {
        let Some(request) = settings::Settings::read(name, value) else {
            return (None, Vec::new());
        };
        if let Err(why) = self.window_state.settings.set(&request) {
            return (Some(why), self.settings_corrections(true));
        }
        self.analyzed();
        (None, self.settings_corrections(false))
    }

    /// What the take's pictures, and the panel when `panel`, are told of the
    /// settings.
    fn settings_corrections(&self, panel: bool) -> Vec<Correction> {
        let props = self.window_state.settings.props();
        let mut corrections: Vec<Correction> = self
            .pictures()
            .map(|widget| Correction {
                widget: i64::from(widget),
                props: props.clone(),
            })
            .collect();
        if panel
            && self.window_state.settings_visible
            && let Some(contents) = self
                .window_state
                .settings
                .contents(&self.window_state.dialogs.ids)
        {
            let mut stack = contents;
            while let Some(node) = stack.pop() {
                if let Some(children) = node["children"].as_array() {
                    stack.extend(children.iter().cloned());
                }
                let Some(id) = node["id"].as_i64() else {
                    continue;
                };
                let shown = ["index", "value"]
                    .iter()
                    .filter_map(|k| node.get(*k).map(|v| (k.to_string(), v.clone())))
                    .collect::<serde_json::Map<_, _>>();
                corrections.push(Correction {
                    widget: id,
                    props: Value::Object(shown),
                });
            }
        }
        corrections
    }

    fn playhead_anchor(&self) -> f64 {
        if self
            .window_state
            .playing
            .is_none_or(|file| file == self.file.id.0)
        {
            0.0
        } else {
            -1.0
        }
    }

    /// **Where the level is read from**: the first control bus the
    /// playback's meter writes and how many there are, or `None`.
    pub fn set_meters(&mut self, meters: Option<(i32, usize)>) {
        self.window_state.meters = meters;
    }

    /// **The meter where the playback writes**: the correction of the
    /// window's meter to the buses it reads, once the playback has said, and
    /// nothing for a window that draws none.
    pub(super) fn meter_corrections(&self) -> Vec<Correction> {
        let (Some(widget), Some((bus, channels))) =
            (self.window_state.meter_widget, self.window_state.meters)
        else {
            return Vec::new();
        };
        vec![Correction {
            widget: i64::from(widget),
            props: json!({"source": self.file.id.0.to_string(), "bus": bus, "channels": channels}),
        }]
    }

    /// **What the space bar plays**, with the loop switch `looping`: from the
    /// selection or the position cursor, to the end of the selection or the
    /// take, and back to the cursor -- or over and over.
    pub fn play(&self, looping: bool) -> Play {
        let (start, pass) = space(
            looping,
            self.file.presentation.selection,
            self.file.presentation.cursor,
            Some(self.length()),
        );
        Play {
            start,
            pass,
            back: self.file.presentation.cursor,
        }
    }

    /// [`Self::play`] under the file's own loop switch.
    pub fn space(&self) -> Play {
        self.play(self.file.presentation.looping)
    }

    /// The span a loop repeats over, as the view stands: the selection, or
    /// the take with none -- what [`space`] says a looping pass covers.
    fn follow(&self, place: bool) -> Option<Follow> {
        match space(
            true,
            self.file.presentation.selection,
            self.file.presentation.cursor,
            Some(self.length()),
        )
        .1
        {
            Pass::Loop { from, to } => Some(Follow { from, to, place }),
            Pass::Until { .. } | Pass::Chain { .. } => None,
        }
    }

    /// **What a history step is put back to** when another structure of the
    /// same step refuses it: the list, and which takes are on disk.
    pub(crate) fn before_step(&self) -> Kept {
        Kept(self.file.contents.clone(), self.file.revision)
    }

    /// Puts back what [`before_step`](Self::before_step) kept.
    pub(crate) fn put_back(&mut self, kept: Kept) {
        self.file.hold(kept.0);
        self.file.revision = kept.1;
        self.file.dirty = self.file.revision != self.file.saved_revision;
    }

    /// **The take a history payload names**: by its revision, kept by the
    /// file; or, from a payload that carries its parts, read from them.
    pub(crate) fn take_named(&self, payload: &Value) -> Option<parts::Take> {
        if let Some(take) = payload.get("take").and_then(Value::as_u64) {
            return self.window_state.shared.take(take);
        }
        parts::Take::read(&Opaque(payload.clone()), &self.rates_in(payload))
    }

    fn keep_visibility(&self, next: &mut parts::Take) {
        // Visibility is view state: walking the edit order restores the curve,
        // not which body the user has chosen to look at since the edit.
        for curve in &mut next.automation {
            if let Some(held) = self
                .file
                .contents
                .automation
                .iter()
                .find(|a| a.id == curve.id)
            {
                curve.visible = held.visible;
            }
        }
    }

    /// **A step of the history, applied**: the list a payload states becomes
    /// the take. Answers whether the payload is a list.
    pub fn apply(&mut self, payload: &Value) -> bool {
        let Some(mut next) = self.take_named(payload) else {
            return false;
        };
        self.keep_visibility(&mut next);
        let was = self.file.hold(next);
        self.window_state.reshaped |= self.file.reshaped(&was);
        self.window_state.restand |= self.file.rerated(&was);
        self.window_state.curve_walked = self.curve_walked(&was);
        if let Some(revision) = payload["contentRevision"].as_u64() {
            self.file.revision = revision;
        } else {
            self.file.next_revision += 1;
            self.file.revision = self.file.next_revision;
        }
        self.file.dirty = self.file.revision != self.file.saved_revision;
        if let Some((_, stands)) = self.step_landing(payload) {
            self.stand_stepped(stands);
        }
        self.keep_on_take(self.file.frames_now(&was));
        self.ensure_envelope();
        true
    }

    /// **Where a step that moves the take's time leaves the cursor and the
    /// selection**: each on the frames it was on. With nothing selected, the
    /// stretch its edit was made over is selected again as it is taken back.
    /// `None` for a step that moves none, which leaves both alone but for a
    /// selection the step before it made, which goes.
    pub(crate) fn step_landing(&self, payload: &Value) -> Option<(Option<Shift>, Stands)> {
        let half = payload.get("edit").unwrap_or(payload);
        let presentation = &self.file.presentation;
        let held = self.held_selection();
        let Some(moved) = half.get("moved").and_then(Shift::read) else {
            return (held != presentation.selection).then_some((None, (presentation.cursor, held)));
        };
        let edge = |i: usize| half["selection"][i].as_u64();
        let selected = match held {
            Some(span) => moved.carried_span(span),
            None => edge(0).zip(edge(1)),
        };
        Some((Some(moved), (moved.carried(presentation.cursor), selected)))
    }

    /// The selection but one the last step of the history made.
    fn held_selection(&self) -> Option<(u64, u64)> {
        let presentation = &self.file.presentation;
        presentation
            .selection
            .filter(|span| presentation.stepped != Some(*span))
    }

    /// Stands where a step of the history lands ([`Self::step_landing`]).
    pub(super) fn stand_stepped(&mut self, (at, selected): Stands) {
        let made = self.held_selection().is_none();
        self.stand_at(at, selected);
        self.file.presentation.stepped = selected.filter(|_| made);
    }

    /// The position cursor at `at` with `selected` selected: the band of a
    /// spectral selection stays with a stretch that does.
    pub(super) fn stand_at(&mut self, at: u64, selected: Option<(u64, u64)>) {
        let presentation = &mut self.file.presentation;
        presentation.cursor = at;
        if presentation.selection != selected {
            presentation.selection = selected;
            presentation.region = None;
        }
    }

    /// **One message from the host**, read and answered ([`turn::turn`]).
    pub fn event(&mut self, event: &Event, version: i64) -> Outcome {
        let outcome = turn::turn(self, event, version);
        if outcome.changed {
            self.file.dirty = self.file.revision != self.file.saved_revision;
        }
        outcome
    }

    /// **The widgets that draw the take**: the view in its lane and, stacked,
    /// the spectrogram's lane under it.
    pub(super) fn pictures(&self) -> impl Iterator<Item = i32> + '_ {
        self.window_state.widget.into_iter().chain(
            self.window_state
                .lane
                .filter(|_| self.file.presentation.views == Views::Stacked),
        )
    }

    /// **Every picture of the take, read again** ([`resync`]).
    pub(crate) fn reread(&self) -> Vec<Correction> {
        self.pictures()
            .flat_map(|w| self.redrawn(i64::from(w)))
            .collect()
    }

    /// **A picture of the take, told the list it is now**: the host draws
    /// the new list from its files, keeping what it drew until the new one
    /// has come.
    fn redrawn(&self, widget: i64) -> Vec<Correction> {
        vec![Correction {
            widget,
            props: json!({"segments": self.segments()}),
        }]
    }

    /// **Every widget of the window, corrected** -- what a history step leaves
    /// behind.
    pub fn resync_all(&mut self, version: i64) -> Answer {
        let mut corrections = self.reread();
        corrections.extend(self.envelope_corrections());
        corrections.extend(self.marker_corrections());
        // the list's mark of unsaved work, and what the inspector reads
        corrections.extend(self.files_corrections());
        corrections.extend(self.inspector_corrections());
        conversation::answer(0, version, None, corrections)
    }

    /// Answers the stamp a [`Kind::Step`] carried, once the caller has walked.
    pub fn acknowledge(&self, seq: i64, version: i64, reason: Option<String>) -> Answer {
        conversation::answer(seq, version, reason, Vec::new())
    }

    fn secs_at(&self, units: f64) -> f64 {
        samples_to_secs(units.round() as i64, self.file.rate)
    }

    /// The frame of the take at `secs`, clamped to it.
    fn frame_at(&self, secs: f64) -> u64 {
        (secs_to_samples(secs, self.file.rate).max(0) as u64).min(self.length())
    }

    /// **The time range, set by the caller** -- `[start, end]` in seconds, or
    /// `None` -- as a sweep leaves it: what the space bar plays. Answers the
    /// band the window draws, `(sel_start, sel_len)` in frames.
    pub fn set_span(&mut self, span: Option<(f64, f64)>) -> (u64, u64) {
        self.file.presentation.selection = span
            .map(|(a, b)| (self.frame_at(a), self.frame_at(b)))
            .filter(|(a, b)| b > a);
        self.file
            .presentation
            .selection
            .map_or((0, 0), |(a, b)| (a, b - a))
    }

    /// Where the position cursor stands, in seconds.
    pub(crate) fn cursor_secs(&self) -> f64 {
        self.secs_at(self.file.presentation.cursor as f64)
    }

    /// **The position cursor, placed by the caller** at `secs`, as a click on
    /// the ruler places it. Answers its frame, where a stopped playback cues.
    pub fn set_cursor(&mut self, secs: f64) -> u64 {
        let frame = self.frame_at(secs);
        self.file.presentation.cursor = frame;
        frame
    }
}

/// What `widget` should be drawing: read the take again.
fn resync(widget: i64) -> Vec<Correction> {
    let Ok(id) = i32::try_from(widget) else {
        return Vec::new();
    };
    vec![Correction {
        widget,
        props: Value::Object(props(id)),
    }]
}

/// The domain an audio editor's structure is registered under.
pub const DOMAIN: &str = PARTS;

mod actions;
mod alone;
mod channels;
mod format;
pub use format::FileFormat;
mod door;
mod envelope;
mod in_hand;
mod kept;
mod level;
mod listening;
pub use alone::Use;
pub use in_hand::InHand;
mod gestures;
mod markers;
pub mod preferences;
pub mod process;
mod region;

mod files;
/// Typed two-phase audio operations.
pub mod operations;
pub(crate) mod sources;
pub(crate) use door::call_value;
pub(crate) use door::{FileAt, open_paths, reads_in_place, refusal, turns};
pub use door::{call_json, new_json};
pub(crate) use sources::{peaks_beside, peaks_for_opened, spectra_beside};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod layer_tests {
    use super::*;

    fn call(editor: &mut AudioEditor, value: Value) -> Value {
        serde_json::from_str(&call_json(editor, &value.to_string())).unwrap()
    }

    #[test]
    fn edit_body_calls_and_menu_verbs_correct_the_pane_without_editing_samples() {
        let mut editor =
            new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":1000}"#).unwrap();
        editor.window_state.bare = true;
        let tree = call(&mut editor, json!({"verb":"window","widget":17,"pane":18}));
        assert_eq!(tree["children"][0]["children"][0]["type"], "pane");
        let out = call(
            &mut editor,
            json!({"verb":"layer","name":"placement","version":4}),
        );
        assert_eq!(out["answer"]["corrections"][0]["widget"], 18);
        assert_eq!(
            out["answer"]["corrections"][0]["props"]["layer"],
            "placement"
        );
        assert_eq!(out["answer"]["docVersion"], 4);
        assert_eq!(
            call(&mut editor, json!({"verb":"layer","name":"take"}))["layer"],
            "take"
        );
        assert!(
            call(&mut editor, json!({"verb":"layer","name":"points"}))
                .get("error")
                .is_some()
        );
        assert_eq!(call(&mut editor, json!({"verb":"layer"}))["layer"], "take");
        assert_eq!(editor.length(), 1000);
        assert_eq!(editor.layers(), json!(["peak", "rms"]));
    }

    /// **The working folder gone, the window back**: the peaks of a file
    /// still there are measured again, the folder made again; a render the
    /// take reads went for good, said once, and an operation over it
    /// refuses with why.
    #[test]
    fn a_window_back_measures_what_went_and_says_a_render_once() {
        let dir = std::env::temp_dir().join(format!("clausters-came-back-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("take.wav").to_string_lossy().into_owned();
        std::fs::write(&wav, b"a file that is there").unwrap();
        let work = dir.join("work").to_string_lossy().into_owned();
        let mut editor =
            new_json(&json!({"path": wav, "workspace": work, "frames": 1000}).to_string()).unwrap();
        let render = editor.add_source(FileSource {
            path: format!("{work}/1-2-reversed-0.w64"),
            peaks: format!("{work}/1-2-reversed-0.peaks"),
            frames: 1000,
            channels: 1,
            rate: 48_000.0,
            render: true,
            version: 0,
        });
        editor.file.contents.parts =
            parts::Tree::from_parts(&[part(render, 0, 1000)], &editor.rates_of()).unwrap();
        let mut out = Outcome::default();
        let said = editor.came_back(&mut out).expect("the render said");
        assert!(said.ends_with(GONE) && said.contains("take"), "{said}");
        assert_eq!(out.planned_steps.len(), 1, "the peaks of the file opened");
        assert!(
            std::path::Path::new(&work).is_dir(),
            "the folder made again"
        );
        assert_eq!(editor.render_list(0, 1000).unwrap_err(), GONE);
        let mut again = Outcome::default();
        assert_eq!(editor.came_back(&mut again), None, "said once");
        // the test's own folder
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn presets_correct_the_open_picture_without_editing_the_take() {
        let mut editor =
            new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":1000}"#).unwrap();
        editor.window(17, None);
        for verb in ["view_spectrogram", "view_both", "view_wave"] {
            let out = call(&mut editor, json!({"verb":verb,"version":8}));
            assert_eq!(out["turn"], "route");
            assert_eq!(out["changed"], false);
            assert_eq!(out["answer"]["docVersion"], 8);
            assert_eq!(out["answer"]["corrections"][0]["widget"], 17);
            let stack = Stack::checked(&out["layers"]).unwrap();
            assert_eq!(
                out["answer"]["corrections"][0]["props"]["layers"],
                stack.to_wire()
            );
            assert!(stack.axis_domain().is_ok());
        }
        assert_eq!(editor.length(), 1000);
    }

    #[test]
    fn object_layers_and_their_settings_survive_changes_and_refusals() {
        let mut editor =
            new_json(r#"{"layers":["spectrogram",{"draw":"peak","y":"box","alpha":0.4}]}"#)
                .unwrap();
        call(&mut editor, json!({"verb":"hide_layer","name":"peak"}));
        assert_eq!(editor.layers()[1]["visible"], false);
        call(&mut editor, json!({"verb":"show_layer","name":"peak"}));
        assert_eq!(editor.layers()[1]["alpha"], 0.4);
        assert_eq!(editor.layers()[1]["y"], "box");
        let before = editor.layers();
        let out = call(
            &mut editor,
            json!({"verb":"layers","stack":["spectrogram","peak"]}),
        );
        assert!(out["error"].as_str().unwrap().contains("different domains"));
        assert_eq!(editor.layers(), before);
        assert!(
            call(
                &mut editor,
                json!({"verb":"layer_alpha","name":"peak","alpha":2})
            )
            .get("error")
            .is_some()
        );
        assert_eq!(editor.layers(), before);
        call(&mut editor, json!({"verb":"solo_layer","name":"peak"}));
        assert_eq!(editor.layers()[1]["solo"], true);
        call(&mut editor, json!({"verb":"solo_layer","name":"peak"}));
        assert_eq!(editor.layers(), before);
    }

    /// **A take's time ruler is under it**, the mirror of the multitrack's:
    /// the last of the take's column, its marks facing up, the views over it
    /// drawing no strip of their own; it counts seconds or samples, and bars
    /// and beats are refused with why, since a take has no tempo.
    #[test]
    fn a_take_s_ruler_is_under_it_and_counts_seconds_or_samples() {
        let mut editor =
            new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":1000,"window":90}"#)
                .unwrap();
        let tree = call(
            &mut editor,
            json!({"verb":"window","widget":17,"pane":18,"ruler":21}),
        );
        let text = tree.to_string();
        assert!(text.contains("\"type\":\"field\""), "{text}");
        let column = &crate::panels::work_in(&tree).unwrap()["children"];
        let last = column.as_array().unwrap().last().unwrap();
        assert_eq!(last["id"], 21, "{tree}");
        assert_eq!(
            last["axes"]["x"]["dir"], "up",
            "the mirror, facing the take"
        );
        assert_eq!(last["axes"]["x"]["unit"], "time");
        assert_eq!(
            column[0]["axes"]["x"]["strip"], false,
            "no strip of its own"
        );
        // the window's verb, on the window (90)
        let verb = |tag: &str| Event {
            addr: "/gui_event".into(),
            args: vec![json!(90), json!(7), json!(0), json!(tag)],
        };
        let out = editor.event(&verb("ruler_beats"), 3);
        let told = serde_json::to_string(&out.answer).unwrap();
        assert!(told.contains("no tempo"), "{told}");
        let out = editor.event(&verb("ruler_samples"), 3);
        assert!(out.restructure, "the window is drawn again");
        let tree = call(
            &mut editor,
            json!({"verb":"window","widget":17,"pane":18,"ruler":21}),
        );
        let column = &crate::panels::work_in(&tree).unwrap()["children"];
        assert_eq!(
            column.as_array().unwrap().last().unwrap()["axes"]["x"]["unit"],
            "samples"
        );
        assert_eq!(column[0]["axes"]["x"]["unit"], "samples");
    }

    /// **A window drawn again leaves the position cursor where it stands**:
    /// another arrangement of the views states the editor's, where a paste
    /// lands, and not the start of the take.
    #[test]
    fn a_window_drawn_again_states_the_position_cursor() {
        let mut editor = new_json(
            r#"{"path":"/in/take1.wav","workspace":"/work","frames":1000,"rate":1000,"window":90}"#,
        )
        .unwrap();
        let cursor = |editor: &mut AudioEditor| {
            let tree = call(
                editor,
                json!({"verb":"window","widget":17,"pane":18,"lane":19,"ruler":21}),
            );
            let mut open = vec![&tree];
            while let Some(node) = open.pop() {
                if node["id"] == 18 {
                    return node["axes"]["x"]["cursor"].clone();
                }
                open.extend(node["children"].as_array().into_iter().flatten());
            }
            panic!("the window draws no take");
        };
        assert_eq!(cursor(&mut editor), 0.0, "a take opens at its start");
        call(&mut editor, json!({"verb":"locate","at":0.4}));
        assert_eq!(cursor(&mut editor), 400.0);
    }

    /// **The overview stands over the views until the window hides it**: it
    /// shows the pane, the rulers beside it keep their rows, and a window
    /// with no chrome has none.
    #[test]
    fn the_overview_stands_over_the_take_until_it_is_hidden() {
        let mut editor =
            new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":1000,"window":90}"#)
                .unwrap();
        let tree = |editor: &mut AudioEditor| {
            call(
                editor,
                json!({"verb":"window","widget":17,"pane":18,"ruler":21,"valueRuler":22,
                    "dialogs":{"overview":50}}),
            )
        };
        let named = |tree: &Value| tree.to_string().matches("\"overviews\":18").count();
        let shown = tree(&mut editor);
        assert_eq!(named(&shown), 1);
        let column = &crate::panels::work_in(&shown).unwrap()["children"][0]["children"];
        assert_eq!(column[0]["id"], 50, "over the pane: {column}");
        let slot = json!({"type": "layout", "h": crate::overview::HEIGHT}).to_string();
        assert!(shown.to_string().contains(&slot), "the rulers' slot");
        let verb = Event {
            addr: "/gui_event".into(),
            args: vec![json!(90), json!(7), json!(0), json!("overview")],
        };
        assert_eq!(
            editor.actions(0, Default::default(), false, false, false, false)["overview"].checked,
            Some(true)
        );
        let out = editor.event(&verb, 1);
        assert!(out.restructure && out.record.is_none(), "no edit");
        assert_eq!(
            editor.actions(0, Default::default(), false, false, false, false)["overview"].checked,
            Some(false)
        );
        let hidden = tree(&mut editor);
        assert_eq!(named(&hidden), 0);
        assert!(!hidden.to_string().contains(&slot));
        editor.event(&verb, 1);
        editor.window_state.bare = true;
        assert_eq!(named(&tree(&mut editor)), 0, "no chrome, no overview");
    }

    /// **The value ruler counts as the window chooses**: an amplitude's unit
    /// is told to the take in place, a frequency's scale is the
    /// spectrogram's setting, both checked as they stand, and the ruler's
    /// menu is always of what is on the vertical it rules.
    #[test]
    fn the_value_ruler_counts_as_the_window_chooses() {
        let mut editor =
            new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":1000,"window":90}"#)
                .unwrap();
        call(
            &mut editor,
            json!({"verb":"window","widget":17,"pane":18,"ruler":21,"valueRuler":22}),
        );
        let said = |editor: &mut AudioEditor, tag: &str| {
            let event = Event {
                addr: "/gui_event".into(),
                args: vec![json!(90), json!(7), json!(0), json!(tag)],
            };
            let out = editor.event(&event, 1);
            assert!(!out.restructure && out.record.is_none(), "{tag}: no edit");
            let told = serde_json::to_value(out.answer).unwrap()["corrections"].clone();
            move |widget: i64, key: &str| {
                let all = told.as_array().unwrap();
                all.iter()
                    .filter(|c| c["widget"] == widget)
                    .find_map(|c| c["props"].get(key).cloned())
                    .unwrap_or_default()
            }
        };
        let checked = |editor: &AudioEditor, verb: &str| {
            editor.actions(0, Default::default(), false, false, false, false)[verb].checked
        };
        assert_eq!(checked(&editor, "amplitude_norm"), Some(true));
        assert_eq!(said(&mut editor, "amplitude_db")(17, "ruler_y"), "db");
        assert_eq!(checked(&editor, "amplitude_norm"), Some(false));
        assert_eq!(checked(&editor, "amplitude_db"), Some(true));

        // the spectrogram's: another menu, and no amplitude's unit
        let told = said(&mut editor, "view_spectrogram");
        assert_eq!(told(17, "ruler_y"), Value::Null);
        assert!(told(22, "item_menu").to_string().contains("frequency_mel"));
        assert_eq!(said(&mut editor, "frequency_mel")(17, "freq_scale"), "mel");
        assert_eq!(editor.spectrogram().scale, "mel");
        assert_eq!(checked(&editor, "frequency_mel"), Some(true));
        assert_eq!(
            said(&mut editor, "amplitude_percent")(17, "ruler_y"),
            Value::Null
        );

        // and the waveform again, in the unit chosen meanwhile
        let told = said(&mut editor, "view_wave");
        assert_eq!(told(17, "ruler_y"), "percent");
        assert!(told(22, "item_menu").to_string().contains("amplitude_db"));
    }

    /// **A take's views follow the playing cursor as the window chooses**:
    /// the verb is the window's, needs no file and draws the window again
    /// with the mode stated on its time ruler.
    #[test]
    fn a_take_s_views_follow_the_cursor_as_the_window_chooses() {
        let mut editor =
            new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":1000,"window":90}"#)
                .unwrap();
        let ruler = |editor: &mut AudioEditor| {
            let tree = call(
                editor,
                json!({"verb":"window","widget":17,"pane":18,"ruler":21}),
            );
            let column = &crate::panels::work_in(&tree).unwrap()["children"];
            column.as_array().unwrap().last().unwrap()["axes"]["x"]["follow"].clone()
        };
        assert_eq!(ruler(&mut editor), "off");
        assert!(is_window_s("follow_page"), "a window with no file has it");
        let verb = Event {
            addr: "/gui_event".into(),
            args: vec![json!(90), json!(7), json!(0), json!("follow_page")],
        };
        let out = editor.event(&verb, 3);
        assert!(out.restructure, "the window is drawn again");
        assert!(out.record.is_none(), "no edit");
        assert_eq!(ruler(&mut editor), "page");
        let actions = editor.actions(0, Default::default(), false, false, false, false);
        assert_eq!(actions["follow_page"].checked, Some(true));
    }

    #[test]
    fn menu_events_use_the_same_preset_and_keep_the_stamp() {
        let mut editor =
            new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":1000,"window":90}"#)
                .unwrap();
        editor.window(17, None);
        let event = Event {
            addr: "/gui_event".into(),
            args: vec![json!(17), json!(7), json!(0), json!("view_both")],
        };
        let out = editor.event(&event, 3);
        assert_eq!(out.layers, Some(json!(["peak", "rms"])));
        assert!(out.restructure, "the stacked views add a lane");
        let answer = serde_json::to_value(out.answer.unwrap()).unwrap();
        assert_eq!(answer["seq"], 7);
        assert_eq!(answer["docVersion"], 3);
    }

    /// **The two views are alternatives in one lane, or stacked in two**,
    /// never superposed: the stacked window holds the take's lane, with its
    /// pane and the gain curve in it, over the spectrogram's own lane on the
    /// same axis, which carries the time ruler. Moving between one lane and
    /// two redefines the window; between the alternatives, a prop does.
    #[test]
    fn the_views_are_alternatives_in_a_lane_or_stacked_lanes() {
        let mut editor =
            new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":1000}"#).unwrap();
        editor.window_state.bare = true;
        let window = |editor: &mut AudioEditor| {
            call(
                editor,
                json!({"verb":"window","widget":17,"pane":18,"envelope":19,"lane":20}),
            )
        };
        let one = window(&mut editor);
        assert_eq!(
            one["children"][0]["children"][0]["type"], "pane",
            "one lane"
        );
        let out = call(&mut editor, json!({"verb":"view_spectrogram"}));
        assert_eq!(out["restructure"], Value::Null, "an alternative is a prop");
        let out = call(&mut editor, json!({"verb":"view_both"}));
        assert_eq!(out["restructure"], true);
        let corrected: Vec<_> = editor.reread().iter().map(|c| c.widget).collect();
        assert_eq!(corrected, [17, 20], "both pictures read the take again");
        let two = window(&mut editor);
        let lanes = crate::panels::work_in(&two).unwrap();
        assert_eq!(lanes["type"], "layout");
        let (pane, lane) = (&lanes["children"][0], &lanes["children"][1]);
        assert_eq!(pane["id"], 18);
        assert_eq!(
            pane["axes"]["x"]["ruler"], false,
            "the ruler is the bottom lane's"
        );
        assert_eq!(pane["children"][0]["measure"], "peak rms");
        assert_eq!(
            pane["children"][1]["id"], 19,
            "the envelope stays over the take"
        );
        assert_eq!(lane["id"], 20);
        assert_eq!(lane["link"], 18, "on the take's axis");
        assert_eq!(lane["measure"], "spectrogram");
        assert_eq!(lane["editable"], false);
        let out = call(&mut editor, json!({"verb":"view_wave"}));
        assert_eq!(out["restructure"], true, "back to one lane");
        assert_eq!(
            crate::panels::work_in(&window(&mut editor)).unwrap()["type"],
            "pane"
        );
    }
}
