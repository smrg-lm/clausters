//! **One undo order over every application open in it**: the editing context.
//!
//! A multitrack, a take and whatever else is on screen walk one history, and no
//! application holds one of its own. An editor is always opened *in* an
//! [`Editing`]; one opened alone is an `Editing` with one member, and two opened
//! in the same one walk one order -- which is the whole of how two applications
//! share an undo.
//!
//! The one exception is a file an audio editor **adds** beside the one it was
//! opened over: no other window reaches it, so it walks an order of its own
//! while it is in focus ([`Editing::select`]).
//!
//! # What the context does, and what it hands back
//!
//! It holds the [`History`], the version a host names back, and its
//! **members**: the editors it opened, and the structures the crate does not
//! apply (a client's curve, its notes) as external members. A **turn** is its:
//! the member reads the gesture, the context records the entry under that
//! member's structure and moves the version. A **step** is its too: it walks the
//! pile, hands each leg to the member that owns the structure, puts the cursor
//! back when nothing could apply it, and moves the version.
//!
//! What a running system does is handed back ([`Effect`]): a multitrack to write
//! back, the steps a write takes on a buffer, the payloads an external member
//! applies, and the answers every window is corrected with.
//!
//! # A structure is named by its key
//!
//! A member declares what it edits -- a take by its buffer, a multitrack by the multitrack
//! -- and a second member declaring the same key is the same structure in the
//! order. Two windows over one take are one structure, so an undo in either
//! walks the edit the other made.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use clausters_document::history::{Direction, Entry, History, Step, StructureId};
use clausters_document::multitrack::edit::MULTITRACK;
use clausters_document::multitrack::reach::Reach;
use clausters_document::{Opaque, SourceId};
use clausters_editing::conversation::Answer;

use crate::application::histories::{Histories, Object, ScopeId};
use crate::application::resources::{ResourceId, Resources, Root, RootKind, ServerInstance};
use crate::audio::editor::{self as audio, AudioEditor};
use crate::multitrack::editor::{self as multitrack, MultitrackEditor};
use crate::notes::Shared;
use crate::notes::editor::{self as notes, NotesEditor};
use crate::on_disk::same_file;
use crate::points::editor::{self as points, PointsEditor};
#[cfg(feature = "notation")]
use crate::score::editor::{self as score, ScoreEditor};
use crate::turn::{Event, Kind, Record, int};

mod audio_calls;
mod audio_operations;
mod caller;
mod coordinator;
mod door;
mod exchange;
mod file_runs;
pub mod held;
mod multitrack_action;
mod multitrack_imports;
mod multitrack_operations;
mod multitrack_recording;
mod multitrack_renders;
mod multitrack_runs;
mod multitrack_walks;
pub mod preferences;
mod reached;
mod roll_recording;
mod roll_runs;
mod stretch;

pub use caller::{Buckets, Caller, Following, PluginTold, Raised, Ran, Render};
pub use door::call_json;

/// The version an unedited context is at. One rather than zero, because zero is
/// what an edit means by *unstated* when it names the state it was made against.
pub const FIRST_VERSION: i64 = 1;

/// A member's number in its context.
pub type MemberId = u32;

/// **What sits in a context.**
#[derive(Clone, Debug)]
pub enum Member {
    /// A multitrack editor over a multitrack.
    Multitrack(Box<MultitrackEditor>),
    /// An audio editor over a take made of parts.
    Audio(Box<AudioEditor>),
    /// A notes editor over an event sequence it shares with its holder.
    Notes(Box<NotesEditor>),
    /// A points editor over a curve it shares with every points editor opened
    /// under the same key.
    Points(Box<PointsEditor>),
    /// A score editor over a score it shares with its holder.
    #[cfg(feature = "notation")]
    Score(Box<ScoreEditor>),
    /// A structure the crate does not apply: the context records and walks for
    /// it, and hands its legs back to be applied.
    External {
        /// The vocabulary its payloads are written in.
        domain: String,
    },
}

impl Member {
    /// **The settings its panel shows, as the preferences they are**
    /// ([`crate::preferences`]); nothing for a window with no such panel.
    #[must_use]
    pub fn settings(&self) -> Option<serde_json::Value> {
        match self {
            Member::Audio(editor) => Some(editor.settings_chosen()),
            Member::Notes(editor) => Some(editor.settings_chosen()),
            _ => None,
        }
    }

    /// Whether it is an editor whose window has nothing open in it, so has no
    /// order to read.
    fn is_without_document(&self) -> bool {
        match self {
            Member::Multitrack(editor) => !editor.has_document(),
            #[cfg(feature = "notation")]
            Member::Score(editor) => !editor.has_document(),
            Member::Audio(editor) => !editor.has_file(),
            Member::Notes(editor) => !crate::file::FileWindow::has_document(&**editor),
            _ => false,
        }
    }

    fn domain(&self) -> String {
        match self {
            Member::Multitrack(_) => MULTITRACK.into(),
            Member::Audio(_) => audio::DOMAIN.into(),
            Member::Notes(_) => notes::DOMAIN.into(),
            Member::Points(_) => points::DOMAIN.into(),
            // a score editor over a sequence records the sequence's edits
            #[cfg(feature = "notation")]
            Member::Score(editor) if editor.is_over() => notes::DOMAIN.into(),
            #[cfg(feature = "notation")]
            Member::Score(_) => score::DOMAIN.into(),
            Member::External { domain } => domain.clone(),
        }
    }
}

/// The structure of a member with nothing open: none that an entry names.
const NO_STRUCTURE: StructureId = StructureId(0);

/// One member, and the structure it is in the order.
#[derive(Clone, Debug)]
struct Seat {
    member: Member,
    structure: StructureId,
    server: ServerInstance,
}

/// **What a member's turn came to**, in that member's own terms.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Outcome {
    /// A multitrack editor's.
    Multitrack(multitrack::Outcome),
    /// An audio editor's.
    Audio(Box<audio::Outcome>),
    /// A notes editor's.
    Notes(notes::Outcome),
    /// A points editor's.
    Points(points::Outcome),
    /// A score editor's.
    #[cfg(feature = "notation")]
    Score(score::Outcome),
}

impl Outcome {
    fn kind(&self) -> Kind {
        match self {
            Outcome::Multitrack(o) => o.turn,
            Outcome::Audio(o) => o.turn,
            Outcome::Notes(o) => o.turn,
            Outcome::Points(o) => o.turn,
            #[cfg(feature = "notation")]
            Outcome::Score(o) => o.turn,
        }
    }

    /// **Whether its entry is the next step of the gesture the one before it
    /// is of** ([`crate::parameters::Gestures`]).
    fn continuing(&self) -> bool {
        match self {
            Outcome::Multitrack(o) => o.continuing,
            Outcome::Notes(o) => o.continuing,
            _ => false,
        }
    }

    fn record(&self) -> Option<&Record> {
        match self {
            Outcome::Multitrack(o) => o.record.as_ref(),
            Outcome::Audio(o) => o.record.as_ref(),
            Outcome::Notes(o) => o.record.as_ref(),
            Outcome::Points(o) => o.record.as_ref(),
            #[cfg(feature = "notation")]
            Outcome::Score(o) => o.record.as_ref(),
        }
    }

    fn changed(&self) -> bool {
        match self {
            Outcome::Multitrack(o) => o.changed,
            Outcome::Audio(o) => o.changed,
            Outcome::Notes(o) => o.changed,
            Outcome::Points(o) => o.changed,
            #[cfg(feature = "notation")]
            Outcome::Score(o) => o.changed,
        }
    }

    fn version(&self) -> i64 {
        match self {
            Outcome::Multitrack(o) => o.version,
            Outcome::Audio(o) => o.version,
            Outcome::Notes(o) => o.version,
            Outcome::Points(o) => o.version,
            #[cfg(feature = "notation")]
            Outcome::Score(o) => o.version,
        }
    }

    /// The stamp of a step, and where it walks.
    fn step(&self) -> (i64, Direction) {
        let (seq, redo, to) = match self {
            Outcome::Multitrack(o) => (o.seq, o.redo, o.to_state),
            Outcome::Audio(o) => (o.seq, o.redo, o.to_state),
            Outcome::Notes(o) => (o.seq, o.redo, o.to_state),
            Outcome::Points(o) => (o.seq, o.redo, o.to_state),
            #[cfg(feature = "notation")]
            Outcome::Score(o) => (o.seq, o.redo, o.to_state),
        };
        let direction = match to {
            Some(state) => Direction::To(state),
            None if redo => Direction::Redo,
            None => Direction::Undo,
        };
        (seq, direction)
    }

    fn answer(&mut self, answer: Answer) {
        match self {
            Outcome::Multitrack(o) => o.answer = Some(answer),
            Outcome::Audio(o) => o.answer = Some(answer),
            Outcome::Notes(o) => o.answer = Some(answer),
            Outcome::Points(o) => o.answer = Some(answer),
            #[cfg(feature = "notation")]
            Outcome::Score(o) => o.answer = Some(answer),
        }
    }

    /// No answer now: a step whose walk is still out answers when it lands.
    fn hold_answer(&mut self) {
        match self {
            Outcome::Multitrack(o) => o.answer = None,
            Outcome::Audio(o) => o.answer = None,
            Outcome::Notes(o) => o.answer = None,
            Outcome::Points(o) => o.answer = None,
            #[cfg(feature = "notation")]
            Outcome::Score(o) => o.answer = None,
        }
    }
}

/// **What one message to a member came to.**
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Turned {
    /// The member's own outcome. Its entry is already recorded; its answer is
    /// the acknowledgement to send.
    pub outcome: Outcome,
    /// The step of the history the message asked for, when it was an undo or a
    /// redo, already taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stepped: Option<Stepped>,
    /// What every **other** member's window is corrected with, when the turn
    /// changed what they draw.
    pub corrections: Vec<Corrected>,
    /// **The takes to free**: buffers no entry of the history and no member
    /// reaches any more, each under the member that made it -- whose server
    /// it is on. The caller frees them after carrying out the turn's steps,
    /// which stop the joins from reading them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub freed: Vec<Freed>,
    /// The version after the turn.
    pub version: i64,
}

/// One member's window, and what it is told.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Corrected {
    /// The member.
    pub member: MemberId,
    /// The answer to send its window.
    pub answer: Answer,
}

/// **What a step does**, for the caller to carry out.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Effect {
    /// A multitrack editor applied a payload to its multitrack.
    #[serde(rename_all = "camelCase")]
    Multitrack {
        /// The member.
        member: MemberId,
        /// What applying it did: the multitrack as it now stands, a source minted.
        applied: multitrack::Applied,
    },
    /// An audio editor put the list the step names back on one of its
    /// files: the file, as its playback sounds it.
    #[serde(rename_all = "camelCase")]
    Audio {
        /// The member.
        member: MemberId,
        /// The edited file's playback projection, independent of view focus.
        file: audio::PlaybackFile,
        /// How the step moved the take's time, where it did: the playback
        /// goes with it, a pause on the frame it was on.
        #[serde(skip)]
        moved: Option<crate::audio::shift::Shift>,
    },
    /// A notes editor applied the step to the sequence it shares: its holder
    /// reads the change through its own handle, and there is nothing to carry
    /// out but the corrections.
    #[serde(rename_all = "camelCase")]
    Notes {
        /// The member.
        member: MemberId,
        /// Whether the sequence changed.
        applied: bool,
    },
    /// A points editor applied the step to the curve it shares: the points it
    /// leaves, as flat `t v shape curve` quads, for a holder whose curve is an
    /// object of its own to write back.
    #[serde(rename_all = "camelCase")]
    Points {
        /// The member.
        member: MemberId,
        /// The curve's points.
        points: Vec<f64>,
    },
    /// A score editor put the page the step names back on the score it
    /// shares: its holder reads the change through its own handle.
    #[cfg(feature = "notation")]
    #[serde(rename_all = "camelCase")]
    Score {
        /// The member.
        member: MemberId,
        /// Whether the score changed.
        applied: bool,
    },
    /// Payloads an external member applies, in order.
    #[serde(rename_all = "camelCase")]
    External {
        /// The member.
        member: MemberId,
        /// The payloads.
        payloads: Vec<Value>,
    },
}

/// **Takes a member made that nothing reaches any more**: the buffers to free,
/// on that member's server -- or, for a multitrack, the joins.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Freed {
    /// The member whose take they were.
    pub member: MemberId,
    /// The buffer numbers, to give back: an audio editor's takes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub buffers: Vec<i64>,
    /// **A multitrack's joins**, by source id: no region reads one and no
    /// entry can put one back, so the buffer the caller built for it is freed
    /// and the source leaves its table. The multitrack's editor has already
    /// forgotten them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<u64>,
    /// **An audio editor's renders**, by path, and their peaks: no list
    /// reads them, no entry can walk back to them and the clipboard does not
    /// name them, so the caller deletes the files.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

/// **What a step of the history came to.**
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stepped {
    /// Whether anything moved.
    pub stepped: bool,
    /// A prepared walk whose cursor is still uncommitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation: Option<crate::application::operations::Prepared>,
    /// Why nothing did, where it is worth saying: the entry named structures no
    /// member could apply it to, and it is still there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What each member carries out.
    pub effects: Vec<Effect>,
    /// What every member's window is corrected with.
    pub corrections: Vec<Corrected>,
    /// The takes to free, once the effects are carried out. See
    /// [`Turned::freed`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub freed: Vec<Freed>,
    /// The version after the step.
    pub version: i64,
    /// What it reached, for what sounds to be made again.
    #[serde(skip)]
    pub(crate) reached: reached::Reached,
}

/// Which undo order a member is taken into.
enum Order<'a> {
    /// The context's shared order, as the structure the key names.
    Context(&'a str),
    /// The order another member's object is in, as the key names there.
    View(Object, &'a str),
    /// An order of its own.
    Own,
    /// An order of its own, with its structure under the key, for a view to
    /// join.
    OwnNamed(&'a str),
}

/// **Where a window a client opened goes among the undo orders**: alone, its
/// own, or beside a member showing the same contents, in that member's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// An order of its own: another window's edits are no step of its.
    Apart,
    /// The order of this member, as one structure with it under the same key.
    Beside(MemberId),
}

/// **A dispatch of the runtime settled as far as it goes without waiting**:
/// the endpoint committed or aborted on its application, and a refusal, whose
/// application hands back nothing to recover, repaired at once. Whatever
/// application it is, this is the walk; what the settled turn says is its own.
fn settle_operation<A: crate::application::services::Application>(
    runtime: &mut crate::application::runtime::Runtime<A::Commit, A::Outcome>,
    services: &mut crate::application::services::Services,
    version: &mut i64,
    seats: &mut [Seat],
    application: fn(&mut Member) -> &mut A,
    mut dispatch: crate::application::runtime::Dispatch<A::Commit, A::Outcome>,
) -> crate::application::runtime::Settled<A::Outcome>
where
    A::Outcome: crate::turn::Turned,
{
    use crate::application::runtime::{Control, Dispatch, Runtime, Settled};
    loop {
        let settled = match dispatch {
            Dispatch::Finish(finished) => {
                let member = finished.ticket.target.member;
                let editor = application(&mut seats[member as usize].member);
                runtime.settle_turn(editor, services, finished, version)
            }
            Dispatch::Repaired(repair) => {
                Runtime::<A::Commit, A::Outcome>::repaired_turn(repair, *version)
            }
            Dispatch::Response(protocol) => Settled {
                protocol,
                outcome: None,
                recovery: None,
                returned: None,
            },
        };
        match settled.protocol.repair {
            Some(ticket) if settled.protocol.batch.is_none() => {
                dispatch = runtime.control(
                    &mut services.resources,
                    Control::Repaired { ticket },
                    *version,
                );
            }
            _ => return settled,
        }
    }
}

/// The object a member's order is bound to: the audio file in focus, the
/// multitrack's contents, the one structure of any other editor.
fn object_id(member: &Member) -> i64 {
    match member {
        Member::Audio(editor) => editor.focused_file(),
        Member::Multitrack(editor) => editor.document_binding(),
        #[cfg(feature = "notation")]
        Member::Score(editor) => editor.binding(),
        Member::Notes(editor) => crate::file::FileWindow::binding(&**editor),
        _ => 0,
    }
}

/// **The editing context**: a history, its version, and the members it holds.
#[derive(Debug)]
pub struct Editing {
    services: crate::application::services::Services,
    audio_runtime: crate::application::runtime::Runtime<audio::operations::Commit, audio::Outcome>,
    multitrack_runtime: crate::application::runtime::Runtime<
        crate::multitrack::operations::Commit,
        multitrack::Outcome,
    >,
    multitrack_waits: std::collections::BTreeMap<u64, crate::application::operations::Prepared>,
    /// **What an import answers, under the run of the measurement it
    /// waits on**: an import ends once the peaks of what it placed are
    /// measured, so a save asked next finds no work pending.
    import_ends: std::collections::BTreeMap<u64, Value>,
    /// The windows whose document is a file: their runtimes, and the stores
    /// they wait on ([`crate::file`]).
    files: file_runs::FileRuntimes,
    version: i64,
    /// The ids its windows' parameters have at the host
    /// ([`crate::parameters::Ids`]).
    parameters: crate::parameters::Ids,
    seats: Vec<Seat>,
    /// The most bytes of takes only the history holds, when there is a limit.
    bytes: Option<u64>,
    /// Each audio member's coordinator ([`coordinator`]).
    sessions: std::collections::BTreeMap<MemberId, coordinator::Session>,
    /// Each multitrack member's playback and its tracks' readers.
    tracks: std::collections::BTreeMap<MemberId, multitrack_runs::Tracks>,
    /// Each roll's playback, on a transport of its own.
    rolls: std::collections::BTreeMap<MemberId, roll_runs::Roll>,
    /// **The notes members whose window is gone**. A seat stays, since the
    /// history may still walk an edit made there, and the next roll over the
    /// same sequence takes it again rather than adding one.
    unwindowed: std::collections::BTreeSet<MemberId>,
    /// The file each audio member plays, kept beside its session since a
    /// run holds the session while it decides whether an edit may start.
    audio_playing: std::collections::BTreeMap<MemberId, u64>,
    /// The engine the application holds, when it holds one: an audio member
    /// opened from then on plays on it.
    engine: Option<Box<dyn held::HeldEngine>>,
    /// The engine's node tree as [`Self::recover`] last read it: nothing to
    /// look for while it has not changed.
    tree_seen: u64,
    /// The engine's defs as [`Self::follow_defs`] last read them.
    defs_seen: u64,
    /// **The member that last asked for a plugin's own editor**: whom a
    /// refusal the engine tells later is said to.
    plugin_editors_asked: Option<MemberId>,
    /// The takes the engine could not read ([`Self::untaken`]).
    untaken: held::Untaken,
    /// **The member told the input is not open yet** ([`Self::input_opened`]).
    input_awaited: Option<MemberId>,
    /// The plugin defs asked of the engine for a document that names them:
    /// each is made once, however many syncs find it missing.
    plugins_asked: std::collections::BTreeSet<String>,
    /// What its audio members hand on by reference: the lists a window draws,
    /// the copies, the takes the histories name.
    shared: crate::audio::shared::Shared,
    /// **The engraver's outlines, where the application holds one**: what
    /// a roll draws a page's marks with ([`crate::notes::OutlineSource`]).
    outlines: crate::notes::Symbols,
    /// **The engraver's reading, where the application holds one**: what a
    /// roll reads a score it opens with ([`crate::notes::file::ScoreReader`]).
    scores: crate::notes::file::Scores,
    /// **What the reader chose for each application**, which an editor
    /// starts as ([`crate::preferences`]).
    preferences: std::sync::Arc<crate::preferences::Preferences>,
}

impl Default for Editing {
    fn default() -> Self {
        Self::new()
    }
}

impl Editing {
    /// An empty context.
    pub fn new() -> Self {
        Self::with_services(Histories::new(), Resources::default())
    }

    /// Compose explicit editing-order and source-ownership services.
    /// Neither service needs a renderer, a server connection or playback.
    pub fn with_services(history: Histories, resources: Resources) -> Self {
        Self {
            services: crate::application::services::Services::new(history, resources),
            audio_runtime: Default::default(),
            multitrack_runtime: Default::default(),
            multitrack_waits: Default::default(),
            import_ends: Default::default(),
            files: Default::default(),
            version: FIRST_VERSION,
            parameters: crate::parameters::Ids::default(),
            seats: Vec::new(),
            bytes: None,
            sessions: Default::default(),
            tracks: Default::default(),
            rolls: Default::default(),
            unwindowed: Default::default(),
            audio_playing: Default::default(),
            engine: None,
            tree_seen: 0,
            defs_seen: 0,
            plugin_editors_asked: None,
            untaken: held::Untaken::default(),
            input_awaited: None,
            plugins_asked: std::collections::BTreeSet::new(),
            shared: Default::default(),
            outlines: Default::default(),
            scores: Default::default(),
            preferences: Default::default(),
        }
    }

    /// **The reader's preferences, from now on**: what the next editor
    /// opened starts as.
    ///
    /// Answers what is in force now that was not, by application and key:
    /// what the windows open over each are moved by
    /// ([`preferences::applied`]).
    pub fn prefer(
        &mut self,
        chosen: std::sync::Arc<crate::preferences::Preferences>,
    ) -> std::collections::BTreeMap<String, serde_json::Map<String, serde_json::Value>> {
        let changed = chosen.changed(&self.preferences);
        self.preferences = chosen;
        changed
    }

    /// **Draws its rolls' marks with the outlines `source` answers**: the
    /// engraver the application holds, asked once a roll first shows a page.
    /// Set before the first roll opens; without it a mark is written as text.
    pub fn engrave_marks_with(&mut self, source: crate::notes::OutlineSource) {
        self.outlines = crate::notes::Symbols::with(Some(source));
    }

    /// The outlines a roll opened now draws its marks with.
    pub(crate) fn mark_outlines(&self) -> Option<crate::notes::OutlineSource> {
        self.outlines.source()
    }

    /// **Reads a score its rolls open with `reader`**: the engraver the
    /// application holds. Set before the first roll opens; without it a roll
    /// opens MIDI files alone.
    pub fn read_scores_with(&mut self, reader: crate::notes::file::ScoreReader) {
        self.scores = crate::notes::file::Scores(Some(reader));
    }

    /// The reading a roll opened now reads a score with.
    pub fn score_reader(&self) -> Option<crate::notes::file::ScoreReader> {
        self.scores.0.clone()
    }

    /// **Plays its audio members on `engine`**, an engine the application
    /// holds: their playback's ops become the engine's commands, and each
    /// file's list is read by the application's own reader into the engine.
    /// Set before the first audio member opens.
    pub fn hold_engine(&mut self, engine: Box<dyn held::HeldEngine>) {
        self.engine = Some(engine);
        self.input_told(&mut Ran::default());
    }

    /// **Limits the takes only the history holds to `bytes`**, or lifts the
    /// limit with `None`. The oldest entries go first when a turn passes it,
    /// and what they held comes back as takes to free.
    pub fn set_bytes(&mut self, bytes: Option<u64>) {
        self.bytes = bytes;
    }

    /// **The takes no entry and no member reaches any more**, forgotten by
    /// every member and handed back as the buffers to free -- after the byte
    /// limit, when there is one, has trimmed the pile.
    fn release(&mut self) -> Vec<Freed> {
        let named = self.copied_files();
        let editors: Vec<&AudioEditor> = self
            .seats
            .iter()
            .filter_map(|seat| match &seat.member {
                Member::Audio(editor) => Some(editor.as_ref()),
                _ => None,
            })
            .collect();
        // A join a region still windows is a root the history does not see,
        // as a take an audio editor shows is.
        let rooted: Vec<SourceId> = editors
            .iter()
            .flat_map(|e| e.rooted())
            .chain(self.seats.iter().flat_map(|seat| match &seat.member {
                Member::Multitrack(editor) => editor.joins_read(),
                _ => Vec::new(),
            }))
            .collect();
        self.sync_resources();
        if let Some(bytes) = self.bytes {
            let endpoints: std::collections::HashMap<_, _> = self
                .seats
                .iter()
                .enumerate()
                .flat_map(|(member, seat)| {
                    self.services
                        .histories
                        .structures_for(member as MemberId)
                        .into_iter()
                        .map(move |structure| (structure, seat.server))
                })
                .collect();
            let resources = &self.services.resources;
            self.services.histories.trim_orders(bytes, &|history| {
                let ids: std::collections::BTreeSet<_> = history
                    .structures()
                    .into_iter()
                    .filter_map(|structure| {
                        endpoints.get(&structure).map(|server| (structure, *server))
                    })
                    .flat_map(|(structure, server)| {
                        history
                            .held_sources_for(structure)
                            .into_iter()
                            .map(move |source| ResourceId {
                                server,
                                buffer: source.0 as i64,
                            })
                    })
                    .collect();
                ids.into_iter()
                    .filter(|id| !resources.retained_outside_history(*id))
                    .filter_map(|id| resources.source(id).map(|source| source.bytes))
                    .sum()
            });
            self.sync_resources();
        }
        let released = self.services.resources.collect();
        let released_joins = self.services.histories.released_sources();
        // Each take goes back under the member that made it: the one that
        // knows its size is the one whose server it is on.
        let mut out: Vec<Freed> = Vec::new();
        let at_member = |out: &mut Vec<Freed>, member: MemberId| match out
            .iter()
            .position(|f| f.member == member)
        {
            Some(at) => at,
            None => {
                out.push(Freed {
                    member,
                    buffers: Vec::new(),
                    sources: Vec::new(),
                    files: Vec::new(),
                });
                out.len() - 1
            }
        };
        for source in released {
            let at = at_member(&mut out, source.member);
            out[at].buffers.push(source.id.buffer);
        }
        for source in released_joins {
            if rooted.contains(&source) {
                continue;
            }
            for (owner, seat) in self.seats.iter_mut().enumerate() {
                match &mut seat.member {
                    Member::Multitrack(editor) if editor.is_join(source) => {
                        let at = at_member(&mut out, owner as MemberId);
                        out[at].sources.push(source.0);
                        editor.forget_join(source);
                    }
                    // **A render nothing names any more**: its file and its
                    // peaks go, unless the clipboard names the file.
                    Member::Audio(editor) => {
                        let files: Vec<String> = editor
                            .release(source)
                            .into_iter()
                            .filter(|f| !named.iter().any(|n| n == f))
                            .collect();
                        if !files.is_empty() {
                            let at = at_member(&mut out, owner as MemberId);
                            out[at].files.extend(files);
                        }
                    }
                    _ => {}
                }
            }
        }
        out
    }

    fn sync_resources(&mut self) {
        for (member, seat) in self.seats.iter().enumerate() {
            let Member::Audio(editor) = &seat.member else {
                continue;
            };
            let member = member as MemberId;
            editor.sync_resources(member, seat.server, &mut self.services);
        }
    }

    fn invalidate_server(&mut self, server: ServerInstance) -> Vec<ResourceId> {
        self.audio_runtime
            .invalidate(&mut self.services.resources, server);
        self.multitrack_runtime
            .invalidate(&mut self.services.resources, server);
        self.multitrack_waits
            .retain(|_, work| work.ticket.target.server != server);
        let waits = &self.multitrack_waits;
        self.import_ends.retain(|run, _| waits.contains_key(run));
        self.files.invalidate(&mut self.services.resources, server);
        self.services.resources.invalidate(server)
    }

    /// Resources explicitly supplied to this composition, independent of views.
    pub fn resources(&mut self) -> &mut Resources {
        &mut self.services.resources
    }

    /// Associate a member with a connection incarnation before it allocates.
    pub fn set_server(&mut self, member: MemberId, server: ServerInstance) -> bool {
        let Some(seat) = self.seats.get_mut(member as usize) else {
            return false;
        };
        seat.server = server;
        if let Member::Audio(editor) = &mut seat.member {
            editor.set_server(server);
        }
        true
    }

    /// **Whether file `file` of audio member `member` is playing**: what an
    /// edit of it is refused for.
    pub(crate) fn audio_plays(&self, member: MemberId, file: i64) -> bool {
        self.audio_playing.get(&member).copied() == u64::try_from(file).ok()
    }

    /// Says which file audio member `member` plays now, if one.
    pub(super) fn note_playing(&mut self, member: MemberId, file: Option<u64>) {
        match file {
            Some(file) => self.audio_playing.insert(member, file),
            None => self.audio_playing.remove(&member),
        };
    }

    /// **The actions `member` answers, as they read now**: the editor's own
    /// facts, the history of the object in focus and the work pending on it.
    /// Read on every call and kept nowhere, so a menu or a tool never holds a
    /// second copy of the state. An empty object for a member with no action
    /// readings.
    pub fn action_states(&mut self, member: MemberId) -> Value {
        if self.member(member).is_none() {
            return json!({});
        }
        self.select_member(member);
        let (can_undo, can_redo) = (self.can_undo(), self.can_redo());
        let rolling = self.rolling(member);
        let seat = &self.seats[member as usize];
        let mut states = match &seat.member {
            Member::Audio(editor) => {
                let pending =
                    self.audio_runtime
                        .operations
                        .busy(crate::application::operations::Target {
                            member,
                            object: editor.focused_file(),
                            server: seat.server,
                        });
                let playing = self.audio_plays(member, editor.focused_file());
                let mut states = json!(editor.actions(
                    member,
                    seat.server,
                    can_undo,
                    can_redo,
                    pending,
                    playing
                ));
                let numbered = editor.channel_actions(member).into_iter();
                for (name, state) in numbered.chain(editor.brush_actions(member)) {
                    states[name] = json!(state);
                }
                states
            }
            Member::Multitrack(editor) => {
                let stops = self
                    .tracks
                    .get(&member)
                    .map(multitrack_runs::Tracks::stops_at_end)
                    // before it plays, where its first pass will end
                    .or_else(|| {
                        let end = self.starts_ending(crate::preferences::MULTITRACK);
                        Some(end == clausters_editing::playback::End::Contents)
                    });
                json!(editor.actions(can_undo, can_redo, stops))
            }
            Member::Notes(editor) => json!(editor.actions(can_undo, can_redo)),
            Member::Points(editor) => json!(editor.actions(can_undo, can_redo)),
            #[cfg(feature = "notation")]
            Member::Score(editor) => json!(editor.actions(can_undo, can_redo)),
            _ => json!({}),
        };
        // **the play tool shows what a press does**, every application's
        if let Some(rolling) = rolling {
            crate::transport::show(&mut states, rolling);
        }
        // and the end switch where a pass ends, a roll's and a page's (a
        // multitrack's editor reads its own)
        if let Some(ends) = self.roll_ends(member) {
            crate::transport::show_end(&mut states, Some(ends));
        }
        crate::transport::show_metronome(&mut states, self.metronome_on(member));
        let (recording, count_in, pre_roll) = self.recording_reads(member);
        crate::transport::show_recording(&mut states, recording, count_in, pre_roll);
        states
    }

    /// The version a host names back.
    pub fn version(&self) -> i64 {
        self.version
    }

    /// Whether there is an edit to step back over.
    pub fn can_undo(&self) -> bool {
        self.services.histories.can_undo()
    }

    /// Whether there is an undone edit to step forward into.
    pub fn can_redo(&self) -> bool {
        self.services.histories.can_redo()
    }

    /// What an undo would be called.
    pub fn undo_label(&self) -> Option<String> {
        self.services.histories.undo_label()
    }

    /// What a redo would be called.
    pub fn redo_label(&self) -> Option<String> {
        self.services.histories.redo_label()
    }

    /// **The history `member`'s window walks, as it reads now** -- the
    /// context's with `None`: what an undo and a redo are, and its entries
    /// ([`crate::history_list::read`]). A member with no document walks an
    /// empty one.
    pub fn history_state(&mut self, member: Option<MemberId>) -> Value {
        let bare = member
            .and_then(|member| self.member(member))
            .is_some_and(Member::is_without_document);
        let empty = History::new();
        if !bare {
            self.select(member);
        }
        let history = if bare {
            &empty
        } else {
            self.services.histories.selected_history()
        };
        let saved = match member {
            Some(member) if !bare => self.saved_state(member, history),
            _ => history.saved_at(),
        };
        let mut state = crate::history_list::read(history, saved);
        state["version"] = json!(self.version);
        state["canUndo"] = json!(history.can_undo());
        state["canRedo"] = json!(history.can_redo());
        state["undoLabel"] = json!(history.undo_label());
        state["redoLabel"] = json!(history.redo_label());
        state
    }

    /// **The list of the history `member`'s window shows** and what it shows
    /// now ([`crate::history_list::props`]): `None` where the window has no
    /// such list, or has it hidden.
    pub fn window_history(&mut self, member: MemberId) -> Option<(i32, Value)> {
        use crate::panels::shown;
        use crate::turn::Converse;
        let panel = crate::history_list::PANEL;
        let (list, open) = match self.member(member)? {
            Member::Audio(editor) => (editor.history_list(), shown(&**editor, panel)),
            Member::Multitrack(editor) => (editor.history_list(), shown(&**editor, panel)),
            Member::Notes(editor) => (editor.history_list(), shown(&**editor, panel)),
            #[cfg(feature = "notation")]
            Member::Score(editor) => (editor.history_list(), shown(&**editor, panel)),
            _ => return None,
        };
        let list = list.filter(|_| open == Some(true))?;
        if self.member(member)?.is_without_document() {
            return Some((
                list,
                crate::history_list::props(&History::new(), None, &|_| String::new()),
            ));
        }
        self.select_member(member);
        let history = self.services.histories.selected_history();
        let name = |structure: StructureId| self.structure_name(structure, history);
        let saved = self.saved_state(member, history);
        Some((list, crate::history_list::props(history, saved, &name)))
    }

    /// **Where the history `member`'s window walks stands**
    /// ([`crate::history_list::Stands`]); `None` for a window with no
    /// document.
    pub fn stands(&mut self, member: MemberId) -> Option<crate::history_list::Stands> {
        if self.member(member)?.is_without_document() {
            return None;
        }
        self.select_member(member);
        let history = self.services.histories.selected_history();
        Some(crate::history_list::Stands::of(history))
    }

    /// **What the history calls the structure an entry changed**: the document
    /// a window keeps by its name; notes a multitrack's boxes read by what the
    /// multitrack calls them; else its domain.
    fn structure_name(&self, structure: StructureId, history: &History) -> String {
        let seats = || {
            let seats = self.seats.iter().enumerate();
            seats.filter(|(_, seat)| seat.structure == structure)
        };
        let title = seats().find_map(|(at, _)| Some(self.work_of(at as MemberId)?.0));
        let boxes = || {
            let sequence = seats().find_map(|(_, seat)| match &seat.member {
                Member::Notes(editor) => Some(editor.sequence()),
                #[cfg(feature = "notation")]
                Member::Score(editor) => editor.sequence(),
                _ => None,
            })?;
            self.seats.iter().find_map(|seat| match &seat.member {
                Member::Multitrack(editor) => editor.called(sequence),
                _ => None,
            })
        };
        let domain = || history.domain(structure).unwrap_or_default().to_string();
        title.or_else(boxes).unwrap_or_else(domain)
    }

    /// **The state of `history` the file of `member`'s window holds**: where
    /// it was last written, else where it was opened. `None` where there is no
    /// file, where no walk reaches it, and where the order is over several
    /// files and only another's was written. A view of what another window
    /// keeps (a roll over a box of a multitrack) reads that one's.
    fn saved_state(&self, member: MemberId, history: &History) -> Option<usize> {
        if self.document_path(member).is_none() {
            let owns = self.work_of(member).is_some_and(|(_, asks, _)| asks);
            return history.saved_at().filter(|_| !owns);
        }
        match self.structure(member).and_then(|s| history.saved_of(s)) {
            Some(mark) => mark,
            None if history.has_marks() => None,
            None => history.saved_at(),
        }
    }

    /// The structure `member` is in the order: the identity every member with
    /// its key shares, and what a client names that structure's widgets by.
    pub fn structure(&self, member: MemberId) -> Option<StructureId> {
        self.seats.get(member as usize).map(|seat| seat.structure)
    }

    /// **Takes a member in**, as the structure `key` names: the identity a
    /// member with the same key already has, or a new one -- in the
    /// context's shared order.
    pub fn join(&mut self, key: &str, member: Member) -> MemberId {
        self.admit(member, Order::Context(key))
    }

    /// **Takes a member in as a view of `parent`'s editor**: in the order of
    /// the object `parent` has open, as the structure `key` names there. A
    /// roll opened from a multitrack's box shares that multitrack's history
    /// and no other editor's, and the same key under another editor is
    /// another structure.
    pub fn join_view(&mut self, parent: MemberId, key: &str, member: Member) -> MemberId {
        let anchor = self.seats.get(parent as usize).map(|seat| Object {
            member: parent,
            id: object_id(&seat.member),
        });
        match anchor {
            Some(anchor) => self.admit(member, Order::View(anchor, key)),
            None => self.admit(member, Order::Context(key)),
        }
    }

    /// **Takes a member in where `place` says**, under `key`.
    pub fn join_at(&mut self, place: Place, key: &str, member: Member) -> MemberId {
        match place {
            Place::Apart => self.admit(member, Order::OwnNamed(key)),
            Place::Beside(parent) => self.join_view(parent, key, member),
        }
    }

    /// **Takes a member in with an undo order of its own**: its object shares
    /// no history with any other member's, whatever was opened before it.
    /// Sharing an order is a composition the caller asks for ([`join`]).
    ///
    /// [`join`]: Self::join
    pub fn open_independent(&mut self, member: Member) -> MemberId {
        self.admit(member, Order::Own)
    }

    fn admit(&mut self, mut member: Member, order: Order<'_>) -> MemberId {
        if let Member::Audio(editor) = &mut member {
            editor.share(self.shared.clone());
        }
        let id = self.seats.len() as MemberId;
        let object = Object {
            member: id,
            id: object_id(&member),
        };
        let domain = member.domain();
        let histories = &mut self.services.histories;
        let structure = match order {
            Order::Context(key) => histories.join(object, key, &domain),
            Order::View(anchor, key) => histories.join_with(object, anchor, key, &domain),
            Order::Own => histories.focus(object, &domain),
            Order::OwnNamed(key) => histories.own(object, key, &domain),
        };
        let ids = self.parameters.clone();
        match &mut member {
            Member::Multitrack(editor) => {
                editor.share_parameters(ids, structure.0 as i64);
                if let Some(engine) = &self.engine {
                    let _ = editor.set_input_open(engine.inputs() > 0);
                }
            }
            Member::Notes(editor) => editor.share_parameters(ids, structure.0 as i64),
            Member::Audio(editor) => editor.share_parameters(ids),
            _ => {}
        }
        self.seats.push(Seat {
            member,
            structure,
            server: ServerInstance::default(),
        });
        id
    }

    /// **Selects whose order the next step and state read**: `member`'s (for
    /// an audio editor, the order of the file in focus) or, with `None`, the
    /// context's. A turn of a member selects its own; a caller stepping
    /// for a window names it here first.
    pub fn select(&mut self, member: Option<MemberId>) {
        match member {
            Some(member) => self.select_member(member),
            None => self.services.histories.select(ScopeId(0)),
        }
    }

    fn close_audio_file(&mut self, member: MemberId, file: i64) {
        self.services.histories.close(Object { member, id: file });
    }

    fn select_member(&mut self, member: MemberId) {
        let Some(seat) = self.seats.get(member as usize) else {
            return;
        };
        // Domain adapters supply object identity; order membership is generic.
        // An editor with nothing open has no order, and another window's is not
        // left for it to walk; nor does a step of what it held, which another
        // window may go on with, reach it.
        if seat.member.is_without_document() {
            self.seats[member as usize].structure = NO_STRUCTURE;
            return self.services.histories.select_nothing();
        }
        let object = object_id(&seat.member);
        let domain = seat.member.domain();
        let structure = self
            .services
            .histories
            .focus(Object { member, id: object }, &domain);
        self.seats[member as usize].structure = structure;
    }

    /// **The title member `member`'s window shows** as its work stands: its
    /// own, led by the unsaved mark while the window is the work's only
    /// holder and holds work its file does not
    /// ([`crate::closing::shown_title`]). `None` for a member with no window
    /// of its own to title.
    pub fn window_title(&self, member: MemberId) -> Option<String> {
        let (title, asks, unsaved) = self.work_of(member)?;
        Some(crate::closing::shown_title(&title, asks, unsaved))
    }

    /// **Which document member `member`'s window shows** (its `document`): a
    /// number that changes when it opens another. `None` for a window that
    /// holds one structure for as long as it is open, and for the audio
    /// editor's, which holds several files and states the view of each as it
    /// comes into focus.
    pub fn window_document(&self, member: MemberId) -> Option<i64> {
        match self.member(member)? {
            Member::Multitrack(editor) => Some(editor.document_binding()),
            #[cfg(feature = "notation")]
            Member::Score(editor) => Some(editor.binding()),
            Member::Notes(editor) => Some(crate::file::FileWindow::binding(&**editor)),
            _ => None,
        }
    }

    /// **What member `member`'s window says on its status bar** (its
    /// `status_items`): the file shown's rate, depth and format, or the
    /// multitrack's rate and depth. `None` for a member that says nothing
    /// there.
    pub fn window_status(&self, member: MemberId) -> Option<Value> {
        match self.member(member)? {
            Member::Audio(editor) => Some(editor.status_items()),
            Member::Multitrack(editor) => Some(editor.status_items()),
            _ => None,
        }
    }

    /// **Whether member `member`'s transport rolls**, as the engine says
    /// now: what its play tool shows ([`crate::transport::show`]). `None`
    /// for a member with no transport (a curve).
    pub fn rolling(&self, member: MemberId) -> Option<bool> {
        Some(match self.member(member)? {
            Member::Audio(_) => coordinator::rolling(self, member),
            Member::Multitrack(_) => self.multitrack_rolls(member),
            #[cfg(feature = "notation")]
            Member::Score(_) => self.roll_rolls(member),
            Member::Notes(_) => self.roll_rolls(member),
            _ => return None,
        })
    }

    /// **Whether member `member`'s window asks before it closes**
    /// ([`crate::closing::window_asks`]): what the host writes on every
    /// application's window it draws. `None` for a member that has no
    /// window of its own to close.
    pub fn window_asks(&self, member: MemberId) -> Option<bool> {
        use crate::closing::window_asks;
        Some(match self.member(member)? {
            Member::Audio(editor) => window_asks(editor.as_ref()),
            Member::Multitrack(editor) => window_asks(editor.as_ref()),
            #[cfg(feature = "notation")]
            Member::Score(editor) => window_asks(editor.as_ref()),
            Member::Notes(editor) => window_asks(editor.as_ref()),
            _ => return None,
        })
    }

    /// **What a quit would lose** ([`crate::quitting`]): the document of every
    /// member whose window is the work's only holder and holds work its file
    /// does not, named by its own title; each such file of a window that
    /// holds several, the one in view first, named by its own.
    pub fn unsaved_work(&self) -> Vec<crate::quitting::Unsaved> {
        use crate::quitting::Unsaved;
        let of = |window, file, title| Unsaved {
            window,
            file,
            title,
        };
        (0..self.seats.len() as MemberId)
            .filter_map(|member| {
                let (title, asks, unsaved) = self.work_of(member)?;
                let window = self.member_window(member).filter(|_| asks && unsaved)?;
                Some(match self.member(member) {
                    Some(Member::Audio(editor)) => editor
                        .unsaved_files()
                        .into_iter()
                        .map(|(file, title)| of(window, Some(file), title))
                        .collect(),
                    _ => vec![of(window, None, title)],
                })
            })
            .flatten()
            .collect()
    }

    /// **Whether a form of member `member`'s window is up**, waiting for the
    /// hand ([`crate::turn::Converse::asking`]).
    pub fn asking(&self, member: MemberId) -> bool {
        use crate::turn::Converse;
        match self.member(member) {
            Some(Member::Audio(editor)) => editor.asking(),
            Some(Member::Multitrack(editor)) => editor.asking(),
            #[cfg(feature = "notation")]
            Some(Member::Score(editor)) => editor.asking(),
            Some(Member::Notes(editor)) => editor.asking(),
            _ => false,
        }
    }

    /// Member `member`'s window, when it has one open.
    fn member_window(&self, member: MemberId) -> Option<i32> {
        use crate::turn::Converse;
        match self.member(member)? {
            Member::Audio(editor) => editor.window_id(),
            Member::Multitrack(editor) => editor.window_id(),
            #[cfg(feature = "notation")]
            Member::Score(editor) => editor.window_id(),
            Member::Notes(editor) => editor.window_id(),
            _ => None,
        }
    }

    /// Member `member`'s title, whether its window asks before it closes,
    /// and whether it holds work its file does not.
    fn work_of(&self, member: MemberId) -> Option<(String, bool, bool)> {
        use crate::turn::Converse;
        let (title, asks, unsaved) = match self.member(member)? {
            Member::Audio(editor) => (editor.title(), editor.asks_to_close(), editor.unsaved()),
            Member::Multitrack(editor) => (
                editor.title(),
                editor.asks_to_close(),
                editor.has_document() && editor.unsaved_at(self.version),
            ),
            #[cfg(feature = "notation")]
            Member::Score(editor) => (
                editor.title(),
                editor.asks_to_close(),
                editor.asks_to_close() && editor.unsaved_at(self.version),
            ),
            Member::Notes(editor) if editor.asks_to_close() => {
                (editor.title(), true, editor.unsaved_at(self.version))
            }
            _ => return None,
        };
        // **the document first**: a window over a file says which, as
        // `take.wav - Audio`, so two windows of one application are told
        // apart; one no file holds yet says the application alone
        let title = match self.document_path(member) {
            Some(path) => format!("{} - {title}", crate::files::name(&path)),
            None => title.to_string(),
        };
        Some((title, asks, unsaved))
    }

    /// **The audio member that holds the sound file at `path`**, and that
    /// file's identity in its list. A sound file is open once in a host, so
    /// an open of it focuses that file in that member's window instead.
    pub fn audio_file_holding(&self, path: &str) -> Option<(MemberId, i64)> {
        self.seats
            .iter()
            .enumerate()
            .find_map(|(member, seat)| match &seat.member {
                Member::Audio(editor) => editor
                    .file_holding(path)
                    .map(|file| (member as MemberId, file)),
                _ => None,
            })
    }

    /// **Whether anything open reads a file in `folder`**: what a window that
    /// goes asks of its working folder, since a render it made may be in
    /// another take, pasted, or on the clipboard.
    pub fn reads_under(&self, folder: &std::path::Path) -> bool {
        let under = |path: &String| std::path::Path::new(path).starts_with(folder);
        self.audio_files_read().iter().any(under)
    }

    /// **Every file a take of the context reads, or the clipboard names**:
    /// the samples, their peaks and the spectral summary beside them.
    fn audio_files_read(&self) -> std::collections::HashSet<String> {
        self.seats
            .iter()
            .filter_map(|seat| match &seat.member {
                Member::Audio(editor) => Some(
                    editor
                        .files_read(None)
                        .flat_map(|(_, source)| source.files(editor.analyses())),
                ),
                _ => None,
            })
            .flatten()
            .chain(self.copied_files())
            .collect()
    }

    /// The files the clipboard names, where they are now.
    fn copied_files(&self) -> Vec<String> {
        let clipboard = &self.services.clipboard;
        let held = clipboard.held().map(|id| self.shared.copy_files(id));
        (clipboard.files().into_iter())
            .chain(held.into_iter().flatten())
            .collect()
    }

    /// **What can be deleted of the `files` a closed file let go of**: not
    /// what another take reads, pasted there, which is that take's from now
    /// on, nor what the clipboard names.
    pub(crate) fn let_go_of(&mut self, files: Vec<String>) -> Vec<String> {
        let read = self.audio_files_read();
        let (kept, gone): (Vec<String>, Vec<String>) =
            files.into_iter().partition(|path| read.contains(path));
        for path in kept {
            self.seats.iter_mut().any(|seat| match &mut seat.member {
                Member::Audio(editor) => editor.adopt_render(&path),
                _ => false,
            });
        }
        gone
    }

    /// **What a save of `member`'s file `file` finds of the rest**: the files
    /// the other takes read, and the ones open in other windows or in other
    /// rows of its own.
    fn elsewhere(&self, member: MemberId, file: i64) -> crate::audio::shared::Elsewhere {
        let mut elsewhere = crate::audio::shared::Elsewhere::default();
        for (at, seat) in self.seats.iter().enumerate() {
            let own = (at as MemberId == member).then_some(file);
            if let Member::Audio(editor) = &seat.member {
                let read = editor.files_read(own);
                (elsewhere.read).extend(read.map(|(id, source)| (id, source.clone())));
                let app = own.is_none().then_some("audio");
                (elsewhere.open).extend(editor.paths_open(own).map(|path| (path.into(), app)));
            } else if let Some(path) = self.document_path(at as MemberId) {
                let app = self
                    .holder_of_file(&path)
                    .map_or("multitrack", |(_, app)| app);
                elsewhere.open.push((path, Some(app)));
            }
        }
        elsewhere
    }

    /// **Every take follows the files a save moved**, whichever window it is
    /// in. Answers the members whose takes read one of them, `but` apart.
    fn follow_moves(&mut self, but: MemberId) -> Vec<MemberId> {
        let mut moved = Vec::new();
        for (at, seat) in self.seats.iter_mut().enumerate() {
            if let Member::Audio(editor) = &mut seat.member
                && !editor.follow_moves().is_empty()
                && at as MemberId != but
            {
                moved.push(at as MemberId);
            }
        }
        moved
    }

    /// **The window that holds the document at `path`**, if one does: a
    /// multitrack over that file, a score over that file, or an
    /// audio editor with that sound file in its list. A document is open once
    /// in a host, so an open of it from another window is refused
    /// ([`Self::no_other_holds`]).
    pub fn window_holding_file(&self, path: &str) -> Option<i32> {
        self.holder_of_file(path).map(|(window, _)| window)
    }

    /// The window that holds the document at `path`, and its application as a
    /// reader calls it.
    fn holder_of_file(&self, path: &str) -> Option<(i32, &'static str)> {
        self.seats.iter().find_map(|seat| match &seat.member {
            Member::Audio(editor) if editor.file_holding(path).is_some() => {
                Some((crate::turn::Converse::window_id(editor.as_ref())?, "audio"))
            }
            #[cfg(feature = "notation")]
            Member::Score(editor)
                if editor
                    .file_path()
                    .is_some_and(|held| same_file(&held, path)) =>
            {
                Some((crate::turn::Converse::window_id(editor.as_ref())?, "score"))
            }
            Member::Notes(editor)
                if editor
                    .file_path()
                    .is_some_and(|held| same_file(&held, path)) =>
            {
                Some((crate::turn::Converse::window_id(editor.as_ref())?, "notes"))
            }
            Member::Multitrack(editor)
                if editor.has_document()
                    && editor
                        .file()
                        .path
                        .as_deref()
                        .is_some_and(|held| same_file(held, path)) =>
            {
                Some((editor.window_id()?, "multitrack"))
            }
            _ => None,
        })
    }

    /// **No document is written over a file another window has open, nor
    /// opened beside it**: what that window holds would be gone from the disk,
    /// and its next save would write over this one's. The refusal says which
    /// application has it, and no window comes forward. `own` is the file the
    /// document is written to already, and `here` its window; an export, which
    /// is no document's file, names neither.
    pub fn no_other_holds(
        &self,
        path: &str,
        own: Option<&str>,
        here: Option<i32>,
    ) -> Result<(), String> {
        if own.is_some_and(|own| same_file(own, path)) {
            return Ok(());
        }
        match self.holder_of_file(path) {
            Some((window, app)) if Some(window) != here => {
                Err(crate::on_disk::open_elsewhere(path, app))
            }
            _ => Ok(()),
        }
    }

    /// A member, to read.
    pub fn member(&self, member: MemberId) -> Option<&Member> {
        self.seats.get(member as usize).map(|seat| &seat.member)
    }

    /// A member, to read or to hand the facts it draws from.
    pub fn member_mut(&mut self, member: MemberId) -> Option<&mut Member> {
        self.seats
            .get_mut(member as usize)
            .map(|seat| &mut seat.member)
    }

    /// What its audio members hand on by reference ([`crate::audio::shared`]).
    #[cfg(test)]
    pub(crate) fn shared(&self) -> &crate::audio::shared::Shared {
        &self.shared
    }

    /// **The lists its audio members named since the last call**, for the
    /// host: what their answers name by number, handed over by reference.
    pub fn said(&self) -> Vec<(u64, clausters_document::parts::FileList)> {
        self.shared.said()
    }

    /// **Member `member`'s window is gone**, whatever kind of member it is:
    /// it is in no window now, so it holds no file a later open would find
    /// ([`Self::window_holding_file`]), and what it drew is let go. One rule
    /// for every kind, since a window the application frees itself is never
    /// answered by a `/gui_closed` that would tell the member.
    pub fn window_gone(
        &mut self,
        member: MemberId,
        ids: &mut clausters_core::wire::ids::IdSpaces,
    ) -> Vec<Freed> {
        use crate::turn::Converse;
        match self.member_mut(member) {
            Some(Member::Multitrack(editor)) => Converse::closed(editor.as_mut()),
            Some(Member::Audio(editor)) => Converse::closed(editor.as_mut()),
            Some(Member::Notes(editor)) => Converse::closed(editor.as_mut()),
            Some(Member::Points(editor)) => Converse::closed(editor.as_mut()),
            #[cfg(feature = "notation")]
            Some(Member::Score(editor)) => Converse::closed(editor.as_mut()),
            // a client's own structure: no window of the context's
            Some(Member::External { .. }) | None => {}
        }
        let freed = self.forget_audio(member);
        self.forget_multitrack(member, ids);
        self.forget_roll(member, ids);
        freed
    }

    /// **An audio member whose window is gone leaves the context**: every
    /// file it holds is closed, its history with it, so the takes and the
    /// renders only it named are let go; its session goes, and what is left
    /// of it is an editor with no file. Its seat stays, so no other member's
    /// number moves. Answers what that freed, the renders to delete among it.
    pub(crate) fn forget_audio(&mut self, member: MemberId) -> Vec<Freed> {
        self.sessions.remove(&member);
        let files = match self.member_mut(member) {
            Some(Member::Audio(editor)) => editor.let_go_files(),
            _ => return Vec::new(),
        };
        for id in files {
            self.services.histories.close(Object { member, id });
        }
        let freed = self.release();
        let shared = self.shared.clone();
        if let Some(Member::Audio(editor)) = self.member_mut(member) {
            **editor = AudioEditor::empty();
            editor.share(shared);
        }
        self.sync_resources();
        freed
    }

    /// **An edit that leaves no entry still moves the version**: one applied
    /// with no inverse to record, which a host must stop naming the version it
    /// was made against. Answers the version it moved to.
    pub fn moved(&mut self) -> i64 {
        self.version += 1;
        self.version
    }

    /// **Records an entry** under `member`'s structure -- what an external
    /// member hands over for an edit it applied itself -- continuing the entry
    /// before it when `coalesce` says the hand has not stopped. Answers whether
    /// the history took it, and moves the version when it did.
    pub fn record(&mut self, member: MemberId, record: &Record, coalesce: bool) -> bool {
        self.select_member(member);
        let Some(structure) = self.seats.get(member as usize).map(|s| s.structure) else {
            return false;
        };
        self.interrupt(structure, None);
        let taken = self.record_at(structure, record, |entry| {
            if coalesce { entry.continuing() } else { entry }
        });
        if taken {
            self.version += 1;
        }
        taken
    }

    /// **Records an entry already built over structures of this context** --
    /// what an embedder in Rust hands over when it builds its entries with a
    /// vocabulary's own types (the document's log, say) rather than as JSON.
    /// Answers whether the history took it, and moves the version when it did.
    pub fn record_entry(&mut self, entry: Entry) -> bool {
        let taken = self.services.histories.record(entry);
        if taken {
            self.version += 1;
        }
        taken
    }

    /// **Applies and records through a vocabulary's own door**: `apply` is
    /// handed the history and `member`'s structure, and answers whether it
    /// recorded -- what an embedder in Rust does when the vocabulary applies and
    /// records in one call (the document's `apply_logged_in`). The version moves
    /// when it did.
    pub fn record_with(
        &mut self,
        member: MemberId,
        apply: impl FnOnce(&mut History, StructureId) -> bool,
    ) -> bool {
        self.select_member(member);
        let Some(structure) = self.structure(member) else {
            return false;
        };
        let taken = apply(self.services.histories.selected_history_mut(), structure);
        if taken {
            self.interrupt(structure, None);
            self.version += 1;
        }
        taken
    }

    /// **`structure` was edited by `except`, or by none of its windows**: a
    /// gesture another window of it has open counts from what that left, and its
    /// next value is an entry of its own.
    fn interrupt(&mut self, structure: StructureId, except: Option<MemberId>) {
        for (id, seat) in self.seats.iter_mut().enumerate() {
            if seat.structure != structure || Some(id as MemberId) == except {
                continue;
            }
            match &mut seat.member {
                Member::Multitrack(editor) => editor.interrupted(),
                Member::Notes(editor) => editor.interrupted(),
                _ => {}
            }
        }
    }

    fn record_at(
        &mut self,
        structure: StructureId,
        record: &Record,
        as_: impl FnOnce(Entry) -> Entry,
    ) -> bool {
        let mut entry: Option<Entry> = None;
        for leg in &record.legs {
            let Ok(forward) = serde_json::from_value::<Step>(leg.forward.clone()) else {
                continue;
            };
            let backward = Opaque(leg.backward.clone());
            let next = match entry.take() {
                Some(e) => e.and(structure, forward, backward),
                None => Entry::new(record.label.clone(), structure, forward, backward),
            };
            let next = next.holding(
                leg.holds_forward.iter().map(|s| SourceId(*s)),
                leg.holds_backward.iter().map(|s| SourceId(*s)),
            );
            entry = Some(if leg.key.is_empty() {
                next
            } else {
                next.keyed(leg.key.clone())
            });
        }
        entry.is_some_and(|entry| self.services.histories.record(as_(entry)))
    }

    /// **One message to a member**, read, recorded and answered.
    ///
    /// `None` for a member that is not there or does not read messages (an
    /// external one).
    pub fn event(&mut self, member: MemberId, event: &Event) -> Option<Turned> {
        self.select_member(member);
        // **where a save goes is answered as the path is chosen**, before
        // anything else is asked about it
        if let Some(Member::Audio(editor)) = self.member(member)
            && editor.asks_where()
        {
            let elsewhere = self.elsewhere(member, editor.focused_file());
            self.shared.set_elsewhere(elsewhere);
        }
        let version = self.version;
        let seat = self.seats.get_mut(member as usize)?;
        let structure = seat.structure;
        let mut outcome = match &mut seat.member {
            Member::Multitrack(editor) => {
                let target = crate::application::operations::Target {
                    member,
                    object: editor.document_binding(),
                    server: seat.server,
                };
                let outcome = match self.multitrack_runtime.operations.check_write(target) {
                    Ok(()) => editor.event(event, version),
                    Err(reason) => multitrack::Outcome {
                        turn: Kind::Route,
                        version,
                        answer: Some(clausters_editing::conversation::answer(
                            event.args.get(1).map_or(0, int),
                            version,
                            Some(reason.into()),
                            Vec::new(),
                        )),
                        ..Default::default()
                    },
                };
                Outcome::Multitrack(outcome)
            }
            Member::Audio(editor) => Outcome::Audio(Box::new(editor.event(event, version))),
            Member::Notes(editor) => Outcome::Notes(editor.event(event, version)),
            Member::Points(editor) => Outcome::Points(editor.event(event, version)),
            #[cfg(feature = "notation")]
            Member::Score(editor) => Outcome::Score(editor.event(event, version)),
            Member::External { .. } => return None,
        };
        if let Some(record) = outcome.record().cloned() {
            let continuing = outcome.continuing();
            self.interrupt(structure, Some(member));
            self.record_at(structure, &record, |entry| {
                if continuing {
                    entry.of_gesture()
                } else {
                    entry
                }
            });
        }
        let mut corrections = Vec::new();
        if outcome.changed() {
            self.version = outcome.version();
            // **a value is drawn by what shows it**: a window over another
            // structure is told the version and nothing else
            let only = match &outcome {
                Outcome::Multitrack(o) if !o.reach.picture => Some(structure),
                _ => None,
            };
            corrections = match self.shown_sequence(member) {
                Some(shared) => self.sequence_told(&shared, Some(member)),
                None => self.corrections(Some(member), only),
            };
        }
        let mut stepped = None;
        if outcome.kind() == Kind::Step {
            let (seq, direction) = outcome.step();
            let step = self.walk_history(direction);
            let pending = step.operation.as_ref().map(|prepared| prepared.ticket);
            if let Some(ticket) = pending {
                self.audio_runtime.acknowledge_walk(ticket, member, seq);
            }
            let version = self.version;
            let reason = step.reason.clone();
            if let Some(seat) = self.seats.get(member as usize) {
                match &seat.member {
                    Member::Multitrack(editor) => {
                        outcome.answer(editor.acknowledge(seq, version, reason));
                    }
                    Member::Audio(editor) => {
                        outcome.answer(editor.acknowledge(seq, version, reason));
                    }
                    Member::Notes(editor) => {
                        outcome.answer(editor.acknowledge(seq, version, reason));
                    }
                    Member::Points(editor) => {
                        outcome.answer(editor.acknowledge(seq, version, reason));
                    }
                    #[cfg(feature = "notation")]
                    Member::Score(editor) => {
                        outcome.answer(editor.acknowledge(seq, version, reason));
                    }
                    Member::External { .. } => {}
                }
            }
            if pending.is_some() {
                outcome.hold_answer();
            }
            stepped = Some(step);
        }
        let freed = self.release();
        Some(Turned {
            outcome,
            stepped,
            corrections,
            freed,
            version: self.version,
        })
    }

    /// **One verb a client calls on a member** -- `request` as that member's
    /// own verbs read it -- read, recorded and answered like a message: an edit
    /// the hand asked for through the client rather than on the page.
    ///
    /// `None` for a member that is not there or takes no verbs this way.
    pub fn act(&mut self, member: MemberId, request: &Value) -> Option<Turned> {
        self.select_member(member);
        let version = self.version;
        let seat = self.seats.get_mut(member as usize)?;
        let structure = seat.structure;
        let outcome = match &mut seat.member {
            Member::Audio(editor) => Outcome::Audio(Box::new(editor.act(request, version))),
            #[cfg(feature = "notation")]
            Member::Score(editor) => Outcome::Score(editor.act(request, version)),
            _ => return None,
        };
        if let Some(record) = outcome.record().cloned() {
            self.interrupt(structure, Some(member));
            self.record_at(structure, &record, |entry| entry);
        }
        let mut corrections = Vec::new();
        if outcome.changed() {
            self.version = outcome.version();
            corrections = match self.shown_sequence(member) {
                Some(shared) => self.sequence_told(&shared, Some(member)),
                None => self.corrections(Some(member), None),
            };
        }
        let freed = self.release();
        Some(Turned {
            outcome,
            stepped: None,
            corrections,
            freed,
            version: self.version,
        })
    }

    /// **A step of the selected order, whoever asked for it**: one whose
    /// legs include an audio file is prepared as an operation (its I/O is
    /// the caller's to carry, `Stepped::operation`); any other is taken
    /// at once ([`step`]).
    ///
    /// [`step`]: Self::step
    pub(super) fn walk_history(&mut self, direction: Direction) -> Stepped {
        if let Some(why) = self.step_refused(direction) {
            return self.refused_walk(why);
        }
        self.prepare_audio_walk(direction)
            .unwrap_or_else(|| self.step(direction))
    }

    /// **One step of the history**, handed round the members.
    ///
    /// Each leg goes to the members holding its structure: every multitrack
    /// editor over the multitrack applies it to the multitrack it draws; a write to a take
    /// and an external member's payloads are carried out once, by the caller. A
    /// step nothing could apply is not a step: the cursor goes back, and the
    /// entry is still there.
    pub fn step(&mut self, direction: Direction) -> Stepped {
        if let Some(why) = self.step_refused(direction) {
            return self.refused_walk(why);
        }
        self.prepare_multitrack_walk(direction)
            .unwrap_or_else(|| self.step_now(direction))
    }

    fn step_now(&mut self, direction: Direction) -> Stepped {
        let from = self.services.histories.selected_history().position();
        let mut out = Stepped {
            stepped: false,
            operation: None,
            reason: None,
            effects: Vec::new(),
            corrections: Vec::new(),
            freed: Vec::new(),
            version: self.version,
            reached: reached::Reached::default(),
        };
        let targets: Vec<_> = self
            .services
            .histories
            .peek_walk(direction)
            .into_iter()
            .flat_map(|walked| walked.legs.into_iter().map(|(structure, _)| structure))
            .collect();
        if self.seats.iter().enumerate().any(|(member, seat)| {
            matches!(seat.member, Member::Audio(_))
                && !self.services.resources.valid(seat.server)
                && self
                    .services
                    .histories
                    .structures_for(member as MemberId)
                    .iter()
                    .any(|structure| targets.contains(structure))
        }) {
            out.reason = Some("the editing order references a previous server instance".into());
            return out;
        }
        let Some(walked) = self.services.histories.walk(direction) else {
            return out;
        };
        // **Whole on every structure, or on none**: what each member was before
        // the step is kept, so a structure that refuses its legs puts back
        // the ones the step already went through.
        let mut kept: Vec<(usize, Kept)> = Vec::new();
        // what each multitrack's window is corrected with, once it is
        let mut walks: Vec<(usize, multitrack::Walked)> = Vec::new();
        let mut refused = false;
        let mut applied = false;
        for (structure, payloads) in &walked.legs {
            self.interrupt(*structure, None);
            let mut written = false;
            let mut seated = false;
            let mut stepped = false;
            // the sequence the structure is, where it is one
            let mut sequence = None;
            for (id, seat) in self.seats.iter_mut().enumerate() {
                let member = id as MemberId;
                let object = self.services.histories.object_for(member, *structure);
                if seat.structure != *structure && object.is_none() {
                    continue;
                }
                match &mut seat.member {
                    Member::Multitrack(editor) => {
                        seated = true;
                        let target = object.map_or(editor.document_binding(), |object| object.id);
                        let loads: Vec<Value> = payloads.iter().map(|p| p.0.clone()).collect();
                        let Some((before, result)) = editor.over_document(target, |editor| {
                            (editor.before_step(), editor.apply_step(&loads))
                        }) else {
                            continue;
                        };
                        kept.push((id, Kept::Multitrack(target, Box::new(before))));
                        let (landed, walk) = result;
                        // **one that shares the multitrack a window before it
                        // put back** moved nothing, and is drawn whole
                        let reach = if landed.is_empty() {
                            Reach::ALL
                        } else {
                            walk.reach
                        };
                        out.reached.multitracks.push((member, reach));
                        walks.push((id, walk));
                        for done in landed {
                            stepped = true;
                            out.effects.push(Effect::Multitrack {
                                member,
                                applied: done,
                            });
                        }
                    }
                    Member::Audio(editor) => {
                        seated = true;
                        let target = object.map_or(editor.focused_file(), |object| object.id);
                        if let Some((before, result)) = editor.over_file(target, |editor| {
                            let before = editor.before_step();
                            let result = payloads.last().and_then(|p| {
                                let moved = editor.step_landing(&p.0).and_then(|(moved, _)| moved);
                                editor.apply(&p.0).then(|| (editor.playback_file(), moved))
                            });
                            (before, result)
                        }) {
                            kept.push((id, Kept::Audio(target, before)));
                            if let Some((file, moved)) = result {
                                stepped = true;
                                out.effects.extend(file.map(|file| Effect::Audio {
                                    member,
                                    file,
                                    moved,
                                }));
                            }
                        }
                    }
                    // One structure, one sequence: every notes editor over it
                    // shares the sequence, so the first applies the step and
                    // the rest are corrected.
                    Member::Notes(editor) if !written => {
                        written = true;
                        seated = true;
                        let (done, back) = editor.apply_step(payloads);
                        kept.push((id, Kept::Notes(back)));
                        sequence = Some(editor.sequence().clone());
                        stepped |= done;
                        out.effects.push(Effect::Notes {
                            member,
                            applied: done,
                        });
                    }
                    // One curve, shared by every points editor over it: the
                    // first applies the step and the rest are corrected.
                    Member::Points(editor) if !written => {
                        written = true;
                        seated = true;
                        kept.push((id, Kept::Points(editor.before_step())));
                        let mut left = None;
                        for payload in payloads {
                            left = editor.apply(&payload.0).or(left);
                        }
                        if let Some(points) = left {
                            stepped = true;
                            out.effects.push(Effect::Points { member, points });
                        }
                    }
                    // One score, shared by every score editor over it: the
                    // first loads the page the step names and the rest are
                    // corrected.
                    #[cfg(feature = "notation")]
                    Member::Score(editor) if !written => {
                        written = true;
                        seated = true;
                        let (done, back) = editor.apply_step(payloads);
                        kept.push((id, Kept::Score(back)));
                        sequence = editor.sequence().cloned();
                        stepped |= done;
                        out.effects.push(Effect::Score {
                            member,
                            applied: done,
                        });
                    }
                    // Carried out by the caller, after the step is taken:
                    // nothing here to put back, and nothing that refuses.
                    Member::External { .. } if !written => {
                        written = true;
                        seated = true;
                        stepped |= !payloads.is_empty();
                        out.effects.push(Effect::External {
                            member,
                            payloads: payloads.iter().map(|p| p.0.clone()).collect(),
                        });
                    }
                    _ => {}
                }
            }
            // A structure nobody holds any more has nobody to refuse it; one
            // that is held and moved nothing refused the step.
            if seated && !stepped {
                refused = true;
                break;
            }
            match sequence {
                Some(sequence) => out.reached.sequences.push(sequence),
                None => out.reached.others |= !self.is_multitrack(*structure),
            }
            applied |= stepped;
        }
        if refused || !applied {
            for (id, state) in kept.into_iter().rev() {
                if let Some(seat) = self.seats.get_mut(id) {
                    state.put_back(&mut seat.member);
                }
            }
            self.services.histories.step(Direction::To(from));
            out.effects.clear();
            out.reached = reached::Reached::default();
            let label = &walked.label;
            out.reason = Some(format!("{label}: nothing here can put that edit back"));
            return out;
        }
        self.version += 1;
        out.stepped = true;
        out.version = self.version;
        out.corrections = if out.reached.whole() {
            self.corrections(None, None)
        } else {
            self.walked(walks, &out.reached.sequences)
        };
        out.freed = self.release();
        out
    }

    /// Whether `structure` is a multitrack's, by the windows over it.
    fn is_multitrack(&self, structure: StructureId) -> bool {
        self.seats.iter().enumerate().any(|(id, seat)| {
            matches!(seat.member, Member::Multitrack(_))
                && (seat.structure == structure
                    || self
                        .services
                        .histories
                        .object_for(id as MemberId, structure)
                        .is_some())
        })
    }

    /// **What every window is told of a step that reached no whole picture**:
    /// the multitracks it went through what moved, those that show a sequence
    /// of `sequences` what it says now, and the others where the version is.
    fn walked(
        &mut self,
        walks: Vec<(usize, multitrack::Walked)>,
        sequences: &[crate::notes::Shared],
    ) -> Vec<Corrected> {
        let version = self.version;
        let mut said: std::collections::HashMap<
            usize,
            Vec<clausters_editing::conversation::Correction>,
        > = Default::default();
        let mut tell = |id: usize, answer: Answer| {
            if let Answer::Push { corrections, .. } = answer {
                said.entry(id).or_default().extend(corrections);
            }
        };
        for (id, walk) in walks {
            if let Some(Member::Multitrack(editor)) = self.seats.get_mut(id).map(|s| &mut s.member)
            {
                tell(id, editor.walked(walk, version));
            }
        }
        for shared in sequences {
            for Corrected { member, answer } in self.sequence_told(shared, None) {
                tell(member as usize, answer);
            }
        }
        (0..self.seats.len())
            .filter(|id| self.member_window(*id as MemberId).is_some())
            .map(|id| Corrected {
                member: id as MemberId,
                answer: match said.remove(&id) {
                    Some(corrections) => {
                        clausters_editing::conversation::answer(0, version, None, corrections)
                    }
                    None => self.at_version(),
                },
            })
            .collect()
    }

    /// What every member's window but `except` is corrected with; with `only`,
    /// the windows over another structure are told where the version is and
    /// draw nothing again.
    fn corrections(
        &mut self,
        except: Option<MemberId>,
        only: Option<StructureId>,
    ) -> Vec<Corrected> {
        let version = self.version;
        let told = self.at_version();
        let mut out = Vec::new();
        let shown: Vec<bool> = (0..self.seats.len())
            .map(|id| self.member_window(id as MemberId).is_some())
            .collect();
        for (id, seat) in self.seats.iter_mut().enumerate() {
            let member = id as MemberId;
            if Some(member) == except {
                continue;
            }
            if only.is_some_and(|only| only != seat.structure) {
                if !shown[id] {
                    continue;
                }
                out.push(Corrected {
                    member,
                    answer: told.clone(),
                });
                continue;
            }
            let answer = match &mut seat.member {
                Member::Multitrack(editor) => editor.resync_all(version),
                Member::Audio(editor) => editor.resync_all(version),
                Member::Notes(editor) => editor.resync_all(version),
                Member::Points(editor) => editor.resync_all(version),
                #[cfg(feature = "notation")]
                Member::Score(editor) => editor.resync_all(version),
                Member::External { .. } => continue,
            };
            if answer != Answer::Silent {
                out.push(Corrected { member, answer });
            }
        }
        out
    }
}

impl Editing {
    /// The sequence member `member` shows: a roll's, or that of a page opened
    /// over one.
    fn shown_sequence(&self, member: MemberId) -> Option<crate::notes::Shared> {
        match self.member(member) {
            Some(Member::Notes(editor)) => Some(editor.sequence().clone()),
            #[cfg(feature = "notation")]
            Some(Member::Score(editor)) => editor.sequence().cloned(),
            _ => None,
        }
    }

    /// What the box of `region` plays of the sequence roll `member` is over,
    /// asked of the multitrack that holds it.
    fn box_plays(&self, member: MemberId, region: &str) -> Option<(f64, f64)> {
        let sequence = self.shown_sequence(member)?;
        self.seats.iter().find_map(|seat| match &seat.member {
            Member::Multitrack(editor) => editor.plays_of(region, &sequence),
            _ => None,
        })
    }

    /// **The roll `member` keeps to its box** where a turn of the multitrack's
    /// may have moved it (a trim, a stretch, a step of the history): what its
    /// window is told, [`Answer::Silent`] where the box plays what it did.
    pub fn follow_box(&mut self, member: MemberId) -> Answer {
        let Some(Member::Notes(editor)) = self.member(member) else {
            return Answer::Silent;
        };
        let Some(region) = editor.region().map(str::to_string) else {
            return Answer::Silent;
        };
        let plays = self.box_plays(member, &region);
        let version = self.version;
        match self.member_mut(member) {
            Some(Member::Notes(editor)) => editor.box_moved(plays, version),
            _ => Answer::Silent,
        }
    }

    /// **What an edit of the sequence `shared` tells every window** but
    /// `except`'s: those that show it, a roll or a page, what it says now; a
    /// multitrack with boxes over it, their notes; and any other where the
    /// version is.
    fn sequence_told(
        &mut self,
        shared: &crate::notes::Shared,
        except: Option<MemberId>,
    ) -> Vec<Corrected> {
        let version = self.version;
        let mut out = Vec::new();
        for member in (0..self.seats.len() as MemberId).filter(|id| Some(*id) != except) {
            let shows = self
                .shown_sequence(member)
                .is_some_and(|shown| std::sync::Arc::ptr_eq(&shown, shared));
            let told = match &mut self.seats[member as usize].member {
                Member::Notes(editor) if shows => Some(editor.sequence_moved(version)),
                #[cfg(feature = "notation")]
                Member::Score(editor) if shows => Some(editor.resync_all(version)),
                Member::Multitrack(editor) => editor.sequence_moved(shared, version),
                _ => None,
            };
            let answer = match told {
                Some(Answer::Silent) => continue,
                Some(answer) => answer,
                None if self.member_window(member).is_none() => continue,
                None => self.at_version(),
            };
            out.push(Corrected { member, answer });
        }
        out
    }
}

/// **What puts a member back where a history step found it**, when another
/// structure of the same step refuses it.
enum Kept {
    // boxed: a multitrack is much larger than the other members' states
    Multitrack(i64, Box<crate::multitrack::editor::Kept>),
    Audio(i64, audio::Kept),
    Notes(Vec<clausters_document::EventsIntent>),
    Points(clausters_document::multitrack::Automation),
    #[cfg(feature = "notation")]
    Score(crate::score::editor::Kept),
}

impl Kept {
    fn put_back(self, member: &mut Member) {
        match (self, member) {
            (Kept::Multitrack(object, state), Member::Multitrack(editor)) => {
                editor.over_document(object, |editor| editor.put_back(*state));
            }
            (Kept::Audio(file, state), Member::Audio(editor)) => {
                editor.over_file(file, |editor| editor.put_back(state));
            }
            (Kept::Notes(state), Member::Notes(editor)) => editor.put_back(state),
            (Kept::Points(state), Member::Points(editor)) => editor.put_back(state),
            #[cfg(feature = "notation")]
            (Kept::Score(state), Member::Score(editor)) => editor.put_back(state),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;

/// An answer as a value, for a door to write out.
fn to_value<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or_else(|_| json!({}))
}
