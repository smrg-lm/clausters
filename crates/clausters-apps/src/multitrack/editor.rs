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

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::view::NOT_AN_EDIT;
use clausters_core::timing::tempoclock::samples_to_secs;
use clausters_document::multitrack::Multitrack;
use clausters_document::multitrack::edit::{MULTITRACK, MultitrackIntent};
use clausters_document::multitrack::reach::Reach;
use clausters_document::{Opaque, SourceId, domain};
use clausters_editing::conversation::{self, Answer, Conversation, Correction};
use clausters_editing::multitrack::{self as projection, Look};

use super::{Meter, Transport, TransportIds, Window, dialogs};
use crate::turn::{self, Converse, number};

pub use crate::turn::{Event, Kind, Leg, Record};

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
    /// Where the position cursor now is, in seconds, when the turn moved it by a
    /// verb of its own rather than by a hand on the ruler (which is `locate`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<f64>,
    /// **The source whose roll a double click asked for**: a box over a bound
    /// sequence, which the caller opens a notes editor over, in this editor's
    /// context. The one box the multitrack opens: it edits no take.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<u64>,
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

mod policy;
mod region_verbs;
pub use region_verbs::{Args as RegionArgs, VERBS as REGION_VERBS};
mod regions_panel;
pub use regions_panel::{INSPECTOR_PANEL, names as inspector_panel_names};
mod effects_panel;
pub use effects_panel::{EFFECTS_PANEL, EFFECTS_VERBS, effects_names};
mod mixer_panel;
pub use mixer_panel::{LINKS_PANEL, MIXER_PANEL, MIXER_VERBS, ROUTING_PANEL, mixer_names};
mod links_panel;
pub use links_panel::LINK_VERBS;
mod renders;
mod sources_panel;
pub use renders::RENDER_VERBS;
mod arrange_panel;
mod automation_writing;
mod parameters;
pub use arrange_panel::{ARRANGE_PANEL, arrange_names};
pub use parameters::{Held, PLUGIN_MOVED, PluginMoved};
mod timeline_verbs;
pub use sources_panel::{
    ANALYZE_VERB, LIST_NAME, Placing, SOURCES_PANEL, names as sources_panel_names,
};
pub use timeline_verbs::TIMELINE_VERBS;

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

    fn owns(&self, widget: i64, tag: &str) -> bool {
        i32::try_from(widget).is_ok_and(|w| self.answers(w, tag))
            || self.close_form.is_some_and(|ids| ids.contains(widget))
            || self.dialogs.name(widget).is_some()
            || self.named(widget).is_some()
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

    /// **The window's File > New, Open and Close file**: its multitrack
    /// changes, asking first when that loses work. They name no data a
    /// gesture was made against, so they are never stale: a menu picked
    /// after a script's edit is not refused as overtaken.
    /// Kept in the file's view, written when it is saved.
    fn kept(&mut self, state: Map<String, Value>) {
        self.file_mut().kept = state;
    }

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
                .or_else(|| self.effects_event(message.widget, &message.tag, values, out))
                .or_else(|| self.arrange_event(message.widget, &message.tag, values, out))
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
        if let Some(name) = self.dialogs.name(widget).map(str::to_string) {
            return self.form_event(&name, tag, values, out);
        }
        self.gesture(widget, tag, values, out)
    }
}

/// Every panel of the multitrack's window, by name.
pub const PANELS: &[&str] = &[
    SOURCES_PANEL,
    INSPECTOR_PANEL,
    EFFECTS_PANEL,
    ARRANGE_PANEL,
    MIXER_PANEL,
    ROUTING_PANEL,
    LINKS_PANEL,
];

/// **What a turn asks the transport to do.** The editor decides what a button,
/// the space bar and a rewind mean; the caller sends the steps its playback
/// answers for the verb.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "verb", rename_all = "camelCase")]
pub enum TransportVerb {
    /// Play, or pause where it stands -- whichever the transport is not doing.
    Toggle,
    /// **The space bar**: play, or -- when it is rolling -- stop and go back
    /// to the mark, so the play cursor lands on the position cursor again. A
    /// play is the audio editor's pass: from the time range a sweep left to its
    /// end, or from the mark, and with the loop switch over the range or the
    /// whole multitrack.
    PlayStop {
        /// The mark, in seconds.
        mark: f64,
        /// The time range a sweep left, `[start, end]` in seconds.
        range: Option<(f64, f64)>,
        /// Whether the loop switch is on.
        looping: bool,
    },
    /// **The loop switch changed** (`L`): a pass in progress now loops over
    /// the time range a sweep left or the whole multitrack, or goes on to its
    /// end -- from where it stands. Stopped, nothing: the next play reads it.
    Loop {
        /// The time range a sweep left, `[start, end]` in seconds.
        range: Option<(f64, f64)>,
        /// Whether the loop switch is on.
        looping: bool,
    },
    /// Halt and go back to the mark: the position cursor, not the top.
    Stop {
        /// The mark, in seconds.
        mark: f64,
    },
    /// **The end switch changed** (the window's `stop_at_end`): a pass that
    /// rolled on past the contents now stops where they end, and one that
    /// stopped there rolls on. The caller flips its playback's end -- open,
    /// or the contents -- which is where the switch is kept; the editor holds
    /// no copy of it.
    StopAtEnd,
    /// Cue a stopped transport at `secs`, and leave a rolling one alone.
    Cue {
        /// Where, in seconds.
        secs: f64,
    },
}

/// What a multitrack editor is put back to when a step it took part in is
/// refused elsewhere ([`MultitrackEditor::before_step`]).
pub(crate) struct Kept(
    clausters_document::multitrack::Multitrack,
    HashMap<SourceId, Vec<clausters_document::file::Part>>,
);

/// What one payload of a history step did to the multitrack.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Applied {
    /// Whether anything moved.
    pub applied: bool,
    /// The source it minted, if it minted one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minted: Option<Value>,
}

/// **The multitrack editor**: a multitrack, the window it is drawn in, and one
/// view's end of the conversation with the host.
#[derive(Clone, Debug)]
pub struct MultitrackEditor {
    rate: f64,
    doc: DocumentState,
    next_document: i64,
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
    /// The bus the master's loudness is read from, as last told: the
    /// momentary reading and the short-term one after it, in LUFS.
    loudness: Option<i32>,
    link: Option<i64>,
    transport: Transport,
    title: String,
    size: (i64, i64),
    /// **The position cursor, in seconds**: always somewhere, the start of
    /// the timeline when a multitrack opens, as in any multitrack editor.
    cursor: f64,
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
    /// **Whether the list of the sources is shown**, left of the tracks
    /// ([`sources_panel`]).
    sources_panel: bool,
    /// **Whether the inspector of the boxes held is shown**, right of the
    /// tracks ([`regions_panel`]).
    inspector_panel: bool,
    /// **Whether the effects' panel is shown**, right of the tracks
    /// ([`effects_panel`]).
    effects_panel: bool,
    /// **Whose chain the effects' panel shows**: a track's, a region's or
    /// the master's.
    fx_owner: clausters_document::multitrack::ChainOwner,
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
    fx_unplayed: Vec<(String, u64)>,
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
    /// **The folders folded**, by their tracks' ids: the window's state and
    /// not the document's, so a fold is no edit ([`mixer_panel`]'s `fold`).
    folded: std::collections::BTreeSet<clausters_document::NodeId>,
    /// **The window's quick link**: a set of every attribute over the
    /// tracks held when it was turned on, never stored ([`links_panel`]).
    quick: Option<clausters_document::multitrack::LinkSet>,
    /// **Whether a box moves by whole grid steps** from where it was, rather
    /// than onto a line: the window's own, like the snap switch.
    grid_relative: bool,
    /// The boxes the hand holds, by their regions' ids, as the window told
    /// them: what the inspector shows, and what the verbs over regions act
    /// on.
    held: Vec<clausters_document::NodeId>,
    /// **The tracks the hand holds by their headers**, as the window told
    /// them: what the verbs over tracks act on before the boxes' tracks.
    held_by_header: Vec<clausters_document::NodeId>,
    /// **What a snapshot's recall writes back**, chosen in the arrange
    /// panel: window state, every attribute until a hand says otherwise.
    recall_attributes: Vec<clausters_document::multitrack::snapshots::Attribute>,
    /// **The hand's passes over controls a curve moves**, open while the
    /// transport rolls in a mode that writes ([`automation_writing`]).
    passes: Vec<automation_writing::Pass>,
    /// **The switches a hand latched over their curves** while the
    /// transport rolls, let go as it stops ([`automation_writing`]).
    latched: Vec<clausters_document::multitrack::parameters::Parameter>,
    /// Whether the arrangement's panel is shown ([`arrange_panel`]).
    arrange_panel: bool,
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
    /// Whether a value typed in the inspector moves each box by what the
    /// shown value moved, rather than setting it: on unless the inspector's
    /// switch turned it off, as the field edits several things.
    relative: bool,
    /// The sources chosen in that list, which the inspector shows the
    /// first of.
    chosen: Vec<SourceId>,
    /// **The statistics measured over each source**, with the file and
    /// the length they read: a take written anew is measured again.
    statistics: HashMap<
        SourceId,
        (
            std::sync::Arc<str>,
            u64,
            clausters_core::analysis::statistics::Report,
        ),
    >,
    /// **This editor's own**, drawn once: what tells its copies of boxes
    /// from another multitrack's ([`Self::origin`]).
    seed: u64,
}

/// The file facts of one multitrack, retained with its contents and history.
#[derive(Clone, Debug, Default)]
pub(crate) struct WindowFile {
    pub doc: Option<crate::multitrack::file::MultitrackFile>,
    pub path: Option<String>,
    pub save_to: Option<Option<String>>,
    pub saved: Option<crate::multitrack::file::MultitrackFile>,
    /// The file as the window last read or wrote it ([`crate::on_disk`]).
    pub disk: Option<crate::on_disk::OnDisk>,
    /// **What the window's widgets that keep with the multitrack were left
    /// as**, as the host last told it (`"kept"`): written in the file's view
    /// when it is saved, and no edit, so it marks nothing unsaved.
    pub kept: serde_json::Map<String, Value>,
    /// **What the file kept of them when it was opened**, handed back in the
    /// window's `kept` until another file is opened.
    pub handed: serde_json::Map<String, Value>,
    /// **The tracks whose take lanes the window shows** as rows, by id
    /// (`show_lanes`): the window's state, written in the file's view as
    /// each track's `take_lanes_shown` when it is saved and read back when
    /// it is opened, so it marks nothing unsaved.
    pub lanes: std::collections::BTreeSet<clausters_document::NodeId>,
}

impl WindowFile {
    /// **The file `doc` is the window's now**: what it kept of the window,
    /// handed back to it.
    pub(crate) fn opened(&mut self, doc: &crate::multitrack::file::MultitrackFile) {
        let kept = doc.views.first().map(|view| view.kept.clone());
        self.handed = kept.unwrap_or_default();
        self.kept = self.handed.clone();
        self.lanes = doc
            .views
            .first()
            .map(|view| {
                view.tracks
                    .iter()
                    .filter(|(_, t)| t.take_lanes_shown)
                    .map(|(id, _)| *id)
                    .collect()
            })
            .unwrap_or_default();
    }
}

/// **Who drew an edit before the owner applied it**, which says what the
/// answer corrects ([`MultitrackEditor::landed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drawn {
    /// A hand on the multitrack, whose picture already shows what it moved:
    /// only what the owner works out from that is corrected.
    Hand,
    /// The owner, for a verb, a panel's field or a policy: the window drew
    /// nothing, so whatever the edit changed in its picture is corrected.
    Owner,
}

/// **What a window shows before an edit** that it will not draw by itself
/// ([`MultitrackEditor::moved_since`]).
#[derive(Debug)]
struct Shown {
    /// The multitrack's props the edit reaches.
    picture: Option<Map<String, Value>>,
    /// The ruler's marks, where it reaches them.
    marks: Option<Map<String, Value>>,
    /// What every parameter is worth.
    worths: Vec<crate::parameters::Worth>,
}

/// **A step of the history as it landed** ([`MultitrackEditor::apply_step`]),
/// until every structure it goes through took it.
#[derive(Debug)]
pub(crate) struct Walked {
    /// What it reaches.
    pub(crate) reach: Reach,
    /// What the window showed before it, where that is not its whole picture.
    shown: Option<Shown>,
}

/// What an unsaved reading was read at ([`MultitrackEditor::unsaved_at`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DirtyKey {
    version: i64,
    multitrack: u64,
    doc: i64,
    checkpoint: u64,
}

/// **A multitrack the window let go of**: its identity, whose order closes,
/// and what the window left it as, which its holder is handed.
#[derive(Clone, Debug, PartialEq)]
pub struct Released {
    /// The multitrack's identity in the window.
    pub id: i64,
    /// What the window left it as.
    pub snapshot: super::operations::Snapshot,
}

/// Contents and resolved sources of the multitrack a window holds.
#[derive(Clone, Debug)]
pub(crate) struct DocumentState {
    file: WindowFile,
    /// **The multitrack, shared with whoever holds it** -- a script's handle
    /// over it edits what this editor draws, and a turn here is what that
    /// handle reads.
    multitrack: super::Shared,
    sources: HashMap<SourceId, i64>,
    /// How many frames each take holds, where the caller said: what refuses a
    /// join over a box that reads past the end of its take.
    lengths: HashMap<SourceId, u64>,
    /// **The segments each join this editor knows is made of**: the ones it
    /// minted, and the ones a caller opened a multitrack with. Read-only objects
    /// -- a join is replaced, never edited -- so they are kept as they were
    /// made, and a later join over a box that windows one reads through them.
    segments: HashMap<SourceId, Vec<clausters_document::file::Part>>,
    /// **The event sequences its notes regions read**, shared with whoever
    /// holds them -- a notes editor opened on one edits what these boxes draw.
    sequences: HashMap<SourceId, crate::notes::Shared>,
    /// **What each take is on disk**, where the application that holds the
    /// editor resolved it: the file a track's reader reads its regions from.
    takes: HashMap<SourceId, clausters_document::parts::TakeFile>,
    /// **The time stamps of the takes an import brought**, which the
    /// table of sources says once the multitrack is written.
    stamps: HashMap<SourceId, f64>,
    /// **How each sequence read from a file was read**: what tells a save
    /// whether it was edited ([`super::sequences`]).
    read: HashMap<SourceId, super::sequences::Read>,
    // A multitrack replacement has its own identity even when it reuses source
    // ids and file paths. Measurement replies name the original binding.
    id: i64,
}

impl DocumentState {
    fn new(id: i64, multitrack: super::Shared) -> Self {
        Self {
            id,
            multitrack,
            file: WindowFile::default(),
            sources: HashMap::new(),
            lengths: HashMap::new(),
            segments: HashMap::new(),
            sequences: HashMap::new(),
            takes: HashMap::new(),
            stamps: HashMap::new(),
            read: HashMap::new(),
        }
    }

    fn snapshot(&self) -> crate::multitrack::file::MultitrackFile {
        use clausters_document::file::{Location, Source};
        use clausters_document::{Document, Lifetime};
        let mut doc = self
            .file
            .doc
            .clone()
            .unwrap_or_else(|| crate::multitrack::file::MultitrackFile::new(Document::empty()));
        doc.multitrack = self
            .multitrack
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        for (id, file) in &self.takes {
            doc.sources.entry(*id).or_insert_with(|| {
                Source::file(file.path.to_string(), Lifetime::Session).shaped(
                    file.channels,
                    file.frames,
                    file.rate,
                )
            });
        }
        for (id, stamp) in &self.stamps {
            if let Some(source) = doc.sources.get_mut(id) {
                source.stamp = Some(*stamp);
            }
        }
        for (id, shared) in &self.sequences {
            let sequence = Box::new(shared.lock().unwrap_or_else(|e| e.into_inner()).clone());
            if let Some(source) = doc.sources.get_mut(id) {
                source.location = Location::Events { sequence };
            } else {
                let mut source = Source::file("", Lifetime::Session);
                source.location = Location::Events { sequence };
                doc.sources.insert(*id, source);
            }
        }
        for source in doc
            .multitrack
            .regions()
            .filter_map(|region| region.content.source())
        {
            if let Some(parts) = self.segments.get(&source) {
                doc.file.sources.entry(source).or_insert_with(|| {
                    let mut entry = Source::file("", Lifetime::Session);
                    entry.location = Location::Segments {
                        parts: parts.clone(),
                    };
                    entry
                });
            }
        }
        // what the window was left as, in its view of the file
        if !self.file.kept.is_empty() {
            if doc.views.is_empty() {
                doc.views.push(Default::default());
            }
            doc.views[0].kept = self.file.kept.clone();
        }
        // the tracks whose take lanes it shows, in the same view
        let shown = &self.file.lanes;
        if !shown.is_empty() && doc.views.is_empty() {
            doc.views.push(Default::default());
        }
        if let Some(view) = doc.views.first_mut() {
            for (id, track) in &mut view.tracks {
                track.take_lanes_shown = shown.contains(id);
            }
            for id in shown {
                view.track_mut(*id).take_lanes_shown = true;
            }
        }
        doc
    }

    fn file_snapshot(&self) -> super::operations::Snapshot {
        super::operations::Snapshot {
            doc: self.snapshot(),
            path: self.file.path.clone(),
            saved: self.file.saved.clone(),
            read: self.read.clone(),
        }
    }
}

/// **The multitrack editor's panels**: the sources, the inspector, the
/// effects and the arrangement beside the tracks; the mixer, the routing
/// grid and the links in a band along their foot. A multitrack
/// with no file open shows none of them, and asks for none.
impl crate::panels::Panels for MultitrackEditor {
    type Out = Outcome;

    fn panels(&self) -> Vec<(&'static str, bool)> {
        vec![
            (SOURCES_PANEL, self.sources_panel),
            (INSPECTOR_PANEL, self.inspector_panel),
            (EFFECTS_PANEL, self.effects_panel),
            (ARRANGE_PANEL, self.arrange_panel),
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
            SOURCES_PANEL => self.sources_panel = shown,
            INSPECTOR_PANEL => self.inspector_panel = shown,
            EFFECTS_PANEL => {
                self.effects_panel = shown;
                out.catalog = shown;
            }
            ARRANGE_PANEL => self.arrange_panel = shown,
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
            document_open: true,
            displayed_document: Some(0),
            binding_generation: 0,
            checkpoint: 0,
            dirty: std::cell::Cell::new(None),
            meters: Vec::new(),
            curve_buses: HashMap::new(),
            loudness: None,
            link: None,
            transport: Transport::Absent,
            title: String::new(),
            size: (0, 0),
            cursor: 0.0,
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
            samples_view: WAVE,
            ruler_unit: crate::ruler::Unit::Beats,
            follow: crate::follow::Follow::Off,
            sources_panel: false,
            inspector_panel: false,
            effects_panel: false,
            fx_owner: clausters_document::multitrack::ChainOwner::Master,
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
            folded: std::collections::BTreeSet::new(),
            quick: None,
            held: Vec::new(),
            held_by_header: Vec::new(),
            recall_attributes: clausters_document::multitrack::snapshots::ATTRIBUTES.to_vec(),
            passes: Vec::new(),
            latched: Vec::new(),
            arrange_panel: false,
            arrange: arrange_panel::Chosen::default(),
            nudge: None,
            ungrouped: Vec::new(),
            copied: None,
            relative: true,
            chosen: Vec::new(),
            statistics: HashMap::new(),
            seed: clausters_core::math::rng::entropy_seed(),
        }
    }

    /// **Which multitrack a copy of boxes is of**: this editor's, and the
    /// document it holds, since a region names its source by the
    /// multitrack's own id and a paste reads that table only in the same one.
    fn origin(&self) -> String {
        format!("{:016x}-{}", self.seed, self.doc.id)
    }

    /// **The file source `source` is**: the take's, or the file a sequence
    /// was read from.
    fn located(&self, source: SourceId) -> Option<String> {
        self.doc
            .takes
            .get(&source)
            .map(|take| take.path.to_string())
            .or_else(|| self.doc.read.get(&source).map(|read| read.path.clone()))
    }

    /// **The source of this multitrack that is file `path`**, if one is.
    fn holding(&self, path: &str) -> Option<SourceId> {
        let mut ids: Vec<SourceId> = self
            .doc
            .takes
            .keys()
            .chain(self.doc.read.keys())
            .copied()
            .collect();
        ids.sort_by_key(|id| id.0);
        ids.into_iter()
            .find(|id| self.located(*id).as_deref() == Some(path))
    }

    /// **Copy, cut and paste of boxes**: the regions whole, asked of the
    /// multitrack rather than of the picture, so every property a region has
    /// travels with it (`clausters_document::multitrack::copy`). A copy and
    /// a cut name the boxes held; a paste names where the block lands, the
    /// instant (a frame of the window's axis) and the track the window chose
    /// (`-1`: the one it came from), and the clipboard it read. The window keeps what is its own: where the
    /// block lands, and the refusal of one that does not fit.
    fn clipboard_verb(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        use clausters_document::NodeId;
        use clausters_document::clipboard::Clipboard;
        use clausters_document::multitrack::copy;
        if tag == "paste" {
            // the window's axis is frames at the editor's rate
            let at = self.secs_at(values.first().map_or(0.0, number)).max(0.0);
            let onto = values.get(1).map_or(-1.0, number);
            let doc = Clipboard::parse(&values.get(2).map(crate::turn::text).unwrap_or_default());
            let landing = copy::Landing {
                at: clausters_document::timebase::Second(at),
                onto: (onto >= 0.0).then_some(onto as usize),
            };
            let holding = |path: &str| self.holding(path);
            let pasted = copy::paste(
                &self.multitrack(),
                &doc.content,
                landing,
                &self.origin(),
                &holding,
                &self.policies,
            );
            return match pasted {
                Ok(pasted) => {
                    let payloads = to_payloads(&pasted.intents);
                    let (reason, corrections) =
                        self.edited(payloads, "paste the clips".into(), out);
                    // a curve row with nowhere to land is said, never written
                    // onto another port
                    let note = (!pasted.dropped.is_empty()).then(|| pasted.dropped.join("; "));
                    (reason.or(note), corrections)
                }
                Err(why) => (Some(why), self.resync(widget)),
            };
        }
        let held: Vec<NodeId> = values
            .iter()
            .filter_map(|v| crate::turn::text(v).parse::<u64>().ok())
            .map(NodeId)
            .collect();
        let located = |source: SourceId| self.located(source);
        // **No box held: the area a sweep left**, its regions cut at its
        // edges and its curves' spans; a cut deletes it as the ripple says
        if held.is_empty() {
            let Some(area) = self.area() else {
                return (Some("no box is held".into()), Vec::new());
            };
            let multitrack = self.multitrack().clone();
            let content = match copy::copy_area(&multitrack, &area, &self.origin(), &located) {
                Ok(content) => content,
                Err(why) => return (Some(why), Vec::new()),
            };
            out.clipboard = Some(
                Clipboard {
                    content,
                    origin: None,
                }
                .to_json(),
            );
            if tag == "copy" {
                return (None, Vec::new());
            }
            return match clausters_document::multitrack::area::delete(
                &multitrack,
                &area,
                &self.policies,
            ) {
                Ok(intents) => self.edited(to_payloads(&intents), "cut the area".into(), out),
                Err(why) => (Some(why), self.resync(widget)),
            };
        }
        let Some(content) = copy::copy(
            &self.multitrack(),
            &held,
            &self.origin(),
            &located,
            self.policies.follows,
        ) else {
            return (Some("no box is held".into()), Vec::new());
        };
        out.clipboard = Some(
            Clipboard {
                content,
                origin: None,
            }
            .to_json(),
        );
        self.copied.clone_from(&out.clipboard);
        if tag == "copy" {
            return (None, Vec::new());
        }
        let payloads = copy::cut(&self.multitrack(), &held)
            .iter()
            .map(|intent| serde_json::to_value(intent).unwrap_or_default())
            .collect();
        self.edited(payloads, "cut the clips".into(), out)
    }

    /// **A verb over the area a sweep left**: delete time (the gap closed,
    /// per track unless the window ripples over all of them), insert time,
    /// crop, and the delete a key asks for with no box held (as the ripple
    /// says). One edit, which one undo puts back.
    fn area_verb(
        &mut self,
        widget: i64,
        tag: &str,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        use clausters_document::multitrack::area::{self, Ripple};
        let Some(area) = self.area() else {
            return (Some("no time range is selected".into()), Vec::new());
        };
        let multitrack = self.multitrack().clone();
        let (done, label) = match tag {
            "delete_time" => {
                let mut policies = self.policies;
                if policies.ripple == Ripple::Off {
                    policies.ripple = Ripple::Track;
                }
                (area::delete(&multitrack, &area, &policies), "delete time")
            }
            "insert_time" => (
                area::insert(&multitrack, &area, &self.policies),
                "insert time",
            ),
            "crop" => (area::crop(&multitrack, &area), "crop"),
            _ => (
                area::delete(&multitrack, &area, &self.policies),
                "delete the area",
            ),
        };
        match done {
            Ok(intents) if intents.is_empty() => (None, Vec::new()),
            Ok(intents) => self.edited(to_payloads(&intents), label.into(), out),
            Err(why) => (Some(why), self.resync(widget)),
        }
    }

    /// **The window's actions as they read now**, by verb: `undo` and `redo`
    /// as the context's history reads, the snap switch, the automatic
    /// crossfade, how a box of samples is drawn, and where a pass ends
    /// (`stops_at_end`, the transport's, which its holder reads).
    #[must_use]
    pub fn actions(
        &self,
        undo: bool,
        redo: bool,
        stops_at_end: Option<bool>,
    ) -> std::collections::BTreeMap<&'static str, clausters_editing::verbs::ActionState> {
        // with no multitrack, what refuses a verb is that nothing is open, not
        // what the history reads: the first reason given is the one kept
        let open = self.has_document();
        let mut actions = crate::chrome::grid_actions(
            crate::chrome::App::Multitrack,
            true,
            self.saves,
            undo || !open,
            redo || !open,
            &|verb| match verb {
                crate::notes::editor::SNAP_VERB => Some(self.snap),
                GRID_RELATIVE_VERB => Some(self.grid_relative),
                STOP_AT_END_VERB => stops_at_end,
                LOOP_KEY => Some(self.looping),
                VIEW_WAVE_VERB => Some(self.samples_view == WAVE),
                VIEW_SPECTROGRAM_VERB => Some(self.samples_view == SPECTROGRAM),
                _ if crate::panels::entry_of(verb).is_some() => crate::panels::checked(self, verb),
                mixer_panel::SOLO_EXCLUSIVE_VERB => Some(self.solo_exclusive),
                links_panel::QUICK_LINK_VERB => Some(self.quick.is_some()),
                _ => policy::chosen(&self.policies(), verb)
                    .or_else(|| self.ruler_unit.chosen_by(verb))
                    .or_else(|| self.follow.chosen_by(verb))
                    .or_else(|| {
                        region_verbs::real_time_stretch_of(verb)
                            .map(|s| self.multitrack().defaults.real_time_stretch == s)
                    }),
            },
        );
        // **A render of what the hand holds needs a box held**, and a
        // freeze a track that is not frozen, an unfreeze one that is
        let held_track = self.held_tracks().first().copied();
        let frozen = held_track.map(|t| {
            self.multitrack()
                .track(t)
                .is_some_and(|t| t.frozen.is_some())
        });
        let processed = self.held.first().is_some_and(|id| {
            self.multitrack()
                .locate(*id)
                .is_some_and(|(_, _, r)| r.processed.is_some())
        });
        for verb in [
            "glue",
            "render_in_place",
            "freeze",
            "unfreeze",
            "clear_processes",
        ] {
            let Some(state) = actions.get_mut(verb) else {
                continue;
            };
            if self.held.is_empty() {
                state.refuse("no box is held");
            } else if verb == "freeze" && frozen == Some(true) {
                state.refuse("the track is frozen");
            } else if verb == "unfreeze" && frozen != Some(true) {
                state.refuse("the track is not frozen");
            } else if verb == "clear_processes" && !processed {
                state.refuse("the box has no processes");
            }
        }
        // **Showing take lanes needs a track that holds more than one**
        if let Some(state) = actions.get_mut(timeline_verbs::SHOW_LANES_VERB)
            && !self
                .multitrack()
                .tracks
                .iter()
                .any(|t| t.take_lanes.len() > 1)
        {
            state.refuse("no track holds more than one take lane");
        }
        // **A fold needs a folder**
        if let Some(state) = actions.get_mut(mixer_panel::FOLD_VERB)
            && !self.multitrack().tracks.iter().any(|t| t.is_folder())
        {
            state.refuse("the multitrack has no folder");
        }
        // **Taking out of a folder needs a held track a folder holds**, and
        // a folder's sum a folder held
        if let Some(state) = actions.get_mut(mixer_panel::SET_FOLDER_VERB) {
            // held first: the multitrack's guard is not taken twice
            let held = self.held_tracks();
            let multitrack = self.multitrack();
            if held.is_empty() {
                state.refuse("no track is held");
            } else if !held.iter().any(|id| {
                clausters_document::multitrack::routing::folder_of(&multitrack, *id).is_some()
            }) {
                state.refuse("no track held is in a folder");
            }
        }
        if let Some(state) = actions.get_mut(mixer_panel::FOLDER_SUM_VERB) {
            let held = self.held_tracks();
            let multitrack = self.multitrack();
            if !held
                .iter()
                .any(|id| multitrack.track(*id).is_some_and(|t| t.is_folder()))
            {
                state.refuse("no folder is held");
            }
        }
        // **The verbs over regions need a box held** (a regroup, a group
        // undone), and a fill and a trim to the range a time range too
        for verb in REGION_VERBS {
            let Some(state) = actions.get_mut(verb) else {
                continue;
            };
            if *verb == "regroup" {
                if self.ungrouped.is_empty() {
                    state.refuse("no group was undone to make again");
                }
            } else if self.held.is_empty() {
                state.refuse("no box is held");
            } else if matches!(*verb, "fill" | "trim_to_range") && self.range.is_none() {
                state.refuse("no time range is selected");
            }
        }
        // **A quantize needs a box held and a grid**
        if let Some(state) = actions.get_mut("quantize") {
            if self.held.is_empty() {
                state.refuse("no box is held");
            } else if self.grid <= 0.0 {
                state.refuse(region_verbs::NO_GRID);
            }
        }
        // **The area's verbs need a time range**
        if self.range.is_none() {
            for verb in policy::AREA_VERBS {
                if let Some(state) = actions.get_mut(verb) {
                    state.refuse("no time range is selected");
                }
            }
        }
        if !self.has_document() {
            for (verb, state) in &mut actions {
                if !crate::chrome::NEEDS_NO_FILE.contains(verb) {
                    state.refuse("no file is open");
                }
            }
        }
        actions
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

    /// **A save from the window**: where the multitrack saves, or -- for one
    /// with no file yet, in a window with dialogs -- the Save as form, which
    /// asks where.
    fn save_from_window(&mut self, out: &mut Outcome) -> (Option<String>, Vec<Correction>) {
        if !self.saves {
            return (Some("this window writes no file".into()), Vec::new());
        }
        if self.untitled && self.dialogs.numbered(dialogs::forms()) {
            return self.open_save_as();
        }
        if let Some(why) = self.stake() {
            return self.ask_over(why);
        }
        out.save = true;
        (None, Vec::new())
    }

    /// **What a save where the multitrack saves would lose**
    /// ([`crate::on_disk`]), or `None`.
    pub(crate) fn stake(&self) -> Option<String> {
        let file = self.file();
        let path = match &file.save_to {
            Some(to) => to.as_ref()?,
            None => file.path.as_ref()?,
        };
        file.disk.as_ref()?.at_stake(path, None)
    }

    /// **The question over a file that would lose something**, saying `says`.
    fn ask_over(&mut self, says: String) -> (Option<String>, Vec<Correction>) {
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some(crate::on_disk::refused(&says)), Vec::new());
        }
        let values = [(crate::forms::SAYS.to_string(), says)].into();
        let shown = self.dialogs.open(dialogs::Form::Over, values);
        (None, crate::forms::corrections(shown))
    }

    /// **What the close form was up for goes**, once the save it waits for
    /// is asked.
    fn go_on(&mut self, out: &mut Outcome) {
        match self.leaving.take() {
            Some(Leaving::Window) => out.close = true,
            Some(Leaving::File(change)) => out.file = Some(change),
            None => {}
        }
    }

    /// **The Save as form, up**, its field holding nothing: a multitrack is
    /// named by where it is written.
    fn open_save_as(&mut self) -> (Option<String>, Vec<Correction>) {
        if !self.saves {
            return (Some("this window writes no file".into()), Vec::new());
        }
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some("this window has no dialogs".into()), Vec::new());
        }
        let shown = self.dialogs.open(dialogs::Form::SaveAs, Default::default());
        (None, crate::forms::corrections(shown))
    }

    /// **Whether `event` is said by one of the window's forms**: its
    /// dialogs or its close form, which answer with no multitrack open.
    pub(crate) fn holds_form(&self, event: &Event) -> bool {
        let Some(widget) = event.args.first().and_then(Value::as_i64) else {
            return false;
        };
        self.close_form.is_some_and(|ids| ids.contains(widget))
            || self.dialogs.name(widget).is_some()
    }

    /// **The close form, up for `leaving`**, or why it cannot be: a window
    /// with no form to ask in stays as it is.
    fn ask_with_form(&mut self, leaving: Leaving) -> (Option<String>, Vec<Correction>) {
        let Some(ids) = self.close_form else {
            return (
                Some(
                    "this window has changes that are not saved, and no form to ask about them"
                        .into(),
                ),
                Vec::new(),
            );
        };
        self.leaving = Some(leaving);
        (None, crate::closing::shown(&ids, true))
    }

    /// **The Open form, up**: the host's file dialog, where the hand last
    /// left it.
    fn open_file_form(&mut self) -> (Option<String>, Vec<Correction>) {
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some("this window has no dialogs".into()), Vec::new());
        }
        let shown = self.dialogs.open(dialogs::Form::Open, Default::default());
        (None, crate::forms::corrections(shown))
    }

    /// **What a widget of the dialogs said**: the file dialog cancelled, or
    /// what it chose -- the path the multitrack is saved under, which the
    /// outcome names for the holder to write, or the multitrack to open, which
    /// is opened as File > Open opens it.
    fn form_event(
        &mut self,
        name: &str,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        use crate::forms::Said;
        let Some(said) = self.dialogs.read(name, tag, values) else {
            return (None, Vec::new());
        };
        let Some(open) = self.dialogs.up().cloned() else {
            return (None, Vec::new());
        };
        match said {
            // another name, which keeps both files
            Said::Apart if matches!(open.form, dialogs::Form::Over | dialogs::Form::Changed) => {
                self.open_save_as()
            }
            // the file another program changed, read again over this
            // window's work
            Said::Accept if open.form == dialogs::Form::Changed => {
                if let Some(path) = self.file().path.clone() {
                    Converse::read_changed(self, &path, out);
                }
                (None, crate::forms::corrections(self.dialogs.hide()))
            }
            Said::Accept if open.form == dialogs::Form::Over => {
                out.save = true;
                self.go_on(out);
                (None, crate::forms::corrections(self.dialogs.hide()))
            }
            Said::Cancel | Said::Apart => {
                self.importing = None;
                self.rendering = None;
                self.leaving = None;
                (None, crate::forms::corrections(self.dialogs.hide()))
            }
            Said::Accept if open.form == dialogs::Form::Open => self.open_chosen(open.paths(), out),
            // a verb over the boxes held, its numbers answered
            Said::Accept if matches!(open.form, dialogs::Form::Repeat | dialogs::Form::Strip) => {
                let hidden = crate::forms::corrections(self.dialogs.hide());
                let (tag, args) = region_verbs::answered(&open);
                let widget = self.window.map_or(-1, i64::from);
                let (reason, mut corrections) = self
                    .region_verb(widget, tag, &args, out)
                    .unwrap_or_default();
                corrections.splice(0..0, hidden);
                (reason, corrections)
            }
            Said::Accept
                if matches!(
                    open.form,
                    dialogs::Form::RecordInputs
                        | dialogs::Form::SaveTemplate
                        | dialogs::Form::OpenTemplate
                ) =>
            {
                self.timeline_answered(&open, out)
            }
            Said::Accept
                if matches!(
                    open.form,
                    dialogs::Form::Render | dialogs::Form::RenderFile | dialogs::Form::RenderFolder
                ) =>
            {
                self.render_answered(&open, out)
            }
            Said::Accept
                if matches!(
                    open.form,
                    dialogs::Form::ImportAudio
                        | dialogs::Form::ImportMidi
                        | dialogs::Form::AudioOptions
                        | dialogs::Form::MidiOptions
                ) =>
            {
                self.import_answered(&open, out)
            }
            Said::Accept => {
                let path = open.path();
                let hidden = crate::forms::corrections(self.dialogs.hide());
                let Some(path) = path else {
                    return (Some("a multitrack is saved under a path".into()), hidden);
                };
                out.save_as = Some(path);
                self.go_on(out);
                (None, hidden)
            }
            _ => (None, Vec::new()),
        }
    }

    /// **The multitrack chosen in the Open form, opened**: the form goes down
    /// and the window's multitrack changes, asking first when it has unsaved
    /// work. With none chosen the form stays up and says so.
    fn open_chosen(
        &mut self,
        paths: &[String],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let Some(path) = paths.first().cloned() else {
            return (Some("select a multitrack to open".into()), Vec::new());
        };
        let mut corrections = crate::forms::corrections(self.dialogs.hide());
        let (reason, asked) = crate::closing::change_file(self, FileChange::Open(path), out);
        corrections.extend(asked);
        (reason, corrections)
    }

    /// **File > Import, asked**: the host's chooser up for the files, the
    /// track the first lands on kept until they are chosen.
    fn ask_import(
        &mut self,
        kind: super::import::Kind,
        track: Option<u64>,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.has_document() {
            return (Some("no file is open".into()), Vec::new());
        }
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some("this window has no dialogs".into()), Vec::new());
        }
        self.importing = Some((kind, track, Vec::new()));
        let form = match kind {
            super::import::Kind::Audio => dialogs::Form::ImportAudio,
            super::import::Kind::Midi => dialogs::Form::ImportMidi,
        };
        let shown = self.dialogs.open(form, Default::default());
        (None, crate::forms::corrections(shown))
    }

    /// **An import's form answered**: the files chosen, and then what to do
    /// with them asked -- of sound files only where the multitrack has a
    /// folder to copy into -- or, with that answered too, the import handed
    /// to the holder.
    fn import_answered(
        &mut self,
        open: &crate::forms::Open<dialogs::Form>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        use super::import::{Kind, Request};
        let Some((kind, track, mut paths)) = self.importing.take() else {
            return (None, crate::forms::corrections(self.dialogs.hide()));
        };
        let options = match open.form {
            dialogs::Form::ImportAudio | dialogs::Form::ImportMidi => {
                if open.paths().is_empty() {
                    self.importing = Some((kind, track, paths));
                    return (Some("select the files to import".into()), Vec::new());
                }
                paths = open.paths().to_vec();
                match kind {
                    Kind::Audio if !self.untitled => Some((
                        dialogs::Form::AudioOptions,
                        [
                            (dialogs::FILES, dialogs::REFERENCED),
                            (dialogs::PLACE, dialogs::ON_TRACKS),
                        ]
                        .as_slice(),
                    )),
                    Kind::Audio => None,
                    Kind::Midi => Some((dialogs::Form::MidiOptions, [].as_slice())),
                }
            }
            _ => None,
        };
        if let Some((form, values)) = options {
            let mut values: std::collections::BTreeMap<String, String> = values
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect();
            if form == dialogs::Form::MidiOptions {
                // the file's map where the multitrack has nothing to keep
                let empty = self.multitrack().regions().next().is_none();
                values.insert(dialogs::TRACKS.into(), dialogs::SPLIT.into());
                let tempo = if empty {
                    dialogs::FILE_TEMPO
                } else {
                    dialogs::KEEP_TEMPO
                };
                values.insert(dialogs::TEMPO.into(), tempo.into());
            }
            self.importing = Some((kind, track, paths));
            let shown = self.dialogs.open(form, values);
            return (None, crate::forms::corrections(shown));
        }
        let hidden = crate::forms::corrections(self.dialogs.hide());
        out.import = Some(Request {
            kind,
            paths,
            at: Some(self.cursor),
            track,
            copy: open.form == dialogs::Form::AudioOptions
                && open.value(dialogs::FILES) == dialogs::COPIED,
            split: open.form != dialogs::Form::MidiOptions
                || open.value(dialogs::TRACKS) != dialogs::WHOLE,
            tempo: (open.form == dialogs::Form::MidiOptions)
                .then(|| open.value(dialogs::TEMPO) == dialogs::FILE_TEMPO),
            place: open.form != dialogs::Form::AudioOptions
                || open.value(dialogs::PLACE) != dialogs::SOURCES_ONLY,
        });
        (None, hidden)
    }

    /// Whether an import's forms are asking.
    pub fn importing(&self) -> bool {
        self.importing.is_some()
    }

    /// **The window's working folder**, where the peaks of what an
    /// untitled multitrack reads are kept; none for a window opened without
    /// one.
    pub fn workspace(&self) -> Option<&str> {
        self.workspace.as_deref()
    }

    /// **The project its host is in**, which is where a multitrack with no
    /// file yet keeps what it makes; none outside one.
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// **Where what the window makes goes**: the folder of the file it is
    /// saved to (or will be), or for one with no file yet the project its
    /// host is in; none outside either. Where an import copies its files and
    /// a render writes its sources.
    pub(crate) fn made_place(&self) -> Option<super::sources::Place> {
        let file = self.file();
        let saved_at = match (&file.save_to, &file.path) {
            (Some(Some(path)), _) | (None, Some(path)) => Some(path.clone()),
            _ => None,
        };
        match saved_at {
            Some(path) => Some(super::sources::Place::of(&path)),
            None => super::sources::Place::untitled(self.project()),
        }
    }

    /// **Every source the window knows**: the multitrack's and the table's,
    /// what a new source is minted past -- a source nothing windows any
    /// more may still be held by an undo.
    pub fn known_sources(&self) -> Vec<SourceId> {
        let mut known: Vec<SourceId> = self.doc.sources.keys().copied().collect();
        known.extend(self.doc.takes.keys().copied());
        known.extend(self.doc.segments.keys().copied());
        known.extend(self.doc.sequences.keys().copied());
        if let Some(doc) = &self.file().doc {
            known.extend(doc.sources.keys().copied());
        }
        known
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

    /// The transport row's ids, learned after the window opened -- what a client
    /// that numbers id-less widgets on the way out hands back, or a host that
    /// numbered them for the window it draws again: a row that was drawn
    /// unnumbered is drawn with them from then on.
    pub fn set_controls(&mut self, ids: Option<TransportIds>) {
        self.controls = ids;
        if let (Some(ids), Transport::Unnumbered) = (ids, self.transport) {
            self.transport = Transport::Numbered(ids);
        }
    }

    /// The transport row's ids, once they are known.
    pub fn controls(&self) -> Option<TransportIds> {
        self.controls
    }

    /// The multitrack, held while the guard lives.
    pub fn multitrack(&self) -> std::sync::MutexGuard<'_, Multitrack> {
        self.doc
            .multitrack
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The multitrack as it is shared: what a handle opened over this editor's
    /// structure holds.
    pub fn shared(&self) -> super::Shared {
        self.doc.multitrack.clone()
    }

    /// Replaces the multitrack -- a caller that edited it by a route that was not a
    /// turn of this editor.
    pub fn set_multitrack(&mut self, multitrack: Multitrack) {
        *self.multitrack() = multitrack;
    }

    /// File facts retained with the active multitrack.
    pub(crate) fn file(&self) -> &WindowFile {
        &self.doc.file
    }
    pub(crate) fn file_mut(&mut self) -> &mut WindowFile {
        &mut self.doc.file
    }

    /// Capture the current multitrack, source table and shared sequences.
    pub(crate) fn document_snapshot(&self) -> crate::multitrack::file::MultitrackFile {
        self.doc.snapshot()
    }

    pub(crate) fn file_snapshot(&self) -> super::operations::Snapshot {
        self.doc.file_snapshot()
    }

    /// **The multitrack's confirmed checkpoint**: what it was last opened or
    /// saved as, or none.
    pub(crate) fn set_checkpoint(
        &mut self,
        saved: Option<crate::multitrack::file::MultitrackFile>,
    ) {
        self.doc.file.saved = saved;
        self.checkpoint += 1;
    }

    /// **Whether there is unsaved work**, read at the context's `version`:
    /// [`unsaved_contents`] again only when something it reads may have
    /// moved (the context, the multitrack, its file, the checkpoint),
    /// and its last answer otherwise. A window asks at every event, and
    /// building the multitrack to compare it is not a pointer's cost.
    ///
    /// [`unsaved_contents`]: Self::unsaved_contents
    pub(crate) fn unsaved_at(&self, version: i64) -> bool {
        let key = DirtyKey {
            version,
            multitrack: self.multitrack().version,
            doc: self.doc.id,
            checkpoint: self.checkpoint,
        };
        if let Some((read, dirty)) = self.dirty.get()
            && read == key
        {
            return dirty;
        }
        let dirty = self.unsaved_contents();
        self.dirty.set(Some((key, dirty)));
        dirty
    }

    /// Whether contents differ from the confirmed checkpoint. Revision
    /// counters and event-id watermarks advance through undo as well; they
    /// invalidate readers but do not make restored contents dirty.
    pub(crate) fn unsaved_contents(&self) -> bool {
        let Some(saved) = &self.file().saved else {
            return false;
        };
        let mut current = self.document_snapshot();
        // how the window looks at the multitrack is no edit
        current.views.clone_from(&saved.views);
        current.multitrack.version = saved.multitrack.version;
        current.document.version = saved.document.version;
        for (id, source) in &mut current.sources {
            use clausters_document::file::Location;
            if let Location::Events { sequence } = &mut source.location
                && let Some(clausters_document::file::Source {
                    location: Location::Events { sequence: previous },
                    ..
                }) = saved.sources.get(id)
            {
                sequence.next_id = previous.next_id;
            }
        }
        current != *saved
    }

    /// **What the client that opened the window is handed when it goes**:
    /// the multitrack the window shows, or `null` with none.
    pub(crate) fn closing_snapshot(&self) -> Value {
        if self.has_document() {
            serde_json::to_value(self.file_snapshot()).unwrap_or(Value::Null)
        } else {
            Value::Null
        }
    }

    /// The active multitrack binding, independent of the conversation version.
    pub(crate) fn document_binding(&self) -> i64 {
        self.doc.id
    }

    /// Retire pending results without freeing the retained multitrack.
    pub(crate) fn invalidate_document_binding(&mut self) {
        self.displayed_document = None;
        self.binding_generation += 1;
    }

    pub(crate) fn binding_generation(&self) -> u64 {
        self.binding_generation
    }

    /// **A new multitrack in the window**, with an identity of its own: the
    /// one it showed, if any, is let go and answered, for its order to be
    /// closed and its holder to be handed what the window left it as. One
    /// multitrack file per window: nothing keeps the one let go.
    pub(crate) fn replace_document_binding(&mut self) -> Option<Released> {
        // where the one it replaces saved is that one's: a new multitrack
        // saves by its own path, or asks for one
        let next = DocumentState::new(self.next_document, super::shared(Multitrack::new()));
        self.next_document += 1;
        let previous = std::mem::replace(&mut self.doc, next);
        let released = self.document_open.then(|| Released {
            id: previous.id,
            snapshot: previous.file_snapshot(),
        });
        self.document_open = true;
        self.binding_generation += 1;
        self.displayed_document = Some(self.doc.id);
        released
    }

    /// The title its window was opened with.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Whether this window has a multitrack, including a new, empty one.
    pub fn has_document(&self) -> bool {
        self.document_open
    }

    /// Whether object work belongs to the multitrack this window displays.
    pub(crate) fn observes_document(&self) -> bool {
        self.document_open && self.displayed_document == Some(self.doc.id)
    }

    /// **The window left with no multitrack**: the one it showed is let go,
    /// as [`replace_document_binding`] lets it go.
    ///
    /// [`replace_document_binding`]: Self::replace_document_binding
    pub(crate) fn unbind_document(&mut self) -> Option<Released> {
        if !self.document_open {
            return None;
        }
        let released = self.replace_document_binding();
        self.document_open = false;
        self.displayed_document = None;
        self.cursor = 0.0;
        self.range = None;
        self.told = None;
        released
    }

    /// A transition invalidates content events drawn for the previous binding.
    pub(crate) fn binding_changed(&mut self, version: i64) {
        self.conversation.raise_floor(version);
        self.cursor = 0.0;
        self.range = None;
        self.told = None;
    }

    /// **Work on multitrack `id`**, when it is the one the window holds: a
    /// history leg or a reply naming a multitrack the window let go of
    /// reaches nothing.
    pub(crate) fn over_document<R>(
        &mut self,
        id: i64,
        apply: impl FnOnce(&mut Self) -> R,
    ) -> Option<R> {
        (self.document_open && self.doc.id == id).then(|| apply(self))
    }

    /// **The joins a caller holds**, by source -- the segments each is made
    /// of, added to the ones this editor minted itself: what a standalone host
    /// opening a multitrack with joins in it hands over.
    pub fn set_segments(
        &mut self,
        segments: HashMap<SourceId, Vec<clausters_document::file::Part>>,
    ) {
        for id in segments.keys() {
            self.number_join(*id);
        }
        self.doc.segments.extend(segments);
    }

    /// **Names a join by its own id**, as a take is named, where the
    /// application draws the takes from their files: its boxes name it by
    /// that number, and the window draws it from its list ([`Self::lists`]).
    fn number_join(&mut self, id: SourceId) {
        if !self.doc.takes.is_empty() {
            self.doc.sources.entry(id).or_insert(id.0 as i64);
        }
    }

    /// **Remembers the segments a minted join is made of**, so a join over a
    /// box that windows it reads through to its takes.
    fn learn(&mut self, minted: &Value) {
        let Ok(made) = serde_json::from_value::<clausters_document::multitrack::edit::MintedSource>(
            minted.clone(),
        ) else {
            return;
        };
        if let clausters_document::file::Location::Segments { parts } = made.source.location {
            self.number_join(made.id);
            self.doc.segments.insert(made.id, parts);
        }
    }

    /// **What an entry recorded apart from a gesture mints and names**, as
    /// [`Self::edited`] takes it for one: each source a leg mints learned,
    /// before the legs say which joins they hold.
    pub(crate) fn hold_joins(&mut self, record: &mut Record) {
        for leg in &mut record.legs {
            let forward = leg.forward.get("edit").unwrap_or(&leg.forward).clone();
            if let Some(source) = minted(&forward) {
                self.learn(&source);
            }
            leg.holds_forward = self.joins_named(&forward);
            leg.holds_backward = self.joins_named(&leg.backward);
        }
    }

    /// **The joins an edit names**: the sources `payload` makes something read
    /// that are joins this editor knows. What a leg holds, so a join stays
    /// while an undo or a redo can still name it and comes back to be freed
    /// once none can. A take is not one of them: it is the multitrack's, loaded
    /// from a file, and outlives every edit over it.
    pub(crate) fn joins_named(&self, payload: &Value) -> Vec<u64> {
        clausters_document::multitrack::edit::intent_of(&Opaque(payload.clone()))
            .map(|intent| self.joins_in_intent(&intent))
            .unwrap_or_default()
    }

    /// Joins held by a decoded intent, before it becomes a history payload.
    pub(crate) fn joins_in_intent(&self, intent: &MultitrackIntent) -> Vec<u64> {
        intent
            .sources()
            .into_iter()
            .filter(|source| self.doc.segments.contains_key(source))
            .map(|source| source.0)
            .collect()
    }

    /// Whether `source` is a join this editor knows: one it minted, or one a
    /// multitrack it was opened with held.
    pub fn is_join(&self, source: SourceId) -> bool {
        self.doc.segments.contains_key(&source)
    }

    /// **The joins the multitrack reads now**: what a released join is checked
    /// against before it is freed, since a region still windowing it is a
    /// root the history does not know about.
    pub fn joins_read(&self) -> Vec<SourceId> {
        self.multitrack()
            .regions()
            .filter_map(|region| region.content.source())
            .filter(|source| self.doc.segments.contains_key(source))
            .collect()
    }

    /// **Forgets a join** nothing reaches any more: it leaves the editor's
    /// table with its segments, so a later edit cannot read through it.
    pub fn forget_join(&mut self, source: SourceId) {
        self.doc.segments.remove(&source);
        self.doc.sources.remove(&source);
        self.doc.lengths.remove(&source);
    }

    /// **How each sequence read from a file was read.**
    pub(crate) fn document_read(&self) -> HashMap<SourceId, super::sequences::Read> {
        self.doc.read.clone()
    }

    /// The sequences the multitrack opened read from their files.
    pub(crate) fn set_read(&mut self, read: HashMap<SourceId, super::sequences::Read>) {
        self.doc.read = read;
    }

    /// **Source `source` is read from a file now**, as `read` says: a
    /// save wrote it there.
    pub(crate) fn read_from(&mut self, source: SourceId, read: super::sequences::Read) {
        self.doc.read.insert(source, read);
    }

    /// **Binds source `source` to a sequence** the caller shares: a region
    /// over that source draws the sequence's notes, as it stands when drawn.
    pub fn bind_sequence(&mut self, source: SourceId, sequence: crate::notes::Shared) {
        self.doc.sequences.insert(source, sequence);
    }

    /// **The sequence the box of `region` reads**, by its source, when the
    /// box is one of notes: what its roll opens over, from a double click or
    /// from a client's `roll`.
    pub fn roll_source(&self, region: &str) -> Option<u64> {
        clausters_document::multitrack::picture::boxes(&self.multitrack())
            .into_iter()
            .find(|b| b.region.0.to_string() == region)
            .and_then(|b| b.source)
            .filter(|source| self.doc.sequences.contains_key(source))
            .map(|source| source.0)
    }

    /// The sequence bound to `source`, when one is.
    pub fn sequence(&self, source: SourceId) -> Option<&crate::notes::Shared> {
        self.doc.sequences.get(&source)
    }

    /// **What each take is on disk**: the files the application reads the
    /// tracks' regions from, by source.
    pub fn set_takes(&mut self, takes: HashMap<SourceId, clausters_document::parts::TakeFile>) {
        // a take is drawn from its file, named by its own id
        for (id, file) in &takes {
            self.doc.sources.insert(*id, id.0 as i64);
            self.doc.lengths.insert(*id, file.frames);
        }
        self.doc.takes = takes;
    }

    /// **The takes the window draws from their files**: each take's file and
    /// its peaks, and each join's parts over the takes' files, as the
    /// `segments` list a signal element draws, by the number its boxes name
    /// it by; `None` while the application resolved none.
    ///
    /// A join is a take like any other here: the audio editor's view of a
    /// list of parts, read from the files of the takes it is made of. One
    /// whose takes are not all resolved is left out, and its boxes draw
    /// their frames and nothing in them until they are.
    pub fn lists(&self) -> Option<Value> {
        use clausters_document::file::Part;
        if self.doc.takes.is_empty() {
            return None;
        }
        let files: crate::audio::editor::sources::Sources = self
            .doc
            .takes
            .iter()
            .map(|(id, file)| {
                (
                    *id,
                    crate::audio::editor::sources::FileSource {
                        path: file.path.to_string(),
                        peaks: file.peaks.as_deref().unwrap_or_default().to_string(),
                        frames: file.frames,
                        channels: file.channels,
                        rate: file.rate,
                        render: false,
                    },
                )
            })
            .collect();
        // a part with no range reads its take whole, as a list's part names
        // its span of the file
        let spanned = |part: &Part| {
            let mut part = part.clone();
            if part.source.range.is_none() {
                let frames = self
                    .doc
                    .takes
                    .get(&part.source.source)
                    .map_or(0, |t| t.frames);
                part.source.range = Some(clausters_document::Range {
                    start: 0,
                    end: frames,
                });
            }
            part
        };
        let whole = |id: &SourceId, _: &clausters_document::parts::TakeFile| {
            vec![spanned(&Part {
                source: clausters_document::SourceRef {
                    source: *id,
                    lifetime: clausters_document::Lifetime::External,
                    generation: 0,
                    range: None,
                },
                fade_in: 0,
                fade_out: 0,
                fade_in_shape: Default::default(),
                fade_out_shape: Default::default(),
                channels: None,
            })]
        };
        let mut lists: Map<String, Value> = self
            .doc
            .takes
            .iter()
            .map(|(id, file)| {
                let list = crate::audio::editor::sources::wire_list(
                    &whole(id, file),
                    &files,
                    file.channels.max(1),
                    file.rate,
                );
                (id.0.to_string(), list)
            })
            .collect();
        for (id, parts) in &self.doc.segments {
            let mut takes = parts.iter().map(|p| self.doc.takes.get(&p.source.source));
            if takes.clone().any(|t| t.is_none()) {
                continue;
            }
            let Some(Some(first)) = takes.next() else {
                continue;
            };
            let channels = parts
                .iter()
                .filter_map(|p| self.doc.takes.get(&p.source.source))
                .map(|t| t.channels)
                .max()
                .unwrap_or(1);
            let parts: Vec<Part> = parts.iter().map(spanned).collect();
            lists.insert(
                id.0.to_string(),
                crate::audio::editor::sources::wire_list(
                    &parts,
                    &files,
                    channels.max(1),
                    first.rate,
                ),
            );
        }
        Some(Value::Object(lists))
    }

    /// **The time stamp of the take `source`**, as an import read it from
    /// its file ([`super::import::File::stamp`]).
    pub fn set_stamp(&mut self, source: SourceId, stamp: f64) {
        self.doc.stamps.insert(source, stamp);
    }

    /// One take's file, resolved again (its peaks measured).
    pub fn set_take(&mut self, source: SourceId, file: clausters_document::parts::TakeFile) {
        self.doc.sources.insert(source, source.0 as i64);
        self.doc.lengths.insert(source, file.frames);
        self.doc.takes.insert(source, file);
    }

    /// **What the window holds of each source**: its buffer, its length,
    /// a join's parts and a sequence, as a reading of the multitrack asks
    /// them.
    pub(crate) fn sources_table(&self) -> impl projection::Buffers + '_ {
        Table {
            buffers: &self.doc.sources,
            lengths: &self.doc.lengths,
            segments: &self.doc.segments,
            sequences: &self.doc.sequences,
        }
    }

    /// The rate the window's axis counts frames at.
    pub(crate) fn rate(&self) -> f64 {
        self.rate
    }

    /// **What the window's status bar says of the multitrack**: the rate it
    /// runs at, and the bit depth of the files it writes of its own (a
    /// decoded import, a render in place), which is the depth its sources
    /// are processed in.
    pub fn status_items(&self) -> Value {
        let mut items = vec![crate::chrome::rate_fact(self.rate)];
        items.extend(crate::chrome::depth_fact(crate::kinds::FLOAT));
        Value::Array(items)
    }

    /// The parts a join this editor knows is made of.
    pub fn segments_of(&self, source: SourceId) -> Option<Vec<clausters_document::file::Part>> {
        self.doc.segments.get(&source).cloned()
    }

    /// The file a take is, when the application resolved it.
    pub fn take(&self, source: SourceId) -> Option<&clausters_document::parts::TakeFile> {
        self.doc.takes.get(&source)
    }

    /// Every take the application resolved, by its source.
    pub fn takes(&self) -> impl Iterator<Item = (SourceId, &clausters_document::parts::TakeFile)> {
        self.doc.takes.iter().map(|(id, file)| (*id, file))
    }

    /// **What the tracks' readers read**: each source's shape, and what it
    /// is -- a take's file, or a join's parts over takes' files, read back to
    /// back at the rate of its first part's take. A join over a take the
    /// application has not resolved is left out, and so are the regions over
    /// it.
    pub fn read_sources(
        &self,
    ) -> (
        HashMap<SourceId, clausters_document::multitrack::read::SourceShape>,
        std::collections::BTreeMap<SourceId, clausters_document::multitrack::read::PlacedSource>,
    ) {
        use clausters_document::multitrack::read::PlacedSource;
        use clausters_document::multitrack::read::SourceShape;
        use clausters_document::parts::{FileList, Rates, Tree};
        let mut shapes = HashMap::new();
        let mut sources = std::collections::BTreeMap::new();
        for (id, file) in &self.doc.takes {
            shapes.insert(
                *id,
                SourceShape {
                    channels: file.channels as usize,
                    frames: file.frames,
                    rate: file.rate,
                },
            );
            sources.insert(*id, PlacedSource::File(file.clone()));
        }
        for (id, parts) in &self.doc.segments {
            let files: Option<std::collections::BTreeMap<SourceId, _>> = parts
                .iter()
                .map(|part| {
                    let source = part.source.source;
                    self.doc
                        .takes
                        .get(&source)
                        .map(|file| (source, file.clone()))
                })
                .collect();
            let Some(files) = files else {
                continue;
            };
            let Some(first) = parts.first().and_then(|p| files.get(&p.source.source)) else {
                continue;
            };
            let rate = first.rate;
            let channels = files.values().map(|f| f.channels).max().unwrap_or(1);
            let rates: std::collections::BTreeMap<SourceId, f64> =
                files.iter().map(|(id, f)| (*id, f.rate)).collect();
            let Ok(tree) = Tree::from_parts(
                parts,
                &Rates {
                    join: rate,
                    of: &rates,
                },
            ) else {
                continue;
            };
            let frames = tree.frames();
            shapes.insert(
                *id,
                SourceShape {
                    channels: channels as usize,
                    frames,
                    rate,
                },
            );
            sources.insert(
                *id,
                PlacedSource::Parts(FileList {
                    channels,
                    rate,
                    tree,
                    files: std::sync::Arc::new(files),
                }),
            );
        }
        (shapes, sources)
    }

    /// Which buffer each source was read into.
    pub fn set_sources(&mut self, sources: HashMap<SourceId, i64>) {
        self.doc.sources = sources;
    }

    /// How many frames each take holds. A take left out is one whose length
    /// is not known, and a join over it is not checked against it.
    pub fn set_lengths(&mut self, lengths: HashMap<SourceId, u64>) {
        self.doc.lengths = lengths;
    }

    /// Where each track's meters are read from, as last told.
    pub fn meters(&self) -> &[Meter] {
        &self.meters
    }

    /// Where each track's meters are read from.
    pub fn set_meters(&mut self, meters: Vec<Meter>) {
        self.meters = meters;
    }

    /// **Where the master's loudness is read from**: the momentary and the
    /// short-term readings, in LUFS; `None` for a master that has none.
    pub fn set_loudness(&mut self, bus: Option<i32>) {
        self.loudness = bus;
    }

    /// The position cursor, in seconds.
    pub fn cursor(&self) -> f64 {
        self.cursor
    }

    pub(super) fn set_range(&mut self, span: Option<(f64, f64)>) {
        self.range = span;
    }

    /// **The policies the window passes**, its overlap read as the verbs
    /// will read it: the multitrack's default where the window states none.
    pub fn policies(&self) -> clausters_document::multitrack::area::Policies {
        let mut policies = self.policies;
        policies.overlap = Some(policies.overlap(&self.multitrack()));
        policies
    }

    /// **The area a verb with no box held acts on**: the time range swept
    /// on the ruler, over every lane of every track. `None` with no range.
    pub fn area(&self) -> Option<clausters_document::multitrack::area::Area> {
        use clausters_document::multitrack::{Span, area::Area};
        use clausters_document::timebase::Second;
        let (start, end) = self.range.filter(|(a, b)| b > a)?;
        let span = Span::new(Second(start), Second(end));
        Some(Area::range(&self.multitrack(), span, &[]))
    }

    /// The time range a sweep left, `[start, end]` in seconds.
    pub fn range(&self) -> Option<(f64, f64)> {
        self.range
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

    /// **Turns the snap-to-grid switch on or off.** The window's own, like
    /// its grid: what it changes is where the next drag lands.
    pub fn set_snap(&mut self, on: bool) {
        self.snap = on;
    }

    /// Places the position cursor, in seconds -- a caller's own verb, like a
    /// rewind.
    pub fn set_cursor(&mut self, secs: f64) {
        self.cursor = secs.max(0.0);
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
                        | crate::notes::editor::SNAP_VERB
                        | GRID_RELATIVE_VERB
                        | VIEW_WAVE_VERB
                        | VIEW_SPECTROGRAM_VERB
                        | IMPORT_AUDIO_VERB
                        | IMPORT_MIDI_VERB
                        | ANALYZE_VERB
                )
                || crate::panels::asked(tag).is_some()
                || EFFECTS_VERBS.contains(&tag)
                || tag == parameters::PLUGIN_MOVED
                || MIXER_VERBS.contains(&tag)
                || LINK_VERBS.contains(&tag)
                || RENDER_VERBS.contains(&tag)
                || TIMELINE_VERBS.contains(&tag)
                || crate::ruler::Unit::of_verb(tag).is_some()
                || crate::follow::Follow::of_verb(tag).is_some()
                || policy::is_verb(tag)
                || region_verbs::is_verb(tag))
    }

    /// **Rewind**: the position cursor back at the top, and a stopped
    /// transport cued there. The cursor's own verb, not the transport's -- it is
    /// where the next play starts, and stop goes back to it rather than to the
    /// top.
    pub fn rewind(&mut self, version: i64) -> Outcome {
        let mut out = Outcome {
            turn: Kind::Route,
            version,
            ..Outcome::default()
        };
        let corrections = self.rewound(&mut out);
        out.answer = Some(conversation::answer(0, version, None, corrections));
        out
    }

    /// **Play, or pause where it stands.**
    pub fn toggle(&self, version: i64) -> Outcome {
        Outcome {
            turn: Kind::Route,
            version,
            transport: Some(TransportVerb::Toggle),
            ..Outcome::default()
        }
    }

    /// **Halt and go back to the mark.**
    pub fn stop(&self, version: i64) -> Outcome {
        Outcome {
            turn: Kind::Route,
            version,
            transport: Some(self.stopped()),
            ..Outcome::default()
        }
    }

    /// **What the clock reads** with the multitrack at `position` seconds.
    pub fn clock(&self, position: f64) -> String {
        format!("{position:8.3} s   of {:.3} s", self.multitrack().end().0)
    }

    /// **The window**, composed around the multitrack's widget and ruler ids, which
    /// are the ones a hand's gestures come back on.
    pub fn window(&mut self, widget: i32, ruler: i32) -> Value {
        self.widget = Some(widget);
        self.ruler = Some(ruler);
        let held = self.dialogs.dialogs(dialogs::forms());
        let mut def = self.composed(widget, ruler, held.as_deref(), super::window);
        def["params"] = Value::Array(self.declared());
        for (key, value) in self.own_props() {
            set_on(&mut def, widget, &key, &value);
        }
        self.compose_panels(&mut def, widget, ruler);
        self.remember_names();
        // what the file kept of the window, handed back to it
        if !self.file().handed.is_empty()
            && let Some(root) = def.as_object_mut()
        {
            root.insert("kept".into(), Value::Object(self.file().handed.clone()));
        }
        def
    }

    /// **Everything `widget` should be drawing**, for a correction: the
    /// [`picture`](Self::picture), and the names it tells the host the rows,
    /// the boxes and the curves are called, kept as told.
    pub fn props(&mut self, widget: i32) -> Map<String, Value> {
        let props = self.picture(widget);
        if self.ruler != Some(widget) {
            self.remember_names();
        }
        props
    }

    /// **Everything `widget` should be drawing**, with nothing kept of having
    /// said it: what a holder that redraws the window itself reads, while the
    /// names it tells stay this editor's to settle ([`settle`](Self::settle)).
    pub fn picture(&self, widget: i32) -> Map<String, Value> {
        let (multitrack, ruler) = (
            self.widget.unwrap_or(widget),
            self.ruler.unwrap_or(i32::MIN),
        );
        let mut props = self.composed(multitrack, ruler, None, |w| super::props(w, widget));
        if widget == multitrack && !props.is_empty() {
            props.extend(self.own_props());
        }
        props
    }

    /// **What the multitrack widget draws that is this window's own** and
    /// not the projection's: one list for the window defined and for every
    /// correction, so a window defined again (a panel shown) draws what the
    /// corrections said.
    fn own_props(&self) -> Map<String, Value> {
        let mut props = Map::new();
        // how a box of samples is drawn: its take's waveform or spectrogram
        props.insert("view".into(), json!(self.samples_view));
        // The time range is drawn where the hand sweeps one, so a span set
        // from the client shows as the band a sweep leaves.
        let (start, len) = self
            .range
            .map_or((0.0, 0.0), |(a, b)| (a * self.rate, (b - a) * self.rate));
        props.insert("sel_start".into(), json!(start));
        props.insert("sel_len".into(), json!(len));
        if let Some(lists) = self.lists() {
            props.insert("lists".into(), lists);
        }
        // the effects' controls a curve may drive, which only the
        // catalog knows
        props.insert("fx_ports".into(), self.fx_ports());
        // the folders this window folds, which offers every folder the
        // toggle
        props.insert("folded".into(), json!(self.folded_names()));
        props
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

    /// **What a history step is put back to** when another structure of the
    /// same step refuses it: the multitrack and the joins this editor knows.
    pub(crate) fn before_step(&self) -> Kept {
        Kept(self.multitrack().clone(), self.doc.segments.clone())
    }

    /// Puts back what [`before_step`](Self::before_step) kept.
    pub(crate) fn put_back(&mut self, kept: Kept) {
        *self.multitrack() = kept.0;
        self.doc.segments = kept.1;
    }

    /// **One payload of a history step**, applied to the multitrack -- the inverse
    /// of an edit this editor recorded, or the edit again.
    pub fn apply(&mut self, payload: &Value) -> Applied {
        self.gestures.interrupted();
        let mut out = Applied {
            minted: minted(payload),
            ..Applied::default()
        };
        if let Some(source) = &out.minted {
            self.learn(source);
        }
        if let Some((true, _)) = self.edit(payload) {
            out.applied = true;
        }
        out
    }

    /// **The payloads of one history step, as one**: all of them or none,
    /// through the same door a gesture lands by (`domain::land_multitrack`), so
    /// an undo never leaves a multitrack half of the way back. One [`Applied`]
    /// per payload that moved anything; none when the step was refused. With
    /// them what it reaches, for [`walked`](Self::walked) to say.
    pub(crate) fn apply_step(&mut self, payloads: &[Value]) -> (Vec<Applied>, Walked) {
        self.gestures.interrupted();
        let loads: Vec<Opaque> = payloads.iter().cloned().map(Opaque).collect();
        let reach = self.reach_of(loads.iter());
        let shown = (!reach.picture).then(|| self.shown(Drawn::Owner, reach));
        let gesture = domain::land_multitrack(&mut self.multitrack(), &loads);
        // what a snap made of it is only known once it landed
        let reach = reach.with(self.reach_of(gesture.pairs.iter().map(|pair| &pair.forward)));
        let applied = gesture
            .pairs
            .iter()
            .map(|pair| {
                let minted = minted(&pair.forward.0);
                if let Some(source) = &minted {
                    self.learn(source);
                }
                Applied {
                    applied: true,
                    minted,
                }
            })
            .collect();
        (applied, Walked { reach, shown })
    }

    /// **What the window is corrected with after a step**, as
    /// [`apply_step`](Self::apply_step) left it: the few props that moved, or
    /// the whole of it ([`resync_all`](Self::resync_all)) where the step
    /// reached its picture.
    pub(crate) fn walked(&mut self, walked: Walked, version: i64) -> Answer {
        match walked.shown {
            Some(shown) if !walked.reach.picture => {
                let corrections = self.moved_since(shown, Drawn::Owner, walked.reach);
                conversation::answer(0, version, None, corrections)
            }
            _ => self.resync_all(version),
        }
    }

    /// **Every widget of the window, corrected**, with nothing to retire -- what
    /// a history step leaves behind, and what a second window over the multitrack
    /// is told when this one edited it.
    pub fn resync_all(&mut self, version: i64) -> Answer {
        if self.has_document() && !self.observes_document() {
            return Answer::Silent;
        }
        // the parameters first: the views after them name them
        let mut corrections: Vec<Correction> = self.declared_correction().into_iter().collect();
        for widget in [self.widget, self.ruler].into_iter().flatten() {
            corrections.extend(self.resync(i64::from(widget)));
        }
        corrections.extend(self.panels_corrections());
        conversation::answer(0, version, None, corrections)
    }

    /// Answers the stamp a [`Kind::Step`] carried, once the caller has walked.
    pub fn acknowledge(&self, seq: i64, version: i64, reason: Option<String>) -> Answer {
        conversation::answer(seq, version, reason, Vec::new())
    }

    /// **A name the host minted is answered with the one the multitrack kept.**
    ///
    /// A gesture is normally answered with an acknowledgement alone, because the
    /// report described the result. Where the host **makes** something -- a
    /// track from a double click, a box from a split -- the host mints the word
    /// and the document mints the id, and a name the multitrack does not know is
    /// read as something new on the next report. So when what the host was last
    /// told differs from what the multitrack now holds, the multitrack goes back whole.
    ///
    /// Called once a changed turn has been carried out -- after a minted source
    /// has a buffer, so the box that windows it draws.
    pub fn settle(&mut self, version: i64) -> Answer {
        let (Some(_), Some(widget), Some(told)) = (self.window, self.widget, self.told.as_ref())
        else {
            return Answer::Silent;
        };
        if *told == self.names() {
            return Answer::Silent;
        }
        let corrections = self.resync(i64::from(widget));
        conversation::answer(0, version, None, corrections)
    }

    /// **What the boxes over its bound sequences play**, placed in seconds of
    /// the multitrack (`clausters_editing::multitrack::placed_notes`): what
    /// the multitrack's playback hands its event lane.
    pub fn placed_notes(&self) -> clausters_editing::notes_playback::Placement {
        let table = self.sources_table();
        projection::placed_notes(&self.multitrack(), &table)
    }

    /// The window over the editor's state, handed to `f`.
    fn composed<T>(
        &self,
        widget: i32,
        ruler: i32,
        dialogs: Option<&[Value]>,
        f: impl FnOnce(&Window<'_>) -> T,
    ) -> T {
        // read before the multitrack is held, since it reads it too
        let lanes = self.lanes_shown();
        let params = self.header_params();
        let multitrack = self.multitrack();
        let tempo = projection::tempo_map(&multitrack);
        let table = self.sources_table();
        let look = Look {
            rate: self.rate,
            sources: &table,
            policies: Default::default(),
        };
        f(&Window {
            multitrack: &multitrack,
            look: &look,
            tempo: &tempo,
            widget,
            ruler,
            unit: self.ruler_unit,
            follow: self.follow,
            link: self.link,
            cursor: self.cursor,
            meters: &self.meters,
            params: &params,
            transport: self.transport,
            title: &self.title,
            size: self.size,
            close_form: self.close_form,
            asks: self.asks,
            saves: self.saves,
            dialogs,
            bare: self.bare,
            grid: self.grid,
            snap: self.snap,
            grid_relative: self.grid_relative,
            lanes: &lanes,
        })
    }

    /// What the multitrack calls its rows, its boxes and its curves.
    fn names(&self) -> [HashSet<String>; 3] {
        let named = projection::names(&self.multitrack());
        let set = |key: &str| -> HashSet<String> {
            named[key]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        [set("rows"), set("boxes"), set("curves")]
    }

    fn remember_names(&mut self) {
        self.told = Some(self.names());
    }

    /// What `widget` should be drawing, as the one correction it needs.
    fn resync(&mut self, widget: i64) -> Vec<Correction> {
        let Ok(id) = i32::try_from(widget) else {
            return Vec::new();
        };
        if let Some(named) = self.named(widget) {
            return self.stands(&named);
        }
        let props = self.props(id);
        if props.is_empty() {
            return Vec::new();
        }
        vec![Correction {
            widget,
            props: Value::Object(props),
        }]
    }

    /// The second a position on the axis falls on: the frame rounded the way
    /// every client rounds it.
    fn secs_at(&self, units: f64) -> f64 {
        samples_to_secs(units.round() as i64, self.rate)
    }

    /// One gesture onto the multitrack: screen state, the editor's own, or an edit.
    /// Answers the reason and the corrections the acknowledgement carries.
    fn gesture(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        // **The space bar is the window's**, and it is play/stop: a stop goes
        // back to the position cursor, so the play cursor is where the reader
        // left the mark rather than wherever the pass got to. A multitrack's
        // readers are resident and follow the transport, so there is nothing
        // under the pointer to aim it at.
        if self.window.map(i64::from) == Some(widget) && tag == PLAY_KEY {
            out.transport = Some(TransportVerb::PlayStop {
                mark: self.cursor,
                range: self.range,
                looping: values.first().is_some_and(|v| number(v) != 0.0),
            });
            return (None, Vec::new());
        }
        if self.window.map(i64::from) == Some(widget) && tag == LOOP_KEY {
            self.looping = values.first().is_some_and(|v| number(v) != 0.0);
            out.transport = Some(TransportVerb::Loop {
                range: self.range,
                looping: self.looping,
            });
            return (None, Vec::new());
        }
        // **The window's Save and Save as** (Ctrl+S, Ctrl+Shift+S, File)
        if self.window.map(i64::from) == Some(widget) && tag == SAVE_VERB {
            return self.save_from_window(out);
        }
        if self.window.map(i64::from) == Some(widget) && tag == SAVE_AS_VERB {
            return self.open_save_as();
        }
        // **File > Import**: from the tracks, which say the track the hand
        // holds, or from the window when nothing there took the verb
        if matches!(tag, IMPORT_AUDIO_VERB | IMPORT_MIDI_VERB)
            && (self.window.map(i64::from) == Some(widget)
                || self.widget.map(i64::from) == Some(widget))
        {
            let kind = if tag == IMPORT_AUDIO_VERB {
                super::import::Kind::Audio
            } else {
                super::import::Kind::Midi
            };
            let track = values
                .first()
                .map(crate::turn::text)
                .and_then(|t| t.parse::<u64>().ok());
            return self.ask_import(kind, track);
        }
        // **The menu's pause and stop**, the transport row's two buttons by
        // their verbs
        if self.window.map(i64::from) == Some(widget) && tag == PAUSE_VERB {
            out.transport = Some(TransportVerb::Toggle);
            return (None, Vec::new());
        }
        if self.window.map(i64::from) == Some(widget) && tag == STOP_VERB {
            out.transport = Some(self.stopped());
            return (None, Vec::new());
        }
        // **Whether a pass stops where the contents end**: the transport's
        // own switch, flipped by the key, the menu's entry and the tool
        if self.window.map(i64::from) == Some(widget) && tag == STOP_AT_END_VERB {
            out.transport = Some(TransportVerb::StopAtEnd);
            return (None, Vec::new());
        }
        // **What an overlap does**: a crossfade or layers is the multitrack's
        // own default, so an edit (recorded and undone, and saved with it);
        // a replace is the window's. It moves no fade: it decides what the
        // edits that follow write.
        if self.window.map(i64::from) == Some(widget)
            && let Some(overlap) = policy::overlap_of(tag)
        {
            use clausters_document::multitrack::area::Overlap;
            if overlap == Overlap::Replace {
                self.policies.overlap = Some(Overlap::Replace);
                return (None, Vec::new());
            }
            self.policies.overlap = None;
            let mut defaults = self.multitrack().defaults.clone();
            let crossfade = overlap == Overlap::Crossfade;
            if defaults.crossfade == crossfade {
                return (None, Vec::new());
            }
            defaults.crossfade = crossfade;
            let payload = serde_json::to_value(MultitrackIntent::SetDefaults { defaults })
                .unwrap_or_default();
            let label = if crossfade {
                "crossfade overlaps"
            } else {
                "layer overlaps"
            };
            return self.edited(vec![payload], label.into(), out);
        }
        // **How a box kept at its pitch is read while it plays**: the
        // multitrack's default, so an edit, recorded and saved with it
        if self.window.map(i64::from) == Some(widget)
            && let Some(chosen) = region_verbs::real_time_stretch_of(tag)
        {
            let mut defaults = self.multitrack().defaults.clone();
            if defaults.real_time_stretch == chosen {
                return (None, Vec::new());
            }
            defaults.real_time_stretch = chosen;
            let payload = serde_json::to_value(MultitrackIntent::SetDefaults { defaults })
                .unwrap_or_default();
            let label = match chosen {
                clausters_document::multitrack::RealTimeStretch::Vocoder => {
                    "stretch with the phase vocoder while playing"
                }
                clausters_document::multitrack::RealTimeStretch::Wsola => {
                    "stretch with WSOLA while playing"
                }
            };
            return self.edited(vec![payload], label.into(), out);
        }
        // **The other policies**: the window's own, so nothing is recorded
        if self.window.map(i64::from) == Some(widget) && policy::set(&mut self.policies, tag) {
            return (None, Vec::new());
        }
        // **The effects' verbs** (`effects_panel`), from the window's menu
        // or a script naming the chain, the effect and its values
        if self.window.map(i64::from) == Some(widget) && EFFECTS_VERBS.contains(&tag) {
            return self.effects_verb(tag, values, out);
        }
        // **A plugin's own editor moved a parameter**, as the engine told
        // it: one more view of the parameter ([`parameters`])
        if self.window.map(i64::from) == Some(widget) && tag == parameters::PLUGIN_MOVED {
            return self.plugin_moved(values, out);
        }
        // **The mixer's verbs** (`mixer_panel`): the panel, the routing and
        // the solo's mode, from the window's menu or a script
        if self.window.map(i64::from) == Some(widget) && MIXER_VERBS.contains(&tag) {
            return self.mixer_verb(tag, values, out);
        }
        // **The renders' verbs** (`renders`): a form over the axes, or a
        // render of what the hand holds, which the holder carries out
        if self.window.map(i64::from) == Some(widget) && RENDER_VERBS.contains(&tag) {
            return self.render_verb(tag, out);
        }
        // **The timeline's verbs** (`timeline_verbs`): a track's timebase,
        // inputs and automation mode, templates, snapshots, sections, trims,
        // curve regions and comping
        if self.window.map(i64::from) == Some(widget) && TIMELINE_VERBS.contains(&tag) {
            return self.timeline_verb(tag, values, out);
        }
        // **The links' verbs** (`links_panel`)
        if self.window.map(i64::from) == Some(widget) && LINK_VERBS.contains(&tag) {
            if !self.has_document() {
                return (Some("no file is open".into()), Vec::new());
            }
            return self.link_verb(tag, values, out);
        }
        // **The verbs over the boxes held** (`region_verbs`), from the
        // window's menu or keys, or a script naming its regions and numbers;
        // a repeat and a strip of silence from the window ask theirs first.
        // A quantize comes from the multitrack too, which hands its key (Q)
        // to the owner of the rule
        if self.window.map(i64::from) == Some(widget)
            || (tag == "quantize" && self.widget.map(i64::from) == Some(widget))
        {
            let args: Option<RegionArgs> = verb_args(values);
            if args.is_none()
                && let Some(form) = region_verbs::asks(tag)
            {
                return self.ask_region(form);
            }
            if let Some(done) = self.region_verb(widget, tag, &args.unwrap_or_default(), out) {
                return done;
            }
        }
        // **The area's verbs**: over the time range and the rows a sweep left
        if (self.window.map(i64::from) == Some(widget) && policy::AREA_VERBS.contains(&tag))
            || (tag == "delete" && self.widget.map(i64::from) == Some(widget))
        {
            return self.area_verb(widget, tag, out);
        }
        // **The snap-to-grid switch** (G, the View menu) and the relative
        // grid: the window's own state, so nothing is recorded and the
        // picture is corrected
        if self.window.map(i64::from) == Some(widget)
            && matches!(tag, crate::notes::editor::SNAP_VERB | GRID_RELATIVE_VERB)
        {
            if tag == GRID_RELATIVE_VERB {
                self.grid_relative = !self.grid_relative;
            } else {
                self.snap = !self.snap;
            }
            let corrections = self
                .widget
                .map(|id| {
                    vec![Correction {
                        widget: i64::from(id),
                        props: Value::Object(self.picture(id)),
                    }]
                })
                .unwrap_or_default();
            return (None, corrections);
        }
        // **The View menu's two ways to draw a box of samples**, the audio
        // editor's two views of a take: the window's own state, so nothing
        // is recorded and the picture is corrected
        if self.window.map(i64::from) == Some(widget)
            && matches!(tag, VIEW_WAVE_VERB | VIEW_SPECTROGRAM_VERB)
        {
            self.samples_view = if tag == VIEW_SPECTROGRAM_VERB {
                SPECTROGRAM
            } else {
                WAVE
            };
            let corrections = self
                .widget
                .map(|id| {
                    vec![Correction {
                        widget: i64::from(id),
                        props: Value::Object(self.picture(id)),
                    }]
                })
                .unwrap_or_default();
            return (None, corrections);
        }
        // **What the window's time ruler counts in**: the window's own, so
        // nothing is recorded, and the strip and the multitrack are corrected
        // **How the views follow the playing cursor**: the window's own as
        // well, stated on the strip the host moves the views by
        if self.window.map(i64::from) == Some(widget)
            && let Some(follow) = crate::follow::Follow::of_verb(tag)
        {
            self.follow = follow;
            let corrections = self
                .ruler
                .into_iter()
                .map(|id| Correction {
                    widget: i64::from(id),
                    props: Value::Object(self.picture(id)),
                })
                .collect();
            return (None, corrections);
        }
        if self.window.map(i64::from) == Some(widget)
            && let Some(unit) = crate::ruler::Unit::of_verb(tag)
        {
            self.ruler_unit = unit;
            let corrections = [self.widget, self.ruler]
                .into_iter()
                .flatten()
                .map(|id| Correction {
                    widget: i64::from(id),
                    props: Value::Object(self.picture(id)),
                })
                .collect();
            return (None, corrections);
        }
        if tag == "click"
            && let Some(controls) = self.controls
        {
            let id = i32::try_from(widget).unwrap_or(i32::MIN);
            if id == controls.rewind {
                return (None, self.rewound(out));
            }
            if id == controls.play {
                out.transport = Some(TransportVerb::Toggle);
                return (None, Vec::new());
            }
            if id == controls.stop {
                out.transport = Some(self.stopped());
                return (None, Vec::new());
            }
        }
        // **A double click on a box of notes asks for its roll**. Nothing is edited here: the caller opens an editor over the
        // sequence the box reads, and what that editor does is what reaches
        // a history.
        if tag == "open" {
            let named = values.first().map(crate::turn::text).unwrap_or_default();
            out.open = self.roll_source(&named);
            return (None, Vec::new());
        }
        // **A track's menu's Freeze or Unfreeze**: the track (or what a
        // group holds) rendered and played from the render, or from its
        // regions again -- the holder's render
        if matches!(tag, "freeze" | "unfreeze")
            && !values.is_empty()
            && self.widget.map(i64::from) == Some(widget)
        {
            let named = values.first().map(crate::turn::text).unwrap_or_default();
            return match self.freeze_asked(&named, tag == "freeze") {
                Ok(asked) => {
                    out.render = Some(Box::new(asked));
                    (None, Vec::new())
                }
                Err(why) => (Some(why), Vec::new()),
            };
        }
        // **A curve's row or a box's menu turned a curve on or off, or
        // removed it**: the verbs a script calls, over the curve named
        if matches!(tag, "curve_enable" | "curve_remove")
            && self.widget.map(i64::from) == Some(widget)
        {
            let named = values.first().map(crate::turn::text).unwrap_or_default();
            let Ok(curve) = named.parse::<u64>() else {
                return (Some("no such curve".into()), Vec::new());
            };
            let mut args = json!({ "curve": curve });
            if tag == "curve_enable" {
                args["enabled"] = json!(values.get(1).is_none_or(|v| number(v) != 0.0));
            }
            return self.timeline_verb(tag, &[args], out);
        }
        // **A track's take lanes' toggle**: the window's state, as a fold
        // is
        if tag == timeline_verbs::SHOW_LANES_VERB && self.widget.map(i64::from) == Some(widget) {
            let named = values.first().map(crate::turn::text).unwrap_or_default();
            return match named.parse::<u64>() {
                Ok(id) => self.show_lanes(Some(clausters_document::NodeId(id)), None),
                Err(_) => (Some("no such track".into()), Vec::new()),
            };
        }
        // **A span swept over a take lane**, promoted into its track's
        // comp: the verb a script calls, in the axis' samples
        if tag == "promote" && self.widget.map(i64::from) == Some(widget) {
            let lane = values.first().map(crate::turn::text).unwrap_or_default();
            let at = |i: usize| values.get(i).map_or(0.0, |v| self.secs_at(number(v)));
            let Ok(lane) = lane.parse::<u64>() else {
                return (Some("no such take lane".into()), Vec::new());
            };
            let args = json!({"lane": lane, "start": at(1), "end": at(2)});
            return self.timeline_verb("promote", &[args], out);
        }
        // **A folder's fold toggle**: the window's state, so nothing is
        // recorded and the picture is corrected
        if tag == mixer_panel::FOLD_VERB && self.widget.map(i64::from) == Some(widget) {
            let named = values.first().map(crate::turn::text).unwrap_or_default();
            return match named.parse::<u64>() {
                Ok(id) => self.fold(Some(clausters_document::NodeId(id)), None),
                Err(_) => (Some("no such folder".into()), Vec::new()),
            };
        }
        // **A track put in a folder or taken out, from the header's menu**:
        // the track the menu was opened over, or every track held when it
        // is one of them; the folder named, or none
        if tag == mixer_panel::SET_FOLDER_VERB && self.widget.map(i64::from) == Some(widget) {
            let id = |i: usize| {
                values
                    .get(i)
                    .map(crate::turn::text)
                    .and_then(|t| t.parse::<u64>().ok())
            };
            let Some(track) = id(0) else {
                return (Some("no such track".into()), Vec::new());
            };
            let held = self.held_tracks();
            let tracks: Vec<u64> = if held.iter().any(|h| h.0 == track) {
                held.iter().map(|h| h.0).collect()
            } else {
                vec![track]
            };
            let args = json!({"tracks": tracks, "folder": id(1)});
            return self.mixer_verb(tag, &[args], out);
        }
        // **A track, a group or a folder made beside a track, from its
        // header's menu**: `<verb> <track> <0|1>`, below when 1, empty
        if matches!(
            tag,
            mixer_panel::ADD_TRACK_VERB
                | mixer_panel::MAKE_GROUP_VERB
                | mixer_panel::MAKE_FOLDER_VERB
        ) && self.widget.map(i64::from) == Some(widget)
        {
            let Some(beside) = values
                .first()
                .map(crate::turn::text)
                .and_then(|t| t.parse::<u64>().ok())
            else {
                return (Some("no such track".into()), Vec::new());
            };
            let below = values.get(1).is_some_and(|v| number(v) != 0.0);
            let args = json!({"tracks": [], "beside": beside, "below": below});
            return self.mixer_verb(tag, &[args], out);
        }
        // **A header's name typed over**: `rename_track <track> <name>`
        if tag == mixer_panel::RENAME_TRACK_VERB && self.widget.map(i64::from) == Some(widget) {
            let Some(track) = values
                .first()
                .map(crate::turn::text)
                .and_then(|t| t.parse::<u64>().ok())
            else {
                return (Some("no such track".into()), Vec::new());
            };
            let name = values.get(1).map(crate::turn::text).unwrap_or_default();
            let args = json!({"track": track, "name": name});
            return self.mixer_verb(tag, &[args], out);
        }
        // **A folder's sum turned on or off, from the header's menu**
        if tag == mixer_panel::FOLDER_SUM_VERB && self.widget.map(i64::from) == Some(widget) {
            let named = values.first().map(crate::turn::text).unwrap_or_default();
            return match named.parse::<u64>() {
                Ok(id) => self.sum_folder(clausters_document::NodeId(id), None, out),
                Err(_) => (Some("no such folder".into()), Vec::new()),
            };
        }
        if matches!(tag, "copy" | "cut" | "paste") && self.widget.map(i64::from) == Some(widget) {
            return self.clipboard_verb(widget, tag, values, out);
        }
        // the tracks the hand holds by their headers
        if tag == "tracks_marked" && self.widget.map(i64::from) == Some(widget) {
            let before = self.arrange_panel.then(|| self.lanes_track());
            self.held_by_header = values
                .iter()
                .filter_map(|v| turn::text(v).parse::<u64>().ok())
                .map(clausters_document::NodeId)
                .collect();
            if before.is_some_and(|t| t != self.lanes_track()) {
                out.restructure = true;
            }
            return (None, Vec::new());
        }
        // what the hand holds: the inspector follows
        if tag == "marked" && self.widget.map(i64::from) == Some(widget) {
            // the arrangement's panel lists the take lanes of the track held
            let before = self.arrange_panel.then(|| self.lanes_track());
            let answered = self.marked(values);
            if before.is_some_and(|t| t != self.lanes_track()) {
                out.restructure = true;
            }
            return answered;
        }
        if NOT_AN_EDIT.contains(&tag) {
            self.observe(tag, values, out);
            // a selection let go moved the position cursor to its start, and
            // the window draws it there with the play cursor
            if out.follow == Some(true) && self.range.is_some() {
                return (None, self.cursor_corrections());
            }
            return (None, Vec::new());
        }
        // **A join that renders first**: a box no part of a join can say
        // (read backwards, at another speed, around a loop) is rendered as
        // it reads, and the join lands over its render once it is written.
        // Refused for any other reason, the join is read as every report is
        // and says why.
        if tag == "join" && self.widget.map(i64::from) == Some(widget) {
            let names: Vec<String> = values.iter().map(turn::text).collect();
            let rendered = {
                use projection::Buffers as _;
                let table = self.sources_table();
                clausters_document::multitrack::picture::join_renders(
                    &self.multitrack(),
                    &names,
                    self.rate,
                    &table.taken(),
                    &|source| table.parts(source),
                    &|source| table.frames(source),
                )
            };
            if let Ok(rendered) = rendered
                && !rendered.is_empty()
            {
                let regions = names
                    .iter()
                    .filter_map(|n| n.parse::<u64>().ok())
                    .map(clausters_document::NodeId)
                    .collect();
                out.render = Some(Box::new(super::rendering::Asked::Join {
                    regions,
                    rendered,
                }));
                return (None, Vec::new());
            }
        }
        // a curve asked for over an effect's control stands at its value,
        // which is the def's where the effect has none of its own
        let start = match (tag, values) {
            ("curve", [owner, port]) => crate::turn::text(owner)
                .parse()
                .ok()
                .and_then(|owner| {
                    self.control_default(
                        clausters_document::NodeId(owner),
                        &crate::turn::text(port),
                    )
                })
                .map(|value| [owner.clone(), port.clone(), json!(value)]),
            _ => None,
        };
        let values = start.as_ref().map_or(values, |named| &named[..]);
        let taken = {
            let table = self.sources_table();
            let look = Look {
                rate: self.rate,
                sources: &table,
                policies: self.policies,
            };
            projection::intake(&self.multitrack(), tag, values, &look)
        };
        if taken.payloads.is_empty() {
            // Nothing, or a refusal. A refusal says why and hands the widget back
            // what it should be drawing, so the picture stops agreeing with the
            // hand instead of with the multitrack.
            return match taken.refusal {
                Some(why) => (Some(why), self.resync(widget)),
                None => (None, Vec::new()),
            };
        }
        let label = if taken.label.is_empty() {
            "edit".to_string()
        } else {
            taken.label
        };
        // a solo from a header keeps the window's mode
        let mut payloads = taken.payloads;
        self.exclusive_solo(&mut payloads);
        // and the quick link's mix
        self.quick_mix(&mut payloads);
        self.landed(payloads, label, Drawn::Hand, out)
    }

    /// **Applies `payloads` as one edit labelled `label`**, which the
    /// window did not draw -- a verb, a panel's field, a policy -- so the
    /// window is corrected with its whole picture when the edit moved it
    /// ([`landed`](Self::landed)).
    pub(crate) fn edited(
        &mut self,
        payloads: Vec<Value>,
        label: String,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        self.landed(payloads, label, Drawn::Owner, out)
    }

    /// **Applies `payloads` as one edit labelled `label`**: recorded with the
    /// payloads that put it back, the version moved, and answered with what
    /// the window is not drawing yet: after a hand's gesture, what the owner
    /// works out from what the hand moved; after an edit the window did not
    /// draw, everything the edit changed.
    fn landed(
        &mut self,
        payloads: Vec<Value>,
        label: String,
        drawn: Drawn,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        // **What it reaches**, which is all that is drawn, and made, again
        let loads: Vec<Opaque> = payloads.into_iter().map(Opaque).collect();
        let reach = self.reach_of(loads.iter());
        let shown = self.shown(drawn, reach);
        // **The gesture lands whole or not at all**
        // (`domain::land_multitrack`): an edit of it refused leaves the
        // multitrack as it was, and the window is handed back what it should
        // be drawing, with the reason.
        let gesture = domain::land_multitrack(&mut self.multitrack(), &loads);
        if let Some(why) = gesture.reason {
            return (Some(why), self.standing());
        }
        let moved = gesture.applied;
        // **An edit that moved nothing is answered with what stands**, since
        // an answer that says no value took the one reported: the panels,
        // and what a hand drew over of the multitrack
        if !moved {
            let mut corrections: Vec<Correction> = self.declared_correction().into_iter().collect();
            if let (Drawn::Hand, Some(before), Some(id)) = (drawn, shown.picture, self.widget) {
                corrections.push(Correction {
                    widget: i64::from(id),
                    props: Value::Object(before),
                });
            }
            corrections.extend(self.panels_reached(reach));
            return (None, corrections);
        }
        // what a snap made of it is only known once it landed
        let reach = reach.with(self.reach_of(gesture.pairs.iter().map(|pair| &pair.forward)));
        out.reach = reach;
        // what a join minted is learned only once the join stands, and
        // before its legs name what they hold
        for pair in &gesture.pairs {
            if let Some(source) = minted(&pair.forward.0) {
                self.learn(&source);
                out.minted.push(source);
            }
        }
        // a lone edit with no inverse moves the version and leaves no
        // entry; `edit_all` has refused one among several
        let legs: Vec<Leg> = gesture
            .pairs
            .into_iter()
            .filter_map(|pair| Some((pair.forward.0, pair.backward?.0)))
            .map(|(forward, backward)| Leg {
                holds_forward: self.joins_named(&forward),
                holds_backward: self.joins_named(&backward),
                key: domain::coalesce_key(MULTITRACK, &Opaque(forward.clone())).unwrap_or_default(),
                forward: json!({ "edit": forward }),
                backward,
            })
            .collect();
        if !legs.is_empty() {
            self.gestures.interrupted();
            out.record = Some(Record { label, legs });
        }
        out.version += 1;
        out.changed = true;
        (None, self.moved_since(shown, drawn, reach))
    }

    /// **A script's edit of the multitrack**, by the function the script's own
    /// copy took it by ([`handle::apply`]), with what it reaches and what the
    /// window is not drawing of it. Of an edit that reaches the whole picture
    /// nothing is said: its window is drawn again.
    ///
    /// [`handle::apply`]: clausters_document::multitrack::handle::apply
    pub(crate) fn apply_by_script(
        &mut self,
        intent: &MultitrackIntent,
        inverse: bool,
    ) -> (
        clausters_document::multitrack::handle::Applied,
        Reach,
        Vec<Correction>,
    ) {
        let reach = Reach::of(intent, &self.multitrack());
        let shown = (!reach.picture).then(|| self.shown(Drawn::Owner, reach));
        let applied =
            clausters_document::multitrack::handle::apply(&mut self.multitrack(), intent, inverse);
        let corrections = match shown {
            Some(shown) if applied.applied => self.moved_since(shown, Drawn::Owner, reach),
            _ => Vec::new(),
        };
        (applied, reach, corrections)
    }

    /// **What the window will not draw by itself** of what `reach` reaches, as
    /// it is before an edit: [`Self::moved_since`] says what moved.
    fn shown(&self, drawn: Drawn, reach: Reach) -> Shown {
        Shown {
            picture: self.widget.map(|id| self.reached(id, drawn, reach)),
            marks: reach.timeline.then(|| self.ruler_marks()),
            worths: self.worths(),
        }
    }

    /// **What an edit that reaches `reach` moved and the window is not
    /// drawing**, against what it was [`Self::shown`] before it.
    fn moved_since(&mut self, shown: Shown, drawn: Drawn, reach: Reach) -> Vec<Correction> {
        let Shown {
            picture: before,
            marks,
            worths,
        } = shown;
        // **What the hand did not draw is told**: a gesture that applies
        // cleanly is acknowledged and the window keeps its own picture, which
        // is right for what the hand moved and wrong for what the owner works
        // out from it -- a box's fade envelope, which the edit wrote a
        // crossfade into because of the box it was dragged over. Those are corrected whenever the edit
        // moved them.
        // When the names the host was last told no longer match, `settle`
        // sends the whole picture after this turn, these props with it, and a
        // second push here would only repeat them.
        let resent = reach.picture && self.told.as_ref().is_some_and(|told| *told != self.names());
        let mut corrections = self.parameters_moved(&worths);
        let picture = match (resent, before, self.widget) {
            (false, Some(before), Some(id)) => {
                let mut after = self.reached(id, drawn, reach);
                // of a narrow edit, the props that moved and no other
                if !reach.picture {
                    after.retain(|key, value| before.get(key) != Some(value));
                }
                let unmoved = after.is_empty();
                if unmoved || after == before {
                    Vec::new()
                } else {
                    vec![Correction {
                        widget: i64::from(id),
                        props: Value::Object(after),
                    }]
                }
            }
            _ => Vec::new(),
        };
        corrections.extend(picture);
        // the markers and the sections the ruler names, when the edit moved
        // them: by a verb as much as by a hand on the strip
        if marks.is_some_and(|marks| marks != self.ruler_marks()) {
            corrections.extend(self.marks_corrections());
        }
        corrections.extend(self.panels_reached(reach));
        corrections
    }

    /// What edits written as `payloads` reach.
    fn reach_of<'a>(&self, payloads: impl Iterator<Item = &'a Opaque>) -> Reach {
        let multitrack = self.multitrack();
        payloads
            .map(
                |payload| match clausters_document::multitrack::edit::intent_of(payload) {
                    Some(intent) => Reach::of(&intent, &multitrack),
                    None => Reach::ALL,
                },
            )
            .fold(Reach::NONE, Reach::with)
    }

    /// **What the multitrack's widget shows of what `reach` reaches**: the
    /// whole of what the window does not draw by itself, or the few props a
    /// value is in.
    fn reached(&self, widget: i32, drawn: Drawn, reach: Reach) -> Map<String, Value> {
        match drawn {
            _ if !reach.picture => {
                let table = self.sources_table();
                let look = Look {
                    rate: self.rate,
                    sources: &table,
                    policies: Default::default(),
                };
                projection::reached(&self.multitrack(), &look, reach)
            }
            Drawn::Hand => self.derived(widget),
            Drawn::Owner => self.picture(widget),
        }
    }

    /// [`Self::panels_corrections`], of the panels `reach` reaches: a value is
    /// its parameter's to say, and what a panel says beside it is an effect's
    /// readout or a box's field.
    fn panels_reached(&self, reach: Reach) -> Vec<Correction> {
        if reach.picture {
            return self.panels_corrections();
        }
        let mut corrections = Vec::new();
        if reach.properties {
            corrections.extend(self.inspector_corrections());
        }
        if reach.effects {
            corrections.extend(self.effects_corrections());
        }
        corrections
    }

    /// What the panels beside the multitrack show: the inspector, the
    /// effects and the mixer.
    fn panels_corrections(&self) -> Vec<Correction> {
        let mut corrections = self.inspector_corrections();
        corrections.extend(self.effects_corrections());
        corrections.extend(self.mixer_corrections());
        corrections
    }

    /// **The window as the multitrack stands**, its panels included.
    fn standing(&mut self) -> Vec<Correction> {
        let mut corrections: Vec<Correction> = self.declared_correction().into_iter().collect();
        if let Some(id) = self.widget {
            corrections.extend(self.resync(i64::from(id)));
        }
        corrections.extend(self.panels_corrections());
        corrections
    }

    /// **The props of the multitrack the owner works out rather than the hand
    /// draws**: the curve layers and every curve's points, a box's fade
    /// envelope among them -- whose crossfade the edit writes from where the
    /// boxes beside it are, which no gesture on the box draws -- and the
    /// curve regions, which a verb makes and no hand draws.
    fn derived(&self, widget: i32) -> Map<String, Value> {
        let picture = self.picture(widget);
        // `tracks`: the rows, with whether each one's curves are shown;
        // `params`: the parameter each header's control shows; `silent`: what
        // a solo or a mute elsewhere leaves unheard; `folders`, `folder_sums` and `boxless`: what holds which track and
        // which plays no regions, which a header dragged into a group or out
        // of one changes by where it lands (`routing::contain_by_place`)
        [
            "tracks",
            "folders",
            "folder_sums",
            "boxless",
            "params",
            "silent",
            "layers",
            "points",
            "curve_regions",
            "lanes",
            "lane_clips",
        ]
        .into_iter()
        .filter_map(|key| Some((key.to_string(), picture.get(key)?.clone())))
        .collect()
    }

    /// **What the ruler names on the timeline**: its markers and its spans,
    /// the sections.
    fn ruler_marks(&self) -> Map<String, Value> {
        let Some(ruler) = self.ruler else {
            return Map::new();
        };
        let picture = self.picture(ruler);
        ["markers", "spans"]
            .into_iter()
            .filter_map(|key| Some((key.to_string(), picture.get(key)?.clone())))
            .collect()
    }

    /// The corrections that tell the ruler its marks, and the multitrack the
    /// markers a box's edge snaps to.
    fn marks_corrections(&self) -> Vec<Correction> {
        let mut out = Vec::new();
        let marks = self.ruler_marks();
        if let Some(ruler) = self.ruler {
            out.push(Correction {
                widget: i64::from(ruler),
                props: Value::Object(marks.clone()),
            });
        }
        if let (Some(widget), Some(markers)) = (self.widget, marks.get("markers")) {
            out.push(Correction {
                widget: i64::from(widget),
                props: json!({ "markers": markers }),
            });
        }
        out
    }

    /// The cursor put back at the top and the transport cued there; answers the
    /// correction that tells the host where the cursor now is.
    fn rewound(&mut self, out: &mut Outcome) -> Vec<Correction> {
        self.cursor = 0.0;
        out.cursor = Some(0.0);
        out.transport = Some(TransportVerb::Cue { secs: 0.0 });
        self.cursor_corrections()
    }

    /// The correction that tells the host where the position cursor now is.
    fn cursor_corrections(&self) -> Vec<Correction> {
        let Some(widget) = self.widget else {
            return Vec::new();
        };
        // The host owns where the cursor *is*, so it is told rather than left
        // to find out on the next redraw.
        let units = self.composed(widget, self.ruler.unwrap_or(i32::MIN), None, |w| {
            w.cursor_units()
        });
        vec![Correction {
            widget: i64::from(widget),
            props: json!({ "cursor": units }),
        }]
    }

    /// A stop, back to the mark the position cursor is on.
    fn stopped(&self) -> TransportVerb {
        TransportVerb::Stop { mark: self.cursor }
    }

    /// Applies one payload, answering whether it moved anything and the payload
    /// that puts it back. `None` for a payload the multitrack cannot read.
    fn edit(&mut self, payload: &Value) -> Option<(bool, Option<Value>)> {
        let state = Opaque(serde_json::to_value(&*self.multitrack()).ok()?);
        let edited = domain::edit(MULTITRACK, &state, &Opaque(payload.clone()))?;
        let current = edited.current.map(|c| c.0);
        if !edited.applied {
            return Some((false, current));
        }
        *self.multitrack() = serde_json::from_value(edited.state.0).ok()?;
        Some((true, current))
    }

    /// A tag that says what the view is looking at rather than what changed.
    fn observe(&mut self, tag: &str, values: &[Value], out: &mut Outcome) {
        match tag {
            // A click on the time ruler: the reader put the position cursor
            // there. It is not a seek -- the playhead is never placed -- and
            // what it means for a transport is the caller's.
            "locate" if !values.is_empty() => {
                let secs = self.secs_at(number(&values[0]));
                self.cursor = secs;
                out.locate = Some(secs);
            }
            "selection" => {
                let at = |i: usize| values.get(i).map_or(0.0, |v| self.secs_at(number(v)));
                let selection = json!({ "start": at(0), "len": at(1) });
                self.range = (at(1) > 0.0).then(|| (at(0), at(0) + at(1)));
                out.selection = Some(selection);
                // **A selection let go puts the cursor at its start**, and the
                // music with it, whether it plays or not; a loop in progress
                // repeats over the new span.
                let released = values.last().and_then(Value::as_bool) == Some(true);
                if released && let Some((start, _)) = self.range {
                    self.cursor = start;
                    out.locate = Some(start);
                }
                out.follow = Some(released);
            }
            _ => {}
        }
    }
}

/// The edits as the payloads a history records.
/// **A verb's named arguments**: the object a script handed it, or its
/// JSON text, as the host's wire carries the subject of a context menu's
/// entry (`{"span": 1}`); nothing when it was called with none (a menu, a
/// key) or with another shape.
fn verb_args<T: serde::de::DeserializeOwned>(values: &[Value]) -> Option<T> {
    let value = match values.first()? {
        Value::String(text) => serde_json::from_str::<Value>(text).ok()?,
        other => other.clone(),
    };
    value
        .is_object()
        .then(|| serde_json::from_value(value).ok())
        .flatten()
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

fn to_payloads(intents: &[MultitrackIntent]) -> Vec<Value> {
    intents
        .iter()
        .map(|intent| serde_json::to_value(intent).unwrap_or_default())
        .collect()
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
/// **The window's File > Close file**: the window goes on with no multitrack.
pub const CLOSE_FILE_VERB: &str = "close_file";

/// A box of samples drawn as its take's waveform: the `view` word.
const WAVE: &str = "trace";
/// ...and as its spectrogram.
const SPECTROGRAM: &str = "spectrogram";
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

/// Sets `key` on the node of `def` whose id is `widget`.
fn set_on(def: &mut Value, widget: i32, key: &str, value: &Value) -> bool {
    if def["id"].as_i64() == Some(i64::from(widget))
        && let Some(map) = def.as_object_mut()
    {
        map.insert(key.into(), value.clone());
        return true;
    }
    let children = def.get_mut("children").and_then(Value::as_array_mut);
    for child in children.into_iter().flatten() {
        if set_on(child, widget, key, value) {
            return true;
        }
    }
    false
}

/// **The editor's tables as one**: which buffer each source was read into, how
/// many frames each take holds, and the segments each join it knows is made of.
struct Table<'a> {
    buffers: &'a HashMap<SourceId, i64>,
    lengths: &'a HashMap<SourceId, u64>,
    segments: &'a HashMap<SourceId, Vec<clausters_document::file::Part>>,
    sequences: &'a HashMap<SourceId, crate::notes::Shared>,
}

impl projection::Buffers for Table<'_> {
    fn bufnum(&self, source: SourceId) -> i64 {
        projection::Buffers::bufnum(self.buffers, source)
    }

    /// A join's id is taken whether or not a buffer is behind it yet: ids are
    /// never reused, so nothing may mint one a join already has.
    fn taken(&self) -> Vec<SourceId> {
        let mut taken = projection::Buffers::taken(self.buffers);
        taken.extend(self.segments.keys().copied());
        taken.extend(self.sequences.keys().copied());
        taken
    }

    fn source(&self, bufnum: i64) -> Option<SourceId> {
        projection::Buffers::source(self.buffers, bufnum)
    }

    fn parts(&self, source: SourceId) -> Option<Vec<clausters_document::file::Part>> {
        self.segments.get(&source).cloned()
    }

    fn frames(&self, source: SourceId) -> Option<u64> {
        self.lengths.get(&source).copied()
    }

    fn sequence(&self, source: SourceId) -> Option<clausters_document::EventSequence> {
        let shared = self.sequences.get(&source)?;
        Some(shared.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }
}

/// The source a payload minted, when it names one.
fn minted(payload: &Value) -> Option<Value> {
    payload
        .get("source")
        .filter(|s| s.get("id").is_some_and(|id| !id.is_null()))
        .cloned()
}

/// What [`call_json`] builds an editor from: the multitrack, its axis and its
/// sources, the window's chrome, and the version its history is at.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct New {
    #[serde(default)]
    multitrack: Value,
    #[serde(default)]
    empty: bool,
    #[serde(default)]
    rate: f64,
    #[serde(default)]
    version: i64,
    #[serde(default)]
    link: Option<i64>,
    #[serde(default)]
    transport: Value,
    #[serde(default)]
    title: String,
    #[serde(default)]
    w: i64,
    #[serde(default)]
    h: i64,
    /// `false` for a window with no menu bar and no tools ([`Window::bare`]).
    #[serde(default = "yes")]
    chrome: bool,
    /// The window's working folder ([`MultitrackEditor::workspace`]).
    #[serde(default)]
    workspace: Option<String>,
    /// The project its host is in ([`MultitrackEditor::project`]).
    #[serde(default)]
    project: Option<String>,
}

fn yes() -> bool {
    true
}

/// An editor built from a JSON request, or `None` for one that names no multitrack.
pub fn new_json(request: &str) -> Option<MultitrackEditor> {
    let parsed: New = serde_json::from_str(request).ok()?;
    let multitrack = if parsed.empty {
        Multitrack::new()
    } else {
        serde_json::from_value(parsed.multitrack.clone()).ok()?
    };
    Some(built(super::shared(multitrack), parsed))
}

fn built(multitrack: super::Shared, request: New) -> MultitrackEditor {
    let mut editor = MultitrackEditor::over(multitrack, request.rate, request.version);
    let transport = match request.transport {
        Value::Bool(true) => Transport::Unnumbered,
        Value::Object(_) => serde_json::from_value::<TransportIds>(request.transport)
            .map_or(Transport::Unnumbered, Transport::Numbered),
        _ => Transport::Absent,
    };
    editor.chrome(
        request.link,
        transport,
        &request.title,
        (request.w, request.h),
    );
    editor.document_open = !request.empty;
    editor.displayed_document = (!request.empty).then_some(0);
    editor.set_bare(!request.chrome);
    editor.workspace = request.workspace.filter(|w| !w.is_empty());
    editor.project = request.project.filter(|p| !p.is_empty());
    editor
}

/// **One verb of an editor, over JSON** -- the door both clients bind.
///
/// One door rather than one per verb because the verbs are the application's
/// surface, and a door per verb would be each binding restating it. `request`
/// names the `verb` and carries its arguments:
///
/// - `sync` -- `multitrack`, `sources`, `meters`, `cursor` (beats or `null`),
///   `window`, `controls` (the transport row's ids), `closeForm` (the close
///   form's: `stack`, `dialog`, `save`, `discard`, `cancel`), `asks` (whether
///   the window asks before a close loses work), `grid` (beats, `0` for
///   none), `snap` (the snap-to-grid switch): the state a caller holds,
///   handed over before the verbs that read it.
/// - `grid`, answered `{"grid": beats, "snap": bool, "relative": bool}`: the grid a
///   box lands on, whether a hand snaps to it, and whether a box moves by
///   whole steps of it.
/// - `policies`, answered `{"ripple", "overlap", "follows", "paste"}`: the policies
///   the window passes to every verb, its overlap as the verbs read it.
/// - `rewind`, `toggle`, `stop` -- `version`: the transport row's verbs, as a
///   script calls them, each an [`Outcome`].
/// - `clock` -- `position` (beats): `{"text"}`, what the clock reads.
/// - `window` -- `widget`, `ruler`: the window, as a GuiDef.
/// - `setWindow` -- `window` (an id or `null`).
/// - `props` -- `widget`.
/// - `notes` -- `{"placed": [...]}`, what the boxes over bound sequences play
///   ([`MultitrackEditor::placed_notes`]).
/// - `event` -- `addr`, `args`, `version`: an [`Outcome`].
/// - `apply` -- `payload`: an [`Applied`].
/// - `resync`, `settle`, `announce` -- `version`: an [`Answer`].
/// - `span` -- `span`: `[start, end]` in seconds, or `null`: the time range
///   the space bar plays and the multitrack draws, as a sweep leaves it. `{}`.
/// - `acknowledge` -- `seq`, `version`, `reason`: an [`Answer`].
///
/// An unknown verb answers `{}`.
pub fn call_json(editor: &mut MultitrackEditor, request: &str) -> String {
    let Ok(request) = serde_json::from_str::<Value>(request) else {
        return "{}".into();
    };
    call_value(editor, &request).to_string()
}

/// Execute a decoded editor call using the same verbs as [`call_json`].
pub fn call_value(editor: &mut MultitrackEditor, request: &Value) -> Value {
    let call = super::calls::Call::read(request);
    call.execute(
        editor,
        request.get("version").and_then(Value::as_i64).unwrap_or(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::multitrack::Window;
    use clausters_document::multitrack::{Content, Region, Track};
    use clausters_document::{Lifetime, NodeId, Second, SourceRef};

    const SR: f64 = 48_000.0;

    fn region(id: u64, at: f64) -> Region {
        let mut region = Region::new(
            NodeId(id),
            Second(at),
            Second(2.0),
            Content::Unknown(Value::Null),
        );
        region.content = Content::window(Window {
            source: SourceRef {
                source: SourceId(1),
                lifetime: Lifetime::Session,
                generation: 0,
                range: None,
            },
            start: 0.0,
            duration: 2.0,
        });
        region
    }

    /// **A window asks whether there is unsaved work at every event**, and
    /// the multitrack is built to compare only when something it reads moved.
    #[test]
    fn an_unsaved_reading_is_read_again_only_when_what_it_reads_moved() {
        let mut editor = editor();
        editor.set_checkpoint(Some(editor.document_snapshot()));
        assert!(!editor.unsaved_at(1));
        // a change that moves no counter is not seen until one moves
        editor.multitrack().channels = 6;
        assert!(!editor.unsaved_at(1), "the same reading at the same key");
        assert!(editor.unsaved_at(2), "the context moved: read again");
        editor.set_checkpoint(Some(editor.document_snapshot()));
        assert!(!editor.unsaved_at(2), "a new checkpoint is read again");
    }

    /// **The multitrack's file keeps how its window was left**: what the host
    /// tells of the widgets that keep with the document is written in the
    /// file's view, is no edit (nothing unsaved), and a file opened hands it
    /// back to the window it is drawn in.
    #[test]
    fn the_file_keeps_how_its_window_was_left() {
        let mut left = editor();
        left.set_checkpoint(Some(left.document_snapshot()));
        let state = json!({"tracks": {"view_start": 4800.0, "view_len": 9600.0}});
        let Value::Object(state) = state else {
            unreachable!()
        };
        Converse::kept(&mut left, state.clone());
        let written = left.document_snapshot();
        assert_eq!(written.views[0].kept, state);
        assert!(!left.unsaved_contents(), "a view is no edit");

        let mut reopened = editor();
        reopened.file_mut().opened(&written);
        reopened.file_mut().doc = Some(written);
        let window = reopened.window(10, 11);
        assert_eq!(window["kept"], Value::Object(state));
    }

    #[test]
    fn a_restored_sequence_checkpoint_is_clean_while_its_id_watermark_is_kept() {
        use clausters_document::events::{Event, EventSequence, EventsIntent};
        let mut editor = MultitrackEditor::new(Multitrack::new(), SR, 0);
        let sequence = std::sync::Arc::new(std::sync::Mutex::new(EventSequence::default()));
        editor.bind_sequence(SourceId(7), sequence.clone());
        editor.set_checkpoint(Some(editor.document_snapshot()));
        let before = sequence.lock().unwrap().state();
        sequence
            .lock()
            .unwrap()
            .edit(EventsIntent::Add {
                event: Event::new(0.0, json!({"midinote":60})),
            })
            .unwrap();
        assert!(editor.unsaved_contents());
        sequence.lock().unwrap().edit(before).unwrap();
        assert!(
            !editor.unsaved_contents(),
            "undo restores the checkpoint's contents"
        );
        assert_eq!(sequence.lock().unwrap().next_id, 1);
        assert!(!editor.unsaved_contents());
        let released = editor.replace_document_binding().unwrap();
        let clausters_document::file::Location::Events { sequence } =
            &released.snapshot.doc.sources[&SourceId(7)].location
        else {
            panic!()
        };
        assert_eq!(
            sequence.next_id, 1,
            "the written id watermark must not go back"
        );
    }

    /// Two tracks: the first holding boxes 12 and 13, the second box 22.
    fn editor() -> MultitrackEditor {
        let mut first = Track::new(NodeId(10), NodeId(11));
        first.take_lanes[0].regions = vec![region(12, 0.0), region(13, 4.0)];
        let mut second = Track::new(NodeId(20), NodeId(21));
        second.take_lanes[0].regions = vec![region(22, 0.0)];
        let multitrack = Multitrack {
            tracks: vec![first, second],
            ..Multitrack::default()
        };
        let mut editor = MultitrackEditor::new(multitrack, SR, 1);
        editor.set_sources(HashMap::from([(SourceId(1), 7)]));
        editor.chrome(None, Transport::Unnumbered, "multitrack", (1000, 560));
        editor.window(40, 41);
        editor.set_window(Some(39));
        editor
    }

    /// **What an edit reaches is all the window has to be told**: each value set
    /// on a multitrack that draws a bit of everything, and what the answer says
    /// of the multitrack's widget laid over the picture before it is the
    /// picture after. A value is told in a few props and never the boxes.
    #[test]
    fn what_a_value_reaches_is_all_the_window_is_told() {
        let mut ed = editor();
        {
            let curve = |id: u64, port: Value, points: usize| {
                let mut curve = clausters_document::multitrack::Automation::new(
                    NodeId(id),
                    clausters_document::Opaque(port),
                );
                curve.visible = true;
                curve.points = (0..points)
                    .map(|at| clausters_document::Point {
                        at: Second(at as f64),
                        value: 0.5,
                        data: clausters_document::Opaque::default(),
                    })
                    .collect();
                curve
            };
            let verb = json!({"id": 1, "def": "verb", "values": {"room": 0.5}});
            let mut mt = ed.multitrack();
            let verb: clausters_document::multitrack::Effect =
                serde_json::from_value(verb).unwrap();
            let first = &mut mt.tracks[0];
            first.effects.push(verb.clone());
            first.automation = vec![
                curve(90, json!({"port": "gain"}), 0),
                curve(91, json!({"port": "pan"}), 2),
                curve(92, json!({"owner": "fx/1", "port": "room"}), 0),
            ];
            let held = &mut first.take_lanes[0].regions[0];
            held.fade_in = Some(clausters_document::multitrack::Fade::of(Second(0.3)));
            held.effects.push(verb);
            held.automation = vec![
                curve(93, json!({"port": "gain"}), 0),
                curve(94, json!({"port": "pan"}), 2),
            ];
        }
        // the window knows what it draws
        ed.window(40, 41);
        let values = [
            ("track/10/gain", 0.25),
            ("track/20/pan", 0.5),
            ("track/20/width", 0.5),
            ("track/10/mute", 1.0),
            ("track/10/solo", 1.0),
            ("track/10/fx/1/room", 0.75),
            ("region/12/gain", 0.5),
            ("region/13/pan", 0.5),
            ("region/12/mute", 1.0),
            ("region/12/fx/1/room", 0.25),
            ("master/gain", 0.5),
        ];
        for (seq, (name, value)) in (2..).zip(values) {
            let mut window = ed.picture(40);
            let id = i64::from(ed.parameter(name));
            let said = ed.event(&event(id, seq, 1, "", vec![json!(value)]), seq);
            assert!(said.changed, "{name}: {said:?}");
            let told: Map<String, Value> = match said.answer {
                Some(Answer::Push { corrections, .. }) => corrections
                    .into_iter()
                    .filter(|c| c.widget == 40)
                    .filter_map(|c| c.props.as_object().cloned())
                    .flatten()
                    .collect(),
                _ => Map::new(),
            };
            if !name.ends_with("solo") {
                assert!(!told.contains_key("clips"), "{name}: the boxes again");
                assert!(told.len() <= 3, "{name}: {:?}", told.keys());
            }
            window.extend(told);
            let after = ed.picture(40);
            for (key, value) in &after {
                assert_eq!(window.get(key), Some(value), "{name} left {key} untold");
            }
        }
    }

    /// **A copy of boxes is the regions whole, and a paste keeps all of
    /// them**: a box with its fades, a level, a pan and a curve copied by the
    /// hand's verb and pasted on the other track keeps each, with new ids;
    /// a cut takes the regions out and is one entry of the history.
    #[test]
    fn a_copy_of_boxes_carries_the_regions_whole() {
        let mut ed = editor();
        {
            let mut mt = ed.multitrack();
            let held = &mut mt.tracks[0].take_lanes[0].regions[0];
            held.level = 0.5;
            held.pan = 0.25;
            held.fade_in = Some(clausters_document::multitrack::Fade::of(Second(0.3)));
            held.muted = true;
            held.automation
                .push(clausters_document::multitrack::Automation::new(
                    NodeId(90),
                    clausters_document::Opaque(json!({"port": "gain"})),
                ));
        }
        let copied = ed.event(&event(40, 1, 1, "copy", vec![json!("12")]), 1);
        let doc = copied
            .clipboard
            .clone()
            .expect("a copy puts the regions on the clipboard");
        assert!(copied.record.is_none(), "a copy is no edit");
        let pasted = ed.event(
            &event(
                40,
                2,
                1,
                "paste",
                vec![json!(SR * 6.0), json!(1), json!(doc)],
            ),
            1,
        );
        assert!(pasted.record.is_some(), "a paste is one entry");
        let mt = ed.multitrack();
        let original = &mt.tracks[0].take_lanes[0].regions[0];
        let copy = mt.tracks[1].take_lanes[0]
            .regions
            .iter()
            .find(|r| r.position == Second(6.0))
            .expect("pasted on the second track at the cursor");
        assert_ne!(copy.id, original.id);
        assert_ne!(copy.automation[0].id, original.automation[0].id);
        assert_eq!(
            (copy.level, copy.pan, copy.muted, &copy.fade_in),
            (
                original.level,
                original.pan,
                original.muted,
                &original.fade_in
            )
        );
        drop(mt);
        let cut = ed.event(&event(40, 3, 2, "cut", vec![json!("13")]), 2);
        assert!(cut.clipboard.is_some() && cut.record.is_some());
        assert!(ed.multitrack().locate(NodeId(13)).is_none());
    }

    /// The editor's multitrack with a gain curve on each track, shown: a
    /// ramp from 0 to 1 over eight seconds on the first, flat at 1 on the
    /// second. Its rows are the first track, its curve, the second, its
    /// curve.
    fn curved() -> MultitrackEditor {
        let ed = editor();
        {
            let mut mt = ed.multitrack();
            for (t, id, from) in [(0, 90, 0.0), (1, 91, 1.0)] {
                let mut curve = clausters_document::multitrack::Automation::new(
                    NodeId(id),
                    clausters_document::Opaque(json!({"port": "gain"})),
                );
                curve.visible = true;
                curve.points = [(0.0, from), (8.0, 1.0)]
                    .iter()
                    .map(|(at, value)| clausters_document::Point {
                        at: Second(*at),
                        value: *value,
                        data: Default::default(),
                    })
                    .collect();
                mt.tracks[t].automation.push(curve);
            }
            mt.markers.push(clausters_document::multitrack::Marker::new(
                NodeId(80),
                Second(3.0),
            ));
        }
        ed
    }

    fn menu(ed: &mut MultitrackEditor, verb: &str, seq: i64) -> Outcome {
        ed.event(&event(39, seq, 1, crate::turn::MENU, vec![json!(verb)]), 1)
    }

    /// **An area over two tracks and their curves is cut and pasted
    /// elsewhere**: a sweep across the four rows names the area, a cut with
    /// no box held takes it, and its paste writes the regions and each
    /// curve's span onto the curve of the same port where it lands.
    #[test]
    fn an_area_swept_over_two_tracks_is_cut_and_pasted_with_its_curves() {
        let mut ed = curved();
        let swept = vec![json!(SR), json!(SR), json!(0.0), json!(4.0), json!(true)];
        ed.event(&event(40, 1, 1, "selection", swept), 1);
        let area = ed.area().expect("an area");
        assert_eq!(area.rects.len(), 4, "two contents and two curves");
        let cut = ed.event(&event(40, 2, 1, "cut", vec![]), 1);
        let doc = cut.clipboard.clone().expect("the area is on the clipboard");
        assert!(cut.record.is_some(), "a cut is one entry");
        {
            let mt = ed.multitrack();
            let spans: Vec<f64> = mt.tracks[0].take_lanes[0]
                .regions
                .iter()
                .map(|r| r.position.0)
                .collect();
            assert_eq!(spans, [0.0, 4.0], "box 12 cut at the area, the gap left");
            assert_eq!(mt.tracks[0].take_lanes[0].regions[0].length, Second(1.0));
        }
        let pasted = ed.event(
            &event(
                40,
                3,
                2,
                "paste",
                vec![json!(SR * 6.0), json!(0), json!(doc)],
            ),
            2,
        );
        assert!(pasted.record.is_some());
        let mt = ed.multitrack();
        assert!(
            mt.tracks[1].take_lanes[0]
                .regions
                .iter()
                .any(|r| r.position == Second(6.0)),
            "the second row landed on the second track"
        );
        let gain = &mt.tracks[0].automation[0].points;
        let at = |t| clausters_document::multitrack::nodes::value_at(gain, Second(t));
        assert!(
            (at(6.5) - 0.1875).abs() < 1e-9,
            "the ramp's span from 1 to 2, at 6"
        );
    }

    /// **Delete time closes a gap across all tracks, curves and markers**
    /// under a ripple over all tracks, which the window's menu chose; one
    /// entry, which one undo puts back.
    #[test]
    fn delete_time_closes_a_gap_across_all_tracks_curves_and_markers() {
        let mut ed = curved();
        assert!(menu(&mut ed, "delete_time", 1).answer.is_some());
        assert!(
            ed.multitrack().markers[0].at == Second(3.0),
            "no range, no verb"
        );
        menu(&mut ed, "ripple_all", 2);
        assert_eq!(
            ed.policies().ripple,
            clausters_document::multitrack::area::Ripple::All
        );
        let actions = ed.actions(true, true, None);
        assert!(actions["ripple_all"].checked == Some(true));
        let swept = vec![json!(2.0 * SR), json!(SR), json!(true)];
        ed.event(&event(40, 3, 1, "selection", swept), 1);
        let out = menu(&mut ed, "delete_time", 4);
        let record = out.record.expect("one entry");
        {
            let mt = ed.multitrack();
            assert_eq!(mt.markers[0].at, Second(2.0));
            assert_eq!(mt.tracks[0].take_lanes[0].regions[1].position, Second(3.0));
            let gain = &mt.tracks[0].automation[0].points;
            let at = clausters_document::multitrack::nodes::value_at(gain, Second(4.0));
            assert!((at - 5.0 / 8.0).abs() < 1e-9, "the curve closed too");
        }
        for leg in record.legs.iter().rev() {
            assert!(ed.apply(&leg.backward).applied);
        }
        assert_eq!(ed.multitrack().markers[0].at, Second(3.0), "undone");
    }

    /// **A section's verb from the ruler's menu acts on the section it was
    /// opened over**, named by its place as the ruler counts them, in the
    /// JSON text the host's wire carries -- with the position cursor
    /// nowhere near it.
    #[test]
    fn a_section_verb_from_the_ruler_acts_on_its_span() {
        let mut ed = curved();
        ed.window(40, 41);
        for (seq, (start, end)) in [(1, (0.0, 1.0)), (2, (2.0, 3.0))] {
            let section = json!({"start": start, "end": end});
            ed.event(&event(39, seq, seq, "add_section", vec![section]), seq);
        }
        assert_eq!(ed.multitrack().sections.len(), 2);
        let out = ed.event(
            &event(39, 3, 3, "delete_section", vec![json!(r#"{"span": 1}"#)]),
            3,
        );
        assert_eq!(out.record.expect("one entry").label, "delete a section");
        let sections = &ed.multitrack().sections;
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].span.start, Second(0.0), "the other one stays");
    }

    /// **The ruler names what the multitrack names on its timeline**: the
    /// markers and a section added by a verb, told to the strip at once; and
    /// a marker a hand leaves on it, renames or takes away is the
    /// multitrack's, each one entry.
    #[test]
    fn the_ruler_names_the_sections_and_the_markers() {
        let mut ed = curved();
        ed.window(40, 41);
        assert_eq!(ed.picture(41)["markers"], json!([3.0 * SR, "", ""]));
        assert_eq!(ed.picture(41)["spans"], json!([]));
        let out = ed.event(
            &event(
                39,
                1,
                1,
                "add_section",
                vec![json!({"start": 0.0, "end": 2.0, "name": "intro"})],
            ),
            1,
        );
        let told = serde_json::to_string(&out.answer).unwrap();
        assert!(
            told.contains(r#""spans":[0.0,96000.0,"intro",""]"#),
            "{told}"
        );
        // a section's end and its name, edited on the ruler: one entry
        let edited = vec![json!(0.0), json!(3.0 * SR), json!("verse"), json!("")];
        let out = ed.event(&event(41, 9, 9, "spans", edited), 9);
        let record = out.record.expect("one entry");
        assert_eq!(record.label, "edit a section");
        {
            let mt = ed.multitrack();
            assert_eq!(mt.sections[0].span.end, Second(3.0));
            assert_eq!(mt.sections[0].name.as_deref(), Some("verse"));
        }
        for leg in record.legs.iter().rev() {
            assert!(ed.apply(&leg.backward).applied);
        }
        assert_eq!(ed.multitrack().sections[0].span.end, Second(2.0), "undone");

        // a second marker left on the strip, then the first renamed
        let both = vec![
            json!(SR),
            json!("cue"),
            json!(""),
            json!(3.0 * SR),
            json!(""),
            json!(""),
        ];
        let out = ed.event(&event(41, 2, 2, "markers", both), 2);
        assert!(out.record.is_some(), "one entry");
        let names = |ed: &MultitrackEditor| -> Vec<(f64, Option<String>)> {
            let mut m: Vec<_> = ed
                .multitrack()
                .markers
                .iter()
                .map(|m| (m.at.0, m.name.clone()))
                .collect();
            m.sort_by(|a, b| a.0.total_cmp(&b.0));
            m
        };
        assert_eq!(names(&ed), [(1.0, Some("cue".into())), (3.0, None)]);
        let renamed = vec![
            json!(SR),
            json!("cue"),
            json!(""),
            json!(3.0 * SR),
            json!("drop"),
            json!(""),
        ];
        ed.event(&event(41, 3, 3, "markers", renamed), 3);
        assert_eq!(names(&ed)[1], (3.0, Some("drop".into())));
        assert!(
            ed.multitrack().markers.iter().any(|m| m.id == NodeId(80)),
            "the same marker"
        );
        let out = ed.event(
            &event(
                41,
                4,
                4,
                "markers",
                vec![json!(SR), json!("cue"), json!("")],
            ),
            4,
        );
        assert_eq!(names(&ed), [(1.0, Some("cue".into()))]);
        for leg in out.record.expect("one entry").legs.iter().rev() {
            assert!(ed.apply(&leg.backward).applied);
        }
        assert_eq!(names(&ed).len(), 2, "undone");
    }

    /// **A multitrack opens with its position cursor at the start**, as in
    /// any multitrack editor: a verb at the cursor acts there before a click
    /// moves it, and wherever a click or a script puts it after.
    #[test]
    fn a_multitrack_opens_with_its_cursor_at_the_start() {
        let mut ed = editor();
        assert_eq!(ed.cursor(), 0.0);
        ed.event(&event(40, 1, 1, "marked", vec![json!("13")]), 1);
        assert!(ed.actions(false, false, None)["spot"].enabled);
        let at = |ed: &MultitrackEditor| {
            let mt = ed.multitrack();
            let r = &mt.tracks[0].take_lanes[0].regions;
            r.iter().find(|r| r.id == NodeId(13)).map(|r| r.position)
        };
        ed.set_cursor(6.0);
        menu(&mut ed, "spot", 2);
        assert_eq!(at(&ed), Some(Second(6.0)));
        let out = menu(&mut ed, "trim_end", 3);
        assert!(
            out.record.is_none(),
            "the cursor at its start trims nothing"
        );
        ed.set_cursor(7.0);
        menu(&mut ed, "trim_end", 4);
        let mt = ed.multitrack();
        let r = mt.tracks[0].take_lanes[0]
            .regions
            .iter()
            .find(|r| r.id == NodeId(13));
        assert_eq!(r.map(|r| r.length), Some(Second(1.0)));
    }

    /// **A quantize is the owner's, and moves a group whole**: the
    /// multitrack hands its key to the owner, which moves each group by
    /// what its earliest member's snap point needs to land on the grid, so
    /// the members keep their distances; the host used to snap each box on
    /// its own, and a group's offsets changed.
    #[test]
    fn a_quantize_from_the_multitrack_moves_a_group_whole() {
        let mut ed = editor();
        ed.set_grid(1.0);
        {
            let mut mt = ed.multitrack();
            mt.tracks[0].take_lanes[0].regions[1].position = Second(4.3);
            mt.tracks[1].take_lanes[0].regions[0].position = Second(5.1);
        }
        ed.event(
            &event(40, 1, 1, "marked", vec![json!("13"), json!("22")]),
            1,
        );
        menu(&mut ed, "group", 2);
        let out = ed.event(&event(40, 3, 1, "quantize", vec![]), 1);
        assert!(out.record.is_some(), "one entry");
        {
            let mt = ed.multitrack();
            let (a, b) = (
                mt.tracks[0].take_lanes[0].regions[1].position.get(),
                mt.tracks[1].take_lanes[0].regions[0].position.get(),
            );
            assert!((a - 4.0).abs() < 1e-9, "the earliest on the grid: {a}");
            assert!((b - 4.8).abs() < 1e-9, "the other 0.8 s after it: {b}");
        }
        // already on the grid, it says so; with no grid, that
        let again = ed.event(&event(40, 4, 1, "quantize", vec![]), 1);
        assert!(again.record.is_none());
        assert!(
            serde_json::to_string(&again.answer)
                .unwrap()
                .contains("already on the grid")
        );
        ed.set_grid(0.0);
        assert!(!ed.actions(false, false, None)["quantize"].enabled);
        let none = ed.event(&event(40, 5, 1, "quantize", vec![]), 1);
        assert!(
            serde_json::to_string(&none.answer)
                .unwrap()
                .contains(region_verbs::NO_GRID)
        );
    }

    /// **A verb's edit is drawn by the owner**: the window drew nothing of
    /// it, so the answer corrects the boxes where the edit put them. A nudge
    /// from the menu moved the region and left its box where it was.
    #[test]
    fn a_verb_corrects_the_boxes_it_moved() {
        let mut ed = editor();
        ed.event(&event(40, 1, 1, "marked", vec![json!("12")]), 1);
        let out = menu(&mut ed, "nudge_later", 2);
        let Some(Answer::Push { corrections, .. }) = out.answer else {
            panic!("the window is corrected: {:?}", out.answer);
        };
        let clips = corrections
            .iter()
            .find(|c| c.widget == 40)
            .and_then(|c| c.props.get("clips").cloned())
            .expect("the boxes corrected");
        let clips = clips.as_array().expect("a flat list");
        let at = clips
            .chunks(7)
            .find(|c| c[0] == json!("12"))
            .map(|c| c[2].as_f64().unwrap_or_default());
        assert_eq!(at, Some(crate::DEFAULT_GRID * SR), "box 12 one step later");
    }

    /// **The verbs over the boxes held, by the window and by a script**: a
    /// nudge by one grid step, a group taken whole by the hand and moved
    /// whole, a linked repeat whose reverse reaches every copy and not the
    /// box it was not linked to, and each one entry an undo puts back.
    #[test]
    fn the_region_verbs_act_on_the_boxes_held() {
        let mut ed = editor();
        ed.event(&event(40, 1, 1, "marked", vec![json!("12")]), 1);
        let out = menu(&mut ed, "nudge_later", 2);
        let step = crate::DEFAULT_GRID;
        assert_eq!(
            ed.multitrack().tracks[0].take_lanes[0].regions[0].position,
            Second(step)
        );
        let record = out.record.expect("one entry");
        for leg in record.legs.iter().rev() {
            assert!(ed.apply(&leg.backward).applied);
        }
        assert_eq!(
            ed.multitrack().tracks[0].take_lanes[0].regions[0].position,
            Second(0.0)
        );
        // a group: held whole once one member is taken
        ed.event(
            &event(40, 3, 1, "marked", vec![json!("12"), json!("22")]),
            1,
        );
        menu(&mut ed, "group", 4);
        let taken = ed.event(&event(40, 5, 1, "marked", vec![json!("22")]), 1);
        assert!(
            serde_json::to_string(&taken.answer)
                .unwrap()
                .contains("selected"),
            "the window told to hold the group"
        );
        assert_eq!(ed.held.len(), 2);
        // a script names its numbers: a repeat of box 13, linked
        ed.event(
            &event(
                39,
                6,
                1,
                "repeat",
                vec![json!({"regions": [13], "times": 2, "linked": true})],
            ),
            1,
        );
        let copies: Vec<NodeId> = ed.multitrack().tracks[0].take_lanes[0]
            .regions
            .iter()
            .filter(|r| r.link.is_some())
            .map(|r| r.id)
            .collect();
        assert_eq!(copies.len(), 3, "the box and its two copies, linked");
        ed.event(
            &event(39, 7, 1, "reverse", vec![json!({"regions": [copies[2].0]})]),
            1,
        );
        let mt = ed.multitrack();
        let lane = &mt.tracks[0].take_lanes[0].regions;
        assert!(lane.iter().filter(|r| r.link.is_some()).all(|r| r.reverse));
        assert!(!lane[0].reverse, "box 12 is linked to nothing");
    }

    /// **A box moved while automation follows carries its track's curve
    /// under it**; without, the curve stays.
    #[test]
    fn a_box_moved_while_automation_follows_carries_its_curve() {
        let mut ed = curved();
        {
            let mut mt = ed.multitrack();
            mt.tracks[1].automation[0].points[0].value = 0.0;
        }
        menu(&mut ed, "follows", 1);
        assert!(ed.policies().follows);
        let moved = boxes(&[("12", "10", 0.0), ("13", "10", 4.0), ("22", "20", 5.0)]);
        ed.event(&event(40, 2, 1, "clips", moved), 1);
        let mt = ed.multitrack();
        let gain = &mt.tracks[1].automation[0].points;
        let at = |t| clausters_document::multitrack::nodes::value_at(gain, Second(t));
        assert!(
            (at(6.0) - 0.125).abs() < 1e-9,
            "the span from 0 to 2 is at 5"
        );
        assert!(
            (at(4.0) - 0.5).abs() < 1e-9,
            "the slope before it unchanged"
        );
    }

    /// **A gesture lands whole or not at all**: one whose second edit is
    /// refused leaves the first unmade, records nothing, keeps the version,
    /// and hands the window back what to draw with the reason.
    #[test]
    fn a_gesture_with_a_refused_edit_leaves_the_multitrack_as_it_was() {
        let mut ed = editor();
        let start = ed.multitrack().clone();
        let place = |region: u64, track: u64, lane: u64, at: f64| {
            serde_json::to_value(MultitrackIntent::PlaceRegion {
                region: NodeId(region),
                track: NodeId(track),
                take_lane: NodeId(lane),
                position: Second(at),
                layer: 0,
            })
            .unwrap()
        };
        let mut out = Outcome::default();
        let (why, corrections) = ed.edited(
            vec![place(12, 10, 11, 8.0), place(99, 10, 11, 1.0)],
            "move".into(),
            &mut out,
        );
        assert!(why.is_some(), "the refusal says why");
        assert!(!corrections.is_empty(), "and the window is handed back");
        assert_eq!(
            *ed.multitrack(),
            start,
            "the first move is not left standing"
        );
        assert!(out.record.is_none());
        assert_eq!(out.version, 0);

        // the same move alone lands, recorded as one entry
        let mut out = Outcome::default();
        let (why, _) = ed.edited(vec![place(12, 10, 11, 8.0)], "move".into(), &mut out);
        assert_eq!(why, None);
        assert_eq!(out.record.map(|r| r.legs.len()), Some(1));
    }

    /// **The window that is the multitrack's one holder asks before it closes
    /// with something unsaved**, in the form it holds: Save writes and
    /// closes, Don't save closes, Cancel keeps it. A window a client holds,
    /// or one with nothing unsaved, closes at once.
    #[test]
    fn the_multitracks_one_window_asks_before_a_close_loses_work() {
        let ids = crate::closing::Ids {
            dialog: 51,
            save: 52,
            discard: 53,
            cancel: 54,
        };
        let close = || event(39, 1, 1, crate::closing::VERB, vec![]);
        // a client's: no form, no asking, and closing loses nothing
        let mut client = editor();
        assert_eq!(client.window(40, 41)["ask_close"], false);
        client.set_unsaved(true);
        assert!(client.event(&close(), 1).close);
        // the standalone host's: the form is in the window, and it asks
        let mut alone = editor();
        alone.set_close_form(Some(ids));
        alone.set_asks_to_close(true);
        let window = alone.window(40, 41);
        assert_eq!(window["ask_close"], true);
        let held = window["children"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(
            (held["id"].clone(), held["open"].clone()),
            (json!(51), json!(false))
        );
        assert!(alone.event(&close(), 1).close, "nothing unsaved: at once");
        alone.set_unsaved(true);
        let out = alone.event(&close(), 1);
        assert!(!out.close);
        let Some(Answer::Push { corrections, .. }) = out.answer else {
            panic!("the form shown")
        };
        assert_eq!(
            (corrections[0].widget, corrections[0].props.clone()),
            (51, json!({"open": 1}))
        );
        // Cancel keeps the window; Don't save closes; Save saves, then closes
        let said = |editor: &mut MultitrackEditor, widget: i64| {
            editor.event(&event(widget, 2, 1, "click", vec![]), 1)
        };
        let out = said(&mut alone, 54);
        assert!(!out.close && !out.save);
        alone.event(&close(), 1);
        let out = said(&mut alone, 53);
        assert!(out.close && !out.save);
        alone.event(&close(), 1);
        let out = said(&mut alone, 52);
        assert!(out.close && out.save);
    }

    fn event(widget: i64, seq: i64, against: i64, tag: &str, values: Vec<Value>) -> Event {
        let mut args = vec![json!(widget), json!(seq), json!(against), json!(tag)];
        args.extend(values);
        Event {
            addr: "/gui_event".into(),
            args,
        }
    }

    fn boxes(entries: &[(&str, &str, f64)]) -> Vec<Value> {
        entries
            .iter()
            .flat_map(|(name, row, at)| {
                [
                    json!(name),
                    json!(row),
                    json!(at * SR),
                    json!(2.0 * SR),
                    json!(0.0),
                    json!(""),
                    json!(7),
                ]
            })
            .collect()
    }

    fn position(editor: &MultitrackEditor) -> f64 {
        editor.multitrack().tracks[0].take_lanes[0].regions[0]
            .position
            .0
    }

    /// **The editor joins cuts of its own joins flat** *(found 2026-09-13 by
    /// the user: a join of joins was refused as nested more than four deep)*.
    /// The first join mints a source and the editor keeps its segments; a
    /// second join over the joined box reads through them, so what it mints
    /// names the take and never the first join.
    #[test]
    fn the_editor_joins_cuts_of_its_own_joins_flat() {
        let over_take = |id: u64, at: f64, start: f64| {
            let mut region = Region::new(
                NodeId(id),
                Second(at),
                Second(1.0),
                Content::Unknown(Value::Null),
            );
            region.content = Content::window(Window {
                source: SourceRef {
                    source: SourceId(1),
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start,
                duration: 1.0,
            });
            region
        };
        // The take's halves swapped, and behind them a box that does not read
        // on from the second.
        let mut track = Track::new(NodeId(10), NodeId(11));
        track.take_lanes[0].regions = vec![
            over_take(12, 0.0, 1.0),
            over_take(13, 1.0, 0.0),
            over_take(14, 2.0, 1.5),
        ];
        let multitrack = Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        };
        let mut editor = MultitrackEditor::new(multitrack, SR, 1);
        editor.set_takes(HashMap::from([(
            SourceId(1),
            clausters_document::parts::TakeFile {
                path: "/work/take.wav".into(),
                peaks: Some("/work/take.peaks".into()),
                channels: 1,
                // long enough for the box behind the halves to read on
                frames: 3 * SR as u64,
                rate: SR,
            },
        )]));
        editor.chrome(None, Transport::Unnumbered, "multitrack", (1000, 560));
        editor.window(40, 41);
        editor.set_window(Some(39));

        let first = editor.event(&event(40, 1, 0, "join", vec![json!("12"), json!("13")]), 1);
        let [made] = first.minted.as_slice() else {
            panic!("the first join mints: {:?}", first.minted);
        };
        let made = made["id"].clone();

        // **And the window is told what the join is made of**: a list of
        // two parts of the take's file, its second half and then its first,
        // in the order they play -- drawn as the audio editor draws a file
        // made of parts, from the take's own peaks.
        let props = editor.props(40);
        let list = &props["lists"][made.as_u64().expect("an id").to_string()];
        let parts: Vec<(Value, Value, Value)> = list["parts"]
            .as_array()
            .unwrap_or_else(|| panic!("the join is listed: {props:?}"))
            .iter()
            .map(|p| (p["path"].clone(), p["start"].clone(), p["frames"].clone()))
            .collect();
        let half = json!(SR as u64);
        assert_eq!(
            parts,
            [
                (json!("/work/take.wav"), half.clone(), half.clone()),
                (json!("/work/take.wav"), json!(0), half),
            ],
            "the joined box, drawn from the parts of the take it is made of"
        );
        assert_eq!(list["parts"][0]["peaks"], json!("/work/take.peaks"));
        // ...and its box names it by its own id, as a take's names the take.
        let clips = props["clips"].as_array().expect("clips");
        assert!(
            clips.chunks(7).any(|c| c[0] == json!("12") && c[6] == made),
            "the joined box names the join: {clips:?}"
        );

        let second = editor.event(
            &event(40, 2, 0, "join", vec![json!("12"), json!("14")]),
            first.version,
        );
        let [minted] = second.minted.as_slice() else {
            panic!("the second join mints: {:?}", second.minted);
        };
        assert_ne!(
            minted["id"], made,
            "a new object, not the first join edited"
        );
        let parts = minted["location"]["parts"]
            .as_array()
            .unwrap_or_else(|| panic!("segments in {minted}"));
        assert_eq!(
            parts.len(),
            3,
            "the first join's two spans, then the take's"
        );
        assert!(
            parts.iter().all(|p| p["source"]["source"] == json!(1)),
            "every segment names the take, none the first join: {parts:?}"
        );
    }

    /// **A move is applied, recorded with its inverse and acknowledged**, and
    /// the inverse puts the multitrack back.
    #[test]
    fn a_move_reaches_the_multitrack_and_its_inverse_puts_it_back() {
        let mut ed = editor();
        let moved = boxes(&[("12", "10", 2.0), ("13", "10", 4.0), ("22", "20", 0.0)]);
        let out = ed.event(&event(40, 5, 1, "clips", moved), 1);
        assert_eq!(out.turn, Kind::Route);
        assert!(out.changed);
        assert_eq!(out.version, 2);
        assert_eq!(position(&ed), 2.0);
        assert_eq!(
            out.answer,
            Some(Answer::Ack {
                seq: 5,
                doc_version: 2,
                reason: None
            })
        );
        let record = out.record.expect("recorded");
        assert_eq!(record.legs.len(), 1, "one box moved");
        assert!(ed.apply(&record.legs[0].backward).applied);
        assert_eq!(position(&ed), 0.0);
        assert!(ed.apply(&record.legs[0].forward["edit"]).applied);
        assert_eq!(position(&ed), 2.0);
    }

    /// **A box dragged over another is answered with the crossfade**: the hand
    /// drew the move, and the owner tells the window what follows from it --
    /// the fade envelopes of both boxes, stretched over the overlap -- which
    /// no gesture on the box draws. The longer the overlap, the longer the
    /// crossfade.
    #[test]
    fn a_box_dragged_over_another_is_answered_with_the_crossfade() {
        let fades_of = |props: &Value, name: &str| -> Vec<f64> {
            props["points"]
                .as_array()
                .unwrap()
                .chunks(5)
                .filter(|p| p[0] == json!(name))
                .map(|p| p[1].as_f64().unwrap())
                .collect()
        };
        for (at, overlap) in [(3.0, 1.0), (3.5, 1.5)] {
            let mut ed = editor();
            // 12 is two seconds long, and 13 starts at four: 12 at three
            // overlaps it by one second, at three and a half by one and a half.
            let moved = boxes(&[("12", "10", at), ("13", "10", 4.0), ("22", "20", 0.0)]);
            let out = ed.event(&event(40, 5, 1, "clips", moved), 1);
            let Some(Answer::Push { corrections, .. }) = out.answer else {
                panic!("the crossfade is told: {:?}", out.answer);
            };
            assert_eq!(corrections[0].widget, 40);
            let props = &corrections[0].props;
            // 12 fades out over the overlap, from where 13 starts to its end...
            let twelve = fades_of(props, "fade:12");
            assert!(
                (twelve[3] - twelve[2] - overlap * SR).abs() < 1.0,
                "{twelve:?}"
            );
            // ...and 13 fades in over the same span.
            let thirteen = fades_of(props, "fade:13");
            assert!(
                (thirteen[1] - thirteen[0] - overlap * SR).abs() < 1.0,
                "{thirteen:?}"
            );
        }
    }

    /// **Snap to grid is the window's switch**, from G or the View menu: no
    /// edit, and the multitrack is told which way it now is.
    #[test]
    fn the_snap_to_grid_switch_is_the_window_s_verb() {
        let mut ed = editor();
        assert!(ed.snap(), "on unless turned off");
        let menu = event(39, 6, 1, crate::turn::MENU, vec![json!("snap")]);
        let out = ed.event(&menu, 1);
        assert!(!ed.snap());
        assert!(!out.changed && out.record.is_none(), "no edit");
        let Some(Answer::Push { corrections, .. }) = out.answer else {
            panic!("the window is told: {:?}", out.answer);
        };
        assert_eq!(corrections[0].props["grid_snap"], json!(false));
    }

    /// **The window's crossfade verb is an edit of the multitrack's
    /// defaults** -- recorded, undone -- and it acts on the edits that follow:
    /// the overlap a move made while it was on keeps the crossfade the move
    /// wrote into its fades, and a move made while it is off writes none. The
    /// state is the document's: the verb arrives here from the Edit menu, and
    /// a client sets the same default through `Multitrack.crossfade` with no
    /// window at all.
    #[test]
    fn the_crossfade_switch_acts_on_the_edits_that_follow() {
        let mut ed = editor();
        let fade_out = |ed: &MultitrackEditor, id: u64| {
            let multitrack = ed.multitrack();
            let (_, _, region) = multitrack.locate(NodeId(id)).unwrap();
            region.fade_out.clone()
        };
        let over = boxes(&[("12", "10", 3.0), ("13", "10", 4.0), ("22", "20", 0.0)]);
        let moved = ed.event(&event(40, 5, 1, "clips", over), 1);
        assert!(ed.multitrack().defaults.crossfade, "on unless turned off");
        let legs = moved.record.expect("the move is recorded").legs;
        assert!(legs.len() > 1, "the move and its crossfade are one entry");
        let crossed = fade_out(&ed, 12).expect("the move wrote the crossfade");
        assert!(crossed.crossfade && crossed.length.get() > 0.5);

        let menu = event(39, 6, 2, crate::turn::MENU, vec![json!("overlap_layer")]);
        let out = ed.event(&menu, 2);
        assert!(!ed.multitrack().defaults.crossfade);
        assert!(out.changed);
        let record = out.record.expect("recorded, so it can be undone");
        assert_eq!(
            fade_out(&ed, 12),
            Some(crossed),
            "turning it off changes no region"
        );
        let apart = boxes(&[("12", "10", 9.0), ("13", "10", 4.0), ("22", "20", 0.0)]);
        ed.event(&event(40, 7, 3, "clips", apart), 3);
        let crossed = fade_out(&ed, 12).expect("off, a move leaves the fades it finds");
        assert!(crossed.crossfade);
        assert!(ed.apply(&record.legs[0].backward).applied);
        assert!(ed.multitrack().defaults.crossfade, "undone");
    }

    /// **The real-time stretch's verbs are an edit of the multitrack's
    /// defaults**: the grains chosen from the Region menu are recorded and
    /// undone, and choosing what holds records nothing.
    #[test]
    fn the_real_time_stretch_is_the_multitrack_s_default() {
        use clausters_document::multitrack::RealTimeStretch;
        let mut ed = editor();
        assert_eq!(
            ed.multitrack().defaults.real_time_stretch,
            RealTimeStretch::Vocoder
        );
        let menu = |tag: &str, id| event(39, id, id, crate::turn::MENU, vec![json!(tag)]);
        let out = ed.event(&menu("stretch_wsola", 2), 2);
        assert_eq!(
            ed.multitrack().defaults.real_time_stretch,
            RealTimeStretch::Wsola
        );
        let record = out.record.expect("recorded, so it can be undone");
        let again = ed.event(&menu("stretch_wsola", 3), 3);
        assert!(again.record.is_none(), "what holds is no edit");
        assert!(ed.apply(&record.legs[0].backward).applied);
        assert_eq!(
            ed.multitrack().defaults.real_time_stretch,
            RealTimeStretch::Vocoder,
            "undone"
        );
    }

    /// A report of what already holds is not an edit: nothing recorded, the
    /// version unmoved, and the stamp still answered.
    #[test]
    fn a_report_of_what_holds_is_not_an_edit() {
        let mut ed = editor();
        let held = boxes(&[("12", "10", 0.0), ("13", "10", 4.0), ("22", "20", 0.0)]);
        let out = ed.event(&event(40, 3, 1, "clips", held), 1);
        assert!(!out.changed && out.record.is_none());
        assert_eq!(out.version, 1);
        assert!(matches!(out.answer, Some(Answer::Ack { seq: 3, .. })));
    }

    /// **The position cursor is kept in seconds, told, and is not an edit.**
    /// **The multitrack's time ruler counts in the window's unit**: bars and
    /// beats at first, over the multitrack and facing it; a ruler verb is the
    /// window's, corrects the strip and the multitrack, and records nothing.
    #[test]
    fn the_ruler_counts_in_the_unit_the_window_chooses() {
        let mut ed = editor();
        let window = ed.window(40, 41);
        let ruler = &crate::panels::work_in(&window).unwrap()["children"][0];
        assert_eq!(
            ruler["id"], 41,
            "the ruler over the tracks, the dock's work"
        );
        assert_eq!(ruler["axes"]["x"]["unit"], "beats", "{window}");
        assert_eq!(ruler["axes"]["x"]["dir"], "down", "facing the multitrack");
        assert_eq!(
            ed.actions(false, false, None)["ruler_beats"].checked,
            Some(true)
        );
        let out = ed.event(&event(39, 2, 1, "ruler_samples", vec![]), 1);
        assert!(!out.changed, "the window's, no edit");
        let told = serde_json::to_string(&out.answer).unwrap();
        assert!(told.contains("\"ruler\":\"samples\""), "{told}");
        assert!(told.contains("\"ruler_strip\":false"), "{told}");
        assert_eq!(
            ed.actions(false, false, None)["ruler_samples"].checked,
            Some(true)
        );
    }

    /// **The views follow the playing cursor as the window chooses**: not
    /// at all at first; a follow verb is the window's, states the mode on
    /// the strip the host moves the views by, and records nothing.
    #[test]
    fn the_views_follow_the_cursor_as_the_window_chooses() {
        let mut ed = editor();
        let window = ed.window(40, 41);
        let ruler = &crate::panels::work_in(&window).unwrap()["children"][0];
        assert_eq!(ruler["axes"]["x"]["follow"], "off", "{window}");
        assert_eq!(
            ed.actions(false, false, None)["follow_off"].checked,
            Some(true)
        );
        let out = ed.event(&event(39, 2, 1, "follow_continuous", vec![]), 1);
        assert!(
            !out.changed && out.record.is_none(),
            "the window's, no edit"
        );
        let told = serde_json::to_string(&out.answer).unwrap();
        assert!(told.contains("\"widget\":41"), "{told}");
        assert!(told.contains("\"follow\":\"continuous\""), "{told}");
        assert_eq!(
            ed.actions(false, false, None)["follow_continuous"].checked,
            Some(true)
        );
        assert_eq!(
            ed.actions(false, false, None)["follow_off"].checked,
            Some(false)
        );
    }

    #[test]
    fn a_locate_places_the_cursor_and_edits_nothing() {
        let mut ed = editor();
        let out = ed.event(&event(41, 2, 1, "locate", vec![json!(4.0 * SR)]), 1);
        assert_eq!(out.locate, Some(4.0));
        assert_eq!(ed.cursor(), 4.0);
        assert!(!out.changed);
        assert_eq!(
            Value::Object(ed.props(41)),
            json!({ "cursor": 4.0 * SR, "ruler": "beats", "follow": "off", "markers": [], "spans": [] }),
            "the ruler reports the editor's own copy, and what the multitrack names"
        );
    }

    /// **A box of samples is drawn as either of the audio editor's pictures
    /// of its take**: the View menu's two verbs set the window's `view`,
    /// which edits nothing, and the menu shows which is on.
    #[test]
    fn the_view_menu_draws_the_boxes_of_samples_as_waveforms_or_spectrograms() {
        let mut ed = editor();
        assert_eq!(ed.picture(40)["view"], "trace");
        let out = ed.event(&event(39, 2, 1, VIEW_SPECTROGRAM_VERB, vec![]), 1);
        assert!(!out.changed && out.record.is_none());
        assert_eq!(ed.picture(40)["view"], "spectrogram");
        let told = serde_json::to_value(&out.answer).unwrap();
        assert!(told.to_string().contains("spectrogram"), "{told}");
        let actions = ed.actions(false, false, None);
        assert!(actions[VIEW_SPECTROGRAM_VERB].checked == Some(true));
        assert!(actions[VIEW_WAVE_VERB].checked == Some(false));
        ed.event(&event(39, 3, 1, VIEW_WAVE_VERB, vec![]), 1);
        assert_eq!(ed.picture(40)["view"], "trace");
    }

    /// **A window defined again draws what the corrections said**: its
    /// multitrack carries the window's own props (the folders' toggles,
    /// the picture of the boxes), so a panel shown keeps them.
    #[test]
    fn a_window_defined_again_keeps_the_fold_toggles_and_the_view() {
        fn find(def: &Value, id: i64) -> Option<&Value> {
            if def["id"].as_i64() == Some(id) {
                return Some(def);
            }
            def.get("children")?
                .as_array()?
                .iter()
                .find_map(|c| find(c, id))
        }
        let mut ed = editor();
        ed.event(&event(39, 2, 1, VIEW_SPECTROGRAM_VERB, vec![]), 1);
        let def = ed.window(40, 41);
        let multitrack = find(&def, 40).expect("the multitrack in the window");
        for (key, value) in ed.picture(40) {
            if ["view", "folded", "fx_ports", "sel_start", "sel_len"].contains(&key.as_str()) {
                assert_eq!(multitrack[&key], value, "{key}");
            }
        }
        assert_eq!(multitrack["view"], "spectrogram");
        assert!(multitrack.get("folded").is_some());
    }

    /// **A selection let go puts the position cursor at its start**, the
    /// window told, and asks a loop in progress to follow it with the head
    /// placed in it; a sweep still moving asks only the loop.
    #[test]
    fn a_selection_let_go_puts_the_cursor_at_its_start() {
        let mut ed = editor();
        let moving = ed.event(
            &event(40, 2, 1, "selection", vec![json!(2.0 * SR), json!(SR)]),
            1,
        );
        assert_eq!(moving.follow, Some(false));
        assert_eq!(moving.locate, None, "the cursor stays while it sweeps");
        let let_go = ed.event(
            &event(
                40,
                3,
                1,
                "selection",
                vec![json!(2.0 * SR), json!(SR), json!(true)],
            ),
            1,
        );
        assert_eq!(let_go.follow, Some(true));
        assert_eq!(let_go.locate, Some(2.0));
        assert_eq!(ed.cursor(), 2.0);
        assert_eq!(ed.range(), Some((2.0, 3.0)));
        let told = serde_json::to_value(&let_go.answer).unwrap();
        assert!(
            told.to_string().contains("\"cursor\""),
            "the window is told: {told}"
        );
    }

    /// **An edit made against a picture that is gone is refused**, and the
    /// multitrack's props go back with the reason.
    #[test]
    fn an_overtaken_edit_is_handed_the_picture_back() {
        let mut ed = editor();
        // The version moved to 3 by a route no event of this view took.
        let moved = boxes(&[("12", "10", 2.0), ("13", "10", 4.0), ("22", "20", 0.0)]);
        let out = ed.event(&event(40, 4, 2, "clips", moved), 3);
        assert_eq!(out.turn, Kind::Stale);
        assert_eq!(position(&ed), 0.0, "not applied");
        match out.answer {
            Some(Answer::Push {
                seq,
                reason,
                corrections,
                ..
            }) => {
                assert_eq!(seq, 4);
                assert!(reason.is_some());
                assert_eq!(corrections[0].widget, 40);
                assert!(corrections[0].props.get("clips").is_some());
            }
            other => panic!("a push, not {other:?}"),
        }
    }

    /// An undo is the window's, and the caller walks it.
    #[test]
    fn a_step_is_handed_to_the_caller() {
        let mut ed = editor();
        let out = ed.event(&event(39, 9, 1, "undo", vec![]), 1);
        assert_eq!((out.turn, out.seq, out.redo), (Kind::Step, 9, false));
        assert!(
            ed.event(&event(77, 1, 1, "clips", vec![]), 1).turn == Kind::Nothing,
            "a widget this editor did not draw"
        );
    }

    /// **A name the host minted is answered with the one the multitrack kept**, and
    /// a multitrack whose names the host already has is answered with nothing.
    #[test]
    fn a_minted_name_is_answered_with_the_picture() {
        let mut ed = editor();
        assert_eq!(ed.settle(1), Answer::Silent);
        let split = vec![
            json!("12"),
            json!("10"),
            json!(0.0),
            json!(SR),
            json!(0.0),
            json!(""),
            json!(7),
            json!("12 2"),
            json!("10"),
            json!(SR),
            json!(SR),
            json!(0.0),
            json!(""),
            json!(7),
        ]
        .into_iter()
        .chain(boxes(&[("13", "10", 4.0), ("22", "20", 0.0)]))
        .collect();
        let out = ed.event(&event(40, 6, 1, "clips", split), 1);
        assert!(out.changed);
        assert!(
            matches!(ed.settle(out.version), Answer::Push { seq: 0, .. }),
            "the new box's id goes back"
        );
        assert_eq!(ed.settle(out.version), Answer::Silent, "and only once");
    }

    /// The JSON door reaches the same verbs.
    #[test]
    fn the_door_reaches_the_verbs() {
        let mut ed = editor();
        let out: Value = serde_json::from_str(&call_json(
            &mut ed,
            &json!({"verb": "event", "addr": "/gui_event",
                    "args": [41, 2, 1, "locate", 96000.0], "version": 1})
            .to_string(),
        ))
        .unwrap();
        assert_eq!(out["locate"], json!(2.0));
        assert_eq!(out["turn"], json!("route"));
        let ack: Value =
            serde_json::from_str(&call_json(&mut ed, r#"{"verb": "announce", "version": 4}"#))
                .unwrap();
        assert_eq!(ack["answer"], json!("ack"));
        assert_eq!(ack["docVersion"], json!(4));
        assert_eq!(call_json(&mut ed, r#"{"verb": "nope"}"#), "{}");
    }

    fn with_controls() -> MultitrackEditor {
        let mut ed = editor();
        ed.set_controls(Some(TransportIds {
            row: 0,
            rewind: 50,
            play: 51,
            stop: 52,
            clock: 53,
        }));
        ed
    }

    /// **The transport row's buttons are the editor's**, and each is one verb:
    /// play/pause toggles, stop goes back to the mark.
    #[test]
    fn the_buttons_are_the_transport_verbs() {
        let mut ed = with_controls();
        ed.set_cursor(3.0);
        let play = ed.event(&event(51, 7, 1, "click", vec![]), 1);
        assert_eq!(play.transport, Some(TransportVerb::Toggle));
        assert!(matches!(play.answer, Some(Answer::Ack { seq: 7, .. })));
        let stop = ed.event(&event(52, 8, 1, "click", vec![]), 1);
        assert_eq!(stop.transport, Some(TransportVerb::Stop { mark: 3.0 }));
        assert!(
            ed.event(&event(51, 9, 1, "press", vec![]), 1)
                .transport
                .is_none(),
            "a press is not a click"
        );
    }

    /// **The menu's entries are the window's verbs**: a pick reported as
    /// `"menu" <verb>` is read as the verb, so Pause and Stop do what the
    /// transport row's buttons do, and a close from the menu is a close.
    #[test]
    fn the_menu_s_entries_are_the_window_s_verbs() {
        let mut ed = editor();
        ed.set_cursor(3.0);
        let menu = |verb: &str| event(39, 5, 1, crate::turn::MENU, vec![json!(verb)]);
        assert_eq!(
            ed.event(&menu("pause"), 1).transport,
            Some(TransportVerb::Toggle)
        );
        assert_eq!(
            ed.event(&menu("stop"), 1).transport,
            Some(TransportVerb::Stop { mark: 3.0 })
        );
        assert_eq!(
            ed.event(&menu(STOP_AT_END_VERB), 1).transport,
            Some(TransportVerb::StopAtEnd)
        );
        // ...and the key, which reaches the window as the bare verb
        assert_eq!(
            ed.event(&event(39, 6, 1, STOP_AT_END_VERB, vec![]), 1)
                .transport,
            Some(TransportVerb::StopAtEnd)
        );
        assert!(ed.event(&menu(crate::closing::VERB), 1).close);
        // a widget's own `menu` is not the window's
        assert!(
            ed.event(&event(40, 6, 1, crate::turn::MENU, vec![json!("stop")]), 1)
                .transport
                .is_none()
        );
    }

    /// **A Save with no file asks where**: an untitled multitrack's Save opens
    /// the Save as form, whose `OK` names the path the holder writes; a
    /// multitrack with a file is saved at once, and a read-only window saves
    /// nothing and says so.
    #[test]
    fn an_untitled_save_opens_the_save_as_form() {
        let mut ed = editor();
        let ids: crate::forms::Ids = dialogs::names()
            .into_iter()
            .enumerate()
            .map(|(k, name)| (name, 60 + k as i32))
            .collect();
        ed.set_dialogs(ids.clone());
        ed.set_saves(true);
        ed.set_untitled(true);
        let window = ed.window(40, 41);
        let held = &window["children"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == ids["file"])
            .expect("the window holds the dialogs");
        assert_eq!(held["type"], "file_dialog");
        assert!(held.get("open").is_none(), "closed");
        assert!(
            window["menu"].to_string().contains("save_as"),
            "File has Save as"
        );
        let shown = ed.event(&event(39, 1, 1, SAVE_VERB, vec![]), 1);
        assert!(!shown.save, "nothing written yet");
        let Some(Answer::Push { corrections, .. }) = shown.answer else {
            panic!("the form shown: {:?}", shown.answer)
        };
        assert!(
            corrections
                .iter()
                .any(|c| c.widget == i64::from(ids["file"]) && c.props["open"] == 1),
            "the host's file dialog is up: {corrections:?}"
        );
        let accepted = ed.event(
            &event(
                i64::from(ids["file"]),
                3,
                1,
                "chosen",
                vec![json!("Multitrack"), json!("/songs/a.json")],
            ),
            1,
        );
        assert_eq!(accepted.save_as.as_deref(), Some("/songs/a.json"));
        // with a file, Save writes at once
        ed.set_untitled(false);
        assert!(ed.event(&event(39, 4, 1, SAVE_VERB, vec![]), 1).save);
        // Save as asks again, whatever the multitrack's file
        assert!(
            ed.event(&event(39, 5, 1, SAVE_AS_VERB, vec![]), 1)
                .answer
                .is_some()
        );
        // a read-only window writes nothing
        ed.set_saves(false);
        let refused = ed.event(&event(39, 6, 1, SAVE_VERB, vec![]), 1);
        assert!(!refused.save);
    }

    /// **A curve shown from the context menu is an edit**: the `shown` report
    /// is read into the multitrack's own verb, and it is recorded so an undo
    /// hides it again.
    #[test]
    fn a_curve_shown_from_the_menu_is_recorded() {
        use clausters_document::Opaque;
        use clausters_document::multitrack::Automation;
        let mut ed = editor();
        ed.multitrack().tracks[0]
            .automation
            .push(Automation::new(NodeId(30), Opaque(json!({"port": "gain"}))));
        let out = ed.event(&event(40, 7, 1, "shown", vec![json!("30"), json!(1)]), 1);
        let record = out.record.expect("recorded");
        assert_eq!(record.label, "show a curve");
        assert!(ed.multitrack().automation(NodeId(30)).unwrap().visible);
    }

    /// **A curve asked for by its owner and port from the menu** is one edit
    /// of the multitrack, recorded as adding a curve, and the window is told
    /// which port it drives.
    #[test]
    fn a_curve_asked_for_from_the_menu_is_recorded() {
        let mut ed = editor();
        let track = ed.multitrack().tracks[0].id.0.to_string();
        ed.multitrack().tracks[0].pan = 0.25;
        let out = ed.event(
            &event(40, 7, 1, "curve", vec![json!(track), json!("pan")]),
            1,
        );
        let record = out.record.expect("recorded");
        assert_eq!(record.label, "add a curve");
        let curve = ed.multitrack().tracks[0].automation[0].clone();
        assert_eq!(curve.target.0["port"], json!("pan"));
        assert!(
            curve.points.iter().all(|p| p.value == 0.25),
            "at the pan it had"
        );
    }

    /// **Rewind puts the mark at the top**, cues the transport there, and tells
    /// the host where the cursor now is.
    #[test]
    fn rewind_puts_the_mark_at_the_top() {
        let mut ed = with_controls();
        ed.set_cursor(12.0);
        let out = ed.event(&event(50, 4, 1, "click", vec![]), 1);
        assert_eq!(ed.cursor(), 0.0);
        assert_eq!(out.cursor, Some(0.0));
        assert_eq!(out.transport, Some(TransportVerb::Cue { secs: 0.0 }));
        match out.answer {
            Some(Answer::Push { corrections, .. }) => {
                assert_eq!(corrections[0].widget, 40);
                assert_eq!(corrections[0].props, json!({ "cursor": 0.0 }));
            }
            other => panic!("a push, not {other:?}"),
        }
        assert_eq!(
            ed.rewind(1).transport,
            Some(TransportVerb::Cue { secs: 0.0 })
        );
    }

    /// **The space bar is the window's play/stop**, whatever is under the
    /// pointer, and a stop goes back to the position cursor.
    #[test]
    fn the_space_bar_plays_and_stops() {
        let mut ed = editor();
        let out = ed.event(&event(39, 2, 1, PLAY_KEY, vec![]), 1);
        assert_eq!(
            out.transport,
            Some(TransportVerb::PlayStop {
                mark: 0.0,
                range: None,
                looping: false
            })
        );
        assert!(matches!(out.answer, Some(Answer::Ack { seq: 2, .. })));
    }

    /// The editor with track 10's `port` under a curve, and its parameter's id.
    fn under_curve(port: &str) -> (MultitrackEditor, i64) {
        let ed = editor();
        let mut curve = clausters_document::multitrack::Automation::new(
            NodeId(900),
            clausters_document::Opaque(json!({ "port": port })),
        );
        curve.points = vec![clausters_document::Point {
            at: clausters_document::timebase::Second(0.0),
            value: 0.0,
            data: clausters_document::Opaque::none(),
        }];
        ed.multitrack().tracks[0].automation.push(curve);
        let id = ed.parameter(&format!("track/10/{port}"));
        (ed, i64::from(id))
    }

    /// **A hand on a control over a curve is heard and never written**: it asks
    /// the playback to hold the parameter, and nothing reaches the history.
    #[test]
    fn a_hand_held_parameter_is_no_edit() {
        let (mut ed, id) = under_curve("gain");
        let before = ed.multitrack().clone();
        let parameter = || "track/10/gain".parse().unwrap();
        ed.event(&event(id, 2, 1, "begin", vec![json!(7)]), 1);
        let held = ed.event(&event(id, 3, 1, "0.5", vec![json!(0.5)]), 1);
        assert_eq!(
            held.hold.as_deref(),
            Some(&Held {
                parameter: parameter(),
                value: Some(0.5),
                latch: false,
            })
        );
        assert!(!held.changed && held.record.is_none());
        let gone = ed.event(&event(id, 4, 1, "end", vec![json!(7)]), 1);
        assert_eq!(
            gone.hold.as_deref(),
            Some(&Held {
                parameter: parameter(),
                value: None,
                latch: false,
            })
        );
        assert_eq!(*ed.multitrack(), before);
    }

    /// **A click on a switch a curve drives is latched**: a hold that latches,
    /// and no edit.
    #[test]
    fn a_switch_over_a_curve_is_latched_and_no_edit() {
        let (mut ed, id) = under_curve("mute");
        let before = ed.multitrack().clone();
        let switched = ed.event(&event(id, 2, 1, "1", vec![json!(1.0)]), 1);
        assert_eq!(
            switched.hold.as_deref(),
            Some(&Held {
                parameter: "track/10/mute".parse().unwrap(),
                value: Some(1.0),
                latch: true,
            })
        );
        assert!(!switched.changed && switched.record.is_none());
        assert_eq!(*ed.multitrack(), before);
    }

    /// **`L` is the window's too**: the loop switch's new state and the time
    /// range, for the pass in progress.
    #[test]
    fn the_loop_key_asks_the_pass_in_progress_to_follow() {
        let mut ed = editor();
        let out = ed.event(&event(39, 2, 1, LOOP_KEY, vec![json!(1)]), 1);
        assert_eq!(ed.actions(false, false, None)["loop"].checked, Some(true));
        assert_eq!(
            out.transport,
            Some(TransportVerb::Loop {
                range: None,
                looping: true
            })
        );
    }

    /// **The span is one state, the hand's and the client's**: the client
    /// sets it through `span`, the multitrack draws it as the band a sweep
    /// leaves, and the space bar plays it.
    #[test]
    fn a_span_set_by_the_client_is_drawn_and_played_as_a_sweep_is() {
        let mut ed = editor();
        call_json(&mut ed, r#"{"verb": "span", "span": [1.0, 3.0]}"#);
        let props = ed.props(40);
        assert_eq!(
            (props["sel_start"].clone(), props["sel_len"].clone()),
            (json!(SR), json!(2.0 * SR))
        );
        let out = ed.event(&event(39, 3, 1, PLAY_KEY, vec![json!(0)]), 1);
        assert_eq!(
            out.transport,
            Some(TransportVerb::PlayStop {
                mark: 0.0,
                range: Some((1.0, 3.0)),
                looping: false
            })
        );
        call_json(&mut ed, r#"{"verb": "span", "span": null}"#);
        assert_eq!(ed.props(40)["sel_len"], json!(0.0), "no span, no band");
    }

    /// **A sweep's time range is what the space bar plays**, with the loop
    /// switch the host sends beside it; a range of no length is none.
    #[test]
    fn the_space_bar_plays_the_time_range_a_sweep_left() {
        let mut ed = editor();
        ed.event(
            &event(41, 2, 1, "selection", vec![json!(SR), json!(2.0 * SR)]),
            1,
        );
        let out = ed.event(&event(39, 3, 1, PLAY_KEY, vec![json!(1)]), 1);
        assert_eq!(
            out.transport,
            Some(TransportVerb::PlayStop {
                mark: 0.0,
                range: Some((1.0, 3.0)),
                looping: true
            })
        );
        ed.event(
            &event(41, 4, 1, "selection", vec![json!(SR), json!(0.0)]),
            1,
        );
        let out = ed.event(&event(39, 5, 1, PLAY_KEY, vec![json!(0)]), 1);
        assert!(matches!(
            out.transport,
            Some(TransportVerb::PlayStop {
                range: None,
                looping: false,
                ..
            })
        ));
    }

    /// The clock reads the position and the multitrack's end, in the multitrack's beats.
    #[test]
    fn the_clock_reads_where_the_multitrack_is() {
        let ed = editor();
        assert_eq!(ed.clock(1.5), "   1.500 s   of 6.000 s");
    }

    /// **A multitrack of Open Recent is opened as the Open form's is**: the
    /// pick the host reports changes the window's multitrack to it.
    #[test]
    fn a_multitrack_of_open_recent_changes_the_window_s_multitrack() {
        let mut ed = editor();
        let picked = event(
            39,
            5,
            1,
            crate::turn::MENU,
            vec![json!("open_recent"), json!("/tmp/b.json")],
        );
        assert_eq!(
            ed.event(&picked, 1).file,
            Some(FileChange::Open("/tmp/b.json".into()))
        );
    }
}
