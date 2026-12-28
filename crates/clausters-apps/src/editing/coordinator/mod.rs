//! **The audio editor's coordinator**: every action of an audio member --
//! a gesture, a script's verb, a menu entry, the transport, a save -- enters
//! here and leaves as one ordered list of effects for its caller to carry
//! out.
//!
//! The caller is the application that holds the editor's engine
//! (`clausters_app_engine::app::App`, on the GUI host's application
//! thread, natively and in a page). The clients are the editor's handler and
//! carry nothing out: their verbs reach the application through the host's
//! door, and it runs them here. Which playback verb follows a focus change,
//! when the meter is read, when the clipboard is published and the cut is
//! committed, when the takes a turn let go of are freed: this is the one
//! place that decides it.
//!
//! # Runs, effects and awaits
//!
//! An action starts a **run** (`do`). The run answers the **effects** it
//! has decided so far, in order, and stops on an **await** when what comes
//! next depends on something only its caller can do: carry steps out on the
//! engine, say whether the transport rolls, read a file's header, carry a
//! history step out, publish a clipboard document. The caller performs the
//! effects, then the await, and hands its result back (`run`, `result`),
//! which resumes the run where it stopped. A failed await unwinds the run as
//! an exception unwinds a call: through the cleanups it passed and into the
//! handler that catches it, or out to the caller, which raises what failed.
//!
//! Runs stack: a run waiting on its caller can see it start another (a
//! history step that restores a take), and the second runs to its end
//! before the first is resumed. A run waiting on a render is the exception:
//! the application hands the render to a thread of its own, so runs over
//! other files start and end meanwhile, and each run is resumed by its
//! number, in whichever order its render lands. The file it edits has
//! pending work until then, which refuses another edit of it.
//!
//! # What is the caller's
//!
//! The engine and the threads: the steps carried out on the engine it holds,
//! the renders run on its threads, the headers read through the core's file
//! layer, the ids it allocates its nodes and buffers from, and the window it
//! draws (the props an effect sets, the tree a `publish` draws again). A
//! take, a copy and a history entry cross as references -- the editor keeps
//! them and the JSON names them by number (`crate::audio::shared`) -- so
//! nothing here grows with a take's parts. Whether a file is dirty is never
//! the caller's: it reads it from the editor when asked. Everything this
//! module decides it decides through the editor's own doors, so its rules
//! stay where they are.
//!
//! # The vocabulary
//!
//! An action enters typed ([`AudioAction`]), read once from the door's JSON
//! by [`Editing::start`]; everything the coordinator asks of the context
//! and the editor it asks by their methods, and reads their answers as the
//! types they are. JSON is left only where a window or a client reads it:
//! the window's effects, each `{"kind", ...}` -- `version` (the context's
//! version), `echo` (an answer to the window), `set` (props on a widget),
//! `publish` (the window drawn again), `band` and `looping` (the selection
//! band and the loop switch a script set), `bind` (the file in focus, or
//! none), `layers`, `cursor` (the position a script placed), `locate` (the
//! position a hand placed), `changed` (the data changed in this gesture),
//! `closeWindow` and `closedWindow` -- and a run's result. What is the
//! application's (files to delete, renders called off, a lease let go) is
//! a [`Said`] its driver carries out.
//!
//! Awaits ([`run::Await`]): steps to carry out, a file to add (its header
//! read, or a new file's shape), the files on disk, a history step, a
//! clipboard document to publish. The driver answers each in place through
//! the caller's [`Services`](crate::application::services::Services), and hands back a
//! batch that renders.

use std::collections::{BTreeMap, VecDeque};

use clausters_core::wire::ids::IdSpaces;
use clausters_editing::apply::{Medium, Step};
use clausters_editing::audio_playback::{AudioEditorPlayback, LeftPass};
use serde_json::{Value, json};

use super::audio_operations::{AudioCommand, Operated, OperationCall};
use super::{Editing, Freed, Member, MemberId};
use crate::application::runtime::{Control, Reply};
use crate::audio::editor::{
    self as audio, AudioEditor, FileAction, FileVerb, Outcome, Play, PlaybackFile, Shape,
};

mod action;
mod actions;
mod driver;
mod hearing;
mod outcome;
mod run;
mod step;
#[cfg(test)]
mod tests;

pub(crate) use action::AudioAction;
use run::{Answer, Run, Said, Task};

/// Why a verb that acts on a file is refused by an editor with none open.
const NO_FILE: &str = "no file is open";

/// **One audio member's coordinator**: its playback, what a script's pause
/// left, and the runs in progress. The span the space bar plays and the loop
/// switch are the file in focus's (its selection and its switch), read from
/// the editor and never kept here.
#[derive(Debug)]
pub(super) struct Session {
    playback: AudioEditorPlayback<Box<dyn Medium + Send>>,
    /// The engine's rate.
    rate: f64,
    /// What the effects heard as the take plays are fitted by.
    heard: hearing::Heard,
    /// Whether what plays is to go to the region heard alone once it is
    /// rendered ([`Session::waits_for_region`]).
    region_due: bool,
    runs: BTreeMap<u64, Run>,
    next: u64,
}

impl Session {
    /// A session over the engine the context holds, which says its rate;
    /// `None` without one.
    fn new(editing: &mut Editing) -> Option<Session> {
        let engine = editing.engine.as_mut()?;
        Some(Session {
            rate: engine.rate(),
            playback: AudioEditorPlayback::in_medium(engine.medium()),
            heard: hearing::Heard::default(),
            region_due: false,
            runs: BTreeMap::new(),
            next: 1,
        })
    }
}

/// **The takes the engine reads, brought up to date**: every file the
/// engine reads whose list changed since is handed to it again, and its
/// readers told its new length.
fn retake(
    editing: &mut Editing,
    member: MemberId,
    playback: &mut AudioEditorPlayback<Box<dyn Medium + Send>>,
    rate: f64,
    ids: &mut IdSpaces,
) {
    let Some(engine) = editing.engine.as_ref() else {
        return;
    };
    let rate = if rate > 0.0 { rate } else { engine.rate() };
    // only the files the engine reads, at a revision it does not
    let takes = match editing.member(member) {
        Some(Member::Audio(editor)) => editor.held_takes(rate, |file, revision| {
            engine.revision(member, file).is_some_and(|r| r != revision)
        }),
        _ => return,
    };
    for take in takes {
        let Some(engine) = editing.engine.as_mut() else {
            return;
        };
        // A list the engine cannot read is the engine's to say (it plays the
        // parts it can); the readers keep the length they had.
        if let Ok(buffers) = engine.take(member, &take, ids) {
            let frames = take_frames(editing, member, take.reader);
            let take_rate = take_rate(editing, member, take.reader);
            // the readers' span set again, or made again at another width
            let _ = playback.sync_streams(take.reader, buffers, frames, take_rate, rate, ids);
        }
    }
}

/// The length of `file` at its own rate, as the playback counts it.
fn take_frames(editing: &Editing, member: MemberId, file: u64) -> u64 {
    match editing.member(member) {
        Some(Member::Audio(editor)) => editor.file_length(file).unwrap_or(0),
        _ => 0,
    }
}

/// The rate of `file`.
fn take_rate(editing: &Editing, member: MemberId, file: u64) -> f64 {
    match editing.member(member) {
        Some(Member::Audio(editor)) => editor.file_rate(file).unwrap_or(0.0),
        _ => 0.0,
    }
}

/// The audio member `member`, or why it is not one.
fn audio_member(editing: &Editing, member: MemberId) -> Result<(), String> {
    match editing.member(member) {
        Some(Member::Audio(_)) => Ok(()),
        _ => Err("the member is not an audio application".into()),
    }
}

/// **Starts `action` on member `member`'s session** -- made over the
/// context's engine the first time -- and carries it to its first await or
/// its end.
fn begin(
    editing: &mut Editing,
    member: MemberId,
    action: AudioAction,
    window: bool,
    ids: &mut IdSpaces,
) -> Result<Answer, String> {
    audio_member(editing, member)?;
    // a verb before the open finds a session to run in
    let mut session = editing
        .sessions
        .remove(&member)
        .or_else(|| Session::new(editing))
        .ok_or("the audio editor has no engine")?;
    editing.note_playing(member, session.playback.playing());
    let answer = session.start(editing, member, action, window, ids);
    editing.note_playing(member, session.playback.playing());
    editing.sessions.insert(member, session);
    Ok(answer)
}

/// **Resumes run `run` of member `member`** with what its await came to.
fn resume(
    editing: &mut Editing,
    member: MemberId,
    run: u64,
    result: Result<run::Came, String>,
    ids: &mut IdSpaces,
) -> Result<Answer, String> {
    audio_member(editing, member)?;
    let mut session = editing
        .sessions
        .remove(&member)
        .ok_or("the audio editor has no session")?;
    editing.note_playing(member, session.playback.playing());
    let answer = session.resume(editing, member, run, result, ids);
    editing.note_playing(member, session.playback.playing());
    editing.sessions.insert(member, session);
    Ok(answer)
}

/// The members whose session believes its transport rolls while the
/// context's engine has stopped it ([`Editing::stopped`]).
pub(super) fn stopped(editing: &Editing) -> Vec<MemberId> {
    let Some(engine) = editing.engine.as_ref() else {
        return Vec::new();
    };
    editing
        .sessions
        .iter()
        .filter(|(_, session)| {
            session.playback.rolling()
                && session
                    .playback
                    .transport()
                    .is_some_and(|transport| !engine.rolling(transport))
        })
        .map(|(member, _)| *member)
        .collect()
}

/// The audio members whose playback something else freed, each recovered
/// ([`Editing::recover`]): what is gone forgotten, what is left freed.
pub(super) fn recover(editing: &mut Editing, ids: &mut IdSpaces) -> Vec<MemberId> {
    let mut members = Vec::new();
    for (member, session) in &mut editing.sessions {
        if session.playback.lost() {
            let _ = session.playback.recover(ids);
            members.push(*member);
        }
    }
    members
}

/// **The nodes of every session freed**, before its engine is booted again:
/// the members that had any.
pub(super) fn let_go(
    editing: &mut Editing,
    ids: &mut IdSpaces,
) -> Vec<(MemberId, Option<LeftPass>)> {
    let mut members = Vec::new();
    for (member, session) in &mut editing.sessions {
        if session.playback.node_count() > 0 {
            let transport = session.playback.transport();
            let here = super::caller::here(editing.engine.as_deref(), transport);
            members.push((*member, session.playback.left(here)));
        }
        let _ = session.playback.recover(ids);
    }
    for member in editing.sessions.keys().copied().collect::<Vec<_>>() {
        if let Some(engine) = editing.engine.as_mut() {
            engine.close_member(member, ids);
        }
    }
    members
}

/// The pass member `member` was on, paused where it was.
pub(super) fn go_on(editing: &mut Editing, member: MemberId, left: LeftPass) {
    if let Some(session) = editing.sessions.get_mut(&member) {
        session.playback.go_on(left);
    }
}

/// Every session counts at `rate`, its engine's.
pub(super) fn count_at(editing: &mut Editing, rate: f64) {
    for session in editing.sessions.values_mut() {
        session.rate = rate;
    }
}

/// **Whether member `member`'s file in view rolls**, as the engine says
/// now: its session's transport rolling with that file in focus.
pub(super) fn rolling(editing: &Editing, member: MemberId) -> bool {
    let (Some(engine), Some(session)) = (editing.engine.as_ref(), editing.sessions.get(&member))
    else {
        return false;
    };
    session
        .playback
        .transport()
        .is_some_and(|transport| engine.rolling(transport))
        && session.focused(editing, member)
}

/// **What a script reads of member `member`**: `transport` or `output`.
fn query(editing: &mut Editing, member: MemberId, query: &str) -> Value {
    if let Err(error) = audio_member(editing, member) {
        return json!({ "error": error });
    }
    let (span, looping) = editing
        .audio(member)
        .map(|editor| (editor.span_seconds(), editor.looping()))
        .unwrap_or_default();
    match (editing.sessions.get(&member), query) {
        (Some(session), "transport") => json!({
            "transport": session.playback.transport(),
            "span": span.map(|(start, end)| [start, end]),
            "looping": looping,
            "paused": session.playback.paused(),
            "focused": session.focused(editing, member),
            "state": session.state(),
        }),
        // **What the editor's engine plays**: the level its meter reads on
        // each channel of the file shown (none while that file is still),
        // and the samples played as silence for want of a frame read in
        // time since the engine opened.
        (Some(session), "output") => {
            let engine = editing.engine.as_ref();
            let levels: Vec<f32> = match session.playback.meters() {
                Some((bus, channels)) if bus >= 0 => (0..channels)
                    .map(|c| engine.map_or(0.0, |e| e.control(bus as usize + c)))
                    .collect(),
                Some((_, channels)) => vec![0.0; channels],
                None => Vec::new(),
            };
            json!({"levels": levels, "starved": engine.map_or(0, |e| e.starved())})
        }
        _ => json!({"error": "the audio editor has no session"}),
    }
}

/// **What the space bar plays** in the file in focus, under its own loop
/// switch: where a pass starts, how it ends and where a stop goes back to;
/// `None` with no file open.
fn space(editing: &Editing, member: MemberId) -> Option<Play> {
    editing
        .audio(member)
        .filter(|editor| editor.has_file())
        .map(AudioEditor::space)
}

/// The focused file's identity, or `None` with no file open.
fn file_id(editing: &Editing, member: MemberId) -> Option<i64> {
    editing
        .audio(member)
        .filter(|editor| editor.has_file())
        .map(AudioEditor::focused_file)
}

/// **The files a batch's renders write**: each render's output and the peaks
/// beside it, as the editor names them.
fn rendered_files(steps: &[Step]) -> Vec<String> {
    let mut out = Vec::new();
    for step in steps {
        match step {
            Step::Render(render) if !render.path.is_empty() => {
                out.push(render.path.clone());
                out.push(crate::audio::editor::peaks_beside(&render.path));
            }
            Step::Measure { peaks, .. } => out.push(peaks.clone()),
            _ => {}
        }
    }
    out
}

fn tagged(kind: &str, fields: Value) -> Value {
    let mut value = json!({"kind": kind});
    if let (Some(map), Value::Object(more)) = (value.as_object_mut(), fields) {
        map.extend(more);
    }
    value
}

/// A window's effect, as a task.
fn effect(kind: &str, fields: Value) -> Task {
    Task::Effect(Said::Window(tagged(kind, fields)))
}

/// A release of what nothing reaches, when there is anything in it.
fn release(freed: Vec<Freed>) -> Option<Task> {
    (!freed.is_empty()).then_some(Task::Effect(Said::Release(freed)))
}

/// The paths of an open request, each one file to read.
fn paths(paths: &[String]) -> VecDeque<run::Wanted> {
    paths
        .iter()
        .map(|path| run::Wanted::Path(path.clone()))
        .collect()
}
