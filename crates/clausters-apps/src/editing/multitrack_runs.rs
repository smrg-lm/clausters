//! **The multitrack's coordinator**: every action of a multitrack member --
//! a gesture, a script's verb, the transport, a close -- carried out in the
//! application that holds its engine, and answered as the window's effects.
//!
//! The audio editor's coordinator ([`super::coordinator`]) runs its actions
//! as runs that stop on what only the caller does, a render above all. A
//! multitrack edit moves where things are and never the samples they read.
//! Multitrack storage and source measurement wait on identified operations;
//! other actions complete in this turn. Playback hands each track's take
//! ([`HeldTake`]) to the engine, into the track's fed buffers. An edit of a track's
//! regions hands the track's take over again and makes no node.
//!
//! The vocabulary is the audio editor's: the window's effects are `echo`
//! (an answer to the window), `set`, `publish`, `resync` (every widget drawn
//! again, after a step that reached its picture), `closeWindow` and `closedWindow`; and
//! `open` (a box of notes asked for its roll, `source`) and `say` (a
//! `reason` the window shows: a save that failed).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use clausters_core::wire::ids::IdSpaces;
use clausters_document::multitrack::nodes::PlannedFeed;
use clausters_document::multitrack::read::{PlacedRegion, track_reads_keeping};
use clausters_document::{NodeId, SourceId};
use clausters_editing::apply::Medium;
use clausters_editing::pass::Left;
use clausters_editing::playback::{MultitrackPlayback, View};
use serde_json::{Value, json};

use super::multitrack_action::{Action, Handle, HandleCall, Kind as ActionKind};
use super::multitrack_recording::After;
use super::{Caller, Editing, Member, MemberId, Raised, Ran};
use crate::closing::Leaving;
use crate::multitrack::editor::{FILE_VERBS, FileChange, Kind, MultitrackEditor, TransportVerb};
use crate::takes::{HeldList, HeldTake};
use crate::turn::Event;
use clausters_document::multitrack::reach::Reach;
use clausters_document::multitrack::read::{PlacedList, PlacedSource};
use clausters_document::parts::TakeFile;

/// How long after an effect is told to fade out it is let go of, in seconds:
/// its fade and what the engine may take to begin it.
const EFFECT_LEAVES: f64 = 0.1;

/// How long a tail's meter reads under [`TAIL_SILENT`] before it is over, in
/// seconds: the meter falls slowly, so the repeats of an echo keep it up. And
/// how long one is heard at the most before it fades out.
const TAIL_QUIET: f64 = 1.0;
const TAIL_SILENT: f32 = 1e-4;
const TAIL_MOST: f64 = 30.0;

/// **What does not fall is no tail**: over how many seconds of playing its
/// loudest is asked to come below this much of what it was over the ones
/// before, or the effect makes it of nothing, and the track's own makes it too.
const TAIL_FALLS: f64 = 5.0;
const TAIL_FALLEN: f32 = 0.9;

/// A tail as its meter tells it, in the engine's clock.
#[derive(Debug)]
struct Heard {
    /// How many stretches of [`TAIL_FALLS`] it has been played for.
    stretches: u32,
    /// When it was last over [`TAIL_SILENT`].
    last: u64,
    /// When the stretch in progress began, its loudest so
    /// far and the loudest of the one before.
    since: u64,
    loudest: f32,
    before: f32,
}

impl Heard {
    fn new(clock: u64) -> Heard {
        Heard {
            stretches: 0,
            last: clock,
            since: clock,
            loudest: 0.0,
            before: f32::INFINITY,
        }
    }
}

/// **One multitrack member's playback**, and what its tracks' readers were
/// last handed.
#[derive(Debug)]
pub(super) struct Tracks {
    pub(super) playback: MultitrackPlayback<Box<dyn Medium + Send>>,
    /// The recording under way.
    pub(super) recording: Option<super::multitrack_recording::Recording>,
    /// What waits for it to land.
    pub(super) after: Option<After>,
    pub(super) rate: f64,
    /// Each track's regions as last handed to the engine, the versions of the
    /// files they read ([`versions_of`]), and the buffers its readers play.
    taken: HashMap<NodeId, (Vec<PlacedRegion>, u64, PlannedFeed)>,
    revision: u64,
    /// The tables of the regions' gains those were read with.
    read_tables: clausters_document::multitrack::tables::Tables,
    /// **Whether the engine plays all of it**, so an edit may make again only
    /// what it reaches.
    sounded: bool,
    /// The engine's clock when the effects taken out of its chains were told to
    /// fade out, until they are let go of ([`Editing::let_effects_go`]).
    leave_at: Option<u64>,
    /// **The tails of its tracks made again that are heard yet**.
    tails: BTreeMap<u64, Heard>,
    /// **What ran out as it was last made**, in words, while something of it
    /// is not heard for that, and whether the window was told.
    short: Option<String>,
    short_told: bool,
    /// **A save this turn handed to storage**: the turn's end is that
    /// storage's, when it lands, not the turn's own.
    storing: bool,
    /// **The node each effect was last seen sounding as, and the state the
    /// document held for it**: a plugin's state is given back to a node the
    /// first time it is seen, and after that only when a hand gave it one
    /// (`restore_plugin_states`).
    plugin_nodes: HashMap<(clausters_document::multitrack::ChainOwner, u64), (i32, Option<Value>)>,
    /// **The states a hand gave plugins, and the ones they had before**: a
    /// preset loaded, settings pasted. An undo of any other edit states the
    /// state the document held then, which is older than the node's and is
    /// not given to it.
    states_given: Vec<Value>,
    /// **The players of what comes in that have their plugin's state**, by
    /// track and node (`Editing::hear`).
    pub(super) players: Vec<(u64, i32)>,
    /// **How many inputs come into each track that holds nothing**, heard or
    /// armed: it plays as wide as they are, which is how wide the take they
    /// leave makes it ([`Editing::hear`]).
    pub(super) entering: BTreeMap<NodeId, usize>,
    /// The engine's clock when the window was last told of what grows in it.
    pub(super) grown_at: u64,
}

/// **`multitrack` with each track that holds nothing as wide as what comes
/// into it** (`entering`), where that is not how wide it says it is.
fn as_wide_as_enters<'a>(
    multitrack: &'a clausters_document::multitrack::Multitrack,
    entering: &BTreeMap<NodeId, usize>,
) -> std::borrow::Cow<'a, clausters_document::multitrack::Multitrack> {
    let mut out = std::borrow::Cow::Borrowed(multitrack);
    for (at, track) in multitrack.tracks.iter().enumerate() {
        if let Some(&width) = entering.get(&track.id)
            && width != track.channels
        {
            out.to_mut().tracks[at].channels = width;
        }
    }
    out
}

impl Tracks {
    /// **The effect node `node` is**, by its chain and its id there, while
    /// this multitrack sounds it.
    pub(super) fn effect_at(
        &self,
        node: i32,
    ) -> Option<(clausters_document::multitrack::ChainOwner, u64)> {
        self.playback.effect_at(node)
    }

    /// The transport it plays on, once it has one.
    pub(super) fn transport(&self) -> Option<i32> {
        self.playback.transport()
    }

    /// **What a pass is read off**, in the playback's samples: a selection
    /// `range` and a position `cursor`, in seconds.
    pub(super) fn view(&self, range: Option<(f64, f64)>, cursor: f64) -> View {
        View {
            selection: range.map(|(from, to)| (self.frame(from), self.frame(to.max(from)))),
            cursor: self.frame(cursor),
        }
    }

    /// A second of the multitrack as the playback's sample.
    pub(super) fn frame(&self, secs: f64) -> u64 {
        self.playback.secs_to_samples(secs) as u64
    }

    /// Whether a pass that is not looped stops where the contents end.
    pub(super) fn stops_at_end(&self) -> bool {
        self.playback.end() == clausters_editing::playback::End::Contents
    }

    pub(super) fn new(editing: &mut Editing) -> Option<Tracks> {
        let end = editing.starts_ending(crate::preferences::MULTITRACK);
        let engine = editing.engine.as_mut()?;
        let mut playback = MultitrackPlayback::in_medium(engine.medium());
        playback.set_end(end);
        // **a master wider than the device is folded down to it**
        playback.set_outputs(engine.outputs());
        playback.fade_effects();
        Some(Tracks {
            rate: engine.rate(),
            playback,
            recording: None,
            after: None,
            taken: HashMap::new(),
            revision: 0,
            read_tables: Default::default(),
            sounded: false,
            leave_at: None,
            tails: BTreeMap::new(),
            entering: BTreeMap::new(),
            short: None,
            short_told: true,
            storing: false,
            plugin_nodes: HashMap::new(),
            states_given: Vec::new(),
            players: Vec::new(),
            grown_at: 0,
        })
    }
}

#[cfg(test)]
impl Tracks {
    /// How many tables its last plan and its last reading made.
    pub(super) fn tables_made(&self) -> usize {
        self.playback.tables().made()
    }
}

/// **Whether `event` is a verb that reads what the takes hold**: a level or a
/// cut found in the samples, and a render of them.
fn reads_samples(event: &Event) -> bool {
    event
        .args
        .get(3)
        .and_then(Value::as_str)
        .is_some_and(|tag| {
            crate::multitrack::editor::MEASURING_VERBS.contains(&tag)
                || crate::multitrack::editor::RENDER_VERBS.contains(&tag)
        })
}

/// **Which versions of their files `regions` read**, as one number: another
/// where any of them is another file now.
fn versions_of(regions: &[PlacedRegion], sources: &BTreeMap<SourceId, PlacedSource>) -> u64 {
    use std::hash::{Hash, Hasher};
    let read: BTreeSet<SourceId> = regions.iter().map(|region| region.source).collect();
    let mut hash = std::hash::DefaultHasher::new();
    for source in read.iter().filter_map(|id| sources.get(id)) {
        match source {
            PlacedSource::File(file) => file.version.hash(&mut hash),
            PlacedSource::Parts(list) => {
                (list.files.values()).for_each(|file| file.version.hash(&mut hash));
            }
        }
    }
    hash.finish()
}

pub(super) fn effect(kind: &str, fields: Value) -> Value {
    let mut value = json!({"kind": kind});
    if let (Some(map), Value::Object(more)) = (value.as_object_mut(), fields) {
        map.extend(more);
    }
    value
}

fn refused(kind: &str, message: impl Into<String>) -> Ran {
    Ran {
        end: Some(Err(Raised {
            kind: kind.into(),
            message: message.into(),
        })),
        ..Ran::default()
    }
}

/// **Where the window reads each track's level**, and the master's last.
pub(super) fn meters_of(tracks: &Tracks) -> Vec<crate::multitrack::Meter> {
    let master = tracks.playback.master_meter().into_iter();
    let master = master.map(|(bus, channels)| (crate::multitrack::MASTER_METER, bus, channels));
    (tracks.playback.meters().into_iter().chain(master))
        .map(|(track, bus, channels)| crate::multitrack::Meter {
            track,
            bus,
            channels,
        })
        .collect()
}

impl Editing {
    /// Start an action in this member's editing order. Multitrack storage and
    /// measurements may wait on their identified operation; edits and
    /// transport use the application's engine and ids.
    pub(crate) fn multitrack_act(
        &mut self,
        member: MemberId,
        action: &Value,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
    ) -> Ran {
        let action = match Action::read(action) {
            Ok(action) => action,
            Err(reason) => return refused("value", reason),
        };
        self.multitrack_act_ready(member, &action, caller, ids)
    }

    fn multitrack_act_ready(
        &mut self,
        member: MemberId,
        action: &Action,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
    ) -> Ran {
        // with no multitrack, what answers is the window's: its File verbs and
        // the forms they put up
        if matches!(self.member(member), Some(Member::Multitrack(editor))
            if !editor.has_document() && !action.allows_empty()
                && !matches!(&action.kind, ActionKind::Event(event) if editor.holds_form(event)))
        {
            return refused("value", "no file is open");
        }
        self.select_member(member);
        let mut tracks = match self.tracks.remove(&member) {
            Some(tracks) => tracks,
            None => match Tracks::new(self) {
                Some(tracks) => tracks,
                None => return refused("runtime", "the multitrack has no engine"),
            },
        };
        let composed = self.panels_of(member);
        let mut ran = self.multitrack_run(member, &mut tracks, action, caller, ids);
        self.tell_take(member, &tracks);
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            editor.disarm_refused();
        }
        if self.hear(member, &mut tracks, ids) {
            ran.effects.push(effect("resync", json!({})));
        }
        self.tracks.insert(member, tracks);
        self.compose_moved(member, &composed, &mut ran);
        ran
    }

    /// What the panels of `member`'s window are composed of
    /// ([`MultitrackEditor::panels_layout`](crate::multitrack::editor::MultitrackEditor::panels_layout)).
    pub(super) fn panels_of(&self, member: MemberId) -> Option<String> {
        match self.member(member) {
            Some(Member::Multitrack(editor)) => editor.panels_layout(),
            _ => None,
        }
    }

    /// **A panel whose rows moved from `composed` is composed again**, whatever
    /// moved them (a hand, a script's edit, an undo, a render landed): a strip,
    /// a send, a group, a section or the notice over a chain is a widget no
    /// correction adds.
    pub(super) fn compose_moved(&self, member: MemberId, composed: &Option<String>, ran: &mut Ran) {
        if self.panels_of(member) != *composed
            && !ran.effects.iter().any(|e| e["kind"] == "publish")
        {
            ran.effects.push(effect("publish", json!({})));
        }
    }

    /// **A multitrack opened over member `member`**: read from `path` through
    /// the file layer, its multitrack put in the editor, its takes' headers
    /// read through `caller`, its joins known, and the peaks it has not got
    /// measured by a render handed back. A source that is not there is
    /// said, and its boxes are silent.
    fn open_document(
        &mut self,
        member: MemberId,
        path: &str,
        caller: &mut dyn Caller,
        ran: &mut Ran,
    ) -> Result<Value, String> {
        let bytes =
            clausters_core::platform::files::read(path).map_err(|e| format!("{path}: {e}"))?;
        let doc: crate::multitrack::file::MultitrackFile =
            crate::multitrack::file::MultitrackFile::read_slice(&bytes)
                .map_err(|e| format!("{path}: not a multitrack: {e}"))?;
        let snapshot = crate::multitrack::operations::Snapshot {
            doc,
            path: Some(path.to_string()),
            saved: None,
            read: Default::default(),
        };
        let opened = self.open_document_snapshot(member, snapshot, caller, ran)?;
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            editor.file_mut().disk = Some(crate::on_disk::OnDisk::whole(path, &bytes));
        }
        Ok(opened)
    }

    fn open_document_snapshot(
        &mut self,
        member: MemberId,
        snapshot: crate::multitrack::operations::Snapshot,
        caller: &mut dyn Caller,
        ran: &mut Ran,
    ) -> Result<Value, String> {
        use crate::multitrack::sources;
        let crate::multitrack::operations::Snapshot {
            doc,
            path,
            saved: checkpoint,
            read,
        } = snapshot;
        let place = match (&path, self.member(member)) {
            (Some(path), _) => sources::Place::of(path),
            (None, Some(Member::Multitrack(editor))) => {
                sources::Place::untitled(editor.project()).unwrap_or_default()
            }
            (None, _) => sources::Place::default(),
        };
        let scores = self.scores.0.clone();
        let mut resolved = sources::resolve(
            &doc,
            &place,
            &mut |file| caller.header(file),
            scores.as_ref(),
        );
        // a sequence held inside the snapshot was read from its file before
        for (id, was) in read {
            if resolved.sequences.contains_key(&id) {
                resolved.read.insert(id, was);
            }
        }
        if !resolved.measure.is_empty() {
            let _ =
                clausters_core::platform::files::create_dir_all(place.folder_of(sources::PEAKS));
        }
        // what did not open is said: a box of it is there and is silent
        let gone = (resolved.unresolved.iter())
            .filter_map(|(id, _)| match &doc.sources.get(id)?.location {
                clausters_document::file::Location::File { path } => Some(path.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(", ");
        let unresolved: Vec<Value> = resolved
            .unresolved
            .iter()
            .map(|(id, why)| json!({"source": id.0, "reason": why}))
            .collect();
        let measured = std::mem::take(&mut resolved.measure);
        let unread = std::mem::take(&mut resolved.unread);
        self.change_document(
            member,
            crate::multitrack::operations::Command::Open(Box::new(
                crate::multitrack::operations::Opened {
                    doc: doc.clone(),
                    resolved,
                },
            )),
            ran,
        )?;
        if !gone.is_empty() {
            let line = format!("did not open: {gone}");
            ran.effects.push(effect("say", json!({"reason": line})));
        } else if !unread.is_empty() {
            let line = unread.join("; ");
            ran.effects
                .push(effect("say", json!({"reason": line, "news": true})));
        }
        if !measured.is_empty() {
            self.measure_multitrack(member, measured, ran)?;
        }
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            editor.file_mut().opened(&doc);
            editor.file_mut().doc = Some(doc);
            editor.file_mut().disk = path.as_deref().map(crate::on_disk::OnDisk::found);
            editor.file_mut().path = path;
            editor.set_checkpoint(Some(
                checkpoint.unwrap_or_else(|| editor.document_snapshot()),
            ));
        }
        Ok(json!({"unresolved": unresolved}))
    }

    /// **The window's multitrack changed** (`command` a new multitrack, an open
    /// or none at all): one transition through the multitrack's runtime. The
    /// multitrack it let go of is said (`released`), for the host to hand its
    /// holder what the window left it as.
    fn change_document(
        &mut self,
        member: MemberId,
        command: crate::multitrack::operations::Command,
        ran: &mut Ran,
    ) -> Result<(), String> {
        let seat = self
            .seats
            .get_mut(member as usize)
            .ok_or("the member is absent")?;
        let Member::Multitrack(editor) = &mut seat.member else {
            return Err("the member is not a multitrack".into());
        };
        let request = crate::multitrack::operations::Request {
            target: crate::application::operations::Target {
                member,
                object: editor.document_binding(),
                server: seat.server,
            },
            command,
        };
        let ticket =
            self.multitrack_runtime
                .prepare(editor.as_ref(), &mut self.services, request)?;
        let finished = self
            .multitrack_runtime
            .operations
            .finish_ready(ticket)
            .expect("a binding transition has no pending I/O");
        let settled = self.multitrack_runtime.settle_turn(
            editor.as_mut(),
            &mut self.services,
            finished,
            &mut self.version,
        );
        if settled.protocol.committed != Some(true) {
            return Err("the multitrack changed before confirmation".into());
        }
        if let Some(released) = settled.outcome.and_then(|outcome| outcome.released) {
            ran.effects.push(effect(
                "released",
                json!({"snapshot": serde_json::to_value(released.snapshot).unwrap_or(Value::Null)}),
            ));
        }
        self.version += 1;
        editor.binding_changed(self.version);
        self.select_member(member);
        Ok(())
    }

    /// **The window's multitrack changed** (File > New, Open, Close file, or
    /// the door's verbs): a new untitled multitrack, the one at a path, or
    /// none, the window drawn again over it and its tracks sounded. A
    /// multitrack another window holds is not opened twice: it is refused,
    /// with where it is open, and this window stays as it is.
    pub(super) fn change_file(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        change: FileChange,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> Result<Value, String> {
        use crate::multitrack::operations::Command;
        let answer = match &change {
            FileChange::New => self
                .change_document(member, Command::New, ran)
                .map(|()| Value::Null)?,
            FileChange::Close => self
                .change_document(member, Command::Unbind, ran)
                .map(|()| Value::Null)?,
            FileChange::Open(path) => {
                let here = match self.member(member) {
                    Some(Member::Multitrack(editor)) => editor.window_id(),
                    _ => None,
                };
                self.no_other_holds(path, None, here)?;
                self.open_document(member, path, caller, ran)?
            }
        };
        self.stop_multitrack(member, tracks, ids);
        // the position cursor goes to the start, and the play cursor with it
        tracks.playback.cue(0);
        if change != FileChange::Close {
            self.sound(member, tracks, Reach::ALL, ids);
        }
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            if let FileChange::Open(_) = change {
                editor.set_checkpoint(Some(editor.document_snapshot()));
            }
            // a window opened read-only was so over the multitrack it opened:
            // the one in its place saves
            editor.set_saves(true);
        }
        ran.effects.push(effect("publish", json!({})));
        ran.effects.push(effect("resync", json!({})));
        // a gesture made against the multitrack it let go of is refused, and one
        // made after is not; and the window lets go of what was its
        let version = self.version;
        let told = match self.member_mut(member) {
            Some(Member::Multitrack(editor)) => editor.let_go_presentation(version),
            _ => self.at_version(),
        };
        ran.effects.push(effect("echo", json!({"answer": told})));
        Ok(answer)
    }

    /// **The multitrack saved, once the work under way on it has ended**: a
    /// recording that is landing and a file that is arriving are part of what
    /// is saved, and the peaks of one that arrived are the file's to name.
    fn save_or_wait(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        save: super::multitrack_operations::SaveTo,
        ran: &mut Ran,
    ) -> Result<Value, String> {
        let recording = tracks.recording.is_some();
        let answer = if !recording && !self.held_by_work(member) {
            self.save_document(member, tracks, save, ran)?
        } else if tracks.after.is_some() {
            return Err("a save already waits for the work under way to end".into());
        } else {
            if !recording {
                let told = "the multitrack is saved once the work under way ends";
                super::multitrack_recording::tell(ran, told.into());
            }
            tracks.after = Some(After::Save(save));
            Value::Null
        };
        tracks.storing = true;
        Ok(answer)
    }

    /// **The multitrack written** at `path`, or where it was opened from: the
    /// multitrack as it now is, its takes and its joins in the table, every
    /// file inside the multitrack's folder named relative to it. A multitrack
    /// opened over no multitrack asks for a path.
    pub(super) fn save_document(
        &mut self,
        member: MemberId,
        tracks: &Tracks,
        save: super::multitrack_operations::SaveTo,
        ran: &mut Ran,
    ) -> Result<Value, String> {
        // **what each plugin is in now is what the file keeps of it**
        self.capture_plugin_states(member, tracks);
        let Some(super::Seat {
            member: Member::Multitrack(editor),
            ..
        }) = self.seats.get(member as usize)
        else {
            return Err("the member is not a multitrack".into());
        };
        let path = match (
            save.path.as_deref(),
            &editor.file().save_to,
            editor.file().path.as_ref(),
        ) {
            (Some(path), _, _) => path.to_string(),
            (None, Some(Some(path)), _) => path.clone(),
            (None, Some(None), _) => {
                return Err(
                    "this multitrack is read-only: it was opened with nowhere to save".into(),
                );
            }
            (None, None, Some(path)) => path.clone(),
            (None, None, None) => return Err("the multitrack has no file yet: save it as".into()),
        };
        self.no_other_holds(&path, editor.file().path.as_deref(), editor.window_id())?;
        if !save.asked
            && save.path.is_none()
            && let Some(why) = editor.stake()
        {
            return Err(crate::on_disk::refused(&why));
        }
        let doc = editor.document_snapshot();
        let target = crate::application::operations::Target {
            member,
            object: editor.document_binding(),
            server: self.seats[member as usize].server,
        };
        let saved = crate::multitrack::operations::Saved {
            doc,
            path: path.clone(),
            then: save.then,
            save_as: save.save_as,
            sequences: Vec::new(),
        };
        let ticket = self.multitrack_runtime.prepare(
            editor.as_ref(),
            &mut self.services,
            crate::multitrack::operations::Request {
                target,
                command: crate::multitrack::operations::Command::Save(Box::new(saved)),
            },
        )?;
        let dispatch = self.multitrack_runtime.next(ticket);
        let crate::application::runtime::Dispatch::Response(protocol) = dispatch else {
            unreachable!("a multitrack save waits on its storage batch");
        };
        self.wait_multitrack_operation(protocol.batch.expect("a storage batch"), ran);
        Ok(json!({"destination": path}))
    }

    /// **What a stop leaves of the hand's passes**, at where the transport is:
    /// written, and the switches a hand latched given back to their curves.
    /// Whoever stops it, a hand or a script, before it stops.
    fn passes_ended(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) {
        let at = self.multitrack_position(tracks);
        let (written, released) = match self.member_mut(member) {
            Some(Member::Multitrack(editor)) => editor.end_passes(at),
            _ => (Vec::new(), Vec::new()),
        };
        // **the switches a hand latched go back to their curves**
        let curves: Vec<u64> = match self.member(member) {
            Some(Member::Multitrack(editor)) => released
                .iter()
                .filter_map(|p| editor.multitrack().curve_of(p).map(|c| c.id.0))
                .collect(),
            _ => Vec::new(),
        };
        for curve in curves {
            tracks.playback.hold(curve, None);
        }
        self.write_automation(member, tracks, &written, ids, ran);
    }

    fn multitrack_run(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        action: &Action,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
    ) -> Ran {
        let mut ran = Ran::default();
        if let Some(save_to) = &action.save_to
            && let Some(Member::Multitrack(editor)) = self.member_mut(member)
        {
            editor.file_mut().save_to = Some(save_to.clone());
        }
        // **The window's transport, taken as it opens** and kept until it
        // closes, whatever file it holds: what its play cursor reads.
        if matches!(action.kind, ActionKind::Open { .. })
            && let Err(error) = tracks.playback.alloc_transport(ids)
        {
            return refused("runtime", error.to_string());
        }
        if matches!(
            action.kind,
            ActionKind::Play { .. }
                | ActionKind::Pause
                | ActionKind::Stop { .. }
                | ActionKind::Locate { .. }
                | ActionKind::Save { .. }
        ) {
            self.recording_ended(member, tracks, ids, &mut ran);
        }
        if matches!(
            action.kind,
            ActionKind::Play { .. } | ActionKind::Pause | ActionKind::Stop { .. }
        ) {
            self.passes_ended(member, tracks, ids, &mut ran);
        }
        // what reads the samples reads the files as they are
        if matches!(
            action.kind,
            ActionKind::Play { .. } | ActionKind::Analyze { .. } | ActionKind::Render(_)
        ) || matches!(&action.kind, ActionKind::Event(event) if reads_samples(event))
        {
            self.read_changed_takes(member, tracks, caller, ids, &mut ran);
        }
        let result = match &action.kind {
            ActionKind::NewFile => {
                self.change_file(member, tracks, FileChange::New, caller, ids, &mut ran)
            }
            ActionKind::CloseFile => {
                self.change_file(member, tracks, FileChange::Close, caller, ids, &mut ran)
            }
            ActionKind::Open {
                snapshot: Some(snapshot),
                ..
            } => {
                let opened =
                    self.open_document_snapshot(member, (**snapshot).clone(), caller, &mut ran);
                if opened.is_ok() {
                    self.stop_multitrack(member, tracks, ids);
                    self.sound(member, tracks, Reach::ALL, ids);
                }
                opened
            }
            ActionKind::Open {
                path: Some(path), ..
            } => self
                .change_file(
                    member,
                    tracks,
                    FileChange::Open(path.clone()),
                    caller,
                    ids,
                    &mut ran,
                )
                .map(|mut answer| {
                    answer["transport"] = json!(tracks.playback.transport());
                    answer
                }),
            ActionKind::Save { path } => {
                let save = super::multitrack_operations::SaveTo {
                    path: path.clone(),
                    then: None,
                    save_as: path.is_some(),
                    asked: false,
                };
                self.save_or_wait(member, tracks, save, &mut ran)
            }
            // **a window opened over nothing holds a new multitrack**, made as
            // File > New makes one
            ActionKind::Open {
                path: None,
                snapshot: None,
            } if matches!(self.member(member), Some(Member::Multitrack(editor))
                    if !editor.has_document()) =>
            {
                self.change_file(member, tracks, FileChange::New, caller, ids, &mut ran)
                    .map(|_| json!({"transport": tracks.playback.transport()}))
            }
            ActionKind::Open {
                path: None,
                snapshot: None,
            }
            | ActionKind::Sound => {
                self.sound(member, tracks, Reach::ALL, ids);
                if matches!(action.kind, ActionKind::Open { .. })
                    && let Some(Member::Multitrack(editor)) = self.member_mut(member)
                {
                    editor.set_checkpoint(Some(editor.document_snapshot()));
                }
                Ok(json!({"transport": tracks.playback.transport()}))
            }
            ActionKind::Event(event) => {
                Ok(self.multitrack_event(member, tracks, event, caller, ids, &mut ran))
            }
            ActionKind::Place(placing) => {
                self.place_sources(member, tracks, placing, ids, &mut ran)
            }
            ActionKind::Analyze { source } => {
                match self.analyze_source(member, clausters_document::SourceId(*source), &mut ran) {
                    // the run ends when the measure lands
                    Ok(()) => {
                        tracks.storing = true;
                        Ok(json!({}))
                    }
                    Err(why) => Err(why),
                }
            }
            ActionKind::Render(asked) => {
                match self.start_render(member, tracks, asked, caller, ids, &mut ran) {
                    // a render that writes files ends when they land
                    Ok(answer) if answer["waits"] == json!(true) => {
                        tracks.storing = true;
                        Ok(answer)
                    }
                    other => other,
                }
            }
            ActionKind::Import(request) => {
                match self.start_import(member, tracks, request, caller, ids, &mut ran) {
                    // an import that makes files ends when they land
                    Ok(answer) if answer["waits"] == json!(true) => {
                        tracks.storing = true;
                        Ok(answer)
                    }
                    other => other,
                }
            }
            ActionKind::Verb { call } => {
                let version = self.version;
                let answer = match self.member_mut(member) {
                    Some(Member::Multitrack(editor)) => call.execute(editor, version),
                    _ => return refused("value", "the member is not a multitrack"),
                };
                let moved = self.sound(member, tracks, call.reach(), ids);
                // what the window shows changed with it, or the buses its
                // meters and curves are read from: drawn again
                if call.resyncs() || moved {
                    ran.effects.push(effect("resync", json!({})));
                }
                Ok(answer)
            }
            // **A script's play**: over its range, or -- with none -- a
            // paused pass goes on, and otherwise one starts at the position
            // cursor, as the space bar's does
            ActionKind::Play { range, looping } => {
                let range = range.map(|[from, to]| (from, to));
                if range.is_none() && tracks.playback.paused() {
                    tracks.playback.resume();
                } else {
                    let (_, cursor) = self.multitrack_view(member);
                    let view = tracks.view(range, cursor);
                    self.start_pass(member, tracks, *looping, view, ids);
                }
                Ok(Value::Null)
            }
            ActionKind::Pause => {
                tracks.playback.pause();
                Ok(Value::Null)
            }
            // a script's stop goes back to `mark`, which is the position
            // cursor from then on: a play with no range starts there
            ActionKind::Stop { mark } => {
                let mark = *mark;
                if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
                    let moved = editor.cursor() != mark.max(0.0);
                    editor.set_cursor(mark);
                    if moved {
                        ran.effects
                            .push(effect("placed", json!({ "at": mark.max(0.0) })));
                    }
                }
                let back = tracks.frame(mark);
                tracks.playback.stop(back);
                Ok(Value::Null)
            }
            // **A script's locate places the position cursor**, where a play
            // with no range starts: the head goes there while it rolls, and a
            // stopped transport stands on it
            ActionKind::Locate { at } => {
                let at = *at;
                if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
                    editor.set_cursor(at);
                    ran.effects
                        .push(effect("placed", json!({ "at": at.max(0.0) })));
                }
                let frame = tracks.frame(at);
                if tracks.playback.rolling() {
                    tracks.playback.locate(frame);
                } else {
                    tracks.playback.cue(frame);
                }
                Ok(Value::Null)
            }
            ActionKind::Playing => Ok(json!(self.multitrack_rolling(tracks))),
            ActionKind::Handle(handle) => {
                self.multitrack_handle(member, tracks, handle, ids, &mut ran)
            }
            ActionKind::Undo | ActionKind::Redo | ActionKind::GoToState { .. } => {
                use clausters_document::history::Direction;
                let direction = match action.kind {
                    ActionKind::GoToState { state } => Direction::To(state),
                    ActionKind::Redo => Direction::Redo,
                    _ => Direction::Undo,
                };
                let before = self.version;
                let stepped = self.walk_history(direction);
                self.multitrack_walked(member, tracks, stepped, before, caller, ids, &mut ran);
                Ok(json!(self.version != before))
            }
            ActionKind::Close | ActionKind::Closed => {
                self.close_tracks(member, tracks, ids);
                ran.effects.push(self.closing(
                    member,
                    if matches!(action.kind, ActionKind::Closed) {
                        "closedWindow"
                    } else {
                        "closeWindow"
                    },
                ));
                Ok(json!(false))
            }
        };
        // **where the multitrack it opened saves**, when the opener said: the
        // multitrack the window held before was another's
        if result.is_ok()
            && matches!(action.kind, ActionKind::Open { .. } | ActionKind::NewFile)
            && let Some(save_to) = &action.save_to
            && let Some(Member::Multitrack(editor)) = self.member_mut(member)
        {
            editor.file_mut().save_to = Some(save_to.clone());
            editor.set_saves(save_to.is_some());
        }
        if std::mem::take(&mut tracks.storing) {
            // a save ends when its storage lands
            return ran;
        }
        ran.end = Some(result.map_err(|message: String| Raised {
            kind: "value".into(),
            message,
        }));
        ran
    }

    /// **A script's call on the multitrack this member holds**, while its
    /// window has it: `call` is one verb of the multitrack's handle
    /// (`clausters_document::multitrack::handle`), answered as the handle
    /// answers it. An `apply` is an edit of the window's: recorded in the
    /// history under `label` -- or, with `record: false`, applied and left
    /// for a `record` call that makes a script's block one entry, its
    /// `legs` (`{"forward", "backward"}`) in order -- sounded, and the
    /// window drawn again.
    fn multitrack_handle(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        action: &Handle,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> Result<Value, String> {
        use crate::turn::{Leg, Record};
        use clausters_document::multitrack::{
            edit::{MultitrackIntent, payload},
            handle,
        };

        let leg = |editor: &crate::multitrack::editor::MultitrackEditor,
                   forward: &MultitrackIntent,
                   backward: &MultitrackIntent| Leg {
            holds_forward: editor.joins_in_intent(forward),
            holds_backward: editor.joins_in_intent(backward),
            key: String::new(),
            forward: json!({ "edit": payload(forward).0 }),
            backward: payload(backward).0,
        };

        let call = &action.call;
        let label = action.label.clone();
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return Err("the member is not a multitrack".into());
        };
        if matches!(
            call,
            HandleCall::Record(_) | HandleCall::Request(handle::Request::Apply { .. })
        ) {
            self.multitrack_runtime
                .operations
                .check_write(crate::application::operations::Target {
                    member,
                    object: editor.document_binding(),
                    server: self.seats[member as usize].server,
                })
                .map_err(str::to_string)?;
        }
        if let HandleCall::Record(recorded) = call {
            let legs: Vec<Leg> = recorded
                .iter()
                .map(|recorded| leg(editor, &recorded.forward, &recorded.backward))
                .collect();
            let taken = !legs.is_empty() && self.record(member, &Record { label, legs }, false);
            ran.effects.push(self.told_version());
            return Ok(json!(taken));
        }
        let HandleCall::Request(request) = call else {
            unreachable!()
        };
        let handle::Request::Apply { intent, inverse } = request else {
            let shared = editor.shared();
            let mut multitrack = shared.lock().unwrap_or_else(|e| e.into_inner());
            let answer = if action.whole {
                clausters_document::value::wholly(|| request.execute(&mut multitrack))
            } else {
                request.execute(&mut multitrack)
            };
            return if let Some(error) = answer["error"].as_str() {
                Err(error.to_string())
            } else {
                Ok(answer)
            };
        };
        let Some(Member::Multitrack(editor)) = self.member_mut(member) else {
            unreachable!("read above");
        };
        let (applied, reach, corrections) = editor.apply_by_script(intent, *inverse);
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            unreachable!("read above");
        };
        let (answer, entry) = {
            let entry = applied
                .current
                .as_ref()
                .filter(|_| action.record)
                .map(|current| Record {
                    label,
                    legs: vec![leg(editor, intent, current)],
                });
            let answer = serde_json::to_value(&applied).unwrap_or(Value::Null);
            if !applied.applied {
                return Ok(answer);
            }
            (answer, entry)
        };
        let taken = entry.is_some_and(|record| self.record(member, &record, false));
        if !taken {
            self.moved();
        }
        let buses_moved = self.sound(member, tracks, reach, ids);
        // the window is told what moved, or drawn again where that is all or
        // where what its meters and curves are read from moved
        if reach.picture || buses_moved {
            ran.effects.push(effect("resync", json!({})));
        } else if !corrections.is_empty() {
            let told = clausters_editing::conversation::answer(0, self.version, None, corrections);
            ran.effects.push(effect("echo", json!({ "answer": told })));
        }
        ran.effects.push(self.told_version());
        Ok(answer)
    }

    /// **The window told the version it draws now**, after what moved it came
    /// by no gesture of its own: a script's edit, or a change of multitrack. What
    /// it draws is already that, so the next gesture is made against it and is
    /// not refused as overtaken.
    pub(super) fn told_version(&self) -> Value {
        effect("echo", json!({"answer": self.at_version()}))
    }

    /// **The window's closing effect** (`closeWindow` or `closedWindow`),
    /// carrying the multitrack as the window leaves it: what a script that
    /// held it goes on holding.
    pub(super) fn closing(&self, member: MemberId, kind: &str) -> Value {
        let multitrack = match self.member(member) {
            Some(Member::Multitrack(editor)) => {
                serde_json::to_value(&*editor.multitrack()).unwrap_or(Value::Null)
            }
            _ => Value::Null,
        };
        let snapshot = match self.member(member) {
            Some(Member::Multitrack(editor)) => editor.closing_snapshot(),
            _ => Value::Null,
        };
        effect(
            kind,
            json!({ "multitrack": multitrack, "snapshot": snapshot }),
        )
    }

    /// **What a pass of member `member` is read off**: its window's time
    /// range and position cursor, in seconds.
    pub(super) fn multitrack_view(&self, member: MemberId) -> (Option<(f64, f64)>, f64) {
        match self.member(member) {
            Some(Member::Multitrack(editor)) => (editor.range(), editor.cursor()),
            _ => (None, 0.0),
        }
    }

    /// **Whether member `member`'s multitrack rolls**, as the engine says
    /// now, without telling its playback.
    pub(super) fn multitrack_rolls(&self, member: MemberId) -> bool {
        match (self.engine.as_ref(), self.tracks.get(&member)) {
            (Some(engine), Some(tracks)) => tracks.playback.under_way(&|t| engine.rolling(t)),
            _ => false,
        }
    }

    /// **The multitracks whose playback believes its transport rolls while
    /// the engine has stopped it**: a pass that ended where the contents do
    /// ([`Editing::stopped`]).
    pub(super) fn tracks_stopped(&self) -> Vec<MemberId> {
        let Some(engine) = self.engine.as_ref() else {
            return Vec::new();
        };
        self.tracks
            .iter()
            .filter(|(_, tracks)| {
                tracks.playback.rolling()
                    && !tracks
                        .playback
                        .transport()
                        .is_some_and(|t| engine.rolling(t))
            })
            .map(|(member, _)| *member)
            .collect()
    }

    /// **Whether member `member`'s metronome is on**: its playback's, a
    /// multitrack's or a roll's.
    pub(super) fn metronome_on(&self, member: MemberId) -> bool {
        let tracks = self.tracks.get(&member).map(|t| t.playback.metronome());
        let roll = self.rolls.get(&member).map(|r| r.playback.metronome());
        tracks.or(roll).is_some_and(|m| m.on())
    }

    /// **The clicks of the metronomes that roll laid further**, where a pass
    /// got near the end of them: an open one rolls on past the contents for as
    /// long as it is left to.
    pub fn metronomes(&mut self, ids: &mut IdSpaces) {
        let Some(engine) = self.engine.as_ref() else {
            return;
        };
        let at = |transport: Option<i32>, rate: f64| {
            let transport = transport.filter(|t| engine.rolling(*t))?;
            Some(engine.position(transport)? as f64 / rate)
        };
        for tracks in self.tracks.values_mut() {
            let here = at(tracks.playback.transport(), tracks.rate);
            if let Some(here) = here.filter(|at| tracks.playback.metronome().runs_short(*at)) {
                let _ = tracks.playback.clicks(here, ids);
            }
        }
        let short: Vec<(MemberId, f64)> = self
            .rolls
            .iter()
            .filter_map(|(member, roll)| {
                let here = at(roll.playback.transport(), roll.rate)?;
                let short = roll.playback.metronome().runs_short(here);
                short.then_some((*member, here))
            })
            .collect();
        for (member, here) in short {
            let Some(mut roll) = self.rolls.remove(&member) else {
                continue;
            };
            let rate = roll.rate;
            self.roll_with(member, |sequence| {
                let _ = roll.playback.clicks(sequence, here, rate, ids);
            });
            self.rolls.insert(member, roll);
        }
    }

    /// Whether the multitrack's transport rolls, as the engine says now.
    /// **Where a rolling transport is**, in seconds of the multitrack;
    /// `None` while it is stopped or on an engine that cannot tell.
    pub(super) fn multitrack_position(&self, tracks: &mut Tracks) -> Option<f64> {
        if !self.multitrack_rolling(tracks) {
            return None;
        }
        let transport = tracks.playback.transport()?;
        let samples = self.engine.as_ref()?.position(transport)?;
        Some(tracks.playback.samples_to_secs(samples as i64))
    }

    /// **The hand's passes written**, as one entry of the history, and
    /// heard.
    fn write_automation(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        intents: &[clausters_document::multitrack::edit::MultitrackIntent],
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) {
        if intents.is_empty() {
            return;
        }
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return;
        };
        let shared = editor.shared();
        let (record, reach) = {
            let mut multitrack = shared.lock().unwrap_or_else(|e| e.into_inner());
            let reach = intents
                .iter()
                .map(|intent| Reach::of(intent, &multitrack))
                .fold(Reach::NONE, Reach::with);
            let record =
                super::multitrack_imports::recorded(&mut multitrack, intents, "write automation");
            (record, reach)
        };
        match record {
            Ok(Some(record)) => {
                self.record(member, &record, false);
            }
            Ok(None) => return,
            Err(why) => {
                // said in the window, where the hand that wrote it is
                let reason = format!("the automation written was refused: {why}");
                ran.effects.push(effect("say", json!({ "reason": reason })));
                return;
            }
        }
        self.sound(member, tracks, reach, ids);
        ran.effects.push(effect("resync", json!({})));
        ran.effects.push(self.told_version());
    }

    fn multitrack_rolling(&self, tracks: &mut Tracks) -> bool {
        let rolling = self.engine.as_ref().is_some_and(|engine| {
            tracks
                .playback
                .transport()
                .is_some_and(|t| engine.rolling(t))
        });
        tracks.playback.set_rolling(rolling);
        // **bars counted before a pass are the pass's**: a stop calls them off
        let engine = self.engine.as_ref();
        rolling || engine.is_some_and(|e| tracks.playback.under_way(&|t| e.rolling(t)))
    }

    /// **The takes whose file is another now are read again**: a source
    /// edited in the audio editor and saved, or written by another program,
    /// is drawn, measured and played as the file is, as opening the multitrack
    /// again would have it. Asked where the window comes back to and before
    /// what a script asks of the samples, a stat a take. Its peaks, which are
    /// of the file before, go, so nothing reads them; what measures the new
    /// ones is what measures any that went ([`Self::measure_gone_peaks`]).
    /// A file that does not read keeps what was known of it.
    fn read_changed_takes(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) {
        use clausters_core::platform::files;
        let Some(Member::Multitrack(editor)) = self.member_mut(member) else {
            return;
        };
        let place = editor.read_place();
        let changed: Vec<_> = editor
            .takes()
            .filter(|(_, file)| {
                let now = files::version(&*file.path);
                now != 0 && now != file.version
            })
            .map(|(id, file)| (id, file.path.to_string()))
            .collect();
        let mut again = Vec::new();
        for (id, path) in changed {
            let Ok(info) = caller.header(&path) else {
                continue;
            };
            let peaks = place.peaks_for(&path);
            caller.delete(&crate::multitrack::sources::kept_of(&peaks));
            let file = TakeFile {
                path: path.as_str().into(),
                peaks: Some(peaks.as_str().into()),
                channels: info.channels,
                frames: info.frames,
                rate: info.rate,
                version: files::version(&path),
            };
            editor.set_take(id, file);
            again.push(crate::files::name(&path).to_string());
        }
        if again.is_empty() {
            return;
        }
        again.sort();
        self.sound(member, tracks, Reach::ALL, ids);
        ran.effects.push(effect("resync", json!({})));
        if let Some(reason) = crate::on_disk::said(&[], &[], &again) {
            ran.effects
                .push(effect("say", json!({"reason": reason, "news": true})));
        }
        self.measure_gone_peaks(member, ran);
    }

    /// **The peaks that went are measured again**: a take whose peaks file
    /// is no longer there (its multitrack's `peaks/` deleted while it was
    /// open) is measured into it as an open measures one it does not find,
    /// the folder made again. Asked as the window comes back, a stat a take:
    /// until the measure lands the host draws the take from its samples, and
    /// it folds the new peaks once they are whole. One that cannot start now
    /// (another operation holds the multitrack) is asked at the next return.
    fn measure_gone_peaks(&mut self, member: MemberId, ran: &mut Ran) {
        use crate::multitrack::sources;
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return;
        };
        let place = editor.read_place();
        let measured: Vec<_> = editor
            .takes()
            .filter(|(_, file)| {
                file.peaks
                    .as_deref()
                    .is_some_and(|peaks| !clausters_core::platform::files::exists(peaks))
            })
            .map(|(id, file)| {
                let info = crate::takes::Header {
                    frames: file.frames,
                    channels: file.channels,
                    rate: file.rate,
                    codec: String::new(),
                    sample_format: None,
                    tags: Vec::new(),
                    time_reference: None,
                };
                let (peaks, step) = sources::measure(&file.path, &info, &place);
                (id, peaks, step)
            })
            .collect();
        if measured.is_empty() {
            return;
        }
        let _ = clausters_core::platform::files::create_dir_all(place.folder_of(sources::PEAKS));
        let _ = self.measure_multitrack(member, measured, ran);
    }

    /// **A message of the window's**, as the editing context takes it: the
    /// turn recorded, the edit sounded, the transport asked, the window
    /// answered. Answers whether the multitrack changed.
    fn multitrack_event(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        event: &Event,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> Value {
        // what is being recorded is part of what is saved, or asked about
        // before it is left
        if (event.args.get(3).and_then(Value::as_str))
            .is_some_and(|tag| FILE_VERBS.contains(&tag) || tag == crate::closing::VERB)
        {
            self.recording_ended(member, tracks, ids, ran);
            self.tell_take(member, tracks);
        }
        // what a close asks about: whether anything moved since the multitrack
        // was last written
        let version = self.version;
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            let file = editor.file();
            let unsaved = editor.unsaved_at(version);
            let untitled = file.path.is_none() && !matches!(file.save_to, Some(Some(_)));
            editor.set_unsaved(unsaved);
            editor.set_untitled(untitled);
        }
        // **the files are the disk's, and peaks are a cache**: the window
        // back, a take written anew is read again, and what went is measured
        if event.addr == "/gui_event"
            && event.args.get(3).and_then(Value::as_str) == Some(crate::on_disk::BACK)
            && event.args.get(4).map(crate::turn::int) == Some(1)
        {
            self.read_changed_takes(member, tracks, caller, ids, ran);
            self.measure_gone_peaks(member, ran);
        }
        // **an effect's settings are read or given whole**: its presets as
        // they are kept now, and each plugin as its node is
        if matches!(self.member(member), Some(Member::Multitrack(e)) if e.asks_settings(event)) {
            self.capture_plugin_states(member, tracks);
            self.read_catalog(member);
        } else if event.args.get(3).and_then(Value::as_str)
            == Some(crate::multitrack::editor::SIDECHAIN_VERB)
        {
            // which def has a sidechain is the catalog's to say
            self.read_catalog(member);
        }
        let before = self.version;
        let Some(mut turned) = self.event(member, event) else {
            return json!(false);
        };
        let super::Outcome::Multitrack(mut outcome) = turned.outcome else {
            return json!(false);
        };
        for state in std::mem::take(&mut outcome.states_given) {
            if !tracks.states_given.contains(&state) {
                tracks.states_given.push(state);
            }
        }
        match outcome.turn {
            Kind::Nothing => return json!(false),
            Kind::Closed => {
                self.close_tracks(member, tracks, ids);
                ran.effects.push(self.closing(member, "closedWindow"));
                return json!(false);
            }
            Kind::Step => {
                if let Some(step) = turned.stepped.take() {
                    self.multitrack_walked(member, tracks, step, before, caller, ids, ran);
                }
                ran.effects
                    .push(effect("echo", json!({"answer": outcome.answer})));
                return json!(self.version != before);
            }
            Kind::Stale | Kind::Route => {}
        }
        // **a bus made or gone changes what the views of it read**:
        // the window is composed again over the buses the engine made, after
        // the answer, whose corrections were read before they were made
        let buses_moved = outcome.changed && self.sound(member, tracks, outcome.reach, ids);
        // **The rules every editor plays by** (`clausters_editing::pass`),
        // read off this window's selection and position cursor
        let (range, cursor) = self.multitrack_view(member);
        let view = tracks.view(range, cursor);
        if outcome.follow.is_some() || outcome.locate.is_some() {
            // whether it rolls is the engine's: a pass may have ended on its own
            self.multitrack_rolling(tracks);
        }
        let chained = matches!(self.member(member), Some(Member::Multitrack(e)) if e.plays_chain());
        if chained != tracks.playback.chained() {
            self.recording_ended(member, tracks, ids, ran);
            let here = self.multitrack_position(tracks);
            let here = here.map(|secs| tracks.frame(secs));
            tracks.playback.set_chained(chained, here);
        }
        // **a move of the transport ends a recording**, before it moves; a
        // selection drawn meanwhile is the next pass's
        let moves = matches!(
            outcome.transport,
            Some(
                TransportVerb::Toggle { .. }
                    | TransportVerb::PlayStop { .. }
                    | TransportVerb::Stop { .. }
                    | TransportVerb::Loop { .. }
            )
        );
        if moves || outcome.locate.is_some() {
            self.recording_ended(member, tracks, ids, ran);
        }
        let recording = tracks
            .recording
            .as_ref()
            .is_some_and(super::multitrack_recording::Recording::rolls);
        if let Some(place) = outcome.follow.filter(|_| !recording) {
            tracks.playback.follow(view, place);
        }
        if outcome.inputs {
            self.wants_inputs(member, ran);
        }
        if let Some(held) = outcome.hold.as_deref() {
            let parameter = &held.parameter;
            let at = self.multitrack_position(tracks);
            // **a switch's click latches while the transport rolls**, and
            // has nothing to latch to while it is stopped
            if held.latch && at.is_none() {
                let reason = "a curve drives it: switch it while the multitrack plays, \
                              or edit its curve";
                ran.effects.push(effect("say", json!({"reason": reason})));
            } else {
                // **the curve that drives it holds the hand's value**, on
                // the bus every view of the parameter reads
                let curve = match self.member(member) {
                    Some(Member::Multitrack(editor)) => {
                        editor.multitrack().curve_of(parameter).map(|c| c.id.0)
                    }
                    _ => None,
                };
                if let Some(curve) = curve {
                    tracks.playback.hold(curve, held.value);
                }
                // **a hand writes where its track's mode does**, at the
                // instant the transport is at: a track's own ports, its
                // sends' and its effects'
                let written = match self.member_mut(member) {
                    Some(Member::Multitrack(editor)) => {
                        editor.hold_written(parameter, held.value, at, held.latch)
                    }
                    _ => Vec::new(),
                };
                self.write_automation(member, tracks, &written, ids, ran);
            }
        }
        // **the plugin's own editor of an effect**, over the node it sounds
        // as; whether it opened is told later, and a refusal said then
        if let Some((owner, id)) = outcome.plugin_editor {
            let node = tracks.playback.effect_node(owner, id);
            if let Err(why) = self.open_plugin_editor(member, node) {
                ran.effects.push(effect("say", json!({"reason": why})));
            }
        }
        // **what a stop leaves of the hand's passes**, at where it stopped
        let stops = matches!(
            outcome.transport,
            Some(
                TransportVerb::Toggle { .. }
                    | TransportVerb::PlayStop { .. }
                    | TransportVerb::Stop { .. }
            )
        );
        if stops {
            self.passes_ended(member, tracks, ids, ran);
        }
        // **a cursor the window itself put back** (its rewind), which is no
        // place a hand pointed at
        if let Some(at) = outcome.cursor {
            ran.effects.push(effect("placed", json!({ "at": at })));
        }
        // a cursor placed moves the music where it plays
        if let Some(secs) = outcome.locate {
            let frame = tracks.frame(secs);
            tracks.playback.place(frame, view);
        }
        match outcome.transport {
            Some(TransportVerb::Toggle { looping }) => {
                if self.multitrack_rolling(tracks) {
                    tracks.playback.pause();
                } else if tracks.playback.paused() {
                    tracks.playback.resume();
                } else {
                    self.start_pass(member, tracks, looping, view, ids);
                }
            }
            Some(TransportVerb::PlayStop {
                mark,
                range,
                looping,
            }) => {
                if self.multitrack_rolling(tracks) {
                    let back = tracks.frame(mark);
                    tracks.playback.stop(back);
                } else {
                    let view = tracks.view(range, mark);
                    self.start_pass(member, tracks, looping, view, ids);
                }
            }
            Some(TransportVerb::Loop { range, looping }) => {
                let view = tracks.view(range, cursor);
                tracks.playback.set_pass(looping, view);
            }
            Some(TransportVerb::Stop { mark }) => {
                let back = tracks.frame(mark);
                tracks.playback.stop(back);
            }
            Some(TransportVerb::StopAtEnd) => {
                let end = match tracks.playback.end() {
                    clausters_editing::playback::End::Open => {
                        clausters_editing::playback::End::Contents
                    }
                    _ => clausters_editing::playback::End::Open,
                };
                tracks.playback.set_end(end);
            }
            Some(TransportVerb::Metronome) => {
                // an id space run out leaves it silent
                let _ = tracks.playback.turn_metronome(ids);
            }
            Some(TransportVerb::Record { looping }) => {
                self.record_asked(member, tracks, looping, ids, ran);
            }
            Some(TransportVerb::CountIn { bars }) => {
                tracks.playback.metronome_mut().set_count_in(bars);
            }
            Some(TransportVerb::PreRoll { bars }) => {
                tracks.playback.metronome_mut().set_pre_roll(bars);
            }
            Some(TransportVerb::Cue { secs }) => {
                // a pass may have ended on its own: stopped, the transport
                // stands on the cursor
                self.multitrack_rolling(tracks);
                let frame = tracks.frame(secs);
                tracks.playback.cue(frame);
            }
            None => {}
        }
        if let Some(asked) = &outcome.open {
            ran.effects.push(effect(
                "open",
                json!({"source": asked.source, "region": asked.region}),
            ));
        }
        // a source of the list double-clicked: its file, in the audio editor
        if let Some(path) = &outcome.edit_file {
            ran.effects.push(effect(
                "open_files",
                json!({"app": "audio", "paths": [path]}),
            ));
        }
        // an effect's settings kept by name, which the panel then lists
        if let Some(preset) = &outcome.preset {
            if let Err(why) = self.keep_preset(preset) {
                ran.effects.push(effect("say", json!({"reason": why})));
            }
            outcome.catalog = true;
        }
        // the effects' panel opened: the catalog it browses, read now
        if outcome.catalog {
            self.read_catalog(member);
        }
        // the list shown or hidden: the window drawn again
        if outcome.restructure {
            ran.effects.push(effect("publish", json!({})));
        }
        // **a copy or a cut of boxes**: the regions whole, on the clipboard
        if let Some(document) = &outcome.clipboard {
            self.on_clipboard(member, document, ran);
        }
        ran.effects
            .push(effect("echo", json!({"answer": outcome.answer})));
        if outcome.changed && outcome.reach.picture {
            let version = self.version;
            if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
                let settled = editor.settle(version);
                ran.effects.push(effect("echo", json!({"answer": settled})));
            }
        }
        if buses_moved {
            ran.effects.push(effect("resync", json!({})));
        }
        // **The close form's Save** (or Ctrl+S): the multitrack written where it
        // saves, and a close only once it is -- a save that fails keeps the
        // window, and says why
        if outcome.save || outcome.save_as.is_some() {
            let then = match (&outcome.file, outcome.close) {
                (_, true) => Some(Leaving::Window),
                (Some(change), false) => Some(Leaving::File(change.clone())),
                (None, false) => None,
            };
            let save = super::multitrack_operations::SaveTo {
                path: outcome.save_as.clone(),
                then,
                save_as: outcome.save_as.is_some(),
                asked: true,
            };
            if let Err(why) = self.save_or_wait(member, tracks, save, ran) {
                ran.effects.push(effect("say", json!({"reason":why})));
            }
            return json!(outcome.changed);
        }
        // **The list's rows let go over the tracks**: placed there
        if let Some(placing) = &outcome.place
            && let Err(why) = self.place_sources(member, tracks, placing, ids, ran)
        {
            ran.effects.push(effect("say", json!({"reason": why})));
        }
        // **A missing file found**: the source read from where it is
        if let Some(finding) = outcome.find.take() {
            match self.find_source(member, tracks, &finding, caller, ids, ran) {
                Ok(()) => outcome.changed = true,
                Err(why) => ran.effects.push(effect("say", json!({"reason": why}))),
            }
        }
        // **Analyze**: the chosen source measured, the inspector told when
        // it lands
        if let Some(source) = outcome.analyze
            && let Err(why) = self.analyze_source(member, source, ran)
        {
            ran.effects.push(effect("say", json!({"reason": why})));
        }
        // **File > Import**, its forms answered: the files prepared and
        // made, then placed
        if let Some(request) = &outcome.import
            && let Err(why) = self.start_import(member, tracks, request, caller, ids, ran)
        {
            ran.effects.push(effect("say", json!({"reason": why})));
        }
        // **a render**: a chain of processes edited, a freeze, the render's
        // form answered -- its files written, then landed
        if let Some(asked) = &outcome.render {
            match self.start_render(member, tracks, asked, caller, ids, ran) {
                Ok(answer) if answer["waits"] == json!(true) => tracks.storing = true,
                Ok(_) => {}
                Err(why) => ran.effects.push(effect("say", json!({"reason": why}))),
            }
        }
        // **a window its client keeps lets go of a take under way only once it
        // landed**, since nothing asked; asked for again, it goes at once
        if tracks.recording.is_some()
            && tracks.after.is_none()
            && matches!(self.member(member), Some(Member::Multitrack(e)) if !crate::turn::Converse::asks_to_close(&**e))
            && let Some(leaving) = match outcome.close {
                true => Some(Leaving::Window),
                false => outcome.file.take().map(Leaving::File),
            }
        {
            tracks.after = Some(After::Leave(leaving));
            return json!(outcome.changed);
        }
        if outcome.close {
            self.close_tracks(member, tracks, ids);
            ran.effects.push(self.closing(member, "closeWindow"));
        }
        // **File > New, Open, Close file**, with nothing to lose or the
        // close form answered Don't save
        if let Some(change) = outcome.file
            && let Err(why) = self.change_file(member, tracks, change, caller, ids, ran)
        {
            ran.effects.push(effect("say", json!({"reason": why})));
        }
        json!(outcome.changed)
    }

    /// **What sounds made the multitrack as it now is**: each track's
    /// regions read again, the take of every track whose regions moved
    /// handed to the engine, a track that went closed, and the nodes brought
    /// in step. The multitrack is read and never written: how wide a track
    /// plays is the plan's. Answers whether what the views read moved.
    pub(super) fn sound(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        reach: Reach,
        ids: &mut IdSpaces,
    ) -> bool {
        // **what there was no room for is made once there is**, with
        // everything else: what was freed may be a part of any of it
        if tracks.playback.has_room_again() {
            self.stop_multitrack(member, tracks, ids);
            tracks.sounded = false;
        }
        // **what was never sounded whole is**: an edit that found no engine, or
        // a window that had let its multitrack go, left it unmade
        let reach = if tracks.sounded { reach } else { Reach::ALL };
        if !reach.sounds() {
            return false;
        }
        tracks.sounded = false;
        if matches!(self.member(member), Some(Member::Multitrack(editor)) if !editor.observes_document())
        {
            return false;
        }

        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return false;
        };
        let shared = editor.shared();
        let read = reach.regions.then(|| editor.read_sources());
        let Some(engine) = self.engine.as_mut() else {
            return false;
        };
        if let Some((shapes, sources)) = read {
            // a region whose last effect is to fade out goes back into its
            // track's take once it has
            let apart_still: BTreeSet<NodeId> = (tracks.taken.keys())
                .filter(|_| (tracks.transport()).is_some_and(|t| engine.rolling(t)))
                .filter(|region| tracks.playback.through_effects(**region))
                .copied()
                .collect();
            let reads = {
                let multitrack = shared.lock().unwrap_or_else(|e| e.into_inner());
                track_reads_keeping(
                    &multitrack,
                    tracks.rate,
                    &shapes,
                    &BTreeSet::new(),
                    &apart_still,
                    &mut tracks.read_tables,
                )
            };
            let sources = Arc::new(sources);
            let mut seen = BTreeSet::new();
            // **Each track's take, and each region read apart** (one with
            // effects, `TrackRead::apart`): a take of its own, keyed by the
            // region, which the clip its effects are inserts on plays
            let takes = clausters_document::multitrack::read::takes(&reads);
            // **Where other nodes come to play a part of it** -- a region read
            // apart or back in its track, a track of another width -- every
            // take that moves lands with those nodes, on one sample. Where the
            // readers stay, each fades into what its take is now.
            let others = takes.iter().any(|(reader, _, _, channels)| {
                (tracks.taken.get(reader)).is_none_or(|(.., feed)| feed.buffers.len() != *channels)
            }) || (tracks.taken.keys())
                .any(|held| !takes.iter().any(|(reader, ..)| reader == held));
            let lands_on = tracks.transport().filter(|_| others);
            for (reader, regions, frames, channels) in takes {
                seen.insert(reader);
                let versions = versions_of(&regions, &sources);
                let same = tracks.taken.get(&reader).is_some_and(|(held, of, feed)| {
                    *held == regions && *of == versions && feed.buffers.len() == channels
                });
                if same {
                    continue;
                }
                tracks.revision += 1;
                let take = HeldTake {
                    reader: reader.0,
                    revision: tracks.revision,
                    list: HeldList::Placed(PlacedList {
                        tier: Default::default(),
                        regions: regions.clone().into(),
                        sources: Arc::clone(&sources),
                        frames,
                    }),
                    channels: channels as u32,
                    rate: tracks.rate,
                    gain: None,
                    speed: 1.0,
                    lands_on,
                };
                // with one it cannot read the track plays what it played before
                let taken = engine.take(member, &take, ids);
                self.untaken.note(member, reader.0, &taken);
                if let Ok(buffers) = taken {
                    let feed = PlannedFeed {
                        buffers,
                        frames: frames as f64,
                    };
                    tracks.taken.insert(reader, (regions, versions, feed));
                }
            }
            let gone: Vec<NodeId> = tracks
                .taken
                .keys()
                .filter(|track| !seen.contains(track))
                .copied()
                .collect();
            for track in gone {
                tracks.taken.remove(&track);
                engine.close(member, track.0, ids);
            }
        }
        // the plan, its takes and its chains; what the boxes of notes play is
        // over them, and an edit of a sequence leaves them as they are
        if reach.plan || reach.regions || reach.chains {
            let feeds: HashMap<NodeId, PlannedFeed> = tracks
                .taken
                .iter()
                .map(|(track, (.., feed))| (*track, feed.clone()))
                .collect();
            let multitrack = shared.lock().unwrap_or_else(|e| e.into_inner());
            let multitrack = as_wide_as_enters(&multitrack, &tracks.entering);
            // **the defs its effects name, as the engine holds them**: what
            // fits a chain to the bus it is on, read only when one has any
            let named = if reach.chains {
                effect_names(&multitrack)
            } else {
                Vec::new()
            };
            if !named.is_empty() {
                engine.read_defs(Some(&named));
                let held = engine.defs();
                // **a plugin's def nobody made here**, made from what its effect
                // keeps of it, once: it lands later, and the defs' stamp brings
                // the multitrack back here to play it
                for (name, reference) in plugin_references(&multitrack) {
                    if !held.iter().any(|row| row["name"] == name.as_str())
                        && self.plugins_asked.insert(name.clone())
                    {
                        engine.make_plugin_def(&name, &reference);
                    }
                }
                tracks.playback.set_effect_defs(effect_defs(&held));
            }
            // an id space run out leaves what was made before it
            let _ = tracks
                .playback
                .sync_fed(&multitrack, tracks.rate, &feeds, 1.0, ids);
            if reach.chains {
                restore_plugin_states(engine.as_mut(), tracks, &multitrack);
            }
        }
        tracks.leave_at =
            (tracks.playback.leaves()).then(|| tracks.leave_at.unwrap_or_else(|| engine.clock()));
        let unplayed = tracks.playback.unplayed().to_vec();
        tracks.sounded = true;
        // what this very edit freed may be what was missing
        if tracks.playback.has_room_again() {
            return self.sound(member, tracks, Reach::ALL, ids);
        }
        // **The boxes of notes**: what they play, on the transport's lane
        if reach.notes
            && let Some(Member::Multitrack(editor)) = self.member(member)
        {
            let placed = editor.placed_notes();
            let _ = tracks.playback.notes(placed, ids);
        }
        let short = tracks.playback.short().map(|e| e.to_string());
        tracks.short_told &= tracks.short == short;
        tracks.short = short;
        let loudness = tracks.playback.loudness();
        let curve_buses = tracks.playback.curve_buses();
        let readings = tracks.playback.effect_readings();
        // **the position cursor kept its beat**, whose instant a change of tempo
        // moved: a stopped transport stands there again
        if let Some(Member::Multitrack(editor)) = self.member(member) {
            let frame = tracks.frame(editor.cursor());
            self.multitrack_rolling(tracks);
            tracks.playback.stands(frame);
        }
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            // **a curve made or gone, or a strip made again on other buses**
            // (a track as wide as another box) changes what the views read:
            // they are composed again
            let mut moved = editor.set_curve_buses(curve_buses);
            moved |= editor.set_meters(meters_of(tracks));
            moved |= editor.set_effect_readings(readings);
            moved |= editor.set_loudness(loudness);
            editor.set_unplayed(unplayed);
            return moved;
        }
        false
    }

    /// **The catalog an effects' panel browses**, read from the engine's
    /// def store into member `member`'s window.
    pub(super) fn read_catalog(&mut self, member: MemberId) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        engine.read_defs(None);
        let (catalog, presets) = (engine.defs(), engine.presets());
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            editor.set_catalog(catalog);
            editor.set_presets(presets);
        }
    }

    /// The multitrack's nodes and its tracks' readers, gone.
    pub(super) fn close_tracks(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        ids: &mut IdSpaces,
    ) {
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            editor.invalidate_document_binding();
        }
        self.stop_multitrack(member, tracks, ids);
        let _ = tracks.playback.give_back(ids);
    }

    /// **The tails that are over are freed**: silent for [`TAIL_QUIET`] of
    /// playing, which an echo's repeats are nearer than. One that does not
    /// fall ([`TAIL_FALLS`]), or as old as [`TAIL_MOST`], fades out first.
    fn let_tails_go(&mut self, ids: &mut IdSpaces) {
        let Some(engine) = self.engine.as_ref() else {
            return;
        };
        let clock = engine.clock();
        for tracks in self.tracks.values_mut() {
            let ringing = tracks.playback.tails();
            tracks
                .tails
                .retain(|id, _| ringing.iter().any(|(tail, ..)| tail == id));
            // one a pause stopped is heard when it goes on
            let rolls = (tracks.transport()).is_some_and(|transport| engine.rolling(transport));
            let secs = |since: u64| clock.saturating_sub(since) as f64 / tracks.rate;
            let (mut over, mut fade) = (Vec::new(), Vec::new());
            for (id, bus, channels) in ringing {
                let heard = (tracks.tails.entry(id)).or_insert_with(|| Heard::new(clock));
                let level = (0..channels)
                    .map(|channel| engine.control(bus as usize + channel))
                    .fold(0.0, f32::max);
                if !rolls {
                    (heard.last, heard.since) = (clock, clock);
                    continue;
                }
                if level > TAIL_SILENT {
                    heard.last = clock;
                }
                heard.loudest = heard.loudest.max(level);
                let mut stands = false;
                if secs(heard.since) >= TAIL_FALLS {
                    stands = heard.loudest > heard.before * TAIL_FALLEN;
                    (heard.since, heard.before) = (clock, heard.loudest);
                    heard.loudest = 0.0;
                    heard.stretches += 1;
                }
                if secs(heard.last) >= TAIL_QUIET {
                    over.push(id);
                } else if stands || f64::from(heard.stretches) * TAIL_FALLS >= TAIL_MOST {
                    fade.push(id);
                }
            }
            for id in fade {
                let _ = tracks.playback.fade_tail(id, ids);
            }
            for id in over {
                let _ = tracks.playback.end_tail(id, ids);
            }
        }
    }

    /// **The effects that faded out are let go of**, and a region that had no
    /// other goes back into its track's take. Asked on the application's turn.
    pub fn let_effects_go(&mut self, ids: &mut IdSpaces) {
        self.let_tails_go(ids);
        let Some(clock) = self.engine.as_ref().map(|engine| engine.clock()) else {
            return;
        };
        let due: Vec<MemberId> = (self.tracks.iter())
            .filter(|(_, tracks)| {
                let over = (EFFECT_LEAVES * tracks.rate) as u64;
                (tracks.leave_at).is_some_and(|at| clock.saturating_sub(at) >= over)
            })
            .map(|(member, _)| *member)
            .collect();
        for member in due {
            if let Some(mut tracks) = self.tracks.remove(&member) {
                tracks.leave_at = None;
                let _ = tracks.playback.let_go(ids);
                self.sound(member, &mut tracks, Reach::ALL, ids);
                self.tracks.insert(member, tracks);
            }
        }
    }

    /// **The multitracks whose last sound left an effect out**, for want of
    /// its def or of room on its bus.
    pub(super) fn waiting_for_defs(&self) -> Vec<MemberId> {
        self.tracks
            .iter()
            .filter(|(_, tracks)| !tracks.playback.unplayed().is_empty())
            .map(|(member, _)| *member)
            .collect()
    }

    /// **`members` sounded again**, over what each holds now.
    pub(super) fn sound_again(&mut self, members: &[MemberId], ids: &mut IdSpaces) {
        for &member in members {
            if let Some(mut tracks) = self.tracks.remove(&member) {
                self.sound(member, &mut tracks, Reach::ALL, ids);
                self.tracks.insert(member, tracks);
            }
        }
    }

    /// **What member `member`'s window is told of what is not heard for want
    /// of room**, once for each thing that runs out.
    pub(super) fn tell_short(&mut self, member: MemberId, ran: &mut Ran) {
        if let Some(tracks) = self.tracks.get_mut(&member)
            && !std::mem::replace(&mut tracks.short_told, true)
            && let Some(what) = &tracks.short
        {
            let reason = format!(
                "not all of it is heard: {what}; with fewer tracks, effects or sends it is"
            );
            // the edit stands, so it is news and no refusal
            super::multitrack_recording::tell(ran, reason);
        }
    }

    /// **A pass from `view`**, over everything there is room for: what was left
    /// out for want of it is made first, where something was freed since while
    /// another pass went on.
    fn start_pass(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        looping: bool,
        view: View,
        ids: &mut IdSpaces,
    ) {
        if tracks.playback.has_room_again() {
            self.sound(member, tracks, Reach::ALL, ids);
        }
        tracks.playback.play(looping, view);
    }

    /// **The multitracks made again** after something else freed what they
    /// had made: what is gone forgotten, what is left freed, and everything
    /// made again over the takes each reads, on its transport.
    pub(super) fn remake_lost_multitracks(&mut self, ids: &mut IdSpaces) {
        let lost: Vec<MemberId> = self
            .tracks
            .iter()
            .filter(|(_, tracks)| tracks.playback.lost())
            .map(|(member, _)| *member)
            .collect();
        for &member in &lost {
            if let Some(mut tracks) = self.tracks.remove(&member) {
                tracks.playback.forget_lost();
                self.stop_multitrack(member, &mut tracks, ids);
                self.sound(member, &mut tracks, Reach::ALL, ids);
                self.tracks.insert(member, tracks);
            }
        }
    }

    /// **What every multitrack made is freed**, before its engine is booted
    /// again: the members that sounded, and the pass each was on.
    pub(super) fn let_go_multitracks(
        &mut self,
        ids: &mut IdSpaces,
    ) -> Vec<(MemberId, Option<Left>)> {
        let mut sounded = Vec::new();
        for member in self.tracks.keys().copied().collect::<Vec<_>>() {
            if let Some(mut tracks) = self.tracks.remove(&member) {
                if tracks.playback.node_count() > 0 {
                    let transport = tracks.playback.transport();
                    let here = super::caller::here(self.engine.as_deref(), transport);
                    sounded.push((member, tracks.playback.left(here)));
                }
                tracks.playback.forget_lost();
                self.stop_multitrack(member, &mut tracks, ids);
                self.tracks.insert(member, tracks);
            }
        }
        sounded
    }

    fn stop_multitrack(&mut self, member: MemberId, tracks: &mut Tracks, ids: &mut IdSpaces) {
        tracks.after = None;
        if let Some(recording) = tracks.recording.take() {
            self.drop_notes(&recording);
        }
        let _ = tracks.playback.clear(ids);
        tracks.taken.clear();
        if let Some(engine) = self.engine.as_mut() {
            engine.close_member(member, ids);
        }
    }

    /// **What a script reads of a multitrack member**: `transport` (its
    /// transport, whether it rolls) or `output` (each track's meter buses,
    /// and the samples played as silence).
    pub(crate) fn multitrack_query(&mut self, member: MemberId, query: &str) -> Value {
        let version = self.version;
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return json!({"error":"the member is not a multitrack"});
        };
        if query == "file" {
            return if !editor.has_document() {
                json!({"empty":true})
            } else {
                json!({"empty":false, "object":editor.document_binding(), "path":editor.file().path.as_ref(),
                    "dirty":editor.unsaved_at(version)})
            };
        }
        if query == "snapshot" && editor.has_document() {
            return serde_json::to_value(editor.file_snapshot()).unwrap_or(Value::Null);
        }
        if !editor.has_document() {
            return if query == "history" {
                self.history_state(Some(member))
            } else if query == "transport" {
                // the window's, which it holds with no file open too
                let transport = self
                    .tracks
                    .get(&member)
                    .and_then(|t| t.playback.transport());
                json!({"transport": transport, "rolling": false})
            } else {
                json!({"error":"no file is open"})
            };
        }
        self.select_member(member);
        let Some(mut tracks) = self.tracks.remove(&member) else {
            return json!({"error": "the window holds no multitrack"});
        };
        let answer = match query {
            "transport" => json!({
                "transport": tracks.playback.transport(),
                "rolling": self.multitrack_rolling(&mut tracks),
            }),
            "history" => self.history_state(Some(member)),
            "output" => {
                let engine = self.engine.as_ref();
                let meters: BTreeMap<String, Vec<f32>> = tracks
                    .playback
                    .meters()
                    .into_iter()
                    .map(|(track, bus, channels)| {
                        let levels = (0..channels)
                            .map(|c| engine.map_or(0.0, |e| e.control(bus as usize + c)))
                            .collect();
                        (track.to_string(), levels)
                    })
                    .collect();
                let master: Vec<f32> =
                    tracks
                        .playback
                        .master_meter()
                        .map_or_else(Vec::new, |(bus, channels)| {
                            (0..channels)
                                .map(|c| engine.map_or(0.0, |e| e.control(bus as usize + c)))
                                .collect()
                        });
                json!({"tracks": meters, "master": master,
                    "starved": engine.map_or(0, |e| e.starved())})
            }
            _ => json!({"error": format!("no multitrack query {query:?}")}),
        };
        self.tracks.insert(member, tracks);
        answer
    }

    /// **A multitrack member is gone**: its nodes and its tracks' readers.
    pub(crate) fn forget_multitrack(&mut self, member: MemberId, ids: &mut IdSpaces) {
        if let Some(mut tracks) = self.tracks.remove(&member) {
            self.close_tracks(member, &mut tracks, ids);
        }
        // nothing walks its multitrack again: a window that opens it next is a
        // new member, over what this one left
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            let id = editor.document_binding();
            self.services
                .histories
                .close_order(crate::application::histories::Object { member, id });
        }
        // its seat stays, so no other member's number moves, and what it held
        // goes
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            **editor = MultitrackEditor::empty();
        }
    }
}

/// **A plugin's state given back to the node that plays it**, the first
/// time that node is seen: what the document kept of it (`Effect::state`,
/// written at a save) put in a node made when the multitrack opened, or
/// made again. A node seen before keeps its own state, which is newer than
/// the document's until the next save reads it, unless the document's is one
/// a hand gave it since: a preset, settings pasted, or the undo of either.
/// The values the document has of the effect's controls stand over it.
fn restore_plugin_states(
    engine: &mut dyn super::held::HeldEngine,
    tracks: &mut Tracks,
    multitrack: &clausters_document::multitrack::Multitrack,
) {
    let sounding = tracks.playback.effect_nodes();
    tracks
        .plugin_nodes
        .retain(|key, _| sounding.iter().any(|(o, id, _)| (*o, *id) == *key));
    for (owner, id, node) in sounding {
        let effect = multitrack.effect(owner, id);
        let held = effect.and_then(|e| e.state.as_ref());
        if let Some((seen, known)) = tracks.plugin_nodes.get_mut(&(owner, id))
            && *seen == node
        {
            if known.as_ref() == held {
                continue;
            }
            *known = held.cloned();
            if !held.is_some_and(|state| tracks.states_given.contains(state)) {
                continue;
            }
        } else {
            tracks
                .plugin_nodes
                .insert((owner, id), (node, held.cloned()));
        }
        let state = held
            .cloned()
            .and_then(|state| serde_json::from_value::<Vec<u8>>(state).ok());
        // a node no plugin has answered for yet is looked at again
        if let Some(state) = state
            && let Some(effect) = effect
            && !engine.load_plugin_state(node, &state, &effect.values)
        {
            tracks.plugin_nodes.remove(&(owner, id));
        }
    }
}

impl Editing {
    /// **The state each plugin of member `member`'s multitrack is in now**,
    /// read from the node that plays it into its effect (`Effect::state`):
    /// what a save keeps and a render plays. Not an edit, and no entry of
    /// the history: a plugin's state moves inside its own editor, where no
    /// hand of the multitrack's reaches, and is read when it is needed. An
    /// effect that is not a plugin, or that does not sound, keeps what it
    /// had.
    pub(super) fn capture_plugin_states(&mut self, member: MemberId, tracks: &Tracks) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let read: Vec<_> = tracks
            .playback
            .effect_nodes()
            .into_iter()
            .filter_map(|(owner, id, node)| Some((owner, id, engine.plugin_state(node).ok()?)))
            .collect();
        if read.is_empty() {
            return;
        }
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return;
        };
        let shared = editor.shared();
        let mut multitrack = shared.lock().unwrap_or_else(|e| e.into_inner());
        for (owner, id, state) in read {
            if let Some(effect) = multitrack.effect_mut(owner, id) {
                effect.state = Some(Value::from(state));
            }
        }
    }
}

/// **The plugin defs a multitrack's effects name with what makes them
/// again**, by def name, the first reference of each.
fn plugin_references(
    multitrack: &clausters_document::multitrack::Multitrack,
) -> BTreeMap<String, clausters_core::graphs::plugin_catalog::PluginReference> {
    let mut out = BTreeMap::new();
    for effect in multitrack.effects() {
        if let Some(reference) = &effect.plugin {
            out.entry(effect.def.clone())
                .or_insert_with(|| reference.clone());
        }
    }
    out
}

/// **The defs the chains of `multitrack` name**, each once.
pub(super) fn effect_names(multitrack: &clausters_document::multitrack::Multitrack) -> Vec<String> {
    let mut names: Vec<String> = multitrack.effects().map(|e| e.def.clone()).collect();
    names.sort();
    names.dedup();
    names
}

/// A catalog row's sidechain. A plugin's port left unconnected is its own
/// matter; any other def listens to what it is given.
fn sidechain_of(row: &Value) -> Option<clausters_document::multitrack::nodes::SidechainInput> {
    let side = &row["sidechain"];
    Some(clausters_document::multitrack::nodes::SidechainInput {
        control: side["control"].as_str()?.to_string(),
        channels: side["channels"].as_u64()? as usize,
        unconnected: row["family"] == "plugin",
    })
}

/// **The defs a catalog lists, as a chain is fitted with them**: each
/// one's audio inputs and outputs and its controls' names.
pub(super) fn effect_defs(
    catalog: &[Value],
) -> HashMap<String, clausters_document::multitrack::nodes::EffectDef> {
    catalog
        .iter()
        .filter_map(|row| {
            let name = row["name"].as_str()?.to_string();
            let rows = || row["controls"].as_array().into_iter().flatten();
            let controls = rows()
                .filter_map(|c| c["name"].as_str().map(str::to_string))
                .collect();
            let defaults = rows()
                .filter_map(|c| {
                    Some((
                        c["name"].as_str()?.to_string(),
                        c["default"].as_f64()? as f32,
                    ))
                })
                .collect();
            let width = |key: &str| row[key].as_u64().unwrap_or(0) as usize;
            Some((
                name,
                clausters_document::multitrack::nodes::EffectDef {
                    inputs: width("inputs"),
                    outputs: width("outputs"),
                    controls,
                    sidechain: sidechain_of(row),
                    reduction: width("reduction"),
                    shows_given: !crate::effects::bands_of_row(row).1.is_empty(),
                    defaults,
                },
            ))
        })
        .collect()
}
