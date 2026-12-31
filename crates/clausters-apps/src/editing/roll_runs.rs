//! **A roll's coordinator**: every action of a notes member opened over a
//! box's sequence -- a gesture, the space bar, a close -- carried out in the
//! application that holds its engine.
//!
//! The roll plays as a client's notes editor does: its sequence on an event
//! lane of a transport of its own ([`NotesPlayback`]), taken from the
//! engine's ids when the window opens, so its play cursor is its own and a
//! pass over it never moves the multitrack's. An edit is heard while it
//! plays, and so is an undo the multitrack's window walks over it, since the
//! two are one history.

use clausters_core::wire::ids::IdSpaces;
use clausters_document::history::{Direction, GO_TO_STATE};
use clausters_editing::apply::Medium;
use clausters_editing::notes_playback::NotesPlayback;
use clausters_editing::playback::End;
use serde_json::{Value, json};

use super::{Editing, Member, MemberId, Raised, Ran};
use crate::notes::editor::NotesEditor;
use crate::turn::{Event, Kind};

/// **One roll's playback**, and its position cursor.
#[derive(Debug)]
pub(super) struct Roll {
    pub(super) playback: NotesPlayback<Box<dyn Medium + Send>>,
    pub(super) rate: f64,
    /// The position cursor, a beat of the sequence: where a play starts and
    /// a stop goes back to.
    pub(super) cursor: f64,
    /// The recording under way.
    pub(super) recording: Option<super::roll_recording::Recording>,
    /// The def that plays what comes in, and how many channels it writes.
    pub(super) player: Option<(String, usize)>,
}

impl Roll {
    /// **Member `member`'s playback**: a roll's passes roll on past its
    /// notes, as a multitrack's do, and a page's stop with its score, unless
    /// the reader chose otherwise, until the end switch is turned.
    pub(super) fn new(editing: &mut Editing, member: MemberId) -> Option<Roll> {
        let end = editing.roll_start_end(member);
        let engine = editing.engine.as_mut()?;
        let mut playback = NotesPlayback::in_medium(engine.medium()).ending(end);
        playback.set_outputs(engine.outputs());
        Some(Roll {
            rate: engine.rate(),
            playback,
            cursor: 0.0,
            recording: None,
            player: None,
        })
    }
}

/// A window's effect.
pub(super) fn effect(kind: &str, fields: Value) -> Value {
    let mut value = json!({"kind": kind});
    if let (Some(map), Value::Object(more)) = (value.as_object_mut(), fields) {
        map.extend(more);
    }
    value
}

/// A pass's `range` (`[start, end]` in beats) and its loop switch.
fn pass(value: &Value) -> (Option<(f64, f64)>, bool) {
    let range = value["range"]
        .as_array()
        .and_then(|r| Some((r.first()?.as_f64()?, r.get(1)?.as_f64()?)));
    (range, value["looping"].as_bool().unwrap_or(false))
}

impl Editing {
    /// **A message of a roll's window** -- a notes member opened over a box's
    /// sequence -- as the editing context takes it: the turn recorded, the
    /// window answered, every other window the edit moved corrected (the
    /// multitrack's box over the same notes) and what plays the sequence handed
    /// it again, and the roll's own pass asked. `ids` are the engine's, which
    /// the roll's transport is taken from.
    pub(crate) fn notes_act(
        &mut self,
        member: MemberId,
        action: &Value,
        ids: &mut IdSpaces,
    ) -> Ran {
        let mut roll = match self.rolls.remove(&member) {
            Some(roll) => roll,
            None => match Roll::new(self, member) {
                Some(roll) => roll,
                None => {
                    return Ran {
                        end: Some(Err(Raised {
                            kind: "runtime".into(),
                            message: "the roll has no engine".into(),
                        })),
                        ..Ran::default()
                    };
                }
            },
        };
        let mut ran = Ran::default();
        self.send_roll(member, &mut roll);
        let open = self.roll_run(member, &mut roll, action, ids, &mut ran);
        if open && self.send_roll(member, &mut roll) {
            self.roll_update(member, &mut roll, ids);
        }
        self.hear_roll(member, &mut roll, ids);
        // **a display panel whose lanes moved is drawn again**, whatever
        // moved them: a switch is a widget, which no correction adds
        let stale = matches!(self.member(member), Some(Member::Notes(e)) if e.panel_stale());
        if open && stale && !ran.effects.iter().any(|e| e["kind"] == "publish") {
            ran.effects.push(effect("publish", json!({})));
        }
        if open {
            self.rolls.insert(member, roll);
        } else {
            self.drop_roll_recording(&mut roll);
            let _ = roll.playback.close(ids);
            self.left_unwindowed(member);
        }
        ran
    }

    /// Carries `action` out on `roll`; answers whether the roll stays open.
    fn roll_run(
        &mut self,
        member: MemberId,
        roll: &mut Roll,
        action: &Value,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> bool {
        match action["verb"].as_str().unwrap_or_default() {
            "event" => {
                let event = Event {
                    addr: action["addr"].as_str().unwrap_or_default().to_string(),
                    args: action["args"].as_array().cloned().unwrap_or_default(),
                };
                if let Some(Member::Notes(editor)) = self.member_mut(member) {
                    editor.stand(roll.cursor);
                }
                // what is being recorded is part of what is saved, or asked
                // about before it is left
                if event
                    .args
                    .get(3)
                    .and_then(Value::as_str)
                    .is_some_and(|tag| {
                        crate::notes::editor::FILE_VERBS.contains(&tag) || tag == "close"
                    })
                {
                    self.roll_recorded(member, roll, ids, ran);
                }
                let Some(turned) = self.event(member, &event) else {
                    ran.end = Some(Ok(json!(false)));
                    return true;
                };
                for corrected in &turned.corrections {
                    ran.effects
                        .push(effect("echo", json!({"answer": corrected.answer})));
                }
                // whether the notes may have moved with the step
                let stepped = turned
                    .stepped
                    .as_ref()
                    .is_some_and(|s| self.roll_stepped(member, s, ids, ran));
                let super::Outcome::Notes(outcome) = turned.outcome else {
                    ran.end = Some(Ok(json!(false)));
                    return true;
                };
                if outcome.turn == Kind::Closed {
                    self.roll_recorded(member, roll, ids, ran);
                    ran.effects.push(self.roll_closing(member, "closedWindow"));
                    ran.end = Some(Ok(json!(false)));
                    return false;
                }
                ran.effects
                    .push(effect("echo", json!({"answer": outcome.answer})));
                // the panel shown or hidden: the window drawn again
                if outcome.restructure {
                    ran.effects.push(effect("publish", json!({})));
                }
                // **a conversion's copy**, for the host to open in a roll of
                // its own: the sequence here is unchanged
                if let Some(converted) = outcome.converted.clone() {
                    ran.effects.push(effect("converted", converted));
                }
                // **files let go over the roll**, for the host to open, each
                // in a roll of its own
                // **a copy or a cut of notes**, on the clipboard
                if let Some(document) = &outcome.clipboard {
                    self.on_clipboard(member, document, ran);
                }
                if !outcome.opens.is_empty() {
                    ran.effects.push(effect(
                        "open_files",
                        json!({"app": "notes", "paths": outcome.opens}),
                    ));
                }
                if outcome.changed
                    && let Some(shared) = self.shown_sequence(member)
                {
                    self.hear_sequence(&shared, ids);
                }
                if outcome.changed || stepped {
                    self.roll_update(member, roll, ids);
                }
                // **what waits for a save waits until it is confirmed**, and
                // stays when it was not written ([`crate::file`])
                if let Some(path) = &outcome.save {
                    use crate::closing::Leaving;
                    let then = if outcome.close {
                        Some(Leaving::Window)
                    } else {
                        outcome.file.clone().map(Leaving::File)
                    };
                    if let Err(why) =
                        self.file_save::<NotesEditor>(member, Some(path.clone()), then, ran)
                    {
                        ran.effects.push(effect("say", json!({"reason": why})));
                    }
                } else if outcome.close {
                    // **File > Close**, by the rule every window closes by
                    ran.effects.push(self.roll_closing(member, "closeWindow"));
                    ran.end = Some(Ok(json!(false)));
                    return false;
                } else if let Some(change) = outcome.file.clone()
                    && let Err(why) =
                        self.file_change::<NotesEditor>(member, roll, change, ids, ran)
                {
                    ran.effects.push(effect("say", json!({"reason": why})));
                }
                self.roll_pass(
                    member,
                    roll,
                    outcome.locate,
                    PassAsked {
                        play: outcome.play.as_ref(),
                        relooped: outcome.relooped.as_ref(),
                        transport: outcome.transport,
                    },
                    ids,
                    ran,
                );
                ran.end = Some(Ok(json!(outcome.changed)));
                true
            }
            "closed" => {
                self.roll_recorded(member, roll, ids, ran);
                ran.effects.push(self.roll_closing(member, "closedWindow"));
                ran.end = Some(Ok(json!(false)));
                false
            }
            "close" => {
                self.roll_recorded(member, roll, ids, ran);
                ran.effects.push(self.roll_closing(member, "closeWindow"));
                ran.end = Some(Ok(json!(false)));
                false
            }
            // **the roll's file**, as a script asks it: a save answered once
            // it is confirmed, a change of document at once
            "save" => {
                self.roll_recorded(member, roll, ids, ran);
                let path = action["path"].as_str().map(str::to_string);
                if let Err(message) = self.file_save::<NotesEditor>(member, path, None, ran) {
                    ran.end = Some(Err(Raised {
                        kind: "command".into(),
                        message,
                    }));
                }
                true
            }
            "new_file" | "close_file" | "open_file" => {
                use crate::closing::FileChange;
                self.roll_recorded(member, roll, ids, ran);
                let change = match action["verb"].as_str().unwrap_or_default() {
                    "new_file" => FileChange::New,
                    "close_file" => FileChange::Close,
                    _ => FileChange::Open(action["path"].as_str().unwrap_or_default().into()),
                };
                ran.end = Some(
                    self.file_change::<NotesEditor>(member, roll, change, ids, ran)
                        .map(|()| Value::Null)
                        .map_err(|message| Raised {
                            kind: "command".into(),
                            message,
                        }),
                );
                true
            }
            // **the box it is of**, by its region, or the whole sequence with
            // none: the roll goes there, its cursor at the box's start
            "box" => {
                let region = action["region"].as_str().map(str::to_string);
                let of = region.and_then(|region| {
                    let secs = self.box_plays(member, &region)?;
                    Some((region, secs))
                });
                let version = self.version;
                let Some(Member::Notes(editor)) = self.member_mut(member) else {
                    return true;
                };
                let (beat, answer) = editor.open_box(of, version);
                ran.effects.push(effect("echo", json!({"answer": answer})));
                if let Some(beat) = beat {
                    // as a locate goes: it ends a recording and moves the music
                    self.roll_recorded(member, roll, ids, ran);
                    self.roll_placed(member, roll, beat, ran);
                    let rate = roll.rate;
                    self.roll_with(member, |sequence| roll.playback.place(sequence, beat, rate));
                }
                ran.end = Some(Ok(Value::Null));
                true
            }
            // the transport its play cursor reads, taken now
            "open" => {
                match roll.playback.alloc_transport(ids) {
                    Ok(transport) => {
                        ran.effects
                            .push(effect("transport", json!({"transport": transport})));
                    }
                    Err(e) => ran.effects.push(effect(
                        "say",
                        json!({"reason": format!("the roll cannot be played: {e}")}),
                    )),
                }
                ran.end = Some(Ok(Value::Null));
                true
            }
            other => {
                ran.end = Some(
                    match self.handler_verb(member, roll, other, action, ids, ran) {
                        Some(answer) => answer.map_err(|message| Raised {
                            kind: "command".into(),
                            message,
                        }),
                        None => Err(Raised {
                            kind: "value".into(),
                            message: format!("no roll verb {other:?}"),
                        }),
                    },
                );
                true
            }
        }
    }

    /// **A handler's verb, a roll's and a page's alike**: the transport as a
    /// script plays it, the history its window walks, a setting of the
    /// window's, and one verb of the sequence's handle while the window has
    /// it. `None` for a verb that is none of these.
    pub(super) fn handler_verb(
        &mut self,
        member: MemberId,
        roll: &mut Roll,
        verb: &str,
        action: &Value,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> Option<Result<Value, String>> {
        let rate = roll.rate;
        roll.playback.set_length(self.roll_length(member));
        // **any move of the transport ends a recording**, before it moves
        if matches!(verb, "play" | "pause" | "stop" | "locate" | "loop" | "end") {
            self.roll_recorded(member, roll, ids, ran);
        }
        Some(match verb {
            "playing" => {
                self.roll_rolling(roll);
                Ok(json!(roll.playback.rolling()))
            }
            "play" => {
                if let Some(beat) = action["beat"].as_f64() {
                    self.roll_placed(member, roll, beat, ran);
                }
                let (range, looping) = pass(action);
                let cursor = roll.cursor;
                self.roll_with(member, |sequence| {
                    roll.playback
                        .play_pass(sequence, cursor, range, looping, rate, ids)
                        .unwrap_or_default()
                });
                Ok(Value::Null)
            }
            "pause" => {
                roll.playback.pause();
                Ok(Value::Null)
            }
            "resume" => {
                roll.playback.resume();
                Ok(Value::Null)
            }
            "stop" => {
                self.roll_rolling(roll);
                let back = action["mark"].as_f64().unwrap_or(roll.cursor);
                if back == roll.cursor {
                    self.roll_stands(member, roll, back);
                } else {
                    self.roll_placed(member, roll, back, ran);
                }
                self.roll_with(member, |sequence| roll.playback.stop(sequence, back, rate));
                Ok(Value::Null)
            }
            "locate" => match action["at"].as_f64() {
                Some(at) => {
                    self.roll_placed(member, roll, at, ran);
                    self.roll_with(member, |sequence| roll.playback.place(sequence, at, rate));
                    Ok(Value::Null)
                }
                None => Err("a locate names where: at".into()),
            },
            "loop" => {
                let (range, looping) = pass(action);
                self.roll_with(member, |sequence| {
                    roll.playback.set_loop(sequence, range, looping, rate)
                });
                Ok(Value::Null)
            }
            "end" => match clausters_editing::playback::End::from_json(&action["end"]) {
                Some(end) => {
                    self.roll_with(member, |sequence| {
                        roll.playback.set_end(end, sequence, rate)
                    });
                    Ok(Value::Null)
                }
                None => Err(format!("a pass ends nowhere like {}", action["end"])),
            },
            "undo" | "redo" | GO_TO_STATE => {
                let direction = match action["state"].as_u64() {
                    Some(state) if verb == GO_TO_STATE => Direction::To(state as usize),
                    _ => match Direction::parse(verb) {
                        Some(direction) => direction,
                        None => return Some(Err(NO_STATE.into())),
                    },
                };
                let before = self.version;
                self.select(Some(member));
                let stepped = self.walk_history(direction);
                if self.roll_stepped(member, &stepped, ids, ran) {
                    self.roll_update(member, roll, ids);
                }
                Ok(json!(self.version != before))
            }
            // **a setting of the window's**, a member's verb that then redraws
            // it: its grid, its value in hand, what is selected
            "set" => {
                let answer = self.member_text(member, &action["call"]);
                ran.effects.push(effect("resync", json!({})));
                // **every widget the setting moves**, not the roll's alone:
                // the lanes' tabs and the panels beside it
                if let Some(Member::Notes(editor)) = self.member(member) {
                    let told = editor.resync_all(self.version);
                    ran.effects.push(effect("echo", json!({ "answer": told })));
                }
                Ok(answer)
            }
            "handle" => {
                let from = self.version;
                let answer = self.sequence_handle(member, roll, action, ids, ran);
                if action["versioned"] == true {
                    let version = self.version;
                    answer.map(|answer| json!({"answer": answer, "from": from, "version": version}))
                } else {
                    answer
                }
            }
            _ => return None,
        })
    }

    /// One verb of the member's own door, its text read.
    fn member_text(&mut self, member: MemberId, call: &Value) -> Value {
        let text = call.to_string();
        let answer = match self.member_mut(member) {
            Some(Member::Notes(editor)) => crate::notes::editor::call_json(editor, &text),
            #[cfg(feature = "notation")]
            Some(Member::Score(editor)) => crate::score::editor::call_json(editor, &text),
            _ => "{}".into(),
        };
        serde_json::from_str(&answer).unwrap_or(Value::Null)
    }

    /// **A script's call on the sequence this window has**: `call` is one
    /// verb of the sequence's handle (`clausters_document::events::call_json`),
    /// answered as the handle answers it. An `apply` is an entry of the
    /// history its windows walk, under `label`, heard and drawn in every
    /// window over the sequence -- or, with `record: false`, applied and left
    /// for a `record` call that makes a script's block one entry, its `legs`
    /// (`{"forward", "backward"}`) in order, and is what is heard and drawn.
    ///
    /// **Asked `versioned`, it is answered with the versions of the windows
    /// before and after it** (`{"answer", "from", "version"}`): a client that
    /// keeps a copy of the sequence and makes the same change there has the
    /// same sequence still where the change was made on the version its copy
    /// is at, and reads it again only where it was not. The version is the
    /// windows' and the sequence has none of its own: an undo may put a
    /// sequence back whole, and one it held would go back with it.
    fn sequence_handle(
        &mut self,
        member: MemberId,
        roll: &mut Roll,
        action: &Value,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> Result<Value, String> {
        use crate::turn::{Leg, Record};
        let call = &action["call"];
        let label = action["label"].as_str().unwrap_or("edit").to_string();
        let shared = self
            .shown_sequence(member)
            .ok_or("this window shows no sequence")?;
        if call["verb"] == "record" {
            let legs: Vec<Leg> = call["legs"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|leg| Leg {
                    forward: json!({"edit": leg["forward"]}),
                    backward: leg["backward"].clone(),
                    ..Leg::default()
                })
                .collect();
            let taken = !legs.is_empty() && self.record(member, &Record { label, legs }, false);
            self.handle_told(member, roll, &shared, ids, ran);
            return Ok(json!(taken));
        }
        // an entry is made of the two directions of the edit, whether or not
        // the script asked for them
        let edits = call["verb"] == "apply";
        let records = edits && action["record"] != false;
        let mut call = call.clone();
        let asked = !edits || call["inverse"] != false;
        if records {
            call["inverse"] = json!(true);
        }
        let request = call.to_string();
        let mutates = clausters_document::events::mutates(&request);
        let answer = {
            let mut sequence = shared.lock().unwrap_or_else(|e| e.into_inner());
            clausters_document::events::call_json(&mut sequence, &request)
        };
        let mut answer: Value = serde_json::from_str(&answer).map_err(|e| e.to_string())?;
        if let Some(error) = answer.get("error").and_then(Value::as_str) {
            return Err(error.to_string());
        }
        if mutates && answer["applied"] != false {
            let record = records.then(|| Record {
                label,
                legs: vec![Leg {
                    forward: json!({"edit": answer["forward"]}),
                    backward: answer["current"].clone(),
                    ..Leg::default()
                }],
            });
            if !record.is_some_and(|record| self.record(member, &record, false)) {
                self.moved();
            }
            // what is left for a `record` is told by it, once
            if records || !edits {
                self.handle_told(member, roll, &shared, ids, ran);
            }
        }
        if !asked && let Some(answer) = answer.as_object_mut() {
            answer.remove("forward");
            answer.remove("current");
        }
        Ok(answer)
    }

    /// **What a script did to `shared` through member `member`'s window, told
    /// and heard**: every window over it what moved, this one as the others,
    /// and everything that plays it.
    pub(super) fn handle_told(
        &mut self,
        member: MemberId,
        roll: &mut Roll,
        shared: &crate::notes::Shared,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) {
        for corrected in self.sequence_told(shared, None) {
            ran.effects
                .push(effect("echo", json!({"answer": corrected.answer})));
        }
        self.roll_update(member, roll, ids);
        self.hear_sequence(shared, ids);
        ran.effects.push(self.told_version());
    }

    /// **The window's closing effect**, carrying what its member leaves: what
    /// a script that held it goes on holding.
    pub(super) fn roll_closing(&mut self, member: MemberId, kind: &str) -> Value {
        #[cfg(feature = "notation")]
        if let Some(Member::Score(editor)) = self.member_mut(member) {
            editor.follow();
        }
        let left = match self.member(member) {
            Some(Member::Notes(editor)) => {
                let sequence = editor.sequence().lock().unwrap_or_else(|e| e.into_inner());
                json!({"sequence": &*sequence})
            }
            #[cfg(feature = "notation")]
            Some(Member::Score(editor)) => {
                let mei = editor
                    .score()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .mei();
                let sequence = editor
                    .sequence()
                    .map(|shared| json!(&*shared.lock().unwrap_or_else(|e| e.into_inner())));
                json!({"mei": mei, "path": editor.file_path(), "sequence": sequence})
            }
            _ => Value::Null,
        };
        effect(kind, json!({"left": left}))
    }

    /// **What a turn asked of the pass**, a roll's or a page's alike: the
    /// cursor placed, a play or a stop, the loop switch, a transport button.
    fn roll_pass(
        &mut self,
        member: MemberId,
        roll: &mut Roll,
        locate: Option<f64>,
        asked: PassAsked<'_>,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) {
        let PassAsked {
            play,
            relooped,
            transport,
        } = asked;
        roll.playback.set_length(self.roll_length(member));
        // **the end switch** ([`crate::transport`]): a pass stops where the
        // notes end, or rolls on past them -- the playback's own end, which
        // the window's reading shows; nothing plays or stops for it
        if transport == Some(crate::transport::Asked::StopAtEnd) {
            let end = match roll.playback.end() {
                End::Open => End::Contents,
                _ => End::Open,
            };
            let rate = roll.rate;
            self.roll_with(member, |sequence| {
                roll.playback.set_end(end, sequence, rate)
            });
            return;
        }
        if transport == Some(crate::transport::Asked::Metronome) {
            let rate = roll.rate;
            self.roll_with(member, |sequence| {
                // an id space run out leaves it silent
                let _ = roll.playback.turn_metronome(sequence, rate, ids);
            });
            return;
        }
        if transport == Some(crate::transport::Asked::Record) {
            let (range, looping) = pass(play.unwrap_or(&Value::Null));
            self.roll_record_asked(member, roll, (range, looping), ids, ran);
            return;
        }
        // **any move of the transport ends a recording**, before it moves
        if locate.is_some() || play.is_some() || relooped.is_some() {
            self.roll_recorded(member, roll, ids, ran);
        }
        if locate.is_some() || play.is_some() {
            // whether it rolls is the engine's: a pass may have ended on its
            // own
            self.roll_rolling(roll);
        }
        // the pass first, which a locate after it lands in: a change of pass
        // feeds the lanes again from where the transport stands, so after the
        // locate it would feed from before it landed
        if let Some(asked) = relooped {
            let (range, looping) = pass(asked);
            self.roll_with(member, |sequence| {
                roll.playback.set_loop(sequence, range, looping, roll.rate)
            });
        }
        // **a cursor placed moves the music** where it plays
        if let Some(beat) = locate {
            self.roll_stands(member, roll, beat);
            self.roll_with(member, |sequence| {
                roll.playback.place(sequence, beat, roll.rate)
            });
        }
        if let Some(asked) = play {
            use crate::transport::Asked;
            // a page plays from where its selection starts, which it names --
            // where a play from a stop starts, never where a pause stands
            if let Some(from) = asked["from"].as_f64()
                && !(transport == Some(Asked::Toggle) && roll.playback.paused())
            {
                self.roll_stands(member, roll, from);
            }
            let (range, looping) = pass(asked);
            let (cursor, rate) = (roll.cursor, roll.rate);
            self.roll_with(member, |sequence| {
                // **the transport's buttons** ([`crate::transport`]): play or
                // pause where it stands, and stop back at the cursor
                let rolling = roll.playback.rolling();
                if transport == Some(Asked::Stop) {
                    roll.playback.stop(sequence, cursor, rate)
                } else if transport == Some(Asked::Toggle) && rolling {
                    roll.playback.pause()
                } else if transport == Some(Asked::Toggle) && roll.playback.paused() {
                    roll.playback.resume()
                } else if rolling {
                    roll.playback.stop(sequence, cursor, rate)
                } else {
                    roll.playback
                        .play_pass(sequence, cursor, range, looping, rate, ids)
                        .unwrap_or_default()
                }
            });
        }
    }

    /// Runs `f` over what member `member` plays: a roll's sequence, locked; a
    /// page over a sequence that same sequence, with its tempo and its curves,
    /// which are what its play cursor is timed on; or a page of its own, its
    /// score rendered at the engraver's tempo. What it answers is carried out on
    /// the engine as it was made.
    pub(crate) fn roll_with<T>(
        &self,
        member: MemberId,
        f: impl FnOnce(&clausters_document::EventSequence) -> T,
    ) -> Option<T> {
        match self.member(member) {
            Some(Member::Notes(editor)) => {
                let shared = editor.sequence().clone();
                let sequence = shared.lock().unwrap_or_else(|e| e.into_inner());
                Some(f(&sequence))
            }
            #[cfg(feature = "notation")]
            Some(Member::Score(editor)) => {
                if let Some(shared) = editor.sequence() {
                    let sequence = shared.lock().unwrap_or_else(|e| e.into_inner());
                    return Some(f(&sequence));
                }
                let sequence = editor
                    .rendered()
                    .and_then(|value| serde_json::from_value(value).map_err(|e| e.to_string()))
                    .ok()?;
                Some(f(&sequence))
            }
            _ => None,
        }
    }

    /// **Whether member `member`'s roll or page rolls**, as the engine says
    /// now, without telling its playback.
    pub(super) fn roll_rolls(&self, member: MemberId) -> bool {
        let transport = self.rolls.get(&member).and_then(|r| r.playback.transport());
        match (self.engine.as_ref(), transport) {
            (Some(engine), Some(transport)) => engine.rolling(transport),
            _ => false,
        }
    }

    /// **The rolls and pages whose playback believes its transport rolls
    /// while the engine has stopped it**: a pass that ended where the notes
    /// do, or at its range's end ([`Editing::stopped`]).
    pub(super) fn rolls_stopped(&self) -> Vec<MemberId> {
        let Some(engine) = self.engine.as_ref() else {
            return Vec::new();
        };
        self.rolls
            .iter()
            .filter(|(_, roll)| {
                roll.playback.rolling()
                    && roll
                        .playback
                        .transport()
                        .is_some_and(|transport| !engine.rolling(transport))
            })
            .map(|(member, _)| *member)
            .collect()
    }

    /// **Whether member `member`'s passes stop where its notes end** (the
    /// end switch's reading): its playback's end, or before it has one the
    /// end it starts with -- open for a roll, the score's for a page.
    pub(super) fn roll_ends(&self, member: MemberId) -> Option<bool> {
        match self.member(member)? {
            Member::Notes(_) => {}
            #[cfg(feature = "notation")]
            Member::Score(_) => {}
            _ => return None,
        }
        let end = self
            .rolls
            .get(&member)
            .map_or_else(|| self.roll_start_end(member), |r| r.playback.end());
        Some(end == End::Contents)
    }

    /// Where member `member`'s passes end before its end switch is turned.
    fn roll_start_end(&self, member: MemberId) -> End {
        let app = match self.member(member) {
            #[cfg(feature = "notation")]
            Some(Member::Score(_)) => crate::preferences::SCORE,
            _ => crate::preferences::NOTES,
        };
        self.starts_ending(app)
    }

    /// **Where a pass of application `app` ends as its window opens**: what
    /// the reader chose, a roll's rolling on past its contents and a page's
    /// stopping with its score until they do.
    pub(super) fn starts_ending(&self, app: &str) -> End {
        match self.preferences.on(app, "stop_at_end") {
            true => End::Contents,
            false => End::Open,
        }
    }

    /// Whether the roll's transport rolls, as the engine says now.
    fn roll_rolling(&self, roll: &mut Roll) {
        let rolling = roll.playback.transport().is_some_and(|transport| {
            self.engine
                .as_ref()
                .is_some_and(|engine| engine.rolling(transport))
        });
        roll.playback.set_rolling(rolling);
    }

    /// How far member `member`'s contents last, for its playback: a page's to
    /// its last barline, a roll's as far as its notes.
    pub(super) fn roll_length(&self, member: MemberId) -> Option<f64> {
        match self.member(member) {
            #[cfg(feature = "notation")]
            Some(Member::Score(editor)) => editor.heard_end(),
            _ => None,
        }
    }

    /// **The position cursor of a roll is at `beat`**, which its editor is told:
    /// what it writes there, and what it says of the cursor, are of that beat.
    fn roll_stands(&mut self, member: MemberId, roll: &mut Roll, beat: f64) {
        roll.cursor = beat;
        if let Some(Member::Notes(editor)) = self.member_mut(member) {
            editor.stand(beat);
        }
    }

    /// **The position cursor at `beat`, put there by no hand on the view**: a
    /// script's, or a page's own way to its start and its end. The window is
    /// told where it is, on the clock its axis counts by.
    fn roll_placed(&mut self, member: MemberId, roll: &mut Roll, beat: f64, ran: &mut Ran) {
        self.roll_stands(member, roll, beat);
        let at = self.roll_with(member, |sequence| {
            clausters_editing::notes_playback::map(sequence).secs_at(beat.max(0.0))
        });
        ran.effects.push(effect("placed", json!({ "at": at })));
    }

    /// **The roll's notes go out of the MIDI output its window chose**, or
    /// play their instruments. Whether that is another than it was.
    fn send_roll(&self, member: MemberId, roll: &mut Roll) -> bool {
        roll.playback.set_midi_output(match self.member(member) {
            Some(Member::Notes(editor)) => editor.midi_output(),
            #[cfg(feature = "notation")]
            Some(Member::Score(editor)) => editor.midi_output(),
            _ => None,
        })
    }

    /// The roll's lane takes its sequence again, as it now is, and its cursor
    /// stays on its beat, which a tempo changed may have put at another time.
    pub(super) fn roll_update(&self, member: MemberId, roll: &mut Roll, ids: &mut IdSpaces) {
        let rate = roll.rate;
        roll.playback.set_length(self.roll_length(member));
        let cursor = roll.cursor;
        self.roll_with(member, |sequence| {
            let steps = roll.playback.update(sequence, rate, ids);
            roll.playback.stands(sequence, cursor, rate);
            steps
        });
    }

    /// **The open rolls and pages over `shared` hear it again**, or with none
    /// every one hears its own.
    pub(super) fn sound_rolls(
        &mut self,
        shared: Option<&crate::notes::Shared>,
        ids: &mut IdSpaces,
    ) {
        let mut rolls = std::mem::take(&mut self.rolls);
        for (member, roll) in &mut rolls {
            let over = |shared| {
                let shown = self.shown_sequence(*member);
                shown.is_some_and(|shown| std::sync::Arc::ptr_eq(&shown, shared))
            };
            if shared.is_none_or(over) {
                self.roll_update(*member, roll, ids);
            }
        }
        self.rolls = rolls;
    }

    /// **What a script reads of a roll**: `transport` (its transport, once
    /// its window opened, and whether it rolls).
    pub(crate) fn notes_query(&self, member: MemberId, query: &str) -> Value {
        match (query, self.rolls.get(&member)) {
            ("transport", Some(roll)) => json!({
                "transport": roll.playback.transport(),
                "rolling": roll.playback.rolling(),
            }),
            ("transport", None) => json!({"error": "it has no transport"}),
            _ => json!({"error": format!("no roll query {query:?}")}),
        }
    }

    /// **The members over a box's sequence that no box reads any more**: a
    /// roll or a page whose box was deleted, or taken away by a step of the
    /// history. Every take lane counts, as the box of a take not chosen is
    /// still there. An edit through one would enter the multitrack's history
    /// with nothing of it drawn or heard, and drop the redo that brings the
    /// box back, so its window closes.
    pub fn left_by_their_boxes(&self) -> Vec<MemberId> {
        let mut gone: Vec<&crate::notes::Shared> = Vec::new();
        for seat in &self.seats {
            if let Member::Multitrack(editor) = &seat.member {
                gone.extend(editor.unread_sequences());
            }
        }
        if gone.is_empty() {
            return Vec::new();
        }
        let over = |member: &Member| match member {
            Member::Notes(editor) => Some(editor.sequence().clone()),
            #[cfg(feature = "notation")]
            Member::Score(editor) => editor.sequence().cloned(),
            _ => None,
        };
        (0..)
            .zip(&self.seats)
            .filter(|(_, seat)| {
                over(&seat.member)
                    .is_some_and(|s| gone.iter().any(|g| std::sync::Arc::ptr_eq(g, &s)))
            })
            .map(|(member, _)| member)
            .collect()
    }

    /// **The undo order member `member`'s object is in closes**: nothing
    /// walks it again, as when the last window a client opened over a sequence
    /// or a symbolic score goes. The next window over them starts a new one.
    pub fn close_order_of(&mut self, member: MemberId) {
        if let Some(seat) = self.seats.get(member as usize) {
            let id = super::object_id(&seat.member);
            self.services
                .histories
                .close_order(crate::application::histories::Object { member, id });
        }
    }

    /// **A roll is gone**: its lane, its graphs and its transport. Its
    /// member stays for the history and is taken again by the next roll over
    /// its sequence ([`Editing::open_notes`]).
    pub(crate) fn forget_roll(&mut self, member: MemberId, ids: &mut IdSpaces) {
        if let Some(mut roll) = self.rolls.remove(&member) {
            self.drop_roll_recording(&mut roll);
            let _ = roll.playback.close(ids);
        }
        if matches!(self.member(member), Some(Member::Notes(_))) {
            self.left_unwindowed(member);
        }
    }

    /// Member `member` stays for the history with no window, and armed no
    /// more: what is armed is a window's.
    fn left_unwindowed(&mut self, member: MemberId) {
        if let Some(Member::Notes(editor)) = self.member_mut(member) {
            let _ = editor.arm(false);
        }
        self.unwindowed.insert(member);
    }
}

#[cfg(feature = "notation")]
use crate::score::editor::ScoreEditor;

#[cfg(feature = "notation")]
impl Editing {
    /// **An action of a score member in the application**: a gesture, a
    /// handler's verb, or the file and the window. The page plays as a roll
    /// plays, on a transport of its own, its score rendered; the file goes
    /// through the storage the application reads and writes, disk or a page's.
    pub(crate) fn score_act(
        &mut self,
        member: MemberId,
        action: &Value,
        ids: &mut IdSpaces,
    ) -> Ran {
        let mut roll = match self.rolls.remove(&member) {
            Some(roll) => roll,
            None => match Roll::new(self, member) {
                Some(roll) => roll,
                None => {
                    return Ran {
                        end: Some(Err(Raised {
                            kind: "runtime".into(),
                            message: "the score has no engine".into(),
                        })),
                        ..Ran::default()
                    };
                }
            },
        };
        let mut ran = Ran::default();
        self.send_roll(member, &mut roll);
        if self.score_run(member, &mut roll, action, ids, &mut ran) {
            if self.send_roll(member, &mut roll) {
                self.roll_update(member, &mut roll, ids);
            }
            self.rolls.insert(member, roll);
        } else {
            let _ = roll.playback.close(ids);
        }
        ran
    }

    /// Carries `action` out; answers whether the window stays.
    fn score_run(
        &mut self,
        member: MemberId,
        roll: &mut Roll,
        action: &Value,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> bool {
        let verb = action["verb"].as_str().unwrap_or_default();
        let event = Event {
            addr: action["addr"].as_str().unwrap_or_default().to_string(),
            args: action["args"].as_array().cloned().unwrap_or_default(),
        };
        // with no document, what answers is the window's: its File verbs and
        // the forms they put up
        let empty =
            matches!(self.member(member), Some(Member::Score(editor)) if !editor.has_document());
        if empty {
            let allowed = match (verb, self.member(member)) {
                ("event", Some(Member::Score(editor))) => editor.allows_empty(&event),
                _ => matches!(
                    verb,
                    "open"
                        | "closed"
                        | "close"
                        | "open_file"
                        | "new_file"
                        | "close_file"
                        | "end"
                        | "stop"
                        | "playing"
                ),
            };
            if !allowed {
                ran.end = Some(Err(Raised {
                    kind: "value".into(),
                    message: crate::score::editor::NO_FILE.into(),
                }));
                return true;
            }
        }
        let turned = match verb {
            "event" => self.event(member, &event),
            // a handler's verb over what is selected: one entry of the history
            "act" => self.act(member, &action["call"]),
            "closed" => {
                ran.effects.push(self.roll_closing(member, "closedWindow"));
                ran.end = Some(Ok(json!(false)));
                return false;
            }
            "close" => {
                ran.effects.push(self.roll_closing(member, "closeWindow"));
                ran.end = Some(Ok(json!(false)));
                return false;
            }
            "page" => {
                ran.end = Some(self.score_page(member, roll, action, ids, ran).map_err(
                    |message| Raised {
                        kind: "command".into(),
                        message,
                    },
                ));
                return true;
            }
            "open" => {
                match roll.playback.alloc_transport(ids) {
                    Ok(transport) => ran
                        .effects
                        .push(effect("transport", json!({"transport": transport}))),
                    Err(e) => ran.effects.push(effect(
                        "say",
                        json!({"reason": format!("the score cannot be played: {e}")}),
                    )),
                }
                ran.end = Some(Ok(Value::Null));
                return true;
            }
            "save" => {
                let path = action["path"].as_str().map(str::to_string);
                // the answer is the store's, once it is confirmed
                if let Err(message) = self.file_save::<ScoreEditor>(member, path, None, ran) {
                    ran.end = Some(Err(Raised {
                        kind: "command".into(),
                        message,
                    }));
                }
                return true;
            }
            "new_file" | "close_file" | "open_file" => {
                use crate::closing::FileChange;
                let change = match verb {
                    "new_file" => FileChange::New,
                    "close_file" => FileChange::Close,
                    _ => FileChange::Open(action["path"].as_str().unwrap_or_default().into()),
                };
                ran.end = Some(
                    self.file_change::<ScoreEditor>(member, roll, change, ids, ran)
                        .map(|()| Value::Null)
                        .map_err(|message| Raised {
                            kind: "command".into(),
                            message,
                        }),
                );
                return true;
            }
            other => {
                ran.end = Some(
                    match self.handler_verb(member, roll, other, action, ids, ran) {
                        Some(answer) => answer.map_err(|message| Raised {
                            kind: "command".into(),
                            message,
                        }),
                        None => Err(Raised {
                            kind: "value".into(),
                            message: format!("no score verb {other:?}"),
                        }),
                    },
                );
                return true;
            }
        };
        let Some(turned) = turned else {
            ran.end = Some(Ok(json!(false)));
            return true;
        };
        for corrected in &turned.corrections {
            ran.effects
                .push(effect("echo", json!({"answer": corrected.answer})));
        }
        let stepped = turned
            .stepped
            .as_ref()
            .is_some_and(|s| self.roll_stepped(member, s, ids, ran));
        let super::Outcome::Score(outcome) = turned.outcome else {
            ran.end = Some(Ok(json!(false)));
            return true;
        };
        if outcome.turn == Kind::Closed {
            ran.effects.push(self.roll_closing(member, "closedWindow"));
            ran.end = Some(Ok(json!(false)));
            return false;
        }
        // **a copy or a cut of notes**: the passage, on the clipboard
        if let Some(document) = &outcome.clipboard {
            self.on_clipboard(member, document, ran);
        }
        ran.effects
            .push(effect("echo", json!({"answer": outcome.answer})));
        // **files let go over the score**, for the host to open, each in a
        // window of its own
        if !outcome.opens.is_empty() {
            ran.effects.push(effect(
                "open_files",
                json!({"app": "score", "paths": outcome.opens}),
            ));
        }
        if outcome.changed {
            match self.shown_sequence(member) {
                Some(shared) => self.hear_sequence(&shared, ids),
                // another page may show the same score
                None => self.sound_rolls(None, ids),
            }
        }
        if outcome.changed || stepped {
            self.roll_update(member, roll, ids);
        }
        // **what waits for a save waits until it is confirmed**, and stays
        // when it was not written
        if let Some(path) = &outcome.save {
            use crate::closing::Leaving;
            let then = if outcome.close {
                Some(Leaving::Window)
            } else {
                outcome.file.clone().map(Leaving::File)
            };
            if let Err(why) = self.file_save::<ScoreEditor>(member, Some(path.clone()), then, ran) {
                ran.effects.push(effect("say", json!({"reason": why})));
            }
        } else if outcome.close {
            ran.effects.push(self.roll_closing(member, "closeWindow"));
            ran.end = Some(Ok(json!(false)));
            return false;
        } else if let Some(change) = outcome.file.clone()
            && let Err(why) = self.file_change::<ScoreEditor>(member, roll, change, ids, ran)
        {
            ran.effects.push(effect("say", json!({"reason": why})));
        }
        // the writer of a MIDI file is the holder's, which links it
        if let Some(export) = &outcome.export {
            match self.score_rendered(member) {
                Ok(sequence) => ran.effects.push(effect(
                    "export",
                    json!({"path": export["path"], "format": export["format"],
                        "sequence": sequence}),
                )),
                Err(why) => ran.effects.push(effect("say", json!({"reason": why}))),
            }
        }
        // **a page's way to its start and its end**: it is on no axis the
        // host could put the cursor on
        if let Some(beat) = outcome.locate {
            self.roll_placed(member, roll, beat, ran);
        }
        self.roll_pass(
            member,
            roll,
            outcome.locate,
            PassAsked {
                play: outcome.play.as_ref(),
                relooped: outcome.relooped.as_ref(),
                transport: outcome.transport,
            },
            ids,
            ran,
        );
        ran.end = Some(Ok(json!({
            "changed": outcome.changed,
            "refused": outcome.refused,
            "selected": outcome.selected,
        })));
        true
    }

    /// **A script's call on the document this window has**, while it has it:
    /// its reads (`mei`, `sheet`, `display_list`) and its edits, each one
    /// entry of the history -- `apply` and `load` the editor's own verbs,
    /// `transpose`, `transpose_to` and `edit` the MEI they leave. A page over
    /// a sequence is edited by the editor's verbs, which write the sequence.
    fn score_page(
        &mut self,
        member: MemberId,
        roll: &mut Roll,
        action: &Value,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> Result<Value, String> {
        use crate::turn::{Leg, Record};
        let call = &action["call"];
        let verb = call["verb"].as_str().unwrap_or_default();
        // a page over a sequence reads it again first, as it now is
        let (shared, over) = match self.member_mut(member) {
            Some(Member::Score(editor)) => {
                editor.follow();
                (editor.score().clone(), editor.is_over())
            }
            _ => return Err("the member is not a score".into()),
        };
        let edited = match verb {
            "mei" => {
                let score = shared.lock().unwrap_or_else(|e| e.into_inner());
                return Ok(json!({"mei": score.mei()}));
            }
            "sheet" => {
                let score = shared.lock().unwrap_or_else(|e| e.into_inner());
                return score
                    .sheet()
                    .map(|sheet| json!({"sheet": sheet}))
                    .ok_or_else(|| "the document could not be read into a model".to_string());
            }
            "display_list" => {
                let mut score = shared.lock().unwrap_or_else(|e| e.into_inner());
                let page = call["page"].as_i64().unwrap_or(1) as i32;
                return serde_json::to_value(score.display_list(page)).map_err(|e| e.to_string());
            }
            "apply" | "load" => {
                let asked = if verb == "apply" {
                    json!({"action": "op", "op": call["op"]})
                } else {
                    json!({"action": "open", "data": call["mei"]})
                };
                let turned = self
                    .act(member, &asked)
                    .ok_or("the member is not a score")?;
                for corrected in &turned.corrections {
                    ran.effects
                        .push(effect("echo", json!({"answer": corrected.answer})));
                }
                let super::Outcome::Score(outcome) = turned.outcome else {
                    return Err("the member is not a score".into());
                };
                ran.effects
                    .push(effect("echo", json!({"answer": outcome.answer})));
                if outcome.changed {
                    self.roll_update(member, roll, ids);
                    match self.shown_sequence(member) {
                        Some(shared) => self.hear_sequence(&shared, ids),
                        None => self.sound_rolls(None, ids),
                    }
                }
                return Ok(json!(outcome.changed));
            }
            "transpose" | "transpose_to" | "edit" if over => {
                return Err("a page over a sequence is edited by its editor's verbs".into());
            }
            "transpose" | "transpose_to" | "edit" => {
                let mut score = shared.lock().unwrap_or_else(|e| e.into_inner());
                let before = score.mei();
                let id = call["id"].as_str().unwrap_or_default();
                let done = match verb {
                    "transpose" => score.transpose(id, call["steps"].as_i64().unwrap_or(0) as i32),
                    "transpose_to" => score.transpose_to(
                        id,
                        call["position"].as_i64().unwrap_or(0) as i32,
                        call["page"].as_i64().unwrap_or(1) as i32,
                    ),
                    _ => score.edit(
                        call["action"].as_str().unwrap_or_default(),
                        &call["param"].to_string(),
                    ),
                };
                if !done {
                    return Ok(json!(false));
                }
                let after = score.mei();
                (after != before).then_some((before, after))
            }
            other => return Err(format!("no verb {other:?} of a score")),
        };
        if let Some((before, after)) = edited {
            let label = call["label"].as_str().unwrap_or(verb).to_string();
            let leg = Leg {
                holds_forward: Vec::new(),
                holds_backward: Vec::new(),
                key: String::new(),
                forward: json!({"edit": {"mei": after}}),
                backward: json!({"mei": before}),
            };
            self.record(
                member,
                &Record {
                    label,
                    legs: vec![leg],
                },
                false,
            );
            self.roll_update(member, roll, ids);
            ran.effects.push(effect("resync", json!({})));
        }
        Ok(json!(true))
    }

    /// The score as the sequence it plays as, as JSON.
    fn score_rendered(&self, member: MemberId) -> Result<Value, String> {
        match self.member(member) {
            Some(Member::Score(editor)) => editor.rendered(),
            _ => Err("the member is not a score".into()),
        }
    }

    /// **What a script reads of a score member**: `file` -- whether it has a
    /// document, its path and whether it has unsaved changes -- and, with no
    /// document, a history that walks nothing; else what a roll answers.
    pub(crate) fn score_query(&mut self, member: MemberId, query: &str) -> Value {
        let Some(Member::Score(editor)) = self.member_mut(member) else {
            return json!({"error": "the member is not a score"});
        };
        if query == "file" {
            let text = crate::score::editor::call_json(editor, r#"{"verb": "file"}"#);
            return serde_json::from_str(&text).unwrap_or(Value::Null);
        }
        if !editor.has_document() {
            return if query == "history" {
                self.history_state(Some(member))
            } else {
                json!({"error": crate::score::editor::NO_FILE})
            };
        }
        self.notes_query(member, query)
    }
}

/// Why a walk to a state that is no number is refused.
const NO_STATE: &str = "a state of the history is a number of entries";

/// **What a turn asked of a roll's pass** beside where the cursor went: a
/// play (`{"looping", "range", "from"}`), the loop switch, and a transport
/// button ([`crate::transport::Asked`]).
#[derive(Clone, Copy)]
struct PassAsked<'a> {
    play: Option<&'a Value>,
    relooped: Option<&'a Value>,
    transport: Option<crate::transport::Asked>,
}
