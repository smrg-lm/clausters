//! **The score editor, one turn at a time**: what a gesture on the page or a
//! verb a client calls does to the score, the entry it leaves, and what the
//! window is corrected with.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use clausters_core::math::ratio::Ratio;
use clausters_core::timing::tempomap::TempoMap;
use clausters_document::Opaque;
use clausters_document::clipboard::{Clipboard, Content};
use clausters_document::events::transcription::{self, Transcription};
use clausters_document::events::writeback::write_back;
use clausters_document::events::{self, EventSequence};
use clausters_editing::conversation::{self, Answer, Conversation, Correction};
use clausters_notation::{
    AnyEngraver, Item, NOTE, Op, PAPERS, Page, PageSetup, Pages, Score, Sheet, View, element_place,
    field_of, item_id, layout_options, measure_count, measure_id, pitch_index, pitch_near,
    sheet_to_mei,
};
use clausters_notation::{Interpretation, default_interpretation, performance};

use super::entry::{self, Place};
use super::verbs::{self, Action};
use crate::closing::Leaving;

use super::{Chrome, dialogs, icons, keys, menu, palettes, selection, tools};
use super::{Ids, PAGE_GAP, Shared, Window, correction, scale_for, window};
use crate::turn::{self, Converse, Event, Kind, Leg, Record, int, text};

/// The vocabulary the editor's structure is registered under.
pub const DOMAIN: &str = "score";

/// What the status line says when nothing is selected.
pub const HINT: &str = "click a note to select it, or press N to write notes";

/// **What one turn came to.**
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// What kind of turn the message was.
    pub turn: Kind,
    /// **What to put on the clipboard**, when the turn copied or cut: the
    /// clipboard document holding the passage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clipboard: Option<String>,
    /// **Files to open, each in a window of its own**: the ones let go over
    /// the score, which its holder opens beside this window, left as it is.
    #[serde(skip)]
    pub opens: Vec<String>,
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
    /// The entry to record, when the turn edited the score.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record: Option<Record>,
    /// Whether the score changed.
    pub changed: bool,
    /// **Why a verb a client called was refused**, when it was: the reason
    /// the status line shows, on the handle as well, so a script can tell a
    /// refusal it can do something about (nothing selected) from one it
    /// cannot. `None` for a verb that was not refused, and for every turn
    /// that is not a verb's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// The version after the turn.
    pub version: i64,
    /// **What is selected after the turn**, as the page's element ids, when
    /// the turn moved it -- a press, or a note just written. Not an edit: it
    /// enters no history.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<Vec<String>>,
    /// **The file to write the score to**, when the turn asked for a save. A
    /// file is its holder's to write -- the disk under a native host, the
    /// page's own storage in a tab -- so the editor says where and whoever
    /// drives it writes the score's document there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save: Option<String>,
    /// **Whether to close the window**: the File menu's Close, once nothing
    /// is left unsaved or the writer said not to save it. A turn that also
    /// names a file to save closes once that file is written.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub close: bool,
    /// The revision a store confirmed, when the runtime settled one.
    #[serde(skip)]
    pub saved: Option<Box<crate::file::Saved>>,
    /// What the window left its document as, when it let it go.
    #[serde(skip)]
    pub left: Option<Value>,
    /// **The window's document to change** (File > New, Open, Close file), with
    /// nothing to lose or once the close form was answered. With a file to
    /// save, the change waits for it to be written.
    #[serde(skip)]
    pub file: Option<crate::closing::FileChange>,
    /// **The file to export the score's render to**, and as what:
    /// `{"path", "format"}`, the format `"smf"`, a Standard MIDI File, or
    /// `"clip"`, a MIDI 2.0 Clip File. Its holder renders the score and
    /// writes it, as a sequence writes either.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export: Option<Value>,
    /// **What a play asks of the playback**: `{"looping", "range", "from"}`
    /// -- the space bar over the window, the toolbar's play or the menu's.
    /// `from` is the beat a pass starts at, where the selection starts or
    /// where the cursor was left; `range` is `[start, end]` in beats when
    /// several items are selected, which a loop repeats, or `null`. Whoever
    /// drives the editor plays or stops: the editor holds no transport.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play: Option<Value>,
    /// **What the loop switch asks of a pass in progress**: the same pass,
    /// when `L`, the toolbar or the menu turned the loop on or off.
    #[serde(rename = "loop", skip_serializing_if = "Option::is_none")]
    pub relooped: Option<Value>,
    /// **What a transport button asks of the playback** (the play tool's
    /// pause, the stop tool), beside the pass [`Outcome::play`] names for a
    /// play from a stop.
    #[serde(skip)]
    pub transport: Option<crate::transport::Asked>,
    /// Where the position cursor was placed, as a beat of the score -- a
    /// rewind. Not an edit: a stopped playback is cued there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locate: Option<f64>,
}

turn::turned!(Outcome);

/// How many beats a whole note is in a rendered score: a quarter to the beat,
/// the default interpretation's.
const RENDER_BEAT_UNIT: i64 = 4;

/// **What a score opened to be looked at answers** a change: the window
/// shows it, and the editor that changes it is opened over it with
/// `editable` left on.
pub const READ_ONLY: &str = "this score is open to be looked at, not edited";
/// **A score editor**: a shared score, what is selected on its page, the value
/// a note is written with, and its end of the conversation.
#[derive(Clone)]
pub struct ScoreEditor {
    score: Shared,
    conversation: Conversation,
    window: Option<i32>,
    ids: Option<Ids>,
    /// **Whether the window is the page alone**, with no chrome around it: no
    /// menu bar, no toolbar, no palettes and no dialogs -- none of it
    /// composed, so none of it engraved for, sent or corrected. The keys
    /// stay, since they are the window's and not the menu's, and so does the
    /// status line, which is where a verb refused says why. It is
    /// how a holder that edits through its own handle opens the editor; a
    /// host with no holder beside it opens the whole window, which is then
    /// the only way to reach what the editor does.
    bare: bool,
    /// **Whether the window is the score's only holder** -- a standalone
    /// host's, with no client beside it -- so a close with changes not saved
    /// asks first ([`crate::closing`]). A client holds the score itself and
    /// loses nothing by a close, so by default no.
    asks: bool,
    /// **The MIDI output its notes go out of**, by its name, in place of
    /// their instruments. The window's, not the score's.
    midi_output: Option<String>,
    /// The toolbar's widgets, by the tool each one is ([`tools::TOOLS`]).
    tools: tools::Ids,
    /// The dialogs: their widgets by name, and the form that is up.
    dialogs: dialogs::Dialogs,
    /// The palettes' entries, by name ([`palettes::names`]).
    palettes: palettes::Ids,
    /// The panels a hand or a verb hid, by name: the palettes and the
    /// history.
    palettes_hidden: std::collections::BTreeSet<String>,
    /// The file the score is saved to: the one it was read from, or the last
    /// one a save named. `None` for a score that has no file yet.
    path: Option<String>,
    /// **The score as its file holds it**: the document when the editor
    /// opened, or when it was last saved, opened or made new. A score that
    /// is not this has changes to lose.
    saved: String,
    /// How many times `saved` was written: with the context's version, what
    /// [`ScoreEditor::unsaved_at`] reads again by.
    saves: u64,
    /// The last [`ScoreEditor::unsaved_at`] answer, by the context's version
    /// and `saves`: comparing the document writes it out whole.
    dirty: std::cell::Cell<Option<((i64, u64), bool)>>,
    /// **Whether the window has a document.** One with none has its File
    /// verbs and nothing else, and the score it holds is a blank nobody sees.
    document: bool,
    /// **The identity of the document in the window**: one let go of takes
    /// its order with it and the next has its own, and a store prepared from
    /// one is not confirmed over another.
    binding: i64,
    /// What the close form was asked about, when it is up for something.
    leaving: Option<Leaving>,
    /// The file as the window last read or wrote it ([`crate::on_disk`]).
    disk: Option<crate::on_disk::OnDisk>,
    /// Whether a pass loops: the loop switch, the toolbar's and the menu's.
    looping: bool,
    /// Where a pass starts with nothing selected, as a beat of the score.
    cursor: f64,
    /// The engraver's outlines for the symbols the tools and the palettes
    /// are drawn with: asked once, the first time a window has either, and
    /// kept -- `None` until then, and empty when the engraver handed none
    /// out.
    outlines: Option<tools::Outlines>,
    title: String,
    size: (i64, i64),
    /// The selected elements, as the page names them (`n7`, `n7-2`), in the
    /// order they were picked.
    selection: Vec<String>,
    /// Whether the selection is **a stretch of the score** -- a measure's,
    /// one extended from an item to another, or everything -- rather than
    /// the elements a hand picked one by one. A stretch is what a play plays
    /// and a loop repeats, even where it holds one item; one item picked is
    /// where a play starts.
    stretch: bool,
    /// The written value a note entered on the page takes, undotted.
    value: Ratio,
    /// Whether that value is dotted.
    dotted: bool,
    /// Whether a press on empty staff writes a rest rather than a note.
    rest: bool,
    /// The accidental armed for the next note written, in semitones; it is
    /// let go once that note is.
    accidental: Option<i32>,
    /// **Whether the window is in note entry.** In it, a press on a staff
    /// writes at the time it fell at and the keys write at the edit cursor;
    /// outside it, a press on a staff selects the measure it fell in. The
    /// window opens outside it.
    entry: bool,
    /// **Whether a hand may change the score** (the `editable` it was opened
    /// with). Off, every door that would change the document refuses with
    /// [`READ_ONLY`], note entry stays off and the page takes no drag; what
    /// shows the score (the layout, the selection, the transport) works as
    /// ever, and the page still follows a sequence edited elsewhere.
    editable: bool,
    /// The edit cursor, while in note entry.
    place: Option<Place>,
    /// **Where the cursor stood with each page written this time in note
    /// entry**, by what the page has in its voices ([`Self::contents`]): a
    /// step of the history that puts one of them back puts the cursor back
    /// with it.
    stood: HashMap<u64, Place>,
    /// Where the edit cursor was when the mode was last left: where it comes
    /// back with nothing selected.
    left: Option<Place>,
    /// What note entry wrote last, while the cursor stands just past it: what
    /// a chord key adds to and what the arrows up and down move. One item, or
    /// the tied ones a value was distributed in.
    entered: Vec<u64>,
    /// The ids the page last drew, so an item is selected as every element it
    /// is drawn as -- the parts a barline split it into, a chord's pitches.
    drawn: Vec<String>,
    /// How the window looks at the score: as pages, or as one system. The
    /// window's, not the document's.
    view: View,
    /// The engraver's options the score is laid out under, so it is laid out
    /// again only when the paper or the view changed.
    laid: String,
    /// The sequence this page is the reading of, in an editor opened over
    /// one ([`ScoreEditor::over`]).
    over: Option<Over>,
}

impl std::fmt::Debug for ScoreEditor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScoreEditor")
            .field("window", &self.window)
            .field("ids", &self.ids)
            .field("selection", &self.selection)
            .field("value", &self.value)
            .finish_non_exhaustive()
    }
}

/// What puts a score editor back when a step it took part in is refused
/// elsewhere ([`ScoreEditor::apply_step`]).
pub(crate) enum Kept {
    /// What puts back the sequence the page is over.
    Over(Vec<events::EventsIntent>),
    /// The page, as MEI.
    Page(String),
}

/// **The sequence a page is the reading of**, for an editor opened over one.
///
/// The sequence is the structure and the page a reading of it
/// (`clausters_document::events::transcription`), so such an editor's entries
/// are the sequence's: an edit on the page is written back to it
/// (`clausters_document::events::writeback`) and recorded as an edit of the
/// sequence, in the order a roll over it records in. The score it shows is
/// held for as long as the two agree, and read again when the sequence
/// changes under it -- a step of the history, a note moved in a roll.
#[derive(Clone)]
pub struct Over {
    /// The sequence, shared with its holder and with every roll over it.
    sequence: crate::notes::Shared,
    /// How it is read where its events do not say: the options the opener
    /// gave, over the reading the sequence states, which is read again with
    /// the sequence (`Transcription::over`).
    how: Value,
    /// The reading both ways: what a mark sounds as, and what a level is
    /// named.
    interp: Interpretation,
    /// The sequence as the page last agreed with it.
    seen: EventSequence,
    /// The page then, and which item each event of the sequence is.
    sheet: Sheet,
    items: Vec<(u64, u64)>,
}

/// What a window with no document answers for everything else.
pub const NO_FILE: &str = "no file is open";

/// Why a page over a sequence has no file verbs.
const OVER_NO_FILE: &str = "a page over a sequence has no file of its own";

/// What a score editor is opened with, as the context's door reads it.
#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Opened {
    title: String,
    w: i64,
    h: i64,
    value: Option<Ratio>,
    version: i64,
    chrome: bool,
    asks_to_close: bool,
    /// No document, the window offering to make or open one.
    empty: bool,
    /// Whether a hand may change the score ([`ScoreEditor::editable`]).
    editable: bool,
    /// Whether what it opens with is in no file as it is: work to save.
    unsaved: bool,
}

impl Default for Opened {
    fn default() -> Self {
        Self {
            title: "Score".into(),
            w: 960,
            h: 640,
            value: None,
            version: 1,
            chrome: true,
            asks_to_close: false,
            empty: false,
            unsaved: false,
            editable: true,
        }
    }
}

impl ScoreEditor {
    /// An editor over `score`.
    ///
    /// **The page is written from the model before it is edited.** A score
    /// opened from a document somebody else wrote carries the ids its reader
    /// minted, which name no item of the model, so a press on a note would
    /// select nothing until the first edit wrote the page again. Opening writes
    /// it now -- the same document, read through the model, with the model's
    /// ids -- and records nothing, since nothing was edited.
    pub fn new(score: Shared, version: i64) -> Self {
        let saved = {
            let mut held = score.lock().unwrap_or_else(|e| e.into_inner());
            let written = held.sheet().and_then(|sheet| sheet_to_mei(sheet).ok());
            if let Some(mei) = written
                && mei != held.mei()
            {
                held.load(&mei);
            }
            held.mei()
        };
        Self {
            score,
            conversation: Conversation::new(version),
            window: None,
            ids: None,
            bare: false,
            asks: false,
            midi_output: None,
            tools: tools::Ids::new(),
            dialogs: dialogs::Dialogs::default(),
            palettes: palettes::Ids::new(),
            // the history is no palette: it opens when it is asked for
            palettes_hidden: [crate::history_list::PANEL.to_string()].into(),
            path: None,
            saved,
            saves: 0,
            dirty: std::cell::Cell::new(None),
            document: true,
            binding: 0,
            leaving: None,
            disk: None,
            looping: false,
            stretch: false,
            cursor: 0.0,
            outlines: None,
            title: "Score".into(),
            size: (960, 640),
            selection: Vec::new(),
            value: Ratio::new(1, 4),
            dotted: false,
            rest: false,
            accidental: None,
            entry: false,
            editable: true,
            place: None,
            stood: HashMap::new(),
            left: None,
            entered: Vec::new(),
            drawn: Vec::new(),
            view: View::Page,
            laid: String::new(),
            over: None,
        }
    }

    /// **An editor over `sequence`**, on its page: `score` is loaded with the
    /// sequence read as `how` says over the sequence's own reading
    /// (`Transcription::over`; null or `{}` for the sequence's alone), read
    /// again with it -- and from then on an edit of the page is
    /// an edit of the sequence (see [`Over`]). What `score` held is replaced.
    ///
    /// # Errors
    /// When the sequence cannot be read into a score.
    pub fn over(
        score: Shared,
        sequence: crate::notes::Shared,
        how: Value,
        interp: Interpretation,
        version: i64,
    ) -> Result<Self, String> {
        let mut editor = Self::new(score, version);
        let seen = sequence.lock().unwrap_or_else(|e| e.into_inner()).clone();
        editor.over = Some(Over {
            sequence,
            how,
            interp,
            seen,
            sheet: Sheet::default(),
            items: Vec::new(),
        });
        editor.read_again()?;
        let mei = editor.held().mei();
        editor.set_saved(mei);
        Ok(editor)
    }

    /// **The window's actions as they read now**, by verb: the window's, the
    /// score's own and, in note entry, its keys: `undo` and `redo` as the
    /// context's history reads, what asks for a selection refused without one,
    /// the two switches, and what a page does not do refused with why.
    #[must_use]
    pub fn actions(
        &self,
        undo: bool,
        redo: bool,
    ) -> std::collections::BTreeMap<&'static str, clausters_editing::verbs::ActionState> {
        use clausters_editing::verbs::{self, ActionState, ActionTarget};
        let selected = !self.selection.is_empty();
        let dialogs = self.dialogs.numbered(dialogs::forms());
        let entry = self.entry;
        let keys: &[verbs::Verb] = if entry { verbs::NOTE_ENTRY } else { &[] };
        verbs::WINDOW
            .iter()
            .chain(verbs::SCORE)
            .chain(keys)
            .map(|verb| {
                let mut state = ActionState::new(verb, ActionTarget::Window);
                if !self.document {
                    if !crate::chrome::NEEDS_NO_FILE.contains(&verb.name) {
                        state.refuse(NO_FILE);
                    }
                    return (verb.name, state);
                }
                match verb.name {
                    "new_file" | "open_file" | "save" | "save_as" | "close_file"
                        if self.over.is_some() =>
                    {
                        state.refuse(OVER_NO_FILE);
                    }
                    "open_file" | "save_as" if !dialogs => {
                        state.refuse("this window has no dialogs");
                    }
                    "undo" if !undo => state.refuse("there is nothing to undo"),
                    "redo" if !redo => state.refuse("there is nothing to redo"),
                    clausters_document::history::GO_TO_STATE if !undo && !redo => {
                        state.refuse(crate::chrome::NO_HISTORY);
                    }
                    "entry" => state.checked = Some(entry),
                    "loop" => state.checked = Some(self.looping),
                    crate::transport::MIDI_OUTPUT => {
                        state.value = Some(self.midi_output.clone().unwrap_or_default());
                    }
                    "snap" | crate::grid::LINES | "quantize" | "split" | "join" => {
                        state.refuse_absent("a page has no grid: its notes are written values");
                    }
                    _ if crate::grid::of_verb(verb.name).is_some() => {
                        state.refuse_absent("a page has no grid: its notes are written values");
                    }
                    "zoom_time_in" | "zoom_time_out" | "zoom_height_in" | "zoom_height_out" => {
                        state.refuse_absent("a page has no axis to zoom");
                    }
                    "cursor_back" | "cursor_forward" | "select_back" | "select_forward" => {
                        state.refuse_absent("a page has no time axis: its notes are stepped over");
                    }
                    "mix" => state.refuse_absent("a page mixes nothing"),
                    "paste" if selected || entry => {
                        state.paste = Some(clausters_editing::verbs::PasteTarget::Score);
                    }
                    // `deselect` is never refused: with nothing selected there
                    // is nothing left to do
                    "delete" | "copy" | "cut" | "paste" | "step_up" | "step_down" | "octave_up"
                    | "octave_down" | "tuplet_2" | "tuplet_3" | "tuplet_4" | "tuplet_5"
                    | "tuplet_6" | "tuplet_7" | "tuplet_8" | "tuplet_9"
                        if !selected && !entry =>
                    {
                        state.refuse_unselected();
                    }
                    _ => {}
                }
                (verb.name, state)
            })
            .collect()
    }

    /// The MIDI output its notes go out of, or none for their instruments.
    #[must_use]
    pub fn midi_output(&self) -> Option<&str> {
        self.midi_output.as_deref()
    }

    /// The sequence this editor's page is the reading of, when it is one's.
    pub fn sequence(&self) -> Option<&crate::notes::Shared> {
        self.over.as_ref().map(|over| &over.sequence)
    }

    /// Whether this editor's page is the reading of a sequence.
    pub fn is_over(&self) -> bool {
        self.over.is_some()
    }

    /// **The page read again from the sequence it is over**, as whoever else
    /// changed it left it, with nothing selected.
    fn read_again(&mut self) -> Result<(), String> {
        self.read_over()?;
        self.selection.clear();
        self.stretch = false;
        Ok(())
    }

    /// The score loaded with the reading of the sequence it is over, each item
    /// that stands where one of the page's did numbered as that one.
    fn read_over(&mut self) -> Result<(), String> {
        let Some(over) = self.over.as_mut() else {
            return Ok(());
        };
        let sequence = over
            .sequence
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let how = Transcription::over(&sequence, &over.how)?;
        let mut read = transcription::read(&sequence, &how, &over.interp)?;
        let mut held = self.score.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(page) = held.sheet() {
            read.numbered_as(page);
        }
        let mei = sheet_to_mei(&read.sheet)?;
        if held.mei() != mei {
            held.load(&mei);
        }
        over.sheet = held.sheet().cloned().unwrap_or(read.sheet);
        over.items = read.items;
        over.seen = sequence;
        Ok(())
    }

    /// Reads the page again where the sequence it is over is no longer the
    /// one it agreed with: whoever changed it, an undo in another window as
    /// much as this one's, the cursor goes back where it stood with the page
    /// it now is.
    pub fn follow(&mut self) {
        let moved = self.over.as_ref().is_some_and(|over| {
            *over.sequence.lock().unwrap_or_else(|e| e.into_inner()) != over.seen
        });
        if moved {
            self.stand();
            // a sequence that will not read leaves the page as it was
            let _ = self.read_again();
            self.stand_again();
        }
    }

    /// **The edit the page just took, written back to the sequence it is
    /// over**, as the leg of the sequence's history -- or `None` for one the
    /// sequence is the same after (an accidental written twice, a rest over a
    /// rest), which is no entry of it, and for one that cannot be written
    /// back, which the page then gives up.
    ///
    /// **The page is then the sequence read again**, whatever the edit was: it
    /// shows what an undo, another window and the next open show, so the same
    /// notes are written one way however they came to be. What was selected
    /// stays selected where it is still there.
    fn written_back(&mut self) -> Option<Leg> {
        let after = self.held().sheet().cloned()?;
        let over = self.over.as_mut()?;
        let mut sequence = over.sequence.lock().unwrap_or_else(|e| e.into_inner());
        let written = write_back(&sequence, &over.items, &over.sheet, &after, &over.interp);
        match written {
            Ok(written) => {
                // what the page changed of it, and no more, is the edit
                let intent = events::amend::between(&sequence, &written.sequence).0;
                let change = sequence.edit(intent).ok()?;
                over.items = written.items;
                over.sheet = after;
                over.seen = sequence.clone();
                let leg = change
                    .applied
                    .then(|| crate::notes::editor::leg_of(&change));
                drop(sequence);
                // a sequence that will not read leaves the page as written
                if self.read_over().is_ok() {
                    let there: HashSet<u64> = self.known_items().into_iter().collect();
                    self.selection
                        .retain(|id| item_id(id).is_none_or(|item| there.contains(&item)));
                }
                leg
            }
            Err(_) => {
                drop(sequence);
                let _ = self.read_again();
                None
            }
        }
    }

    /// The score it edits.
    pub fn score(&self) -> &Shared {
        &self.score
    }

    /// **Whether the window is the page alone**, with no chrome: what a
    /// holder that edits through its own handle asks for. It is read when the
    /// window is composed, so it is said before [`window`](Self::window).
    pub fn set_bare(&mut self, bare: bool) {
        self.bare = bare;
    }

    /// Whether the window is the page alone ([`set_bare`](Self::set_bare)).
    pub fn bare(&self) -> bool {
        self.bare
    }

    /// **The window is the score's only holder**, and asks before a close
    /// lets unsaved changes go ([`crate::closing`]): what a standalone host
    /// says, and no client. Read when the window is composed.
    pub fn set_asks_to_close(&mut self, asks: bool) {
        self.asks = asks;
    }

    /// The file the score was read from or last saved to, if any.
    pub fn file_path(&self) -> Option<String> {
        self.path.clone()
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Score<AnyEngraver>> {
        // A poisoned lock is a panic elsewhere while the score was held; the
        // document is still the score, and refusing it here would lose it.
        self.score.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// **The window**, with the page under `ids.page` and every widget of the
    /// chrome under the id `chrome` gives it -- which are then the widgets
    /// the editor answers for. Chrome left unnumbered is chrome the window
    /// does not have: no toolbar, no palettes, no dialogs. A bare editor
    /// ([`set_bare`](Self::set_bare)) has none whatever was numbered, and no
    /// menu bar either: its window is the page in its scroll, over the status
    /// line.
    pub fn window(&mut self, ids: Ids, chrome: Chrome) -> Value {
        let chrome = if self.bare { Chrome::default() } else { chrome };
        self.ids = Some(ids);
        self.tools = chrome.tools;
        self.dialogs.ids = chrome.dialogs;
        self.palettes = chrome.palettes;
        // the tools' symbols are the engraver's, asked for before the page is
        // drawn since asking loads the document again
        let labelled = !self.tools.is_empty() || !self.palettes.is_empty();
        if labelled && self.outlines.is_none() {
            // ...and what its face does not hold is the editor's to draw
            let codes: Vec<&str> = [tools::codes(), palettes::codes(), icons::drawn_from()]
                .concat()
                .into_iter()
                .filter(|code| !icons::is_own(code))
                .collect();
            let mut found = self.held().outlines(&codes);
            icons::complete(&mut found);
            self.outlines = Some(found);
        }
        let none = tools::Outlines::new();
        let outlines = self.outlines.clone().filter(|_| !self.bare).unwrap_or(none);
        let page = self.page();
        self.drawn = page.draw.kinds.keys().cloned().collect();
        window(Window {
            page: &page,
            ids,
            title: &self.title,
            size: self.size,
            status: Some(self.describe()),
            editable: self.editable,
            empty: !crate::file::FileWindow::has_document(self),
            entry: self.entry,
            edit_cursor: self.edit_cursor(),
            keys: self.keys(),
            scale: self.scale(),
            menu: (!self.bare).then(|| self.menu()),
            toolbar: tools::toolbar(&self.tools, &self.input(), &outlines),
            dialogs: self.dialogs.dialogs(dialogs::forms()),
            ask_close: crate::closing::window_asks(self),
            palettes: self.panels_around(&outlines),
            palette_ids: &self.palettes,
            glyphs: &outlines,
        })
    }

    /// **What the toolbar shows**: the input state, and the voice of what is
    /// selected.
    fn input(&self) -> tools::State {
        let voice = {
            let held = self.held();
            self.items()
                .first()
                .and_then(|&id| held.sheet().and_then(|sheet| verbs::locate(sheet, id)))
                .map_or(0, |located| located.voice)
        };
        tools::State {
            entry: self.entry,
            value: self.value,
            dotted: self.dotted,
            rest: self.rest,
            accidental: self.accidental,
            voice,
            view: self.view,
            looping: self.looping,
        }
    }

    /// **The pass a play asks for**: from where the selection starts -- or
    /// where the cursor was left, with nothing selected -- over the stretch
    /// the selection covers, which is what a loop repeats; and whether it
    /// loops. In beats, a quarter to the beat, as the score is rendered.
    ///
    /// **A selection is a stretch or a place**, as a time selection and the
    /// position cursor are in the other editors: measures, an extended
    /// selection and several items are played from their first note to the
    /// end of the one that ends last, once or over and over; one item picked
    /// is where the pass starts, and it goes on to the end.
    fn pass(&self) -> Value {
        let measures = self.measures();
        let span = {
            let held = self.held();
            held.sheet().and_then(|sheet| {
                let ids = verbs::in_time(sheet, &self.items());
                let located: Vec<_> = ids
                    .iter()
                    .filter_map(|id| verbs::locate(sheet, *id))
                    .collect();
                // where the items start and where the one that ends last
                // ends, which need not start last; and the measures named,
                // whole, an empty one too
                let starts = located.iter().map(|at| at.onset);
                let ends = located.iter().map(|at| at.onset + at.item.dur());
                let bars = measures
                    .as_ref()
                    .map(|m| sheet.grid.span(m.first - 1, m.last - 1));
                let start = starts.chain(bars.map(|b| b.0)).min()?;
                let end = ends.chain(bars.map(|b| b.1)).max()?;
                // where it is first heard: a repeat is played out before it
                let beats = |whole: Ratio| {
                    let written = whole.to_f64() * RENDER_BEAT_UNIT as f64;
                    clausters_notation::heard_beats(sheet, RENDER_BEAT_UNIT, written)
                        .first()
                        .copied()
                        .unwrap_or(written)
                };
                Some((beats(start), beats(end), ids.len()))
            })
        };
        match span {
            Some((start, end, count)) => json!({
                "looping": self.looping,
                "range": (count > 1 || self.stretch).then(|| json!([start, end])),
                "from": start,
            }),
            None => json!({"looping": self.looping, "range": null, "from": self.cursor}),
        }
    }

    /// **The score as the sequence it plays as** (`events::score::played`):
    /// its repeats played out and its tempo marks its tempo map -- the same
    /// reading a page's cursor is drawn over, so the cursor is where the sound
    /// is.
    ///
    /// # Errors
    /// When the document has no model, or a spanner of it names no item.
    pub fn rendered(&self) -> Result<Value, String> {
        let held = self.held();
        let sheet = held
            .sheet()
            .ok_or_else(|| "this document has no model to render".to_string())?;
        let sequence = clausters_document::events::score::played(sheet)?;
        serde_json::to_value(&sequence).map_err(|why| why.to_string())
    }

    /// The value the next item is written with: the one in hand, and half as
    /// much again when it is dotted.
    fn written(&self) -> Ratio {
        if self.dotted {
            self.value * Ratio::new(3, 2)
        } else {
            self.value
        }
    }

    /// The palette entry the widget `widget` is, by name.
    fn palette_entry(&self, widget: i64) -> Option<&str> {
        self.palettes
            .iter()
            .find(|(_, id)| i64::from(**id) == widget)
            .map(|(name, _)| name.as_str())
    }

    /// The tool the widget `widget` is, when it is one of the toolbar's.
    fn tool_of(&self, widget: i64) -> Option<&str> {
        self.tools
            .iter()
            .find(|(_, id)| i64::from(**id) == widget)
            .map(|(name, _)| name.as_str())
    }

    /// **The chrome, corrected**: the tools and the menu bar told the state
    /// they show, with no page engraved -- what moving the input state takes.
    fn chrome(&self) -> Vec<Correction> {
        let mut out: Vec<Correction> = tools::corrections(&self.tools, &self.input())
            .into_iter()
            .map(|(widget, props)| Correction {
                widget: i64::from(widget),
                props,
            })
            .collect();
        if let Some(window) = self.window {
            // a bare window has no menu bar to correct; its keys still follow
            // the mode
            let props = if self.bare {
                json!({"keys": self.keys()})
            } else {
                json!({"menu": self.menu(), "keys": self.keys()})
            };
            out.push(Correction {
                widget: i64::from(window),
                props,
            });
        }
        out
    }

    /// **The key table's scopes in force in the window**: the score's own,
    /// and note entry's while the window is in it.
    fn keys(&self) -> Value {
        if self.entry {
            json!([keys::SCORE, keys::NOTE_ENTRY])
        } else {
            json!([keys::SCORE])
        }
    }

    /// **The page's `edit_cursor`**: the element that shows where note entry
    /// writes next, the staff and whether it stands past the element -- or
    /// the empty string, which is none, outside the mode or where nothing is
    /// drawn to show it by. Not `null`, which no wire has a type for.
    fn edit_cursor(&self) -> Value {
        let none = || json!("");
        let Some(place) = self.place.filter(|_| self.entry) else {
            return none();
        };
        let shown = {
            let held = self.held();
            held.sheet()
                .and_then(|sheet| entry::shown_by(sheet, place, &self.drawn))
        };
        let staff = place.staff;
        match shown {
            None => none(),
            Some(entry::Shown::On(item)) => {
                json!({"at": self.elements_of(&[item]).first(), "staff": staff, "end": false})
            }
            Some(entry::Shown::Past(item)) => {
                json!({"at": self.elements_of(&[item]).last(), "staff": staff, "end": true})
            }
            Some(entry::Shown::Rest(element, Some(into))) => {
                json!({"at": element, "staff": staff, "end": false, "into": into})
            }
            Some(entry::Shown::Rest(element, None)) => {
                json!({"at": element, "staff": staff, "end": true})
            }
            Some(entry::Shown::Into(item, part, into)) => {
                let parts = self.elements_of(&[item]);
                // the part's own element, a chord's its first pitch's
                let own = format!("n{item}-{part}");
                let pitch = format!("{own}-p");
                let named = |id: &&String| **id == own || id.starts_with(&pitch);
                let element = parts.iter().find(named).or_else(|| parts.first());
                json!({"at": element, "staff": staff, "end": false, "into": into})
            }
        }
    }

    /// **Into note entry, or out of it.** In, the cursor goes on what is
    /// selected -- its staff, its voice, its time -- or, with nothing
    /// selected, where it was last left, or the start of the score. Out, it
    /// goes and its place is kept.
    fn set_entry(&mut self, on: bool) {
        if on == self.entry || (on && !self.editable) {
            return;
        }
        self.entry = on;
        self.entered.clear();
        if !on {
            self.left = self.place.take();
            self.stood.clear();
            return;
        }
        self.place = Some(self.starts_at().or(self.left).unwrap_or_default());
    }

    /// Where what is selected starts: the first of it in time, on the topmost
    /// staff there.
    fn starts_at(&self) -> Option<Place> {
        let held = self.held();
        held.sheet().and_then(|sheet| {
            self.selection
                .iter()
                .filter_map(|id| element_place(sheet, id))
                .min_by_key(|&(staff, voice, at)| (at, staff, voice))
                .map(|(staff, voice, at)| Place { staff, voice, at })
        })
    }

    /// **The items selected, on the clipboard**, as a passage of the score:
    /// the stretch from the first to the last, a rest where one between them
    /// is not selected, and of a chord held by some of its notes, those. A cut
    /// is that and a delete, which leaves silence and moves nothing.
    fn copy(&mut self, cut: bool, out: &mut Outcome) -> Option<String> {
        if cut && let Some(why) = self.refusal() {
            return Some(why);
        }
        let items = self.items();
        let alone = self.chord_pitches();
        let passage = {
            let held = self.held();
            let Some(sheet) = held.sheet() else {
                return Some("this document has no model to edit".into());
            };
            let mut sheet = sheet.clone();
            for item in sheet
                .staves
                .iter_mut()
                .flat_map(|staff| staff.voices.iter_mut())
                .flat_map(|voice| voice.items.iter_mut())
            {
                let id = item.id();
                if let Item::Note { pitches, .. } = item
                    && alone.iter().any(|(of, _)| *of == id)
                {
                    let mut place = 0;
                    pitches.retain(|_| {
                        place += 1;
                        alone.contains(&(id, place - 1))
                    });
                }
            }
            clausters_notation::excerpt(sheet, &items)
        };
        let passage = match passage {
            Ok(passage) => passage,
            Err(why) => return Some(why),
        };
        out.clipboard = Some(
            Clipboard {
                content: Content::Score {
                    sheet: json!(passage),
                },
                origin: None,
            }
            .to_json(),
        );
        if !cut {
            return None;
        }
        let refused = self.perform(&json!({"action": "delete"}), out);
        if let Some(record) = &mut out.record {
            record.label = "cut".into();
        }
        refused
    }

    /// **A passage pasted**, over what is there and moving nothing, as an
    /// entry writes one item: at the cursor in note entry, which goes on past
    /// it, else where what is selected starts. What was pasted is selected.
    /// What there is no room for is left out, all of it past the last measure.
    ///
    /// # Errors
    /// Why there is nothing to paste, or nowhere to.
    fn paste(&mut self, document: &str, out: &mut Outcome) -> Result<(), String> {
        let doc = Clipboard::parse(document);
        let Content::Score { sheet } = &doc.content else {
            return Err(format!(
                "the clipboard holds {}, not a passage of a score",
                doc.kind()
            ));
        };
        let passage: Sheet = match serde_json::from_value(sheet.clone()) {
            Ok(passage) => passage,
            Err(why) => return Err(format!("the passage on the clipboard does not read: {why}")),
        };
        let place = if self.entry {
            self.place
        } else {
            self.starts_at()
        };
        let Some(place) = place else {
            return Err("select where to paste: a note, a rest or a measure".into());
        };
        let stretch = self.held().sheet().map_or_else(
            || Err("this document has no model to edit".into()),
            |sheet| clausters_notation::pasted(sheet, &passage, place.at, place.staff, place.voice),
        )?;
        let Some((start, end)) = stretch else {
            return Ok(());
        };
        let known = self.known_items();
        let op = Op::Paste {
            sheet: passage,
            at: Some(place.at),
            item: None,
            staff: place.staff,
            voice: place.voice,
        };
        self.edit(&[op], "paste", out)?;
        let now = self.known_items();
        let new: Vec<u64> = {
            let held = self.held();
            held.sheet()
                .map(|sheet| {
                    now.into_iter()
                        .filter(|id| !known.contains(id))
                        .filter(|id| {
                            verbs::locate(sheet, *id)
                                .is_some_and(|at| at.onset >= start && at.onset < end)
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        self.selection = new.iter().map(|id| format!("n{id}")).collect();
        self.stretch = false;
        out.selected = Some(self.selection.clone());
        if self.entry {
            self.entered.clear();
            self.place = Some(Place { at: end, ..place });
        }
        Ok(())
    }

    /// **A pass is about to play, and playing leaves note entry**: what the
    /// window is corrected with when it was in it, nothing when it was not.
    fn leave_to_play(&mut self) -> Vec<Correction> {
        if !self.entry {
            return Vec::new();
        }
        self.set_entry(false);
        let mut out = self.cursor_shown();
        out.extend(self.chrome());
        out
    }

    /// **The edit cursor and the status line, corrected** -- what moving
    /// the cursor or the mode takes, with no page engraved.
    fn cursor_shown(&self) -> Vec<Correction> {
        let Some(ids) = self.ids else {
            return Vec::new();
        };
        let mut out = vec![Correction {
            widget: i64::from(ids.page),
            props: json!({"entry": self.entry, "edit_cursor": self.edit_cursor()}),
        }];
        if let Some(status) = ids.status {
            out.push(Correction {
                widget: i64::from(status),
                props: json!({"text": self.describe()}),
            });
        }
        out
    }

    /// **The menu bar as the editor now stands**: what is checked in it is the
    /// editor's state -- the layout, entry, the value in hand, the paper.
    fn menu(&self) -> Value {
        let setup = self.setup();
        menu::menu(&menu::State {
            view: self.view,
            entry: self.entry,
            value: self.value,
            paper: setup.paper(),
            landscape: setup.landscape(),
            over: self.over.is_some(),
            dialogs: self.dialogs.numbered(dialogs::forms()),
            document: self.document,
            looping: self.looping,
            palettes: &self.palette_entries(),
            history: (!self.palettes.is_empty())
                .then(|| !self.palettes_hidden.contains(crate::history_list::PANEL)),
        })
    }

    /// **The panels around the page**: the palettes on its left and the
    /// history on its right, each composed whether it is shown or not.
    fn panels_around(&self, outlines: &tools::Outlines) -> Vec<crate::panels::Panel> {
        let shown = |name: &str| !self.palettes_hidden.contains(name);
        let mut panels = palettes::panels(&self.palettes, outlines, &shown);
        if !panels.is_empty() {
            let mut history = crate::history_list::panel(&self.palettes, true);
            history.shown = shown(crate::history_list::PANEL);
            panels.push(history);
        }
        panels
    }

    /// **The View menu's entries for the palettes**: each one's title, its
    /// entry's verb and whether it is shown; none in a window composed
    /// without them.
    fn palette_entries(&self) -> Vec<(&'static str, String, bool)> {
        if self.palettes.is_empty() {
            return Vec::new();
        }
        palettes::titled()
            .into_iter()
            .map(|(name, title)| {
                (
                    title,
                    crate::panels::entry(name),
                    !self.palettes_hidden.contains(name),
                )
            })
            .collect()
    }

    /// The page setup the score is on: the one somebody chose, or the default.
    pub fn setup(&self) -> PageSetup {
        self.held()
            .sheet()
            .and_then(|sheet| sheet.page)
            .unwrap_or_default()
    }

    /// The pixels a page unit is drawn at: the paper's width across the window
    /// it opened in, in either view.
    fn scale(&self) -> f64 {
        scale_for(&self.setup(), self.size)
    }

    /// **Lay the score out for this window**: on its paper, as this view --
    /// again only when one of the two changed since it was last laid out, an
    /// edit to the page setup included. It changes the layout of the score the
    /// holder has, which is one engraver's: two windows over one score show one
    /// layout.
    fn lay_out(&mut self) {
        let options = layout_options(&self.setup(), self.view);
        if options != self.laid && self.held().relayout(&options) {
            self.laid = options;
        }
    }

    /// **The drawing**: every page of the paper one under another, each in its
    /// frame, or the one system of a continuous view.
    fn page(&mut self) -> Page {
        if !self.document {
            return Page::default();
        }
        self.lay_out();
        let paged = self.view == View::Page;
        let mut page = self.held().pages(if paged { PAGE_GAP } else { 0.0 }, paged);
        self.on_its_sequence_s_time(&mut page);
        page
    }

    /// **Over a sequence, the page's times are the sequence's.** An engraver
    /// counts a page in its own time -- 120 quarters a minute where the score
    /// states no tempo -- and the play cursor is drawn over that. What plays
    /// over a sequence is the sequence, on its own tempo map, so each time of
    /// the page is taken to the beat the page puts it at and from there to
    /// where the sequence's map puts that beat: the line is where the sound
    /// is, whatever the sequence's tempo and however it changes.
    fn on_its_sequence_s_time(&self, page: &mut Page) {
        let Some(over) = &self.over else {
            return;
        };
        let Ok(played) = performance(over.sheet.clone(), &default_interpretation()) else {
            return;
        };
        let beat_unit = Transcription::over(&over.seen, &over.how)
            .map_or(Transcription::default().beat_unit, |how| how.beat_unit);
        let engraved = played.tempo_map(beat_unit.max(1));
        // one beat a second where it states none, as a roll's axis reads it
        let own = over
            .seen
            .tempo_map
            .clone()
            .unwrap_or_else(|| TempoMap::new(1.0));
        let to = |ms: f64| own.secs_at(engraved.beats_at(ms / 1000.0)) * 1000.0;
        for cursor in &mut page.cursors {
            cursor.t = to(cursor.t);
        }
        for note in &mut page.notes {
            let end = to(note.t + note.dur);
            note.t = to(note.t);
            note.dur = end - note.t;
        }
    }

    /// Where the page ends as it plays, in beats: its last barline, on the
    /// beat of the sequence it is over or of its own render. `None` for a
    /// document with no model.
    pub(crate) fn heard_end(&self) -> Option<f64> {
        let beat_unit = match &self.over {
            Some(over) => Transcription::over(&over.seen, &over.how)
                .map_or(Transcription::default().beat_unit, |how| how.beat_unit),
            None => default_interpretation().beat_unit,
        };
        let held = self.held();
        let sheet = held.sheet()?;
        Some(clausters_notation::heard_end(sheet, beat_unit.max(1)))
    }

    /// **The elements an item is drawn as**: every id of the page that is the
    /// item's -- itself, the parts a barline split it into, a chord's pitches
    /// -- or its own id where the page has not been drawn.
    fn elements_of(&self, items: &[u64]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for &item in items {
            let before = out.len();
            out.extend(
                self.drawn
                    .iter()
                    .filter(|id| item_id(id) == Some(item))
                    .cloned(),
            );
            if out.len() == before {
                out.push(format!("n{item}"));
            }
        }
        out
    }

    /// **What a press on `element` selects**: the measure and its items, when
    /// it fell on a staff (on its lines or between them); the item the
    /// element is part of; or the element itself, where it is no item's (a
    /// slur, a clef).
    fn picked(&self, element: &str) -> Vec<String> {
        if let Some((measure, staff)) = measure_id(element) {
            let held = self.held();
            let items = held
                .sheet()
                .map(|sheet| verbs::measure_items(sheet, measure, staff))
                .unwrap_or_default();
            drop(held);
            // **the measure is selected as itself**, with what is in it: an
            // empty one is still a measure a verb can be asked of
            let mut picked = vec![element.to_string()];
            picked.extend(self.elements_of(&items));
            return picked;
        }
        // **a notehead of a chord is that note**, in every part the chord
        // is drawn in; the chord's stem, or a note, is the item whole
        if let (Some(item), Some(k)) = (item_id(element), pitch_index(element)) {
            let mut parts: Vec<String> = self
                .drawn
                .iter()
                .filter(|id| item_id(id) == Some(item) && pitch_index(id) == Some(k))
                .cloned()
                .collect();
            if parts.is_empty() {
                parts.push(element.to_string());
            }
            return parts;
        }
        match item_id(element) {
            Some(item) => self.elements_of(&[item]),
            None => vec![element.to_string()],
        }
    }

    /// **The selection after a press**, by how it was pressed: alone, it is
    /// what was picked; with Ctrl (`toggle`), what was picked joins or leaves;
    /// with Shift (`extend`), it reaches from the first selected item to the
    /// one picked, in time and across the staves between them.
    fn select_by(&mut self, element: &str, mode: &str) {
        if element.is_empty() {
            if mode.is_empty() {
                self.selection.clear();
                self.stretch = false;
            }
            return;
        }
        let picked = self.picked(element);
        let measure = measure_id(element).is_some();
        match mode {
            "toggle" => {
                self.stretch |= measure;
                if picked.iter().all(|id| self.selection.contains(id)) {
                    self.selection.retain(|id| !picked.contains(id));
                } else {
                    for id in picked {
                        if !self.selection.contains(&id) {
                            self.selection.push(id);
                        }
                    }
                }
            }
            "extend" if measure && !self.measures_named().is_empty() => {
                // **a range of measures**: from the first measure selected to
                // the one pressed, across the staves between them
                let named = self.measures_named();
                let (m0, s0) = named[0];
                let (m1, s1) = measure_id(element).unwrap_or((m0, s0));
                let staves = |s: Option<usize>| s.unwrap_or(1);
                let (a, b) = (staves(s0).min(staves(s1)), staves(s0).max(staves(s1)));
                let mut range = Vec::new();
                for m in m0.min(m1)..=m0.max(m1) {
                    for st in a..=b {
                        range.extend(self.picked(&format!("m{m}s{st}")));
                    }
                }
                // the anchor stays first, so a second Shift+click extends
                // from the same measure
                let anchor = format!("m{m0}s{}", staves(s0));
                range.retain(|id| *id != anchor);
                range.insert(0, anchor);
                self.stretch = true;
                self.selection = range;
            }
            "extend" => {
                let anchor = self.items().first().copied();
                let target = picked.iter().rev().find_map(|id| item_id(id));
                let between = match (anchor, target) {
                    (Some(from), Some(to)) => {
                        let held = self.held();
                        held.sheet()
                            .map(|sheet| verbs::range(sheet, from, to))
                            .unwrap_or_default()
                    }
                    _ => Vec::new(),
                };
                self.stretch = measure || !between.is_empty();
                self.selection = if between.is_empty() {
                    picked
                } else {
                    // the anchor stays first, so a second Shift+click
                    // extends from the same note
                    let mut items: Vec<u64> = anchor.into_iter().collect();
                    items.extend(between.into_iter().filter(|i| Some(*i) != anchor));
                    self.elements_of(&items)
                };
            }
            _ => {
                self.stretch = measure;
                self.selection = picked;
            }
        }
    }

    /// **The measures selected as themselves**, each `(measure, staff)` from
    /// 1 as the page names them, in the order they were picked.
    fn measures_named(&self) -> Vec<(usize, Option<usize>)> {
        self.selection
            .iter()
            .filter_map(|id| measure_id(id))
            .collect()
    }

    /// **Every measure the selection says by its number**: the ones selected as
    /// themselves, and the measure of each rest that completes a voice, which
    /// is no item of the score and says where it stands.
    fn measures_numbered(&self) -> Vec<(usize, Option<usize>)> {
        let mut named = self.measures_named();
        let held = self.held();
        if let Some(sheet) = held.sheet() {
            let rests = self.selection.iter().filter(|id| item_id(id).is_none());
            named.extend(
                rests
                    .filter_map(|id| element_place(sheet, id))
                    .map(|(staff, _, at)| (sheet.grid.position(at).0 + 1, Some(staff + 1))),
            );
        }
        named
    }

    /// **The selection let go where it names measures**, as an edit that opens
    /// or takes out measures leaves it: a measure is named by its number, and
    /// the numbers name other bars now. Answers whether it named any.
    fn let_go_measures(&mut self) -> bool {
        if self.measures_numbered().is_empty() {
            return false;
        }
        self.selection.clear();
        self.stretch = false;
        true
    }

    /// **The measures selected, with the notes they hold now**, as a meter that
    /// changes what a bar holds leaves them; one the score has no longer goes.
    /// Answers whether the selection named any.
    fn select_measures_again(&mut self) -> bool {
        if self.measures_numbered().is_empty() {
            return false;
        }
        let bars = self.measures_written();
        let mut again: Vec<String> = Vec::new();
        for (measure, staff) in self.measures_named() {
            if measure <= bars {
                let on = staff.map_or(String::new(), |staff| format!("s{staff}"));
                again.extend(self.picked(&format!("m{measure}{on}")));
            }
        }
        self.stretch = !again.is_empty();
        self.selection = again;
        true
    }

    /// **The measures the selection names**, as the verbs asked of measures
    /// read them: the first and the last, and the staves they were pressed
    /// on. `None` when no measure is selected as itself.
    fn measures(&self) -> Option<verbs::Measures> {
        Self::spanned(&self.measures_named())
    }

    /// The first and the last of the measures `named`, and their staves.
    fn spanned(named: &[(usize, Option<usize>)]) -> Option<verbs::Measures> {
        let first = named.iter().map(|(m, _)| *m).min()?;
        let last = named.iter().map(|(m, _)| *m).max()?;
        let mut staves: Vec<usize> = named.iter().filter_map(|(_, s)| s.map(|s| s - 1)).collect();
        staves.sort_unstable();
        staves.dedup();
        Some(verbs::Measures {
            first,
            last,
            staves,
        })
    }

    /// The measure note entry's cursor stands in, or the last one where it is
    /// at its end; `None` outside the mode.
    fn cursor_measure(&self) -> Option<verbs::Measures> {
        let place = self.place.filter(|_| self.entry)?;
        let held = self.held();
        let sheet = held.sheet()?;
        let count = clausters_notation::measure_count(sheet);
        let measure = (sheet.grid.position(place.at).0 + 1).min(count);
        Some(verbs::Measures {
            first: measure,
            last: measure,
            staves: Vec::new(),
        })
    }

    /// **The pitches of a chord the selection holds alone**, `(item, pitch)`
    /// with the pitch by its place among the item's pitches, from 0: those
    /// pressed on their noteheads, where the selection does not also name the
    /// item whole (its stem, a note) or every pitch of it.
    fn chord_pitches(&self) -> Vec<(u64, usize)> {
        let mut out: Vec<(u64, usize)> = Vec::new();
        for item in self.items() {
            let named = self.selection.iter().filter(|id| item_id(id) == Some(item));
            let mut alone: Vec<usize> = Vec::new();
            let mut whole = false;
            for id in named {
                match pitch_index(id) {
                    Some(k) => alone.push(k),
                    None => whole = true,
                }
            }
            alone.sort_unstable();
            alone.dedup();
            let count = {
                let held = self.held();
                held.sheet()
                    .and_then(|sheet| verbs::locate(sheet, item).map(|l| l.item.pitches().len()))
                    .unwrap_or(0)
            };
            if !whole && !alone.is_empty() && alone.len() < count {
                out.extend(alone.into_iter().map(|k| (item, k)));
            }
        }
        out
    }

    /// The selected items, as the model names them, each once.
    pub fn items(&self) -> Vec<u64> {
        let mut out: Vec<u64> = Vec::new();
        for id in self.selection.iter().filter_map(|e| item_id(e)) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
        out
    }

    /// **What the status line says**: what is selected, and how it is
    /// written -- or what a hand can do, with nothing selected.
    pub fn describe(&self) -> String {
        if !self.document {
            return NO_FILE.into();
        }
        let items = self.items();
        let held = self.held();
        let Some(sheet) = held.sheet() else {
            return "this document could not be read into a model: it draws, and takes no edit"
                .into();
        };
        // a text of the page: which field it is, and where it is written
        if let [element] = self.selection.as_slice()
            && let Some((field, index)) = field_of(element)
        {
            let header = &sheet.header;
            let text = if field == NOTE {
                header.notes.get(index).map(String::as_str)
            } else {
                header.text(field)
            };
            let place = header.place(field);
            let word = |value: serde_json::Value| value.as_str().unwrap_or_default().to_string();
            return format!(
                "{field}: \"{}\" -- {} {} {}, {} page",
                text.unwrap_or_default(),
                word(json!(place.region)),
                word(json!(place.halign)),
                word(json!(place.valign)),
                if place.pages == Pages::All {
                    "every"
                } else {
                    "first"
                },
            );
        }
        if let (true, Some(place)) = (self.entry, self.place) {
            let (measure, into) = sheet.grid.position(place.at);
            let at = if measure < clausters_notation::measure_count(sheet) {
                format!("bar {} + {into}", measure + 1)
            } else {
                format!("the end of bar {measure}")
            };
            let inside: String =
                clausters_notation::around(sheet, place.staff, place.voice, place.at)
                    .iter()
                    .map(|t| format!(", tuplet {}:{}", t.num, t.numbase))
                    .collect();
            return format!(
                "note entry: staff {} voice {}, {at}{inside} -- a to g write, Shift adds \
                 to the chord, 0 a rest, Esc leaves",
                place.staff + 1,
                place.voice + 1,
            );
        }
        // something written beside the notes: what it is, in the model
        let attached = selection::attached(&self.selection);
        if items.is_empty() {
            match attached.as_slice() {
                [] => {}
                [one] => return selection::describe(sheet, one),
                many => {
                    return format!("{} elements selected -- Delete takes them away", many.len());
                }
            }
        }
        if let (true, Some(m)) = (items.is_empty(), self.measures()) {
            let bars = if m.first == m.last {
                format!("measure {}", m.first)
            } else {
                format!("measures {} to {}", m.first, m.last)
            };
            return format!("{bars}, empty -- a verb of the Measures menu acts on it");
        }
        match items.as_slice() {
            [] if self.selection.is_empty() => HINT.into(),
            // a rest completing a voice is written over like any other
            [] => match element_place(sheet, &self.selection[0]) {
                Some((_, voice, at)) => format!(
                    "rest, measure {}, voice {} -- a paste or a note writes over it",
                    sheet.grid.position(at).0 + 1,
                    voice + 1
                ),
                None => "drawn by the page, which no verb acts on by itself".into(),
            },
            [one] => match verbs::locate(sheet, *one) {
                Some(at) => {
                    let mut line = selection::item_named(sheet, *one);
                    line.push_str(&format!(", voice {}", at.voice + 1));
                    if let Some(marks) = at.item.marks() {
                        for word in selection::marks_said(marks) {
                            line.push_str(&format!(", {word}"));
                        }
                    }
                    if matches!(at.item, clausters_notation::Item::Note { tie: true, .. }) {
                        line.push_str(", tied");
                    }
                    line
                }
                None => "what was selected is gone".into(),
            },
            many => format!("{} items selected", many.len()),
        }
    }

    /// What `widget` is corrected with, as the score now stands -- nothing for
    /// a widget that is not this window's.
    ///
    /// **Only the page and its scroll are worth an engraving.** The status
    /// line is a sentence and a tool a state, so each is answered with that
    /// alone: a client asks for a window's widgets one by one (the door's
    /// `props`), and answering each with the whole window engraved the score
    /// once per tool and palette entry -- some hundred and sixty times for
    /// one selection made from a script.
    fn resync_widget(&mut self, widget: i64) -> Vec<Correction> {
        let Some(ids) = self.ids else {
            return Vec::new();
        };
        let is = |id: i32| i64::from(id) == widget;
        if is(ids.page) || ids.scroll.is_some_and(is) {
            return self.corrections();
        }
        if ids.status.is_some_and(is) {
            return vec![Correction {
                widget,
                props: json!({"text": self.describe()}),
            }];
        }
        let chrome = self.tools.values().any(|id| is(*id)) || self.window.is_some_and(is);
        if chrome {
            return self.chrome();
        }
        Vec::new()
    }

    /// **Every widget of the window, corrected**: the page re-engraved, the
    /// scroll sized to it, the selection drawn and the status line told.
    fn corrections(&mut self) -> Vec<Correction> {
        let Some(ids) = self.ids else {
            return Vec::new();
        };
        let page = self.page();
        self.drawn = page.draw.kinds.keys().cloned().collect();
        // an item re-engraved may be drawn as other parts than it was, and
        // what else was selected stays while the page still draws it: a slur
        // taken away is no longer selected
        let items = self.items();
        let alone = self.chord_pitches();
        let others: Vec<String> = self
            .selection
            .iter()
            .filter(|id| item_id(id).is_none() && self.drawn.contains(*id))
            .cloned()
            .collect();
        // a pitch of a chord selected alone stays so, in the parts it is
        // drawn in now
        let mut selection: Vec<String> = Vec::new();
        for item in items {
            let pitches: Vec<usize> = alone
                .iter()
                .filter(|(id, _)| *id == item)
                .map(|(_, k)| *k)
                .collect();
            if pitches.is_empty() {
                selection.extend(self.elements_of(&[item]));
                continue;
            }
            for k in pitches {
                let before = selection.len();
                selection.extend(
                    self.drawn
                        .iter()
                        .filter(|id| item_id(id) == Some(item) && pitch_index(id) == Some(k))
                        .cloned(),
                );
                if selection.len() == before {
                    selection.push(format!("n{item}-p{}", k + 1));
                }
            }
        }
        self.selection = selection;
        self.selection.extend(others);
        let mut out: Vec<Correction> = correction(&page, ids, self.scale())
            .into_iter()
            .map(|(widget, props)| Correction {
                widget: i64::from(widget),
                props,
            })
            .collect();
        if let Some(Value::Object(props)) = out.first_mut().map(|c| &mut c.props) {
            props.insert("selected".into(), json!(self.selection));
            props.insert("entry".into(), json!(self.entry));
            props.insert("edit_cursor".into(), self.edit_cursor());
        }
        if let Some(status) = ids.status {
            out.push(Correction {
                widget: i64::from(status),
                props: json!({"text": self.describe()}),
            });
        }
        // the bar and the tools show the editor's state, so they are told
        // when that may have moved: a paper undone, a layout switched from a
        // script, another voice selected
        out.extend(self.chrome());
        out
    }

    /// **Every widget of the window, corrected** -- what a history step leaves
    /// behind.
    pub fn resync_all(&mut self, version: i64) -> Answer {
        // over a sequence, a step or another editor may have changed it
        self.follow();
        conversation::answer(0, version, None, self.corrections())
    }

    /// Answers the stamp a [`Kind::Step`] carried, once the caller has walked.
    pub fn acknowledge(&self, seq: i64, version: i64, reason: Option<String>) -> Answer {
        conversation::answer(seq, version, reason, Vec::new())
    }

    /// **One message from the host**, read and answered ([`turn::turn`]).
    pub fn event(&mut self, event: &Event, version: i64) -> Outcome {
        turn::turn(self, event, version)
    }

    /// **The payloads of a history step**, put back on the score: whether it
    /// changed, and what puts it back when another structure of the same step
    /// refuses it ([`put_back`](Self::put_back)).
    pub(crate) fn apply_step(&mut self, payloads: &[Opaque]) -> (bool, Kept) {
        // Over a sequence the step is the sequence's, written in its
        // vocabulary: it is applied there and the page read again.
        if let Some(over) = &self.over {
            let (applied, done) = {
                let mut sequence = over.sequence.lock().unwrap_or_else(|e| e.into_inner());
                crate::notes::editor::step_of(&mut sequence, payloads)
            };
            self.follow();
            return (applied, Kept::Over(done));
        }
        let before = Kept::Page(self.held().mei());
        self.stand();
        let bars = self.bars();
        let mut applied = false;
        for payload in payloads {
            applied |= self.load_page(&payload.0);
        }
        if self.bars() != bars {
            self.let_go_measures();
        }
        self.stand_again();
        (applied, before)
    }

    /// Whether a note is selected, or a chord.
    fn notes_selected(&self) -> bool {
        let items = self.items();
        let held = self.held();
        held.sheet().is_some_and(|sheet| {
            items
                .iter()
                .any(|id| verbs::locate(sheet, *id).is_some_and(|at| at.item.sounds()))
        })
    }

    /// What says which bar a number names: how many there are, and the meters
    /// they are counted by.
    fn bars(&self) -> (usize, Vec<clausters_notation::Meter>) {
        let held = self.held();
        let meters = held.sheet().map(|sheet| sheet.grid.meters.clone());
        drop(held);
        (self.measures_written(), meters.unwrap_or_default())
    }

    /// How many measures the score is written in.
    fn measures_written(&self) -> usize {
        self.held().sheet().map_or(0, measure_count)
    }

    /// Puts back what [`apply_step`](Self::apply_step) did.
    pub(crate) fn put_back(&mut self, kept: Kept) {
        match (kept, &self.over) {
            (Kept::Over(done), Some(over)) => {
                let mut sequence = over.sequence.lock().unwrap_or_else(|e| e.into_inner());
                crate::notes::editor::step_back(&mut sequence, done);
                drop(sequence);
                self.follow();
            }
            (Kept::Page(mei), None) => {
                let mut held = self.held();
                if held.mei() != mei {
                    let _ = held.load(&mei);
                }
            }
            _ => {}
        }
        self.stand_again();
    }

    /// **What the page has in its voices**, as one number: each item's value
    /// and pitches, and no id, which a page read again gives anew. Over a
    /// sequence it is each note and where it starts: silence is no event of
    /// it, and is divided anew at each reading.
    fn contents(&self) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let held = self.held();
        let mut hash = std::hash::DefaultHasher::new();
        for staff in &held.sheet()?.staves {
            for voice in &staff.voices {
                let mut onset = Ratio::ZERO;
                let mut said = 0_usize;
                for item in &voice.items {
                    let (at, dur) = (onset, item.dur());
                    onset = onset + dur;
                    if self.is_over() && !item.sounds() {
                        continue;
                    }
                    said += 1;
                    (at.numer(), at.denom()).hash(&mut hash);
                    (dur.numer(), dur.denom()).hash(&mut hash);
                    for pitch in item.pitches() {
                        pitch.midi().hash(&mut hash);
                    }
                    item.pitches().len().hash(&mut hash);
                }
                said.hash(&mut hash);
            }
        }
        Some(hash.finish())
    }

    /// The cursor stands where it does with the page as it is now.
    fn stand(&mut self) {
        if let Some(place) = self.place.filter(|_| self.entry)
            && let Some(contents) = self.contents()
        {
            self.stood.insert(contents, place);
        }
    }

    /// The cursor back where it stood with the page as it is now, when it
    /// was this one.
    fn stand_again(&mut self) {
        if self.entry
            && let Some(place) = self.contents().and_then(|now| self.stood.get(&now))
        {
            self.place = Some(*place);
        }
    }

    /// **The page a payload names** (`{"edit": {"mei"}}`, or `{"mei"}`), loaded:
    /// whether it is another.
    fn load_page(&mut self, payload: &Value) -> bool {
        let payload = payload.get("edit").unwrap_or(payload);
        let Some(mei) = payload.get("mei").and_then(Value::as_str) else {
            return false;
        };
        let mut held = self.held();
        if held.mei() == mei {
            return false;
        }
        held.load(mei)
    }

    /// **One verb a client calls** -- `{"action", ...}`, as [`verbs::Action`]
    /// reads it -- over what is selected, as one entry of the history. The
    /// answer corrects the window, unasked.
    pub fn act(&mut self, request: &Value, version: i64) -> Outcome {
        let mut out = <Outcome as turn::Turned>::at(version);
        out.turn = Kind::Route;
        let reason = self.perform(request, &mut out);
        let mut corrections = self.corrections();
        // **A verb a client called is refused on the status line**: no
        // gesture of the window asked for it, so there is no edit of the
        // host's for the reason to be said on
        if let (Some(why), Some(status)) = (&reason, self.ids.and_then(|ids| ids.status)) {
            corrections.push(Correction {
                widget: i64::from(status),
                props: json!({"text": why}),
            });
        }
        out.refused.clone_from(&reason);
        out.answer = Some(conversation::answer(0, out.version, reason, corrections));
        out
    }

    /// One verb, read, planned over the selection and applied; what it left
    /// is on `out`, and the answer is why it was refused, if it was.
    fn perform(&mut self, request: &Value, out: &mut Outcome) -> Option<String> {
        match serde_json::from_value::<Action>(request.clone()) {
            Err(why) => Some(format!("no such verb: {why}")),
            Ok(Action::Open { data }) => self.open_document(&data, out),
            // in note entry the space it divides is the cursor's
            Ok(action @ Action::Tuplet { count, numbase }) if self.entry => self
                .enter_tuplet(count, numbase, &action.label(), out)
                .err(),
            Ok(action) => {
                // **A verb means what the selection makes it mean**
                // (`selection`): Delete takes away what is selected, the slur
                // and not its notes; any other verb, with nothing but what is
                // written beside the notes selected, reads the notes it is
                // attached to.
                let mut items = self.items();
                let mut scope = verbs::Scope {
                    measures: Self::spanned(&self.measures_numbered()),
                    pitches: self.chord_pitches(),
                };
                // in note entry measures are added at the cursor's, as a
                // paste goes where it stands
                if action.adds_measures()
                    && let Some(measure) = self.cursor_measure()
                {
                    items.clear();
                    scope.measures = Some(measure);
                }
                let attached = selection::attached(&self.selection);
                let planned = {
                    let held = self.held();
                    match held.sheet() {
                        None => Err("this document has no model to edit".into()),
                        Some(sheet) if action == Action::Delete && !attached.is_empty() => {
                            let mut ops = selection::removal(sheet, &attached);
                            if items.is_empty() {
                                Ok(ops)
                            } else {
                                verbs::ops(sheet, &items, &action).map(|deleted| {
                                    ops.extend(deleted);
                                    ops
                                })
                            }
                        }
                        Some(sheet) if items.is_empty() && !attached.is_empty() => {
                            verbs::ops(sheet, &selection::anchors(&attached), &action)
                        }
                        Some(sheet) => verbs::ops_over(sheet, &items, &scope, &action),
                    }
                };
                let known = self.known_items();
                let revalued: Vec<u64> = planned
                    .iter()
                    .flatten()
                    .filter_map(|op| match op {
                        Op::SetValues { values } => Some(values.iter().map(|(id, _)| *id)),
                        _ => None,
                    })
                    .flatten()
                    .collect();
                let reason = planned
                    .and_then(|ops| self.edit(&ops, &action.done(&ops), out))
                    .err();
                if reason.is_none() && !revalued.is_empty() {
                    self.select_written(&revalued, &known, out);
                }
                // a pitch deleted from a chord leaves the chord selected,
                // whose places have moved up
                if reason.is_none() && action == Action::Delete && !scope.pitches.is_empty() {
                    self.selection.retain(|id| pitch_index(id).is_none());
                    for (item, _) in &scope.pitches {
                        let whole = format!("n{item}");
                        if !self.selection.contains(&whole) {
                            self.selection.push(whole);
                        }
                    }
                    out.selected = Some(self.selection.clone());
                }
                reason
            }
        }
    }

    /// **Open the document `data` in place of the score**, as one entry: the
    /// engraver reads it, whatever format it is in, and the model is read off
    /// what it loaded. A document it cannot read leaves the score as it was.
    /// **This is an edit of the document**, what a script's `load` is, and the
    /// file stays: a file opened from the window is another document
    /// ([`crate::closing::FileChange`]).
    fn open_document(&mut self, data: &str, out: &mut Outcome) -> Option<String> {
        if let Some(why) = self.refusal() {
            return Some(why);
        }
        let before = self.held().mei();
        if !self.held().load(data) {
            self.held().load(&before);
            return Some("that document could not be read as a score".into());
        }
        // the page is written from the model, as when an editor opens, so a
        // press names an item at once
        let written = self
            .held()
            .sheet()
            .and_then(|sheet| sheet_to_mei(sheet).ok());
        if let Some(mei) = written {
            self.held().load(&mei);
        }
        self.selection.clear();
        self.stretch = false;
        out.selected = Some(Vec::new());
        self.laid.clear();
        self.recorded(before, "open", out);
        None
    }

    /// **The document `data` as the window would hold it**, written from its
    /// model where it has one, so a press names an item at once; or why it
    /// does not read; and what of it the score leaves out
    /// (`clausters_notation::Score::unread`). The score is left as it was.
    pub(crate) fn read_document(&self, data: &str) -> Result<(String, Vec<String>), String> {
        let mut held = self.held();
        let before = held.mei();
        if !held.load(data) {
            held.load(&before);
            return Err("that document could not be read as a score".into());
        }
        let written = held.sheet().and_then(|sheet| sheet_to_mei(sheet).ok());
        let mei = written.unwrap_or_else(|| held.mei());
        let unread = held.unread().to_vec();
        held.load(&before);
        Ok((mei, unread))
    }

    /// **The document File > New makes**: one staff in the treble clef, common
    /// time, C major, four empty bars.
    pub(crate) fn blank_document(&self) -> Result<String, String> {
        let mut sheet = Sheet::default();
        sheet.staves[0].voices[0].items = (0..4)
            .map(|_| Item::Rest {
                id: 0,
                dur: sheet.grid.meter_at(0).bar(),
            })
            .collect();
        sheet.assign_ids();
        sheet_to_mei(&sheet).map_err(|_| "a new score could not be written".to_string())
    }

    /// Whether the window has a document.
    #[must_use]
    pub fn has_document(&self) -> bool {
        self.document
    }

    /// The identity of the document in the window.
    #[must_use]
    pub fn binding(&self) -> i64 {
        self.binding
    }

    /// The title its window was opened with.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The score its file holds, from now on.
    fn set_saved(&mut self, mei: String) {
        self.saved = mei;
        self.saves += 1;
    }

    /// What the window leaves its document as, for whoever held it; nothing
    /// when it has none.
    fn left(&self) -> Option<Value> {
        self.document
            .then(|| json!({"mei": self.held().mei(), "path": self.path}))
    }

    /// Nothing of the document that went stays on the window.
    fn start_over(&mut self) {
        self.binding += 1;
        self.leaving = None;
        self.entry = false;
        self.selection.clear();
        self.stretch = false;
        self.laid.clear();
        self.cursor = 0.0;
        self.place = None;
        self.left = None;
        self.entered.clear();
        let saved = self.held().mei();
        self.set_saved(saved);
    }

    /// **A change of the window's document**, by the rule every application
    /// changes one by ([`crate::file::change_file`]). A page over a sequence
    /// has no file of its own.
    fn change_file(
        &mut self,
        change: crate::closing::FileChange,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        crate::file::change_file(self, change, out)
    }

    /// **Whether event `event` is one a window with no document answers**:
    /// its File verbs, its forms, its close and the files let go over it.
    #[must_use]
    pub fn allows_empty(&self, event: &Event) -> bool {
        if event.addr != "/gui_event" {
            return true;
        }
        let form = event
            .args
            .first()
            .and_then(Value::as_i64)
            .is_some_and(|widget| self.dialogs.name(widget).is_some());
        let dropped = event.args.get(3).and_then(Value::as_str) == Some("dropped");
        form || dropped || crate::chrome::needs_no_file(&event.args)
    }

    /// **Whether the score has changes its file does not hold.**
    #[must_use]
    pub fn unsaved(&self) -> bool {
        self.document && self.held().mei() != self.saved
    }

    /// **Whether there is unsaved work**, read at the context's `version`:
    /// [`Self::unsaved`] again only when an edit or a save may have moved
    /// it, and its last answer otherwise, since the window's title asks after
    /// every turn and the comparison writes the document out.
    pub(crate) fn unsaved_at(&self, version: i64) -> bool {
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

    /// **The score as it stands is what its file holds**: what a holder says
    /// once it has written the file a save named.
    pub fn mark_saved(&mut self) {
        let saved = self.held().mei();
        self.set_saved(saved);
    }

    /// **Close**, by the rule every editor closes by ([`crate::closing`]).
    fn close(&mut self, out: &mut Outcome) -> (Option<String>, Option<Vec<Correction>>) {
        let (reason, shown) = crate::closing::close(self, out);
        (reason, Some(shown))
    }

    /// **Back to start**: the cursor a pass starts from is the score's
    /// first beat, and a stopped playback is cued there. One item picked is a
    /// place a pass would start from instead, so it goes; a stretch is what a
    /// pass plays, as a time range is, so it stays, and the start is its own.
    fn rewind(&mut self, out: &mut Outcome) -> Vec<Correction> {
        let start = self.pass()["range"][0].as_f64().unwrap_or(0.0);
        self.go_to(start, out)
    }

    /// **On to the end**: past what the last item ends at, by the rule of
    /// [`Self::rewind`].
    fn go_to_end(&mut self, out: &mut Outcome) -> Vec<Correction> {
        let end = self.held().sheet().and_then(|sheet| {
            sheet
                .staves
                .iter()
                .flat_map(|staff| &staff.voices)
                .map(|voice| {
                    voice
                        .items
                        .iter()
                        .fold(Ratio::ZERO, |end, item| end + item.dur())
                })
                .max()
                .map(|end| end.to_f64() * RENDER_BEAT_UNIT as f64)
        });
        self.go_to(end.unwrap_or(0.0), out)
    }

    /// The position cursor at `beat`, and what picking an item left of it gone.
    fn go_to(&mut self, beat: f64, out: &mut Outcome) -> Vec<Correction> {
        self.cursor = beat;
        out.locate = Some(beat);
        if self.stretch || self.items().len() != 1 {
            return Vec::new();
        }
        self.select_by("", "");
        out.selected = Some(Vec::new());
        self.selected()
    }

    /// **The loop switch**, turned: a pass in progress follows it, and the
    /// chrome that shows it -- the toolbar's switch, the menu's check -- is
    /// corrected.
    ///
    /// **It is one switch with the host's**, the one `L` turns. `L` arrives
    /// with the state the host left it in; a turn of the toolbar's switch or
    /// of the menu's (`mine`) tells the host -- `looping`, on the window --
    /// so its next `L` starts from here and never asks for the state the
    /// switch already has.
    /// **A transport button** ([`crate::transport::Asked`]): what it asks of
    /// the playback, beside the pass a play from a stop plays.
    fn transport(&mut self, asked: crate::transport::Asked, out: &mut Outcome) -> Vec<Correction> {
        out.transport = Some(asked);
        out.play = Some(self.pass());
        match asked {
            crate::transport::Asked::Toggle => self.leave_to_play(),
            crate::transport::Asked::Stop => self.corrections(),
            // the playback's own switches, which the window's readings show,
            // and what a page has none of
            crate::transport::Asked::StopAtEnd
            | crate::transport::Asked::Metronome
            | crate::transport::Asked::Record => Vec::new(),
        }
    }

    fn set_looping(&mut self, on: bool, mine: bool, out: &mut Outcome) -> Vec<Correction> {
        self.looping = on;
        out.relooped = Some(self.pass());
        let mut shown = self.chrome();
        if mine
            && let Some(window) = self.window
            && let Some(Value::Object(props)) = shown
                .iter_mut()
                .find(|c| c.widget == i64::from(window))
                .map(|c| &mut c.props)
        {
            props.insert("looping".into(), json!(on));
        }
        shown
    }

    /// **Save** ([`crate::file::save`]): the score goes to its file, which the
    /// turn's outcome names for whoever drives the editor to write; a score
    /// with no file yet is asked for one.
    fn save(&mut self, out: &mut Outcome) -> (Option<String>, Option<Vec<Correction>>) {
        let (reason, shown) = crate::file::save(self, out);
        (reason, Some(shown))
    }

    /// **A pick of the menu bar**, answered: a step of the history is the
    /// context's to walk, an edit is the verb it wrote, and what is the
    /// window's own -- the layout, entry, the value in hand, selecting
    /// everything -- moves the editor and enters no history.
    fn pick(&mut self, message: &conversation::Message, args: &[Value], out: &mut Outcome) {
        // **a file of Open Recent** is opened as the Open form's would be
        if let Some(path) = crate::chrome::recent_pick(args) {
            out.turn = Kind::Route;
            let reason = crate::file::path_given(self, true, &path, out);
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                reason,
                Vec::new(),
            ));
            return;
        }
        let verb = args.get(4).map(text).unwrap_or_default();
        // **a MIDI output of the list** is the window's own state
        if verb == crate::transport::MIDI_OUTPUT {
            self.midi_output =
                crate::transport::midi_port_of(args.get(5..).unwrap_or_default(), "output");
            out.turn = Kind::Route;
            let shown = self.chrome();
            out.answer = Some(conversation::answer(message.seq, out.version, None, shown));
            return;
        }
        let state = args.get(5).map(int);
        if self.panel_verb(message, &verb, out) {
            return;
        }
        self.answer_pick(message, &verb, state, out);
    }

    /// **A panel verb** (a palette shown, hidden or switched), from the
    /// View menu, a key or a script: answered, and whether it was one.
    fn panel_verb(
        &mut self,
        message: &conversation::Message,
        verb: &str,
        out: &mut Outcome,
    ) -> bool {
        let Some((reason, corrections)) = crate::panels::turn(self, verb, out) else {
            return false;
        };
        out.turn = Kind::Route;
        out.answer = Some(conversation::answer(
            message.seq,
            out.version,
            reason,
            corrections,
        ));
        true
    }

    /// **What the menu's verb `verb` asks, answered**: a pick of the bar,
    /// or the key that performs the same verb.
    fn answer_pick(
        &mut self,
        message: &conversation::Message,
        verb: &str,
        state: Option<i64>,
        out: &mut Outcome,
    ) {
        let mut reason = None;
        // a form opened corrects its own widgets, and no page is engraved
        let mut shown = None;
        match menu::read(verb, state) {
            menu::Pick::Undo | menu::Pick::Redo => {
                out.turn = Kind::Step;
                out.seq = message.seq;
                out.redo = verb == "redo";
                return;
            }
            menu::Pick::Act(action) => reason = self.perform(&action, out),
            menu::Pick::SelectAll => {
                let all = self.known_items();
                self.selection = self.elements_of(&all);
                self.stretch = true;
                out.selected = Some(self.selection.clone());
            }
            // a page over a sequence has no file to ask for
            menu::Pick::Dialog(dialogs::Form::File(
                dialogs::File::Open | dialogs::File::SaveAs,
            )) if self.over.is_some() => reason = Some(OVER_NO_FILE.into()),
            menu::Pick::Dialog(form) => {
                let (why, corrections) = self.open_form(form);
                reason = why;
                shown = Some(corrections);
            }
            menu::Pick::Save => (reason, shown) = self.save(out),
            menu::Pick::CloseFile => {
                let (why, asked) = self.change_file(crate::closing::FileChange::Close, out);
                reason = why;
                shown = Some(asked);
            }
            menu::Pick::New => {
                let (why, asked) = self.change_file(crate::closing::FileChange::New, out);
                reason = why;
                shown = Some(asked);
            }
            menu::Pick::Close => (reason, shown) = self.close(out),
            menu::Pick::Play => {
                out.play = Some(self.pass());
                shown = Some(self.leave_to_play());
            }
            menu::Pick::Transport(asked) => shown = Some(self.transport(asked, out)),
            menu::Pick::Rewind => shown = Some(self.rewind(out)),
            menu::Pick::ToEnd => shown = Some(self.go_to_end(out)),
            menu::Pick::Loop(on) => shown = Some(self.set_looping(on, true, out)),
            menu::Pick::Layout(view) => self.view = view,
            menu::Pick::Entry(on) => {
                reason = on.then(|| self.refusal()).flatten();
                self.set_entry(on);
            }
            menu::Pick::Value(value) => self.value = value,
            // the path came with the pick, which opened it (`pick`)
            menu::Pick::Recent => {
                reason = Some("a file of Open Recent is named by its path".into())
            }
            menu::Pick::Unknown => reason = Some(format!("the menu has no entry for {verb}")),
        }
        out.turn = Kind::Route;
        let corrections = shown.unwrap_or_else(|| self.corrections());
        out.answer = Some(conversation::answer(
            message.seq,
            out.version,
            reason,
            corrections,
        ));
    }

    /// **Why a change is refused**, or `None` where a hand may change the
    /// score: the one answer every door that would change the document asks.
    fn refusal(&self) -> Option<String> {
        (!self.editable).then(|| READ_ONLY.to_string())
    }

    /// Apply `ops` as one entry called `label`: the MEI before them is its
    /// inverse, and the one after is what redoes it. Nothing is recorded when
    /// nothing changed; a refusal leaves the score as it was.
    fn edit(&mut self, ops: &[Op], label: &str, out: &mut Outcome) -> Result<(), String> {
        if let Some(why) = self.refusal() {
            return Err(why);
        }
        self.stand();
        let before = self.held().mei();
        {
            let mut held = self.held();
            if let Err(why) = held.try_apply_all(ops) {
                held.load(&before);
                return Err(format!("{label}: {why}"));
            }
        }
        if ops
            .iter()
            .any(|op| matches!(op, Op::InsertMeasures { .. } | Op::RemoveMeasures { .. }))
            && self.let_go_measures()
        {
            out.selected = Some(Vec::new());
        }
        self.recorded(before, label, out);
        if ops.iter().any(|op| matches!(op, Op::SetMeter { .. })) && self.select_measures_again() {
            out.selected = Some(self.selection.clone());
        }
        Ok(())
    }

    /// **Write one item**, as one entry: `op` applied, the accidental that
    /// was armed given to the note it made -- and let go, since it was for
    /// that note -- and what was written selected. Answers it: the new item, or
    /// the tied ones the value was distributed in.
    fn write(
        &mut self,
        op: Op,
        label: &str,
        note: bool,
        out: &mut Outcome,
    ) -> Result<Vec<u64>, String> {
        if let Some(why) = self.refusal() {
            return Err(why);
        }
        self.stand();
        let before = self.held().mei();
        let known = self.known_items();
        let applied = self.held().try_apply(&op);
        if let Err(why) = applied {
            self.held().load(&before);
            return Err(format!("{label}: {why}"));
        }
        // from the time it was written: a gap before it is filled with rests,
        // which are new too
        let new = match &op {
            Op::Enter {
                at: Some(at),
                staff,
                voice,
                ..
            } => {
                let place = Place {
                    staff: *staff,
                    voice: *voice,
                    at: *at,
                };
                let held = self.held();
                held.sheet()
                    .map(|sheet| entry::written_from(sheet, place, note, &known))
                    .unwrap_or_default()
            }
            _ => self
                .known_items()
                .into_iter()
                .find(|i| !known.contains(i))
                .into_iter()
                .collect(),
        };
        if let (false, Some(alter), true) = (new.is_empty(), self.accidental, note) {
            let planned = {
                let held = self.held();
                held.sheet()
                    .map(|sheet| verbs::ops(sheet, &new, &Action::Accidental { alter }))
            };
            if let Some(Ok(ops)) = planned {
                // the note is written with or without its accidental
                let _ = self.held().try_apply_all(&ops);
            }
            self.accidental = None;
        }
        if !new.is_empty() {
            self.selection = new.iter().map(|id| format!("n{id}")).collect();
            self.stretch = false;
            out.selected = Some(self.selection.clone());
        }
        self.recorded(before, label, out);
        Ok(new)
    }

    /// **The value in hand as it is written at `place`**: how long it lasts
    /// there, in the proportion of that place, and where what is written ends
    /// -- past every space it goes on into, or the end of the last measure.
    fn value_at(&self, place: Place) -> Result<(Ratio, Ratio), String> {
        let held = self.held();
        let sheet = held.sheet().ok_or("this document has no model to edit")?;
        let Place { staff, voice, at } = place;
        let written = self.written();
        let end = clausters_notation::spread(sheet, staff, voice, at, written)
            .last()
            .map_or(at, |(from, dur)| *from + *dur);
        Ok((
            written * clausters_notation::scale_at(sheet, staff, voice, at),
            end,
        ))
    }

    /// **A tuplet made during note entry**, as one entry: the value in hand
    /// at the cursor is what is divided -- the note that starts there kept as
    /// its first, a rest where there is none -- and the cursor goes on from
    /// its first rest with the value of its members in hand, so what is typed
    /// next fills it.
    fn enter_tuplet(
        &mut self,
        count: u32,
        numbase: Option<u32>,
        label: &str,
        out: &mut Outcome,
    ) -> Result<(), String> {
        let place = self.place.unwrap_or_default();
        // of a value that goes on past this space, what is in it is divided
        let dur = {
            let held = self.held();
            let sheet = held.sheet().ok_or("this document has no model to edit")?;
            let Place { staff, voice, at } = place;
            clausters_notation::spread(sheet, staff, voice, at, self.written())
                .first()
                .map(|(_, dur)| *dur)
        };
        let Some(dur) = dur else {
            return Ok(());
        };
        let (ops, id) = {
            let held = self.held();
            let mut sheet = held
                .sheet()
                .cloned()
                .ok_or("this document has no model to edit")?;
            let mut ops = Vec::new();
            let there = entry::item_at(&sheet, place);
            if there.is_none_or(|item| item.dur() != dur) {
                let written = Op::Enter {
                    at: Some(place.at),
                    item: None,
                    dur,
                    pitches: there
                        .map(|item| item.pitches().to_vec())
                        .unwrap_or_default(),
                    position: None,
                    staff: place.staff,
                    voice: place.voice,
                    chord: false,
                };
                sheet = clausters_notation::apply(sheet, &written)?;
                ops.push(written);
            }
            let id = entry::item_at(&sheet, place)
                .map(Item::id)
                .ok_or("there is nothing to divide there")?;
            ops.push(Op::Tuplet {
                id,
                num: i64::from(count),
                numbase: numbase.map(i64::from),
            });
            (ops, id)
        };
        self.edit(&ops, label, out)?;
        let member = {
            let held = self.held();
            held.sheet().and_then(|sheet| {
                let member = entry::item_at(sheet, place)?.dur();
                let scale = clausters_notation::scale_at(sheet, place.staff, place.voice, place.at);
                Some((
                    entry::first_rest(sheet, place, place.at + dur),
                    entry::in_hand(member / scale),
                ))
            })
        };
        if let Some((next, value)) = member {
            self.place = Some(next);
            if let Some((value, dotted)) = value {
                (self.value, self.dotted) = (value, dotted);
            }
        }
        self.entered.clear();
        self.selection = vec![format!("n{id}")];
        self.stretch = false;
        out.selected = Some(self.selection.clone());
        Ok(())
    }

    /// The score moved from `before`: the entry, and the version.
    fn recorded(&mut self, before: String, label: &str, out: &mut Outcome) {
        let after = self.held().mei();
        if after == before {
            return;
        }
        // Over a sequence the entry is the sequence's: the edit written
        // back, to be put back by restoring the sequence.
        let leg = if self.over.is_some() {
            self.written_back()
        } else {
            Some(Leg {
                forward: json!({"edit": {"mei": after}}),
                backward: json!({"mei": before}),
                ..Leg::default()
            })
        };
        if let Some(leg) = leg {
            out.record = Some(Record {
                label: label.into(),
                legs: vec![leg],
            });
        }
        out.changed = true;
        out.version += 1;
    }

    fn gesture(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if let Some(name) = self.tool_of(widget).map(str::to_string) {
            return self.tool(&name, tag, out);
        }
        if let Some(name) = self.dialogs.name(widget).map(str::to_string) {
            return self.form_said(&name, tag, values, out);
        }
        // a palette's close mark, recorded as its verb would be
        if let Some(name) = crate::panels::named(&self.palettes, widget).map(str::to_string) {
            return crate::panels::reported(self, &name, tag, values, out);
        }
        // an entry of a palette is a verb over what is selected
        if let Some(name) = self.palette_entry(widget) {
            return match palettes::read(name, tag) {
                // an entry that needs words opens the form that asks for them
                Some(action) if action.get("dialog").is_some() => {
                    match action["dialog"].as_str().and_then(dialogs::Form::named) {
                        Some(form) => self.open_form(form),
                        None => (None, Vec::new()),
                    }
                }
                Some(action) => {
                    let reason = self.perform(&action, out);
                    (reason, self.corrections())
                }
                None => (None, Vec::new()),
            };
        }
        if self.ids.map(|ids| i64::from(ids.page)) != Some(widget) {
            return (None, Vec::new());
        }
        match tag {
            // A press named the element under it, or nothing.
            "element" => {
                let picked = values.first().map(text).unwrap_or_default();
                let mode = values.get(1).map(text).unwrap_or_default();
                self.select_by(&picked, &mode);
                out.selected = Some(self.selection.clone());
                // **A press on the page places the cursor**, as a click does on
                // a time axis, and the pass in progress is the new selection's.
                if mode.is_empty() && !self.selection.is_empty() {
                    let pass = self.pass();
                    self.cursor = pass["from"].as_f64().unwrap_or(self.cursor);
                    out.locate = Some(self.cursor);
                    out.relooped = Some(pass);
                }
                (None, self.selected())
            }
            // The clipboard's three verbs, asked by the page: the passage
            // copied goes out with the turn, and the one pasted comes with it.
            "copy" | "cut" => {
                let reason = self.copy(tag == "cut", out);
                (reason, self.corrections())
            }
            "paste" => {
                let document = values.first().map(text).unwrap_or_default();
                let reason = self.paste(&document, out).err();
                (reason, self.corrections())
            }
            // A drag named the staff position a note reaches.
            "transpose" => {
                let (Some(element), Some(position)) = (values.first().map(text), values.get(1))
                else {
                    return (None, Vec::new());
                };
                if let Some(why) = self.refusal() {
                    return (Some(why), self.corrections());
                }
                self.stand();
                let before = self.held().mei();
                if !self
                    .held()
                    .transpose_to_on_any_page(&element, int(position) as i32)
                {
                    return (
                        Some("that cannot be moved there".into()),
                        self.corrections(),
                    );
                }
                self.recorded(before, "move", out);
                (None, self.corrections())
            }
            // A text of the page was typed over where it is drawn: the field
            // its element is, and what it now says.
            "text" => {
                let element = values.first().map(text).unwrap_or_default();
                let written = values.get(1).map(text).unwrap_or_default();
                let Some((field, index)) = field_of(&element) else {
                    let reason = self.typed_over(&element, &written, out).err();
                    return (reason, self.corrections());
                };
                let mut request = json!({"action": "text", "field": field, "text": written});
                if field == NOTE {
                    request["index"] = json!(index);
                }
                let reason = self.perform(&request, out);
                (reason, self.corrections())
            }
            // A press on a staff during note entry named a place: the column
            // it fell in and the line or space under it. A note of the
            // cursor's voice starting there takes the pitch into its chord;
            // anywhere else the input state is written over the stretch --
            // a note or a rest of the value in hand -- and the cursor goes on.
            "enter" => {
                let column = values.first().map(text).unwrap_or_default();
                let position = values.get(1).map(int).unwrap_or(0) as i32;
                let staff = values.get(2).map(int).unwrap_or(0).max(0) as usize;
                let reason = self.enter_pressed(&column, position, staff, out);
                (reason, self.corrections())
            }
            _ => (None, Vec::new()),
        }
    }

    /// **What was typed over `element` of the score**, written: a syllable, a
    /// tempo, a direction, a rehearsal mark, a fingering or a chord symbol.
    fn typed_over(&mut self, element: &str, text: &str, out: &mut Outcome) -> Result<(), String> {
        const NOT_TYPED: &str = "this text is not written by typing over it";
        let found = clausters_notation::attachment_id(element).ok_or(NOT_TYPED)?;
        let (ops, action) = {
            let held = self.held();
            let sheet = held.sheet().ok_or("this document has no model to edit")?;
            let (item, action) = selection::typed_over(sheet, &found, text).ok_or(NOT_TYPED)?;
            (verbs::ops(sheet, &[item], &action)?, action)
        };
        self.edit(&ops, &action.done(&ops), out)
    }

    /// **A press during note entry**, written: into the chord of a note of
    /// the cursor's voice that starts at the column pressed, or over the
    /// stretch from it -- after which the cursor stands past what was
    /// written. Answers why it was refused, if it was.
    fn enter_pressed(
        &mut self,
        column: &str,
        position: i32,
        staff: usize,
        out: &mut Outcome,
    ) -> Option<String> {
        if !self.entry {
            return None;
        }
        let voice = self.place.map_or(0, |p| p.voice);
        let (at, chord) = {
            let held = self.held();
            let Some(sheet) = held.sheet() else {
                return Some("this document has no model to edit".into());
            };
            // a staff with nothing on it is written from its start; a column
            // the model cannot place is written nowhere
            let at = match column {
                "" => Ratio::ZERO,
                column => match element_place(sheet, column) {
                    Some((_, _, at)) => at,
                    None => return Some("there is no time to write at there".into()),
                },
            };
            let place = Place { staff, voice, at };
            let chord = entry::item_at(sheet, place).filter(|item| item.sounds());
            (at, chord.map(|item| (item.id(), item.dur())))
        };
        let place = Place { staff, voice, at };
        if let Some((id, dur)) = chord {
            let op = Op::Enter {
                at: Some(at),
                item: None,
                dur,
                pitches: Vec::new(),
                position: Some(position),
                staff,
                voice,
                chord: true,
            };
            if let Err(why) = self.edit(&[op], "add to the chord", out) {
                return Some(why);
            }
            // the cursor stands past the chord, as after any entry
            self.entered = vec![id];
            self.place = Some(Place {
                at: at + dur,
                ..place
            });
            return None;
        }
        let note = !self.rest;
        let (dur, end) = match self.value_at(place) {
            Ok(value) => value,
            Err(why) => return Some(why),
        };
        let op = Op::Enter {
            at: Some(at),
            item: None,
            dur,
            pitches: Vec::new(),
            position: note.then_some(position),
            staff,
            voice,
            chord: false,
        };
        let label = if note { "write a note" } else { "write a rest" };
        match self.write(op, label, note, out) {
            Err(why) => Some(why),
            Ok(new) => {
                self.entered = if note { new } else { Vec::new() };
                self.place = Some(Place { at: end, ..place });
                None
            }
        }
    }

    /// **A value chosen**, by its key, its tool or the menu: the one in hand,
    /// which note entry writes next, and outside it what the items selected
    /// are given.
    fn choose_value(
        &mut self,
        value: Ratio,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        self.value = value;
        if self.entry || self.items().is_empty() {
            return (None, self.chrome());
        }
        let action = json!({"action": "value", "value": self.written()});
        let reason = self.perform(&action, out);
        (reason, self.corrections())
    }

    /// **The dot chosen**: whether the value in hand has it, and outside note
    /// entry the items selected dotted or not, the one in hand left as it was.
    fn choose_dot(&mut self, on: bool, out: &mut Outcome) -> (Option<String>, Vec<Correction>) {
        if self.entry || self.items().is_empty() {
            self.dotted = on;
            return (None, self.chrome());
        }
        let reason = self.perform(&json!({"action": "dot"}), out);
        (reason, self.corrections())
    }

    /// **What was written again with another value**, `ids`, selected with the
    /// tied notes each goes on into, `known` being the items there were. The
    /// note just entered is still that, and the cursor goes on from its end.
    fn select_written(&mut self, ids: &[u64], known: &[u64], out: &mut Outcome) {
        let just = self.entry && !ids.is_empty() && ids.iter().all(|id| self.entered.contains(id));
        let (written, end) = {
            let held = self.held();
            let Some(sheet) = held.sheet() else {
                return;
            };
            let mut written = Vec::new();
            let mut end = None;
            for at in ids.iter().filter_map(|&id| verbs::locate(sheet, id)) {
                let place = Place {
                    staff: at.staff,
                    voice: at.voice,
                    at: at.onset,
                };
                let others: Vec<u64> = known
                    .iter()
                    .copied()
                    .filter(|id| *id != at.item.id())
                    .collect();
                written.extend(entry::written_from(sheet, place, at.item.sounds(), &others));
                let last = written.last().and_then(|id| verbs::locate(sheet, *id));
                end = last.map(|last| Place {
                    at: last.onset + last.item.dur(),
                    ..place
                });
            }
            (written, end)
        };
        self.selection = written.iter().map(|id| format!("n{id}")).collect();
        out.selected = Some(self.selection.clone());
        if just {
            self.entered = written;
            self.place = end.or(self.place);
        }
    }

    /// **A key of note entry**, performed: a pitch written at the cursor or
    /// added to the chord, a rest, the cursor moved, the note just written
    /// moved, the voice or the value in hand changed. `None` for a verb that
    /// is none of them; else why it was refused, if it was, and what the
    /// window is corrected with.
    fn entry_key(
        &mut self,
        verb: &str,
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        if verb == "entry" {
            let refused = (!self.entry).then(|| self.refusal()).flatten();
            self.set_entry(!self.entry);
            let mut shown = self.cursor_shown();
            shown.extend(self.chrome());
            return Some((refused, shown));
        }
        if verb == "entry_off" {
            self.set_entry(false);
            let mut shown = self.cursor_shown();
            shown.extend(self.chrome());
            return Some((None, shown));
        }
        if let Some(name) = verb.strip_prefix("value_") {
            return Some(self.choose_value(entry::value_of(name)?, out));
        }
        if verb == "dot" {
            return Some(self.choose_dot(!self.dotted, out));
        }
        let place = self.place.filter(|_| self.entry)?;
        let value = self.written();
        let moved = |editor: &mut Self, to: Place| {
            editor.place = Some(to);
            editor.entered.clear();
            (None, editor.cursor_shown())
        };
        let sheet = self.held().sheet().cloned()?;
        if let Some(letter) = verb.strip_prefix("pitch_") {
            let step = entry::step_of(letter)?;
            let (dur, end) = match self.value_at(place) {
                Ok(value) => value,
                Err(why) => return Some((Some(why), Vec::new())),
            };
            let entered = self
                .entered
                .first()
                .and_then(|id| verbs::locate(&sheet, *id));
            let near = entry::near(&sheet, place, entered.map(|at| at.item));
            let pitch = match pitch_near(&sheet, place.staff, place.at, step, near) {
                Ok(pitch) => pitch,
                Err(why) => return Some((Some(why), Vec::new())),
            };
            let op = Op::Enter {
                at: Some(place.at),
                item: None,
                dur,
                pitches: vec![pitch],
                position: None,
                staff: place.staff,
                voice: place.voice,
                chord: false,
            };
            return Some(match self.write(op, "write a note", true, out) {
                Err(why) => (Some(why), self.corrections()),
                Ok(new) => {
                    self.entered = new;
                    self.place = Some(Place { at: end, ..place });
                    (None, self.corrections())
                }
            });
        }
        if let Some(letter) = verb.strip_prefix("chord_") {
            let step = entry::step_of(letter)?;
            // the note just written, every tied part of it, or the one the
            // cursor stands on
            let mut targets: Vec<(usize, usize, Ratio, Item)> = self
                .entered
                .iter()
                .filter_map(|id| verbs::locate(&sheet, *id))
                .map(|at| (at.staff, at.voice, at.onset, at.item.clone()))
                .collect();
            if targets.is_empty() {
                targets.extend(
                    entry::item_at(&sheet, place)
                        .map(|item| (place.staff, place.voice, place.at, item.clone())),
                );
            }
            targets.retain(|(.., item)| item.sounds());
            let Some((staff, _, at, item)) = targets.first() else {
                return Some((Some("there is no note here to add to".into()), Vec::new()));
            };
            // the letter above the chord's top note
            let top = item.pitches().iter().max_by_key(|p| p.midi()).copied();
            let mut pitch = match pitch_near(&sheet, *staff, *at, step, top) {
                Ok(pitch) => pitch,
                Err(why) => return Some((Some(why), Vec::new())),
            };
            if top.is_some_and(|top| pitch.midi() <= top.midi()) {
                pitch.octave += 1;
            }
            let ops: Vec<Op> = targets
                .iter()
                .map(|(staff, voice, at, item)| Op::Enter {
                    at: Some(*at),
                    item: None,
                    dur: item.dur(),
                    pitches: vec![pitch],
                    position: None,
                    staff: *staff,
                    voice: *voice,
                    chord: true,
                })
                .collect();
            let reason = self.edit(&ops, "add to the chord", out).err();
            return Some((reason, self.corrections()));
        }
        if verb == "enter_rest" {
            let (dur, end) = match self.value_at(place) {
                Ok(value) => value,
                Err(why) => return Some((Some(why), Vec::new())),
            };
            let op = Op::Enter {
                at: Some(place.at),
                item: None,
                dur,
                pitches: Vec::new(),
                position: None,
                staff: place.staff,
                voice: place.voice,
                chord: false,
            };
            return Some(match self.write(op, "write a rest", false, out) {
                Err(why) => (Some(why), self.corrections()),
                Ok(_) => {
                    self.entered.clear();
                    self.place = Some(Place { at: end, ..place });
                    (None, self.corrections())
                }
            });
        }
        if let Some(steps) = match verb {
            "step_up" => Some(1),
            "step_down" => Some(-1),
            "octave_up" => Some(7),
            "octave_down" => Some(-7),
            _ => None,
        } {
            let mut ids = self.entered.clone();
            if ids.is_empty() {
                ids.push(entry::item_at(&sheet, place).map(Item::id)?);
            }
            let ops: Vec<Op> = ids
                .into_iter()
                .map(|id| Op::MoveSteps {
                    id,
                    steps,
                    pitch: None,
                })
                .collect();
            let reason = self.edit(&ops, "move", out).err();
            return Some((reason, self.corrections()));
        }
        if let Some(n) = verb.strip_prefix("voice_") {
            let voice: usize = n.parse().ok()?;
            if !(1..=entry::VOICES).contains(&voice) {
                return None;
            }
            return Some(moved(
                self,
                Place {
                    voice: voice - 1,
                    ..place
                },
            ));
        }
        let to = match verb {
            "cursor_left" => entry::back(&sheet, place, value),
            "cursor_right" => entry::on(&sheet, place, value),
            "bar_left" => entry::bar_back(&sheet, place),
            "bar_right" => entry::bar_on(&sheet, place),
            "staff_up" => entry::staff_by(&sheet, place, -1),
            "staff_down" => entry::staff_by(&sheet, place, 1),
            _ => return None,
        };
        Some(moved(self, to))
    }

    /// **A key over the selection**, where the window is not writing notes
    /// with it: the same keys note entry reads, meaning what the mode makes
    /// them mean. Delete takes away what is selected, whatever it is; the
    /// arrows up and down move the selected notes a step, or an octave with
    /// Ctrl, where in note entry they move the note just written; left and
    /// right move the selection to the item beside it, where there they move
    /// the cursor; Escape lets the selection go, where there it leaves the
    /// mode. `None` for a verb that is none of them.
    fn select_key(
        &mut self,
        verb: &str,
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let action = match verb {
            // `tuplet_5`: over the selection, or at the cursor
            verb if verb.starts_with("tuplet_") => {
                let count: u32 = verb.strip_prefix("tuplet_")?.parse().ok()?;
                json!({"action": "tuplet", "count": count})
            }
            "delete" => json!({"action": "delete"}),
            "step_up" => json!({"action": "move", "steps": 1}),
            "step_down" => json!({"action": "move", "steps": -1}),
            "octave_up" => json!({"action": "move", "steps": 7}),
            "octave_down" => json!({"action": "move", "steps": -7}),
            "deselect" => {
                self.select_by("", "");
                out.selected = Some(Vec::new());
                return Some((None, self.selected()));
            }
            "select_left" | "select_right" => {
                let forward = verb == "select_right";
                let to = {
                    let held = self.held();
                    let sheet = held.sheet()?;
                    // from the end of the selection the arrow points away from
                    let ids = verbs::in_time(sheet, &self.items());
                    let from = if forward { ids.last() } else { ids.first() };
                    from.and_then(|id| selection::beside(sheet, *id, forward))
                };
                let to = to?;
                self.selection = self.elements_of(&[to]);
                self.stretch = false;
                out.selected = Some(self.selection.clone());
                return Some((None, self.selected()));
            }
            _ => return None,
        };
        let reason = self.perform(&action, out);
        Some((reason, self.corrections()))
    }

    /// Every item id the model holds.
    fn known_items(&self) -> Vec<u64> {
        let held = self.held();
        held.sheet()
            .map(|sheet| {
                sheet
                    .staves
                    .iter()
                    .flat_map(|s| s.voices.iter())
                    .flat_map(|v| v.items.iter().map(|i| i.id()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// **The selection, shown**: the page told every element that is selected
    /// -- a press names one and the editor may have selected a measure or a
    /// range -- and the status line told what that is. The page is not
    /// engraved again: nothing was edited.
    fn selected(&self) -> Vec<Correction> {
        let Some(ids) = self.ids else {
            return Vec::new();
        };
        let mut out = vec![Correction {
            widget: i64::from(ids.page),
            props: json!({"selected": self.selection}),
        }];
        if let Some(status) = ids.status {
            out.push(Correction {
                widget: i64::from(status),
                props: json!({"text": self.describe()}),
            });
        }
        // the voice tool shows the selection's
        out.extend(
            tools::corrections(&self.tools, &self.input())
                .into_iter()
                .filter(|(widget, _)| self.tools.get("voice") == Some(widget))
                .map(|(widget, props)| Correction {
                    widget: i64::from(widget),
                    props,
                }),
        );
        out
    }

    /// **A tool reported**: the input state moves and the chrome says so, the
    /// layout switches, or a verb is applied to what is selected.
    fn tool(
        &mut self,
        name: &str,
        tag: &str,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let Some(tool) = tools::read(name, tag) else {
            return (None, Vec::new());
        };
        match tool {
            tools::Tool::Value(value) => return self.choose_value(value, out),
            tools::Tool::Dot(on) => return self.choose_dot(on, out),
            tools::Tool::Rest(on) => self.rest = on,
            tools::Tool::Accidental(alter) => {
                // with notes selected it is theirs, and nothing stays armed;
                // a rest has no pitch to take it, so it is the next note's
                if let (Some(alter), true) = (alter, self.notes_selected()) {
                    let reason =
                        self.perform(&json!({"action": "accidental", "alter": alter}), out);
                    self.accidental = None;
                    return (reason, self.corrections());
                }
                self.accidental = alter;
            }
            tools::Tool::Voice(to) => {
                let reason = self.perform(&json!({"action": "voice", "to": to}), out);
                return (reason, self.corrections());
            }
            tools::Tool::Layout(view) => {
                self.view = view;
                return (None, self.corrections());
            }
            tools::Tool::Entry(on) => {
                let refused = on.then(|| self.refusal()).flatten();
                self.set_entry(on);
                let mut out = self.cursor_shown();
                out.extend(self.chrome());
                return (refused, out);
            }
            tools::Tool::Act(action) => {
                let reason = self.perform(&action, out);
                return (reason, self.corrections());
            }
        }
        (None, self.chrome())
    }
}

impl Converse for ScoreEditor {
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
        ScoreEditor::unsaved(self)
    }

    fn ask_before(
        &mut self,
        leaving: Leaving,
        _out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        self.leaving = Some(leaving);
        self.open_form(dialogs::Form::Close)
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
        let values = [(crate::forms::SAYS.to_string(), asked.says())].into();
        (
            None,
            crate::forms::corrections(self.dialogs.open(form, values)),
        )
    }

    /// **The files a score editor reads, let go over the score**: each
    /// opened in a window of its own, this one left as it is.
    fn dropped(
        &mut self,
        widget: i64,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<Option<String>> {
        self.ids
            .filter(|ids| {
                i64::from(ids.page) == widget || ids.scroll.map(i64::from) == Some(widget)
            })
            .map(|_| {
                out.opens = crate::kinds::dropped_files(values);
                out.opens
                    .is_empty()
                    .then(|| "a score editor opens MEI, MusicXML and ABC".to_string())
            })
    }

    fn is_button(&self, widget: i64) -> bool {
        self.dialogs.is_button(widget)
    }

    fn history_list(&self) -> Option<i32> {
        self.palettes.get(crate::history_list::NAME).copied()
    }

    fn owns(&self, widget: i64, _tag: &str) -> bool {
        self.ids.map(|ids| i64::from(ids.page)) == Some(widget)
            || self.tool_of(widget).is_some()
            || self.dialogs.name(widget).is_some()
            || self.palette_entry(widget).is_some()
    }

    fn resync(&mut self, widget: i64) -> Vec<Correction> {
        self.resync_widget(widget)
    }

    fn route(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        self.gesture(widget, tag, values, out)
    }

    /// **A pick of the menu bar is the window's own verb**, and so is its
    /// save: the bar is the window's, so the pick arrives addressed to it
    /// rather than to a widget.
    /// The score's entries say the editor's own verbs, as JSON, and are
    /// read by its menu ([`super::menu`]).
    fn reads_menu_as_verbs(&self) -> bool {
        false
    }

    fn window_verb(
        &mut self,
        message: &conversation::Message,
        args: &[Value],
        out: &mut Outcome,
    ) -> bool {
        if message.addr != "/gui_event" || !message.is_window {
            return false;
        }
        if self.panel_verb(message, &message.tag, out) {
            return true;
        }
        match message.tag.as_str() {
            "menu" => self.pick(message, args, out),
            // the window's file, by its keys: the menu's verbs
            verb @ ("new_file" | "open_file" | "save_as" | "close_file") => {
                let verb = verb.to_string();
                self.answer_pick(message, &verb, None, out);
            }
            // the space bar and `L` are the window's own: what they ask of
            // the playback is the pass, with the loop switch the host sends
            "play" | "loop" => {
                out.turn = Kind::Route;
                let corrections = if message.tag == "play" {
                    out.play = Some(self.pass());
                    self.leave_to_play()
                } else {
                    let on = args.get(4).and_then(Value::as_i64).is_some_and(|v| v != 0);
                    self.set_looping(on, false, out)
                };
                out.answer = Some(conversation::answer(
                    message.seq,
                    out.version,
                    None,
                    corrections,
                ));
            }
            // **the transport's buttons**, every application's: play or
            // pause, and stop
            verb if crate::transport::asked(verb).is_some() => {
                out.turn = Kind::Route;
                let asked = crate::transport::asked(verb).unwrap_or(crate::transport::Asked::Stop);
                let corrections = self.transport(asked, out);
                out.answer = Some(conversation::answer(
                    message.seq,
                    out.version,
                    None,
                    corrections,
                ));
            }
            // Home and End: a page is on no axis the host could place them on
            "to_start" | "to_end" => {
                out.turn = Kind::Route;
                let corrections = if message.tag == "to_start" {
                    self.rewind(out)
                } else {
                    self.go_to_end(out)
                };
                out.answer = Some(conversation::answer(
                    message.seq,
                    out.version,
                    None,
                    corrections,
                ));
            }
            // the window's own save -- Ctrl+S -- is the menu's
            "save" => {
                let (reason, shown) = self.save(out);
                out.turn = Kind::Route;
                out.answer = Some(conversation::answer(
                    message.seq,
                    out.version,
                    reason,
                    shown.unwrap_or_default(),
                ));
            }
            // the keys of note entry, and `N` that enters it; then the keys
            // that act on the selection, which a key note entry has no use
            // for falls through to
            verb => {
                let Some((reason, corrections)) = self
                    .entry_key(verb, out)
                    .or_else(|| self.select_key(verb, out))
                else {
                    return false;
                };
                out.turn = Kind::Route;
                out.answer = Some(conversation::answer(
                    message.seq,
                    out.version,
                    reason,
                    corrections,
                ));
            }
        }
        true
    }
}

/// **A score editor from JSON**: `{"title", "w", "h", "value", "version",
/// "chrome", "asksToClose", "unsaved"}` over `score`. `chrome`, `false`, opens the
/// page alone ([`ScoreEditor::set_bare`]); left out, the window is the whole
/// application's. `asksToClose`, `true`, says the window is the score's
/// only holder ([`ScoreEditor::set_asks_to_close`]); no client says it.
/// `unsaved`, `true`, says what it opens with is in no file as it is.
pub fn new_json(score: Shared, request: &str) -> ScoreEditor {
    let opened: Opened = serde_json::from_str(request).unwrap_or_default();
    let empty = opened.empty;
    let mut editor = ScoreEditor::new(score, opened.version);
    editor.document = !empty;
    dressed(editor, opened)
}

/// **A score editor over a sequence, from the request a binding crosses
/// with**: [`new_json`]'s, and beside it `how` -- the transcription the
/// sequence is read by, any key of it left out keeping the sequence's own
/// reading, else its default -- and
/// `interp`, the reading. The score is loaded with the sequence read
/// ([`ScoreEditor::over`]).
///
/// # Errors
/// When `how` or `interp` does not read, or the sequence cannot be read into
/// a score.
pub fn over_json(
    score: Shared,
    sequence: crate::notes::Shared,
    request: &str,
) -> Result<ScoreEditor, String> {
    let said: Value = serde_json::from_str(request).unwrap_or_else(|_| json!({}));
    let opened: Opened = serde_json::from_value(said.clone()).unwrap_or_default();
    let how = said.get("how").cloned().unwrap_or(Value::Null);
    {
        // what does not read is refused before anything is opened
        let held = sequence.lock().unwrap_or_else(|e| e.into_inner());
        Transcription::over(&held, &how)?;
    }
    let interp = match said.get("interp").filter(|interp| !interp.is_null()) {
        Some(interp) => serde_json::from_value::<Interpretation>(interp.clone())
            .map_err(|e| format!("the interpretation could not be read: {e}"))?,
        None => clausters_notation::default_interpretation(),
    };
    let editor = ScoreEditor::over(score, sequence, how, interp, opened.version)?;
    Ok(dressed(editor, opened))
}

/// An editor given what it was opened with.
fn dressed(mut editor: ScoreEditor, opened: Opened) -> ScoreEditor {
    editor.title = opened.title;
    editor.size = (opened.w, opened.h);
    editor.bare = !opened.chrome;
    editor.asks = opened.asks_to_close;
    editor.editable = opened.editable;
    if let Some(value) = opened.value.filter(Ratio::is_positive) {
        editor.value = value;
    }
    if opened.unsaved {
        // no document is written as nothing, so the score differs from it
        editor.set_saved(String::new());
    }
    editor
}

/// **The score editor's panels**: its palettes, each by its name. Whether
/// one is shown is told to the window as its panel's `shown` and to the
/// View menu, which composes nothing again.
impl crate::panels::Panels for ScoreEditor {
    type Out = Outcome;

    fn panels(&self) -> Vec<(&'static str, bool)> {
        if self.palettes.is_empty() {
            return Vec::new();
        }
        palettes::titled()
            .into_iter()
            .map(|(name, _)| name)
            .chain([crate::history_list::PANEL])
            .map(|name| (name, !self.palettes_hidden.contains(name)))
            .collect()
    }

    fn show_panel(
        &mut self,
        name: &str,
        shown: bool,
        _out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if shown {
            self.palettes_hidden.remove(name);
        } else {
            self.palettes_hidden.insert(name.to_string());
        }
        let mut corrections: Vec<Correction> = self
            .palettes
            .get(&crate::panels::names(&[name])[0])
            .map(|id| Correction {
                widget: i64::from(*id),
                props: json!({"shown": shown}),
            })
            .into_iter()
            .collect();
        corrections.extend(self.chrome());
        (None, corrections)
    }
}

/// **One verb of the editor's own door**, over JSON:
///
/// - `window` -- `widget` (the page), `scroll`, `status`, `tools` (the id of
///   each tool of the toolbar, by its name; left out, the window has none):
///   the GuiDef.
/// - `tools` -- `{"tools"}`: the names of the toolbar's tools, in order, for a
///   caller to number.
/// - `dialogs` -- `{"dialogs"}`: the names of the dialogs' widgets, for a
///   caller to number and hand to `window` the same way (`dialogs`: the id
///   of each by name; without all of them the window has no dialogs).
/// - `palettes` -- `{"palettes"}`: the names of the palettes' entries, for a
///   caller to number and hand to `window` as `palettes`; left out, the
///   window has none.
/// - `props` -- `widget`: what it is corrected with (`{}` for another widget).
/// - `sync` -- `window` (the id it is open in, or `null`), `title`, `w`, `h`,
///   `path` (the file the score is saved to, or `null` for none),
///   `value` (the written value a note is entered with, `[n, d]`), `entry`
///   (whether a press on empty staff writes a note), `dotted`, `rest`
///   (whether that press writes a rest), `accidental` (the one armed for the
///   next note, in semitones, or `null`), `layout` (`"page"` or
///   `"continuous"`, how the window looks at the score): `{}`.
/// - `select` -- `items`: what to select, as `selected` answers it -- the
///   model's item ids, and the page's element id of what is no item (a
///   slur, a dynamic). `{}`.
/// - `selected` -- `{"elements", "items"}`: what is selected, as the page and
///   the model name it.
/// - `value` -- `{"value"}`: the written value a note is entered with, `[n, d]`.
/// - `entry` -- `{"entry"}`: whether a press on empty staff writes a note.
/// - `input` -- `{"value", "dotted", "rest", "accidental"}`: what the next
///   item written takes.
/// - `layout` -- `{"layout"}`: how the window looks at the score.
/// - `midi_output` -- `{"midi_output"}`: the MIDI output its notes go out of.
/// - `page` -- `{"page", "paper", "landscape", "papers"}`: the page setup,
///   the name of its paper when it is a known one, which way up it is, and the
///   papers there are.
/// - `mei` -- `{"mei"}`: the score as MEI.
/// - `saved` -- the score as it stands is what its file holds: what a holder
///   says once it has written the file a save named. `{}`.
/// - `unsaved` -- `{"unsaved"}`: whether the score has changes its file does
///   not hold, which the File menu's Close asks about before it closes.
/// - `follow` -- `{"followed"}`: over a sequence, the page read again where
///   the sequence is no longer the one it agreed with -- which every verb
///   here does first, so this one is for a caller with nothing else to ask.
/// - `render` -- `{"sequence"}`: the score as the sequence it plays as, on the
///   engraver's time, or `{"error"}`.
///
/// A verb that edits (`act`) is the context's, since it leaves an entry. An
/// unknown verb answers `{}`.
pub fn call_json(editor: &mut ScoreEditor, request: &str) -> String {
    let Ok(request) = serde_json::from_str::<Value>(request) else {
        return "{}".into();
    };
    let id = |key: &str| request.get(key).and_then(Value::as_i64).map(|i| i as i32);
    // Over a sequence, the page is the sequence's reading whatever is asked
    // of it: another editor or a script may have changed it since.
    let was = editor.over.as_ref().map(|over| over.seen.clone());
    editor.follow();
    match request
        .get("verb")
        .and_then(Value::as_str)
        .unwrap_or_default()
    {
        "follow" => {
            let now = editor.over.as_ref().map(|over| &over.seen);
            json!({ "followed": was.as_ref() != now }).to_string()
        }
        "window" => {
            // what the caller numbered, by the names the crate gave: a name
            // that is none of them numbers nothing
            let named = |key: &str| -> BTreeMap<String, i32> {
                request
                    .get(key)
                    .and_then(Value::as_object)
                    .map(|map| {
                        map.iter()
                            .filter_map(|(name, id)| Some((name.clone(), id.as_i64()? as i32)))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let mut chrome = Chrome {
                tools: named("tools"),
                dialogs: named("dialogs"),
                palettes: named("palettes"),
            };
            chrome
                .tools
                .retain(|name, _| tools::TOOLS.contains(&name.as_str()));
            let entries = palettes::numbered();
            chrome.palettes.retain(|name, _| entries.contains(name));
            editor
                .window(
                    Ids {
                        page: id("widget").unwrap_or(0),
                        scroll: id("scroll"),
                        status: id("status"),
                    },
                    chrome,
                )
                .to_string()
        }
        // a bare editor names no chrome, so a caller numbers none
        "tools" | "dialogs" | "palettes" if editor.bare => {
            let verb = request["verb"].as_str().unwrap_or_default();
            json!({verb: []}).to_string()
        }
        "tools" => json!({"tools": tools::TOOLS}).to_string(),
        "dialogs" => json!({"dialogs": dialogs::names()}).to_string(),
        "palettes" => json!({"palettes": palettes::numbered()}).to_string(),
        crate::panels::READ => crate::panels::read(editor).to_string(),
        "chrome" => json!({"chrome": !editor.bare}).to_string(),
        "props" => {
            let widget = id("widget").unwrap_or(0);
            match editor
                .resync_widget(i64::from(widget))
                .into_iter()
                .find(|c| c.widget == i64::from(widget))
            {
                Some(c) => c.props.to_string(),
                None => "{}".into(),
            }
        }
        "sync" => {
            if let Some(window) = request.get("window") {
                editor.window = window.as_i64().map(|w| w as i32);
            }
            if let Some(title) = request.get("title").and_then(Value::as_str) {
                editor.title = title.into();
            }
            if let (Some(w), Some(h)) = (
                request.get("w").and_then(Value::as_i64),
                request.get("h").and_then(Value::as_i64),
            ) {
                editor.size = (w, h);
            }
            if let Some(entry) = request.get("entry").and_then(Value::as_bool) {
                editor.set_entry(entry);
            }
            if let Some(asks) = request.get("asks").and_then(Value::as_bool) {
                editor.asks = asks;
            }
            // `null` is a score with no file; left out, the path stays
            if let Some(path) = request.get("path") {
                editor.path = path.as_str().filter(|p| !p.is_empty()).map(str::to_string);
                editor.disk =
                    crate::on_disk::taken(editor.disk.take(), editor.path.as_deref(), |b| {
                        crate::file::FileWindow::more_in(&*editor, b)
                    });
            }
            if let Some(dotted) = request.get("dotted").and_then(Value::as_bool) {
                editor.dotted = dotted;
            }
            if let Some(rest) = request.get("rest").and_then(Value::as_bool) {
                editor.rest = rest;
            }
            if let Some(output) = request.get("midi_output") {
                let named = output.as_str().filter(|name| !name.is_empty());
                editor.midi_output = named.map(str::to_string);
            }
            // `null` lets the armed accidental go; left out, it stays
            if let Some(accidental) = request.get("accidental") {
                editor.accidental = accidental
                    .as_i64()
                    .map(|alter| alter as i32)
                    .filter(|alter| (-2..=2).contains(alter));
            }
            if let Some(view) = request
                .get("layout")
                .and_then(Value::as_str)
                .and_then(View::parse)
            {
                editor.view = view;
            }
            if let Some(value) = request
                .get("value")
                .and_then(|v| serde_json::from_value::<Ratio>(v.clone()).ok())
                .filter(Ratio::is_positive)
            {
                editor.value = value;
            }
            "{}".into()
        }
        "select" => {
            // **what `selected` answers is what is selected**: an item is
            // the page's elements drawn from it, and what is no item (a
            // slur, a dynamic) is named by its element id
            let named = request.get("items").and_then(Value::as_array);
            let mut selection = Vec::new();
            for named in named.into_iter().flatten() {
                match named {
                    Value::String(element) => selection.push(element.clone()),
                    item => selection.extend(editor.elements_of(&[item.as_u64().unwrap_or(0)])),
                }
            }
            editor.selection = selection;
            "{}".into()
        }
        "selected" => json!({
            "elements": editor.selection,
            "items": editor.items(),
        })
        .to_string(),
        "value" => json!({"value": editor.value}).to_string(),
        "entry" => json!({"entry": editor.entry}).to_string(),
        "input" => json!({
            "value": editor.value,
            "dotted": editor.dotted,
            "rest": editor.rest,
            "accidental": editor.accidental,
        })
        .to_string(),
        "layout" => json!({"layout": editor.view.word()}).to_string(),
        "midi_output" => json!({"midi_output": editor.midi_output}).to_string(),
        "page" => {
            let setup = editor.setup();
            json!({
                "page": setup,
                "paper": setup.paper(),
                "landscape": setup.landscape(),
                "papers": PAPERS.iter().map(|p| p.name).collect::<Vec<_>>(),
            })
            .to_string()
        }
        "mei" => json!({"mei": editor.held().mei()}).to_string(),
        "saved" => {
            editor.mark_saved();
            "{}".into()
        }
        "unsaved" => json!({"unsaved": editor.unsaved()}).to_string(),
        "file" => json!({
            "empty": !editor.document,
            "path": editor.path,
            "dirty": editor.unsaved(),
        })
        .to_string(),
        "render" => match editor.rendered() {
            Ok(sequence) => json!({"sequence": sequence}).to_string(),
            Err(why) => json!({"error": why}).to_string(),
        },
        _ => "{}".into(),
    }
}

mod forms;
pub mod preferences;
crate::file::outcome!(Outcome);
crate::file::application!(ScoreEditor);

impl crate::file::FileWindow for ScoreEditor {
    fn binding(&self) -> i64 {
        self.binding
    }

    fn file_path(&self) -> Option<String> {
        self.path.clone()
    }

    fn written_as(&self) -> &'static [crate::forms::FileType] {
        &[crate::kinds::MEI]
    }

    fn has_document(&self) -> bool {
        self.document
    }

    fn no_file(&self) -> Option<&'static str> {
        self.over.is_some().then_some(OVER_NO_FILE)
    }

    /// The revision a store wrote is what the file holds, and the file is
    /// the score's from now on.
    fn confirm_saved(&mut self, saved: &crate::file::Saved) {
        self.path = Some(saved.path.clone());
        self.set_saved(String::from_utf8_lossy(&saved.revision).into_owned());
    }

    fn disk(&self) -> Option<&crate::on_disk::OnDisk> {
        self.disk.as_ref()
    }

    fn disk_mut(&mut self) -> &mut Option<crate::on_disk::OnDisk> {
        &mut self.disk
    }

    /// **What an MEI file of another program holds that the score is not
    /// written with**: the elements fewer of which come back from the model
    /// ([`clausters_notation::dropped`]).
    fn more_in(&self, bytes: &[u8]) -> Option<String> {
        let original = std::str::from_utf8(bytes).ok()?;
        // one of another format is never written over
        if !clausters_notation::is_mei(original) {
            return None;
        }
        let (written, _) = self.read_document(original).ok()?;
        let dropped = clausters_notation::dropped(original, &written);
        (!dropped.is_empty()).then(|| {
            let names: Vec<String> = dropped.iter().map(|n| format!("<{n}>")).collect();
            format!("what its {} elements say", names.join(", "))
        })
    }

    fn ask_over(&mut self, says: String) -> (Option<String>, Vec<Correction>) {
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some(crate::on_disk::refused(&says)), Vec::new());
        }
        let values = [(crate::forms::SAYS.to_string(), says)].into();
        (
            None,
            crate::forms::corrections(self.dialogs.open(dialogs::Form::Over, values)),
        )
    }

    fn replace_document(&mut self, contents: &[u8], path: Option<String>) -> Option<Value> {
        let left = self.left();
        self.held().load(&String::from_utf8_lossy(contents));
        self.document = true;
        self.path = path;
        self.start_over();
        left
    }

    fn let_go(&mut self) -> Option<Value> {
        let left = self.left();
        // what it holds now is a blank nobody sees
        if let Ok(blank) = sheet_to_mei(&Sheet::default()) {
            self.held().load(&blank);
        }
        self.document = false;
        self.path = None;
        self.start_over();
        left
    }

    /// The score as MEI, which is what the window compares itself with too.
    fn write_file(&self, _path: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
        let mei = self.held().mei().into_bytes();
        Ok((mei.clone(), mei))
    }

    fn read_file(&self, bytes: &[u8]) -> Result<crate::file::Read, String> {
        let data = std::str::from_utf8(bytes).map_err(|_| "the file is no score")?;
        let (mei, unread) = self.read_document(data)?;
        Ok(crate::file::Read {
            contents: mei.into_bytes(),
            unread,
        })
    }

    fn blank(&self) -> Result<Vec<u8>, String> {
        self.blank_document().map(String::into_bytes)
    }

    fn leaving(&mut self) -> &mut Option<Leaving> {
        &mut self.leaving
    }

    fn ask_where(&mut self) -> (Option<String>, Vec<Correction>) {
        self.open_form(dialogs::Form::File(dialogs::File::SaveAs))
    }
}

#[cfg(test)]
mod tests;
