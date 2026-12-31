//! **The notes editor, one turn at a time**: what a gesture on the roll does to
//! the sequence, the entry it leaves, and what the window is corrected with.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use clausters_document::events::{self, EventsIntent};
use clausters_document::{EventSequence, Opaque};
use clausters_editing::conversation::{self, Answer, Conversation, Correction};
use clausters_editing::notes::{self as roll, Axis, ColorBy, Editing, Mode, Scope, YDomain};

use super::{Shared, dialogs, display, lists, panel, props, window};
use crate::forms::{self, Said};
use crate::turn::{self, Converse, Event, Kind, Leg, Record};

/// The vocabulary the editor's structure is registered under.
pub const DOMAIN: &str = events::EVENTS;

/// **What one turn came to.**
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// What kind of turn the message was.
    pub turn: Kind,
    /// **Files to open, each in a window of its own**: the ones let go over
    /// the roll, which its holder opens beside this window, left as it is.
    #[serde(skip)]
    pub opens: Vec<String>,
    /// **What to put on the clipboard**, when the turn copied or cut: the
    /// document holding the notes, whole.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clipboard: Option<String>,
    /// What to send the host.
    pub answer: Option<Answer>,
    /// The stamp a [`Kind::Step`] is answered with.
    pub seq: i64,
    /// Whether a [`Kind::Step`] walks forward.
    pub redo: bool,
    /// The state a [`Kind::Step`] goes to, when it names one: how many
    /// entries of the history are done there.
    #[serde(rename = "toState", skip_serializing_if = "Option::is_none")]
    pub to_state: Option<usize>,
    /// The entry to record, when the turn edited the sequence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record: Option<Record>,
    /// **The entry is the next step of the gesture the one before it is of**: a
    /// hand on a field of the inspector ([`crate::parameters::Gestures`]).
    #[serde(skip)]
    pub continuing: bool,
    /// Whether the sequence changed.
    pub changed: bool,
    /// The version after the turn.
    pub version: i64,
    /// What the space bar asks of the playback: `{"looping", "range"}`, when
    /// it was pressed over the window -- `range` the time range a sweep left,
    /// `[start, end]` in beats, or `null`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play: Option<Value>,
    /// **What `L` asks of a pass in progress**: `{"looping", "range"}`, as
    /// for [`Outcome::play`] -- the caller changes the loop of what is playing,
    /// and a stopped playback reads the switch on its next play.
    #[serde(rename = "loop", skip_serializing_if = "Option::is_none")]
    pub relooped: Option<Value>,
    /// **What a transport button asks of the playback** (the play tool's
    /// pause, the stop tool), beside the pass [`Outcome::play`] names for a
    /// play from a stop.
    #[serde(skip)]
    pub transport: Option<crate::transport::Asked>,
    /// Where the position cursor was placed, as a beat of the sequence -- a
    /// click on the roll's ruler. Not an edit: the caller cues a stopped
    /// playback there, and a play starts from it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locate: Option<f64>,
    /// **The time range a sweep left**, when the hand moved it: `[start, end]`
    /// in beats, or `null` once it was cleared. Not an edit: the caller hands
    /// it to the playback, whose span it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<Value>,
    /// **Whether to close the window** ([`crate::closing`]): a close asked of
    /// it, with nothing to lose or nothing to ask in.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub close: bool,
    /// **Whether the window is drawn again** (the panel shown or hidden): the
    /// caller asks for its tree anew, and the host keeps what is its own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restructure: bool,
    /// **The file to save the sequence to**, for a roll that has a file
    /// ([`crate::file`]): whoever drives the editor writes it there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save: Option<String>,
    /// **The window's document to change** (File > New, Open, Close file),
    /// with nothing to lose or once the close form was answered. With a file
    /// to save, the change waits for it to be written.
    #[serde(skip)]
    pub file: Option<crate::closing::FileChange>,
    /// The revision a store confirmed, when the runtime settled one.
    #[serde(skip)]
    pub saved: Option<Box<crate::file::Saved>>,
    /// What the window left its document as, when it let it go.
    #[serde(skip)]
    pub left: Option<Value>,
    /// **A conversion's copy**, `{"sequence", "title"}`: the sequence written
    /// in another format, which the caller opens in a roll of its own. The
    /// sequence this editor edits is not changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub converted: Option<Value>,
}

turn::turned!(Outcome);
crate::file::outcome!(Outcome);

/// **The snap-to-grid switch**, as the window asks for it: a key (G), the
/// View menu's entry, or a client's `verb("snap")`.
pub const SNAP_VERB: &str = "snap";

/// **The monophonic switch**, as the window asks for it: a key (M), the Edit
/// menu's entry, or a client's `monophonic`.
pub const MONOPHONIC_VERB: &str = "monophonic";

/// The verb that arms the roll, or lets it go.
pub const ARM: &str = "arm";

pub use boxed::KEEP_TO_BOX;
pub use mode::NOTATION_MODE;

/// **The roll's file verbs**, answered by a roll that has a file
/// ([`crate::file`]).
pub const FILE_VERBS: &[&str] = &["new_file", "open_file", "save", "save_as", "close_file"];

/// Why a roll whose client keeps its sequence does not save it, as the
/// window's actions say it.
const WRITES_NO_FILE: &str = "this window writes no file";

/// Why a roll over another window's sequence has no file.
const NO_FILE: &str = "this roll is a view of another window's sequence: it has no file of its own";

/// **The conversions**, each into a copy in another format, which opens in a
/// roll of its own: the three MIDI specs, and the sequence.
pub const CONVERSIONS: &[&str] = &[
    "convert_midi1",
    "convert_mpe",
    "convert_midi2",
    "convert_events",
];

/// **The verbs of the roll's view and its writing**: the notation mode, the
/// conversions, then what only that mode answers -- which part, staff or
/// system it shows, the voice it edits, how a part writes its polyphony.
pub const MODE_VERBS: &[&str] = &[
    NOTATION_MODE,
    "convert_midi1",
    "convert_mpe",
    "convert_midi2",
    "convert_events",
    "show_system",
    "show_part",
    "show_staff",
    "staff_up",
    "staff_down",
    "voice_1",
    "voice_2",
    "voice_3",
    "voice_4",
    "color_voice",
    "color_staff",
    "color_part",
    "write_voices",
    "write_ties",
];

/// The verbs only the notation mode answers: [`MODE_VERBS`] past the
/// conversions; the marks a page writes over the selected notes are the editing crate's
/// ([`clausters_editing::notes::notation::ARTICULATIONS`]), and only the
/// notation mode answers them too (`only_in_notation`).
pub const NOTATION_VERBS: &[&str] = &[
    "show_system",
    "show_part",
    "show_staff",
    "staff_up",
    "staff_down",
    "voice_1",
    "voice_2",
    "voice_3",
    "voice_4",
    "color_voice",
    "color_staff",
    "color_part",
    "write_voices",
    "write_ties",
];

/// Whether `verb` is one only the notation mode answers.
fn only_in_notation(verb: &str) -> bool {
    NOTATION_VERBS.contains(&verb)
        || clausters_editing::notes::notation::ARTICULATIONS.contains(&verb)
}

/// **What a roll's window shows**, as it was last told it or a hand left it:
/// what it is corrected with is what differs ([`NotesEditor::moved`]).
#[derive(Clone, Debug, Default)]
struct Told {
    /// What the roll draws.
    roll: roll::Projection,
    /// Whether a hand left the notes others than the rest of it says.
    reordered: bool,
    /// The lists a hand drew over since, which are said whatever they were.
    drawn_over: Vec<&'static str>,
    /// The roll's props beside its lists.
    props: Map<String, Value>,
    /// The props of the ruler and of the list of events, by widget.
    beside: std::collections::BTreeMap<i64, Map<String, Value>>,
}

/// **Where a gesture on a field of the inspector began**: the sequence as it
/// was, and how far the field had moved the notes, where it is a change.
#[derive(Clone, Debug)]
struct Taken {
    sequence: EventSequence,
    moved: Option<f64>,
}

/// **A notes editor**: a shared sequence, the domain its roll is drawn in,
/// and its end of the conversation.
#[derive(Clone, Debug)]
pub struct NotesEditor {
    sequence: Shared,
    domain: YDomain,
    rate: f64,
    editable: bool,
    /// The ids its parameters have at the host, the fields of the inspector,
    /// and the structure they are of.
    parameter_ids: crate::parameters::Ids,
    structure: i64,
    /// **The gestures open on them**, each with the sequence as it was when it
    /// first moved something: a step states what it makes of that.
    gestures: crate::parameters::Gestures<Option<Box<Taken>>>,
    /// Whether the inspector's fields move the notes marked together where
    /// they differ, rather than setting one value on each: on unless its
    /// switch turned it off.
    relative: bool,
    conversation: Conversation,
    window: Option<i32>,
    widget: Option<i32>,
    title: String,
    size: (i64, i64),
    /// The time range a sweep left, `[start, end)` in beats, while there is
    /// one: what the space bar plays.
    range: Option<(f64, f64)>,
    /// Whether the window is composed with no chrome: no menu bar, no tools.
    bare: bool,
    /// **Whether the roll paints what is played** (its `midi_in`): the host
    /// opens its MIDI input and writes each incoming note into the roll -- at
    /// the play cursor while the transport rolls, on the step cursor stopped
    /// -- and reports the notes as a hand's edit, which is what they are to
    /// the sequence: recorded, and undone, like any other.
    midi_in: bool,
    /// **Whether the roll is armed**: what comes in at the MIDI input is heard
    /// through its sequence's instrument, and a recording writes it.
    armed: bool,
    /// **The MIDI input it hears, records and paints**, by its name; none is
    /// every one there is. The window's, as the arm is.
    midi_input: Option<String>,
    /// **The MIDI output its notes go out of**, by its name, in place of
    /// their instruments. The window's too.
    midi_output: Option<String>,
    /// Whether a recording is under way, which writes what is played: the roll
    /// paints none of it meanwhile. How many entries of the history were done
    /// as it began.
    recording: Option<usize>,
    /// The passes of it drawn as they are played.
    growing: Vec<usize>,
    /// **The grid a note lands on, in beats** ([`crate::DEFAULT_GRID`] until
    /// somebody chooses one): what a drag snaps to and a quantize writes
    /// into the sequence, read through its tempo map. `0` for none.
    grid: f64,
    /// **Whether a hand snaps to that grid** -- the snap-to-grid switch, on
    /// until somebody turns it off: off, a drag, a paste and step entry land
    /// where the hand puts them, and a quantize still moves onto the grid.
    snap: bool,
    /// Whether the grid's lines are drawn down the roll.
    grid_lines: bool,
    /// **What a plain press on the roll's grid does**: the tool chosen, by
    /// its name ([`roll::TOOLS`]), the pointer until somebody chooses
    /// another. The window's, like the snap switch.
    tool: &'static str,
    /// **The loop switch**, as the host last said it: the host keeps it, and the
    /// window's tool and menu entry read it here.
    looping: bool,
    /// **How the roll edits** -- monophonically or not: the window's own, as
    /// snap is, and never the sequence's.
    editing: Editing,
    /// **The multitrack's box the roll was opened from** ([`boxed`]).
    boxed: Option<boxed::Boxed>,
    /// Whether it keeps to that box: the part the box plays edited, and no
    /// other. On until somebody turns it off.
    keeps_to_box: bool,
    /// **Whether the roll is in notation mode** ([`mode`]), as the window
    /// chose it: `None` until it does, in the mode the sequence opens in.
    notation: Option<bool>,
    /// The pages the sequence was read into last.
    pages: mode::Pages,
    /// The dialog: its widgets by name, and the form that is up.
    dialogs: dialogs::Dialogs,
    /// **Whether the panel is shown**: the inspector and the list of events
    /// beside the roll ([`panel`]), the window's own.
    panel: bool,
    /// The notes the roll last said the hand marked, by id.
    marked: Vec<u64>,
    /// **The lane shown under the roll**, by name -- the velocities, or a
    /// curve of the sequence by its id: chosen in the tabs the roll draws over it,
    /// the window's own.
    lane: String,
    /// **The symbols the roll draws a page's marks with**, asked of the
    /// engraver the application handed in when the roll first enters
    /// notation ([`super::Symbols`]).
    symbols: super::Symbols,
    /// **How the roll draws what the sequence holds beyond its boxes**
    /// ([`display`]): the window's own, outside the history.
    display: display::Display,
    /// Whether the display panel is shown beside the roll.
    display_panel: bool,
    /// Whether the list of the ruler's markers is shown
    /// ([`crate::ruler::list`]).
    markers_panel: bool,
    /// The panel of the tempo and the meter ([`tempo`]).
    tempo_panel: crate::tempo_panel::TempoPanel,
    /// **The position cursor**, a beat of the sequence, as its playback has
    /// it ([`NotesEditor::stand`]): where a verb that names no place acts.
    cursor: f64,
    /// Whether the list of the history is ([`crate::history_list`]).
    history_panel: bool,
    /// **Whether the window is its sequence's only holder** -- a roll the
    /// host opened over a file or over a conversion's copy -- so it has a
    /// file, and asks before a close loses what its file does not hold
    /// ([`crate::closing`]). A client's roll and a box's have none.
    asks: bool,
    /// **Whether the roll is a view of another window's sequence** -- a
    /// multitrack's box, or a window it opened beside -- which is that
    /// window's document: it has no file of its own, as a page over a
    /// sequence has none. Any other roll has New, Open... and Close File,
    /// whoever holds its sequence: a client's hands it back.
    view: bool,
    /// The file the sequence is saved to: the one it was read from, or the
    /// last one a save named. `None` for one with no file yet.
    path: Option<String>,
    /// **The sequence as its file holds it**: what it was when the window
    /// opened, or was last saved, opened or made new.
    saved: EventSequence,
    /// How many times `saved` was written: with the context's version, what
    /// [`NotesEditor::unsaved_at`] reads again by.
    saves: u64,
    /// The last [`NotesEditor::unsaved_at`] answer, by the context's version
    /// and `saves`.
    dirty: std::cell::Cell<Option<((i64, u64), bool)>>,
    /// **Whether the window has a document**: Close file leaves it with none.
    document: bool,
    /// **The identity of the document in the window**: one let go of takes
    /// its order with it, and a store prepared from one is not confirmed
    /// over another.
    binding: i64,
    /// What the close form was asked about, when it is up for something.
    leaving: Option<crate::closing::Leaving>,
    /// The file as the window last read or wrote it ([`crate::on_disk`]).
    disk: Option<crate::on_disk::OnDisk>,
    /// **The engraver's reading**, which a score opened in the roll is read
    /// with ([`super::file::read`]).
    scores: super::file::Scores,
    /// **The lanes the display panel was composed with** (their names, up to
    /// its slots), or none while it is hidden: a lane added or taken away
    /// since leaves a switch missing or over, so the window is drawn again
    /// ([`NotesEditor::panel_stale`]).
    display_lanes: Option<Vec<String>>,
    /// **What the window's time ruler counts in** ([`crate::ruler`]): the
    /// window's own, bars and beats until another is chosen.
    ruler_unit: crate::ruler::Unit,
    /// **How the views follow the playing cursor** ([`crate::follow`]): the
    /// window's own, not at all until another is chosen.
    follow: crate::follow::Follow,
    /// Whether the window shows its overview ([`crate::overview`]).
    overview: bool,
    /// What the window shows, once it is drawn.
    told: std::cell::RefCell<Option<Told>>,
}

/// **The window's time ruler** ([`crate::ruler`]), by the name the caller
/// numbers it with: a window composed whole has it over the roll.
pub const RULER: &str = "ruler";

/// **The panel of the events**: the inspector of the selected notes and
/// the list of the sequence's events, beside the roll.
pub const EVENTS_PANEL: &str = "events";

/// **The display panel**: how the roll draws what the sequence holds
/// beyond its boxes.
pub const DISPLAY_PANEL: &str = "display";

/// Every panel of the roll's window, by name.
const PANELS: &[&str] = &[
    EVENTS_PANEL,
    DISPLAY_PANEL,
    crate::ruler::list::PANEL,
    crate::tempo_panel::PANEL,
    crate::history_list::PANEL,
];

/// **The notes editor's panels**: the events, the display settings and the
/// ruler's markers.
impl crate::panels::Panels for NotesEditor {
    type Out = Outcome;

    fn panels(&self) -> Vec<(&'static str, bool)> {
        vec![
            (EVENTS_PANEL, self.panel),
            (DISPLAY_PANEL, self.display_panel),
            (crate::ruler::list::PANEL, self.markers_panel),
            (crate::tempo_panel::PANEL, self.tempo_panel.shown),
            (crate::history_list::PANEL, self.history_panel),
        ]
    }

    fn show_panel(
        &mut self,
        name: &str,
        shown: bool,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        match name {
            EVENTS_PANEL => self.panel = shown,
            DISPLAY_PANEL => self.display_panel = shown,
            crate::ruler::list::PANEL => self.markers_panel = shown,
            crate::tempo_panel::PANEL => self.tempo_panel.shown = shown,
            crate::history_list::PANEL => self.history_panel = shown,
            _ => return (Some(crate::panels::no_panel(name)), Vec::new()),
        }
        out.restructure = true;
        (None, Vec::new())
    }
}

/// What a notes editor is opened with, as the context's door reads it.
#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Opened {
    rate: f64,
    editable: bool,
    domain: Option<Domain>,
    title: String,
    w: i64,
    h: i64,
    version: i64,
    /// `false` for a window with no menu bar and no tools.
    chrome: bool,
    /// Whether the roll paints incoming MIDI ([`NotesEditor::midi_in`]).
    #[serde(rename = "midi_in")]
    midi_in: bool,
    /// The grid in beats ([`NotesEditor::grid`]).
    grid: f64,
    /// Whether what it opens with is in no file yet: a conversion's copy.
    unsaved: bool,
}

/// The Y domain a caller names: a word -- `"midi"`, or `"hz"` from MIDI note
/// 0 to 20 kHz -- or the whole [`YDomain`].
#[derive(Deserialize)]
#[serde(untagged)]
enum Domain {
    Named(String),
    Full(YDomain),
}

impl Domain {
    fn resolve(self) -> Option<YDomain> {
        match self {
            Domain::Full(domain) => Some(domain),
            Domain::Named(name) => match name.as_str() {
                "midi" => Some(YDomain::midi()),
                // MIDI note 0 to the top of hearing: past the highest MIDI
                // note, which a frequency is free to be.
                "hz" => Some(YDomain::hz(
                    clausters_core::analysis::scale::midi_to_hz(0.0),
                    20_000.0,
                )),
                _ => None,
            },
        }
    }
}

impl Default for Opened {
    fn default() -> Self {
        Self {
            rate: 48_000.0,
            editable: true,
            domain: None,
            title: "Notes".into(),
            w: 1000,
            h: 520,
            version: 1,
            chrome: true,
            midi_in: false,
            grid: crate::DEFAULT_GRID,
            unsaved: false,
        }
    }
}

impl NotesEditor {
    /// An editor over `sequence`, drawing it at `rate` samples a second.
    pub fn new(sequence: Shared, rate: f64, version: i64) -> Self {
        let saved = sequence.lock().unwrap_or_else(|e| e.into_inner()).clone();
        Self {
            domain: YDomain::midi(),
            rate,
            editable: true,
            parameter_ids: crate::parameters::Ids::default(),
            structure: 0,
            gestures: crate::parameters::Gestures::default(),
            relative: true,
            conversation: Conversation::new(version),
            window: None,
            widget: None,
            title: "Notes".into(),
            size: (1000, 520),
            range: None,
            bare: false,
            midi_in: false,
            armed: false,
            midi_input: None,
            midi_output: None,
            recording: None,
            growing: Vec::new(),
            grid: crate::DEFAULT_GRID,
            snap: true,
            grid_lines: true,
            tool: "select",
            looping: false,
            editing: Editing::default(),
            boxed: None,
            keeps_to_box: true,
            notation: None,
            pages: mode::Pages::default(),
            dialogs: dialogs::Dialogs::default(),
            panel: false,
            marked: Vec::new(),
            lane: "velocity".into(),
            symbols: super::Symbols::default(),
            display: display::Display::default(),
            display_panel: false,
            markers_panel: false,
            tempo_panel: Default::default(),
            cursor: 0.0,
            history_panel: false,
            asks: false,
            view: false,
            path: None,
            saved,
            saves: 0,
            dirty: std::cell::Cell::new(None),
            document: true,
            binding: 1,
            leaving: None,
            disk: None,
            scores: super::file::Scores::default(),
            display_lanes: None,
            ruler_unit: crate::ruler::Unit::Beats,
            follow: crate::follow::Follow::Off,
            overview: false,
            told: std::cell::RefCell::default(),
            sequence,
        }
    }

    /// **Where the roll's marks get their outlines**: the engraver the
    /// application holds, asked only once the roll shows a page.
    pub fn set_outlines(&mut self, source: Option<super::OutlineSource>) {
        self.symbols = super::Symbols::with(source);
    }

    /// **What a score opened in the roll is read with**: the engraver the
    /// application holds ([`super::file::ScoreReader`]).
    pub fn set_scores(&mut self, scores: Option<super::file::ScoreReader>) {
        self.scores = super::file::Scores(scores);
    }

    /// **The roll is a view of another window's sequence** (its `view`):
    /// it has no file of its own.
    pub fn set_view(&mut self, view: bool) {
        self.view = view;
    }

    /// **The window is its sequence's only holder** (its `asks`):
    /// it has a file, and asks before a close lets unsaved changes go.
    pub fn set_asks_to_close(&mut self, asks: bool) {
        self.asks = asks;
    }

    /// The title its window was opened with.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The file the sequence was read from or last saved to, if any.
    pub fn file_path(&self) -> Option<String> {
        self.path.clone()
    }

    /// **Whether the sequence has changes its file does not hold.**
    #[must_use]
    pub fn unsaved(&self) -> bool {
        self.document && !self.held().says_as(&self.saved)
    }

    /// **Whether there is unsaved work**, read at the context's `version`:
    /// [`Self::unsaved`] again only when an edit or a save may have moved
    /// it, and its last answer otherwise, since the window's title asks after
    /// every turn and the comparison walks the whole sequence.
    pub(crate) fn unsaved_at(&self, version: i64) -> bool {
        // what is being recorded is work the sequence does not hold yet
        if self.document && self.is_recording() {
            return true;
        }
        let key = (version, self.saves);
        if let Some((read, dirty)) = self.dirty.get()
            && read == key
        {
            return dirty;
        }
        let dirty = self.unsaved();
        self.dirty.set(Some((key, dirty)));
        dirty
    }

    /// The sequence its file holds, from now on.
    fn set_saved(&mut self, saved: EventSequence) {
        self.saved = saved;
        self.saves += 1;
    }

    /// What the window leaves its document as, for whoever held it; nothing
    /// when it has none.
    fn left(&self) -> Option<Value> {
        self.document
            .then(|| json!({"sequence": *self.held(), "path": self.path}))
    }

    /// Nothing of the document that went stays on the window.
    fn start_over(&mut self) {
        self.binding += 1;
        self.gestures = crate::parameters::Gestures::default();
        self.leaving = None;
        self.range = None;
        self.notation = None;
        self.marked.clear();
        let saved = self.held().clone();
        self.set_saved(saved);
    }

    /// **The window holds `sequence` from now on**, one of its own: whoever
    /// else shows the one it held, a page beside it, goes on over that one.
    fn leave_sequence(&mut self, sequence: EventSequence) {
        self.sequence = std::sync::Arc::new(std::sync::Mutex::new(sequence));
    }

    /// **A file verb of the window** (File > New, Open..., Save, Save as...,
    /// Close file), for a roll that has a file: what it asks of the turn, or
    /// the form it opens. `None` for a verb that is no file verb.
    fn file_verb(
        &mut self,
        verb: &str,
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        use crate::closing::FileChange;
        // a window a client holds writes no file: its holder keeps the work
        if matches!(verb, "save" | "save_as")
            && !self.asks
            && crate::file::FileWindow::no_file(self).is_none()
        {
            return Some((Some(WRITES_NO_FILE.into()), Vec::new()));
        }
        Some(match verb {
            "save" => crate::file::save(self, out),
            "save_as" => {
                let format = self.held().format();
                self.open_file_form(dialogs::Form::SaveAs(format))
            }
            "open_file" => self.open_file_form(dialogs::Form::Open),
            "new_file" => crate::file::change_file(self, FileChange::New, out),
            "close_file" => crate::file::change_file(self, FileChange::Close, out),
            _ => return None,
        })
    }

    /// **A file form opened**, holding the file the window has: or why it
    /// cannot be.
    fn open_file_form(&mut self, form: dialogs::Form) -> (Option<String>, Vec<Correction>) {
        use crate::file::FileWindow;
        if let Some(why) = self.no_file() {
            return (Some(why.into()), Vec::new());
        }
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some("this window has no dialogs".into()), Vec::new());
        }
        let offered = match form {
            dialogs::Form::SaveAs(_) => self.offered_path().unwrap_or_else(|| {
                let format = self.held().format();
                format!("untitled.{}", super::file::extension(format))
            }),
            _ => String::new(),
        };
        let values = [(forms::PATH.to_string(), offered)].into();
        (None, forms::corrections(self.dialogs.open(form, values)))
    }

    /// **The outlines the roll's marks are drawn with, owed to it**: asked
    /// of the engraver the first time the roll is in notation mode, and handed
    /// to the roll once, as its `glyphs`.
    fn glyphs_owed(&mut self) -> Option<Correction> {
        if !self.notation() {
            return None;
        }
        let widget = i64::from(self.widget?);
        let found = self.symbols.ask()?;
        (!found.is_empty()).then(|| Correction {
            widget,
            props: json!({ "glyphs": found }),
        })
    }

    /// **How the roll edits**, its mode with it.
    pub fn editing(&self) -> Editing {
        self.editing_over(&self.held())
    }

    /// How the roll edits `held`, the sequence it holds or the page it is
    /// shown as: the window's state, in its mode ([`Self::mode_over`]).
    fn editing_over(&self, held: &EventSequence) -> Editing {
        let mode = self.mode_over(held);
        Editing {
            mode,
            // a channel is chosen only where one can be
            channel: self
                .editing
                .channel
                .filter(|_| roll::channel_refused(held, mode).is_none()),
            part: self.part_over(held),
            ..self.editing.clone()
        }
    }

    /// **The channel the events mode edits, chosen** (`None` for every one),
    /// or why it is not: a page is edited by its voice, and under MPE a
    /// channel is one note's. The window's, like the voice: no edit.
    fn choose_channel(&mut self, channel: Option<u8>) -> Option<String> {
        if channel.is_some() {
            let held = self.held();
            if let Some(why) = roll::channel_refused(&held, self.mode_over(&held)) {
                return Some(why.into());
            }
        }
        self.editing.channel = channel.map(|c| c.min(15));
        None
    }

    /// The grid a note lands on, in beats; `0` for none.
    pub fn grid(&self) -> f64 {
        self.grid
    }

    /// Whether a hand snaps to the grid.
    pub fn snap(&self) -> bool {
        self.snap
    }

    /// Whether the roll is armed ([`NotesEditor::armed`]).
    #[must_use]
    pub fn armed(&self) -> bool {
        self.armed
    }

    /// The MIDI input it listens to, or none for every one.
    #[must_use]
    pub fn midi_input(&self) -> Option<&str> {
        self.midi_input.as_deref()
    }

    /// The MIDI output its notes go out of, or none for their instruments.
    #[must_use]
    pub fn midi_output(&self) -> Option<&str> {
        self.midi_output.as_deref()
    }

    /// The roll's `midi_in`: the input it paints what is played from, by its
    /// name, `1` for every one, and `0` where it paints nothing.
    fn painted_from(&self) -> Value {
        match (self.paints(), &self.midi_input) {
            (true, Some(name)) => json!(name),
            (paints, _) => json!(i32::from(paints)),
        }
    }

    /// Whether a recording is under way.
    #[must_use]
    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    /// How many entries of the history were done as the recording under way
    /// began.
    pub(crate) fn recording_since(&self) -> Option<usize> {
        self.recording
    }

    /// **Armed, or let go.**
    ///
    /// # Errors
    /// In the notation mode, whose notes are written and not played.
    pub fn arm(&mut self, on: bool) -> Result<(), String> {
        if on && self.notation() {
            return Err(mode::NOT_RECORDED.into());
        }
        self.armed = on;
        Ok(())
    }

    /// A recording began, `since` this many entries of the history, or ended.
    pub(crate) fn set_recording(&mut self, since: Option<usize>) {
        self.recording = since;
    }

    /// **What is being played, drawn as it comes**: `pieces` of the passes
    /// they are numbered by, over the roll's notes; nothing where nothing was
    /// played.
    pub(crate) fn grown(&mut self, pieces: Vec<(usize, Value)>) -> Option<Correction> {
        let widget = i64::from(self.widget?);
        let mut told = Vec::new();
        for (pass, mut piece) in pieces {
            let mut notes = piece["notes"].as_array().cloned().unwrap_or_default();
            if notes.is_empty() {
                continue;
            }
            for note in notes.as_chunks_mut::<5>().0 {
                let keys = Map::from_iter([("midinote".to_string(), note[2].clone())]);
                note[2] = json!(self.domain.value(&keys));
            }
            piece["notes"] = json!(notes);
            piece["name"] = json!(pass.to_string());
            if !self.growing.contains(&pass) {
                self.growing.push(pass);
            }
            told.push(piece);
        }
        (!told.is_empty()).then(|| Correction {
            widget,
            props: json!({"growing": self.grows(), "grown": told}),
        })
    }

    /// The passes drawn as they are played, by name.
    fn grows(&self) -> String {
        let names: Vec<String> = self.growing.iter().map(usize::to_string).collect();
        names.join(" ")
    }

    /// Nothing is being played any more: what was drawn of it goes, which the
    /// notes it left take the place of.
    pub(crate) fn none_grown(&mut self) -> Option<Correction> {
        let widget = i64::from(self.widget?);
        (!std::mem::take(&mut self.growing).is_empty()).then(|| Correction {
            widget,
            props: json!({"growing": ""}),
        })
    }

    /// Whether the roll paints what is played.
    fn paints(&self) -> bool {
        self.midi_in && !self.is_recording()
    }

    /// **The window's actions as they read now**, by verb: `undo` and `redo`
    /// as the context's history reads, and the snap switch.
    #[must_use]
    pub fn actions(
        &self,
        undo: bool,
        redo: bool,
    ) -> std::collections::BTreeMap<&'static str, clausters_editing::verbs::ActionState> {
        let held = self.held();
        let mode = self.mode_over(&held);
        let notation = mode == Mode::Notation;
        let no_notation = self.no_notation(&held);
        let channel_refused = roll::channel_refused(&held, mode);
        // what the sequence's format, or the one a copy is asked in, has no
        // spelling for
        let unsaid: std::collections::BTreeMap<&str, String> = (roll::lanes::CURVE_VERBS.iter())
            .filter_map(|verb| Some((*verb, roll::lanes::refused(&held, verb)?)))
            .chain(
                CONVERSIONS
                    .iter()
                    .filter_map(|verb| Some((*verb, conversion_refused(verb, &held)?))),
            )
            .collect();
        drop(held);
        crate::chrome::grid_actions(
            crate::chrome::App::Notes,
            !self.view,
            self.asks,
            undo,
            redo,
            &|verb| match verb {
                SNAP_VERB => Some(self.snap),
                crate::grid::LINES => Some(self.grid_lines),
                MONOPHONIC_VERB => Some(self.editing.monophonic),
                KEEP_TO_BOX => Some(self.keeps().unwrap_or(false)),
                ARM => Some(self.armed),
                NOTATION_MODE => Some(notation),
                _ if crate::panels::entry_of(verb).is_some() => crate::panels::checked(self, verb),
                "loop" => Some(self.looping),
                "show_system" => Some(self.editing.scope == Scope::System),
                "show_part" => Some(matches!(self.editing.scope, Scope::Part(_))),
                "show_staff" => Some(matches!(self.editing.scope, Scope::Staff(_))),
                "voice_1" | "voice_2" | "voice_3" | "voice_4" => {
                    Some(verb.ends_with(&(self.editing.voice[1] + 1).to_string()))
                }
                _ if roll::tool_of_verb(verb).is_some() => {
                    Some(roll::tool_of_verb(verb) == Some(self.tool))
                }
                _ if roll::CHANNEL_VERBS.contains(&verb) => {
                    Some(roll::channel_chosen(verb) == Some(self.editing().channel))
                }
                "write_voices" | "write_ties" => {
                    let ties = self.writes_with_ties();
                    Some((verb == "write_ties") == ties)
                }
                crate::overview::VERB => Some(self.overview),
                "color_voice" => Some(self.editing.color_by == ColorBy::Voice),
                "color_staff" => Some(self.editing.color_by == ColorBy::Staff),
                "color_part" => Some(self.editing.color_by == ColorBy::Part),
                _ => self
                    .ruler_unit
                    .chosen_by(verb)
                    .or_else(|| self.follow.chosen_by(verb))
                    .or_else(|| crate::grid::chosen_by(self.grid, verb)),
            },
        )
        .into_iter()
        .map(|(verb, mut state)| {
            // what is a page's is the notation mode's
            if only_in_notation(verb) && !notation {
                state.refuse(no_notation.unwrap_or(roll::MODE_IS_OFF));
            }
            if verb == NOTATION_MODE
                && let Some(why) = no_notation
            {
                state.refuse(why);
            }
            if verb == KEEP_TO_BOX && self.keeps().is_none() {
                state.refuse(boxed::NO_BOX);
            }
            if verb == ARM && notation {
                state.refuse(mode::NOT_RECORDED);
            }
            if verb == crate::transport::MIDI_INPUT {
                state.value = Some(self.midi_input.clone().unwrap_or_default());
            }
            if verb == crate::transport::MIDI_OUTPUT {
                state.value = Some(self.midi_output.clone().unwrap_or_default());
            }
            if let Some(why) = unsaid.get(verb) {
                state.refuse(why);
            }
            if roll::CHANNEL_VERBS.contains(&verb)
                && let Some(why) = channel_refused
            {
                state.refuse(why);
            }
            // **These act on the notes held**, never on a time range swept
            // over them
            if matches!(verb, "copy" | "cut" | "delete" | "join") && self.marked.is_empty() {
                state.refuse_unheld("no note is selected");
            }
            if FILE_VERBS.contains(&verb)
                && let Some(why) = crate::file::FileWindow::no_file(self)
            {
                state.refuse(why);
            }
            (verb, state)
        })
        .collect()
    }

    /// Whether the sequence's first part writes its polyphony with ties.
    fn writes_with_ties(&self) -> bool {
        self.held()
            .parts_read()
            .first()
            .is_some_and(|p| p.writing.polyphony == clausters_document::events::Polyphony::Ties)
    }

    /// **One edit of the sequence a verb of the window makes**: applied,
    /// recorded under `label`, and the roll corrected. The refusal, if any,
    /// or what the edit renumbered of what it brought in.
    fn record(&mut self, intent: EventsIntent, label: &str, out: &mut Outcome) -> Option<String> {
        self.gestures.interrupted();
        let edited = {
            let mut held = self.held();
            match self.page_over(&held) {
                Some(page) => Self::made(&held, Some(&page), intent).and_then(|made| {
                    let intent = events::amend::between(&held, &made).0;
                    held.edit(intent)
                }),
                None => held.edit(intent),
            }
        };
        match edited {
            Ok(change) if change.applied => {
                out.record = Some(recorded(&change, label));
                out.changed = true;
                out.version += 1;
                events::ids::describe(&change.renumbered)
            }
            Ok(_) => None,
            Err(why) => Some(why),
        }
    }

    /// **What a hand left on the ruler's markers**, `values` the strip's
    /// `time label color` triples: read against the sequence's markers
    /// through its axis ([`clausters_editing::markers::read`]) and written as
    /// one edit of them all. Answers the refusal, if any, and the roll.
    fn markers_said(&mut self, values: &[Value], out: &mut Outcome) -> (Option<String>, i64) {
        let roll = self.widget.map_or(0, i64::from);
        let (markers, label) = {
            let held = self.held();
            let axis = Axis::of(&held, self.rate);
            let fresh = clausters_document::marker::fresh(&held.markers).0;
            let changes = clausters_editing::markers::read(&held.markers, values, &axis, fresh);
            let Some(label) = clausters_editing::markers::label(&changes) else {
                return (None, roll);
            };
            let mut markers = held.markers.clone();
            clausters_editing::markers::apply(&mut markers, changes);
            (markers, label)
        };
        let markers = markers
            .iter()
            .map(clausters_document::marker::Said::of)
            .collect();
        (
            self.record(EventsIntent::Markers { markers }, label, out),
            roll,
        )
    }

    /// **A verb of the roll's view and its writing** (see [`MODE_VERBS`]):
    /// a conversion into a copy, the window's state changed, or the one edit
    /// it makes, a writing of every part. The refusal, if any.
    fn mode_verb(
        &mut self,
        verb: &str,
        values: &[Value],
        out: &mut Outcome,
        shown: &mut Vec<Correction>,
    ) -> Option<String> {
        let staves = || {
            self.shown()
                .parts_read()
                .iter()
                .map(|p| p.staves.max(1))
                .sum::<usize>()
                .max(1)
        };
        if let Some(channel) = roll::channel_chosen(verb) {
            return self.choose_channel(channel);
        }
        match verb {
            NOTATION_MODE => return self.notation_verb(values, out, shown),
            _ if CONVERSIONS.contains(&verb) => return self.convert_by(verb, out),
            _ if !self.notation() => {
                let why = self.no_notation(&self.held());
                return Some(why.unwrap_or(roll::MODE_IS_OFF).into());
            }
            "show_system" => self.editing.scope = Scope::System,
            "show_staff" => self.editing.scope = Scope::Staff(self.editing.voice[0]),
            "show_part" => {
                let staff = self.editing.voice[0];
                let parts = self.shown().parts_read();
                let mut first = 0;
                let part = parts
                    .iter()
                    .position(|p| {
                        let here = (first..first + p.staves.max(1)).contains(&staff);
                        first += p.staves.max(1);
                        here
                    })
                    .unwrap_or(0);
                self.editing.scope = Scope::Part(part);
            }
            "staff_up" | "staff_down" => {
                let staff = self.editing.voice[0];
                let next = if verb == "staff_up" {
                    staff.checked_sub(1)
                } else {
                    Some(staff + 1).filter(|n| *n < staves())
                };
                // the edge says so rather than doing nothing
                let Some(next) = next else {
                    return Some(if verb == "staff_up" {
                        "this is the top staff".into()
                    } else {
                        "this is the bottom staff".into()
                    });
                };
                self.editing.voice = [next, self.editing.voice[1]];
                if let Scope::Staff(_) = self.editing.scope {
                    self.editing.scope = Scope::Staff(next);
                }
            }
            "voice_1" | "voice_2" | "voice_3" | "voice_4" => {
                let voice = verb[6..].parse::<usize>().unwrap_or(1) - 1;
                self.editing.voice = [self.editing.voice[0], voice];
            }
            "color_voice" => self.editing.color_by = ColorBy::Voice,
            "color_staff" => self.editing.color_by = ColorBy::Staff,
            "color_part" => self.editing.color_by = ColorBy::Part,
            "write_voices" | "write_ties" => {
                let ties = verb == "write_ties";
                let mut parts = self.shown().parts_read();
                for part in &mut parts {
                    part.writing.polyphony = if ties {
                        clausters_document::events::Polyphony::Ties
                    } else {
                        clausters_document::events::Polyphony::Voices
                    };
                }
                let label = if ties {
                    "write the polyphony with ties"
                } else {
                    "write the polyphony in voices"
                };
                return self.record(EventsIntent::SetParts { parts }, label, out);
            }
            _ => {}
        }
        None
    }

    /// **A conversion asked by its verb**. The refusal, if any.
    fn convert_by(&self, verb: &str, out: &mut Outcome) -> Option<String> {
        if let Some(why) = conversion_refused(verb, &self.held()) {
            return Some(why);
        }
        if verb == "convert_events" {
            let copy = self.held().as_events();
            return self.converted(Ok(copy), "sequence", out);
        }
        let (spec, name) = spec_of(verb)?;
        let copy = self.held().as_midi(spec);
        self.converted(copy, name, out)
    }

    /// **A conversion's copy handed to the caller** to open in a roll of its
    /// own, titled after this one and the format it is written in; the
    /// sequence here is left as it was. The refusal, if any.
    fn converted(
        &self,
        copy: Result<EventSequence, String>,
        name: &str,
        out: &mut Outcome,
    ) -> Option<String> {
        match copy {
            Ok(sequence) => {
                out.converted = Some(json!({
                    "sequence": sequence,
                    "title": format!("{} ({name})", self.title),
                }));
                None
            }
            Err(why) => Some(why),
        }
    }

    /// **What a widget of the dialogs said**: a field kept as it is typed or
    /// chosen; `OK` what the form up holds -- the notation mode turned on, the
    /// file opened, the path saved to, the close form's Save -- the form left
    /// up with the reason when it is refused; a pick in the Open form's
    /// chooser as its `OK`; `Cancel` the form taken down; and the close
    /// form's `Don't save` what it was asked about let go.
    fn form_said(
        &mut self,
        name: &str,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        use dialogs::Form;
        let roll = self.widget.map_or(0, i64::from);
        let Some(said) = self.dialogs.read(name, tag, values) else {
            return (None, Vec::new());
        };
        let Some(open) = self.dialogs.up().cloned() else {
            return (None, Vec::new());
        };
        let refused = match said {
            Said::Cancel => {
                self.leaving = None;
                return (None, forms::corrections(self.dialogs.hide()));
            }
            // another name, which keeps both files
            Said::Apart if matches!(open.form, Form::Over | Form::LeftOut | Form::Changed) => {
                return crate::file::FileWindow::ask_where(self);
            }
            // closing without saving: what was not saved is let go
            Said::Apart => {
                crate::file::let_what_waits_go(self, out);
                return (None, forms::corrections(self.dialogs.hide()));
            }
            Said::Accept => match open.form {
                Form::Notation => {
                    let said = dialogs::Stated::of(&open, &self.held());
                    self.turn_on(&said, out)
                }
                Form::Open => self.open_chosen(open.paths(), out),
                Form::SaveAs(_) => {
                    let path = open.path().unwrap_or_default();
                    crate::file::path_given(self, false, &path, out)
                }
                Form::Close => crate::file::save_then_go(self, out),
                Form::Over => crate::file::save_over(self, out),
                // the file gone from the disk, written again
                Form::Gone => crate::file::save(self, out).0,
                // the copy, with what it leaves out said
                Form::LeftOut => {
                    out.save = Some(open.value(forms::PATH).to_string());
                    None
                }
                // the file another program changed, read again over this
                // window's work
                Form::Changed => {
                    if let Some(path) = self.path.clone() {
                        crate::turn::Converse::read_changed(self, &path, out);
                    }
                    None
                }
            },
            _ => return (None, Vec::new()),
        };
        if let Some(why) = refused {
            return (Some(why), forms::corrections(self.dialogs.refused()));
        }
        // a save the close form asked for, with no file yet, asks for one:
        // the Save as form is now the one up
        if let Some(up) = self.dialogs.up().filter(|up| up.form != open.form) {
            return (None, forms::corrections(up.shown(&self.dialogs.ids)));
        }
        let mut corrections = forms::corrections(self.dialogs.hide());
        corrections.extend(self.resync_widget(roll));
        (None, corrections)
    }

    /// **The file chosen in the Open form, opened** by the rule a change of
    /// document follows; with none chosen the form stays up and says so.
    fn open_chosen(&mut self, paths: &[String], out: &mut Outcome) -> Option<String> {
        let Some(path) = paths.first() else {
            return Some("select a file to open".into());
        };
        crate::file::path_given(self, true, path, out)
    }

    /// The units a second of its axis.
    pub(crate) fn rate(&self) -> f64 {
        self.rate
    }

    /// The sequence it edits.
    pub fn sequence(&self) -> &Shared {
        &self.sequence
    }

    fn held(&self) -> std::sync::MutexGuard<'_, EventSequence> {
        // A poisoned lock is a panic elsewhere while the sequence was held;
        // the data is still the sequence, and refusing it here would lose it.
        self.sequence.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// **The window**, with the roll under `widget` -- which is then the one
    /// the editor answers for.
    pub fn window(&mut self, widget: i32) -> Value {
        self.widget = Some(widget);
        let glyphs = self.glyphs_owed();
        let (mut drawn, projection) = {
            let held = self.shown();
            let axis = Axis::of(&held, self.rate);
            let editing = self.editing_over(&held);
            let drawn = roll::project(&held, &self.domain, &axis, &editing);
            let props = props(&drawn, &axis, &self.domain, self.editable, &self.symbols);
            (props, drawn)
        };
        // the window states all of it but the band a sweep left, which a
        // window drawn again keeps and a new one is told
        let bars = projection.bars.clone();
        let mut told = self.standing_with(projection);
        if self.range.is_some() {
            told.props.retain(|key, _| !key.starts_with("sel_"));
        }
        self.told.replace(Some(told));
        if let Some(glyphs) = glyphs {
            drawn.insert("glyphs".into(), glyphs.props["glyphs"].clone());
        }
        self.display.apply(&mut drawn);
        // the grid is an axis' own, as its tempo map is
        if let Some(Value::Object(x)) = drawn.get_mut("axes").and_then(|a| a.get_mut("x")) {
            x.insert("grid".into(), json!(self.grid));
            x.insert("grid_snap".into(), json!(self.snap));
            x.insert(crate::grid::LINES.into(), json!(self.grid_lines));
        }
        if self.paints() {
            drawn.insert("midi_in".into(), self.painted_from());
        }
        if !self.growing.is_empty() {
            drawn.insert("growing".into(), json!(self.grows()));
        }
        drawn.insert("tool".into(), json!(self.tool));
        let part = {
            let held = self.shown();
            self.part_drawn(&held, &Axis::of(&held, self.rate))
        };
        if !part.is_empty() {
            drawn.insert("part".into(), json!(part));
        }
        let ruler = self.time_ruler(&bars, &self.shown());
        if let Some(ruler) = &ruler {
            ruler.rule(&mut drawn);
        }
        if self.tabbed() {
            drawn.insert("lane".into(), json!(self.lane_shown()));
            drawn.insert("lane_tabs".into(), self.lane_tabs());
        }
        let mut window = window(drawn, widget, &self.title, self.size);
        // **the window's time ruler, over the roll**
        if let (Some(ruler), Some(children)) = (
            ruler,
            window.get_mut("children").and_then(Value::as_array_mut),
        ) {
            children.insert(0, ruler.widget());
        }
        // **everything the roll holds**, over the two
        if let (Some(overview), Some(children)) = (
            self.overview_strip(),
            window.get_mut("children").and_then(Value::as_array_mut),
        ) {
            children.insert(0, overview.widget());
        }
        crate::chrome::address(&mut window, widget);
        if !self.bare {
            use crate::chrome::{self, App};
            chrome::dress(
                &mut window,
                App::Notes,
                chrome::menu(App::Notes, !self.view, self.asks),
                chrome::toolbar(
                    App::Notes,
                    true,
                    self.dialogs
                        .ids
                        .get(RULER)
                        .map(|ruler| crate::times::Times {
                            ruler: *ruler,
                            tempo: false,
                        }),
                    Vec::new(),
                ),
            );
            self.compose_panels(&mut window);
            self.display_lanes = self.display_panel.then(|| self.display_lane_names());
            // **the dialogs stand over the window**, closed but the one up
            if let (Some(held), Some(children)) = (
                self.dialogs.dialogs(dialogs::forms()),
                window.get_mut("children").and_then(Value::as_array_mut),
            ) {
                children.extend(held);
            }
        }
        // **asked before it closes** only where it is the sequence's one
        // holder and has its form ([`crate::closing`])
        window["ask_close"] = json!(crate::closing::window_asks(self));
        // **the fields of its inspector**, each a parameter of the window
        // and of its tempo's panel
        let mut worths = self.worths();
        worths.extend(self.tempo_worths());
        if !worths.is_empty() {
            window["params"] = worths.iter().map(|w| w.declared()).collect();
        }
        window
    }

    /// **The lane shown**: the one chosen, or the velocities where the curve
    /// chosen is gone.
    fn lane_shown(&self) -> String {
        let lanes = self.lanes_offered();
        if lanes.iter().any(|(name, _)| *name == self.lane) {
            self.lane.clone()
        } else {
            lanes
                .into_iter()
                .next()
                .map(|(name, _)| name)
                .unwrap_or_default()
        }
    }

    /// The sequence's lanes, of the channel edited ([`roll::lanes`]).
    fn lanes(&self) -> Vec<(String, String)> {
        let channel = self.editing().channel;
        roll::lanes(&self.shown(), channel)
    }

    /// **The lanes offered as tabs**: the sequence's, but those the display
    /// takes off.
    fn lanes_offered(&self) -> Vec<(String, String)> {
        self.lanes()
            .into_iter()
            .filter(|(name, _)| self.display.shows_lane(name))
            .collect()
    }

    /// **Whether the roll shows one lane at a time, with its tabs**: a window
    /// composed whole, whose caller numbered its widgets; a roll alone draws
    /// its rows one under another.
    fn tabbed(&self) -> bool {
        !self.dialogs.ids.is_empty()
    }

    /// **The window's time ruler**, over the roll, where the caller numbered
    /// it: the sequence's tempo map and bars, its markers, and the play
    /// cursor anchored as the roll's is. The roll and the ruler are one
    /// navigation group, named by the roll's widget.
    fn time_ruler(
        &self,
        bars: &[f64],
        sequence: &EventSequence,
    ) -> Option<crate::ruler::TimeRuler> {
        let id = *self.dialogs.ids.get(RULER)?;
        let widget = self.widget?;
        let mut axis = Map::new();
        if let Ok(map) = serde_json::to_string(&Axis::of(sequence, self.rate).map) {
            axis.insert("tempo_map".into(), json!(map));
        }
        axis.insert("bars".into(), json!(bars));
        axis.insert("playhead_at".into(), json!(0.0));
        let mut ruler = crate::ruler::TimeRuler {
            id,
            unit: self.ruler_unit,
            link: i64::from(widget),
            rate: self.rate,
            side: crate::ruler::Side::Top,
            follow: self.follow,
            axis,
            menus: crate::chrome::ruler_menus(crate::chrome::App::Notes),
        };
        ruler.mark(&sequence.markers, &Axis::of(sequence, self.rate));
        let changes = self.counted_over(sequence).changes(self.rate);
        ruler.axis.insert("changes".into(), Value::Array(changes));
        Some(ruler)
    }

    /// **The tabs the roll draws over its lane**, one per lane offered: flat
    /// `name label` pairs (the roll's `lane_tabs`).
    fn lane_tabs(&self) -> Value {
        self.lanes_offered()
            .into_iter()
            .flat_map(|(name, label)| [json!(name), json!(label)])
            .collect()
    }

    /// **A tab pressed on the roll** (`lane` and its name): the lane it names
    /// shown, recorded nowhere.
    fn lane_said(&mut self, values: &[Value]) -> (Option<String>, Vec<Correction>) {
        let name = values.first().and_then(Value::as_str).unwrap_or_default();
        if self.lanes_offered().iter().any(|(n, _)| n == name) {
            self.lane = name.into();
        }
        let roll = self.widget.map_or(0, i64::from);
        (None, self.resync_widget(roll))
    }

    /// **The display panel beside the roll**, when it is shown and the
    /// window numbered its widgets: how the roll draws what the sequence
    /// holds beyond its boxes ([`display`]).
    /// The names of the lanes the display panel has a switch for.
    fn display_lane_names(&self) -> Vec<String> {
        self.lanes()
            .into_iter()
            .take(display::LANE_SLOTS)
            .map(|(name, _)| name)
            .collect()
    }

    /// **Whether the window is to be drawn again for its display panel**: it
    /// is shown, and the sequence's lanes are no longer the ones its switches
    /// were composed for -- a curve added or taken away while it was up, by a
    /// hand, a step of the history or a script. A switch is a widget of its
    /// own, so a correction cannot add one.
    #[must_use]
    pub fn panel_stale(&self) -> bool {
        self.display_panel
            && !self.bare
            && !self.dialogs.ids.is_empty()
            && self.display_lanes.as_ref() != Some(&self.display_lane_names())
    }

    /// **The panels beside the roll**: the inspector and the list of the
    /// events, the display settings and the ruler's markers, each shown as
    /// the window says.
    fn compose_panels(&self, window: &mut Value) {
        use crate::panels::{Edge, Panel};
        let ids = &self.dialogs.ids;
        let events = self.panel.then(|| self.events_contents()).flatten();
        let lanes = self.lanes();
        let display = self
            .display_panel
            .then(|| self.display.panel(ids, &lanes, self.notation()))
            .flatten()
            .map(|mut contents| {
                contents.extend(crate::preferences::default_button());
                contents
            });
        let panels = [
            Panel::beside(EVENTS_PANEL, panel::TITLE, Edge::Right, crate::panels::WIDE)
                .showing(events),
            Panel::beside(
                DISPLAY_PANEL,
                display::TITLE,
                Edge::Right,
                crate::panels::WIDTH,
            )
            .showing(display),
            crate::ruler::list::panel(ids, ids.get(RULER).copied(), self.markers_panel),
            self.tempo_panel_of(),
            crate::history_list::panel(ids, self.history_panel),
        ];
        // what the secondary button opens over a note, the bar's verbs over
        // the notes held, and over a curve's lane
        if let Some(children) = window.get_mut("children").and_then(Value::as_array_mut)
            && let Some(roll) = children
                .iter_mut()
                .find(|c| self.widget.is_some_and(|w| c["id"] == json!(w)))
        {
            roll["item_menu"] = crate::chrome::item_menu(crate::chrome::App::Notes);
            roll["curve_menu"] = crate::chrome::roll_curve_menu();
            // The roll tells which notes the hand marked, with a panel or
            // none, and the window states them, so one composed again (a
            // panel shown, a unit changed) keeps them.
            roll["tell_marks"] = json!(1);
            roll["selected"] = json!(self.marked);
        }
        // the ruler is over the roll and as wide, so the panels stand beside
        // the two
        let ruler = self.dialogs.ids.get(RULER).copied();
        let overview = self.overview_strip().map(|o| o.id);
        let work: Vec<i32> = overview
            .into_iter()
            .chain(ruler)
            .chain(self.widget)
            .collect();
        crate::panels::dock_work(window, &work, &panels, ids, false);
    }

    /// The window's overview: none while it is hidden, or in a window with no
    /// chrome.
    fn overview_strip(&self) -> Option<crate::overview::Overview> {
        (self.overview && !self.bare)
            .then(|| crate::overview::Overview::of(&self.dialogs.ids, self.widget?))?
    }

    /// What the display panel's widgets are corrected with: none while it is
    /// hidden.
    fn display_corrections(&self) -> Vec<Correction> {
        if !self.display_panel {
            return Vec::new();
        }
        let lanes = self.lanes();
        let notation = self.notation();
        self.display
            .corrections(&self.dialogs.ids, &lanes, notation)
    }

    /// **The display changed as `request` says**: the roll drawn again as it
    /// now says, and the lanes' tabs and the panel with it, recorded nowhere.
    /// The refusal, if any.
    fn set_display(&mut self, request: &Value) -> (Option<String>, Vec<Correction>) {
        if let Err(why) = self.display.set(request) {
            return (Some(why), self.display_corrections());
        }
        let roll = self.widget.map_or(0, i64::from);
        (None, self.resync_widget(roll))
    }

    /// **A report from the display panel**, read as the change it asks.
    fn display_said(
        &mut self,
        name: &str,
        tag: &str,
        values: &[Value],
    ) -> (Option<String>, Vec<Correction>) {
        let value = values
            .first()
            .cloned()
            .or_else(|| tag.parse::<f64>().ok().map(Value::from));
        let lanes = self.lanes();
        let Some(request) = value.and_then(|v| display::Display::read(name, &v, &lanes)) else {
            return (None, Vec::new());
        };
        self.set_display(&request)
    }

    /// **What the inspector's panel shows**, when the window numbered its
    /// widgets.
    fn events_contents(&self) -> Option<Vec<Value>> {
        let held = self.shown();
        let axis = Axis::of(&held, self.rate);
        panel::panel(
            self.widget?,
            &held,
            &self.domain,
            &axis,
            &self.editing_over(&held),
            &self.marked,
            &self.dialogs.ids,
            &|name| self.shows(name),
            &panel::Way {
                relative: self.relative,
                moved: &|name| self.moved_by(name),
            },
        )
    }

    /// How far the inspector's field `name` has moved the notes marked, where
    /// it is a change.
    fn moved_by(&self, name: &str) -> f64 {
        self.field_id(name)
            .map_or(0.0, |id| self.gestures.moved(id))
    }

    /// **The ids its parameters have**, shared by the windows of its
    /// application: those of `structure`, the sequence's own.
    pub(crate) fn share_parameters(&mut self, ids: crate::parameters::Ids, structure: i64) {
        self.parameter_ids = ids;
        self.structure = structure;
    }

    /// **The sequence was edited by something else**: a gesture open here counts
    /// from there on.
    pub(crate) fn interrupted(&mut self) {
        self.gestures.interrupted();
    }

    /// The id the inspector's field `name` has at the host.
    pub(crate) fn field_id(&self, name: &str) -> Option<i32> {
        let name = crate::parameters::held_name(self.widget.unwrap_or_default(), name);
        self.parameter_ids.id(self.structure, &name)
    }

    /// The field of the inspector `widget` is the parameter of.
    fn field_of(&self, widget: i64) -> Option<(i32, String)> {
        let id = i32::try_from(widget).ok()?;
        let name = self.parameter_ids.name(id)?;
        let field = crate::parameters::held_field(&name, self.widget.unwrap_or_default())?;
        Some((id, field.to_string()))
    }

    /// **What each field of the inspector is worth** over the notes marked:
    /// the parameters the window declares, none where nobody numbered them.
    fn worths(&self) -> Vec<crate::parameters::Worth> {
        if !self.dialogs.ids.contains_key(panel::LIST) {
            return Vec::new();
        }
        let held = self.shown();
        let axis = Axis::of(&held, self.rate);
        let editing = self.editing_over(&held);
        let way = panel::Way {
            relative: self.relative,
            moved: &|name| self.moved_by(name),
        };
        panel::worths(&held, &self.domain, &axis, &editing, &self.marked, &way)
            .into_iter()
            .filter_map(|(name, value)| {
                Some(crate::parameters::Worth {
                    id: self.field_id(name)?,
                    value,
                    reads: None,
                    default: None,
                })
            })
            .collect()
    }

    /// What a field's control shows: its parameter.
    fn shows(&self, name: &str) -> Value {
        self.field_id(name)
            .map_or(Value::Null, |id| json!({ "param": id }))
    }

    /// **A report of parameter `id`, the inspector's field `name`**: a gesture's
    /// begin, its value or its end, or a value alone. The value is written on
    /// every note marked, as the roll would write it, over the sequence as the
    /// gesture found it; the values of one gesture are one entry.
    fn field_event(
        &mut self,
        id: i32,
        name: &str,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let writer = values.first().map_or(0, crate::turn::int);
        match tag {
            "begin" => {
                self.gestures.begin(id, writer, None);
                return (None, Vec::new());
            }
            "end" => {
                self.gestures.end(id, writer);
                return (None, Vec::new());
            }
            _ => {}
        }
        let Some(value) = crate::turn::spoken_number(tag, values) else {
            return (None, Vec::new());
        };
        let start = match self.gestures.open_on(id).cloned().flatten() {
            Some(start) => start,
            None => {
                let sequence = self.held().clone();
                let page = self.page_over(&sequence);
                let read = page.as_deref().unwrap_or(&sequence);
                let change = panel::is_change(
                    read,
                    &self.domain,
                    &Axis::of(read, self.rate),
                    &self.editing_over(read),
                    &self.marked,
                    self.relative,
                    name,
                );
                let start = Box::new(Taken {
                    sequence,
                    moved: change.then(|| self.gestures.moved(id)),
                });
                if let Some(kept) = self.gestures.open_on(id) {
                    *kept = Some(start.clone());
                }
                start
            }
        };
        let from = &start.sequence;
        let page = self.page_over(from);
        let read = page.as_deref().unwrap_or(from);
        let report = panel::report(
            read,
            &self.domain,
            &Axis::of(read, self.rate),
            &self.editing_over(read),
            &self.marked,
            name,
            value,
            start.moved,
        );
        let (reason, mut corrections) = match report {
            Some((report, moved)) => {
                // every other edit interrupts the gestures: this one is theirs
                let was = self.gestures.makes(id, moved);
                let roll = self.widget.map_or(0, i64::from);
                let (reason, mut corrections) =
                    self.written(Some(from), roll, "notes", &report, out);
                self.gestures
                    .made(id, reason.is_some() && !out.changed, was);
                if !out.changed {
                    // what stands was said with the change it did not make
                    corrections.retain(|c| c.widget != i64::from(id));
                }
                if out.record.is_some() {
                    out.continuing = self.gestures.recorded(id);
                }
                (reason, corrections)
            }
            None => (Some("no note is selected".into()), self.panel_corrections()),
        };
        let worth = self.worths().into_iter().find(|w| w.id == id);
        crate::parameters::answered(id, value, worth.as_ref(), &mut corrections);
        (reason, corrections)
    }

    /// **The notes marked are others**: a field is of them from here on, so the
    /// gestures on it are over.
    fn mark(&mut self, marked: Vec<u64>) {
        if marked == self.marked {
            return;
        }
        self.marked = marked;
        self.fields_begin_again();
    }

    /// The gestures on every field of the inspector are over, and how far each
    /// moved the notes with them.
    fn fields_begin_again(&mut self) {
        for name in panel::fields() {
            if let Some(id) = self.field_id(name) {
                self.gestures.close(id);
            }
        }
    }

    /// **Where the position cursor stands**, which is the playback's
    /// ([`crate::editing`]): told before what the window asks at it.
    pub fn stand(&mut self, beat: f64) {
        self.cursor = beat.max(0.0);
    }

    /// What the panel's widgets are corrected with: none while it is hidden.
    fn panel_corrections(&self) -> Vec<Correction> {
        if !self.panel {
            return Vec::new();
        }
        let worths = self.worths();
        let mut corrections: Vec<Correction> = worths.iter().map(|w| w.correction()).collect();
        let held = self.shown();
        let axis = Axis::of(&held, self.rate);
        corrections.extend(panel::corrections(
            &held,
            &self.domain,
            &axis,
            &self.editing_over(&held),
            &self.marked,
            &self.dialogs.ids,
            &|name| self.shows(name),
            &panel::Way {
                relative: self.relative,
                moved: &|name| self.moved_by(name),
            },
        ));
        corrections
    }

    /// **A report from the panel's list**, rows chosen, marked on the roll; or
    /// from its switch, which says what the fields are. A
    /// field's is its parameter's ([`Self::field_event`]).
    fn panel_said(&mut self, name: &str, tag: &str, values: &[Value]) -> Vec<Correction> {
        if name == panel::RELATIVE
            && tag != "focus"
            && let Some(value) = crate::turn::spoken_number(tag, values)
        {
            self.relative = value != 0.0;
            self.fields_begin_again();
            return self.panel_corrections();
        }
        if name != panel::LIST || tag != "select" {
            return Vec::new();
        }
        let rows: Vec<usize> = values
            .iter()
            .filter_map(Value::as_f64)
            .map(|v| v.max(0.0) as usize)
            .collect();
        let marked = panel::ids_of_rows(&self.shown(), &rows);
        self.mark(marked);
        let mut corrections = vec![Correction {
            widget: self.widget.map_or(0, i64::from),
            props: json!({ "selected": self.marked }),
        }];
        corrections.extend(self.panel_corrections());
        corrections
    }

    /// What `widget` is corrected with, whole, or nothing for one that is not
    /// the roll.
    fn resync_widget(&self, widget: i64) -> Vec<Correction> {
        if self.widget.map(i64::from) != Some(widget) {
            return Vec::new();
        }
        let now = self.standing();
        let said = self.said(&now, None);
        self.told.replace(Some(now));
        said
    }

    /// **What the window is not drawing yet** of the sequence as it stands:
    /// the lists of the roll that differ from the ones it was last told or a
    /// hand left it, and no other. What an edit left is compared and not
    /// declared, since reading the sequence once is what it takes.
    fn moved(&self) -> Vec<Correction> {
        if self.widget.is_none() {
            return Vec::new();
        }
        let now = self.standing();
        let said = self.said(&now, self.told.borrow().as_ref());
        self.told.replace(Some(now));
        said
    }

    /// **What a hand drew**, which the window goes on drawing unless it is told
    /// otherwise, by the report `tag` of it: the notes are taken as reported,
    /// and any other list is said again, where the edit leaves it as it was
    /// too.
    fn drew(&self, tag: &str, report: &[Value]) {
        let mut told = self.told.borrow_mut();
        let Some(told) = told.as_mut() else { return };
        match tag {
            "notes" => told.reordered |= told.roll.drawn_by_hand(report),
            "osc" => told.drawn_over.push("osc"),
            "markers" | "changes" => {
                for props in told.beside.values_mut() {
                    props.remove(tag);
                }
            }
            _ if tag == "points" || roll::lanes::CURVE_VERBS.contains(&tag) => {
                told.drawn_over
                    .extend(["curves", "layers", "points", "lines"]);
            }
            _ => {}
        }
    }

    /// **What the window is to show**, as the sequence and the window's own
    /// choices stand.
    fn standing(&self) -> Told {
        let drawn = {
            let held = self.shown();
            let axis = Axis::of(&held, self.rate);
            roll::project(&held, &self.domain, &axis, &self.editing_over(&held))
        };
        self.standing_with(drawn)
    }

    /// [`Self::standing`], of a roll that draws `drawn`.
    fn standing_with(&self, drawn: roll::Projection) -> Told {
        let held = self.shown();
        let axis = Axis::of(&held, self.rate);
        let mut props = Map::new();
        if let Ok(map) = serde_json::to_string(&axis.map) {
            props.insert("tempo_map".into(), json!(map));
        }
        // the display's own props; the lists it empties are stated by
        // `said`
        self.display.apply(&mut props);
        // The time range is drawn where the hand sweeps one, so a span set
        // from the client shows as the band a sweep leaves.
        let (start, len) = self.range.map_or((0.0, 0.0), |(a, b)| {
            let start = axis.units(a);
            (start, axis.units(b) - start)
        });
        props.insert("sel_start".into(), json!(start));
        props.insert("sel_len".into(), json!(len));
        // said with the map alone ([`Self::said`]): the cursor stays on its beat
        props.insert("cursor".into(), json!(axis.units(self.cursor).round()));
        // the switch is the window's own, so a correction states it too
        props.insert("midi_in".into(), self.painted_from());
        props.insert("grid".into(), json!(self.grid));
        props.insert("grid_snap".into(), json!(self.snap));
        props.insert(crate::grid::LINES.into(), json!(self.grid_lines));
        props.insert("tool".into(), json!(self.tool));
        props.insert("part".into(), json!(self.part_drawn(&held, &axis)));
        let ruler = self.time_ruler(&drawn.bars, &held);
        if let Some(ruler) = &ruler {
            ruler.rule(&mut props);
        }
        // the lanes read the sequence again
        drop(held);
        if self.tabbed() {
            props.insert("lane".into(), json!(self.lane_shown()));
            props.insert("lane_tabs".into(), self.lane_tabs());
        }
        let mut beside = std::collections::BTreeMap::new();
        // the ruler counts in the window's unit, on the sequence's tempo,
        // and states how the views follow the playing cursor
        if let Some(ruler) = ruler {
            let strip = ruler.widget();
            let mut flat = Map::new();
            flat.insert("ruler".into(), json!(ruler.unit.prop()));
            for key in ["tempo_map", "bars", "markers", "changes", "follow"] {
                if let Some(value) = strip["axes"]["x"].get(key) {
                    flat.insert(key.into(), value.clone());
                }
            }
            beside.insert(i64::from(ruler.id), flat);
        }
        Told {
            roll: drawn,
            reordered: false,
            drawn_over: Vec::new(),
            props,
            beside,
        }
    }

    /// **The corrections that take a window that shows `told` to `now`**, or
    /// one that shows nothing known. The panels are read as they stand: what
    /// they show beside the list of events is a few fields.
    fn said(&self, now: &Told, told: Option<&Told>) -> Vec<Correction> {
        let Some(widget) = self.widget.map(i64::from) else {
            return Vec::new();
        };
        let names = told.map(|told| {
            let mut names = told.roll.moved(&now.roll, told.reordered);
            names.extend(&told.drawn_over);
            names
        });
        let mut props = lists(&now.roll, &self.symbols, names.as_deref());
        self.display.apply(&mut props);
        props.extend(now.props.clone());
        if let Some(told) = told {
            // a hand and the playback move the cursor, and the window knows:
            // what it does not is that its beat is at another time
            let recounted = told.props.get("tempo_map") != now.props.get("tempo_map");
            props.retain(|key, value| match key.as_str() {
                "cursor" => recounted,
                _ => told.props.get(key) != Some(value),
            });
        }
        let mut corrections = vec![Correction {
            widget,
            props: Value::Object(props),
        }];
        for (widget, props) in &now.beside {
            let mut props = props.clone();
            if let Some(told) = told.and_then(|told| told.beside.get(widget)) {
                props.retain(|key, value| told.get(key) != Some(value));
            }
            corrections.push(Correction {
                widget: *widget,
                props: Value::Object(props),
            });
        }
        corrections.retain(|c| told.is_none() || c.props != json!({}));
        corrections.extend(self.panel_corrections());
        corrections.extend(self.display_corrections());
        corrections.extend(self.tempo_corrections());
        corrections
    }

    /// **Every widget of the window, corrected**, whatever it shows.
    pub fn resync_all(&self, version: i64) -> Answer {
        let corrections = self
            .widget
            .map_or_else(Vec::new, |w| self.resync_widget(i64::from(w)));
        conversation::answer(0, version, None, corrections)
    }

    /// **What the window is told of an edit of its sequence** it did not make:
    /// what it is not drawing yet, or the version alone.
    pub(crate) fn sequence_moved(&self, version: i64) -> Answer {
        conversation::answer(0, version, None, self.moved())
    }

    /// Answers the stamp a [`Kind::Step`] carried, once the caller has walked.
    pub fn acknowledge(&self, seq: i64, version: i64, reason: Option<String>) -> Answer {
        conversation::answer(seq, version, reason, Vec::new())
    }

    /// **One message from the host**, read and answered ([`turn::turn`]).
    pub fn event(&mut self, event: &Event, version: i64) -> Outcome {
        turn::turn(self, event, version)
    }

    /// **The payloads of a history step**, applied to the sequence: whether it
    /// changed, and what puts each back when another structure of the same
    /// step refuses it ([`put_back`](Self::put_back)).
    pub(crate) fn apply_step(&mut self, payloads: &[Opaque]) -> (bool, Vec<EventsIntent>) {
        self.gestures.interrupted();
        step_of(&mut self.held(), payloads)
    }

    /// Puts back what [`apply_step`](Self::apply_step) did.
    pub(crate) fn put_back(&mut self, done: Vec<EventsIntent>) {
        step_back(&mut self.held(), done);
    }

    fn gesture(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if tag == "lane" {
            return self.lane_said(values);
        }
        // the divider over the lane, let go of
        if tag == "lane_height" {
            let height = values.first().cloned().unwrap_or_default();
            return self.set_display(&json!({ "lane_height": height }));
        }
        if tag == "selection" {
            // A sweep's time range, on the axis's samples, kept in beats: the
            // span the space bar plays. A range of no length is none.
            let axis = Axis::of(&self.held(), self.rate);
            let at = |i: usize| {
                values
                    .get(i)
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0)
                    .max(0.0)
            };
            let (start, len) = (at(0), at(1));
            self.range = (len > 0.0).then(|| (axis.beat(start), axis.beat(start + len)));
            out.span = Some(self.range.map_or(Value::Null, |(a, b)| json!([a, b])));
            // **A selection let go puts the cursor at its start**, and the
            // music with it, as in every application
            if values.last().and_then(Value::as_bool) == Some(true)
                && let Some((from, _)) = self.range
            {
                out.locate = Some(from);
            }
            return (None, Vec::new());
        }
        if tag == "markers" && self.dialogs.ids.get(RULER).map(|id| i64::from(*id)) == Some(widget)
        {
            // **a hand on the ruler's markers**: what it did, written into
            // the sequence's markers whole, one edit
            self.drew(tag, values);
            let (why, roll) = self.markers_said(values, out);
            let corrections = match why {
                Some(_) => self.resync_widget(roll),
                None => self.moved(),
            };
            return (why, corrections);
        }
        if tag == "locate" {
            // A click on the ruler: the reader put the position cursor there,
            // on the axis's sample, which the sequence's tempo map reads as a
            // beat. It is not a seek -- the playhead is never placed.
            if let Some(units) = values.first().and_then(Value::as_f64) {
                out.locate = Some(Axis::of(&self.held(), self.rate).beat(units.max(0.0)));
            }
            return (None, Vec::new());
        }
        if tag == "marked" {
            // what the hand marked on the roll: the panel follows it
            let marked = values
                .iter()
                .filter_map(Value::as_f64)
                .map(|v| v.max(0.0) as u64)
                .collect();
            self.mark(marked);
            return (None, self.panel_corrections());
        }
        if roll::SELECTIONS.contains(&tag) {
            // what the hand marks is the window's: no edit, the roll's
            // selection corrected
            let ids: Vec<u64> = values
                .iter()
                .filter_map(Value::as_f64)
                .map(|v| v.max(0.0) as u64)
                .collect();
            let held = self.shown();
            let chosen =
                roll::select_like(&held, tag, &ids, &self.domain, &self.editing_over(&held));
            drop(held);
            if chosen.is_empty() {
                return (Some("nothing is selected".into()), Vec::new());
            }
            let mut corrections = vec![Correction {
                widget,
                props: json!({ "selected": chosen }),
            }];
            self.mark(chosen);
            corrections.extend(self.panel_corrections());
            return (None, corrections);
        }
        if matches!(tag, "copy" | "cut") {
            // **the notes whole**, as the sequence has them and not as the
            // roll draws them
            if tag == "cut" && !self.editable {
                return (Some(crate::notes::READ_ONLY.into()), Vec::new());
            }
            let copied = {
                let held = self.shown();
                let axis = Axis::of(&held, self.rate);
                roll::copies::copy(&held, values, &axis, &self.domain)
            };
            let Some(copied) = copied else {
                return (Some("nothing is selected".into()), Vec::new());
            };
            out.clipboard = Some(copied.to_json());
            if tag == "copy" {
                return (None, Vec::new());
            }
        }
        if tag == "paste" {
            return self.pasted(widget, values, out);
        }
        if !matches!(
            tag,
            "notes"
                | "cut"
                | "osc"
                | "points"
                | "join"
                | "unjoin"
                | "split"
                | "step_up"
                | "step_down"
                | "octave_up"
                | "octave_down"
        ) && !clausters_editing::notes::notation::ARTICULATIONS.contains(&tag)
            && !clausters_editing::notes::lanes::CURVE_VERBS.contains(&tag)
        {
            return (None, Vec::new());
        }
        self.written(None, widget, tag, values, out)
    }

    /// **The clipboard's notes written at a position**, and selected.
    fn pasted(
        &mut self,
        widget: i64,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let held = |of: &Self| -> std::collections::HashSet<u64> {
            of.held().events.iter().map(|e| e.id).collect()
        };
        let before = held(self);
        let (said, mut corrections) = self.written(None, widget, "paste", values, out);
        let mut new: Vec<u64> = held(self).difference(&before).copied().collect();
        if new.is_empty() {
            return (said, corrections);
        }
        new.sort_unstable();
        corrections.push(Correction {
            widget,
            props: json!({ "selected": new }),
        });
        self.mark(new);
        corrections.extend(self.panel_corrections());
        (said, corrections)
    }

    /// **A report of the roll written into the sequence**: one edit, one entry.
    /// With `from` the report is read over that, the sequence as a gesture found
    /// it, and what it makes of it is what the sequence is now.
    fn written(
        &mut self,
        from: Option<&EventSequence>,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.editable {
            return (
                Some(crate::notes::READ_ONLY.into()),
                self.resync_widget(widget),
            );
        }
        if from.is_none() {
            self.drew(tag, values);
        }
        let edited = {
            let mut sequence = self.held();
            let start = from.unwrap_or(&sequence);
            let page = self.page_over(start);
            let read = page.as_deref().unwrap_or(start);
            let axis = Axis::of(read, self.rate);
            let editing = self.editing_over(read);
            let intake = roll::intake(read, tag, values, &axis, &self.domain, &editing);
            if let Some(why) = intake.refusal {
                drop(sequence);
                return (Some(why), self.resync_widget(widget));
            }
            let Some(payload) = intake.payloads.into_iter().next() else {
                return (None, Vec::new());
            };
            let Ok(intent) = serde_json::from_value::<EventsIntent>(payload) else {
                return (None, Vec::new());
            };
            // what it makes of the sequence as the gesture found it is what
            // the sequence is now, the notes it named before and not now too;
            // and so with what an edit of its page makes of it
            let edited = match (from, &page) {
                (None, None) => sequence.edit(intent),
                _ => Self::made(start, page.as_deref(), intent).and_then(|made| {
                    let intent = events::amend::between(&sequence, &made).0;
                    sequence.edit(intent)
                }),
            };
            match edited {
                Ok(change) => change.applied.then(|| {
                    (
                        recorded(&change, &intake.label),
                        change.renumbered,
                        intake.said,
                    )
                }),
                Err(why) => {
                    drop(sequence);
                    return (Some(why), self.resync_widget(widget));
                }
            }
        };
        let mut said = None;
        if let Some((record, renumbered, left_out)) = edited {
            said = left_out.or_else(|| events::ids::describe(&renumbered));
            self.gestures.interrupted();
            out.record = Some(record);
            out.changed = true;
            out.version += 1;
        }
        // The roll learns the ids the sequence gave the notes the hand made,
        // and what it did not draw of what they are now.
        (said, self.moved())
    }
}

/// **An edit as the entry it leaves**: what it changed, forward and back.
fn recorded(change: &events::Change, label: &str) -> Record {
    Record {
        label: label.into(),
        legs: vec![leg_of(change)],
    }
}

/// [`recorded`]'s one leg, which a page over a sequence leaves too.
pub(crate) fn leg_of(change: &events::Change) -> Leg {
    let forward = events::payload(&change.forward);
    Leg {
        key: events::coalesce_key(&forward).unwrap_or_default(),
        forward: json!({ "edit": forward.0 }),
        backward: events::payload(&change.backward).0,
        ..Leg::default()
    }
}

/// **The payloads of a history step applied to `sequence`**: whether it
/// changed, and what puts each back, in the order they were done.
pub(crate) fn step_of(
    sequence: &mut EventSequence,
    payloads: &[Opaque],
) -> (bool, Vec<EventsIntent>) {
    let mut done = Vec::new();
    for payload in payloads {
        let payload = payload.0.get("edit").unwrap_or(&payload.0);
        let Ok(intent) = serde_json::from_value::<EventsIntent>(payload.clone()) else {
            continue;
        };
        if let Ok(change) = sequence.edit(intent)
            && change.applied
        {
            done.push(change.backward);
        }
    }
    (!done.is_empty(), done)
}

/// Puts back what [`step_of`] did to `sequence`.
pub(crate) fn step_back(sequence: &mut EventSequence, done: Vec<EventsIntent>) {
    for back in done.into_iter().rev() {
        // what it names is what the step left
        let _ = sequence.edit(back);
    }
}

impl Converse for NotesEditor {
    type Outcome = Outcome;

    fn conversation(&mut self) -> &mut Conversation {
        &mut self.conversation
    }

    fn window_id(&self) -> Option<i32> {
        self.window
    }

    fn closed(&mut self) {
        self.window = None;
        self.dialogs.closed();
        self.leaving = None;
    }

    fn asks_to_close(&self) -> bool {
        self.asks
    }

    fn has_close_form(&self) -> bool {
        self.dialogs.numbered(dialogs::forms())
    }

    fn asking(&self) -> bool {
        self.dialogs.up().is_some()
    }

    fn on_disk(&mut self) -> Vec<&mut crate::on_disk::OnDisk> {
        self.disk.iter_mut().collect()
    }

    fn unsaved(&self) -> bool {
        NotesEditor::unsaved(self)
    }

    fn ask_before(
        &mut self,
        leaving: crate::closing::Leaving,
        _out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.dialogs.numbered(dialogs::forms()) {
            return (
                Some(
                    "this window has changes that are not saved, and no form to ask about them"
                        .into(),
                ),
                Vec::new(),
            );
        }
        self.leaving = Some(leaving);
        (
            None,
            forms::corrections(
                self.dialogs
                    .open(dialogs::Form::Close, std::collections::BTreeMap::new()),
            ),
        )
    }

    fn change_now(&mut self, change: crate::closing::FileChange, out: &mut Outcome) {
        out.file = Some(change);
    }

    fn ask_on_disk(&mut self, asked: &crate::on_disk::Asked) -> (Option<String>, Vec<Correction>) {
        if !self.dialogs.numbered(dialogs::forms()) {
            return (asked.told(), Vec::new());
        }
        let form = match asked {
            crate::on_disk::Asked::Changed(_) => dialogs::Form::Changed,
            crate::on_disk::Asked::Gone(_) => dialogs::Form::Gone,
        };
        let values = [(forms::SAYS.to_string(), asked.says())].into();
        (None, forms::corrections(self.dialogs.open(form, values)))
    }

    fn is_button(&self, widget: i64) -> bool {
        self.dialogs.is_button(widget)
    }

    fn history_list(&self) -> Option<i32> {
        self.dialogs.ids.get(crate::history_list::NAME).copied()
    }

    fn owns(&self, widget: i64, _tag: &str) -> bool {
        self.widget.map(i64::from) == Some(widget)
            || self.dialogs.name(widget).is_some()
            || self.field_of(widget).is_some()
            || self.tempo_field(widget).is_some()
    }

    /// **The files a roll reads, let go over it**: each opened in a roll of
    /// its own, this one left as it is.
    fn dropped(
        &mut self,
        widget: i64,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<Option<String>> {
        (self.widget.map(i64::from) == Some(widget)).then(|| {
            out.opens = crate::kinds::dropped_files(values);
            out.opens
                .is_empty()
                .then(|| "a roll opens MIDI files, sequences and scores".to_string())
        })
    }

    fn resync(&mut self, widget: i64) -> Vec<Correction> {
        // the ruler is drawn with the roll: a refused press on its markers
        // is corrected by the roll's resync, which states the ruler too
        let ruler = self.dialogs.ids.get(RULER).map(|id| i64::from(*id));
        match (ruler == Some(widget), self.widget) {
            (true, Some(roll)) => self.resync_widget(i64::from(roll)),
            _ => self.resync_widget(widget),
        }
    }

    fn route(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if let Some((id, name)) = self.field_of(widget) {
            return self.field_event(id, &name, tag, values, out);
        }
        if let Some(field) = self.tempo_field(widget) {
            let done = self.tempo_event(widget, field, tag, values, out);
            return done.unwrap_or_default();
        }
        if let Some(name) = crate::panels::named(&self.dialogs.ids, widget).map(str::to_string) {
            return crate::panels::reported(self, &name, tag, values, out);
        }
        if let Some(name) = self.dialogs.name(widget).map(str::to_string) {
            // the ruler's press and sweep are the roll's: a locate, a range
            if name == RULER {
                if let Some(done) = self.change_event(widget, tag, values, out) {
                    return done;
                }
                return self.gesture(widget, tag, values, out);
            }
            if let Some(done) = self.tempo_event(widget, &name, tag, values, out) {
                return done;
            }
            if panel::names().contains(&name) {
                return (None, self.panel_said(&name, tag, values));
            }
            if display::names().contains(&name) {
                return self.display_said(&name, tag, values);
            }
            return self.form_said(&name, tag, values, out);
        }
        self.gesture(widget, tag, values, out)
    }

    /// **The space bar over the window is a play**, the window's own verb
    /// (the window says `plays`): what it asks of the playback, with the loop
    /// switch the host sends beside it and the time range a sweep left -- the
    /// audio editor's pass, over a roll.
    fn window_verb(
        &mut self,
        message: &conversation::Message,
        args: &[Value],
        out: &mut Outcome,
    ) -> bool {
        if message.addr != "/gui_event" || !message.is_window {
            return false;
        }
        // **a file of Open Recent** is opened as the Open form's is
        if let Some(path) = crate::chrome::recent_pick(args) {
            out.turn = Kind::Route;
            let why = self.open_chosen(&[path], out);
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                why,
                Vec::new(),
            ));
            return true;
        }
        // **The roll's file**, for a roll that has one
        if let Some((why, shown)) = self.file_verb(&message.tag.clone(), out) {
            out.turn = Kind::Route;
            out.answer = Some(conversation::answer(message.seq, out.version, why, shown));
            return true;
        }
        // **The snap-to-grid switch** (G, the View menu): the window's own
        // state, so nothing is recorded and the roll is told
        if MODE_VERBS.contains(&message.tag.as_str())
            || roll::CHANNEL_VERBS.contains(&message.tag.as_str())
        {
            let tag = message.tag.clone();
            out.turn = Kind::Route;
            let mut shown = Vec::new();
            let values = args.get(4..).unwrap_or_default();
            let why = self.mode_verb(&tag, values, out, &mut shown);
            shown.extend(self.glyphs_owed());
            let roll = self.widget.map_or(0, i64::from);
            shown.extend(self.resync_widget(roll));
            out.answer = Some(conversation::answer(message.seq, out.version, why, shown));
            return true;
        }
        // **A panel shown or hidden**: the window is drawn again, with it
        // or without it
        if let Some((reason, corrections)) = crate::panels::turn(self, &message.tag, out) {
            out.turn = Kind::Route;
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                reason,
                corrections,
            ));
            return true;
        }
        // **The tempo and the meter**, changed
        if crate::tempo_panel::VERBS.contains(&message.tag.as_str()) {
            out.turn = Kind::Route;
            let values = args.get(4..).unwrap_or_default();
            let why = self.tempo_verb(&message.tag, values, out);
            let roll = self.widget.map_or(0, i64::from);
            let shown = self.resync_widget(roll);
            out.answer = Some(conversation::answer(message.seq, out.version, why, shown));
            return true;
        }
        // **Armed, or let go**: `{"on"}` from a script, the other state from a
        // key
        if message.tag == ARM {
            let values = args.get(4..).unwrap_or_default();
            let on = crate::turn::verb_args::<Value>(values).and_then(|a| a["on"].as_bool());
            let why = self.arm(on.unwrap_or(!self.armed)).err();
            out.turn = Kind::Route;
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                why,
                Vec::new(),
            ));
            return true;
        }
        // which input it listens to and which output its notes go out of: a
        // pick of the list, or a script's
        let picked = args.get(4..).unwrap_or_default();
        let chosen = match message.tag.as_str() {
            crate::transport::MIDI_INPUT => {
                self.midi_input = crate::transport::midi_port_of(picked, "input");
                true
            }
            crate::transport::MIDI_OUTPUT => {
                self.midi_output = crate::transport::midi_port_of(picked, "output");
                true
            }
            _ => false,
        };
        if chosen {
            out.turn = Kind::Route;
            let shown = self.resync_widget(self.widget.map_or(0, i64::from));
            out.answer = Some(conversation::answer(message.seq, out.version, None, shown));
            return true;
        }
        // the box's part alone, or the whole sequence
        if message.tag == KEEP_TO_BOX {
            let why = self.keep_to_box(!self.keeps_to_box).err();
            out.turn = Kind::Route;
            let shown = self.resync_widget(self.widget.map_or(0, i64::from));
            out.answer = Some(conversation::answer(message.seq, out.version, why, shown));
            return true;
        }
        // the overview shown, or hidden: the window's own, drawn again
        if message.tag == crate::overview::VERB {
            self.overview = !self.overview;
            out.turn = Kind::Route;
            out.restructure = true;
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                None,
                Vec::new(),
            ));
            return true;
        }
        let tool = roll::tool_of_verb(&message.tag);
        let unit = crate::ruler::Unit::of_verb(&message.tag);
        let follow = crate::follow::Follow::of_verb(&message.tag);
        let grid = crate::grid::of_verb(&message.tag);
        if message.tag == SNAP_VERB
            || message.tag == crate::grid::LINES
            || message.tag == MONOPHONIC_VERB
            || tool.is_some()
            || unit.is_some()
            || follow.is_some()
            || grid.is_some()
        {
            if let Some(unit) = unit {
                self.ruler_unit = unit;
            } else if let Some(follow) = follow {
                self.follow = follow;
            } else if let Some(grid) = grid {
                self.grid = grid;
            } else if let Some(tool) = tool {
                self.tool = tool;
            } else if message.tag == SNAP_VERB {
                self.snap = !self.snap;
            } else if message.tag == crate::grid::LINES {
                self.grid_lines = !self.grid_lines;
            } else {
                self.editing.monophonic = !self.editing.monophonic;
            }
            out.turn = Kind::Route;
            let roll = self.widget.map_or(0, i64::from);
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                None,
                self.resync_widget(roll),
            ));
            return true;
        }
        let asked = match message.tag.as_str() {
            crate::transport::RECORD => Some(crate::transport::Asked::Record),
            tag => crate::transport::asked(tag),
        };
        if asked.is_none() && !matches!(message.tag.as_str(), "play" | "loop") {
            return false;
        }
        out.turn = Kind::Route;
        // the loop switch the host sends beside the space bar and `L`; the
        // transport's buttons read the window's own
        let looping = if asked.is_some() {
            self.looping
        } else {
            args.get(4).and_then(Value::as_i64).is_some_and(|v| v != 0)
        };
        self.looping = looping;
        let pass = json!({
            "looping": looping,
            "range": self.range.map(|(a, b)| json!([a, b])),
        });
        // The space bar plays or stops; `L` changes the pass in progress;
        // the play tool plays or pauses and the stop tool stops.
        if asked.is_some() {
            out.transport = asked;
            out.play = Some(pass);
        } else if message.tag == "play" {
            out.play = Some(pass);
        } else {
            out.relooped = Some(pass);
        }
        out.answer = Some(conversation::answer(
            message.seq,
            out.version,
            None,
            Vec::new(),
        ));
        true
    }
}

/// **A notes editor from JSON**: `{"rate", "editable", "domain", "title", "w",
/// "h", "version", "chrome", "midi_in", "grid", "unsaved"}` over `sequence` --
/// `chrome` `false` for a window with no menu bar and no tools, `midi_in`
/// `true` for a roll that paints what is played, `unsaved` `true` for a
/// sequence that is in no file and that nobody else holds, which is then work
/// to save from the start.
pub fn new_json(sequence: Shared, request: &str) -> NotesEditor {
    let opened: Opened = serde_json::from_str(request).unwrap_or_default();
    let mut editor = NotesEditor::new(sequence, opened.rate, opened.version);
    editor.editable = opened.editable;
    if let Some(domain) = opened.domain.and_then(Domain::resolve) {
        editor.domain = domain;
    }
    editor.title = opened.title;
    editor.size = (opened.w, opened.h);
    editor.bare = !opened.chrome;
    editor.midi_in = opened.midi_in;
    editor.grid = opened.grid.max(0.0);
    if opened.unsaved {
        editor.set_saved(super::blank());
    }
    editor
}

/// A sequence of its own, for a caller that hands the editor data rather than
/// a sequence it already shares: the request's `sequence`, or an empty one.
pub fn shared_of(request: &str) -> Shared {
    let sequence = serde_json::from_str::<Value>(request)
        .ok()
        .and_then(|r| r.get("sequence").cloned())
        .and_then(|s| serde_json::from_value::<EventSequence>(s).ok())
        .unwrap_or_default();
    Arc::new(Mutex::new(sequence))
}

/// **One verb of the editor's own door**, over JSON:
///
/// - `window` -- `widget`, `dialogs` (the id of each widget of the dialog,
///   by its name; without all of them the window has none): the GuiDef, the
///   roll under that id.
/// - `dialogs` -- `{"dialogs"}`: the names of the dialog's widgets, for a
///   caller to number and hand to `window`; none for a bare editor.
/// - `props` -- `widget`: what it is corrected with (`{}` for another widget).
/// - `sync` -- `window` (the id it is open in, or `null`), `rate`, `editable`,
///   `midi_in`, `grid` (in beats, `0` for none), `snap` (the snap-to-grid
///   switch), `armed` (answered `{"refused": why}` in the notation mode), `tool` (what a plain press does, [`roll::TOOLS`]: answered
///   `{"refused": why}` for a name none of them has), `monophonic`, `scope` (`{"show": "system"}`, or `"part"` or
///   `"staff"` with its `index`), `voice` (`[staff, voice]`), `channel` (the
///   channel the events mode edits, from 0, or `null` for every one: answered
///   `{"refused": why}` where none is chosen, in notation mode and under
///   MPE), `color_by`
///   (`"voice"`, `"staff"` or `"part"`), `display` (a change of how the roll
///   draws, [`display::Display::set`]: answered `{"refused": why}` for a
///   value none of the settings takes, changing nothing), `domain`,
///   `title`, `w`, `h`: `{}`.
/// - `panels` -- each of the window's panels with whether it is shown
///   ([`crate::panels::read`]).
/// - `grid` -- `{"grid": beats, "snap": bool}`: the grid a note lands on, and
///   whether a hand snaps to it.
/// - `editing` -- how the roll edits ([`Editing`]): `{"monophonic", "mode",
///   "scope", "voice", "channel", "color_by"}`,
///   `"part"`, the beats of the box edited, `tool`, what a plain press on
///   the grid does, `keep_to_box`, whether the roll keeps to the box it was
///   opened from (`null` for one opened from none),
///   `display`, how the roll draws what is beyond its boxes
///   ([`display`]), and `format`, what the
///   sequence is written as ([`events::Format::name`]). The mode is the
///   window's ([`NOTATION_MODE`]), and a conversion into another format makes
///   a copy ([`CONVERSIONS`]).
/// - `state` -- the sequence, whole.
/// - `span` -- `span`: `[start, end]` in beats, or `null`: the time range the
///   space bar plays and the roll draws, as a sweep leaves it. `{}`.
///
/// An unknown verb answers `{}`.
pub fn call_json(editor: &mut NotesEditor, request: &str) -> String {
    let Ok(request) = serde_json::from_str::<Value>(request) else {
        return "{}".into();
    };
    let widget = request.get("widget").and_then(Value::as_i64).unwrap_or(0) as i32;
    match request
        .get("verb")
        .and_then(Value::as_str)
        .unwrap_or_default()
    {
        "window" => {
            // what the caller numbered, by the names the crate gave: a name
            // that is none of them numbers nothing
            let mut names = dialogs::names();
            names.extend(panel::names());
            names.extend(display::names());
            names.extend(crate::panels::names(PANELS));
            names.push(RULER.into());
            names.push(crate::overview::NAME.into());
            names.push(crate::ruler::list::NAME.into());
            names.push(crate::history_list::NAME.into());
            names.extend(crate::tempo_panel::names());
            editor.dialogs.ids = request
                .get("dialogs")
                .and_then(Value::as_object)
                .filter(|_| !editor.bare)
                .map(|map| {
                    map.iter()
                        .filter(|(name, _)| names.contains(name))
                        .filter_map(|(name, id)| Some((name.clone(), id.as_i64()? as i32)))
                        .collect()
                })
                .unwrap_or_default();
            editor.window(widget).to_string()
        }
        "dialogs" if editor.bare => json!({"dialogs": []}).to_string(),
        "dialogs" => {
            let mut names = dialogs::names();
            names.extend(panel::names());
            names.extend(display::names());
            names.extend(crate::panels::names(PANELS));
            names.push(RULER.into());
            names.push(crate::overview::NAME.into());
            names.push(crate::ruler::list::NAME.into());
            names.push(crate::history_list::NAME.into());
            names.extend(crate::tempo_panel::names());
            json!({ "dialogs": names }).to_string()
        }
        // read, and told to no window
        "props" if editor.widget == Some(widget) => {
            let said = editor.said(&editor.standing(), None);
            said.first().map_or("{}".into(), |c| c.props.to_string())
        }
        "props" => "{}".into(),
        // **every widget of the window, corrected**: what the host asks after
        // a script's edit, so the ruler and the panels beside the roll show
        // what moved as the roll does
        "resync" => {
            let version = request.get("version").and_then(Value::as_i64).unwrap_or(0);
            serde_json::to_string(&editor.resync_all(version)).unwrap_or_else(|_| "{}".into())
        }
        "sync" => {
            if let Some(window) = request.get("window") {
                editor.window = window.as_i64().map(|w| w as i32);
            }
            if let Some(rate) = request.get("rate").and_then(Value::as_f64) {
                editor.rate = rate;
            }
            if let Some(editable) = request.get("editable").and_then(Value::as_bool) {
                editor.editable = editable;
            }
            if let Some(midi_in) = request.get("midi_in").and_then(Value::as_bool) {
                editor.midi_in = midi_in;
            }
            if let Some(grid) = request.get("grid").and_then(Value::as_f64) {
                editor.grid = grid.max(0.0);
            }
            if let Some(snap) = request.get("snap").and_then(Value::as_bool) {
                editor.snap = snap;
            }
            if let Some(on) = request.get("monophonic").and_then(Value::as_bool) {
                editor.editing.monophonic = on;
            }
            if let Some(on) = request.get("keep_to_box").and_then(Value::as_bool)
                && let Err(why) = editor.keep_to_box(on)
            {
                return json!({ "refused": why }).to_string();
            }
            if let Some(on) = request.get("armed").and_then(Value::as_bool)
                && let Err(why) = editor.arm(on)
            {
                return json!({ "refused": why }).to_string();
            }
            if let Some(input) = request.get("midi_input") {
                let named = input.as_str().filter(|name| !name.is_empty());
                editor.midi_input = named.map(str::to_string);
            }
            if let Some(output) = request.get("midi_output") {
                let named = output.as_str().filter(|name| !name.is_empty());
                editor.midi_output = named.map(str::to_string);
            }
            if let Some(tool) = request.get("tool").and_then(Value::as_str) {
                let Some(tool) = roll::tool_named(tool) else {
                    return json!({ "refused": format!(
                        "a roll's tools are select, draw, erase, split and stretch, not {tool:?}"
                    ) })
                    .to_string();
                };
                editor.tool = tool;
            }
            if let Some(scope) = request
                .get("scope")
                .and_then(|s| serde_json::from_value::<Scope>(s.clone()).ok())
            {
                editor.editing.scope = scope;
            }
            if let Some(voice) = request
                .get("voice")
                .and_then(|v| serde_json::from_value::<[usize; 2]>(v.clone()).ok())
            {
                editor.editing.voice = voice;
            }
            if let Some(channel) = request.get("channel") {
                let channel = channel.as_f64().map(|c| c.clamp(0.0, 15.0) as u8);
                if let Some(why) = editor.choose_channel(channel) {
                    return json!({ "refused": why }).to_string();
                }
            }
            if let Some(lane) = request.get("lane").and_then(Value::as_str) {
                editor.lane = lane.into();
            }
            if let Some(display) = request.get("display")
                && let Err(why) = editor.display.set(display)
            {
                return json!({ "refused": why }).to_string();
            }
            if let Some(color_by) = request
                .get("color_by")
                .and_then(|c| serde_json::from_value::<ColorBy>(c.clone()).ok())
            {
                editor.editing.color_by = color_by;
            }
            if let Some(domain) = request
                .get("domain")
                .and_then(|d| serde_json::from_value::<Domain>(d.clone()).ok())
                .and_then(Domain::resolve)
            {
                editor.domain = domain;
            }
            if let Some(title) = request.get("title").and_then(Value::as_str) {
                editor.title = title.into();
            }
            if let Some(asks) = request.get("asks").and_then(Value::as_bool) {
                editor.asks = asks;
            }
            if let Some(path) = request.get("path") {
                editor.path = path.as_str().map(str::to_string);
                editor.disk =
                    crate::on_disk::taken(editor.disk.take(), editor.path.as_deref(), |b| {
                        crate::file::FileWindow::more_in(&*editor, b)
                    });
            }
            if let (Some(w), Some(h)) = (
                request.get("w").and_then(Value::as_i64),
                request.get("h").and_then(Value::as_i64),
            ) {
                editor.size = (w, h);
            }
            "{}".into()
        }
        "state" => serde_json::to_string(&*editor.held()).unwrap_or_else(|_| "{}".into()),
        "range" => json!({ "range": editor.range }).to_string(),
        "grid" => json!({ "grid": editor.grid, "snap": editor.snap }).to_string(),
        "recording" => json!({
            "recording": editor.recording,
            "armed": editor.armed,
            "midi_input": editor.midi_input,
            "midi_output": editor.midi_output,
        })
        .to_string(),
        crate::panels::READ => crate::panels::read(editor).to_string(),
        "editing" => {
            let mut said = json!(editor.editing());
            said["format"] = json!(editor.held().format().name());
            said["lane"] = json!(editor.lane_shown());
            said["display"] = json!(editor.display);
            said["tool"] = json!(editor.tool);
            said["keep_to_box"] = json!(editor.keeps());
            said.to_string()
        }
        "span" => {
            editor.range = request
                .get("span")
                .and_then(Value::as_array)
                .and_then(|r| Some((r.first()?.as_f64()?, r.get(1)?.as_f64()?)))
                .filter(|(a, b)| b > a);
            "{}".into()
        }
        _ => "{}".into(),
    }
}

crate::file::application!(NotesEditor);

impl crate::file::FileWindow for NotesEditor {
    fn binding(&self) -> i64 {
        self.binding
    }

    fn file_path(&self) -> Option<String> {
        self.path.clone()
    }

    fn written_as(&self) -> &'static [forms::FileType] {
        super::file::written(self.held().format())
    }

    fn is_copy(&self, path: &str) -> bool {
        super::file::is_copy(self.held().format(), path)
    }

    fn left_out(&self, path: &str) -> Option<String> {
        // what cannot be written says so when it is
        let left = super::file::left_out(&self.held(), path).ok()?;
        (!left.is_empty()).then(|| super::file::sentence(&left))
    }

    fn ask_copy(&mut self, path: &str, says: String) -> (Option<String>, Vec<Correction>) {
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some(says), Vec::new());
        }
        let values = [
            (forms::SAYS.to_string(), says),
            (forms::PATH.to_string(), path.to_string()),
        ]
        .into();
        (
            None,
            forms::corrections(self.dialogs.open(dialogs::Form::LeftOut, values)),
        )
    }

    fn has_document(&self) -> bool {
        self.document
    }

    fn no_file(&self) -> Option<&'static str> {
        self.view.then_some(NO_FILE)
    }

    fn confirm_saved(&mut self, saved: &crate::file::Saved) {
        self.path = Some(saved.path.clone());
        if let Ok(sequence) = serde_json::from_slice(&saved.revision) {
            self.set_saved(sequence);
        }
    }

    fn disk(&self) -> Option<&crate::on_disk::OnDisk> {
        self.disk.as_ref()
    }

    fn disk_mut(&mut self) -> &mut Option<crate::on_disk::OnDisk> {
        &mut self.disk
    }

    /// What writing the sequence over the file it was read from leaves out:
    /// nothing, where it is merged into it ([`super::file::write_over`]).
    fn lost(&self) -> Option<String> {
        let original = self.disk.as_ref()?.bytes()?;
        super::file::write_over(original, &self.held()).ok()?.lost
    }

    fn ask_over(&mut self, says: String) -> (Option<String>, Vec<Correction>) {
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some(crate::on_disk::refused(&says)), Vec::new());
        }
        let values = [(forms::SAYS.to_string(), says)].into();
        (
            None,
            forms::corrections(self.dialogs.open(dialogs::Form::Over, values)),
        )
    }

    fn replace_document(&mut self, contents: &[u8], path: Option<String>) -> Option<Value> {
        let left = self.left();
        self.leave_sequence(serde_json::from_slice(contents).unwrap_or_default());
        self.document = true;
        self.path = path;
        self.start_over();
        left
    }

    fn let_go(&mut self) -> Option<Value> {
        let left = self.left();
        self.leave_sequence(EventSequence::default());
        self.document = false;
        self.path = None;
        self.start_over();
        left
    }

    /// The sequence as the kind of file `path` names
    /// ([`super::file::write_as`]), and the sequence itself, which the window
    /// compares itself with.
    fn write_file(&self, path: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
        // read before the sequence is held: `written_as` holds it too, and
        // the lock is not reentrant
        let over = crate::kinds::saved_over(path, self.written_as());
        let held = self.held();
        // **a file of the format it was read from is written over it**, kept
        // whole but for what changed, wherever it is saved
        let original = self.disk.as_ref().and_then(|d| d.bytes());
        let contents = match original {
            Some(original) if over => super::file::write_over(original, &held)?.contents,
            _ => super::file::write_as(&held, path)?,
        };
        let revision = serde_json::to_vec(&*held).map_err(|e| e.to_string())?;
        Ok((contents, revision))
    }

    fn read_file(&self, bytes: &[u8]) -> Result<crate::file::Read, String> {
        let read = super::file::read(bytes, self.scores.0.as_ref())?;
        Ok(crate::file::Read {
            contents: serde_json::to_vec(&read.sequence).map_err(|e| e.to_string())?,
            unread: read.unread,
        })
    }

    /// An empty sequence written for MIDI 1.0.
    fn blank(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(&super::blank()).map_err(|e| e.to_string())
    }

    fn leaving(&mut self) -> &mut Option<crate::closing::Leaving> {
        &mut self.leaving
    }

    fn ask_where(&mut self) -> (Option<String>, Vec<Correction>) {
        let format = self.held().format();
        self.open_file_form(dialogs::Form::SaveAs(format))
    }
}

/// **What a conversion `verb` writes**, the MIDI spec and its name; `None`
/// for the conversion into a sequence, or a verb that is no conversion.
fn spec_of(verb: &str) -> Option<(events::MidiSpec, &'static str)> {
    Some(match verb {
        "convert_midi1" => (events::MidiSpec::Midi1, "MIDI 1.0"),
        "convert_mpe" => (
            events::MidiSpec::Mpe {
                upper: false,
                members: 15,
            },
            "MPE",
        ),
        "convert_midi2" => (events::MidiSpec::Midi2, "MIDI 2.0"),
        _ => return None,
    })
}

/// **Why conversion `verb` is refused over `sequence`**: it is written so
/// already, or holds a curve the other format has no spelling for. `None` for a conversion that makes a copy in another
/// format, or a verb that is no conversion.
fn conversion_refused(verb: &str, sequence: &EventSequence) -> Option<String> {
    let format = sequence.format();
    let same = match verb {
        "convert_events" => !matches!(format, events::Format::Midi(_)),
        _ => spec_of(verb).is_some_and(|(spec, _)| {
            matches!(
                (format, spec),
                (
                    events::Format::Midi(events::MidiSpec::Midi1),
                    events::MidiSpec::Midi1
                ) | (
                    events::Format::Midi(events::MidiSpec::Mpe { .. }),
                    events::MidiSpec::Mpe { .. }
                ) | (
                    events::Format::Midi(events::MidiSpec::Midi2),
                    events::MidiSpec::Midi2
                )
            )
        }),
    };
    same.then(|| {
        spec_of(verb).map_or("the roll edits a sequence already".into(), |(_, name)| {
            format!("the sequence is written as {name} already")
        })
    })
    .or_else(|| sequence.unsayable(spec_of(verb)?.0))
}

mod boxed;
mod mode;
pub mod preferences;
mod tempo;
#[cfg(test)]
mod tests;
