//! **A render asked of a multitrack member**: prepared against what the
//! window holds and the defs the engine keeps
//! ([`crate::multitrack::rendering`]), its scores rendered as one operation
//! of the window's multitrack, and then -- the files written and the
//! sources they are the window's -- what it leaves landed in one entry of
//! the history, the tracks sounded and the window drawn again.

use std::sync::Arc;

use clausters_core::wire::ids::IdSpaces;
use serde_json::{Value, json};

use super::multitrack_imports::recorded;
use super::multitrack_operations::Landed;
use super::multitrack_runs::{Tracks, effect, effect_defs, effect_names};
use super::{Caller, Editing, Member, MemberId, Ran};
use crate::multitrack::operations::Command;
use crate::multitrack::rendering::{self, Asked, Held, Rendering};

impl Editing {
    /// **A render asked of member `member`**: prepared, its files written
    /// and landed -- at once when it writes nothing (an unfreeze, a list
    /// of processes emptied), once they are written otherwise. Answers the
    /// files and the sources, or that it waits for them.
    pub(super) fn start_render(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        asked: &Asked,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> Result<Value, String> {
        // **a plugin renders in the state it plays in**
        self.capture_plugin_states(member, tracks);
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return Err("the member is not a multitrack".into());
        };
        if !editor.has_document() {
            return Err("no file is open".into());
        }
        // a render's sources go where an import's files do, and what only
        // the window draws in its working folder
        let place = match asked {
            Asked::MeasureSum { .. } => editor
                .workspace()
                .map(|folder| crate::multitrack::sources::Place::at(folder, None)),
            _ => editor.made_place(),
        };
        let (shapes, sources) = editor.read_sources();
        let multitrack = editor.multitrack().clone();
        let mut taken = editor.known_sources();
        let sequences = editor.sequences();
        let played = editor.placed_notes();
        // a sum measured is no source: its number only names its file
        let run = match asked {
            Asked::MeasureSum { .. } => Some(self.services.resources.new_owner()),
            _ => None,
        };
        let mut fresh = || {
            if let Some(run) = run {
                return clausters_document::SourceId(run);
            }
            let id = clausters_document::multitrack::picture::fresh_source(&multitrack, &taken);
            taken.push(id);
            id
        };
        // **the defs what it renders names**, as the engine holds them and
        // as its store keeps them: a render has no store of its own
        let mut named = effect_names(&multitrack);
        if let Asked::Process { processes, .. } = asked {
            named.extend(processes.iter().map(|e| e.def.clone()));
        }
        // and the ones its notes are played by
        named.extend(clausters_editing::notes_playback::instruments(
            &played.events,
        ));
        named.sort();
        named.dedup();
        let (defs, (sends, missing)) = match self.engine.as_mut() {
            Some(engine) if !named.is_empty() => {
                engine.read_defs(Some(&named));
                (effect_defs(&engine.defs()), engine.def_sends(&named))
            }
            _ => Default::default(),
        };
        let mut rendering = rendering::prepare(
            asked.clone(),
            &multitrack,
            place.as_ref(),
            Held {
                rate: tracks.rate,
                shapes: &shapes,
                sources: Arc::new(sources),
                sequences: &sequences,
                defs,
                sends,
                missing,
            },
            &mut fresh,
        )?;
        // **a sum measured again takes the place of the one before**, whose
        // file nothing draws from here on
        if let Asked::MeasureSum { track } = asked
            && let Some(Member::Multitrack(editor)) = self.member_mut(member)
        {
            let files = editor.measuring_sum(*track);
            if !files.is_empty() {
                caller.delete(&files);
            }
        }
        // a render to files never writes over a sound the multitrack reads
        if let Asked::Render {
            render,
            path: Some(path),
            container,
            ..
        } = asked
            && let Some(Member::Multitrack(editor)) = self.member(member)
        {
            editor.files_of(render, path, container.as_deref())?;
        }
        if let Some(Member::Multitrack(editor)) = self.member(member)
            && let Some(folder) = editor.workspace().map(str::to_string)
        {
            rendering.measure_cuts(&folder, self.services.resources.new_owner());
        }
        for folder in rendering.folders() {
            clausters_core::platform::files::create_dir_all(&folder)
                .map_err(|e| format!("{folder}: {e}"))?;
        }
        let (landed, waits) = self.run_multitrack_operation(
            member,
            Command::Render(Box::new(rendering)),
            caller,
            ids,
            ran,
        )?;
        if let Some(Landed::Render(rendering)) = landed {
            return self.land_render(member, tracks, *rendering, caller, ids, ran);
        }
        Ok(json!({ "waits": waits }))
    }

    /// **A render whose files are written, landed**: what it leaves on the
    /// multitrack as one entry of the history, the tracks sounded and the
    /// window drawn again. Answers its files and sources.
    pub(super) fn land_render(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        rendering: Rendering,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> Result<Value, String> {
        if let Asked::MeasureSum { track } = rendering.asked {
            if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
                editor.hold_sum(track, &rendering);
            }
            ran.effects.push(effect("resync", json!({})));
            return Ok(rendering.answer());
        }
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return Err("the member is not a multitrack".into());
        };
        let shared = editor.shared();
        let landing = {
            let multitrack = shared.lock().unwrap_or_else(|e| e.into_inner());
            rendering.landing(&multitrack, editor.rate(), &editor.sources_table())?
        };
        let mut record = {
            let mut multitrack = shared.lock().unwrap_or_else(|e| e.into_inner());
            match landing {
                Some(intent) => recorded(&mut multitrack, &[intent], rendering.asked.label())?,
                // **a render to files** leaves the multitrack as it was
                None => {
                    let answer = rendering.answer();
                    ran.effects
                        .push(effect("wrote", json!({"paths": answer["files"]})));
                    let (said, read) = rendering.wrote();
                    ran.effects
                        .push(effect("say", json!({"reason": said, "news": true})));
                    caller.delete(&read);
                    return Ok(answer);
                }
            }
        };
        // **a join it landed is the window's**, as a join by hand is: its
        // source learned, and held by the entry that names it
        if let (Some(record), Some(Member::Multitrack(editor))) =
            (record.as_mut(), self.member_mut(member))
        {
            editor.hold_joins(record);
        }
        let taken = record.is_some_and(|record| self.record(member, &record, false));
        if !taken {
            // the sources it made are the multitrack's all the same
            self.moved();
        }
        self.sound(
            member,
            tracks,
            clausters_document::multitrack::reach::Reach::ALL,
            ids,
        );
        ran.effects.push(effect("resync", json!({})));
        ran.effects.push(self.told_version());
        self.sources_said(member, ran);
        Ok(rendering.answer())
    }
}
