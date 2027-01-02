//! **What is played at the MIDI input, recorded into a roll**: the sequence
//! plays from the position cursor while the engine keeps what comes in
//! ([`super::held::HeldEngine::record_midi`]), and when the pass ends, by
//! itself or because a hand moved it, the notes go into the sequence where
//! they were heard ([`crate::notes::recorded::laid`]), one entry of its
//! history, in every window that shows it.
//!
//! **Nothing is written on the disk**: the notes are the sequence's, and are
//! saved with it.

use clausters_core::timing::tempomap::TempoMap;
use clausters_core::wire::ids::IdSpaces;
use clausters_editing::outputs;
use clausters_editing::recorder::Player;
use serde_json::json;

use super::multitrack_recording::{GROWS, set, tell};
use super::roll_runs::{Roll, effect};
use super::stretch::Stretch;
use super::{Editing, Member, MemberId, Ran};
use crate::notes::recorded::Coming;
use crate::turn::{Leg, Record};

/// The beats a second its file is counted in: only its seconds are read.
const TEMPO: f64 = 2.0;

/// **A roll's recording**: the engine's number for it, and when it goes on.
#[derive(Clone, Debug)]
pub(super) struct Recording {
    id: i64,
    time: Stretch,
    /// The notes of it that came in, as the window draws them.
    coming: Coming,
    /// The engine's clock when they were last drawn.
    grown_at: u64,
}

impl Recording {
    fn new(id: i64, time: Stretch) -> Self {
        Self {
            id,
            time,
            coming: Coming::default(),
            grown_at: 0,
        }
    }
}

fn say(ran: &mut Ran, reason: impl Into<String>) {
    ran.effects
        .push(effect("say", json!({ "reason": reason.into() })));
}

/// What is said of notes recorded where no box plays them.
const PAST_THE_BOX: &str =
    "some of the notes are past the end of the box, which does not play them: lengthen it";

/// How many notes of `sequence` start `end` seconds into it or later.
fn past(sequence: &clausters_document::events::EventSequence, end: f64) -> usize {
    let placed = clausters_editing::notes_playback::placed(sequence);
    placed.events.iter().filter(|e| e.start >= end).count()
}

/// What is said of `notes` recorded, some of them `unheard` past the box.
fn landed(notes: usize, unheard: bool) -> String {
    let line = match notes {
        0 => "recorded the controllers".to_string(),
        1 => "recorded 1 note".to_string(),
        notes => format!("recorded {notes} notes"),
    };
    match unheard {
        true => format!("{line}: {PAST_THE_BOX}"),
        false => line,
    }
}

impl Editing {
    /// **Where the last box over the sequence `shared` stops playing it**, in
    /// seconds of the sequence, over every multitrack open here.
    fn boxes_end(&self, shared: &crate::notes::Shared) -> Option<f64> {
        let editors = self.seats.iter().filter_map(|seat| match &seat.member {
            Member::Multitrack(editor) => editor.boxes_end(shared),
            _ => None,
        });
        editors.reduce(f64::max)
    }

    /// **The record tool of a roll**: a recording begun from where it stands,
    /// or the one under way ended with the transport left rolling.
    pub(super) fn roll_record_asked(
        &mut self,
        member: MemberId,
        roll: &mut Roll,
        pass: (Option<(f64, f64)>, bool),
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) {
        if roll.recording.is_some() {
            self.roll_recorded(member, roll, ids, ran);
        } else if let Err(why) = self.start_roll_recording(member, roll, pass, ids) {
            say(ran, why);
        } else {
            self.draw_roll_recording(member, true, ran);
            tell(ran, "recording what is played".into());
        }
    }

    fn start_roll_recording(
        &mut self,
        member: MemberId,
        roll: &mut Roll,
        (range, looping): (Option<(f64, f64)>, bool),
        ids: &mut IdSpaces,
    ) -> Result<(), String> {
        let Some(Member::Notes(editor)) = self.member_mut(member) else {
            return Err("a page is not recorded into".into());
        };
        // heard as it is played
        editor.arm(true)?;
        let only = editor.midi_input().map(str::to_string);
        let transport = roll
            .playback
            .alloc_transport(ids)
            .map_err(|e| e.to_string())?;
        let engine = self.engine.as_mut().ok_or("the window has no engine")?;
        let (rate, cursor) = (roll.rate, roll.cursor);
        if engine.rolling(transport)
            && let Some(here) = engine.position(transport)
        {
            let time = Stretch::joining(roll.playback.pass(), here, engine.clock(), rate);
            let id = engine.record_midi(transport, time.start, only)?;
            roll.recording = Some(Recording::new(id, time));
            return Ok(());
        }
        let shared = self
            .shown_sequence(member)
            .ok_or("this window shows no sequence")?;
        let sequence = shared.lock().unwrap_or_else(|e| e.into_inner());
        let (start, pass) = (roll.playback).space(&sequence, cursor, range, looping, rate);
        let time = Stretch::of(start, &pass);
        let engine = self.engine.as_mut().ok_or("the window has no engine")?;
        let id = engine.record_midi(transport, start, only)?;
        if let Err(why) = roll.playback.roll(&sequence, start, pass, rate, ids) {
            engine.drop_midi(id);
            return Err(why.to_string());
        }
        roll.recording = Some(Recording::new(id, time));
        Ok(())
    }

    /// **The recording of `roll` ended, if there is one**, before its transport
    /// moves: what was played goes into the sequence.
    pub(super) fn roll_recorded(
        &mut self,
        member: MemberId,
        roll: &mut Roll,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) {
        let Some(Recording { id, mut time, .. }) = roll.recording.take() else {
            return;
        };
        self.draw_roll_recording(member, false, ran);
        let (Some(shared), Some(engine)) = (self.shown_sequence(member), self.engine.as_mut())
        else {
            return;
        };
        time.seen(engine.as_ref(), roll.playback.transport());
        let lasted = time.lasted(engine.clock());
        let played = engine
            .recorded_midi(id, &TempoMap::new(TEMPO), 0)
            .and_then(|bytes| crate::notes::recorded::take_of(&bytes));
        let take = match played {
            Ok(Some(take)) if lasted > 0 => take,
            Ok(_) => return say(ran, "nothing was played"),
            Err(why) => return say(ran, format!("nothing was recorded: {why}")),
        };
        let passes = time.passes(lasted, 0, None, roll.rate);
        let boxes = self.boxes_end(&shared);
        let mut unheard = false;
        let change = {
            let mut sequence = shared.lock().unwrap_or_else(|e| e.into_inner());
            let laid = crate::notes::recorded::laid(&sequence, &take, &passes);
            if let Some(end) = boxes {
                unheard = past(&laid, end) > past(&sequence, end);
            }
            let sequence_now = Box::new(laid);
            sequence.edit(clausters_document::events::EventsIntent::Restore {
                sequence: sequence_now,
            })
        };
        match change {
            Ok(change) if change.applied => {
                let leg = Leg {
                    forward: json!({"edit": change.forward}),
                    backward: json!(change.backward),
                    ..Leg::default()
                };
                let record = Record {
                    label: "record".into(),
                    legs: vec![leg],
                };
                if !self.record(member, &record, false) {
                    self.moved();
                }
                self.handle_told(member, roll, &shared, ids, ran);
                tell(ran, landed(take.events.len(), unheard));
            }
            Ok(_) => say(ran, "nothing was played"),
            Err(why) => say(ran, format!("nothing was recorded: {why}")),
        }
    }

    /// The recording of `roll` thrown away, with its window.
    pub(super) fn drop_roll_recording(&mut self, roll: &mut Roll) {
        if let (Some(recording), Some(engine)) = (roll.recording.take(), self.engine.as_mut()) {
            engine.drop_midi(recording.id);
        }
    }

    /// The window told that a recording began or ended: its roll paints what is
    /// played, where it does, only outside one.
    fn draw_roll_recording(&mut self, member: MemberId, on: bool, ran: &mut Ran) {
        let version = self.version();
        let since = on.then(|| self.services.histories.selected_history().position());
        if let Some(Member::Notes(editor)) = self.member_mut(member) {
            editor.set_recording(since);
            let told = editor.resync_all(version);
            ran.effects.push(effect("echo", json!({ "answer": told })));
            ran.effects.extend(editor.none_grown().map(set));
        }
    }

    /// **The rolls that were recording, ended** with the engine's device, each
    /// with what its window is told.
    pub(super) fn rolls_cut(&mut self, ids: &mut IdSpaces) -> Vec<(MemberId, Ran)> {
        let members: Vec<MemberId> = (self.rolls.iter())
            .filter(|(_, roll)| roll.recording.is_some())
            .map(|(member, _)| *member)
            .collect();
        let mut out = Vec::new();
        for member in members {
            if let Some(mut roll) = self.rolls.remove(&member) {
                let mut ran = Ran::default();
                self.roll_recorded(member, &mut roll, ids, &mut ran);
                self.rolls.insert(member, roll);
                out.push((member, ran));
            }
        }
        out
    }

    /// **The rolls whose recording is over by itself**, each with what its
    /// window is told.
    pub(super) fn roll_recordings(&mut self, ids: &mut IdSpaces) -> Vec<(MemberId, Ran)> {
        let recording: Vec<MemberId> = (self.rolls.iter())
            .filter(|(_, roll)| roll.recording.is_some())
            .map(|(member, _)| *member)
            .collect();
        let mut out = Vec::new();
        for member in recording {
            let Some(mut roll) = self.rolls.remove(&member) else {
                continue;
            };
            let mut ran = Ran::default();
            if self.roll_is_over(&mut roll) {
                self.roll_recorded(member, &mut roll, ids, &mut ran);
            } else {
                self.draw_roll_grown(member, &mut roll, &mut ran);
            }
            self.rolls.insert(member, roll);
            if !ran.effects.is_empty() {
                out.push((member, ran));
            }
        }
        out
    }

    /// **What was played since it was last drawn**, drawn over the roll's
    /// notes where it will go into them: ten times a second of the engine's,
    /// and nothing while nothing is played.
    fn draw_roll_grown(&mut self, member: MemberId, roll: &mut Roll, ran: &mut Ran) {
        let (Some(engine), Some(Member::Notes(editor)), Some(recording)) = (
            self.engine.as_ref(),
            self.member(member),
            roll.recording.as_mut(),
        ) else {
            return;
        };
        let clock = engine.clock();
        if clock.abs_diff(recording.grown_at) < (GROWS * roll.rate) as u64 {
            return;
        }
        recording.grown_at = clock;
        let coming = &mut recording.coming;
        let Some(came) = engine.midi_since(recording.id, coming.read()) else {
            return;
        };
        coming.take(&came.messages);
        let passes = (recording.time).passes(came.now.max(0) as u64, 0, None, roll.rate);
        let pieces = coming.pieces(&passes, roll.rate, editor.rate());
        if let Some(Member::Notes(editor)) = self.member_mut(member) {
            ran.effects.extend(editor.grown(pieces).map(set));
        }
    }

    fn roll_is_over(&self, roll: &mut Roll) -> bool {
        let (Some(engine), Some(recording)) = (self.engine.as_ref(), roll.recording.as_mut())
        else {
            return false;
        };
        let transport = roll.playback.transport();
        recording.time.seen(engine.as_ref(), transport);
        let under_way = transport.is_some_and(|t| engine.rolling(t));
        recording.time.over(engine.clock(), under_way, roll.rate)
    }

    /// **What comes in heard through the sequence's own instrument** while the
    /// roll is armed: what its last note plays, or the default.
    pub(super) fn hear_roll(&mut self, member: MemberId, roll: &mut Roll, ids: &mut IdSpaces) {
        let armed = match self.member(member) {
            Some(Member::Notes(editor)) if editor.armed() => Some(editor.midi_input()),
            _ => None,
        };
        let Some(only) = armed.map(|only| only.map(str::to_string)) else {
            let _ = roll.playback.hear(None, ids);
            return;
        };
        let output = match self.member(member) {
            Some(Member::Notes(editor)) => editor.midi_output().map(str::to_string),
            _ => None,
        };
        if let Some(port) = output {
            let notes = (self.engine.as_mut()).and_then(|e| e.midi_bus(ids, only.as_deref()));
            let player = notes.map(|notes| outputs::player(&port, notes));
            let _ = roll.playback.hear(player, ids);
            return;
        }
        let def = self
            .roll_with(member, |sequence| {
                let mut notes = sequence.events.iter().rev();
                notes.find_map(|e| clausters_editing::notes_playback::voice_of(e.keys()))
            })
            .flatten()
            .map_or_else(|| "default".to_string(), |voice| voice.def);
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        if roll.player.as_ref().is_none_or(|(held, _)| *held != def) {
            let rows = engine.defs();
            let row = rows.iter().find(|row| row["name"] == def.as_str());
            let outputs = row.and_then(|row| row["outputs"].as_u64()).unwrap_or(2);
            roll.player = Some((def.clone(), outputs.max(1) as usize));
        }
        let channels = roll.player.as_ref().map_or(2, |(_, channels)| *channels);
        let player = engine.midi_bus(ids, only.as_deref()).map(|notes| Player {
            def,
            one_node: false,
            channels,
            controls: Default::default(),
            notes,
        });
        // an id space run out leaves it unheard
        let _ = roll.playback.hear(player, ids);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::EventSequence;
    use clausters_document::events::Event;

    /// Two beats a second: a note on beat 3 starts at a second and a half.
    #[test]
    fn a_note_is_past_a_box_by_where_it_starts() {
        let note = |beat: f64| Event::new(beat, json!({"midinote": 60, "sustain": 2.0}));
        let sequence = EventSequence::new(vec![note(0.0), note(1.0), note(3.0)]);
        let starts: Vec<f64> = clausters_editing::notes_playback::placed(&sequence)
            .events
            .iter()
            .map(|e| e.start)
            .collect();
        assert_eq!(past(&sequence, starts[2]), 1);
        assert_eq!(past(&sequence, starts[1]), 2);
        assert_eq!(past(&sequence, starts[2] + 0.1), 0);
    }

    /// **Notes past the box are news of a recording that landed**, in the one
    /// line that counts them, and no refusal.
    #[test]
    fn what_landed_past_the_box_is_said_with_the_count() {
        assert_eq!(landed(1, false), "recorded 1 note");
        let line = landed(4, true);
        assert!(line.starts_with("recorded 4 notes: some"), "{line}");
    }
}
