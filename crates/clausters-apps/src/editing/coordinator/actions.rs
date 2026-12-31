//! **What each action starts with**: the tasks an action of the editor's
//! door is, and what the transport's answers lead to.

use super::run::*;
use super::*;
use crate::editing::Turned;
use crate::turn::{Event, Kind};

impl Session {
    pub(super) fn start(
        &mut self,
        editing: &mut Editing,
        member: MemberId,
        action: AudioAction,
        window: bool,
        ids: &mut IdSpaces,
    ) -> Answer {
        let id = self.next;
        self.next += 1;
        let mut run = Run {
            window,
            follows: !matches!(action, AudioAction::Operation { .. }),
            ..Default::default()
        };
        if action.transport() && file_id(editing, member).is_none() {
            return Answer::refused(id, Raise::Value, NO_FILE);
        }
        run.tasks
            .extend(self.stopped_to_apply(editing, member, &action));
        let tasks: Vec<Task> = match action {
            AudioAction::Open { empty } => {
                if self.playback.transport().is_none()
                    && let Err(error) = self.playback.alloc_transport(ids)
                {
                    return Answer::refused(id, Raise::Runtime, &error.to_string());
                }
                let mut tasks = Vec::new();
                if !empty {
                    tasks.push(Task::Operation {
                        command: Some(AudioCommand::Open),
                        prepared: None,
                        repairing: false,
                    });
                }
                tasks.push(Task::Sound);
                tasks.push(Task::Answer(
                    json!({"transport": self.playback.transport()}),
                ));
                tasks
            }
            AudioAction::Event {
                addr,
                mut args,
                lease,
            } => {
                // **a cut is a copy until its copy is published**: what is
                // copied of a take is rendered, and the frames go once it is
                if args.get(3).and_then(Value::as_str) == Some("cut") {
                    args[3] = json!("copy_cut");
                }
                let event = Event { addr, args };
                let widget = event.args.first().map_or(0, crate::turn::int);
                let tag = event.args.get(3).and_then(Value::as_str).unwrap_or("");
                let editor = editing.audio(member);
                if editor.is_some_and(|editor| editor.asks_settings(widget, tag)) {
                    editing.audio_settings_read(member);
                }
                let turned = editing
                    .prepare_audio_event(member, &event)
                    .or_else(|| editing.event(member, &event));
                match turned {
                    Some(turned) => self.turned(&mut run, turned, lease),
                    None => Vec::new(),
                }
            }
            AudioAction::Act { call } => {
                let turned = editing
                    .prepare_audio_action(member, &call)
                    .or_else(|| editing.act(member, &call));
                let Some(turned) = turned else {
                    run.tasks.push_back(Task::Reason(None));
                    self.runs.insert(id, run);
                    return self.drive(editing, member, id, ids);
                };
                let version = turned.version;
                let outcome = audio_outcome(turned.outcome);
                run.changed = outcome.changed;
                let reason = answer_reason(&outcome);
                let mut tasks = vec![
                    effect("version", json!({"version": version})),
                    Task::Take {
                        outcome,
                        lease: false,
                    },
                ];
                tasks.extend(release(turned.freed));
                tasks.push(Task::Reason(reason));
                tasks
            }
            AudioAction::Verb { call } => {
                let outcome = match editing.audio_verb(member, &call) {
                    Ok(outcome) => Box::new(outcome),
                    Err(error) if error == NO_FILE => {
                        return Answer::refused(id, Raise::Value, NO_FILE);
                    }
                    Err(error) => {
                        return Answer::refused(id, Raise::Value, &error);
                    }
                };
                run.changed = outcome.changed;
                let reason = answer_reason(&outcome);
                vec![
                    Task::Take {
                        outcome,
                        lease: false,
                    },
                    Task::Reason(reason),
                ]
            }
            AudioAction::Save { path, written } => vec![
                Task::Operation {
                    command: Some(AudioCommand::Save { path, written }),
                    prepared: None,
                    repairing: false,
                },
                Task::TakeCompleted,
                Task::Destination,
            ],
            AudioAction::Write { path, written } => vec![
                Task::Operation {
                    command: Some(AudioCommand::Write { path, written }),
                    prepared: None,
                    repairing: false,
                },
                Task::TakeCompleted,
                Task::Destination,
            ],
            AudioAction::Analyze => measured(AudioCommand::Analyze),
            AudioAction::MeasureRegion => measured(AudioCommand::MeasureRegion),
            AudioAction::Operation {
                command,
                prepared,
                repairing,
            } => vec![Task::Operation {
                command,
                prepared,
                repairing,
            }],
            AudioAction::Retry => {
                let pending = editing
                    .audio_operation(OperationCall::Control(Control::PendingRepairs { member }));
                pending
                    .protocol
                    .repairs
                    .unwrap_or_default()
                    .into_iter()
                    .map(|repair| {
                        let prepared =
                            editing.audio_operation(OperationCall::Control(Control::RetryRepair {
                                ticket: repair.ticket,
                            }));
                        Task::Operation {
                            command: None,
                            prepared: Some(Box::new(prepared)),
                            repairing: true,
                        }
                    })
                    .collect()
            }
            AudioAction::OpenFile { request } => match audio::open_paths(&request) {
                Ok(paths) => vec![Task::Read(super::paths(&paths))],
                Err(error) => return Answer::refused(id, Raise::Value, &error),
            },
            AudioAction::NewFile { shape } => {
                vec![Task::Read(VecDeque::from([run::Wanted::Shape(shape)]))]
            }
            AudioAction::Sound => vec![Task::Sound],
            AudioAction::SyncSound { file } => vec![Task::SyncSound(file)],
            AudioAction::Close => vec![Task::Close { closed: false }],
            AudioAction::Closed => vec![Task::Close { closed: true }],
            AudioAction::Playing => vec![Task::Rolling(Rolled::Playing {
                was: self.playback.rolling(),
            })],
            AudioAction::Play { at } => self.script_play(editing, member, at),
            AudioAction::Pause => {
                let mut tasks = Vec::new();
                if self.focused(editing, member) {
                    tasks.push(Task::Playback(Op::Pause));
                    tasks.push(Task::ShowTransport);
                }
                tasks
            }
            AudioAction::Stop => {
                if self.focused(editing, member) {
                    self.script_stop(editing, member)
                } else {
                    vec![Task::Rolling(Rolled::Stop)]
                }
            }
            AudioAction::Locate { at } => self.script_locate(editing, member, at),
            // a file that is not shown keeps its cursor for when it is
            AudioAction::Moved { file, moved } if file_id(editing, member) == Some(file) => {
                let mut tasks = band(editing, member);
                if let Some(play) = space(editing, member) {
                    tasks.push(Task::Rolling(Rolled::Moved(moved, play.back)));
                }
                tasks
            }
            AudioAction::Moved { .. } => Vec::new(),
            AudioAction::Span { span, show } => {
                if let Some(editor) = editing.audio_mut(member) {
                    editor.set_span(span);
                }
                let mut tasks = if show {
                    band(editing, member)
                } else {
                    Vec::new()
                };
                tasks.extend(self.follow(editing, member));
                tasks
            }
            AudioAction::Looping { on } => {
                if let Some(editor) = editing.audio_mut(member) {
                    editor.set_looping(on);
                }
                let mut tasks = self.follow(editing, member);
                tasks.push(effect("looping", json!({"on": on})));
                tasks
            }
        };
        run.tasks.extend(tasks);
        self.runs.insert(id, run);
        self.drive(editing, member, id, ids)
    }

    /// What a message to the member came to, as the event handling did.
    pub(super) fn turned(&mut self, run: &mut Run, turned: Turned, lease: bool) -> Vec<Task> {
        let Turned {
            outcome,
            stepped,
            freed,
            version,
            ..
        } = turned;
        let outcome = audio_outcome(outcome);
        let mut tasks = vec![effect("version", json!({"version": version}))];
        if outcome.turn == Kind::Closed {
            tasks.push(Task::Close { closed: true });
            tasks.push(Task::Answer(json!(false)));
            return tasks;
        }
        if outcome.turn == Kind::Step {
            if let Some(stepped) = stepped {
                tasks.push(Task::Stepped(Box::new(stepped)));
            }
            tasks.push(effect("echo", json!({"answer": outcome.answer})));
            tasks.extend(release(freed));
            tasks.push(Task::Sound);
            return tasks;
        }
        run.changed = outcome.changed;
        tasks.push(Task::Take { outcome, lease });
        tasks.extend(release(freed));
        tasks
    }

    /// **An Apply stops the file it renders**: what is heard of a process
    /// ends before the render of it is what the file holds. One with nothing
    /// to render stops nothing.
    fn stopped_to_apply(
        &mut self,
        editing: &mut Editing,
        member: MemberId,
        action: &AudioAction,
    ) -> Vec<Task> {
        let Some(editor) = editing.audio(member) else {
            return Vec::new();
        };
        let file = editor.focused_file();
        if !editing.audio_plays(member, file) || editing.audio_at_work(member) {
            return Vec::new();
        }
        let asked = match action {
            AudioAction::Event { addr, args, .. } => editor.applies_by(&Event {
                addr: addr.clone(),
                args: args.clone(),
            }),
            AudioAction::Act { call } => call["verb"] == "apply",
            _ => false,
        };
        if !asked || !editor.applies() {
            return Vec::new();
        }
        let back = space(editing, member).map_or(0, |play| play.back);
        let steps = self.playback.stop_viewing(file as u64, back);
        editing.note_playing(member, self.playback.playing());
        vec![Task::Steps(steps), Task::ShowTransport]
    }

    /// The frame of the file in focus its transport is on.
    fn stands(&self, editing: &Editing) -> Option<u64> {
        let at = editing
            .engine
            .as_ref()?
            .position(self.playback.transport()?)?;
        Some(self.playback.frame_at(at))
    }

    pub(super) fn focused(&self, editing: &Editing, member: MemberId) -> bool {
        let file = file_id(editing, member);
        file.is_some() && self.playback.focus() == file.map(|f| f as u64)
    }

    pub(super) fn script_play(
        &mut self,
        editing: &mut Editing,
        member: MemberId,
        at: Option<f64>,
    ) -> Vec<Task> {
        if at.is_none() && self.playback.paused() && self.focused(editing, member) {
            return vec![Task::Playback(Op::Resume), Task::ShowTransport];
        }
        let mut tasks = Vec::new();
        if let Some(at) = at {
            tasks.extend(self.script_locate(editing, member, at));
        }
        let play = space(editing, member);
        tasks.push(Task::Playback(Op::play(
            file_id(editing, member),
            play.as_ref(),
        )));
        tasks.push(Task::ShowTransport);
        tasks
    }

    pub(super) fn script_stop(&mut self, editing: &mut Editing, member: MemberId) -> Vec<Task> {
        let play = space(editing, member);
        vec![
            Task::Playback(Op::stop(file_id(editing, member), play.as_ref())),
            Task::ShowTransport,
        ]
    }

    pub(super) fn script_locate(
        &mut self,
        editing: &mut Editing,
        member: MemberId,
        at: f64,
    ) -> Vec<Task> {
        let frame = editing
            .audio_mut(member)
            .map_or(0, |editor| editor.set_cursor(at));
        let mut tasks = band(editing, member);
        // on the frame it was put at, which the take's length bounds
        if let Some(editor) = editing.audio(member) {
            tasks.push(effect("placed", json!({ "at": editor.cursor_secs() })));
        }
        tasks.push(Task::Rolling(Rolled::Locate(frame)));
        tasks
    }

    /// A pass in progress ends as the span and the switch now say.
    pub(super) fn follow(&mut self, editing: &mut Editing, member: MemberId) -> Vec<Task> {
        if !self.focused(editing, member) {
            return Vec::new();
        }
        if self.waits_for_region(editing, member) {
            self.region_due = true;
            return Vec::new();
        }
        let pass = space(editing, member).map(|play| play.pass);
        vec![Task::Playback(Op::Pass(pass))]
    }

    /// **The file in focus sounds on the engine**: its list handed to the
    /// engine, and the playback's readers set to the buffers the engine
    /// answers, one per channel.
    pub(super) fn sync_held(
        &mut self,
        editing: &mut Editing,
        member: MemberId,
        id: u64,
        file: &PlaybackFile,
        ids: &mut IdSpaces,
    ) -> Flow {
        let rate = self.rate;
        let wanted = file.id as u64;
        let take = match editing.member(member) {
            Some(Member::Audio(editor)) => editor
                .held_takes(rate, |file, _| file == wanted)
                .into_iter()
                .next(),
            _ => None,
        };
        let (Some(take), Some(engine)) = (take, editing.engine.as_mut()) else {
            return Flow::Next;
        };
        let buffers = match engine.take(member, &take, ids) {
            Ok(buffers) => buffers,
            Err(e) => return Flow::Fail(Failure::Own(Raise::Runtime, e)),
        };
        let frames = file.frames;
        let take_rate = file.rate;
        if let Err(e) = self
            .playback
            .sync_streams(wanted, buffers, frames, take_rate, rate, ids)
        {
            return Flow::Fail(Failure::Own(Raise::Runtime, e.to_string()));
        }
        self.push(id, vec![Task::RetainPlayback]);
        Flow::Next
    }

    /// What the engine's answer whether the transport rolls leads to.
    pub(super) fn rolled(
        &mut self,
        editing: &mut Editing,
        member: MemberId,
        rolled: Rolled,
        rolling: bool,
    ) -> Vec<Task> {
        let file = file_id(editing, member);
        match rolled {
            Rolled::View { frame } => vec![
                Task::Playback(Op::View {
                    file: file.map_or(0, |f| f as u64),
                    frame,
                }),
                // the meter follows the file now viewed, before the window is drawn
                Task::TellMeters,
            ],
            Rolled::Space(play) => vec![
                // the file shown stops or plays, and playing it stops whichever
                // other one plays
                if rolling && self.focused(editing, member) {
                    Task::Playback(Op::stop(file, Some(&play)))
                } else {
                    Task::Playback(Op::play(file, Some(&play)))
                },
                Task::ShowTransport,
            ],
            Rolled::Button(crate::transport::Asked::Stop, play) => vec![
                Task::Playback(Op::stop(file, Some(&play))),
                Task::ShowTransport,
            ],
            Rolled::Button(crate::transport::Asked::Toggle, play) => {
                let focused = self.focused(editing, member);
                vec![
                    if rolling && focused {
                        Task::Playback(Op::Pause)
                    } else if focused && self.playback.paused() {
                        Task::Playback(Op::Resume)
                    } else {
                        Task::Playback(Op::play(file, Some(&play)))
                    },
                    Task::ShowTransport,
                ]
            }
            // a take has no switch of its playback's to turn, and is not
            // recorded into
            Rolled::Button(
                crate::transport::Asked::StopAtEnd
                | crate::transport::Asked::Metronome
                | crate::transport::Asked::Record,
                _,
            ) => Vec::new(),
            // **A placed cursor moves the music where it plays**: the file in
            // focus rolling goes on from the cursor, its pass ending as the
            // switch says from there; stopped, the transport stands on it.
            Rolled::Cue(frame) if self.focused(editing, member) => vec![
                Task::Playback(Op::Place {
                    frame,
                    pass: space(editing, member).map(|play| play.pass),
                }),
                Task::ShowTransport,
            ],
            // **A step over a pause leaves it a pause**: on the frame of the
            // take it was on, where the time under it moved
            Rolled::Moved(moved, _)
                if self.focused(editing, member)
                    && self.playback.paused()
                    && let Some(play) = space(editing, member)
                    && let Some(frame) = self.stands(editing) =>
            {
                vec![
                    Task::Playback(Op::Keep {
                        frame: moved.carried(frame),
                        pass: play.pass,
                    }),
                    Task::ShowTransport,
                ]
            }
            Rolled::Moved(_, frame) => self.rolled(editing, member, Rolled::Cue(frame), rolling),
            // **A cursor placed in a file that is not in focus** is the file
            // shown coming into focus at it, as a view of it does: another
            // file playing goes on and the cursor is where the transport
            // stands once it stops; stopped, it stands there now, in the
            // frames of the file shown.
            Rolled::Cue(frame) => vec![
                Task::Playback(Op::View {
                    file: file.map_or(0, |f| f as u64),
                    frame,
                }),
                Task::TellMeters,
                Task::ShowTransport,
            ],
            Rolled::Alone => {
                let awaits = editing
                    .audio(member)
                    .is_some_and(AudioEditor::awaits_region);
                if awaits || !std::mem::take(&mut self.region_due) {
                    return Vec::new();
                }
                match space(editing, member) {
                    Some(play) if rolling && self.focused(editing, member) => vec![
                        Task::Playback(Op::Place {
                            frame: play.start,
                            pass: Some(play.pass),
                        }),
                        Task::ShowTransport,
                    ],
                    _ => Vec::new(),
                }
            }
            Rolled::Playing { was } => {
                let mut tasks = Vec::new();
                // **A pass of another file ended on its own**: the transport
                // stood where that file goes back to, a place in its frames,
                // so the file shown comes into focus and the transport stands
                // on its cursor, as it does once a pass is stopped.
                if was
                    && !rolling
                    && !self.focused(editing, member)
                    && let Some(play) = space(editing, member)
                {
                    tasks.push(Task::Playback(Op::View {
                        file: file.map_or(0, |f| f as u64),
                        frame: play.back,
                    }));
                    tasks.push(Task::TellMeters);
                }
                if was != rolling {
                    tasks.push(Task::ShowTransport);
                }
                tasks.push(Task::Answer(json!(
                    rolling && self.focused(editing, member)
                )));
                tasks
            }
            Rolled::Stop if rolling => self.script_stop(editing, member),
            Rolled::Stop => Vec::new(),
            Rolled::Locate(frame) => vec![Task::Playback(
                match (rolling, self.focused(editing, member)) {
                    (true, true) => Op::Locate(frame),
                    (false, true) => Op::Cue(frame),
                    // the file shown comes into focus at it, as a hand's
                    // cursor does
                    (_, false) => Op::View {
                        file: file.map_or(0, |f| f as u64),
                        frame,
                    },
                },
            )],
        }
    }
}

/// An audio member's outcome, out of the context's.
pub(super) fn audio_outcome(outcome: super::super::Outcome) -> Box<Outcome> {
    match outcome {
        super::super::Outcome::Audio(outcome) => outcome,
        _ => Box::default(),
    }
}

/// Why the turn did not do what it asked, as its answer says.
pub(super) fn answer_reason(outcome: &Outcome) -> Option<String> {
    use clausters_editing::conversation::Answer as Told;
    match &outcome.answer {
        Some(Told::Ack { reason, .. } | Told::Push { reason, .. }) => reason.clone(),
        _ => None,
    }
}

/// **The window draws the cursor and the selection the editor holds**, as a
/// click leaves them: every view of the take is told both, so a call that
/// placed one is where a keyboard paste lands and what the window shows.
fn band(editing: &mut Editing, member: MemberId) -> Vec<Task> {
    editing
        .audio_mut(member)
        .map(|editor| editor.band_corrections())
        .unwrap_or_default()
        .into_iter()
        .map(|c| effect("set", json!({"widget": c.widget, "props": c.props})))
        .collect()
}

/// **A measure of the take, or of a region of it**: its operation, and the
/// statistics it answers.
fn measured(command: AudioCommand) -> Vec<Task> {
    vec![
        Task::Operation {
            command: Some(command),
            prepared: None,
            repairing: false,
        },
        Task::TakeCompleted,
        Task::Destination,
    ]
}
