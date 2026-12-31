//! **An audio member's operations**: prepared, handed out a batch at a time
//! and completed through the context's typed calls ([`Editing::audio_operation`]),
//! which its coordinator makes; the JSON door only reads a request into one
//! and writes its answer out.
use super::*;
use crate::application::operations::{Batch, Prepared};
use crate::application::runtime::{Control, Dispatch, Echo, PendingWalk, Protocol};
use crate::application::{
    operations::{Result as OperationResult, Ticket},
    services::Application,
};
use crate::kinds::FileFormat;
use audio::operations::{Command, Request};

/// **One call of an audio member's operations**: one prepared from its
/// command, or a control of one under way.
pub(crate) enum OperationCall {
    /// An operation of member `member`, from `command`.
    Prepare {
        member: MemberId,
        command: AudioCommand,
    },
    /// A batch settled, a repair asked for, a cancel.
    Control(Control),
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum PrepareCall {
    Prepare {
        member: MemberId,
        command: AudioCommand,
    },
}

/// **What an audio member's operation is asked to do.**
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum AudioCommand {
    Open,
    Save {
        path: Option<String>,
        #[serde(flatten)]
        written: FileFormat,
    },
    Write {
        path: String,
        #[serde(flatten)]
        written: FileFormat,
    },
    Analyze,
    /// The region selected rendered alone, to be heard.
    HearRegion,
    /// The region selected measured alone.
    MeasureRegion,
    Edit {
        event: Event,
    },
    Restore {
        payload: Value,
    },
}

/// The ids an operation's repair hands back, once its recovery settled.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Returned {
    pub member: u32,
    pub server: ServerInstance,
    pub buffers: Vec<i64>,
}

/// **What an audio operation's call answers**: the protocol's answer, and
/// what the audio member's own end adds to it -- the outcome it committed
/// or refused with, where a save wrote, the history step it took, and the
/// takes it let go of.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Operated {
    #[serde(flatten)]
    pub protocol: Protocol,
    /// A repair settled: the refusal is answered now.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub repaired: bool,
    /// The member's outcome.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<audio::Outcome>,
    /// Where a save wrote, or the file's own target.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination: Option<Value>,
    /// Steps that put a committed operation's server back as it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery: Option<Batch>,
    /// The history step a walk took.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stepped: Option<Stepped>,
    /// The ids a repair handed back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub returned: Option<Returned>,
    /// The takes nothing reaches any more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freed: Option<Vec<Freed>>,
    /// The other members whose takes read a file a save moved.
    #[serde(skip)]
    pub moved: Vec<MemberId>,
}

impl Operated {
    fn error(error: impl Into<String>) -> Operated {
        Operated {
            protocol: Protocol {
                error: Some(error.into()),
                ..Protocol::default()
            },
            ..Operated::default()
        }
    }

    fn protocol(protocol: Protocol) -> Operated {
        Operated {
            protocol,
            ..Operated::default()
        }
    }

    /// The batch a prepared operation hands out first.
    pub(crate) fn prepared(prepared: Prepared) -> Operated {
        Operated::protocol(Protocol {
            batch: Some(prepared),
            ..Protocol::default()
        })
    }
}

impl Editing {
    pub(super) fn prepare_audio(
        &mut self,
        member: MemberId,
        command: Command,
        seq: i64,
    ) -> Result<Ticket, String> {
        self.select_member(member);
        self.sync_resources();
        let seat = self
            .seats
            .get_mut(member as usize)
            .ok_or("the operation member is not open")?;
        let Member::Audio(editor) = &mut seat.member else {
            return Err("the member is not an audio application".into());
        };
        let object = match &command {
            Command::Continue(next) => Some(next.file),
            _ => None,
        };
        // **A file is not edited while it plays**, its markers aside
        let edits = command.edits_samples();
        let file = object.unwrap_or_else(|| editor.focused_file());
        if edits && self.audio_plays(member, file) {
            return Err(crate::audio::editor::PLAYING.into());
        }
        // **A save writes over no file another window has open**, and over
        // one another take reads only once that take reads it elsewhere
        if matches!(
            command,
            Command::Save { .. } | Command::WindowSave(_) | Command::Write { .. }
        ) {
            self.shared.set_elsewhere(self.elsewhere(member, file));
        }
        let seat = &mut self.seats[member as usize];
        let Member::Audio(editor) = &mut seat.member else {
            unreachable!("checked above");
        };
        let request = Request {
            member,
            server: seat.server,
            command,
            version: self.version,
            seq,
        };
        let runtime = &mut self.audio_runtime;
        let services = &mut self.services;
        if let Some(object) = object {
            editor
                .over_file(object, |editor| runtime.prepare(editor, services, request))
                .ok_or("the original operation object is closed")?
        } else {
            runtime.prepare(editor.as_ref(), services, request)
        }
    }

    /// **A file added to audio member `member`**: `request` is the file's
    /// shape and path, as its header was read. Answers the operation that
    /// opens it, or why it cannot be, with the takes the refusal let go of.
    pub(crate) fn add_audio_file(
        &mut self,
        member: MemberId,
        request: &Value,
    ) -> Result<Operated, (String, Vec<Freed>)> {
        let request = match self.member(member) {
            Some(Member::Audio(editor)) => editor.with_folder(request),
            _ => request.clone(),
        };
        let mut file = audio::new_json(&request.to_string()).map_err(|e| (e, Vec::new()))?;
        file.prefer_file(&self.preferences, &request);
        match self.prepare_audio(member, Command::AddFile(Box::new(file)), 0) {
            Ok(ticket) => Ok(self.audio_next(ticket)),
            Err(error) => Err((error, self.release())),
        }
    }

    /// [`Self::add_audio_file`], as the door answers it.
    pub(super) fn prepare_add_file(&mut self, member: MemberId, request: &Value) -> Value {
        match self.add_audio_file(member, request) {
            Ok(operated) => json!({"turn":"route", "operation": to_value(&operated)}),
            Err((error, freed)) => json!({"error":error,"freed":freed}),
        }
    }

    fn decode_audio_event(&mut self, member: MemberId, event: &Event) -> Option<Command> {
        let Member::Audio(editor) = self.member(member)? else {
            return None;
        };
        editor.command_for(event)
    }

    pub(super) fn prepare_audio_event(
        &mut self,
        member: MemberId,
        event: &Event,
    ) -> Option<Turned> {
        let mut command = self.decode_audio_event(member, event)?;
        if let Command::Process(process) = command {
            let processes = self.as_heard(member, process.processes);
            command = Command::Process(Box::new(self.audio_process(processes)));
        }
        let saves = matches!(command, Command::WindowSave(_));
        let mut turned = self.prepare_audio_turn(member, command, event.args.get(1).map_or(0, int));
        if saves
            && let Outcome::Audio(outcome) = &mut turned.outcome
            && outcome.operation.is_some()
            && let Some(Member::Audio(editor)) = self.member_mut(member)
        {
            outcome.answer = Some(clausters_editing::conversation::answer(
                0,
                0,
                None,
                editor.save_form_answered(),
            ));
        }
        Some(turned)
    }

    pub(super) fn prepare_audio_action(
        &mut self,
        member: MemberId,
        request: &Value,
    ) -> Option<Turned> {
        let Member::Audio(editor) = self.member(member)? else {
            return None;
        };
        // **a gesture a script asks for** is the hand's own event
        match editor.script_gesture(request, self.version) {
            Some(Ok(event)) => {
                let command = editor.command_for(&event)?;
                return Some(self.prepare_audio_turn(member, command, 0));
            }
            Some(Err(reason)) => return Some(self.refused_audio_turn(member, reason)),
            None => {}
        }
        let command = match request["verb"].as_str()? {
            "setautomation" => Command::GainEnvelope(
                request["points"]
                    .as_array()?
                    .iter()
                    .map(|point| point.as_f64().unwrap_or(f64::NAN))
                    .collect(),
            ),
            "apply_envelope" => Command::ApplyGain,
            // **the process in hand**, applied or reset; with nothing to do
            // it is the editor's to refuse
            verb @ ("apply" | "reset_process" | "cancel_process") => {
                match editor.in_hand_command(verb)? {
                    Command::Process(process) => {
                        let processes = self.as_heard(member, process.processes);
                        Command::Process(Box::new(self.audio_process(processes)))
                    }
                    command => command,
                }
            }
            "setmarkers" => Command::Markers(request.clone()),
            // **a list of effects rendered over the take**, the defs they
            // name as the engine holds them and its store keeps them
            "process" => {
                let processes: Vec<clausters_document::multitrack::Effect> = match &request["processes"]
                {
                    Value::Null => self.audio(member)?.processes().to_vec(),
                    list => serde_json::from_value(list.clone()).ok()?,
                };
                Command::Process(Box::new(self.audio_process(processes)))
            }
            // **the selection's level**: raised or lowered by `db`, or to
            // where its loudest sample is at `db`
            "gain" => Command::Continue(editor.goes_on("gain", vec![request["db"].clone()])),
            "normalize" => Command::Normalize(request["db"].as_f64().unwrap_or(0.0)),
            // **the take's channels**: a stereo one's swapped, all of them in
            // one, or each made of the ones `matrix` says
            "swap_channels" | "to_mono" => {
                Command::Continue(editor.goes_on(request["verb"].as_str()?, Vec::new()))
            }
            "channel_matrix" => {
                let matrix = vec![request["matrix"].clone()];
                Command::Continue(editor.goes_on("channel_matrix", matrix))
            }
            // the take at another sample rate, and in another bit depth
            "resample" => {
                Command::Continue(editor.goes_on("resample", vec![request["rate"].clone()]))
            }
            "convert_bit_depth" => {
                let chosen = vec![request["format"].clone(), request["dither"].clone()];
                Command::Continue(editor.goes_on("convert_bit_depth", chosen))
            }
            "continue" => Command::Continue(serde_json::from_value(request.clone()).ok()?),
            _ => return None,
        };
        Some(self.prepare_audio_turn(member, command, request["seq"].as_i64().unwrap_or(0)))
    }

    /// **The list in hand as it is heard**: each plugin in the state the
    /// node that plays it is in now, which its own editor moved.
    fn as_heard(
        &mut self,
        member: MemberId,
        mut processes: Vec<clausters_document::multitrack::Effect>,
    ) -> Vec<clausters_document::multitrack::Effect> {
        let nodes = match self.audio(member) {
            Some(editor) => editor.heard_nodes().to_vec(),
            None => Vec::new(),
        };
        let Some(engine) = self.engine.as_mut() else {
            return processes;
        };
        for effect in processes.iter_mut().filter(|e| e.plugin.is_some()) {
            let node = nodes.iter().find(|(id, _)| *id == effect.id);
            if let Some(state) = node.and_then(|(_, node)| engine.plugin_state(*node).ok()) {
                effect.state = Some(Value::from(state));
            }
        }
        processes
    }

    /// **A list of effects as the take's process renders it**: the defs
    /// they name read from the engine, and the sends of the ones its store
    /// keeps.
    pub(super) fn audio_process(
        &mut self,
        processes: Vec<clausters_document::multitrack::Effect>,
    ) -> crate::audio::editor::process::Process {
        let mut named: Vec<String> = processes.iter().map(|e| e.def.clone()).collect();
        named.sort();
        named.dedup();
        let (defs, sends) = match self.engine.as_mut() {
            Some(engine) if !named.is_empty() => {
                engine.read_defs(Some(&named));
                (
                    super::multitrack_runs::effect_defs(&engine.defs()),
                    engine.def_sends(&named).0,
                )
            }
            _ => Default::default(),
        };
        crate::audio::editor::process::Process {
            processes,
            defs,
            sends,
        }
    }

    /// **The catalog an audio member's processes' panel browses**, read
    /// from the engine's def store as the panel opens.
    pub(crate) fn audio_catalog(&mut self, member: MemberId) {
        if self
            .audio_mut(member)
            .is_some_and(AudioEditor::wants_catalog)
        {
            self.read_audio_catalog(member);
        }
    }

    /// [`Self::audio_catalog`], whether or not the panel waits for it.
    pub(super) fn read_audio_catalog(&mut self, member: MemberId) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        engine.read_defs(None);
        let (catalog, presets) = (engine.defs(), engine.presets());
        if let Some(editor) = self.audio_mut(member) {
            editor.set_catalog(catalog);
            editor.set_presets(presets);
        }
    }

    /// **What reads or gives an effect's settings whole is about to be
    /// answered**: the presets as they are kept now, and each plugin in hand
    /// in the state the node that plays it is in.
    pub(super) fn audio_settings_read(&mut self, member: MemberId) {
        let Some(editor) = self.audio(member) else {
            return;
        };
        let processes = editor.processes().to_vec();
        let heard = self.as_heard(member, processes);
        if let Some(editor) = self.audio_mut(member) {
            editor.set_heard_states(heard);
        }
        self.read_audio_catalog(member);
    }

    /// **The edit that waited, prepared** once what it waited for is made.
    pub(super) fn prepare_continued(
        &mut self,
        member: MemberId,
        next: &audio::Continued,
    ) -> Turned {
        let command = match next.gesture.as_str() {
            "normalize" => {
                Command::Normalize(next.values.first().and_then(Value::as_f64).unwrap_or(0.0))
            }
            _ => Command::Continue(next.clone()),
        };
        self.prepare_audio_turn(member, command, next.seq)
    }

    fn prepare_audio_turn(&mut self, member: MemberId, command: Command, seq: i64) -> Turned {
        let prepared = self.prepare_audio(member, command, seq);
        self.audio_turn(member, prepared, seq)
    }

    /// **A request refused before anything was prepared**, answered as a
    /// refused operation is.
    fn refused_audio_turn(&mut self, member: MemberId, reason: String) -> Turned {
        self.audio_turn(member, Err(reason), 0)
    }

    /// What an operation prepared, or refused, comes to as a turn.
    fn audio_turn(
        &mut self,
        member: MemberId,
        prepared: Result<Ticket, String>,
        seq: i64,
    ) -> Turned {
        let version = self.version;
        let outcome = match prepared {
            Ok(ticket) => {
                if let Some((batch, work)) = self.audio_runtime.operations.next(ticket) {
                    let changed = self
                        .audio_runtime
                        .operations
                        .operation(ticket)
                        .is_some_and(|operation| operation.commit.changes_contents());
                    audio::Outcome {
                        turn: Kind::Route,
                        changed,
                        version,
                        operation: Some(crate::application::operations::Prepared {
                            member: work.member,
                            ticket,
                            batch,
                            server: work.server,
                            steps: work.steps,
                        }),
                        ..Default::default()
                    }
                } else if let Some(finished) = self.audio_runtime.operations.finish_ready(ticket) {
                    let Member::Audio(editor) = &mut self.seats[member as usize].member else {
                        unreachable!()
                    };
                    self.audio_runtime
                        .finish_turn(
                            editor.as_mut(),
                            &mut self.services,
                            finished,
                            &mut self.version,
                        )
                        .outcome
                } else {
                    unreachable!("a new operation has a batch or an immediate result");
                }
            }
            Err(reason) => audio::Outcome {
                turn: Kind::Route,
                version,
                answer: Some(clausters_editing::conversation::answer(
                    seq,
                    version,
                    Some(reason),
                    Vec::new(),
                )),
                ..Default::default()
            },
        };
        let version = self.version;
        let freed = if outcome.operation.is_none() {
            self.release()
        } else {
            Vec::new()
        };
        Turned {
            outcome: Outcome::Audio(Box::new(outcome)),
            stepped: None,
            corrections: Vec::new(),
            freed,
            version,
        }
    }

    fn audio_next(&mut self, ticket: Ticket) -> Operated {
        let dispatch = self.audio_runtime.next(ticket);
        self.dispatch_audio(dispatch)
    }

    fn dispatch_audio(
        &mut self,
        dispatch: Dispatch<audio::operations::Commit, audio::Outcome>,
    ) -> Operated {
        match dispatch {
            Dispatch::Finish(finished) => self.finish_audio(finished),
            Dispatch::Response(response) => Operated::protocol(response),
            Dispatch::Repaired(repair) => {
                let freed = self.release();
                let settled = crate::application::runtime::Runtime::<
                    audio::operations::Commit,
                    audio::Outcome,
                >::repaired_turn(repair, self.version);
                let (ticket, buffers) = settled.returned.unwrap();
                Operated {
                    protocol: settled.protocol,
                    repaired: true,
                    outcome: settled.outcome,
                    returned: Some(Returned {
                        member: ticket.target.member,
                        server: ticket.target.server,
                        buffers,
                    }),
                    freed: Some(freed),
                    ..Operated::default()
                }
            }
        }
    }

    fn finish_audio(
        &mut self,
        finished: crate::application::operations::Finished<audio::operations::Commit>,
    ) -> Operated {
        if let Some(walk) = self.audio_runtime.take_walk(finished.ticket) {
            return self.finish_audio_walk(finished, walk);
        }
        let target = finished.ticket.target;
        let Some(seat) = self.seats.get_mut(target.member as usize) else {
            return Operated::error("the operation owner is absent");
        };
        let Member::Audio(editor) = &mut seat.member else {
            return Operated::error("the operation owner is absent");
        };
        let settled = self.audio_runtime.settle_turn(
            editor.as_mut(),
            &mut self.services,
            finished,
            &mut self.version,
        );
        let Some(mut outcome) = settled.outcome else {
            return Operated::protocol(settled.protocol);
        };
        let destination = outcome.saved.clone().or_else(|| outcome.written.clone());
        let destination = destination.unwrap_or_else(|| {
            editor
                .over_file(target.object, |editor| json!({"path": editor.target()}))
                .unwrap_or(Value::Null)
        });
        if outcome.binding.is_some() {
            self.select_member(target.member);
        }
        if let Some(binding) = outcome.binding.as_mut() {
            binding["structure"] = json!(self.structure(target.member));
            binding["version"] = json!(self.version);
        }
        let moved = self.follow_moves(target.member);
        let freed = self.release();
        Operated {
            protocol: settled.protocol,
            destination: Some(destination),
            moved,
            outcome: Some(outcome),
            recovery: settled.recovery,
            freed: Some(freed),
            ..Operated::default()
        }
    }

    pub(super) fn prepare_audio_walk(&mut self, direction: Direction) -> Option<Stepped> {
        let scope = self.services.histories.selected();
        let expected = self.services.histories.peek_walk(direction)?;
        self.sync_resources();
        // An undo or a redo is refused when the file it would change is
        // the one its editor is playing.
        let playing = self.audio_playing.clone();
        let mut plans = Vec::new();
        let mut previews = Vec::new();
        for (structure, payloads) in &expected.legs {
            let payload = payloads.last()?.clone();
            for (owner, seat) in self.seats.iter_mut().enumerate() {
                let member = owner as MemberId;
                let object = self
                    .services
                    .histories
                    .object_for(member, *structure)
                    .map(|object| object.id);
                if seat.structure != *structure && object.is_none() {
                    continue;
                }
                if let Member::Audio(editor) = &mut seat.member {
                    let object = object.unwrap_or(editor.focused_file());
                    if playing.get(&member).copied() == u64::try_from(object).ok() {
                        return Some(self.refused_audio_walk(crate::audio::editor::PLAYING));
                    }
                    let request = Request {
                        member,
                        server: seat.server,
                        version: self.version,
                        seq: 0,
                        command: Command::Restore(payload.clone()),
                    };
                    let prepared =
                        editor.over_file(object, |editor| editor.prepare(request, &self.services));
                    match prepared {
                        Some(Ok(plan)) => {
                            let file = editor
                                .over_file(object, |editor| editor.playback_file())
                                .flatten();
                            previews.extend(file.map(|file| Effect::Audio {
                                member,
                                file,
                                moved: None,
                            }));
                            plans.push((member, plan));
                        }
                        _ => {
                            return Some(self.refused_audio_walk(
                                "the recorded object cannot prepare this history step",
                            ));
                        }
                    }
                }
            }
        }
        if plans.is_empty() {
            return None;
        }
        let ticket = match self.audio_runtime.prepare_walk(
            &mut self.services.resources,
            scope,
            direction,
            expected,
            plans,
        ) {
            Ok(ticket) => ticket,
            Err(reason) => return Some(self.refused_audio_walk(reason)),
        };
        // **A step with nothing to carry out lands at once**: a list put back
        // is read by the application's own reader into its engine, so the
        // walk has no batch to hand out.
        let Some((batch, work)) = self.audio_runtime.operations.next(ticket) else {
            let finished = self.audio_runtime.operations.finish_ready(ticket)?;
            let walk = self.audio_runtime.take_walk(finished.ticket)?;
            return Some(match self.settle_audio_walk(finished, walk) {
                Ok((mut stepped, _, freed)) => {
                    stepped.freed.extend(freed);
                    stepped
                }
                Err(refused) => self.refused_audio_walk(
                    refused
                        .reason
                        .as_deref()
                        .unwrap_or("the history step was refused"),
                ),
            });
        };
        Some(Stepped {
            stepped: true,
            reason: None,
            operation: Some(crate::application::operations::Prepared {
                member: work.member,
                ticket,
                batch,
                server: work.server,
                steps: work.steps,
            }),
            effects: previews,
            corrections: Vec::new(),
            freed: Vec::new(),
            version: self.version,
            reached: Default::default(),
        })
    }

    fn refused_audio_walk(&self, reason: &str) -> Stepped {
        Stepped {
            stepped: false,
            operation: None,
            reason: Some(reason.into()),
            effects: Vec::new(),
            corrections: Vec::new(),
            freed: Vec::new(),
            version: self.version,
            reached: Default::default(),
        }
    }

    fn finish_audio_walk(
        &mut self,
        finished: crate::application::operations::Finished<audio::operations::Commit>,
        walk: PendingWalk<audio::operations::Commit>,
    ) -> Operated {
        match self.settle_audio_walk(finished, walk) {
            Ok((stepped, echo, freed)) => Operated {
                protocol: Protocol {
                    complete: true,
                    committed: Some(stepped.stepped),
                    echo,
                    recoveries: Some(Vec::new()),
                    version: Some(self.version),
                    ..Protocol::default()
                },
                stepped: Some(stepped),
                freed: Some(freed),
                ..Operated::default()
            },
            Err(refused) => Operated::protocol(*refused),
        }
    }

    /// A walk whose batches have all landed, settled: what it stepped, the
    /// answer to the gesture that asked, and what it let go of -- or the
    /// refusal, as the client is answered it.
    fn settle_audio_walk(
        &mut self,
        finished: crate::application::operations::Finished<audio::operations::Commit>,
        walk: PendingWalk<audio::operations::Commit>,
    ) -> Result<(Stepped, Option<Echo>, Vec<Freed>), Box<Protocol>> {
        let decision = crate::application::walks::finish(self, finished, walk);
        let (ticket, receipt) = (decision.ticket, decision.receipt);
        let mut stepped = match decision.result {
            Ok(stepped) => stepped,
            Err(refused) => {
                return Err(Box::new(self.audio_runtime.refuse_walk(
                    ticket,
                    decision.additional_targets,
                    receipt,
                    refused,
                    &self.services.resources,
                    self.version,
                )));
            }
        };
        let echo = self.audio_runtime.finish_walk(
            &mut self.services.resources,
            ticket,
            receipt,
            stepped.reason.clone(),
            self.version,
        );
        let mut freed = std::mem::take(&mut stepped.freed);
        freed.extend(self.release());
        Ok((stepped, echo, freed))
    }

    /// Whether work of `member`'s is under way on the file in focus, which an
    /// operation over it would be refused for.
    pub(super) fn audio_at_work(&self, member: MemberId) -> bool {
        let (Some(editor), Some(seat)) = (self.audio(member), self.seats.get(member as usize))
        else {
            return false;
        };
        let target = crate::application::operations::Target {
            member,
            object: editor.focused_file(),
            server: seat.server,
        };
        let operations = &self.audio_runtime.operations;
        operations.check_snapshot(target).is_err()
    }

    /// **One call of an audio member's operations**: an operation prepared
    /// and its first batch handed out, or a control of one under way.
    pub(crate) fn audio_operation(&mut self, call: OperationCall) -> Operated {
        match call {
            OperationCall::Control(control) => {
                let dispatch =
                    self.audio_runtime
                        .control(&mut self.services.resources, control, self.version);
                self.dispatch_audio(dispatch)
            }
            OperationCall::Prepare { member, command } => {
                let command = match command {
                    AudioCommand::Open => Command::Open,
                    AudioCommand::Save { path, written } => Command::Save {
                        target: path,
                        written,
                    },
                    AudioCommand::Write { path, written } => Command::Write {
                        target: path,
                        written,
                    },
                    AudioCommand::Analyze => Command::Analyze,
                    AudioCommand::HearRegion => Command::Isolate(audio::Use::Hear),
                    AudioCommand::MeasureRegion => Command::Isolate(audio::Use::Measure),
                    AudioCommand::Edit { event } => match self.decode_audio_event(member, &event) {
                        Some(command) => command,
                        None => return Operated::error("the event is not a sample operation"),
                    },
                    AudioCommand::Restore { payload } => Command::Restore(Opaque(payload)),
                };
                match self.prepare_audio(member, command, 0) {
                    Ok(ticket) => self.audio_next(ticket),
                    Err(error) => Operated::error(error),
                }
            }
        }
    }

    /// [`Self::audio_operation`] over the JSON door: `action` `prepare`, or a
    /// control's.
    pub(super) fn audio_operation_json(&mut self, request: &Value) -> Value {
        let call = if request["action"] == "prepare" {
            serde_json::from_value::<PrepareCall>(request.clone())
                .map(
                    |PrepareCall::Prepare { member, command }| OperationCall::Prepare {
                        member,
                        command,
                    },
                )
                .map_err(|e| e.to_string())
        } else {
            serde_json::from_value::<Control>(request.clone())
                .map(OperationCall::Control)
                .map_err(|e| e.to_string())
        };
        match call {
            Ok(call) => to_value(&self.audio_operation(call)),
            Err(error) => json!({"error": error}),
        }
    }
}

impl crate::application::walks::WalkHost<audio::operations::Commit> for Editing {
    type Stepped = Stepped;
    type Outcome = audio::Outcome;
    fn confirm_walk(
        &mut self,
        walk: &PendingWalk<audio::operations::Commit>,
    ) -> Result<Stepped, String> {
        self.confirm_pending_walk(walk)
    }
    fn abort_walk(
        &mut self,
        member: u32,
        delta: audio::operations::Commit,
        result: OperationResult,
        completed: usize,
    ) -> audio::operations::Completion {
        let Member::Audio(editor) = &mut self.seats[member as usize].member else {
            unreachable!()
        };
        editor.abort(delta, result, completed, &mut self.services)
    }
    fn walk_server(&self, member: u32) -> ServerInstance {
        self.seats[member as usize].server
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paste_or_a_mix_decodes_only_from_the_editor_s_own_widgets() {
        let mut editing = Editing::new();
        let opened = call_json(
            &mut editing,
            &json!({
                "verb":"openAudio", "key":"take:3", "path":"/in/take3.wav",
                "workspace":"/work", "frames":100
            })
            .to_string(),
        );
        let member = serde_json::from_str::<Value>(&opened).unwrap()["member"]
            .as_u64()
            .unwrap() as MemberId;
        call_json(
            &mut editing,
            &json!({"verb":"member", "member":member,
            "call":{"verb":"window", "widget":12}})
            .to_string(),
        );
        let gesture = |widget: i64, tag: &str| Event {
            addr: "/gui_event".into(),
            args: vec![
                json!(widget),
                json!(1),
                json!(0),
                json!(tag),
                json!(0),
                json!(0),
                json!("{}"),
            ],
        };
        assert!(
            editing
                .decode_audio_event(member, &gesture(999, "paste"))
                .is_none(),
            "a foreign gesture is not the editor's"
        );
        for tag in ["paste", "mix"] {
            let event = gesture(12, tag);
            let Some(audio::operations::Command::Paste(decoded)) =
                editing.decode_audio_event(member, &event)
            else {
                panic!("paste command expected")
            };
            assert_eq!(decoded.args, event.args);
        }
        let event = Event {
            addr: "/gui_event".into(),
            args: vec![json!(12), json!(1), json!(0), json!("locate")],
        };
        assert!(editing.prepare_audio_event(member, &event).is_none());
    }
}
