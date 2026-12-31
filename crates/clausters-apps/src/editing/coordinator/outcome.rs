//! **An outcome of the editor's, carried out**: the tasks a turn's answer
//! comes to, from its file binding to its tail.

use super::run::*;
use super::*;
use crate::turn::Kind;
use clausters_editing::conversation;

impl Session {
    /// **An outcome, carried out**, up to its file binding: what the clients'
    /// turn handling did first.
    pub(super) fn take(
        &mut self,
        id: u64,
        mut outcome: Box<Outcome>,
        lease: bool,
    ) -> Result<Vec<Task>, Failure> {
        if let Some(prepared) = outcome.operation.take() {
            // what the turn already said of the window, before the wait
            let told = outcome
                .answer
                .take()
                .filter(|answer| !matches!(answer, conversation::Answer::Silent));
            let mut tasks: Vec<Task> = told
                .map(|answer| effect("echo", json!({"answer": answer})))
                .into_iter()
                .collect();
            tasks.push(Task::Operation {
                command: None,
                prepared: Some(Box::new(Operated::prepared(prepared))),
                repairing: false,
            });
            tasks.push(Task::TakeCompleted);
            if lease {
                tasks.push(Task::Finally(Cleanup::Lease));
            }
            return Ok(tasks);
        }
        if outcome.turn == Kind::Nothing {
            if let Some(run) = self.runs.get_mut(&id) {
                run.changed = false;
                run.result = json!(false);
            }
            return Ok(if lease {
                vec![Task::Effect(Said::Lease)]
            } else {
                Vec::new()
            });
        }
        // **A file another program changed, read again**: closed, then opened
        // from its path as the window opens one
        if !outcome.read_again.is_empty() {
            let mut tasks = vec![effect("echo", json!({"answer": outcome.answer}))];
            for (file, path) in std::mem::take(&mut outcome.read_again) {
                tasks.push(Task::VerbTake(FileAction {
                    verb: FileVerb::CloseFile,
                    file,
                }));
                tasks.push(Task::Read(paths(&[path])));
            }
            if lease {
                tasks.push(Task::Effect(Said::Lease));
            }
            return Ok(tasks);
        }
        // **Files saved over their own together**, each brought into view for
        // its save, the way a close asks about each, and the one that was in
        // view brought back
        if !outcome.save_files.is_empty() {
            let mut tasks = vec![effect("echo", json!({"answer": outcome.answer.take()}))];
            let shown = outcome.file_action.take();
            for (file, written) in std::mem::take(&mut outcome.save_files) {
                tasks.push(Task::VerbTake(FileAction {
                    verb: FileVerb::FocusFile,
                    file,
                }));
                tasks.push(Task::Operation {
                    command: Some(AudioCommand::Save {
                        path: None,
                        written,
                    }),
                    prepared: None,
                    repairing: false,
                });
                tasks.push(Task::TakeCompleted);
            }
            tasks.extend(shown.map(Task::VerbTake));
            // the files put back as they were
            let steps = std::mem::take(&mut outcome.planned_steps);
            if !steps.is_empty() {
                tasks.insert(1, Task::Steps(steps));
            }
            if lease {
                tasks.push(Task::Effect(Said::Lease));
            }
            return Ok(tasks);
        }
        // **Files closed together**, each as the hand closes one
        if !outcome.close_files.is_empty() {
            let closed = std::mem::take(&mut outcome.close_files).into_iter();
            let mut tasks = Vec::new();
            tasks.extend((outcome.answer.take()).map(|a| effect("echo", json!({"answer": a}))));
            // the next one a close asks about, in view before the others go
            tasks.extend(outcome.file_action.take().map(Task::VerbTake));
            tasks.extend(closed.map(|file| {
                Task::VerbTake(FileAction {
                    verb: FileVerb::CloseFile,
                    file,
                })
            }));
            if lease {
                tasks.push(Task::Effect(Said::Lease));
            }
            return Ok(tasks);
        }
        let action = outcome.file_action;
        if let Some(action) = action.filter(|_| outcome.binding.is_none()) {
            return Ok(vec![
                effect("echo", json!({"answer": outcome.answer})),
                Task::VerbTake(action),
            ]);
        }
        let close_file = action.is_some_and(|a| a.verb == FileVerb::CloseFile);
        let mut tasks = Vec::new();
        if let Some(action) = action.filter(|_| close_file) {
            tasks.push(Task::Playback(Op::CloseFile(action.file as u64)));
        }
        if outcome.binding.is_some() {
            let steps = std::mem::take(&mut outcome.planned_steps);
            if !steps.is_empty() {
                tasks.push(Task::Steps(steps));
            }
            tasks.push(Task::Bound {
                outcome,
                close_file,
                lease,
            });
        } else {
            tasks.push(Task::TakeRest { outcome, lease });
        }
        Ok(tasks)
    }

    /// The rest of an outcome past its binding: the layers, a redraw, the
    /// steps and the clipboard.
    pub(super) fn take_rest(
        &mut self,
        id: u64,
        mut outcome: Box<Outcome>,
        lease: bool,
        window: bool,
    ) -> Vec<Task> {
        let mut tasks = Vec::new();
        if let Some(layers) = &outcome.layers {
            tasks.push(effect("layers", json!({"layers": layers})));
        }
        // **A view placed in a lane of its own** (the stacked views, or back
        // to one): the window is drawn again and the host keeps what is its own.
        if outcome.restructure && window {
            // a take of another width is sounded first: the window is drawn
            // with a meter of its channels
            if outcome.changed {
                tasks.push(Task::Sound);
            }
            tasks.push(effect("publish", json!({})));
            // the def carries no preview: each view is handed it again
            tasks.push(Task::Sound);
        }
        if let Some(run) = self.runs.get_mut(&id) {
            run.changed = outcome.changed;
        }
        // **The steps are the caller's to carry out**: the renders that make
        // the files the turn's list reads.
        let steps = std::mem::take(&mut outcome.planned_steps);
        if !steps.is_empty() {
            tasks.push(Task::Steps(steps));
        }
        if let Some(document) = outcome.clipboard.clone() {
            tasks.push(Task::PublishClipboard {
                document,
                ready: outcome.clipboard_ready,
            });
            if outcome.continued.is_some() {
                tasks.push(Task::Continue(outcome.clone()));
            }
            tasks.push(Task::Catch(Handler::Clipboard {
                answer: outcome.answer.clone(),
            }));
        } else if outcome.continued.is_some() {
            // answered now and not once the edit lands: the form that asked for
            // it goes down before the work begins
            let answer = outcome.answer.take();
            tasks.push(effect("echo", json!({"answer": answer})));
            tasks.push(Task::Continue(outcome.clone()));
        }
        if lease {
            tasks.push(Task::Finally(Cleanup::Lease));
        }
        tasks.push(Task::TakeTail(outcome));
        tasks
    }

    /// The tail of an outcome: files, playback, the transport, the answer.
    pub(super) fn take_tail(
        &mut self,
        editing: &mut Editing,
        member: MemberId,
        mut outcome: Box<Outcome>,
        changed: bool,
    ) -> Vec<Task> {
        let mut tasks = Vec::new();
        if outcome.new_file.is_some() || outcome.open_file.is_some() {
            tasks.push(effect("echo", json!({"answer": outcome.answer})));
            outcome.answer = None;
        }
        if let Some(shape) = outcome.new_file {
            tasks.push(Task::Read(VecDeque::from([Wanted::Shape(shape)])));
        }
        if let Some(open) = &outcome.open_file {
            tasks.push(Task::Read(paths(&open.paths)));
        }
        // **a plugin's own editor**, over the node its effect is heard as
        if let Some(id) = outcome.plugin_editor {
            let mut nodes = self.playback.effect_nodes().into_iter();
            let node = nodes.find(|(effect, _)| *effect == id).map(|(_, n)| n);
            if let Err(why) = editing.open_plugin_editor(member, node) {
                tasks.push(effect("say", json!({"reason": why})));
            }
        }
        // an effect's settings kept by name, which the panel then lists
        if let Some(preset) = &outcome.preset {
            match editing.keep_preset(preset) {
                Ok(()) => {
                    editing.read_audio_catalog(member);
                    tasks.push(effect("publish", json!({})));
                }
                Err(why) => tasks.push(effect("say", json!({"reason": why}))),
            }
        }
        if let Some(update) = outcome.playback_update {
            tasks.push(Task::SyncSound(update.file));
            if update.publish {
                tasks.push(Task::Sound);
            }
        }
        if changed {
            tasks.push(effect("changed", json!({})));
            if !outcome.prepared_complete {
                tasks.push(Task::Sound);
            }
        }
        if let Some(play) = outcome.play {
            // The loop switch rides beside the space bar and `L`: a pass that
            // loops is the switch on. A transport button asks its own.
            tasks.push(Task::Rolling(match outcome.transport {
                Some(asked) => Rolled::Button(asked, play),
                None => Rolled::Space(play),
            }));
        }
        if let Some(pass) = outcome.pass {
            // `L`: the pass in progress ends as the switch now says; a stopped
            // playback reads it on its next play.
            tasks.push(Task::Playback(Op::Pass(Some(pass))));
        }
        if outcome.follow.is_some() || outcome.cue.is_some() {
            self.region_due = self.waits_for_region(editing, member);
            if self.region_due {
                outcome.follow = None;
                outcome.cue = None;
            }
        }
        if let Some(follow) = outcome.follow {
            // A selection redrawn while this take loops: the loop is over the
            // new span, and the head goes into it once the sweep is let go.
            // Whether it loops, and whether it is this take, is the playback's
            // to say.
            tasks.push(Task::Playback(Op::Follow {
                file: file_id(editing, member).map_or(0, |f| f as u64),
                from: follow.from,
                to: follow.to,
                place: follow.place,
            }));
        }
        if let Some(cue) = outcome.cue {
            tasks.push(Task::Rolling(Rolled::Cue(cue)));
        }
        if let Some(at) = outcome.locate {
            tasks.push(effect("locate", json!({"at": at})));
        }
        if outcome.continued.is_none() {
            tasks.push(effect("echo", json!({"answer": outcome.answer})));
        }
        if let Some(said) = &outcome.notice {
            tasks.push(effect("say", json!({"reason": said, "news": true})));
        }
        if let Some(why) = &outcome.declined {
            tasks.push(effect("say", json!({ "reason": why })));
        }
        if outcome.focus_changed {
            tasks.push(Task::ShowTransport);
        }
        if outcome.close {
            tasks.push(Task::Close { closed: false });
        }
        tasks.push(Task::Answer(json!(changed)));
        tasks
    }
}
