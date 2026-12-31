//! Audio deltas over the common typed application lifecycle.
//!
//! A draft holds only the edited file's metadata while the existing edit
//! vocabulary computes its new parts. Other files and histories are never
//! cloned, restored or rolled back.
use super::format::FileFormat;
use super::*;
use crate::application::{
    histories::Object,
    operations::{Access, Batch, Operation, Result as OperationResult, Target as OperationTarget},
    resources::ServerInstance,
    services::{Application, Services},
};
use clausters_core::dsp::resample::converted;

/// Typed audio work; the language/host adapter decodes commands before entry.
#[derive(Debug)]
pub enum Command {
    /// Read the file opened for its peaks, or write a new one.
    Open,
    /// Prepare a new independent file without publishing it in the list.
    AddFile(Box<AudioEditor>),
    /// A window save decoded on an unpublished draft, including dialog answers.
    WindowSave(Event),
    /// Save an immutable snapshot, confirming its checkpoint only after I/O;
    /// in the format its request says ([`FileFormat`]).
    Save {
        target: Option<String>,
        written: FileFormat,
    },
    /// **Write what the take holds now to `target`**, a file the take does
    /// not read, changing nothing of the document: its file, its dirty mark
    /// and its history stay as they were. What a client reads the samples
    /// through, by disk.
    Write { target: String, written: FileFormat },
    /// **The statistics of what the take holds now, measured**: the take
    /// read as a write reads it, written nowhere, and folded into its
    /// statistics, which the inspector shows; the document is as it was.
    Analyze,
    /// **The region of the spectrum selected, rendered alone** and put to one
    /// use (`super::alone`); the document is as it was.
    Isolate(super::alone::Use),
    /// A sample edit in the existing host gesture vocabulary.
    Edit(Event),
    /// Paste or mix what the clipboard carries; host offsets are decoded by
    /// the boundary, never by the application lifecycle.
    Paste(Event),
    /// Edit gain automation without generating samples.
    GainEnvelope(Vec<f64>),
    /// **Set the take's markers whole**, a script's request
    /// (`{"markers": [[seconds, name], ...]}`): no samples move.
    Markers(Value),
    /// Render the current gain envelope into new samples.
    ApplyGain,
    /// The gain curve back to unity, and put away when it is a cancel.
    ResetGain { cancel: bool },
    /// **Render a list of effects over the selection**, or the whole take
    /// with none ([`super::process`]).
    Process(Box<super::process::Process>),
    /// The edit that waited for what it needs of the file to be made: a cut
    /// after its copy, a gain after its measure.
    Continue(super::Continued),
    /// **Measure the selection, and go on as the gain** that puts its loudest
    /// sample at so many decibels (`level`, beside this).
    Normalize(f64),
    /// Put a recorded take back; the history cursor is confirmed by its owner.
    Restore(Opaque),
}

/// Explicit routing supplied by the composition, never discovered from focus.
#[derive(Debug)]
pub struct Request {
    /// Editing member executing the command.
    pub member: u32,
    /// Original endpoint incarnation.
    pub server: ServerInstance,
    /// Typed domain command.
    pub command: Command,
    /// Conversation version at preparation, independent of content identity.
    pub version: i64,
    /// Original gesture stamp, retained through delayed work.
    pub seq: i64,
}

#[derive(Debug)]
struct Contents {
    contents: parts::Take,
    revision: u64,
    next_revision: u64,
    // The files the list may read after the change: the draft's table, with
    // the renders the change wrote.
    sources: super::Sources,
    rates: BTreeMap<SourceId, f64>,
    opened: Option<SourceId>,
    // Where the position cursor lands, and the stretch selected there.
    landing: Option<super::Stands>,
    // The view the change leaves, where it opened it out (a paste shown
    // whole).
    viewport: Option<(f64, f64)>,
    // The change applied the gain curve: what is left of it is unity, so it
    // is put away and the hand edits the samples again.
    put_away: bool,
    /// Whether they are a step of the history's, and no edit.
    restored: bool,
    /// The list of effects the change rendered.
    processed: Option<Vec<clausters_document::multitrack::Effect>>,
}

#[derive(Debug)]
enum Change {
    AddFile(Box<AudioFileState>),
    Contents(Contents),
    Save {
        target: String,
        written: super::format::Written,
        revision: u64,
        frames: u64,
        channels: u32,
        /// The files a save over one moved, each with where it was: every
        /// list names them where they are now.
        moved: Vec<Moved>,
        /// What the save cut, for the status bar.
        notice: Option<String>,
    },
    /// A write of the take elsewhere: the document is as it was, and the
    /// operation answers where it wrote.
    Written {
        target: String,
        frames: u64,
        channels: u32,
        rate: f64,
    },
    /// The take's statistics measured into `to`, over `revision` of it.
    Analyzed {
        to: String,
        revision: u64,
    },
    /// A region rendered alone, for the use it was asked for.
    Isolated(Box<super::alone::Isolated>),
    /// A span's level measured, for the gain that normalizes it.
    Measured(super::level::Measured),
}

/// Unpublished change for one file, with no previous composition snapshot.
#[derive(Debug)]
pub struct Commit {
    target: OperationTarget,
    // The working folder an added file was opened with.
    workspace: Option<String>,
    expected_revision: u64,
    binding: u64,
    change: Change,
    outcome: Outcome,
}

impl Command {
    /// **Whether it edits the samples the take plays**, which a file that
    /// plays refuses: its markers are no part of what plays, and a hand puts
    /// one down while it listens. Neither is its gain curve until it is
    /// applied, which is set while it is heard.
    pub fn edits_samples(&self) -> bool {
        match self {
            Command::Edit(event) => !matches!(
                event.args.get(3).and_then(Value::as_str),
                Some("markers" | "points")
            ),
            Command::Paste(_)
            | Command::ApplyGain
            | Command::Process(_)
            | Command::Continue(_)
            | Command::Normalize(_) => true,
            _ => false,
        }
    }
}

impl Commit {
    /// Whether successful completion changes the document's contents.
    pub fn changes_contents(&self) -> bool {
        self.outcome.changed
    }
}

/// The audio result uses the shared lifecycle completion contract.
pub type Completion = crate::application::services::Completion<Outcome>;

impl AudioEditor {
    // Classify only operation-producing gestures. Navigation and dialog setup
    // continue through the ordinary event path; the composition supplies leases.
    pub(crate) fn command_for(&self, event: &Event) -> Option<Command> {
        if event.addr != "/gui_event" {
            return None;
        }
        let raw_tag = event.args.get(3)?.as_str()?;
        let widget = event.args.first().map_or(0, int);
        let is_window = self.window_id().map(i64::from) == Some(widget);
        // Broadcast events must pass the same ownership boundary as a turn,
        // before preparation can reserve resources or produce an acknowledgement.
        if !is_window && !self.owns(widget, raw_tag) {
            return None;
        }
        let tag = if raw_tag == crate::turn::MENU {
            if !is_window {
                return None;
            }
            event.args.get(4)?.as_str()?
        } else {
            raw_tag
        };
        if (tag != "save" || is_window)
            && self.saves_from(widget, tag, event.args.get(4..).unwrap_or_default())
        {
            return Some(Command::WindowSave(event.clone()));
        }
        // the inspector's button, or the menu's entry
        let analyze = self.dialog_name(widget).as_deref() == Some(crate::inspector::ANALYZE);
        if (analyze && tag == "click") || (is_window && tag == "analyze") {
            return Some(Command::Analyze);
        }
        // **a region is rendered alone to be measured or copied**: with none
        // selected both are of the stretch of time, which a copy takes as
        // the take's parts
        let banded = self.region().is_some();
        let measures = tag == "measure_region" && self.region_or_time().is_some();
        if let Some(used) = super::alone::Use::of(tag).filter(|_| banded || measures) {
            return Some(Command::Isolate(used));
        }
        match tag {
            // the process in hand, applied or reset
            _ if is_window && super::in_hand::VERBS.contains(&tag) => self.in_hand_command(tag),
            "paste" | "mix" => Some(Command::Paste(event.clone())),
            "draw" | "sample" | "cut" | "delete" | "copy" | "copy_cut" | "reverse" | "points"
            | "markers" | "paint" | "swap_channels" | "to_mono" => {
                Some(Command::Edit(event.clone()))
            }
            _ if tag.starts_with("spectral_") => Some(Command::Edit(event.clone())),
            _ => None,
        }
    }

    /// Whether `event` applies the process in hand, from the menu, the panel
    /// or a key.
    pub(crate) fn applies_by(&self, event: &Event) -> bool {
        let command = self.command_for(event);
        matches!(command, Some(Command::ApplyGain | Command::Process(_)))
    }

    fn draft(&self) -> Self {
        Self {
            file: self.file.clone(),
            window_state: self.window_state.clone(),
            open_files: AudioFiles {
                rows: Vec::new(),
                parked: BTreeMap::new(),
                open: self.open_files.open,
                next_id: self.open_files.next_id,
            },
        }
    }

    /// **What the resource service holds for this editor**: nothing of its
    /// takes. They are files, which no budget counts and which go when
    /// nothing names them (`AudioEditor::release`); what is left is the
    /// clipboard's buffers, which the service retains on its own.
    pub(crate) fn sync_resources(
        &self,
        _member: u32,
        _server: ServerInstance,
        _services: &mut Services,
    ) {
    }
}

impl Application for AudioEditor {
    type Command = Request;
    type Commit = Commit;
    type Outcome = Outcome;

    // The services are every application's; the audio editor's takes are
    // files, so it reserves nothing there and only hands them on.
    #[allow(clippy::only_used_in_recursion)]
    fn prepare(&self, request: Request, services: &Services) -> Result<Operation<Commit>, String> {
        if let Command::AddFile(file) = &request.command {
            let mut next = file.draft();
            next.file.id = FileId(self.open_files.next_id);
            // the editor's folder, or the one the file was opened with
            if self.window_state.workspace.is_some() {
                next.window_state.workspace = self.window_state.workspace.clone();
            }
            next.window_state.server = self.window_state.server;
            next.share(self.window_state.shared.clone());
            let mut plan = next.prepare(
                Request {
                    command: Command::Open,
                    ..request
                },
                services,
            )?;
            let Change::Contents(contents) = plan.commit.change else {
                unreachable!()
            };
            next.file.hold(contents.contents);
            next.file.sources = contents.sources;
            next.file.rates = contents.rates;
            next.file.opened = contents.opened;
            next.file.silence = false;
            plan.commit.binding = self.window_state.binding_generation;
            plan.commit.workspace = next.window_state.workspace.clone();
            plan.commit.change = Change::AddFile(Box::new(next.file));
            return Ok(plan);
        }
        if !self.open_files.open {
            return Err(super::NO_FILE_OPEN.into());
        }
        if let Command::WindowSave(event) = &request.command {
            let mut draft = self.draft();
            let mut outcome = draft.event(event, request.version);
            if !outcome.save_requested {
                return Err("the save request was refused".into());
            }
            let mut plan = self.prepare(
                Request {
                    command: Command::Save {
                        target: Some(draft.file.target.clone()),
                        written: draft.file.save_as(),
                    },
                    ..request
                },
                services,
            )?;
            outcome.steps = None;
            outcome.planned_steps.clear();
            plan.commit.outcome = outcome;
            return Ok(plan);
        }
        let target = OperationTarget {
            member: request.member,
            object: self.focused_file(),
            server: request.server,
        };
        let mut draft = self.draft();
        let mut outcome = Outcome {
            turn: Kind::Route,
            version: request.version,
            ..Default::default()
        };
        let mut batches = Vec::new();
        let mut access = Access::Write;
        let change = match request.command {
            Command::Save {
                target: destination,
                written,
            } => {
                let written = draft.file.written(written)?;
                // **a save that names no file asks nothing**, so it does not
                // write over one that would lose something
                if destination.is_none()
                    && let Some(why) = draft.stake()
                {
                    return Err(crate::on_disk::refused(&why));
                }
                let notice = (draft.cut_by(&written.format)).map(|cut| format!("saved: {cut}"));
                let (steps, moved) = draft.save_steps(destination, &written)?;
                // The take is read from files that never change, so an
                // edit need not wait for a save -- unless the save takes the
                // place of a file the list reads, and then the file is held
                // until it lands, or a render started meanwhile would read
                // what took it.
                access = if steps
                    .iter()
                    .any(|step| matches!(step, Step::Replace { .. } | Step::PutBack { .. }))
                {
                    Access::Write
                } else {
                    Access::Snapshot(0)
                };
                batches.push(Batch {
                    member: request.member,
                    server: request.server,
                    steps,
                });
                Change::Save {
                    target: draft.file.target.clone(),
                    frames: converted(self.length(), self.file.rate, written.rate),
                    written,
                    revision: self.file.revision,
                    channels: self.file.channels,
                    moved,
                    notice,
                }
            }
            Command::Write {
                target: destination,
                written,
            } => {
                let written = draft.file.written(written)?;
                let path = draft.save_target(Some(destination), &written.format)?;
                let elsewhere = draft.window_state.shared.elsewhere();
                let held = std::iter::once(&draft.file.target)
                    .chain(draft.file.sources.values().map(|s| &s.path))
                    .chain(elsewhere.read.iter().map(|(_, s)| &s.path))
                    .chain(elsewhere.open.iter().map(|(open, _)| open));
                if held.into_iter().any(|held| same_file(held, &path)) {
                    return Err(format!(
                        "'{path}' is a file a take reads: a read is written elsewhere"
                    ));
                }
                let frames = draft.length();
                let list = draft.render_list(0, frames)?;
                access = Access::Snapshot(0);
                batches.push(Batch {
                    member: request.member,
                    server: request.server,
                    steps: vec![written.made(draft.write_step(
                        &list,
                        &path,
                        &written.format,
                        "read",
                    ))],
                });
                Change::Written {
                    target: path,
                    frames: converted(frames, self.file.rate, written.rate),
                    channels: self.file.channels,
                    rate: written.rate,
                }
            }
            Command::Analyze => {
                let folder = draft
                    .window_state
                    .workspace
                    .clone()
                    .ok_or("an editor that measures needs a working folder")?;
                let to = format!(
                    "{folder}/{}-statistics-{}.json",
                    draft.file.id.0, draft.file.revision
                );
                let frames = draft.length();
                let list = draft.render_list(0, frames)?;
                access = Access::Snapshot(0);
                let out = renders::Output {
                    path: String::new(),
                    peaks: String::new(),
                    statistics: to.clone(),
                    format: crate::kinds::FLOAT.into(),
                    label: renders::operation("analyze"),
                };
                batches.push(Batch {
                    member: request.member,
                    server: request.server,
                    steps: vec![renders::consolidate(&list, &out)],
                });
                Change::Analyzed {
                    to,
                    revision: self.file.revision,
                }
            }
            Command::Isolate(used) => {
                let (steps, isolated) = draft.isolate(used, request.seq)?;
                access = Access::Snapshot(0);
                if !steps.is_empty() {
                    batches.push(Batch {
                        member: request.member,
                        server: request.server,
                        steps,
                    });
                }
                Change::Isolated(Box::new(isolated))
            }
            Command::Normalize(target) => {
                let (step, measured) = draft.measure_level(target)?;
                access = Access::Snapshot(0);
                batches.push(Batch {
                    member: request.member,
                    server: request.server,
                    steps: vec![step],
                });
                Change::Measured(measured)
            }
            command => {
                // what a step of the history leaves selected
                let mut landing = None;
                let mut restored = false;
                let steps = match command {
                    Command::AddFile(_) => unreachable!(),
                    Command::Open => draft.open_steps()?,
                    Command::Edit(event) | Command::Paste(event) => {
                        outcome = draft.event(&event, request.version);
                        outcome.planned_steps.clone()
                    }
                    Command::Markers(request) => {
                        let (reason, corrections) = draft.markers_set(&request, &mut outcome);
                        outcome.answer = Some(conversation::answer(
                            0,
                            outcome.version,
                            reason,
                            corrections,
                        ));
                        outcome.planned_steps.clone()
                    }
                    Command::GainEnvelope(points) => {
                        let (reason, corrections) = draft.set_envelope(&points, &mut outcome);
                        outcome.answer = Some(conversation::answer(
                            0,
                            outcome.version,
                            reason,
                            corrections,
                        ));
                        outcome.planned_steps.clone()
                    }
                    Command::Process(process) => {
                        let (reason, corrections) = draft.process_event(&process, &mut outcome);
                        outcome.answer = Some(conversation::answer(
                            0,
                            outcome.version,
                            reason,
                            corrections,
                        ));
                        outcome.planned_steps.clone()
                    }
                    Command::ApplyGain => {
                        let (reason, corrections) = draft.apply_envelope_event(&mut outcome);
                        outcome.answer = Some(conversation::answer(
                            0,
                            outcome.version,
                            reason,
                            corrections,
                        ));
                        outcome.planned_steps.clone()
                    }
                    Command::ResetGain { cancel } => {
                        let (reason, corrections) = draft.reset_envelope(cancel, &mut outcome);
                        outcome.answer = Some(conversation::answer(
                            0,
                            outcome.version,
                            reason,
                            corrections,
                        ));
                        outcome.planned_steps.clone()
                    }
                    Command::Continue(next) => {
                        let (reason, corrections) = draft.go_on(&next, &mut outcome)?;
                        outcome.answer = Some(conversation::answer(
                            0,
                            outcome.version,
                            reason,
                            corrections,
                        ));
                        outcome.planned_steps.clone()
                    }
                    Command::Restore(payload) => {
                        let mut next = self
                            .take_named(&payload.0)
                            .ok_or("the history payload is not a take")?;
                        self.keep_visibility(&mut next);
                        draft.file.hold(next);
                        draft.file.revision = payload.0["contentRevision"]
                            .as_u64()
                            .unwrap_or(self.file.next_revision + 1);
                        draft.file.next_revision =
                            draft.file.next_revision.max(draft.file.revision);
                        // **a step leaves the cursor and the selection where
                        // they are**, on the frames they were on
                        if let Some((moved, (at, selected))) = draft.step_landing(&payload.0) {
                            landing = Some((at, selected));
                            // one that moves no time leaves a pause as it is
                            if moved.is_some() {
                                outcome.cue = Some(at);
                                outcome.locate = Some(draft.secs_at(at as f64));
                            }
                            let (from, to) = selected.unwrap_or((at, at));
                            let from = draft.secs_at(from as f64);
                            let len = draft.secs_at(to as f64) - from;
                            outcome.selection = Some(json!({ "start": from, "len": len }));
                        }
                        outcome.changed = true;
                        restored = true;
                        Vec::new()
                    }
                    Command::Save { .. }
                    | Command::Write { .. }
                    | Command::Analyze
                    | Command::Isolate(_)
                    | Command::Normalize(_)
                    | Command::WindowSave(_) => {
                        unreachable!()
                    }
                };
                if !steps.is_empty() {
                    batches.push(Batch {
                        member: request.member,
                        server: request.server,
                        steps,
                    });
                }
                // **at another rate the cursor and the selection are where they
                // were in time**, and what plays is cued there again
                if draft.file.rate != self.file.rate {
                    let presentation = &draft.file.presentation;
                    let at = landing.map_or(presentation.cursor, |(at, _)| at);
                    landing = landing.or(Some((at, presentation.selection)));
                    outcome.cue = Some(at);
                    outcome.locate = Some(draft.secs_at(at as f64));
                }
                Change::Contents(Contents {
                    contents: draft.file.contents.clone(),
                    revision: draft.file.revision,
                    next_revision: draft.file.next_revision,
                    sources: draft.file.sources.clone(),
                    rates: draft.file.rates.clone(),
                    opened: draft.file.opened,
                    landing: landing.or(outcome.cue.map(|at| (at, None))),
                    viewport: draft.file.presentation.viewport,
                    put_away: outcome.put_away,
                    restored,
                    processed: outcome.processed.take(),
                })
            }
        };
        if let Some(Answer::Ack { seq, .. } | Answer::Push { seq, .. }) = &mut outcome.answer {
            *seq = request.seq;
        }
        if let Some(continuation) = outcome.continued.as_mut() {
            continuation.seq = request.seq;
        }
        outcome.steps = None;
        outcome.planned_steps.clear();
        let commit = Commit {
            target,
            workspace: self.window_state.workspace.clone(),
            expected_revision: self.file.revision,
            binding: self.window_state.binding_generation,
            change,
            outcome,
        };
        Ok(Operation {
            target,
            additional_targets: Vec::new(),
            access,
            batches,
            allocations: Vec::new(),
            reads: Vec::new(),
            commit,
        })
    }

    fn commit(&mut self, mut delta: Commit, services: &mut Services) -> Completion {
        if matches!(delta.change, Change::AddFile(_)) {
            if self.open_files.next_id != delta.target.object {
                return self.abort(
                    delta,
                    OperationResult::Failed("the file identity was superseded".into()),
                    0,
                    services,
                );
            }
            let Change::AddFile(file) = std::mem::replace(
                &mut delta.change,
                Change::Contents(Contents {
                    contents: Default::default(),
                    revision: 0,
                    next_revision: 0,
                    sources: Default::default(),
                    rates: Default::default(),
                    opened: None,
                    landing: None,
                    viewport: None,
                    put_away: false,
                    restored: false,
                    processed: None,
                }),
            ) else {
                unreachable!()
            };
            let focus =
                self.window_state.active && self.window_state.binding_generation == delta.binding;
            // an editor that opened with no file takes the folder the first
            // one brings
            if self.window_state.workspace.is_none() {
                self.window_state.workspace = delta.workspace.clone();
            }
            self.add_file_state(*file, focus);
            delta.outcome.changed = true;
            delta.outcome.prepared_complete = true;
            delta.outcome.restructure = focus;
            delta.outcome.focus_changed = focus;
            delta.outcome.binding = focus.then(|| self.binding());
            if focus {
                delta.outcome.answer =
                    Some(conversation::answer(0, 0, None, self.focus_corrections()));
                delta.outcome.playback_update = self.playback_file().map(|file| PlaybackUpdate {
                    file,
                    publish: true,
                });
            }
            return Completion {
                committed: true,
                outcome: delta.outcome,
                recovery: Vec::new(),
                returned: Vec::new(),
            };
        }
        let current = self.over_file(delta.target.object, |editor| editor.file.revision);
        if current.is_none()
            || (!matches!(
                delta.change,
                Change::Save { .. }
                    | Change::Written { .. }
                    | Change::Analyzed { .. }
                    | Change::Isolated(_)
                    | Change::Measured(_)
            ) && current != Some(delta.expected_revision))
        {
            return self.abort(
                delta,
                OperationResult::Failed("the object changed before confirmation".into()),
                0,
                services,
            );
        }
        let visible = self.focused_file() == delta.target.object
            && self.window_state.binding_generation == delta.binding;
        let applied = self
            .over_file(delta.target.object, |editor| {
                if !matches!(
                    delta.change,
                    Change::Save { .. }
                        | Change::Written { .. }
                        | Change::Analyzed { .. }
                        | Change::Isolated(_)
                        | Change::Measured(_)
                ) && editor.file.revision != delta.expected_revision
                {
                    return false;
                }
                match delta.change {
                    Change::AddFile(_) => unreachable!(),
                    Change::Contents(mut contents) => {
                        editor.keep_visibility(&mut contents.contents);
                        let was = editor.file.hold(contents.contents);
                        editor.window_state.reshaped |=
                            contents.restored && editor.file.reshaped(&was);
                        editor.window_state.restand |=
                            contents.restored && editor.file.rerated(&was);
                        editor.window_state.curve_walked = contents
                            .restored
                            .then(|| editor.curve_walked(&was))
                            .flatten();
                        editor.file.revision = contents.revision;
                        editor.file.next_revision = contents.next_revision;
                        // the renders the change wrote join what was there
                        editor.file.sources.extend(contents.sources);
                        editor.file.rates.extend(contents.rates);
                        editor.file.opened = contents.opened;
                        editor.file.silence = false;
                        if !contents.restored {
                            // what is selected was edited: it is the hand's
                            editor.file.presentation.stepped = None;
                        }
                        match contents.landing {
                            Some(stands) if contents.restored => editor.stand_stepped(stands),
                            Some((at, selected)) => editor.stand_at(at, selected),
                            None => {}
                        }
                        if contents.viewport.is_some() {
                            editor.file.presentation.viewport = contents.viewport;
                        }
                        if contents.put_away {
                            editor.put_away_envelope();
                        }
                        if let Some(processes) = contents.processed {
                            editor.processed(processes);
                        }
                        editor.keep_on_take(editor.file.frames_now(&was));
                        if let Some(record) = &delta.outcome.record {
                            let structure = services.histories.structure_of(Object {
                                member: delta.target.member,
                                id: delta.target.object,
                            });
                            if let Some(structure) = structure {
                                record_into(&mut services.histories, structure, record);
                            }
                        }
                    }
                    Change::Save {
                        target,
                        written,
                        revision,
                        frames,
                        channels,
                        moved,
                        notice,
                    } => {
                        delta.outcome.notice = notice;
                        for (id, from, source) in moved {
                            editor.window_state.shared.moved(id, &from, &source);
                            if let Some(own) = editor.file.sources.get_mut(&id) {
                                *own = source;
                            }
                        }
                        delta.outcome.saved = Some(json!({"path": target,
                            "frames": frames, "channels": channels, "rate": written.rate}));
                        // **the file written is the take's**, as it is now
                        editor.file.disk = Some(crate::on_disk::OnDisk::stamped(&target));
                        // **a file saved under a new path is called by it**,
                        // wherever it is named: the list, the pane
                        if editor.file.target != target {
                            editor.file.name = None;
                        }
                        editor.file.target = target;
                        // **and the file it was decoded from no longer is**:
                        // what that one's header said goes with it
                        editor.file.decoded_from = None;
                        editor.file.said = Default::default();
                        editor.file.saved_as(written);
                        editor.file.saved_revision = revision;
                        let object = Object {
                            member: delta.target.member,
                            id: delta.target.object,
                        };
                        (services.histories).mark_saved(object, editor.file.revision == revision);
                    }
                    Change::Written {
                        target,
                        frames,
                        channels,
                        rate,
                    } => {
                        delta.outcome.written = Some(json!({"path": target,
                            "frames": frames, "channels": channels, "rate": rate,
                            "version": delta.outcome.version}));
                    }
                    Change::Analyzed { to, revision } => {
                        let read = clausters_core::analysis::statistics::Report::read(&to);
                        let reason = match read {
                            Ok(report) => {
                                delta.outcome.written =
                                    Some(json!({"statistics": report.to_json()}));
                                editor.file.statistics = Some((revision, report));
                                None
                            }
                            Err(why) => Some(why),
                        };
                        // the inspector shows them, the file in focus being
                        // the one measured
                        delta.outcome.answer = Some(conversation::answer(
                            0,
                            delta.outcome.version,
                            reason,
                            editor.inspector_corrections(),
                        ));
                    }
                    Change::Measured(measured) => {
                        let reason = editor.land_level(measured, &mut delta.outcome).err();
                        delta.outcome.answer = Some(conversation::answer(
                            0,
                            delta.outcome.version,
                            reason,
                            Vec::new(),
                        ));
                    }
                    Change::Isolated(isolated) => {
                        let reason = editor.land_alone(*isolated, &mut delta.outcome).err();
                        delta.outcome.answer = Some(conversation::answer(
                            0,
                            delta.outcome.version,
                            reason,
                            Vec::new(),
                        ));
                    }
                }
                editor.file.dirty = editor.file.revision != editor.file.saved_revision;
                true
            })
            .unwrap_or(false);
        if visible && applied {
            self.window_state
                .conversation
                .applied(delta.outcome.version);
        }
        if !visible {
            delta.outcome.answer = None;
            delta.outcome.restructure = false;
            delta.outcome.locate = None;
            delta.outcome.selection = None;
            delta.outcome.cue = None;
            delta.outcome.follow = None;
            delta.outcome.layers = None;
        }
        if applied && let Some(raw) = delta.outcome.clipboard.as_ref() {
            let doc = Clipboard::parse(raw);
            match services.clipboard.publish(
                &mut services.resources,
                doc,
                delta.target.server,
                delta.target.member,
            ) {
                Ok(document) => {
                    delta.outcome.clipboard = Some(document);
                    delta.outcome.clipboard_ready = true;
                }
                Err(reason) => {
                    delta.outcome.answer =
                        Some(conversation::answer(0, 0, Some(reason), Vec::new()))
                }
            }
        }
        let current_view = self.focused_file() == delta.target.object && self.window_state.active;
        if applied && current_view {
            // Project current state into the currently composed widgets. Even
            // the original binding may have changed its optional lanes while
            // I/O was pending. A recreated binding gets a new state push.
            let seq = if visible {
                match delta.outcome.answer {
                    Some(Answer::Ack { seq, .. } | Answer::Push { seq, .. }) => seq,
                    _ => 0,
                }
            } else {
                0
            };
            let reason = match &delta.outcome.answer {
                Some(Answer::Ack { reason, .. } | Answer::Push { reason, .. }) if visible => {
                    reason.clone()
                }
                _ => None,
            };
            let mut corrections = self.reread();
            corrections.extend(self.envelope_corrections());
            corrections.extend(self.marker_corrections());
            corrections.extend(self.focus_corrections());
            corrections.extend(self.pane_correction());
            // the list names each file as it is now: a save may have named it
            corrections.extend(self.files_corrections());
            delta.outcome.answer = Some(conversation::answer(seq, 0, reason, corrections));
        }
        delta.outcome.prepared_complete = true;
        // what waited for this save goes on, over what it wrote
        if applied && delta.outcome.saved.is_some() {
            let (reason, shown) = self.after_save(&mut delta.outcome);
            if reason.is_some() || !shown.is_empty() {
                let seq = match delta.outcome.answer {
                    Some(Answer::Ack { seq, .. } | Answer::Push { seq, .. }) => seq,
                    _ => 0,
                };
                let mut corrections = match delta.outcome.answer.take() {
                    Some(Answer::Push { corrections, .. }) => corrections,
                    _ => Vec::new(),
                };
                corrections.extend(shown);
                delta.outcome.answer = Some(conversation::answer(seq, 0, reason, corrections));
            }
        }
        if applied && delta.outcome.changed && self.window_state.active {
            delta.outcome.playback_update = self
                .over_file(delta.target.object, |editor| editor.playback_file())
                .flatten()
                .map(|file| PlaybackUpdate {
                    file,
                    publish: current_view,
                });
        }
        Completion {
            committed: applied,
            outcome: delta.outcome,
            recovery: Vec::new(),
            returned: Vec::new(),
        }
    }

    fn abort(
        &mut self,
        delta: Commit,
        result: OperationResult,
        _completed_batches: usize,
        _services: &mut Services,
    ) -> Completion {
        let reason = match result {
            OperationResult::Failed(reason) => reason,
            OperationResult::Cancelled => "the operation was cancelled".into(),
            OperationResult::Success => unreachable!(),
        };
        let mut outcome = Outcome::default();
        self.save_refused();
        if self.focused_file() == delta.target.object
            && self.window_state.binding_generation == delta.binding
        {
            let seq = match delta.outcome.answer {
                Some(Answer::Ack { seq, .. } | Answer::Push { seq, .. }) => seq,
                _ => 0,
            };
            let corrections = self.reread();
            outcome.answer = Some(conversation::answer(seq, 0, Some(reason), corrections));
        }
        // nothing was published: the list is what it was, and the files a
        // failed batch wrote are its scratch, which the caller deletes
        Completion {
            committed: false,
            outcome,
            recovery: Vec::new(),
            returned: Vec::new(),
        }
    }
}

fn record_into(
    histories: &mut crate::application::histories::Histories,
    structure: clausters_document::history::StructureId,
    record: &Record,
) {
    use clausters_document::history::{Entry, Step as HistoryStep};
    let mut entry: Option<Entry> = None;
    for leg in &record.legs {
        let Ok(forward) = serde_json::from_value::<HistoryStep>(leg.forward.clone()) else {
            continue;
        };
        let next = match entry.take() {
            Some(entry) => entry.and(structure, forward, Opaque(leg.backward.clone())),
            None => Entry::new(
                record.label.clone(),
                structure,
                forward,
                Opaque(leg.backward.clone()),
            ),
        };
        let next = if leg.key.is_empty() {
            next
        } else {
            next.keyed(leg.key.clone())
        };
        entry = Some(next.holding(
            leg.holds_forward.iter().copied().map(SourceId),
            leg.holds_backward.iter().copied().map(SourceId),
        ));
    }
    if let Some(entry) = entry {
        histories.record(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::{histories::Object, operations::Ticket};
    #[derive(Default)]
    struct Harness {
        shared: crate::application::services::Services,
        operations: crate::application::operations::Operations<Commit>,
    }
    fn endpoint() -> ServerInstance {
        ServerInstance {
            connection: 1,
            generation: 1,
        }
    }
    fn request(command: Command) -> Request {
        Request {
            member: 0,
            server: endpoint(),
            command,
            version: 1,
            seq: 0,
        }
    }
    fn editor() -> AudioEditor {
        let mut editor=super::super::new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":100,"channels":1,"rate":48000}"#).unwrap();
        editor.window(17, None);
        editor
    }
    fn begin(editor: &mut AudioEditor, services: &mut Harness, command: Command) -> Ticket {
        editor.sync_resources(0, endpoint(), &mut services.shared);
        let operation = editor.prepare(request(command), &services.shared).unwrap();
        services
            .operations
            .prepare(&mut services.shared.resources, operation)
            .unwrap()
    }
    fn finish(
        editor: &mut AudioEditor,
        services: &mut Harness,
        ticket: Ticket,
        result: OperationResult,
    ) -> Completion {
        loop {
            // work with nothing to carry out is ready at once
            let Some((batch, _)) = services.operations.next(ticket) else {
                let finished = services.operations.finish_ready(ticket).unwrap();
                return services
                    .operations
                    .finish(editor, &mut services.shared, finished);
            };
            if let Some(finished) = services.operations.complete(
                &services.shared.resources,
                ticket,
                batch,
                result.clone(),
            ) {
                let completion = services
                    .operations
                    .finish(editor, &mut services.shared, finished);
                if !completion.committed {
                    assert!(
                        services
                            .operations
                            .finish_abort(&mut services.shared.resources, ticket)
                    );
                }
                return completion;
            }
        }
    }
    fn opened() -> (AudioEditor, Harness) {
        let mut editor = editor();
        let mut services = Harness::default();
        services.shared.histories.join(
            Object {
                member: 0,
                id: editor.focused_file(),
            },
            "take",
            "samples",
        );
        let before = editor.file.contents.clone();
        let ticket = begin(&mut editor, &mut services, Command::Open);
        assert_eq!(
            editor.file.contents, before,
            "preparation publishes nothing"
        );
        assert!(finish(&mut editor, &mut services, ticket, OperationResult::Success).committed);
        (editor, services)
    }
    fn stroke() -> Command {
        Command::Edit(Event {
            addr: "/gui_event".into(),
            args: vec![
                json!(17),
                json!(1),
                json!(0),
                json!("draw"),
                json!(0),
                json!(10),
                json!([0.5]),
                json!([0.0]),
            ],
        })
    }

    #[test]
    fn gesture_commands_leave_navigation_and_dialog_setup_out_of_operations() {
        let mut editor = editor();
        editor.window_state.window = Some(17);
        let Command::Edit(mut event) = stroke() else {
            unreachable!()
        };
        assert!(matches!(editor.command_for(&event), Some(Command::Edit(_))));
        event.args[3] = json!(crate::turn::MENU);
        // the process in hand is applied, and with none there is no operation
        event.args[4] = json!("apply");
        assert!(editor.command_for(&event).is_none());
        editor.window_state.processes_visible = true;
        editor.window_state.processes = vec![clausters_document::multitrack::Effect::new(1, "x")];
        assert!(matches!(
            editor.command_for(&event),
            Some(Command::Process(_))
        ));
        event.args[4] = json!("save");
        assert!(matches!(
            editor.command_for(&event),
            Some(Command::WindowSave(_))
        ));
        for tag in ["locate", "selection", "view_both", "save_as", "unknown"] {
            event.args[4] = json!(tag);
            assert!(editor.command_for(&event).is_none(), "{tag}");
        }
        event.args.clear();
        assert!(editor.command_for(&event).is_none());
    }

    /// **An applied curve is put away as the render lands**: the change is
    /// prepared on a draft, so what the apply leaves of the view (the hand
    /// back on the samples, the curve hidden) is carried by the change and
    /// taken when it commits, not lost with the draft.
    #[test]
    fn an_applied_envelope_is_put_away_when_it_commits() {
        // applied, or cancelled: either leaves the take with no curve over it
        for apply in [Command::ApplyGain, Command::ResetGain { cancel: true }] {
            let (mut editor, mut services) = opened();
            editor.ensure_envelope();
            editor.file.contents.automation[0].visible = true;
            editor.file.presentation.edit_layer = "points".into();
            let ticket = begin(
                &mut editor,
                &mut services,
                Command::GainEnvelope(vec![0.0, 0.0, 1.0, 0.0, 0.001, 1.0, 1.0, 0.0]),
            );
            assert!(finish(&mut editor, &mut services, ticket, OperationResult::Success).committed);
            let ticket = begin(&mut editor, &mut services, apply);
            assert_eq!(editor.file.presentation.edit_layer, "points", "not yet");
            assert!(finish(&mut editor, &mut services, ticket, OperationResult::Success).committed);
            assert_eq!(editor.file.presentation.edit_layer, "take");
            assert!(!editor.file.contents.automation[0].visible);
            assert!(super::super::envelope::flat(&editor.file));
        }
    }

    #[test]
    fn pending_edits_and_restores_keep_current_curve_visibility() {
        let (mut editor, mut services) = opened();
        editor.ensure_envelope();
        for visible in [true, false] {
            let previous = editor.file.contents.payload();
            let ticket = begin(&mut editor, &mut services, stroke());
            editor.file.contents.automation[0].visible = visible;
            assert!(finish(&mut editor, &mut services, ticket, OperationResult::Success).committed);
            assert_eq!(editor.file.contents.automation[0].visible, visible);
            let ticket = begin(&mut editor, &mut services, Command::Restore(previous));
            editor.file.contents.automation[0].visible = !visible;
            assert!(finish(&mut editor, &mut services, ticket, OperationResult::Success).committed);
            assert_eq!(editor.file.contents.automation[0].visible, !visible);
        }
    }

    /// **A history step keeps what the hand placed on the take**: a restore
    /// to a take shorter than where the cursor and a selection stood puts
    /// them at its end, where a paste at the cursor used to land past it.
    #[test]
    fn a_restore_that_shortens_the_take_keeps_the_cursor_on_it() {
        let (mut editor, mut services) = opened();
        let length = editor.length();
        assert!(length > 1, "{length}");
        let previous = editor.file.contents.payload();
        editor.file.presentation.cursor = length + 1_000;
        editor.file.presentation.selection = Some((length / 2, length + 500));
        let ticket = begin(&mut editor, &mut services, Command::Restore(previous));
        assert!(finish(&mut editor, &mut services, ticket, OperationResult::Success).committed);
        assert_eq!(editor.file.presentation.cursor, length);
        assert_eq!(
            editor.file.presentation.selection,
            Some((length / 2, length))
        );
    }

    #[test]
    fn sample_edits_publish_contents_and_history_only_after_success() {
        let (mut editor, mut services) = opened();
        let before = editor.file.contents.clone();
        let ticket = begin(&mut editor, &mut services, stroke());
        assert_eq!(editor.file.contents, before);
        assert!(!services.shared.histories.can_undo());
        assert!(services.shared.resources.collect().is_empty());
        let failed = finish(
            &mut editor,
            &mut services,
            ticket,
            OperationResult::Failed("allocation refused".into()),
        );
        assert!(!failed.committed);
        assert_eq!(editor.file.contents, before);
        assert!(!services.shared.histories.can_undo());
        assert!(
            services.shared.resources.collect().is_empty(),
            "a render reserves no buffer, so a failed one releases none"
        );
        let ticket = begin(&mut editor, &mut services, stroke());
        assert!(finish(&mut editor, &mut services, ticket, OperationResult::Success).committed);
        assert_ne!(editor.file.contents, before);
        assert!(services.shared.histories.can_undo());
    }

    #[test]
    fn a_save_over_the_read_file_holds_it_and_an_undo_to_a_save_is_clean() {
        let (mut editor, mut services) = opened();
        let edit = begin(&mut editor, &mut services, stroke());
        finish(&mut editor, &mut services, edit, OperationResult::Success);
        assert!(editor.file.dirty);
        // a save over the file the list reads moves it, and holds the file
        // until it lands: an edit waits for it
        let over = begin(
            &mut editor,
            &mut services,
            Command::Save {
                target: None,
                written: FileFormat::of("float"),
            },
        );
        let during = editor
            .prepare(request(stroke()), &services.shared)
            .map(|plan| {
                services
                    .operations
                    .prepare(&mut services.shared.resources, plan)
            });
        assert!(
            matches!(during, Ok(Err(_))),
            "an edit during the save waits"
        );
        assert!(finish(&mut editor, &mut services, over, OperationResult::Success).committed);
        assert_eq!(editor.target(), "/in/take1.wav");
        let edit = begin(&mut editor, &mut services, stroke());
        finish(&mut editor, &mut services, edit, OperationResult::Success);
        // a save elsewhere reads only files that never change: an edit
        // need not wait
        let ticket = begin(
            &mut editor,
            &mut services,
            Command::Save {
                target: Some("saved.wav".into()),
                written: FileFormat::of("float"),
            },
        );
        let during = editor
            .prepare(request(stroke()), &services.shared)
            .map(|plan| {
                services
                    .operations
                    .prepare(&mut services.shared.resources, plan)
            });
        let Ok(Ok(edit)) = during else {
            panic!("an edit during a save elsewhere starts");
        };
        finish(&mut editor, &mut services, edit, OperationResult::Success);
        assert!(finish(&mut editor, &mut services, ticket, OperationResult::Success).committed);
        assert_eq!(editor.target(), "saved.wav");
        assert!(editor.file.dirty, "the edit is newer than what was saved");
        let undo = services
            .shared
            .histories
            .peek_walk(clausters_document::history::Direction::Undo)
            .unwrap();
        let payload = undo.legs[0].1.last().unwrap().clone();
        let restore = begin(&mut editor, &mut services, Command::Restore(payload));
        finish(
            &mut editor,
            &mut services,
            restore,
            OperationResult::Success,
        );
        services
            .shared
            .histories
            .walk(clausters_document::history::Direction::Undo)
            .unwrap();
        assert!(
            !editor.file.dirty,
            "undo to the saved content identity is clean"
        );
        let edit = begin(&mut editor, &mut services, stroke());
        finish(&mut editor, &mut services, edit, OperationResult::Success);
        let ticket = begin(
            &mut editor,
            &mut services,
            Command::Save {
                target: Some("failed.wav".into()),
                written: FileFormat::of("float"),
            },
        );
        assert!(
            !finish(
                &mut editor,
                &mut services,
                ticket,
                OperationResult::Failed("quota".into())
            )
            .committed
        );
        assert_eq!(editor.target(), "saved.wav");
        assert!(editor.file.dirty);
    }

    /// **A save over the file this editor reads is no change on disk**: the
    /// look after it finds the file as it wrote it, and a change after it is
    /// said. A script's save, which asks nothing, is refused over a file
    /// another program changed, and one that names the path writes.
    #[test]
    fn a_save_over_the_read_file_is_not_told_as_changed_on_disk() {
        let dir = std::env::temp_dir().join(format!("clausters-audio-disk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("take1.wav");
        let at = path.to_str().unwrap().to_string();
        std::fs::write(&path, b"as read").unwrap();
        let opened = json!({"path": at, "workspace": "/work", "frames": 100, "channels": 1,
            "rate": 48000});
        let mut editor = super::super::new_json(&opened.to_string()).unwrap();
        editor.window(17, None);
        let mut services = Harness::default();
        let save = || Command::Save {
            target: None,
            written: FileFormat::of("float"),
        };
        let ticket = begin(&mut editor, &mut services, save());
        // what the store writes, before it is confirmed
        std::fs::write(&path, b"as saved").unwrap();
        assert!(finish(&mut editor, &mut services, ticket, OperationResult::Success).committed);
        let told = |editor: &mut AudioEditor| {
            let found = crate::on_disk::news(editor.on_disk().into_iter());
            crate::on_disk::back(found, false, |_| true).said
        };
        assert_eq!(told(&mut editor), None, "the save's own change");
        std::fs::write(&path, b"another program's").unwrap();
        assert_eq!(
            told(&mut editor).as_deref(),
            Some("take1.wav changed on disk")
        );
        let mut harness = Harness::default();
        let refused = editor.prepare(request(save()), &harness.shared);
        assert!(refused.unwrap_err().contains("another program"));
        let named = Command::Save {
            target: Some(at.clone()),
            written: FileFormat::of("float"),
        };
        let ticket = begin(&mut editor, &mut harness, named);
        assert!(finish(&mut editor, &mut harness, ticket, OperationResult::Success).committed);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_recreated_view_gets_a_fresh_push_without_the_original_gesture_receipt() {
        let (mut editor, mut services) = opened();
        editor.window_state.lane = Some(18);
        editor.file.presentation.views = Views::Stacked;
        editor.sync_resources(0, endpoint(), &mut services.shared);
        let mut request = request(stroke());
        request.seq = 77;
        let plan = editor.prepare(request, &services.shared).unwrap();
        let ticket = services
            .operations
            .prepare(&mut services.shared.resources, plan)
            .unwrap();
        editor.window_state.binding_generation += 1;
        editor.file.presentation.views = Views::Waveform;
        let completion = finish(&mut editor, &mut services, ticket, OperationResult::Success);
        let Some(Answer::Push {
            seq, corrections, ..
        }) = completion.outcome.answer
        else {
            panic!("fresh state push");
        };
        assert_eq!(seq, 0);
        assert!(corrections.iter().all(|correction| correction.widget != 18));
        assert!(completion.outcome.playback_update.unwrap().publish);
        assert!(!completion.outcome.restructure);
    }

    #[test]
    fn a_delayed_save_reports_the_original_snapshots_destination_and_shape() {
        let (mut editor, mut services) = opened();
        let original = editor.focused_file();
        let ticket = begin(
            &mut editor,
            &mut services,
            Command::Save {
                target: Some("/out/kept.wav".into()),
                written: FileFormat::of("float"),
            },
        );
        editor.add_file(super::super::new_json(r#"{"path":"/in/take50.wav","workspace":"/work","frames":200,"channels":2,"rate":44100}"#).unwrap());
        let focused = editor.focused_file();
        let completion = finish(&mut editor, &mut services, ticket, OperationResult::Success);
        assert!(completion.committed);
        assert_eq!(
            completion.outcome.saved.unwrap(),
            json!({"path":"/out/kept.wav","frames":100,"channels":1,"rate":48000.0})
        );
        assert_eq!(editor.focused_file(), focused);
        assert_eq!(editor.target(), "/in/take50.wav");
        editor.focus_file(original).unwrap();
        assert_eq!(editor.target(), "/out/kept.wav");
    }

    #[test]
    fn late_commit_targets_the_original_file_without_rebinding_the_view() {
        let (mut editor, mut services) = opened();
        let original = editor.focused_file();
        let ticket = begin(&mut editor, &mut services, stroke());
        editor.add_file(
            super::super::new_json(r#"{"path":"/in/take50.wav","workspace":"/work","frames":200}"#)
                .unwrap(),
        );
        let focused = editor.focused_file();
        let completion = finish(&mut editor, &mut services, ticket, OperationResult::Success);
        assert!(completion.committed);
        assert!(completion.outcome.answer.is_none());
        assert_eq!(editor.focused_file(), focused);
        assert_eq!(editor.length(), 200);
        editor.focus_file(original).unwrap();
        assert!(editor.file.dirty);
        assert!(services.shared.histories.can_undo());
    }

    #[test]
    fn strokes_over_two_files_render_together_and_land_in_either_order() {
        let (mut editor, mut services) = opened();
        let first = editor.focused_file();
        let held = begin(&mut editor, &mut services, stroke());
        editor.add_file(
            super::super::new_json(r#"{"path":"/in/take50.wav","workspace":"/work","frames":200}"#)
                .unwrap(),
        );
        let second = editor.focused_file();
        let opened = begin(&mut editor, &mut services, Command::Open);
        assert!(finish(&mut editor, &mut services, opened, OperationResult::Success).committed);
        let other = begin(&mut editor, &mut services, stroke());
        // both renders are out at once; the second lands first
        let (_, first_batch) = services.operations.next(held).unwrap();
        let (_, second_batch) = services.operations.next(other).unwrap();
        for batch in [&first_batch, &second_batch] {
            assert!(batch.steps.iter().any(|s| matches!(s, Step::Render(_))));
        }
        for ticket in [other, held] {
            let finished = services
                .operations
                .complete(
                    &services.shared.resources,
                    ticket,
                    0,
                    OperationResult::Success,
                )
                .expect("one batch");
            assert!(
                services
                    .operations
                    .finish(&mut editor, &mut services.shared, finished)
                    .committed
            );
        }
        assert_eq!(editor.focused_file(), second, "the view stays where it was");
        for file in [first, second] {
            editor.focus_file(file).unwrap();
            assert!(editor.file.dirty, "each file holds its own stroke");
        }
    }
}
