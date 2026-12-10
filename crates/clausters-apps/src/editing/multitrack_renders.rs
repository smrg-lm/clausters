//! **A render asked of a multitrack member**: prepared against what the
//! window holds and the defs the engine keeps
//! ([`crate::multitrack::rendering`]), its scores rendered as one operation
//! of the window's multitrack, and then -- the files written and the
//! sources they are the window's -- what it leaves landed in one entry of
//! the history, the tracks sounded and the window drawn again.

use std::collections::HashMap;
use std::sync::Arc;

use clausters_core::wire::ids::IdSpaces;
use serde_json::{Value, json};

use super::multitrack_imports::recorded;
use super::multitrack_operations::Landed;
use super::multitrack_runs::{Tracks, effect, effect_defs, effect_names};
use super::{Caller, Editing, Member, MemberId, Ran};
use crate::application::runtime::Dispatch;
use crate::multitrack::operations::Command;
use crate::multitrack::rendering::{self, Asked, Held, Rendering};
use crate::multitrack::sources::Place;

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
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return Err("the member is not a multitrack".into());
        };
        if !editor.has_document() {
            return Err("no file is open".into());
        }
        // a render's sources go where an import's files do
        let file = editor.file();
        let saved_at = match (&file.save_to, &file.path) {
            (Some(Some(path)), _) | (None, Some(path)) => Some(path.clone()),
            _ => None,
        };
        let place = match saved_at {
            Some(path) => Some(Place::of(&path)),
            None => Place::untitled(editor.project()),
        };
        let (shapes, sources) = editor.read_sources();
        let multitrack = editor.multitrack().clone();
        let mut taken = editor.known_sources();
        let mut fresh = || {
            let id = clausters_document::multitrack::picture::fresh_source(&multitrack, &taken);
            taken.push(id);
            id
        };
        // **the defs what it renders names**, as the engine holds them and
        // as its store keeps them: a render has no store of its own
        let mut named = effect_names(&multitrack);
        if let Asked::Process { processes, .. } = asked {
            named.extend(processes.iter().map(|e| e.def.clone()));
            named.sort();
            named.dedup();
        }
        let (defs, sends) = match self.engine.as_mut() {
            Some(engine) if !named.is_empty() => {
                engine.read_defs(Some(&named));
                (effect_defs(&engine.defs()), engine.def_sends(&named).0)
            }
            _ => (HashMap::new(), Vec::new()),
        };
        let rendering = rendering::prepare(
            asked.clone(),
            &multitrack,
            place.as_ref(),
            Held {
                rate: tracks.rate,
                shapes: &shapes,
                sources: Arc::new(sources),
                defs,
                sends,
            },
            &mut fresh,
        )?;
        for folder in rendering.folders() {
            clausters_core::platform::files::create_dir_all(&folder)
                .map_err(|e| format!("{folder}: {e}"))?;
        }
        let seat = self
            .seats
            .get(member as usize)
            .ok_or("the member is absent")?;
        let Member::Multitrack(editor) = &seat.member else {
            return Err("the member is not a multitrack".into());
        };
        let request = crate::multitrack::operations::Request {
            target: crate::application::operations::Target {
                member,
                object: editor.document_binding(),
                server: seat.server,
            },
            command: Command::Render(Box::new(rendering)),
        };
        let ticket =
            self.multitrack_runtime
                .prepare(editor.as_ref(), &mut self.services, request)?;
        let dispatch = self.multitrack_runtime.next(ticket);
        let waits = matches!(&dispatch, Dispatch::Response(protocol) if protocol.batch.is_some());
        if let Some(Landed::Render(rendering)) =
            self.drive_multitrack_operation(dispatch, caller, ids, ran)
        {
            return self.land_render(member, tracks, *rendering, ids, ran);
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
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> Result<Value, String> {
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return Err("the member is not a multitrack".into());
        };
        let shared = editor.shared();
        let record = {
            let mut multitrack = shared.lock().unwrap_or_else(|e| e.into_inner());
            match rendering.landing(&multitrack)? {
                Some(intent) => recorded(&mut multitrack, &[intent], rendering.asked.label())?,
                // **a render to files** leaves the multitrack as it was
                None => return Ok(rendering.answer()),
            }
        };
        let taken = record.is_some_and(|record| self.record(member, &record, false));
        if !taken {
            // the sources it made are the multitrack's all the same
            self.moved();
        }
        self.sound(member, tracks, ids);
        ran.effects.push(effect("resync", json!({})));
        ran.effects.push(self.told_version());
        self.sources_said(member, ran);
        Ok(rendering.answer())
    }
}
