//! **The multitrack editor's turns**: what one message from the host is, what
//! it does to the multitrack, and what the host is answered with.
//!
//! A host reports what a hand did and waits to be told what happened. The
//! editor reads the message ([`Conversation`]), reads the gesture in the
//! multitrack's vocabulary (the projection's intake), applies each edit with the
//! inverse read before it lands ([`domain::edit`]), keeps where the reader put
//! the position cursor, and answers -- an acknowledgement, the corrections a
//! refused or overtaken gesture needs, the reason when one is owed.
//!
//! # What it hands back rather than does
//!
//! The undo order is **not** here: each turn answers the entry to record
//! ([`Record`]) to the editing context the multitrack sits in, and a step of
//! that history comes back as payloads to [`MultitrackEditor::apply`]. The
//! version the host names back is the same history's counter, so it comes in
//! with every turn and goes out moved.
//!
//! What a running system does is handed back too: a source an edit minted is
//! made where the samples are, and a placed cursor cues a transport.
//! [`Outcome`] names each, and the caller carries them out.
//!
//! **A box of samples is not entered to be edited.** The multitrack edits
//! non-destructively -- where things are, never the samples they read -- so
//! nothing here opens an editor over a take: an audio editor is another
//! application, with a history of its own. **A box of notes is the one
//! exception**: a double click on one asks for the roll over the sequence it
//! reads ([`Outcome::open`]), since the roll and the box edit the same notes
//! and the edit is one history.
//!
//! # Where each part is
//!
//! Here, what a turn comes to ([`Outcome`]), the editor's state and which
//! widget's message is whose. Each subject is a module of its own: how an
//! edit lands and what the window is corrected with (`landing`), which
//! verb or edit a gesture is (`gestures`), the multitrack held and its
//! identity (`document`), the sources its regions read (`sources`), the
//! window's files and their forms (`files`), what is selected
//! (`selection`), the cursor and the transport row (`transport`), what
//! the window draws (`picture`) and the calls over JSON (`door`); and a
//! module for each panel and each family of verbs.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::view::NOT_AN_EDIT;
use clausters_core::timing::tempoclock::samples_to_secs;
use clausters_document::multitrack::edit::{MULTITRACK, MultitrackIntent};
use clausters_document::multitrack::reach::Reach;
use clausters_document::multitrack::{Fade, Multitrack};
use clausters_document::{Opaque, Second, SourceId, domain};
use clausters_editing::conversation::{self, Answer, Conversation, Correction};
use clausters_editing::multitrack::{self as projection, Look};

use super::{Meter, Transport, TransportIds, Window, dialogs};
use crate::turn::{self, Converse, number};

pub use crate::turn::{Event, Kind, Leg, Record};

/// A roll a turn asked for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RollAsked {
    /// The source, a sequence the multitrack holds.
    pub source: u64,
    /// The region of the box it was asked over, which the roll keeps to;
    /// none for a source opened from the list.
    pub region: Option<String>,
}

/// **What one turn came to.**
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// What kind of turn the message was.
    pub turn: Kind,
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
    /// The entry to record, when the turn edited something recordable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record: Option<Record>,
    /// Whether the multitrack changed.
    pub changed: bool,
    /// The version after the turn.
    pub version: i64,
    /// **What its edit reached** of what is made from the multitrack, so its
    /// holder makes again no more than that. The holder's, never a client's.
    #[serde(skip)]
    pub reach: Reach,
    /// The sources an edit minted, in the order the edits named them.
    pub minted: Vec<Value>,
    /// Where the position cursor was placed, in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locate: Option<f64>,
    /// **A gesture on a parameter a curve drives**: the parameter,
    /// the value it holds, or `None` as it lets go, and whether it is a
    /// switch's click, latched (`MultitrackEditor::hold`). The engine's,
    /// never a client's; boxed, since an outcome rides every turn and a
    /// hold is rare.
    #[serde(skip)]
    pub hold: Option<Box<Held>>,
    /// **The plugin's own editor asked for**: the effect, by its chain and
    /// its id there, whose node the holder opens an editor over. The
    /// engine's, never a client's.
    #[serde(skip)]
    pub plugin_editor: Option<(clausters_document::multitrack::ChainOwner, u64)>,
    /// **An effect's settings to keep by name**, in the data folder. The
    /// holder's, never a client's.
    #[serde(skip)]
    pub preset: Option<Box<clausters_document::multitrack::presets::Preset>>,
    /// **The states the edit gave plugins and the ones it took away**, which
    /// the node that plays each one is put in. The engine's, never a
    /// client's.
    #[serde(skip)]
    pub states_given: Vec<Value>,
    /// **The entry continues the one before it**: a gesture on a parameter has
    /// not ended, so its values are one entry ([`crate::parameters::Gestures`]).
    #[serde(skip)]
    pub continuing: bool,
    /// The selection a sweep left, in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<Value>,
    /// **The selection was redrawn**: a loop in progress repeats over it --
    /// or over everything, with none -- and the head goes into it when the
    /// sweep is let go (`true`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow: Option<bool>,
    /// What the transport is asked to do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transport: Option<TransportVerb>,
    /// **A track was armed, or its input monitored another way**, so the
    /// device's inputs are wanted.
    #[serde(skip)]
    pub inputs: bool,
    /// Where the position cursor now is, in seconds, when the turn moved it by a
    /// verb of its own rather than by a hand on the ruler (which is `locate`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<f64>,
    /// **The source whose roll a double click asked for**: a box over a bound
    /// sequence, which the caller opens a notes editor over, in this editor's
    /// context. The one box the multitrack opens: it edits no take.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<Box<RollAsked>>,
    /// **Save before closing**: the close form's Save. The holder writes
    /// the multitrack where it saves it, and closes the window once it is
    /// written -- a save that fails keeps the window.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub save: bool,
    /// **Save under this path**: the Save as form's `OK`. The holder writes
    /// the multitrack there, and saves there from then on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_as: Option<String>,
    /// Captured multitrack and destination after storage confirmation.
    #[serde(skip)]
    pub saved: Option<Box<super::operations::Saved>>,
    /// **A render whose files are written**, for what it leaves on the
    /// multitrack to land.
    #[serde(skip)]
    pub rendered: Option<Box<super::rendering::Rendering>>,
    /// **The multitrack the window let go of** in this turn, whose holder is
    /// handed what the window left it as.
    #[serde(skip)]
    pub released: Option<Box<Released>>,
    /// **Whether to close the window** ([`crate::closing`]): a close asked of
    /// it, with nothing to lose or nothing to ask in.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub close: bool,
    /// **The window's multitrack to change** (File > New, Open, Close file),
    /// with nothing to lose or once the close form was answered. With
    /// [`save`](Self::save) the change waits for the multitrack to be written.
    #[serde(skip)]
    pub file: Option<FileChange>,
    /// **Files to import**, as the window's forms asked: the holder
    /// prepares them and places them ([`super::import`]).
    #[serde(skip)]
    pub import: Option<super::import::Request>,
    /// **A render to carry out**, as a chain of processes edited, a header's
    /// freeze or the render's form asked: the holder renders it and lands
    /// what it leaves ([`super::rendering`]).
    #[serde(skip)]
    pub render: Option<Box<super::rendering::Asked>>,
    /// **An import whose files are the window's now**, for its holder to
    /// place in one entry of the history.
    #[serde(skip)]
    pub imported: Option<Box<super::import::Importing>>,
    /// **Sources to place on the tracks**: the list's rows let go over
    /// them, for the holder to place in one entry of the history.
    #[serde(skip)]
    pub place: Option<Box<Placing>>,
    /// **A source whose file was missing, found**, for the holder to read it
    /// from where it is.
    #[serde(skip)]
    pub find: Option<Box<Finding>>,
    /// **A source to measure**, its statistics for the inspector: the
    /// holder runs the measure.
    #[serde(skip)]
    pub analyze: Option<SourceId>,
    /// The statistics a measure the holder ran gave, for its client.
    #[serde(skip)]
    pub analyzed: Option<Box<Value>>,
    /// **A file to open in the audio editor**: a source the list was
    /// double-clicked on.
    #[serde(skip)]
    pub edit_file: Option<String>,
    /// **Whether the window is drawn again**: the list shown or hidden.
    #[serde(skip)]
    pub restructure: bool,
    /// **A copy to publish**: the clipboard document a copy or a cut of
    /// boxes made, the regions whole, for the holder to put on the
    /// clipboard.
    #[serde(skip)]
    pub clipboard: Option<String>,
    /// **The catalog the effects' panel browses is wanted**: the holder
    /// reads its engine's def store into it ([`MultitrackEditor::set_catalog`]).
    #[serde(skip)]
    pub catalog: bool,
}

pub use crate::closing::{FileChange, Leaving};

mod document;
pub mod preferences;
pub use document::Released;
use document::{DirtyKey, DocumentState};
mod door;
pub use door::{call_json, call_value, new_json};
mod files;
mod gestures;
use crate::turn::verb_args;
mod landing;
pub use landing::Applied;
use landing::{Drawn, minted, to_payloads};
pub(crate) use landing::{Kept, Walked};
mod picture;
mod selection;
mod sources;
pub use sources::Sequences;
mod transport;
pub use transport::TransportVerb;

mod policy;
mod region_verbs;
pub use region_verbs::{Args as RegionArgs, MEASURING_VERBS, VERBS as REGION_VERBS};
mod regions_panel;
pub use regions_panel::{INSPECTOR_PANEL, names as inspector_panel_names};
mod effects_panel;
pub use effects_panel::{
    BYPASS_EFFECTS, EFFECTS_PANEL, EFFECTS_VERBS, SHOW_EFFECTS, SIDECHAIN_VERB, effects_names,
};
mod mixer_panel;
pub use mixer_panel::{LINKS_PANEL, MIXER_PANEL, MIXER_VERBS, ROUTING_PANEL, mixer_names};
mod crossfade_panel;
mod cursor;
pub use crossfade_panel::{CROSSFADE_PANEL, crossfade_names};
mod links_panel;
pub use links_panel::LINK_VERBS;
mod comment;
mod renders;
mod source_verbs;
mod sources_panel;
mod sums;
mod tracks_panel;
pub use renders::RENDER_VERBS;
use source_verbs::REMOVE_SOURCES_VERB;
pub use source_verbs::{Finding, SOURCE_VERBS};
pub use sums::FolderView;
mod arrange_panel;
mod automation_writing;
mod parameters;
pub use arrange_panel::{ARRANGE_PANEL, arrange_names};
pub use parameters::{Held, PLUGIN_MOVED, PluginMoved};
pub(crate) mod recording;
mod tempo;
mod timeline_verbs;
pub use automation_writing::ARM_CURVE;
pub use sources_panel::{
    ANALYZE_VERB, LIST_NAME, Placing, SOURCES_PANEL, names as sources_panel_names,
};
pub use timeline_verbs::{SHOW_LANES_VERB, TIMELINE_VERBS};
pub use tracks_panel::{TRACKS_PANEL, tracks_panel_names};

turn::turned!(Outcome);

impl Converse for MultitrackEditor {
    type Outcome = Outcome;

    fn conversation(&mut self) -> &mut Conversation {
        &mut self.conversation
    }

    fn window_id(&self) -> Option<i32> {
        self.window
    }

    fn closed(&mut self) {
        self.set_window(None);
    }

    fn is_button(&self, widget: i64) -> bool {
        self.dialogs.is_button(widget)
    }

    fn history_list(&self) -> Option<i32> {
        self.dialogs.ids.get(crate::history_list::NAME).copied()
    }

    fn owns(&self, widget: i64, tag: &str) -> bool {
        i32::try_from(widget).is_ok_and(|w| self.answers(w, tag))
            || self.close_form.is_some_and(|ids| ids.contains(widget))
            || self.dialogs.name(widget).is_some()
            || self.named(widget).is_some()
            || self.tempo_widget(widget).is_some()
    }

    fn asks_to_close(&self) -> bool {
        self.asks
    }

    fn has_close_form(&self) -> bool {
        self.close_form.is_some()
    }

    fn asking(&self) -> bool {
        self.dialogs.up().is_some() || self.leaving.is_some()
    }

    fn on_disk(&mut self) -> Vec<&mut crate::on_disk::OnDisk> {
        self.file_mut().disk.iter_mut().collect()
    }

    fn unsaved(&self) -> bool {
        self.unsaved && self.has_document()
    }

    fn ask_before(
        &mut self,
        leaving: Leaving,
        _out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        self.ask_with_form(leaving)
    }

    fn change_now(&mut self, change: FileChange, out: &mut Outcome) {
        out.file = Some(change);
    }

    fn ask_changed(&mut self, path: &str, _out: &mut Outcome) -> (Option<String>, Vec<Correction>) {
        let says = crate::on_disk::differs(path);
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some(says), Vec::new());
        }
        let values = [(crate::forms::SAYS.to_string(), says)].into();
        let shown = self.dialogs.open(dialogs::Form::Changed, values);
        (None, crate::forms::corrections(shown))
    }

    fn resync(&mut self, widget: i64) -> Vec<Correction> {
        MultitrackEditor::resync(self, widget)
    }

    /// **A carry let go over the tracks**, placed or imported there, or
    /// **sound files over the list of sources**, imported into the sources
    /// only.
    fn dropped(
        &mut self,
        widget: i64,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<Option<String>> {
        if self.widget.map(i64::from) == Some(widget) {
            return Some(self.dropped_on_tracks(values, out));
        }
        (self.dialogs.name(widget) == Some(sources_panel::LIST_NAME))
            .then(|| self.dropped_on_list(values, out))
    }

    /// Kept in the file's view, written when it is saved.
    fn kept(&mut self, state: Map<String, Value>) {
        self.file_mut().kept = state;
    }

    /// **The window's File > New, Open and Close file**: its multitrack
    /// changes, asking first when that loses work. They name no data a
    /// gesture was made against, so they are never stale: a menu picked
    /// after a script's edit is not refused as overtaken.
    fn window_verb(
        &mut self,
        message: &conversation::Message,
        args: &[Value],
        out: &mut Outcome,
    ) -> bool {
        // **a multitrack of Open Recent** is opened as the Open form's is
        if message.addr == "/gui_event"
            && message.is_window
            && let Some(path) = crate::chrome::recent_pick(args)
        {
            out.turn = Kind::Route;
            let (reason, corrections) = self.open_chosen(&[path], out);
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                reason,
                corrections,
            ));
            return true;
        }
        // **The list of the sources and its inspector, and a carry let go
        // over the tracks**: they name no data a gesture was made against,
        // so they are never stale either
        // **And a parameter**, whose values are each what it is now
        if message.addr == "/gui_event" && message.owns && !message.is_window {
            let values = args.get(4..).unwrap_or_default();
            let parameter = i32::try_from(message.widget)
                .ok()
                .and_then(|id| Some((id, self.named(message.widget)?)))
                .filter(|_| self.has_document());
            let answered = match parameter
                .map(|(id, named)| self.parameter_event(id, &named, &message.tag, values, out))
                .or_else(|| self.mixer_event(message.widget, &message.tag, values, out))
                .or_else(|| self.tracks_event(message.widget, &message.tag, values, out))
                .or_else(|| self.comment_event(message.widget, &message.tag, values, out))
                .or_else(|| self.effects_event(message.widget, &message.tag, values, out))
                .or_else(|| self.arrange_event(message.widget, &message.tag, values, out))
                .or_else(|| self.tempo_event(message.widget, &message.tag, values, out))
            {
                Some(answered) => Some(answered),
                None => match self.inspector_event(message.widget, &message.tag, values) {
                    Some(answered) => Some(answered),
                    None => self.sources_event(message.widget, &message.tag, values, out),
                },
            };
            if let Some((reason, corrections)) = answered {
                out.turn = Kind::Route;
                out.answer = Some(conversation::answer(
                    message.seq,
                    out.version,
                    reason,
                    corrections,
                ));
                return true;
            }
        }
        if message.addr == "/gui_event"
            && message.is_window
            && let Some((reason, corrections)) = crate::panels::turn(self, &message.tag, out)
        {
            out.turn = Kind::Route;
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                reason,
                corrections,
            ));
            return true;
        }
        if message.addr == "/gui_event" && message.is_window && message.tag == ANALYZE_VERB {
            out.turn = Kind::Route;
            let (reason, corrections) = if !self.has_document() {
                (Some("no file is open".into()), Vec::new())
            } else {
                self.analyze_chosen(out)
            };
            out.answer = Some(conversation::answer(
                message.seq,
                out.version,
                reason,
                corrections,
            ));
            return true;
        }
        if message.addr != "/gui_event"
            || !message.is_window
            || !matches!(
                message.tag.as_str(),
                NEW_FILE_VERB | OPEN_FILE_VERB | CLOSE_FILE_VERB
            )
        {
            return false;
        }
        out.turn = Kind::Route;
        let (reason, corrections) = match message.tag.as_str() {
            NEW_FILE_VERB => crate::closing::change_file(self, FileChange::New, out),
            OPEN_FILE_VERB => self.open_file_form(),
            _ if !self.has_document() => (Some("no file is open".into()), Vec::new()),
            _ => crate::closing::change_file(self, FileChange::Close, out),
        };
        out.answer = Some(conversation::answer(
            message.seq,
            out.version,
            reason,
            corrections,
        ));
        true
    }

    fn route(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        // **The close form's answer**: Save writes and then does what the
        // form was up for (closes the window, changes its multitrack), Don't
        // save does it now, Cancel keeps the window as it is -- and the form
        // goes down
        if let Some(ids) = self.close_form.filter(|ids| ids.contains(widget)) {
            use crate::closing::Choice;
            let Some(choice) = ids.read(widget, tag) else {
                return (None, Vec::new());
            };
            let leaving = self.leaving.take().unwrap_or(Leaving::Window);
            // a Save over a file that would lose something asks that first,
            // and what the close was up for waits for its answer
            if choice == Choice::Save
                && let Some(why) = self.stake()
            {
                self.leaving = Some(leaving);
                let mut shown = crate::closing::shown(&ids, false);
                let (reason, asked) = self.ask_over(why);
                shown.extend(asked);
                return (reason, shown);
            }
            if choice != Choice::Cancel {
                out.save = choice == Choice::Save;
                match leaving {
                    Leaving::Window => out.close = true,
                    Leaving::File(change) => out.file = Some(change),
                }
            }
            return (None, crate::closing::shown(&ids, false));
        }
        // a panel's close mark, recorded as its verb would be
        if let Some(name) = crate::panels::named(&self.dialogs.ids, widget).map(str::to_string) {
            return crate::panels::reported(self, &name, tag, values, out);
        }
        if let Some(done) = self.crossfade_event(widget, tag, values, out) {
            return done;
        }
        if let Some(name) = self.dialogs.name(widget).map(str::to_string) {
            return self.form_event(&name, tag, values, out);
        }
        self.gesture(widget, tag, values, out)
    }
}

/// Every panel of the multitrack's window, by name.
pub const PANELS: &[&str] = &[
    TRACKS_PANEL,
    SOURCES_PANEL,
    INSPECTOR_PANEL,
    EFFECTS_PANEL,
    ARRANGE_PANEL,
    crate::ruler::list::PANEL,
    crate::tempo_panel::PANEL,
    crate::history_list::PANEL,
    CROSSFADE_PANEL,
    MIXER_PANEL,
    ROUTING_PANEL,
    LINKS_PANEL,
];

/// **The multitrack editor**: a multitrack, the window it is drawn in, and one
/// view's end of the conversation with the host.
#[derive(Clone, Debug)]
pub struct MultitrackEditor {
    rate: f64,
    doc: DocumentState,
    next_document: i64,
    /// The default fade a new multitrack starts with, `None` for none
    /// ([`Self::set_new_fade`]).
    new_fade: Option<Fade>,
    document_open: bool,
    displayed_document: Option<i64>,
    binding_generation: u64,
    /// **The checkpoint's generation**: moved by each [`set_checkpoint`],
    /// for [`unsaved_at`] to tell a new checkpoint from the one it read.
    ///
    /// [`set_checkpoint`]: Self::set_checkpoint
    /// [`unsaved_at`]: Self::unsaved_at
    checkpoint: u64,
    /// What [`unsaved_at`](Self::unsaved_at) last answered, and what it
    /// read it at.
    dirty: std::cell::Cell<Option<(DirtyKey, bool)>>,
    meters: Vec<Meter>,
    /// **The bus each sounding curve is heard on**, by the document's id
    /// for the curve ([`parameters`]).
    curve_buses: HashMap<u64, i32>,
    /// What each sounding effect says of its gain, by its chain
    /// ([`effects_panel`]).
    effect_readings: Vec<(
        clausters_document::multitrack::ChainOwner,
        clausters_editing::playback::EffectReading,
    )>,
    /// The bus the master's loudness is read from, as last told: the first
    /// of its readings, the others after it.
    loudness: Option<i32>,
    link: Option<i64>,
    transport: Transport,
    title: String,
    size: (i64, i64),
    /// **The position cursor**: always somewhere, the start of the timeline
    /// when a multitrack opens, as in any multitrack editor.
    cursor: cursor::Cursor,
    /// The time range a sweep left, `[start, end)` in seconds, while there is
    /// one: what the space bar plays.
    range: Option<(f64, f64)>,
    /// **The policies the window passes to every verb**
    /// ([`clausters_document::multitrack::area::Policies`]): the window's
    /// own, like its grid. Its overlap is `None`, the multitrack's default
    /// (a crossfade or layers, which the document saves), or a replace.
    policies: clausters_document::multitrack::area::Policies,
    window: Option<i32>,
    widget: Option<i32>,
    ruler: Option<i32>,
    conversation: Conversation,
    /// What the host was last told the rows, the boxes and the curves are
    /// called.
    told: Option<[HashSet<String>; 3]>,
    /// The transport row's ids, once they are known: numbered here, or learned
    /// by name after the window opened.
    controls: Option<TransportIds>,
    /// **The loop switch**, as the host last said it: the host keeps it, and the
    /// window's menu entry reads it here.
    looping: bool,
    /// **The close form's widgets**, when the holder numbered them
    /// ([`crate::closing`]); and whether it is up.
    close_form: Option<crate::closing::Ids>,
    /// Whether the window is the work's one holder, so a close with
    /// something unsaved asks first -- a standalone host's, never a client's.
    asks: bool,
    /// What the close form is up for, while it is.
    leaving: Option<Leaving>,
    /// Whether the holder's work has changes its file does not hold, as the
    /// holder last said: the multitrack is the holder's, not this editor's.
    unsaved: bool,
    /// **Whether the window saves its multitrack** ([`Window::saves`]), as the
    /// holder said: not one it opened read-only.
    saves: bool,
    /// **Whether the multitrack has no file yet**, as the holder last said: a
    /// Save then asks where, in the Save as form.
    untitled: bool,
    /// The window's dialogs ([`dialogs`]): the Save as form.
    dialogs: dialogs::Dialogs,
    /// **The import the window's forms are asking about**: what it brings
    /// in, the track the first file lands on, and the files once chosen.
    importing: Option<(super::import::Kind, Option<u64>, Vec<String>)>,
    /// **A render the form asked, waiting for where it writes**.
    rendering: Option<renders::Pending>,
    /// **The window's working folder**, where the peaks of the files an
    /// untitled multitrack reads are kept: the holder's, said as it opens.
    workspace: Option<String>,
    /// The project its host is in ([`MultitrackEditor::project`]).
    project: Option<String>,
    /// Whether the window is composed with no chrome ([`Window::bare`]).
    bare: bool,
    /// **The grid a box lands on, in beats** ([`crate::DEFAULT_GRID`] until
    /// somebody chooses one): what a drag snaps to and a quantize writes into
    /// the multitrack, read through its tempo map. `0` for none.
    grid: f64,
    /// **Whether a hand snaps to that grid** -- the snap-to-grid switch, on
    /// until somebody turns it off: off, a drag, a paste and a split land
    /// where the hand puts them, and a quantize still moves onto the grid.
    snap: bool,
    /// **How a box of samples is drawn**: `"trace"`, its waveform, or
    /// `"spectrogram"` -- the audio editor's view of its take, which draws
    /// either. The window's own, like its zoom.
    samples_view: &'static str,
    /// **What the window's time ruler counts in** ([`crate::ruler`]): the
    /// window's own, bars and beats until another is chosen.
    ruler_unit: crate::ruler::Unit,
    /// **How the views follow the playing cursor** ([`crate::follow`]): the
    /// window's own, not at all until another is chosen.
    follow: crate::follow::Follow,
    /// Whether the window shows its overview ([`crate::overview`]).
    overview: bool,
    /// **Whether the list of the sources is shown**, left of the tracks
    /// ([`sources_panel`]).
    sources_panel: bool,
    /// Whether the list of its tracks is ([`tracks_panel`]), and the folders
    /// shut in it.
    tracks_panel: bool,
    tracks_shut: std::collections::BTreeSet<clausters_document::NodeId>,
    /// **Whether the inspector of the boxes held is shown**, right of the
    /// tracks ([`regions_panel`]).
    inspector_panel: bool,
    /// **Whether the effects' panel is shown**, right of the tracks
    /// ([`effects_panel`]).
    effects_panel: bool,
    /// **Whose chain the effects' panel was asked to show**: a track's, a
    /// region's or the master's; `None` until one was.
    fx_owner: Option<clausters_document::multitrack::ChainOwner>,
    /// The effects' panel's own state: the catalog it browses, the effect
    /// chosen, its page, the settings copied ([`crate::effects`]).
    fx: crate::effects::Effects,
    /// **The gestures open on its parameters** ([`parameters`]): a hand's on
    /// any view of one, a plugin's own editor's.
    gestures: crate::parameters::Gestures<parameters::What>,
    /// The ids its parameters have at the host, and the structure they are
    /// asked for under.
    parameter_ids: crate::parameters::Ids,
    structure: i64,
    /// The effects the last sound left out, by holder and id.
    fx_unplayed: Vec<clausters_document::multitrack::nodes::LeftOut>,
    /// **Whether the mixer is shown**, under the tracks ([`mixer_panel`]).
    mixer_panel: bool,
    /// Whether the mixer shows the routing grid.
    routing_panel: bool,
    /// The page of tracks the mixer shows.
    mixer_page: usize,
    /// Whether the links' band is shown.
    links_panel: bool,
    /// **Whether a solo is exclusive**: the window's mode, which a solo
    /// from the headers or the mixer keeps.
    solo_exclusive: bool,
    /// **Whether a pass over no selection plays the chain of sections**, the
    /// window's as the loop switch is ([`arrange_panel`]).
    plays_chain: bool,
    /// **The folders folded**, by their tracks' ids: the window's state and
    /// not the document's, so a fold is no edit ([`mixer_panel`]'s `fold`).
    folded: std::collections::BTreeSet<clausters_document::NodeId>,
    /// **What the rows of the groups and folders show** where a hand chose
    /// it: the sum or the minimap, the window's as a fold is ([`sums`]).
    folder_views: std::collections::BTreeMap<clausters_document::NodeId, FolderView>,
    /// **The window's quick link**: a set of every attribute over the
    /// tracks held when it was turned on, never stored ([`links_panel`]).
    quick: Option<clausters_document::multitrack::LinkSet>,
    /// **Whether a box moves by whole grid steps** from where it was, rather
    /// than onto a line: the window's own, like the snap switch.
    grid_relative: bool,
    /// Whether the grid's lines are drawn down the tracks.
    grid_lines: bool,
    /// Which controls the tracks' headers show: the window's own.
    headers: crate::track_headers::Shown,
    /// **The tracks armed**: the window's own ([`recording`]).
    armed: std::collections::BTreeSet<clausters_document::NodeId>,
    /// **The curves armed**, which a hand on their control writes into while
    /// the multitrack plays: the window's own ([`automation_writing`]).
    curves_armed: std::collections::BTreeSet<clausters_document::NodeId>,
    /// **What was heard of each chain bypassed whole**, by the ids of its
    /// effects, which it is given back as ([`effects_panel`]).
    chains_bypassed:
        std::collections::HashMap<clausters_document::multitrack::effects::ChainOwner, Vec<u64>>,
    /// The recording under way, as it is drawn.
    recording: Option<recording::Drawn>,
    /// The take under way, drawn or being written ([`Self::set_under_way`]).
    under_way: Option<recording::UnderWay>,
    /// Whether the input is closed: what a file says is always heard waits.
    input_closed: bool,
    /// The boxes the hand holds, by their regions' ids, as the window told
    /// them: what the inspector shows, and what the verbs over regions act
    /// on.
    held: Vec<clausters_document::NodeId>,
    /// **What the window is told of the things an edit made** (the boxes held,
    /// the tracks brought into view), with the picture that has them
    /// ([`picture`], `settle`): it has none by those names before.
    of_made: Vec<Correction>,
    /// **The tracks the hand holds by their headers**, as the window told
    /// them: what the verbs over tracks act on before the boxes' tracks.
    held_by_header: Vec<clausters_document::NodeId>,
    /// **The curves the hand holds by the headers of their rows**: what the
    /// verbs over curves act on before those shown on the tracks held.
    curves_held: Vec<clausters_document::NodeId>,
    /// The tracks its last edit that made any made, which its window
    /// brought into view.
    revealed: Vec<clausters_document::NodeId>,
    /// **What a snapshot's recall writes back**, chosen in the arrange
    /// panel: window state, every attribute until a hand says otherwise.
    recall_attributes: Vec<clausters_document::multitrack::snapshots::Attribute>,
    /// **The hand's passes over controls a curve moves**, open while the
    /// transport rolls in a mode that writes ([`automation_writing`]).
    passes: Vec<automation_writing::Pass>,
    /// The boxes being recorded, by the names they are drawn by.
    growing: Vec<String>,
    /// How long each piece drawn of them is, in seconds, as preferred.
    recorded_piece: f64,
    /// How often the curves were stated to the window: what a pass was told
    /// of before the last time is no longer on the screen.
    stated: std::cell::Cell<u64>,
    /// **The switches a hand latched over their curves** while the
    /// transport rolls, let go as it stops ([`automation_writing`]).
    latched: Vec<clausters_document::multitrack::parameters::Parameter>,
    /// Whether the arrangement's panel is shown ([`arrange_panel`]).
    arrange_panel: bool,
    /// Whether the list of the ruler's markers is ([`crate::ruler::list`]).
    markers_panel: bool,
    /// The panel of the tempo and the meter ([`tempo`]).
    tempo_panel: crate::tempo_panel::TempoPanel,
    /// Whether the list of the history is ([`crate::history_list`]).
    history_panel: bool,
    /// Whether the crossfade's panel is shown ([`crossfade_panel`]), and the
    /// crossing its view was put on.
    crossfade_panel: bool,
    crossing_framed: crossfade_panel::Framed,
    /// Whether the view it was put on was told ([`crossfade_panel::Put`]).
    crossing_put: std::cell::Cell<crossfade_panel::Put>,
    /// Which row each of its lists has chosen.
    arrange: arrange_panel::Chosen,
    /// **The nudge value**, in seconds: how far a nudge and a slip move.
    /// `None` is one step of the grid, the field's default.
    nudge: Option<f64>,
    /// The members of the last region group undone, which a regroup makes
    /// one group again.
    ungrouped: Vec<clausters_document::NodeId>,
    /// **The boxes this window copied last**, as the clipboard holds them:
    /// what paste attributes reads.
    copied: Option<String>,
    /// Whether the inspector's fields move the boxes held together where they
    /// differ, rather than setting one value on each: on unless its switch
    /// turned it off.
    relative: bool,
    /// What the list of the sources last said that an edit moves; `None` has it
    /// said whatever it is.
    sources_told: std::cell::RefCell<Option<sources_panel::Told>>,
    /// The sources chosen in that list, which the inspector shows the
    /// first of.
    chosen: Vec<SourceId>,
    /// The sources the alert of a removal is over, while it is up.
    removing: Vec<SourceId>,
    /// The source whose missing file is being asked for.
    finding: Option<SourceId>,
    /// **The statistics measured over each source**, with the file they
    /// read: a take written anew is measured again.
    statistics: HashMap<
        SourceId,
        (
            clausters_document::parts::TakeFile,
            clausters_core::analysis::statistics::Report,
        ),
    >,
    /// **This editor's own**, drawn once: what tells its copies of boxes
    /// from another multitrack's ([`Self::origin`]).
    seed: u64,
}

/// **The multitrack editor's panels**: the tracks, the sources, the inspector, the
/// effects, the arrangement and the markers beside the tracks; the crossfade, the mixer,
/// the routing grid and the links in a band along their foot. A multitrack
/// with no file open shows none of them, and asks for none.
impl crate::panels::Panels for MultitrackEditor {
    type Out = Outcome;

    fn panels(&self) -> Vec<(&'static str, bool)> {
        vec![
            (TRACKS_PANEL, self.tracks_panel),
            (SOURCES_PANEL, self.sources_panel),
            (INSPECTOR_PANEL, self.inspector_panel),
            (EFFECTS_PANEL, self.effects_panel),
            (ARRANGE_PANEL, self.arrange_panel),
            (crate::ruler::list::PANEL, self.markers_panel),
            (crate::tempo_panel::PANEL, self.tempo_panel.shown),
            (crate::history_list::PANEL, self.history_panel),
            (CROSSFADE_PANEL, self.crossfade_panel),
            (MIXER_PANEL, self.mixer_panel),
            (ROUTING_PANEL, self.routing_panel),
            (LINKS_PANEL, self.links_panel),
        ]
    }

    fn show_panel(
        &mut self,
        name: &str,
        shown: bool,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.has_document() {
            return (Some("no file is open".into()), Vec::new());
        }
        match name {
            TRACKS_PANEL => self.tracks_panel = shown,
            SOURCES_PANEL => self.sources_panel = shown,
            INSPECTOR_PANEL => self.inspector_panel = shown,
            EFFECTS_PANEL => {
                if shown && !self.effects_panel {
                    self.chain_of_the_hand();
                }
                self.effects_panel = shown;
                out.catalog = shown;
            }
            ARRANGE_PANEL => self.arrange_panel = shown,
            crate::ruler::list::PANEL => self.markers_panel = shown,
            crate::tempo_panel::PANEL => self.tempo_panel.shown = shown,
            crate::history_list::PANEL => self.history_panel = shown,
            CROSSFADE_PANEL => {
                self.crossfade_panel = shown;
            }
            MIXER_PANEL => self.mixer_panel = shown,
            ROUTING_PANEL => self.routing_panel = shown,
            LINKS_PANEL => self.links_panel = shown,
            _ => return (Some(crate::panels::no_panel(name)), Vec::new()),
        }
        out.restructure = true;
        (None, Vec::new())
    }
}

impl MultitrackEditor {
    /// An editor over `multitrack`, drawn on an axis of `rate` frames a second, whose
    /// history is at `version`.
    pub fn new(multitrack: Multitrack, rate: f64, version: i64) -> Self {
        Self::over(super::shared(multitrack), rate, version)
    }

    /// An editor over a multitrack it shares with whoever handed it: what a
    /// change through that holder makes is what this editor draws next.
    pub fn over(multitrack: super::Shared, rate: f64, version: i64) -> Self {
        Self {
            rate,
            doc: DocumentState::new(0, multitrack),
            next_document: 1,
            new_fade: Some(Fade::default()),
            document_open: true,
            displayed_document: Some(0),
            binding_generation: 0,
            checkpoint: 0,
            dirty: std::cell::Cell::new(None),
            meters: Vec::new(),
            curve_buses: HashMap::new(),
            effect_readings: Vec::new(),
            loudness: None,
            link: None,
            transport: Transport::Absent,
            title: String::new(),
            size: (0, 0),
            cursor: Default::default(),
            range: None,
            policies: Default::default(),
            window: None,
            widget: None,
            ruler: None,
            conversation: Conversation::new(version),
            told: None,
            controls: None,
            looping: false,
            close_form: None,
            asks: false,
            leaving: None,
            unsaved: false,
            saves: false,
            untitled: false,
            dialogs: dialogs::Dialogs::default(),
            importing: None,
            rendering: None,
            workspace: None,
            project: None,
            bare: false,
            grid: crate::DEFAULT_GRID,
            snap: true,
            grid_relative: false,
            grid_lines: true,
            headers: crate::track_headers::Shown::default(),
            armed: std::collections::BTreeSet::new(),
            curves_armed: std::collections::BTreeSet::new(),
            chains_bypassed: std::collections::HashMap::new(),
            curves_held: Vec::new(),
            recording: None,
            under_way: None,
            input_closed: false,
            samples_view: WAVE,
            sources_told: Default::default(),
            ruler_unit: crate::ruler::Unit::Beats,
            follow: crate::follow::Follow::Off,
            overview: false,
            sources_panel: false,
            tracks_panel: false,
            tracks_shut: std::collections::BTreeSet::new(),
            inspector_panel: false,
            effects_panel: false,
            fx_owner: None,
            gestures: crate::parameters::Gestures::default(),
            parameter_ids: crate::parameters::Ids::default(),
            structure: 0,
            fx: crate::effects::Effects {
                editors: true,
                ..Default::default()
            },
            fx_unplayed: Vec::new(),
            mixer_panel: false,
            routing_panel: false,
            mixer_page: 0,
            links_panel: false,
            solo_exclusive: false,
            plays_chain: false,
            folded: std::collections::BTreeSet::new(),
            folder_views: std::collections::BTreeMap::new(),
            quick: None,
            held: Vec::new(),
            of_made: Vec::new(),
            held_by_header: Vec::new(),
            revealed: Vec::new(),
            recall_attributes: clausters_document::multitrack::snapshots::ATTRIBUTES.to_vec(),
            passes: Vec::new(),
            growing: Vec::new(),
            recorded_piece: preferences::PIECES[1],
            stated: Default::default(),
            latched: Vec::new(),
            arrange_panel: false,
            markers_panel: false,
            tempo_panel: Default::default(),
            history_panel: false,
            crossfade_panel: false,
            crossing_framed: Default::default(),
            crossing_put: Default::default(),
            arrange: arrange_panel::Chosen::default(),
            nudge: None,
            ungrouped: Vec::new(),
            copied: None,
            relative: true,
            chosen: Vec::new(),
            removing: Vec::new(),
            finding: None,
            statistics: HashMap::new(),
            seed: clausters_core::math::rng::entropy_seed(),
        }
    }

    /// **A window with no chrome** -- no menu bar, no tools -- for a client
    /// that composes its own around it. Said before [`window`](Self::window).
    pub fn set_bare(&mut self, bare: bool) {
        self.bare = bare;
    }

    /// **The close form's widgets**, numbered by the holder: the window then
    /// holds the form, to ask in before a close lets unsaved work go.
    /// Said before [`window`](Self::window).
    pub fn set_close_form(&mut self, ids: Option<crate::closing::Ids>) {
        self.close_form = ids;
    }

    /// **The window is the work's one holder** -- a standalone host's -- and
    /// asks before a close lets unsaved work go ([`crate::closing`]). Said
    /// before [`window`](Self::window).
    pub fn set_asks_to_close(&mut self, asks: bool) {
        self.asks = asks;
    }

    /// Whether the holder's work has changes its file does not hold: what a
    /// close asks about. The holder says so before each turn.
    pub fn set_unsaved(&mut self, unsaved: bool) {
        self.unsaved = unsaved;
    }

    /// **Whether the window saves its multitrack itself**: File has Save and
    /// Save as. Said before [`window`](Self::window).
    pub fn set_saves(&mut self, saves: bool) {
        self.saves = saves;
    }

    /// Whether the multitrack has no file yet: what a Save asks about. The
    /// holder says so before each turn.
    pub fn set_untitled(&mut self, untitled: bool) {
        self.untitled = untitled;
    }

    /// **The dialogs' widgets, by name** ([`dialogs::names`]), numbered by the
    /// holder: the window then holds the Save as form. Said before
    /// [`window`](Self::window).
    pub fn set_dialogs(&mut self, ids: crate::forms::Ids) {
        self.dialogs.ids = ids;
    }

    /// The window's own settings: the navigation group, the transport row, the
    /// title and the size.
    pub fn chrome(
        &mut self,
        link: Option<i64>,
        transport: Transport,
        title: &str,
        size: (i64, i64),
    ) {
        self.link = link;
        self.transport = transport;
        if let Transport::Numbered(ids) = transport {
            self.controls = Some(ids);
        }
        self.title = title.to_string();
        self.size = size;
    }

    /// The title its window was opened with.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The rate the window's axis counts frames at.
    pub(crate) fn rate(&self) -> f64 {
        self.rate
    }

    /// Where each track's meters are read from, as last told.
    pub fn meters(&self) -> &[Meter] {
        &self.meters
    }

    /// Where each track's meters are read from. Whether it changed, which is
    /// when the views that read them are composed again.
    pub fn set_meters(&mut self, meters: Vec<Meter>) -> bool {
        let changed = meters != self.meters;
        self.meters = meters;
        changed
    }

    /// **Where the master's loudness is read from**: the first bus of its
    /// readings (`clausters_core::graphs::mixer::LOUDNESS_PORTS`); `None`
    /// while the multitrack is not up.
    /// Whether it changed, as [`Self::set_meters`] answers.
    pub fn set_loudness(&mut self, bus: Option<i32>) -> bool {
        let changed = bus != self.loudness;
        self.loudness = bus;
        changed
    }

    /// The grid a box lands on, in beats; `0` for none.
    pub fn grid(&self) -> f64 {
        self.grid
    }

    /// **Sets the grid a box lands on**, in beats -- `0` for none. The
    /// window's own, like its zoom; what it changes in the multitrack is what
    /// a drag or a quantize then writes.
    pub fn set_grid(&mut self, beats: f64) {
        self.grid = beats.max(0.0);
    }

    /// Whether a hand snaps to the grid.
    pub fn snap(&self) -> bool {
        self.snap
    }

    /// Whether a box moves by whole grid steps from where it was.
    pub fn grid_relative(&self) -> bool {
        self.grid_relative
    }

    /// Which controls the tracks' headers show.
    #[must_use]
    pub fn headers(&self) -> &crate::track_headers::Shown {
        &self.headers
    }

    /// **Turns the snap-to-grid switch on or off.** The window's own, like
    /// its grid: what it changes is where the next drag lands.
    pub fn set_snap(&mut self, on: bool) {
        self.snap = on;
    }

    /// The window this editor is open in, once it is.
    pub fn set_window(&mut self, window: Option<i32>) {
        if self.window != window {
            self.binding_generation += 1;
            self.displayed_document = window.and(self.document_open.then_some(self.doc.id));
        }
        self.window = window;
    }

    /// The window this editor is open in, if it is.
    pub fn window_id(&self) -> Option<i32> {
        self.window
    }

    /// The id of the multitrack's own widget, once a window has been composed.
    pub fn widget(&self) -> Option<i32> {
        self.widget
    }

    /// The id of the ruler, once a window has been composed.
    pub fn ruler(&self) -> Option<i32> {
        self.ruler
    }

    /// Whether this editor drew `widget`: the multitrack, its ruler, or a button of
    /// the transport row.
    pub fn owns(&self, widget: i32) -> bool {
        self.widget == Some(widget)
            || self.ruler == Some(widget)
            || self
                .controls
                .is_some_and(|c| [c.rewind, c.play, c.stop].contains(&widget))
    }

    /// Whether a message on `widget` tagged `tag` is this editor's to answer:
    /// one of its widgets, or its window's own `play` and `loop` -- the space
    /// bar and `L` -- and the verbs of its menu that are the editor's.
    pub fn answers(&self, widget: i32, tag: &str) -> bool {
        self.owns(widget)
            || (self.window == Some(widget)
                && matches!(
                    tag,
                    PLAY_KEY
                        | LOOP_KEY
                        | SAVE_VERB
                        | SAVE_AS_VERB
                        | NEW_FILE_VERB
                        | OPEN_FILE_VERB
                        | CLOSE_FILE_VERB
                        | PAUSE_VERB
                        | STOP_VERB
                        | STOP_AT_END_VERB
                        | arrange_panel::PLAY_CHAIN_VERB
                        | crate::transport::METRONOME
                        | crate::notes::editor::SNAP_VERB
                        | GRID_RELATIVE_VERB
                        | crate::grid::LINES
                        | VIEW_WAVE_VERB
                        | VIEW_SPECTROGRAM_VERB
                        | IMPORT_AUDIO_VERB
                        | IMPORT_MIDI_VERB
                        | ADD_NOTES_VERB
                        | ANALYZE_VERB
                )
                || crate::panels::asked(tag).is_some()
                || EFFECTS_VERBS.contains(&tag)
                || tag == parameters::PLUGIN_MOVED
                || MIXER_VERBS.contains(&tag)
                || recording::RECORDING_VERBS.contains(&tag)
                || LINK_VERBS.contains(&tag)
                || RENDER_VERBS.contains(&tag)
                || SOURCE_VERBS.contains(&tag)
                || TIMELINE_VERBS.contains(&tag)
                || crate::tempo_panel::VERBS.contains(&tag)
                || crate::ruler::Unit::of_verb(tag).is_some()
                || crate::follow::Follow::of_verb(tag).is_some()
                || crate::grid::of_verb(tag).is_some()
                || tag == crate::overview::VERB
                || policy::is_verb(tag)
                || crate::track_headers::is_verb(tag)
                || region_verbs::is_verb(tag))
    }

    /// Tells the host which version it is drawing, before any edit: a stamp of
    /// zero retires nothing, so this is purely the version, and it is what
    /// keeps the first gesture checked like every later one.
    pub fn announce(&self, version: i64) -> Answer {
        Answer::Ack {
            seq: 0,
            doc_version: version,
            reason: None,
        }
    }

    /// **One message from the host**, read and answered ([`turn::turn`]).
    pub fn event(&mut self, event: &Event, version: i64) -> Outcome {
        turn::turn(self, event, version)
    }

    /// Answers the stamp a [`Kind::Step`] carried, once the caller has walked.
    pub fn acknowledge(&self, seq: i64, version: i64, reason: Option<String>) -> Answer {
        conversation::answer(seq, version, reason, Vec::new())
    }
}

impl MultitrackEditor {
    /// **The name of a panel's widget**, when `widget` is one of those the
    /// panel `prefix` names (`prefix:...`): `None` for any other.
    fn panel_widget(&self, widget: i64, prefix: &str) -> Option<String> {
        let name = self.dialogs.name(widget)?;
        name.strip_prefix(prefix)?
            .starts_with(':')
            .then(|| name.to_string())
    }
}

/// The tag the host's space bar reaches a window with.
pub const PLAY_KEY: &str = "play";

/// The tag the host's `L` reaches a window with, the loop switch's new state
/// beside it.
pub const LOOP_KEY: &str = "loop";

/// **The window's pause**: play, or pause where it stands -- the menu's
/// Pause, what the transport row's play/pause button does.
pub const PAUSE_VERB: &str = "pause";

/// **The window's Save**: the multitrack written where it saves, or the Save as
/// form for one with no file yet.
pub const SAVE_VERB: &str = "save";

/// **The window's Save as**: the form that asks where the multitrack is written.
pub const SAVE_AS_VERB: &str = "save_as";

/// **The window's File > New**: a new, untitled multitrack in its place.
pub const NEW_FILE_VERB: &str = "new_file";

/// **The window's File > Open**: the form that chooses the multitrack to open.
pub const OPEN_FILE_VERB: &str = "open_file";

/// File > Import > Audio file...: sound files brought in ([`super::import`]).
pub const IMPORT_AUDIO_VERB: &str = "import_audio";

/// File > Import > MIDI file...: MIDI files brought in.
pub const IMPORT_MIDI_VERB: &str = "import_midi";

/// Track > Add a box of notes: an empty sequence placed over the time range
/// ([`super::import::notes`]).
pub const ADD_NOTES_VERB: &str = "add_notes";

/// **The window's File > Close file**: the window goes on with no multitrack.
pub const CLOSE_FILE_VERB: &str = "close_file";

/// The File menu's verbs over the window's file.
pub const FILE_VERBS: &[&str] = &[
    NEW_FILE_VERB,
    OPEN_FILE_VERB,
    SAVE_VERB,
    SAVE_AS_VERB,
    CLOSE_FILE_VERB,
];

/// A box of samples drawn as its take's waveform: the `view` word.
pub(crate) const WAVE: &str = "trace";

/// ...and as its spectrogram.
pub(crate) const SPECTROGRAM: &str = "spectrogram";

/// The window verb that draws the boxes of samples as waveforms, the audio
/// editor's own.
pub const VIEW_WAVE_VERB: &str = "view_wave";

/// The window verb that draws them as spectrograms.
pub const VIEW_SPECTROGRAM_VERB: &str = "view_spectrogram";

/// **The window's stop**: halt and go back to the mark -- the menu's Stop.
pub const STOP_VERB: &str = "stop";

/// **The window's end switch**: whether a pass stops where the contents end
/// or rolls on -- a key, the Transport menu's entry and the tool beside Loop.
pub const STOP_AT_END_VERB: &str = "stop_at_end";

/// **The relative grid, on or off**: a box moves by whole steps of the grid
/// from where it was. The View menu's entry is one caller of it.
pub const GRID_RELATIVE_VERB: &str = "grid_relative";

/// The scope of the key table the multitrack window's own verbs are in.
pub const KEYS: &str = clausters_editing::verbs::MULTITRACK_SCOPE;

/// **The window's `verbs` prop**: the verbs this application adds to the
/// host's, each with its default chords and its words -- the rows of the one
/// verb table ([`clausters_editing::verbs::MULTITRACK`]).
#[must_use]
pub fn verbs() -> Value {
    clausters_editing::verbs::declaration(&[(KEYS, clausters_editing::verbs::MULTITRACK)])
}

#[cfg(test)]
mod tests;
