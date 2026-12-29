//! The multitrack's typed runtime, driven through the application's caller.
use super::*;
use crate::application::{
    operations::{Prepared, Target},
    runtime::{Control, Dispatch, Reply},
};
use crate::multitrack::operations::{Command, Commit, Request};

#[derive(Clone, Debug)]
pub(super) struct SaveTo {
    pub path: Option<String>,
    pub then: Option<crate::closing::Leaving>,
    pub save_as: bool,
    /// **Whether the window asked** before a save over a file that would
    /// lose something; a script's save that names no path asks nothing, and
    /// is refused over one ([`crate::on_disk`]).
    pub asked: bool,
}

/// **What an operation leaves to land** once it commits: an import's files
/// to place, or a render's to land on the multitrack.
pub(super) enum Landed {
    Import(Box<crate::multitrack::import::Importing>),
    Render(Box<crate::multitrack::rendering::Rendering>),
}

impl Editing {
    pub(super) fn measure_multitrack(
        &mut self,
        member: MemberId,
        sources: Vec<(SourceId, String, clausters_editing::apply::Step)>,
        ran: &mut Ran,
    ) -> Result<(), String> {
        let seat = self
            .seats
            .get(member as usize)
            .ok_or("the member is absent")?;
        let Member::Multitrack(editor) = &seat.member else {
            return Err("the member is not a multitrack".into());
        };
        let request = Request {
            target: Target {
                member,
                object: editor.document_binding(),
                server: seat.server,
            },
            command: Command::Measure(sources),
        };
        let ticket =
            self.multitrack_runtime
                .prepare(editor.as_ref(), &mut self.services, request)?;
        let dispatch = self.multitrack_runtime.next(ticket);
        let Dispatch::Response(protocol) = dispatch else {
            unreachable!("source measurements wait on their batch");
        };
        self.wait_multitrack_operation(protocol.batch.expect("a measurement batch"), ran);
        Ok(())
    }

    pub(super) fn multitrack_landed(
        &mut self,
        member: MemberId,
        run: u64,
        result: Result<(), String>,
        caller: &mut dyn Caller,
        ids: &mut clausters_core::wire::ids::IdSpaces,
    ) -> Ran {
        let mut ran = Ran::default();
        let Some(work) = self.multitrack_waits.get(&run) else {
            return ran;
        };
        if work.member != member {
            return ran;
        }
        let work = self.multitrack_waits.remove(&run).unwrap();
        let import_ends = self.import_ends.remove(&run);
        let dispatch = self.multitrack_runtime.control(
            &mut self.services.resources,
            Control::Complete {
                ticket: work.ticket,
                batch: work.batch,
                result: match result {
                    Ok(()) => Reply::Success,
                    Err(reason) => Reply::Failed(reason),
                },
            },
            self.version,
        );
        let composed = self.panels_of(member);
        let landed = self.drive_multitrack_operation(dispatch, caller, ids, &mut ran);
        if let Some(Landed::Render(rendering)) = landed {
            let mut tracks = self.tracks.remove(&member);
            let answer = match tracks.as_mut() {
                Some(tracks) => self.land_render(member, tracks, *rendering, caller, ids, &mut ran),
                None => Err("the multitrack has no engine to land its render on".into()),
            };
            if let Some(tracks) = tracks {
                self.tracks.insert(member, tracks);
            }
            ran.end = Some(answer.map_err(|why| {
                ran.effects.push(json!({"kind":"say", "reason": why}));
                Raised {
                    kind: "command".into(),
                    message: why,
                }
            }));
            self.compose_moved(member, &composed, &mut ran);
        } else if let Some(Landed::Import(importing)) = landed {
            let sources: Vec<u64> = importing.files.iter().map(|f| f.source.0).collect();
            let mut tracks = self.tracks.remove(&member);
            let measures = match tracks.as_mut() {
                Some(tracks) => self.place_import(member, tracks, *importing, ids, &mut ran),
                None => {
                    ran.effects.push(json!({"kind":"say",
                        "reason":"the multitrack has no engine to place its import on"}));
                    false
                }
            };
            if let Some(tracks) = tracks {
                self.tracks.insert(member, tracks);
            }
            if !measures {
                ran.end = Some(Ok(json!({"sources": sources, "waits": false})));
            }
        }
        // **an import's measurement, landed**: a later batch carries the
        // import's answer on, the last ends its run with it
        if let Some(answer) = import_ends {
            match &ran.render {
                Some(render) => {
                    self.import_ends.insert(render.run, answer);
                }
                None if ran.end.is_none() => ran.end = Some(Ok(answer)),
                None => {}
            }
        }
        ran
    }

    /// **Operation `command` asked of member `member`'s multitrack and
    /// run**: prepared in the runtime, its first dispatch driven. Answers
    /// the import or the render it committed at once, if it did, and
    /// whether it waits on a batch.
    pub(super) fn run_multitrack_operation(
        &mut self,
        member: MemberId,
        command: Command,
        caller: &mut dyn Caller,
        ids: &mut clausters_core::wire::ids::IdSpaces,
        ran: &mut Ran,
    ) -> Result<(Option<Landed>, bool), String> {
        let seat = self
            .seats
            .get(member as usize)
            .ok_or("the member is absent")?;
        let Member::Multitrack(editor) = &seat.member else {
            return Err("the member is not a multitrack".into());
        };
        let request = Request {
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
        let dispatch = self.multitrack_runtime.next(ticket);
        let waits = matches!(&dispatch, Dispatch::Response(protocol) if protocol.batch.is_some());
        Ok((
            self.drive_multitrack_operation(dispatch, caller, ids, ran),
            waits,
        ))
    }

    /// **An operation's dispatch, settled**: a batch it still waits on, a
    /// save confirmed and what waited for it, a refusal said. Answers the
    /// import or the render it committed, for the caller to land with the
    /// member's tracks.
    pub(super) fn drive_multitrack_operation(
        &mut self,
        dispatch: Dispatch<Commit, multitrack::Outcome>,
        caller: &mut dyn Caller,
        ids: &mut clausters_core::wire::ids::IdSpaces,
        ran: &mut Ran,
    ) -> Option<Landed> {
        let mut settled = super::settle_operation(
            &mut self.multitrack_runtime,
            &mut self.services,
            &mut self.version,
            &mut self.seats,
            |member| match member {
                Member::Multitrack(editor) => editor.as_mut(),
                _ => unreachable!("the operation belongs to a multitrack member"),
            },
            dispatch,
        );
        if let Some(work) = settled.protocol.batch {
            self.wait_multitrack_operation(work, ran);
            return None;
        }
        let landed = settled.outcome.as_mut().and_then(|outcome| {
            outcome
                .imported
                .take()
                .map(Landed::Import)
                .or_else(|| outcome.rendered.take().map(Landed::Render))
        });
        // **a measure's statistics, landed**: the client that asked is
        // answered them, and the window's inspector shows them
        if let Some(statistics) = settled
            .outcome
            .as_mut()
            .and_then(|outcome| outcome.analyzed.take())
        {
            if let Some(member) = settled.recovery.as_ref().map(|batch| batch.member) {
                self.sources_said(member, ran);
            }
            ran.end = Some(Ok(json!({"statistics": statistics})));
        }
        if let Some(saved) = settled.outcome.and_then(|outcome| outcome.saved) {
            let member = settled
                .recovery
                .as_ref()
                .map(|batch| batch.member)
                .expect("a committed endpoint");
            let mut moved = false;
            let then = saved.then.clone();
            if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
                editor.set_checkpoint(Some(saved.doc.clone()));
                let file = editor.file_mut();
                file.doc = Some(saved.doc);
                file.path = Some(saved.path.clone());
                file.disk = Some(crate::on_disk::OnDisk::found(&saved.path));
                if saved.save_as {
                    file.save_to = None;
                }
                moved = editor.unsaved_contents();
                let object = object_id(&self.seats[member as usize].member);
                let object = Object { member, id: object };
                self.services.histories.mark_saved(object, !moved);
            }
            ran.end = Some(Ok(json!({"destination":saved.path})));
            // **what waited for the save is done only over what it
            // wrote**: an edit made while it was being written is work
            // the save does not hold, and the window keeps it
            match then {
                Some(_) if moved => ran.effects.push(json!({"kind":"say",
                        "reason":"the multitrack changed while it was saved: it stays open"})),
                Some(crate::closing::Leaving::Window) => {
                    if let Some(mut tracks) = self.tracks.remove(&member) {
                        self.close_tracks(member, &mut tracks, ids);
                    }
                    ran.effects.push(self.closing(member, "closeWindow"));
                }
                Some(crate::closing::Leaving::File(change)) => {
                    if let Some(mut tracks) = self
                        .tracks
                        .remove(&member)
                        .or_else(|| super::multitrack_runs::Tracks::new(self))
                    {
                        if let Err(why) =
                            self.change_file(member, &mut tracks, change, caller, ids, ran)
                        {
                            ran.effects.push(json!({"kind":"say", "reason":why}));
                        }
                        self.tracks.insert(member, tracks);
                    }
                }
                None => {}
            }
        }
        if let Some(error) = settled.protocol.error {
            ran.end = Some(Err(Raised {
                kind: "command".into(),
                message: error,
            }));
        }
        if let Some(reason) = settled.protocol.reason {
            ran.end = Some(Err(Raised {
                kind: "command".into(),
                message: reason.clone(),
            }));
            ran.effects.push(json!({"kind":"say", "reason":reason}));
        }
        if settled.protocol.committed == Some(true)
            && !ran
                .effects
                .iter()
                .any(|effect| effect["kind"] == "closeWindow")
        {
            ran.effects.push(json!({"kind":"resync"}));
        }
        let freed = self.release();
        for freed in freed {
            caller.delete(&freed.files);
        }
        landed
    }

    pub(super) fn wait_multitrack_operation(&mut self, work: Prepared, ran: &mut Ran) {
        // A new dispatch gets a new run id, including a later batch of the
        // same operation. A duplicate landing cannot consume that batch.
        let run = self.services.resources.new_owner();
        ran.render = Some(Render {
            run,
            steps: work.steps.clone(),
        });
        self.multitrack_waits.insert(run, work);
    }
}

#[cfg(test)]
mod tests;
