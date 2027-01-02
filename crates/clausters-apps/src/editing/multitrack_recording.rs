//! **A recording into a multitrack member**, from the record tool to the
//! regions it leaves: the armed tracks' files opened on the sample the pass
//! starts, the pass followed until something ends it, the files left to run
//! until what was played against its last sample has come in, and then, whole,
//! landed as an import's are (`Editing::place_import`) by the document's rule
//! ([`recording::land`]).
//!
//! **A track of notes records what comes in at the MIDI input**, on the same
//! pass and by the same arithmetic: its file is the engine's recording of it
//! ([`super::held::HeldEngine::record_midi`]), in the multitrack's
//! `sequences/`, from the start of the bar the recording begins in, so what
//! was played on a beat is on the file's.
//!
//! **Any move of the transport ends it**: a pause, a stop, a locate, a loop
//! changed. A recording is one stretch of time, and what it holds is read off
//! where the transport was at each instant of it ([`recording::passes`]).
//!
//! **A save, a change of the window's file and a close end it too**, and wait
//! for it to land ([`After`]): a take under way is unsaved work, so a window
//! that holds the only copy asks about it. A window whose frame is gone, one a
//! script closes and one closed with its changes let go leave its file in the
//! multitrack's `audio/`, on no track, and what a track of notes had taken
//! goes with it.

use std::collections::BTreeMap;

use clausters_core::analysis::peaks::measure::SUMMARY_BUCKET;
use clausters_core::platform::files::{self, Claims};
use clausters_core::timing::tempomap::TempoMap;
use clausters_core::wire::ids::IdSpaces;
use clausters_document::NodeId;
use clausters_document::events::EventSequence;
use clausters_document::history::Direction;
use clausters_document::multitrack::reach::Reach;
use clausters_document::multitrack::recording::{self, Recorded};
use clausters_document::multitrack::{Meter, Multitrack, Span, Track, counted, routing};
use clausters_document::timebase::Second;
use clausters_editing::apply::Medium;
use clausters_editing::metronome::Counts;
use clausters_editing::outputs;
use clausters_editing::pass::Pass;
use clausters_editing::playback::MultitrackPlayback;
use clausters_editing::recorder::{Input, Player, TakeOut};
use serde_json::{Value, json};

use super::multitrack_operations::{Landed, SaveTo};
use super::multitrack_runs::{Tracks, effect, meters_of};
use super::stretch::Stretch;
use super::{Buckets, Caller, Editing, Following, Member, MemberId, Raised, Ran};
use crate::closing::Leaving;
use crate::multitrack::editor::recording::{Drawn, UnderWay};
use crate::multitrack::import::{self, AUDIO, File, Held, Importing};
use crate::multitrack::operations::Command;
use crate::multitrack::sequences::{self, SEQUENCES};
use crate::multitrack::{rendering, sources};
use crate::notes::recorded::Coming;

/// How long a file runs past the last sample it is read to, in seconds: what
/// the engine may still hold of it as it is closed.
const TAIL: f64 = 0.25;
/// How long a file is waited for once it is closed, in seconds.
const PATIENCE: f64 = 5.0;
/// How many samples the engine goes on for before a file it was told to close
/// is taken for closed: its node goes in the next block, and the file with it
/// on the application's turn after.
const GONE: u64 = 1024;
/// How long a recording that cannot land yet is tried again, in seconds: a
/// save or a render that holds the multitrack ends before.
const RETRIES: f64 = 60.0;
/// What is refused while a recording that ended has not landed.
const STILL_WRITTEN: &str = "the last recording is still being written";
/// What is refused of the edits made before a recording that rolls.
const BEFORE_IT: &str = "end the recording to undo what was done before it";
/// How often what is being written is drawn, in seconds.
pub(super) const GROWS: f64 = 0.1;
/// A span with no end, in seconds.
const OPEN: f64 = 1e9;

/// One file being written.
#[derive(Clone, Debug)]
struct Take {
    track: NodeId,
    name: String,
    path: String,
    of: What,
    /// The MIDI input its notes come in at, or every one.
    input: Option<String>,
    /// The notes of it that came in, as the window draws them.
    coming: Coming,
}

/// **What a file holds.**
#[derive(Clone, Debug)]
enum What {
    Sound,
    /// Notes: the engine's number for the recording, once it is asked for.
    Notes(Option<i64>),
    /// The notes, read back from the file they are in.
    Read(Box<EventSequence>),
}

impl Take {
    fn is_sound(&self) -> bool {
        matches!(self.of, What::Sound)
    }
}

/// How far a recording is.
#[derive(Clone, Debug)]
enum Stage {
    /// The pass rolls, or is counted in.
    Rolling,
    /// It rolled for `lasted`, and the files run until the engine's `until`.
    Arriving { lasted: u64, until: u64 },
    /// The files are closed by the engine's `gone`, and read `seen` frames each
    /// when last looked at; `needed` is how many each is waited for to have.
    Closing {
        lasted: u64,
        needed: u64,
        gone: u64,
        until: u64,
        seen: Vec<u64>,
    },
}

/// **One recording**, in the engine's samples.
#[derive(Clone, Debug)]
pub(super) struct Recording {
    takes: Vec<Take>,
    /// The samples a second all of it is counted in, whatever the engine that
    /// lands it runs at.
    rate: f64,
    /// Where on the timeline the files start, and how long it goes on.
    time: Stretch,
    /// The span kept, in seconds.
    within: Option<Span>,
    /// How late the device makes what is played along with it, in the files
    /// of sound.
    latency: u64,
    /// How late the effects that play make it, from each time it had rolled.
    late: Vec<(u64, u64)>,
    /// How far into the files of notes it begins, and the tempo and the
    /// meters they are counted by from their start.
    lead: u64,
    tempo: TempoMap,
    meters: Vec<Meter>,
    stage: Stage,
    /// How many entries of the history were done as it began.
    since: usize,
}

impl Recording {
    pub(super) fn rolls(&self) -> bool {
        matches!(self.stage, Stage::Rolling)
    }

    /// Notes how late the effects make what is heard as it rolls.
    fn note_late(&mut self, engine: &dyn super::held::HeldEngine) {
        let (rolled, now) = (self.time.lasted(engine.clock()), engine.late());
        if self.time.began.is_none() {
            self.late.clear();
        }
        if self.late.last().is_none_or(|(_, late)| *late != now) {
            let from = if self.late.is_empty() { 0 } else { rolled };
            self.late.push((from, now));
        }
    }

    /// How late what it ends with is in the files of sound, in all.
    fn ends_late(&self) -> u64 {
        self.latency + self.late.last().map_or(0, |(_, late)| *late)
    }
}

/// **What waits for a recording to land**, or a save for any work under way
/// on the multitrack.
#[derive(Clone, Debug)]
pub(super) enum After {
    /// The multitrack written, and what waits for that.
    Save(SaveTo),
    /// The window closed, or its file changed, with its client keeping what
    /// it held.
    Leave(Leaving),
}

/// **The recordings an engine's end cut**, kept while another takes its place
/// ([`Editing::recordings_cut`]): of each member, what was recorded and what
/// waited for it, and what its window is told.
#[derive(Default)]
pub struct Cut {
    members: Vec<(MemberId, Option<Recording>, Option<After>)>,
    pub ran: Vec<(MemberId, Ran)>,
}

/// **A recording that did not land calls off what waited for it**, so the
/// window stays open with the reason in it.
fn call_off(tracks: &mut Tracks, ran: &mut Ran) {
    if tracks.after.take().is_some() {
        ran.end = Some(Err(Raised {
            kind: "command".into(),
            message: "the recording did not land".into(),
        }));
    }
}

/// What track `n` is called.
fn name_of(track: &Track, n: usize) -> String {
    (track.name.clone()).unwrap_or_else(|| format!("Track {}", n + 1))
}

/// The inputs a track names that the device has not, said as a hand counts
/// them.
fn left_out(track: &Track, name: &str, inputs: usize) -> Option<String> {
    let missing = recording::inputs_missing(track, inputs);
    let named: Vec<String> = missing.iter().map(|i| (i + 1).to_string()).collect();
    (!named.is_empty()).then(|| format!("{name}: the device has no input {}", named.join(", ")))
}

/// A correction, as the effect that sets it.
pub(super) fn set(correction: clausters_editing::conversation::Correction) -> serde_json::Value {
    json!({"kind": "set", "widget": correction.widget, "props": correction.props})
}

/// **Buckets of a take as a piece of its box**, which reads `long` frames of
/// the file from `read` on: counted from the bucket that is in, and none
/// outside them, which are of a pass before this one, of what the input was
/// late by or of what the file goes on for after it.
fn sound_piece(new: &Buckets, (read, long): (f64, f64)) -> Option<Value> {
    let bucket = SUMMARY_BUCKET as f64;
    let base = (read.max(0.0) / bucket) as usize;
    let first = new.first.max(base);
    let end = ((read + long) / bucket).ceil() as usize;
    let of = |n: usize| (n.saturating_sub(new.first) * new.channels * 3).min(new.stats.len());
    let stats = new
        .stats
        .get(of(first)..of(end))
        .filter(|s| !s.is_empty())?;
    Some(json!({"channels": new.channels, "first": first - base,
        "start": read - (base * SUMMARY_BUCKET) as f64, "stats": stats}))
}

fn say(ran: &mut Ran, reason: impl Into<String>) {
    ran.effects
        .push(effect("say", json!({ "reason": reason.into() })));
}

/// What happened, said in the window: news, and no refusal.
pub(super) fn tell(ran: &mut Ran, line: String) {
    ran.effects
        .push(effect("say", json!({ "reason": line, "news": true })));
}

/// **The tracks a recording is on, in words**: by name, each one out of sight
/// marked, and past three of them how many there are.
pub(super) fn on_tracks(multitrack: &Multitrack, on: &[NodeId]) -> String {
    let away = routing::out_of_sight(multitrack);
    let hidden = on.iter().filter(|id| away.contains(id)).count();
    if on.len() > 3 {
        return match hidden {
            0 => format!("{} tracks", on.len()),
            _ => format!("{} tracks, {hidden} of them hidden", on.len()),
        };
    }
    let tracks = multitrack.tracks.iter().enumerate();
    let named = tracks.filter(|(_, t)| on.contains(&t.id)).map(|(n, t)| {
        let hidden = if away.contains(&t.id) {
            " (hidden)"
        } else {
            ""
        };
        format!("{}{hidden}", name_of(t, n))
    });
    named.collect::<Vec<_>>().join(", ")
}

impl Editing {
    /// Whether anything is recorded, or on its way to its track, or a save
    /// waits for work under way.
    pub fn recording(&self) -> bool {
        (self.tracks.values()).any(|t| t.recording.is_some() || t.after.is_some())
            || self.rolls.values().any(|r| r.recording.is_some())
    }

    /// **Whether a save of member `member` waits for its recording to land**, or
    /// for other work under way.
    #[must_use]
    pub fn save_waits(&self, member: MemberId) -> bool {
        (self.tracks.get(&member)).is_some_and(|tracks| tracks.after.is_some())
    }

    /// The member's window told how far its take is.
    pub(super) fn tell_take(&mut self, member: MemberId, tracks: &Tracks) {
        let take = tracks.recording.as_ref().map(|recording| {
            if recording.rolls() {
                UnderWay::Rolling {
                    since: recording.since,
                }
            } else {
                UnderWay::Arriving
            }
        });
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            editor.set_under_way(take);
        }
    }

    /// **Why a step of the history is not taken now**: a recording that ended
    /// and is not in the history yet is the last thing done, and a step would
    /// take back the edit before it. While one rolls, a step takes back what
    /// was done since it began and nothing before.
    pub(super) fn step_refused(&self, direction: Direction) -> Option<String> {
        let history = self.services.histories.selected_history();
        let to = match direction {
            Direction::Undo => history.position().saturating_sub(1),
            Direction::Redo => history.position() + 1,
            Direction::To(state) => state,
        };
        let refused = (self.seats.iter())
            .filter(|seat| history.domain(seat.structure).is_some())
            .filter_map(|seat| match &seat.member {
                Member::Multitrack(editor) => match editor.under_way()? {
                    UnderWay::Arriving => Some(STILL_WRITTEN),
                    UnderWay::Rolling { since } => (to < since).then_some(BEFORE_IT),
                },
                Member::Notes(editor) => (to < editor.recording_since()?).then_some(BEFORE_IT),
                _ => None,
            });
        refused
            .min_by_key(|why| *why != STILL_WRITTEN)
            .map(String::from)
    }

    /// What member `member`'s transport tools read of recording: whether one
    /// is under way, and whether bars are counted and played before one.
    pub(super) fn recording_reads(&self, member: MemberId) -> (bool, bool, bool) {
        let roll = (self.rolls.get(&member)).is_some_and(|roll| roll.recording.is_some());
        self.tracks
            .get(&member)
            .map_or((roll, false, false), |tracks| {
                let metronome = tracks.playback.metronome();
                (
                    tracks.recording.as_ref().is_some_and(Recording::rolls),
                    metronome.count_in() > 0,
                    metronome.pre_roll() > 0,
                )
            })
    }

    /// **The record tool**: a recording started, or the one under way ended
    /// with the transport left rolling.
    pub(super) fn record_asked(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        looping: bool,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) {
        match tracks.recording.as_ref().map(Recording::rolls) {
            Some(true) => self.recording_ended(member, tracks, ids, ran),
            Some(false) => say(ran, STILL_WRITTEN),
            None => {
                if let Err(why) = self.start_recording(member, tracks, looping, ids, ran) {
                    say(ran, why);
                }
            }
        }
    }

    /// The files the armed tracks are recorded into, and what is written of
    /// the device into each. They are named by their track and by when they
    /// are made, one time for all of a pass, and taken here (`claims`), before
    /// anything is written in them.
    fn takes_out(
        &mut self,
        member: MemberId,
        claims: &mut Claims,
        ran: &mut Ran,
    ) -> Result<(Vec<Take>, Vec<TakeOut>), String> {
        let engine = self.engine.as_mut().ok_or("the window has no engine")?;
        let Some(Member::Multitrack(editor)) = self.seats.get(member as usize).map(|s| &s.member)
        else {
            return Err("the member is not a multitrack".into());
        };
        let armed = editor.armed();
        if armed.is_empty() {
            return Err("no track is armed".into());
        }
        let place = editor
            .made_place()
            .ok_or("the multitrack has no folder to record into yet: save it first")?;
        let multitrack = editor.multitrack();
        let of_notes = |track: &Track| recording::of_notes(track, |s| editor.sequence(s).is_some());
        let sound = |t: &Track| armed.contains(&t.id) && !of_notes(t);
        let inputs = match multitrack.tracks.iter().any(sound) {
            true => engine.open_input()?,
            false => 0,
        };
        let (mut takes, mut outs) = (Vec::new(), Vec::new());
        let made = clausters_core::platform::dates::file_stamp();
        for (n, track) in multitrack.tracks.iter().enumerate() {
            if !armed.contains(&track.id) {
                continue;
            }
            let name = name_of(track, n);
            if of_notes(track) {
                let file = format!("{}-{made}.mid", rendering::job_file_name(&name));
                takes.push(Take {
                    track: track.id,
                    path: import::unique(&place, SEQUENCES, &file, claims)?,
                    name,
                    of: What::Notes(None),
                    input: track.midi_input.clone(),
                    coming: Coming::default(),
                });
                continue;
            }
            let from = recording::inputs_of(track, editor.width_of(track), inputs);
            if from.is_empty() {
                return Err(format!("{name}: the device has none of its inputs"));
            }
            if let Some(why) = left_out(track, &name, inputs) {
                say(ran, why);
            }
            let file = format!("{}-{made}.wav", rendering::job_file_name(&name));
            let path = import::unique(&place, AUDIO, &file, claims)?;
            outs.push(TakeOut {
                inputs: from,
                path: path.clone(),
            });
            takes.push(Take {
                track: track.id,
                name,
                path,
                of: What::Sound,
                input: None,
                coming: Coming::default(),
            });
        }
        Ok((takes, outs))
    }

    /// **The files of notes asked of the engine**, from sample `start` of
    /// `transport`: ahead of the pass, which they wait for.
    fn record_notes(&mut self, transport: i32, recording: &mut Recording) -> Result<(), String> {
        let start = recording.time.start;
        for take in &mut recording.takes {
            if let What::Notes(id) = &mut take.of {
                let only = take.input.clone();
                let engine = self.engine.as_mut().ok_or("the window has no engine")?;
                *id = Some(engine.record_midi(transport, start, only)?);
            }
        }
        Ok(())
    }

    /// **What `recording` took thrown away**: its notes, and the names of its
    /// files that nothing was written in.
    pub(super) fn drop_notes(&mut self, recording: &Recording) {
        for take in &recording.takes {
            files::unclaim(&take.path);
        }
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        for take in &recording.takes {
            if let What::Notes(Some(id)) = take.of {
                engine.drop_midi(id);
            }
        }
    }

    /// **The notes of `recording`, ended, put in their files** and read back:
    /// what a track records is what its file says. A track on which nothing
    /// was played makes no file and is told so. Whether none was lost.
    fn write_notes(&mut self, recording: &mut Recording, ran: &mut Ran) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return false;
        };
        let mut whole = true;
        recording.takes.retain_mut(|take| {
            let What::Notes(id) = take.of else {
                return true;
            };
            let sequence = id
                .ok_or_else(|| "it never began".to_string())
                .and_then(|id| engine.recorded_midi(id, &recording.tempo, recording.lead))
                .and_then(|bytes| {
                    let played = crate::notes::recorded::boxed(&bytes, &recording.meters)?;
                    let Some((sequence, file)) = played else {
                        return Ok(None);
                    };
                    clausters_core::platform::files::write(&take.path, &file)
                        .map_err(|e| format!("{}: {e}", take.path))?;
                    Ok(Some(sequence))
                });
            match sequence {
                Ok(Some(sequence)) => take.of = What::Read(Box::new(sequence)),
                Ok(None) => {
                    files::unclaim(&take.path);
                    say(ran, format!("nothing was played on {}", take.name));
                }
                Err(why) => {
                    files::unclaim(&take.path);
                    whole = false;
                    say(ran, format!("{} was not recorded: {why}", take.name));
                }
            }
            matches!(take.of, What::Read(_))
        });
        whole
    }

    fn start_recording(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        looping: bool,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> Result<(), String> {
        // given back by whatever refuses the recording below
        let mut claims = Claims::default();
        let (takes, outs) = self.takes_out(member, &mut claims, ran)?;
        self.input_told(ran);
        let (range, cursor) = self.multitrack_view(member);
        let (punch, counts, meters) = match self.member(member) {
            Some(Member::Multitrack(editor)) => {
                let multitrack = editor.multitrack();
                let counts = Counts::of_multitrack(&multitrack);
                (multitrack.punch, counts, multitrack.meter.clone())
            }
            _ => return Err("the member is not a multitrack".into()),
        };
        // a take is of one stretch of the timeline, which a chain leaves
        tracks.playback.leave_chain();
        let engine = self.engine.as_ref().ok_or("the window has no engine")?;
        let punched = punch.map(|p| (tracks.frame(p.start.0), tracks.frame(p.end.0)));
        let behind = "the punch ends before the recording starts: \
                      move the cursor before it, or take it away";
        let secs = |frame: u64| frame as f64 / tracks.rate;

        let rolling = tracks
            .playback
            .transport()
            .filter(|t| engine.rolling(*t))
            .and_then(|t| engine.position(t));
        let mut recording = Recording {
            takes,
            rate: tracks.rate,
            time: Stretch::default(),
            within: None,
            latency: 0,
            late: Vec::new(),
            lead: 0,
            tempo: TempoMap::new(1.0),
            meters: Vec::new(),
            stage: Stage::Rolling,
            since: self.services.histories.selected_history().position(),
        };
        // the files of notes are counted from the bar the recording starts in
        let in_bar = |recording: &mut Recording| {
            let beat = counts.map.beats_at(secs(recording.time.start));
            let bar = counted::bar_start(&meters, beat);
            let lead = secs(recording.time.start) - counts.map.secs_at(bar);
            recording.lead = (lead.max(0.0) * tracks.rate).round() as u64;
            recording.tempo = crate::notes::recorded::tempo_from(&counts.map, bar);
            recording.meters = counted::meters_from(&meters, bar);
        };
        // where what is kept starts
        let kept;
        if let Some(here) = rolling {
            let joined =
                Stretch::joining(tracks.playback.pass(), here, engine.clock(), tracks.rate);
            let at = joined.start;
            if joined.looping.is_none() && punched.is_some_and(|(_, to)| to <= at) {
                return Err(behind.into());
            }
            recording.time = joined;
            let ends = recording.time.end.into_iter();
            recording.time.end = ends.chain(punched.map(|(_, to)| to)).min();
            recording.within = punch;
            kept = punched.map_or(at, |(from, _)| from.max(at));
            in_bar(&mut recording);
            let written = tracks
                .playback
                .alloc_transport(ids)
                .map_err(|e| e.to_string())
                .and_then(|transport| self.record_notes(transport, &mut recording))
                .and_then(|()| {
                    let steps = tracks.playback.write(at, &outs, ids);
                    steps.map_err(|e| e.to_string())
                });
            if let Err(why) = written {
                self.drop_notes(&recording);
                return Err(why);
            }
        } else {
            // a pause is where a play goes on from, and a recording with it
            let paused = (tracks.playback.transport())
                .filter(|_| range.is_none() && tracks.playback.paused())
                .and_then(|t| engine.position(t));
            let view = tracks.view(range, paused.map_or(cursor, secs));
            let (mut start, mut pass) = tracks.playback.space(looping, view);
            if let Pass::Until { end, .. } = &mut pass {
                let mut ends = *end;
                // **a recording goes on past the contents**: it is ended by the
                // selection, the punch or a hand
                if range.is_none() {
                    ends = None;
                }
                if punched.is_some_and(|(_, to)| to <= start) {
                    return Err(behind.into());
                }
                recording.time.end = ends.into_iter().chain(punched.map(|(_, to)| to)).min();
                // past a punch the transport plays on, as a play does
                if range.is_none() {
                    *end = punched.and_then(|(_, to)| end.map(|end| end.max(to)));
                }
            }
            if let Pass::Loop { from, to } = pass {
                recording.time.looping = Some((from, to));
            }
            kept = punched.map_or(start, |(from, _)| from.max(start));
            recording.within = punch;
            let bars = tracks.playback.metronome().pre_roll();
            if bars > 0 {
                start = tracks.frame(counts.before(secs(kept), bars)).min(start);
                // what is played before is in the file and not on the track
                let first = recording
                    .time
                    .looping
                    .map_or(kept, |(from, _)| from.min(kept));
                recording.within = recording
                    .within
                    .or_else(|| Some(Span::new(Second(secs(first)), Second(OPEN))));
            }
            recording.time.start = start;
            in_bar(&mut recording);
            let count = tracks.playback.metronome().count_in();
            let written = tracks
                .playback
                .alloc_transport(ids)
                .map_err(|e| e.to_string())
                .and_then(|transport| self.record_notes(transport, &mut recording))
                .and_then(|()| {
                    let steps = tracks.playback.record(start, pass, count, &outs, ids);
                    steps.map_err(|e| e.to_string())
                });
            if let Err(why) = written {
                self.drop_notes(&recording);
                return Err(why);
            }
        }
        claims.keep();
        let drawn = Drawn {
            tracks: recording.takes.iter().map(|t| t.track).collect(),
            from: secs(kept),
            to: punch.map(|p| p.end.0),
        };
        if let Some(Member::Multitrack(editor)) = self.member(member) {
            let on = on_tracks(&editor.multitrack(), &drawn.tracks);
            tell(ran, format!("recording on {on}"));
        }
        tracks.recording = Some(recording);
        self.draw_recording(member, Some(drawn), ran);
        Ok(())
    }

    /// Whether work under way holds member `member`'s multitrack.
    pub(super) fn held_by_work(&self, member: MemberId) -> bool {
        let Some(seat) = self.seats.get(member as usize) else {
            return false;
        };
        let Member::Multitrack(editor) = &seat.member else {
            return false;
        };
        let target = crate::application::operations::Target {
            member,
            object: editor.document_binding(),
            server: seat.server,
        };
        self.multitrack_runtime.operations.busy(target)
    }

    /// Whether member `member`'s window draws one.
    fn drawn(&self, member: MemberId) -> bool {
        matches!(self.member(member), Some(Member::Multitrack(e)) if e.is_recording())
    }

    /// Whether anything is drawn in member `member`'s window as it is
    /// written: a take, notes, a curve under a hand.
    fn grows(&self, member: MemberId) -> bool {
        matches!(self.member(member), Some(Member::Multitrack(e)) if e.writing() || e.grows())
    }

    /// **What grew in member `member`'s window**, drawn as it is written: ten
    /// times a second of the engine's, whatever the turns are, and what is
    /// recorded as far as it was measured.
    fn draw_grown(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        caller: &mut dyn Caller,
        ran: &mut Ran,
    ) {
        let Some(clock) = self.engine.as_ref().map(|engine| engine.clock()) else {
            return;
        };
        // a take that landed, or that nobody records any more, is let go at once
        let over = tracks.recording.is_none()
            && matches!(self.member(member), Some(Member::Multitrack(e)) if e.grows());
        if !over && clock.abs_diff(tracks.grown_at) < (GROWS * tracks.rate) as u64 {
            return;
        }
        tracks.grown_at = clock;
        let (names, boxes) = self.boxes_grown(member, tracks, caller);
        let now = self.multitrack_position(tracks);
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            let said = editor.set_growing(names);
            for correction in said.into_iter().chain(editor.grown(now, boxes)) {
                ran.effects.push(set(correction));
            }
        }
    }

    /// **The boxes being recorded in member `member`'s window**, by name, and
    /// what each grew by since it was last asked: a box a track, over the
    /// pass under way, where the regions it leaves will lie.
    fn boxes_grown(
        &self,
        member: MemberId,
        tracks: &mut Tracks,
        caller: &mut dyn Caller,
    ) -> (Vec<String>, Vec<Value>) {
        let (Some(engine), Some(Member::Multitrack(editor)), Some(recording)) =
            (&self.engine, self.member(member), &mut tracks.recording)
        else {
            return Default::default();
        };
        let shown: Vec<String> = editor.growing().to_vec();
        let (mut names, mut pieces) = (Vec::new(), Vec::new());
        let (time, within) = (&recording.time, recording.within);
        let latency = engine.round_trip();
        let most = match recording.stage {
            Stage::Rolling => u64::MAX,
            Stage::Arriving { lasted, .. } | Stage::Closing { lasted, .. } => lasted,
        };
        let sounds = recording.takes.iter().filter(|take| take.is_sound());
        let paths: Vec<&str> = sounds.map(|take| take.path.as_str()).collect();
        let mut measured = caller.measured(&paths).into_iter();
        for take in &mut recording.takes {
            let track = take.track.0.to_string();
            let name = |pass: usize| format!("{track}.{pass}");
            let grown = match take.of {
                What::Sound => measured.next().flatten().and_then(|new| {
                    let until = (new.first + new.stats.len() / (new.channels * 3)) * SUMMARY_BUCKET;
                    let lasted = (until as u64).saturating_sub(latency).min(most);
                    let passes = time.passes(lasted, latency, within, tracks.rate);
                    let pass = passes.last()?;
                    let length = pass.span.end.0 - pass.span.start.0;
                    let read = (pass.read * tracks.rate, length * tracks.rate);
                    let mut piece = sound_piece(&new, read)?;
                    piece["at"] = json!(pass.span.start.0 * editor.rate());
                    piece["rate"] = json!(tracks.rate / editor.rate());
                    Some((passes.len(), piece))
                }),
                What::Notes(Some(id)) => {
                    engine.midi_since(id, take.coming.read()).and_then(|came| {
                        take.coming.take(&came.messages);
                        let lasted = (came.now.max(0) as u64).min(most);
                        let passes = time.passes(lasted, 0, within, tracks.rate);
                        let coming = &mut take.coming;
                        coming.pieces(&passes, tracks.rate, editor.rate()).pop()
                    })
                }
                _ => None,
            };
            if let Some((pass, mut piece)) = grown {
                piece["at"] = json!(piece["at"].as_f64().map(f64::round));
                piece["name"] = json!(name(pass));
                piece["track"] = json!(track);
                names.push(name(pass));
                pieces.push(piece);
            } else {
                // what there is of it stands
                let of = format!("{track}.");
                names.extend(shown.iter().find(|n| n.starts_with(&of)).cloned());
            }
        }
        (names, pieces)
    }

    /// The files being recorded, for the caller to measure as they are
    /// written.
    fn following(&self) -> Vec<Following> {
        let mut out = Vec::new();
        for (member, tracks) in &self.tracks {
            let (Some(Member::Multitrack(editor)), Some(recording)) =
                (self.member(*member), &tracks.recording)
            else {
                continue;
            };
            let Some(place) = editor.made_place() else {
                continue;
            };
            out.extend(
                (recording.takes.iter())
                    .filter(|t| t.is_sound())
                    .map(|take| Following {
                        recording: u64::from(*member),
                        path: take.path.clone(),
                        peaks: place.peaks_for(&take.path),
                        every: editor.piece_length(),
                    }),
            );
        }
        out
    }

    /// What member `member`'s window draws of a recording.
    fn draw_recording(&mut self, member: MemberId, drawn: Option<Drawn>, ran: &mut Ran) {
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            for correction in editor.draw_recording(drawn) {
                ran.effects.push(set(correction));
            }
        }
    }

    /// **The transport is about to move, or a hand said so**: a recording
    /// under way ends here, before it does.
    pub(super) fn recording_ended(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) {
        self.recording_seen(tracks);
        let Some(engine) = self.engine.as_ref() else {
            return;
        };
        let clock = engine.clock();
        let latency = engine.round_trip() - engine.late();
        let tail = (TAIL * tracks.rate) as u64;
        let Some(recording) = tracks.recording.as_mut().filter(|r| r.rolls()) else {
            return;
        };
        let lasted = recording.time.lasted(clock);
        if let Some(began) = recording.time.began.filter(|_| lasted > 0) {
            recording.latency = latency;
            recording.stage = Stage::Arriving {
                lasted,
                until: began.max(0) as u64 + lasted + recording.ends_late() + tail,
            };
        } else {
            // called off before its first sample: nothing is in the files
            if let Some(recording) = tracks.recording.take() {
                self.drop_notes(&recording);
            }
            let _ = tracks.playback.end_takes(ids);
            tell(ran, "the recording ended before it began".into());
        }
        self.draw_recording(member, None, ran);
    }

    /// **What is being recorded ends here, and is kept**: the engine it runs on
    /// lost its device, and closes the files with what was written of them.
    /// Called before the engine is let go of, and what it answers is given back
    /// over the next one ([`Self::recordings_kept`]), where it lands.
    pub fn recordings_cut(&mut self, ids: &mut IdSpaces) -> Cut {
        let mut cut = Cut {
            ran: self.rolls_cut(ids),
            ..Cut::default()
        };
        for member in self.tracks.keys().copied().collect::<Vec<_>>() {
            let Some(mut tracks) = self.tracks.remove(&member) else {
                continue;
            };
            let mut ran = Ran::default();
            self.recording_ended(member, &mut tracks, ids, &mut ran);
            let clock = self.engine.as_ref().map_or(0, |engine| engine.clock());
            let mut recording = tracks.recording.take();
            if let Some(ended) = recording.as_mut() {
                let late = ended.ends_late();
                if let Stage::Arriving { lasted, .. } = ended.stage {
                    // what had come in of it: the last of it was on its way
                    let came = ended.time.lasted(clock).saturating_sub(late);
                    ended.stage = Stage::Closing {
                        lasted: lasted.min(came),
                        needed: 0,
                        gone: 0,
                        until: 0,
                        seen: Vec::new(),
                    };
                    self.write_notes(ended, &mut ran);
                    tell(
                        &mut ran,
                        "the recording ended with the audio device: what came in is kept".into(),
                    );
                }
            }
            recording = recording.filter(|recording| !recording.takes.is_empty());
            if recording.is_some() || tracks.after.is_some() {
                (cut.members).push((member, recording, tracks.after.take()));
            }
            self.tracks.insert(member, tracks);
            if !ran.effects.is_empty() {
                cut.ran.push((member, ran));
            }
        }
        cut
    }

    /// The recordings `cut` kept, on their members again: each lands as one
    /// that was stopped does ([`Self::recordings`]), now that its files are
    /// closed.
    pub fn recordings_kept(&mut self, cut: Cut) -> Vec<(MemberId, Ran)> {
        let clock = self.engine.as_ref().map_or(0, |engine| engine.clock());
        for (member, recording, after) in cut.members {
            let Some(tracks) = self.tracks.get_mut(&member) else {
                continue;
            };
            tracks.recording = recording;
            tracks.after = after;
            if let Some(Recording {
                stage: Stage::Closing { gone, until, .. },
                ..
            }) = &mut tracks.recording
            {
                *gone = 0;
                *until = clock + (PATIENCE * tracks.rate) as u64;
            }
        }
        cut.ran
    }

    /// The clock of the first sample of a recording, noted once it rolls.
    fn recording_seen(&self, tracks: &mut Tracks) {
        let Some(engine) = self.engine.as_ref() else {
            return;
        };
        let transport = tracks.playback.transport();
        let Some(recording) = tracks.recording.as_mut() else {
            return;
        };
        if recording.time.seen(engine.as_ref(), transport) {
            tracks.playback.set_rolling(true);
        }
        if recording.rolls() {
            recording.note_late(engine.as_ref());
        }
        if recording.time.began.is_some() {
            let played = recording.time.lasted(engine.clock());
            (tracks.playback).takes_started(recording.time.start, played);
        }
    }

    /// **The recordings under way, looked at**: one whose pass ended, one
    /// whose last sound has arrived, one whose files are whole and land. Asked
    /// on every turn of the application's while there is any
    /// ([`Self::recording`]).
    pub fn recordings(
        &mut self,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
    ) -> Vec<(MemberId, Ran)> {
        let members: Vec<MemberId> = self
            .tracks
            .iter()
            .filter(|(member, tracks)| {
                tracks.recording.is_some()
                    || tracks.after.is_some()
                    || self.drawn(**member)
                    || self.grows(**member)
            })
            .map(|(member, _)| *member)
            .collect();
        caller.follow(&self.following());
        let mut out = self.roll_recordings(ids);
        for member in members {
            let Some(mut tracks) = self.tracks.remove(&member) else {
                continue;
            };
            let mut ran = Ran::default();
            self.recording_goes_on(member, &mut tracks, caller, ids, &mut ran);
            if tracks.recording.is_none() {
                // one dropped by something else, its nodes freed, too
                self.draw_recording(member, None, &mut ran);
                self.after_work(member, &mut tracks, caller, ids, &mut ran);
            }
            self.draw_grown(member, &mut tracks, caller, &mut ran);
            self.tell_take(member, &tracks);
            if self.hear(member, &mut tracks, ids) {
                ran.effects.push(effect("resync", json!({})));
            }
            self.tracks.insert(member, tracks);
            if !ran.effects.is_empty() || ran.render.is_some() || ran.end.is_some() {
                out.push((member, ran));
            }
        }
        out
    }

    fn recording_goes_on(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) {
        self.recording_seen(tracks);
        let Some(engine) = self.engine.as_ref() else {
            return;
        };
        let clock = engine.clock();
        let under_way = tracks.playback.under_way(&|t| engine.rolling(t));
        let rate = tracks.rate;
        let Some(recording) = tracks.recording.as_mut() else {
            return;
        };
        let late = recording.ends_late();
        match &mut recording.stage {
            Stage::Rolling => {
                if recording.time.over(clock, under_way, rate) {
                    self.recording_ended(member, tracks, ids, ran);
                }
            }
            Stage::Arriving { lasted, until } => {
                if clock >= *until {
                    recording.stage = Stage::Closing {
                        lasted: *lasted,
                        needed: *lasted + late,
                        gone: clock + GONE,
                        until: clock + (PATIENCE * rate) as u64,
                        seen: Vec::new(),
                    };
                    let _ = tracks.playback.end_takes(ids);
                    let whole = self.write_notes(recording, ran);
                    if recording.takes.is_empty() {
                        tracks.recording = None;
                    }
                    if !whole {
                        call_off(tracks, ran);
                    }
                }
            }
            // its node is still going, and with it the file's end
            Stage::Closing { gone, .. } if clock < *gone => {}
            Stage::Closing {
                lasted,
                needed,
                until,
                seen,
                ..
            } => {
                let read: Vec<u64> = recording
                    .takes
                    .iter()
                    .filter(|take| take.is_sound())
                    .map(|take| caller.header(&take.path).map_or(0, |h| h.frames))
                    .collect();
                let whole = read == *seen && read.iter().all(|frames| *frames >= *needed);
                *seen = read;
                // each with its peaks, which are of what was measured already
                let mut sounds = recording.takes.iter().filter(|take| take.is_sound());
                let whole = whole && sounds.all(|take| caller.followed(&take.path));
                if whole || clock >= *until {
                    let last = clock > *until + (RETRIES * rate) as u64;
                    let (lasted, recording) = (*lasted, recording.clone());
                    self.land_recording(
                        member,
                        tracks,
                        recording,
                        (lasted, last),
                        caller,
                        ids,
                        ran,
                    );
                }
            }
        }
    }

    /// **The files, whole, the window's and on their tracks**: one entry of
    /// the history, their peaks measured after.
    #[allow(clippy::too_many_arguments)] // one call, the turn's
    fn land_recording(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        recording: Recording,
        (lasted, last): (u64, bool),
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) {
        tracks.recording = None;
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return;
        };
        let Some(place) = editor.made_place() else {
            return;
        };
        let rate = recording.rate;
        let secs = |frames: u64| frames as f64 / rate;
        let passes_of =
            |latency: u64| (recording.time).passes(lasted, latency, recording.within, rate);
        let kept = !passes_of(0).is_empty();
        let first_late = recording.late.first().map_or(0, |(_, late)| *late);
        // where, in the files of sound, what is heard is late by another
        let moved: Vec<(f64, f64)> = (recording.late.iter().skip(1))
            .map(|&(rolled, late)| {
                let from = secs(recording.latency + first_late + rolled);
                (from, (late as f64 - first_late as f64) / rate)
            })
            .collect();
        let multitrack = editor.multitrack().clone();
        let mut taken = editor.known_sources();
        let (mut files, mut recorded, mut unplaced) = (Vec::new(), Vec::new(), Vec::new());
        for take in &recording.takes {
            let (held, measure, duration, channels, latency) =
                if let What::Read(sequence) = &take.of {
                    let read = sequences::Read {
                        path: take.path.clone(),
                        sequence: (**sequence).clone(),
                    };
                    let held = Held::Sequence {
                        sequence: sequence.clone(),
                        read: Some(Box::new(read)),
                    };
                    let duration = secs(recording.lead + lasted);
                    (held, None, duration, None, recording.lead)
                } else {
                    match sources::take(&take.path, &place, &mut |path| caller.header(path)) {
                        Ok((file, measure)) => {
                            let duration = file.frames as f64 / file.rate.max(1.0);
                            let channels = Some(file.channels as usize);
                            let late = recording.latency + first_late;
                            (Held::Take(file), measure, duration, channels, late)
                        }
                        Err(why) => {
                            files::unclaim(&take.path);
                            say(ran, format!("{} was not recorded: {why}", take.name));
                            call_off(tracks, ran);
                            continue;
                        }
                    }
                };
            let measured = matches!(held, Held::Take(_));
            let source = clausters_document::multitrack::picture::fresh_source(&multitrack, &taken);
            taken.push(source);
            files.push(File {
                source,
                placed: clausters_document::multitrack::import::Imported {
                    source,
                    start: 0.0,
                    duration,
                    length: Second(duration),
                    name: Some(take.name.clone()),
                    channels,
                },
                held,
                makes: Vec::new(),
                measure,
                stamp: None,
            });
            // a track removed meanwhile leaves its file on the list
            if multitrack.track(take.track).is_some() {
                recorded.push(Recorded {
                    track: take.track,
                    source,
                    name: Some(take.name.clone()),
                    passes: passes_of(latency),
                    moved: if measured { moved.clone() } else { Vec::new() },
                });
            } else {
                unplaced.push(take.name.clone());
            }
        }
        if files.is_empty() {
            return;
        }
        let importing = Importing {
            files,
            at: secs(recording.time.start),
            track: None,
            label: "record".into(),
            tempo: None,
            place: !recorded.is_empty() && kept,
            recorded,
            unplaced,
        };
        let import = Command::Import(Box::new(importing));
        match self.run_multitrack_operation(member, import, caller, ids, ran) {
            Ok((Some(Landed::Import(importing)), _)) => {
                self.place_import(member, tracks, *importing, ids, ran);
            }
            Ok(_) => {}
            // a save or a render holds the multitrack: once more, later
            Err(_) if !last => tracks.recording = Some(recording),
            Err(why) => {
                call_off(tracks, ran);
                say(
                    ran,
                    format!("the recording is in the multitrack's audio folder: {why}"),
                );
            }
        }
    }

    /// **What waited for the work under way, done** now that nothing is
    /// recorded and nothing else holds the multitrack (a file arriving, its
    /// peaks measured).
    fn after_work(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) {
        if tracks.after.is_some() && self.held_by_work(member) {
            return;
        }
        let did = match tracks.after.take() {
            None => return,
            Some(After::Save(save)) => self.save_document(member, tracks, save, ran).map(|_| ()),
            Some(After::Leave(Leaving::Window)) => {
                self.close_tracks(member, tracks, ids);
                ran.effects.push(self.closing(member, "closeWindow"));
                Ok(())
            }
            Some(After::Leave(Leaving::File(change))) => self
                .change_file(member, tracks, change, caller, ids, ran)
                .map(|_| ()),
        };
        if let Err(why) = did {
            say(ran, why.clone());
            ran.end = Some(Err(Raised {
                kind: "command".into(),
                message: why,
            }));
        }
    }

    /// **The device's inputs a track of sound is armed or monitored with,
    /// open**, or said why not.
    pub(super) fn wants_inputs(&mut self, member: MemberId, ran: &mut Ran) {
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return;
        };
        let taking: Vec<NodeId> = (editor.taking())
            .filter_map(|(track, notes)| (!notes).then_some(track))
            .collect();
        let Some(engine) = self.engine.as_mut().filter(|_| !taking.is_empty()) else {
            return;
        };
        let inputs = match engine.open_input() {
            Ok(inputs) => inputs,
            Err(why) => {
                self.input_awaited = Some(member);
                return say(ran, why);
            }
        };
        self.input_awaited = None;
        self.input_told(ran);
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return;
        };
        let multitrack = editor.multitrack();
        for (n, track) in multitrack.tracks.iter().enumerate() {
            if taking.contains(&track.id)
                && let Some(why) = left_out(track, &name_of(track, n), inputs)
            {
                say(ran, why);
            }
        }
    }

    /// **An input that opened after it was asked for**, as a browser's does
    /// once the person allows it: the window told it was not yet is told it
    /// is, and which of its tracks it has nothing for.
    pub fn input_opened(&mut self) -> Option<(MemberId, Ran)> {
        let member = self.input_awaited?;
        if self.engine.as_ref().is_none_or(|e| e.inputs() == 0) {
            return None;
        }
        let mut ran = Ran::default();
        tell(&mut ran, "the input is open".into());
        self.wants_inputs(member, &mut ran);
        self.input_awaited = None;
        Some((member, ran))
    }

    /// **Every multitrack's window told whether the input is open**, which the
    /// tracks a file says are always heard wait for.
    pub(super) fn input_told(&mut self, ran: &mut Ran) {
        let Some(open) = self.engine.as_ref().map(|engine| engine.inputs() > 0) else {
            return;
        };
        for seat in &mut self.seats {
            if let Member::Multitrack(editor) = &mut seat.member {
                for correction in editor.set_input_open(open) {
                    ran.effects.push(set(correction));
                }
            }
        }
    }

    /// **Whether anything takes what comes in at the MIDI input**: a track of
    /// notes armed, monitored or being recorded, or a roll armed. It is what the application's
    /// front opens the input for.
    #[must_use]
    pub fn takes_midi(&self) -> bool {
        let notes = |r: &Recording| r.takes.iter().any(|take| !take.is_sound());
        (self.tracks.values()).any(|t| t.recording.as_ref().is_some_and(notes))
            || self.seats.iter().any(|seat| match &seat.member {
                Member::Multitrack(editor) => editor.taking().any(|(_, notes)| notes),
                Member::Notes(editor) => editor.armed(),
                _ => false,
            })
    }

    /// **What is heard and metered of the inputs, as things now are**: an
    /// armed track's level while it does not play what it holds, and its sound
    /// as its track's `monitor` says, through the track. Whether a track's
    /// level is read elsewhere for it, which the window is told.
    pub(super) fn hear(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        ids: &mut IdSpaces,
    ) -> bool {
        let entering = self.entering(member);
        let mut moved = false;
        if tracks.entering != entering {
            tracks.entering = entering;
            let plan = Reach {
                plan: true,
                ..Reach::NONE
            };
            moved = self.sound(member, tracks, plan, ids);
        }
        let (Some(engine), Some(Member::Multitrack(editor))) = (
            self.engine.as_mut(),
            self.seats.get(member as usize).map(|s| &s.member),
        ) else {
            return moved;
        };
        let taking: Vec<(NodeId, bool)> = editor.taking().collect();
        let open = engine.inputs();
        let rolling = tracks.playback.under_way(&|t| engine.rolling(t));
        let recording = tracks.recording.as_ref().is_some_and(Recording::rolls);
        let armed = editor.armed();
        let multitrack = editor.multitrack();
        let mut inputs = Vec::new();
        if !taking.is_empty() {
            let silenced = routing::silenced(&multitrack);
            for (id, notes) in taking {
                let Some(track) = multitrack.track(id) else {
                    continue;
                };
                let armed = armed.contains(&id);
                // no strip is after a MIDI output, whose mute is here
                let shut =
                    notes && track.midi_output.is_some() && (track.muted || silenced.contains(&id));
                let heard = !shut && track.monitor.heard(armed, rolling, recording);
                // notes that nobody hears have no level to show
                if !heard && (notes || !armed || (rolling && !recording)) {
                    continue;
                }
                let player = match notes.then(|| engine.midi_bus(ids, track.midi_input.as_deref()))
                {
                    Some(None) => continue,
                    Some(Some(bus)) => Some(match &track.midi_output {
                        Some(port) => outputs::player(port, bus),
                        None => player(track, &tracks.playback, bus),
                    }),
                    None => None,
                };
                let of = match notes {
                    true => Vec::new(),
                    false => recording::inputs_of(track, editor.width_of(track), open),
                };
                // as wide as what comes in makes it, where it holds nothing
                let holds = (track.active_take_lane()).is_some_and(|l| !l.regions.is_empty());
                let width = match holds {
                    true => editor.width_of(track).max(of.len()),
                    false => of.len(),
                };
                inputs.push(Input {
                    track: id.0,
                    inputs: of,
                    player,
                    heard,
                    // what a track plays beside it stays in time with the rest
                    live: armed || !holds,
                    width: (!notes).then_some(width),
                });
            }
        }
        // an id space run out leaves them unheard
        let _ = tracks.playback.hear(&inputs, ids);
        // **a plugin that plays what comes in sounds as the track's own does**
        let players = tracks.playback.players();
        tracks.players.retain(|held| players.contains(held));
        for (track, node) in players {
            if tracks.players.contains(&(track, node)) {
                continue;
            }
            let id = NodeId(track);
            let own = tracks.playback.instrument_node(track);
            let state = own
                .and_then(|own| engine.plugin_state(own).ok())
                .or_else(|| {
                    let held = multitrack.track(id)?.instrument.as_ref()?.state.clone();
                    serde_json::from_value::<Vec<u8>>(held?).ok()
                });
            // one no plugin has answered for yet is looked at again
            let values = (multitrack.track(id))
                .and_then(|track| Some(track.instrument.as_ref()?.values.clone()))
                .unwrap_or_default();
            if state.is_none_or(|state| engine.load_plugin_state(node, &state, &values)) {
                tracks.players.push((track, node));
            }
        }
        drop(multitrack);
        match self.member_mut(member) {
            Some(Member::Multitrack(editor)) => moved | editor.set_meters(meters_of(tracks)),
            _ => moved,
        }
    }

    /// **How many inputs of sound come into each track that holds nothing**,
    /// armed or monitored: a track is as wide as what it holds, and one with
    /// no take yet is panned as the take it is about to have will be.
    fn entering(&self, member: MemberId) -> BTreeMap<NodeId, usize> {
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return BTreeMap::new();
        };
        let open = self.engine.as_ref().map_or(0, |engine| engine.inputs());
        let taking: Vec<NodeId> = (editor.taking())
            .filter_map(|(track, notes)| (!notes).then_some(track))
            .collect();
        if taking.is_empty() || open == 0 {
            return BTreeMap::new();
        }
        let multitrack = editor.multitrack();
        (taking.iter())
            .filter_map(|id| multitrack.track(*id))
            .filter(|track| (track.active_take_lane()).is_none_or(|lane| lane.regions.is_empty()))
            .map(|track| {
                let from = recording::inputs_of(track, editor.width_of(track), open);
                (track.id, from.len())
            })
            .filter(|(_, width)| *width > 0)
            .collect()
    }
}

/// **What plays the notes that come in for `track`**, from event bus `notes`:
/// its instrument, or the default one.
fn player<M: Medium>(track: &Track, playback: &MultitrackPlayback<M>, notes: i32) -> Player {
    let held = track.instrument.as_ref();
    let def = held.map_or("default", |held| &held.def).to_string();
    let controls = held.map(|held| &held.values).into_iter().flatten();
    Player {
        one_node: held.is_some_and(|held| held.plugin.is_some()),
        channels: playback.def_outputs(&def).unwrap_or(2),
        controls: controls.map(|(k, v)| (k.clone(), *v as f32)).collect(),
        def,
        notes,
    }
}
