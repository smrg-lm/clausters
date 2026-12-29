//! **The process in hand, heard on the take as it plays**: the list of
//! effects inserted on what plays, brought up to date wherever a run stops,
//! as the takes the engine reads are. The gain curve needs nothing here: the
//! application reads the take through it ([`crate::takes::HeldTake::gain`]).

use std::collections::HashMap;

use clausters_document::multitrack::nodes::{EffectDef, fit_chain, planned_chain};

use super::run::Rolled;
use super::*;

/// **What a chain is fitted by**: the defs its effects name, as the engine
/// held them at a stamp, so a value dragged asks the engine nothing.
#[derive(Debug, Default)]
pub(super) struct Heard {
    names: Vec<String>,
    stamp: Option<u64>,
    defs: HashMap<String, EffectDef>,
}

impl Session {
    /// **What sounds, brought up to date** with what the editor holds: the
    /// takes the engine reads, and the effects heard over the one that plays.
    /// Answers what the window is told where they are read from other buses.
    pub(super) fn sounded(
        &mut self,
        editing: &mut Editing,
        member: MemberId,
        ids: &mut IdSpaces,
    ) -> Vec<Said> {
        self.listened(editing, member, ids);
        let again = editing.audio_mut(member).map(AudioEditor::heard_again);
        self.hear(editing, member, ids);
        let readings = self.playback.effect_readings();
        let editor = editing.audio_mut(member);
        let told = editor.map(|editor| {
            let mut told = again.unwrap_or_default();
            told.extend(editor.set_heard_readings(readings));
            told.extend(editor.region_told());
            told
        });
        let told = told.into_iter().flatten();
        told.map(super::step::set).collect()
    }

    /// **What plays, as the editor holds it and its window listens to it**:
    /// the takes it reads, the level the output is heard at and the speed they
    /// are read at. A change of speed is one batch, the takes at the new speed
    /// and the transport that counts them, so what plays goes over from one to
    /// the other where it is.
    fn listened(&mut self, editing: &mut Editing, member: MemberId, ids: &mut IdSpaces) {
        let listening = editing.audio(member).map(AudioEditor::listening);
        let speed = listening.map(|listening| listening.speed);
        let recounted = speed.filter(|speed| *speed != self.playback.speed());
        if recounted.is_some()
            && let Some(engine) = editing.engine.as_mut()
        {
            engine.gather();
        }
        retake(editing, member, &mut self.playback, self.rate, ids);
        // steps with nothing to wait for, already carried out by the medium
        if let Some(listening) = listening {
            let _ = self.playback.set_level(listening.gain);
        }
        if let Some(speed) = recounted {
            let _ = self.playback.set_speed(speed);
            if let Some(engine) = editing.engine.as_mut() {
                engine.send_gathered();
            }
        }
    }

    /// **The region heard alone, rendered once what a run did left another
    /// one selected or another take under it**: answers whether the run goes
    /// on to do it. The run ends as it was going to.
    pub(super) fn follow_region(
        &mut self,
        editing: &mut Editing,
        member: MemberId,
        id: u64,
    ) -> bool {
        let Some(run) = self.runs.get(&id).filter(|run| run.follows) else {
            return false;
        };
        // work under way on the take is waited for: the run it is of comes
        // here as it ends
        if editing.audio_at_work(member) {
            return false;
        }
        let result = run.result.clone();
        let editor = editing.audio_mut(member);
        if !editor.is_some_and(AudioEditor::follow_region) {
            return false;
        }
        let render = Task::Operation {
            command: Some(AudioCommand::HearRegion),
            prepared: None,
            repairing: false,
        };
        let tasks = vec![
            render,
            Task::TakeCompleted,
            Task::Rolling(Rolled::Alone),
            Task::Answer(result),
        ];
        self.push(id, tasks);
        true
    }

    /// **Whether what plays stays where it is until the region just selected
    /// is rendered**: there is nothing of it to hear before, so a pass sent
    /// there at once would run over its start in silence. It goes there once
    /// it is ([`Rolled::Alone`]).
    pub(super) fn waits_for_region(&self, editing: &Editing, member: MemberId) -> bool {
        let awaits = editing
            .audio(member)
            .is_some_and(AudioEditor::awaits_region);
        awaits && self.rolls(editing) && self.focused(editing, member)
    }

    /// Whether the engine says the transport rolls.
    pub(super) fn rolls(&self, editing: &Editing) -> bool {
        let transport = self.playback.transport();
        let engine = editing.engine.as_ref();
        transport.is_some_and(|transport| engine.is_some_and(|engine| engine.rolling(transport)))
    }

    /// The list in hand on the file that plays, or on the one in focus while
    /// none does; nothing on it when there is none to hear.
    fn hear(&mut self, editing: &mut Editing, member: MemberId, ids: &mut IdSpaces) {
        let Some(Member::Audio(editor)) = editing.member(member) else {
            return;
        };
        let focused = || editor.playback_file().map(|file| file.id as u64);
        let Some(file) = self.playback.playing().or_else(focused) else {
            return;
        };
        let effects = editor.heard_effects(file);
        if effects.is_empty() && self.playback.heard().is_none() {
            return;
        }
        let on = editor.file_chosen(file);
        let channels = match &on {
            Some(on) => on.len(),
            None => editor.file_channels(file).unwrap_or(1) as usize,
        };
        let mut chain = planned_chain(&effects, channels);
        let mut names: Vec<String> = effects.iter().map(|e| e.def.clone()).collect();
        names.sort();
        names.dedup();
        if let Some(engine) = editing.engine.as_mut().filter(|_| !names.is_empty()) {
            let stamp = Some(engine.def_stamp());
            if self.heard.names != names || self.heard.stamp != stamp {
                engine.read_defs(Some(&names));
                self.heard = Heard {
                    defs: super::super::multitrack_runs::effect_defs(&engine.defs()),
                    names,
                    stamp,
                };
            }
        }
        let mut graphs = Vec::new();
        fit_chain(&mut chain, &self.heard.defs, &mut graphs);
        // an id space run out leaves what was made before it
        let _ = self
            .playback
            .set_chain(file, &chain, &graphs, on.as_deref(), ids);
        let nodes = self.playback.effect_nodes();
        // **a plugin's state given back to the node that plays it**, once
        // for each node, and again when a hand gave it another
        let Some(editor) = editing.audio_mut(member) else {
            return;
        };
        let mut states = Vec::new();
        let given = editor.take_states_given();
        let new = |n: &&(u64, i32)| !editor.heard_nodes().contains(n) || given.contains(&n.0);
        for new in nodes.iter().filter(new) {
            let kept = editor.processes().iter().find(|e| e.id == new.0);
            let state = kept
                .and_then(|effect| Some((effect.state.clone()?, effect.values.clone())))
                .and_then(|(state, values)| {
                    Some((serde_json::from_value::<Vec<u8>>(state).ok()?, values))
                });
            states.extend(state.map(|(state, values)| (new.1, state, values)));
        }
        editor.set_heard_nodes(nodes);
        if let Some(engine) = editing.engine.as_mut() {
            for (node, state, values) in states {
                engine.load_plugin_state(node, &state, &values);
            }
        }
    }
}
