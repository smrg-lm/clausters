//! **Files brought into a multitrack member**: an import prepared
//! ([`crate::multitrack::import`]), the files it makes made as one
//! operation of the window's multitrack, and then -- the takes the window's --
//! placed by the document's rule in one entry of the history, sounded, and
//! the peaks nobody had measured.

use clausters_core::wire::ids::IdSpaces;
use clausters_document::SourceId;
use clausters_document::multitrack::edit::payload;
use clausters_document::multitrack::handle;
use clausters_document::timebase::Second;
use clausters_editing::apply::Step;
use serde_json::{Value, json};

use super::multitrack_runs::{Tracks, effect};
use super::{Caller, Editing, Member, MemberId, Ran};
use crate::application::runtime::Dispatch;
use crate::multitrack::import::{self, Folders, Importing, Kind, Request};
use crate::multitrack::operations::Command;
use crate::multitrack::sources::Place;
use crate::turn::{Leg, Record};

impl Editing {
    /// **Regions of `placed` put on the tracks** by the document's rule
    /// (`clausters_document::multitrack::import::place`): at `at`, the first
    /// on `track` and each further one below it, with the tempo map an
    /// import brings, as one entry of the history called `label`. What an
    /// import places, and what a drop of the multitrack's own sources does.
    /// The tracks they land on, or `None` where it placed nothing; a
    /// refusal is said.
    #[allow(clippy::too_many_arguments)] // one call, the import's and a drop's
    pub(super) fn place(
        &mut self,
        member: MemberId,
        at: Second,
        track: Option<clausters_document::NodeId>,
        placed: &[clausters_document::multitrack::import::Imported],
        tempo: Option<Vec<clausters_document::multitrack::Tempo>>,
        label: &str,
        ran: &mut Ran,
    ) -> Option<Vec<clausters_document::NodeId>> {
        let policies = match self.member(member) {
            Some(Member::Multitrack(editor)) => editor.policies(),
            _ => return None,
        };
        let landed = self.landed_as(member, label, ran, &|multitrack| {
            let intent = clausters_document::multitrack::import::place(
                multitrack,
                at,
                track.filter(|t| multitrack.track(*t).is_some()),
                placed,
            )?;
            // the tracks, and the tempo map the import brings, one entry:
            // what is fixed on beats moves with the map
            // (`clausters_document::multitrack::beats::retempo`)
            let mut intents = vec![intent];
            if let Some(tempo) = &tempo {
                let mut placed = multitrack.clone();
                handle::apply(&mut placed, &intents[0], false);
                intents.extend(clausters_document::multitrack::beats::retempo(
                    &placed, tempo, &policies,
                ));
            }
            Ok(intents)
        });
        if let (true, Some(Member::Multitrack(editor))) =
            (landed.is_some(), self.member_mut(member))
        {
            editor.placed_again(placed.iter().map(|one| one.source));
        }
        landed
    }

    /// **What the window makes of a file, landed** as one entry of the history
    /// called `label`: the intents `land` answers over the multitrack as it
    /// is. The tracks new regions are on, or `None` where it was refused,
    /// which is said.
    fn landed_as(
        &mut self,
        member: MemberId,
        label: &str,
        ran: &mut Ran,
        land: &dyn Fn(
            &clausters_document::multitrack::Multitrack,
        ) -> Result<
            Vec<clausters_document::multitrack::edit::MultitrackIntent>,
            String,
        >,
    ) -> Option<Vec<clausters_document::NodeId>> {
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return None;
        };
        let shared = editor.shared();
        let mut made = Vec::new();
        let record = {
            let mut multitrack = shared.lock().unwrap_or_else(|e| e.into_inner());
            let intents = match land(&multitrack) {
                Ok(intents) => intents,
                Err(why) => {
                    ran.effects.push(effect("say", json!({ "reason": why })));
                    return None;
                }
            };
            let before: Vec<_> = multitrack.regions().map(|r| r.id).collect();
            match recorded(&mut multitrack, &intents, label) {
                Ok(record) => {
                    let new = |t: &&clausters_document::multitrack::Track| {
                        let mut regions = t.take_lanes.iter().flat_map(|l| &l.regions);
                        regions.any(|r| !before.contains(&r.id))
                    };
                    made.extend(multitrack.tracks.iter().filter(new).map(|t| t.id));
                    record
                }
                Err(why) => {
                    ran.effects.push(effect("say", json!({ "reason": why })));
                    return None;
                }
            }
        };
        let taken = record.is_some_and(|record| self.record(member, &record, false));
        if !taken {
            self.moved();
        }
        Some(made)
    }

    /// **The tracks what the window placed is on, brought into view**: told
    /// once the window has them.
    fn seen(&mut self, member: MemberId, made: Vec<clausters_document::NodeId>, ran: &mut Ran) {
        let version = self.version;
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            let told = editor.reveal(made);
            if !told.is_empty() {
                let answer = clausters_editing::conversation::answer(0, version, None, told);
                ran.effects.push(effect("echo", json!({"answer": answer})));
            }
        }
    }

    /// **The multitrack's own sources placed**, as a drop of its list's
    /// rows or a client's `place` asks: regions of their whole takes by the
    /// rule an import places by, one entry of the history, the tracks
    /// sounded and the window drawn again. Answers the regions' sources.
    pub(super) fn place_sources(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        placing: &crate::multitrack::editor::Placing,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> Result<Value, String> {
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return Err("the member is not a multitrack".into());
        };
        if !editor.has_document() {
            return Err("no file is open".into());
        }
        let placed = editor.placed(&placing.sources)?;
        let at = placing.at.unwrap_or(editor.cursor()).max(0.0);
        let track = placing.track.map(clausters_document::NodeId);
        let label = match &placed[..] {
            [
                clausters_document::multitrack::import::Imported {
                    name: Some(name), ..
                },
            ] => format!("place {name}"),
            placed => format!("place {} sources", placed.len()),
        };
        let Some(made) = self.place(member, Second(at), track, &placed, None, &label, ran) else {
            return Err("the sources were not placed".into());
        };
        self.sound(
            member,
            tracks,
            clausters_document::multitrack::reach::Reach::ALL,
            ids,
        );
        ran.effects.push(effect("resync", json!({})));
        ran.effects.push(self.told_version());
        self.sources_said(member, ran);
        self.seen(member, made, ran);
        let sources: Vec<u64> = placing.sources.iter().map(|s| s.0).collect();
        Ok(json!({"sources": sources}))
    }

    /// **A source's statistics measured**, for the inspector and the client
    /// that asked: the run ends when the measure lands.
    pub(super) fn analyze_source(
        &mut self,
        member: MemberId,
        source: clausters_document::SourceId,
        ran: &mut Ran,
    ) -> Result<(), String> {
        let seat = self
            .seats
            .get(member as usize)
            .ok_or("the member is absent")?;
        let Member::Multitrack(editor) = &seat.member else {
            return Err("the member is not a multitrack".into());
        };
        if editor.take(source).is_none() {
            return Err(format!("source {} is no take of the multitrack", source.0));
        }
        let request = crate::multitrack::operations::Request {
            target: crate::application::operations::Target {
                member,
                object: editor.document_binding(),
                server: seat.server,
            },
            command: Command::Analyze(source),
        };
        let ticket =
            self.multitrack_runtime
                .prepare(editor.as_ref(), &mut self.services, request)?;
        let Dispatch::Response(protocol) = self.multitrack_runtime.next(ticket) else {
            unreachable!("a measure waits on its batch");
        };
        self.wait_multitrack_operation(protocol.batch.expect("a measure's batch"), ran);
        Ok(())
    }

    /// **The list of the sources and its inspector, corrected** where the
    /// window shows them: what a placement, an import and a measure move.
    pub(super) fn sources_said(&mut self, member: MemberId, ran: &mut Ran) {
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return;
        };
        for correction in editor.sources_corrections() {
            ran.effects
                .push(json!({"kind": "set", "widget": correction.widget,
                "props": correction.props}));
        }
    }

    /// **An import asked of member `member`**: its files prepared against
    /// what the window holds, then made and placed -- at once when there is
    /// nothing to make, once the steps land otherwise. Answers the sources
    /// the files became.
    pub(super) fn start_import(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        request: &Request,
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
        // one with no file yet has a place when the host is in a project
        let place = editor.made_place();
        let work = Place::at(editor.workspace().unwrap_or_default(), None);
        let at = request.at.unwrap_or(editor.cursor()).max(0.0);
        let multitrack = editor.multitrack().clone();
        let empty = multitrack.regions().next().is_none();
        let mut taken = editor.known_sources();
        let mut fresh = || {
            let id = clausters_document::multitrack::picture::fresh_source(&multitrack, &taken);
            taken.push(id);
            id
        };
        // a file is one source, however many times it is brought in
        let mut read: std::collections::HashMap<String, clausters_document::SourceId> = editor
            .takes()
            .map(|(id, file)| (file.path.to_string(), id))
            .collect();
        let mut source_of = |path: Option<&str>| match path {
            Some(path) => *read.entry(path.to_string()).or_insert_with(&mut fresh),
            None => fresh(),
        };
        let folders = Folders {
            doc: place.as_ref(),
            work: &work,
        };
        let importing = match request.kind {
            Kind::Notes => {
                // over the time range, unless one end is said
                let range = editor.range().filter(|_| request.at.is_none());
                let to = request.end.or(range.map(|(_, to)| to));
                let on = (request.track.map(clausters_document::NodeId))
                    .or_else(|| editor.held_tracks().first().copied());
                let from = range.map_or(at, |(from, _)| from);
                import::notes(&multitrack, (from, to), on, fresh())?
            }
            Kind::Audio => import::audio(request, folders, at, &mut source_of, &mut |p| {
                caller.header(p)
            })?,
            Kind::Midi => import::midi(request, at, empty, &mut fresh, &mut |path| {
                clausters_core::platform::files::read(path).map_err(|e| e.to_string())
            })?,
        };
        // refused before anything is made: a file no track takes is no source
        if importing.place {
            let placed: Vec<_> = importing.files.iter().map(|f| f.placed.clone()).collect();
            let track = importing.track.filter(|t| multitrack.track(*t).is_some());
            let landed = clausters_document::multitrack::import::place(
                &multitrack,
                Second(importing.at),
                track,
                &placed,
            )?;
            recorded(&mut multitrack.clone(), &[landed], &importing.label)?;
        }
        // what a copy or a decode writes -- the file, and a decode's peaks
        // too -- goes into folders that are there
        let makes = importing.makes();
        let folders: std::collections::BTreeSet<&std::path::Path> = makes
            .iter()
            .flat_map(Step::writes)
            .filter_map(|path| std::path::Path::new(path).parent())
            .collect();
        for folder in folders {
            clausters_core::platform::files::create_dir_all(folder)
                .map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        let sources: Vec<u64> = importing.files.iter().map(|f| f.source.0).collect();
        let (landed, waits) = self.run_multitrack_operation(
            member,
            Command::Import(Box::new(importing)),
            caller,
            ids,
            ran,
        )?;
        if let Some(super::multitrack_operations::Landed::Import(importing)) = landed {
            let measures = self.place_import(member, tracks, *importing, ids, ran);
            return Ok(json!({"sources": sources, "waits": measures}));
        }
        Ok(json!({"sources": sources, "waits": waits}))
    }

    /// [`Self::measure_multitrack`], the folders the peaks go into made first.
    fn measure_in_folders(
        &mut self,
        member: MemberId,
        measured: Vec<(SourceId, String, Step)>,
        ran: &mut Ran,
    ) -> Result<(), String> {
        for (_, peaks, _) in &measured {
            if let Some(folder) = std::path::Path::new(peaks).parent() {
                let _ = clausters_core::platform::files::create_dir_all(folder);
            }
        }
        self.measure_multitrack(member, measured, ran)
    }

    /// **A source whose file is missing, read from where it is now**, and with
    /// it every other missing one whose file is beside that by its name, since
    /// what moves is mostly a folder. No entry of the history: what the
    /// tracks hold is what it was. Refused, with why, for a file that does not
    /// read; one that is not of the length the source had is said.
    pub(super) fn find_source(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        finding: &crate::multitrack::editor::Finding,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> Result<(), String> {
        use clausters_document::file::Source;
        use clausters_document::{Document, Lifetime};
        let scores = self.scores.0.clone();
        let Some(Member::Multitrack(editor)) = self.member_mut(member) else {
            return Err("the member is not a multitrack".into());
        };
        let place = editor.read_place();
        let folder = std::path::Path::new(&finding.path).parent();
        let beside = |was: &str| {
            let path = folder?.join(crate::files::name(was));
            let there = clausters_core::platform::files::exists(&path);
            there.then(|| path.to_string_lossy().into_owned())
        };
        let mut doc = crate::multitrack::file::MultitrackFile::new(Document::empty());
        for (id, was) in editor.gone_files(&place) {
            let found = if id == finding.source {
                Some(finding.path.clone())
            } else {
                beside(&was)
            };
            if let Some(path) = found {
                doc.sources
                    .insert(id, Source::file(path, Lifetime::Session));
            }
        }
        let mut resolved = crate::multitrack::sources::resolve(
            &doc,
            &place,
            &mut |file| caller.header(file),
            scores.as_ref(),
        );
        for (id, why) in &resolved.unresolved {
            if *id == finding.source {
                return Err(why.clone());
            }
            doc.sources.remove(id);
        }
        let others = doc.sources.len().saturating_sub(1);
        let measured = std::mem::take(&mut resolved.measure);
        let name = crate::files::name(&finding.path);
        let frames = resolved.takes.get(&finding.source).map(|file| file.frames);
        let was = editor.frames_of(finding.source);
        let mut said = format!("found {name}");
        if others > 0 {
            let noun = if others == 1 { "file" } else { "files" };
            said += &format!(" and {others} more missing {noun} beside it");
        }
        if was.zip(frames).is_some_and(|(was, now)| was != now) {
            said += ", which is not of the length it was";
        }
        editor.found(std::mem::take(&mut doc.file.sources), resolved);
        self.moved();
        self.sound(
            member,
            tracks,
            clausters_document::multitrack::reach::Reach::ALL,
            ids,
        );
        ran.effects.push(effect("resync", json!({})));
        ran.effects.push(self.told_version());
        self.sources_said(member, ran);
        ran.effects
            .push(effect("say", json!({"reason": said, "news": true})));
        if !measured.is_empty() {
            self.measure_in_folders(member, measured, ran)?;
        }
        Ok(())
    }

    /// **An import whose takes are the window's, placed**: the tracks as
    /// the document's rule leaves them, one entry of the history, the
    /// tracks sounded and the window drawn again, and the peaks no file had
    /// measured. Whether it waits on that measurement, which then ends the
    /// import's run with what it answers.
    pub(super) fn place_import(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        importing: Importing,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> bool {
        if !matches!(self.member(member), Some(Member::Multitrack(_))) {
            return false;
        }
        let sources: Vec<u64> = importing.files.iter().map(|f| f.source.0).collect();
        let mut made = Vec::new();
        if importing.place {
            let placed: Vec<_> = importing.files.iter().map(|f| f.placed.clone()).collect();
            let at = Second(importing.at);
            let on = if importing.recorded.is_empty() {
                self.place(
                    member,
                    at,
                    importing.track,
                    &placed,
                    importing.tempo.clone(),
                    &importing.label,
                    ran,
                )
            } else {
                self.landed_as(member, &importing.label, ran, &|multitrack| {
                    let landed = clausters_document::multitrack::recording::land(
                        multitrack,
                        &importing.recorded,
                    );
                    landed.map(|intent| vec![intent])
                })
            };
            let Some(on) = on else {
                return false;
            };
            made = on;
        } else {
            self.moved();
        }
        // the files are the multitrack's sources, on a track or on none, and
        // whatever becomes of the boxes that read them
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            editor.list_sources(importing.files.iter().map(|f| f.source));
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
        self.seen(member, made, ran);
        let mut lines = Vec::new();
        if let (false, Some(Member::Multitrack(editor))) =
            (importing.recorded.is_empty(), self.member(member))
        {
            let on: Vec<_> = importing.recorded.iter().map(|r| r.track).collect();
            let on = super::multitrack_recording::on_tracks(&editor.multitrack(), &on);
            let line = if importing.place {
                format!("recorded on {on}")
            } else {
                format!("nothing of {on} fell in the punch: its file is a source")
            };
            lines.push(line);
        }
        if !importing.unplaced.is_empty() {
            lines.push(format!(
                "the track of {} was removed: what it recorded is a source",
                importing.unplaced.join(", ")
            ));
        }
        let recorded = !lines.is_empty();
        if recorded {
            super::multitrack_recording::tell(ran, lines.join("; "));
        }
        let measured: Vec<_> = importing
            .files
            .into_iter()
            .filter_map(|f| f.measure.map(|(peaks, step)| (f.source, peaks, step)))
            .map(|(source, peaks, mut step)| {
                // what the progress names is what was done
                if let (true, Step::Measure { label, .. }) = (recorded, &mut step) {
                    *label = "Record".into();
                }
                (source, peaks, step)
            })
            .collect();
        if !measured.is_empty() {
            match self.measure_in_folders(member, measured, ran) {
                Ok(()) => {
                    if let Some(render) = &ran.render {
                        self.import_ends
                            .insert(render.run, json!({"sources": sources, "waits": false}));
                        return true;
                    }
                }
                Err(why) => ran.effects.push(effect("say", json!({ "reason": why }))),
            }
        }
        false
    }
}

/// **`intents` applied to `multitrack` as one entry of the history called
/// `label`**: each leg forward and the state it replaced, or the entry
/// refused whole -- what the first of them that does not apply leaves taken
/// back, and why it did not. None when nothing changed.
pub(super) fn recorded(
    multitrack: &mut clausters_document::multitrack::Multitrack,
    intents: &[clausters_document::multitrack::edit::MultitrackIntent],
    label: &str,
) -> Result<Option<Record>, String> {
    let (mut legs, mut undo) = (Vec::new(), Vec::new());
    for intent in intents {
        let applied = handle::apply(multitrack, intent, true);
        if !applied.applied {
            // what the entry already did is taken back
            for back in undo.iter().rev() {
                handle::apply(multitrack, back, false);
            }
            return Err(applied
                .reason
                .unwrap_or_else(|| format!("the {label} was refused")));
        }
        if let Some(current) = applied.current {
            undo.push(current.clone());
            legs.push(Leg {
                holds_forward: Vec::new(),
                holds_backward: Vec::new(),
                key: String::new(),
                forward: json!({ "edit": payload(intent).0 }),
                backward: payload(&current).0,
            });
        }
    }
    Ok((!legs.is_empty()).then(|| Record {
        label: label.to_string(),
        legs,
    }))
}
