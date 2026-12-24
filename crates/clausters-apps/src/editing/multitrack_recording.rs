//! **A recording into a multitrack member**, from the record tool to the
//! regions it leaves: the armed tracks' files opened on the sample the pass
//! starts, the pass followed until something ends it, the files left to run
//! until what was played against its last sample has come in, and then, whole,
//! landed as an import's are (`Editing::place_import`) by the document's rule
//! ([`recording::land`]).
//!
//! **Any move of the transport ends it**: a pause, a stop, a locate, a loop
//! changed. A recording is one stretch of time, and what it holds is read off
//! where the transport was at each instant of it ([`recording::passes`]).
//!
//! A window closed over a recording leaves its file in the multitrack's
//! `audio/`, on no track.

use std::collections::HashSet;

use clausters_core::wire::ids::IdSpaces;
use clausters_document::NodeId;
use clausters_document::multitrack::recording::{self, Recorded, Rolled};
use clausters_document::multitrack::{Span, routing};
use clausters_document::timebase::Second;
use clausters_editing::metronome::Counts;
use clausters_editing::pass::Pass;
use clausters_editing::recorder::{Input, TakeOut};
use serde_json::json;

use super::multitrack_operations::Landed;
use super::multitrack_runs::{Tracks, effect};
use super::{Caller, Editing, Member, MemberId, Ran};
use crate::multitrack::editor::recording::Drawn;
use crate::multitrack::import::{self, AUDIO, File, Held, Importing};
use crate::multitrack::operations::Command;
use crate::multitrack::{rendering, sources};

/// How far ahead of a rolling transport a recording starts, in seconds: what
/// making its files takes.
const AHEAD: f64 = 0.1;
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
/// A span with no end, in seconds.
const OPEN: f64 = 1e9;

/// One file being written.
#[derive(Clone, Debug)]
struct Take {
    track: NodeId,
    name: String,
    path: String,
}

/// How far a recording is.
#[derive(Clone, Debug)]
enum Stage {
    /// The pass rolls, or is counted in.
    Rolling,
    /// It rolled for `lasted`, and the files run until the engine's `until`.
    Arriving { lasted: u64, until: u64 },
    /// The files are closed by the engine's `gone`, and read `seen` frames each
    /// when last looked at.
    Closing {
        lasted: u64,
        gone: u64,
        until: u64,
        seen: Vec<u64>,
    },
}

/// **One recording**, in the engine's samples.
#[derive(Clone, Debug)]
pub(super) struct Recording {
    takes: Vec<Take>,
    /// Where on the timeline the files start.
    start: u64,
    /// The span it loops over.
    looping: Option<(u64, u64)>,
    /// Where it ends by itself.
    end: Option<u64>,
    /// The span kept, in seconds.
    within: Option<Span>,
    /// The engine's clock as the files started, once they have.
    began: Option<i64>,
    /// How late what is played along with it is in the files.
    latency: u64,
    /// The clock when nothing of it was last seen rolling before it began.
    idle: Option<u64>,
    stage: Stage,
}

impl Recording {
    pub(super) fn rolls(&self) -> bool {
        matches!(self.stage, Stage::Rolling)
    }

    /// How long it had rolled at the engine's `clock`, no longer than to its
    /// own end.
    fn lasted(&self, clock: u64) -> u64 {
        let rolled = self
            .began
            .map_or(0, |began| (clock as i64 - began).max(0) as u64);
        match self.end {
            Some(end) if self.looping.is_none() => rolled.min(end.saturating_sub(self.start)),
            _ => rolled,
        }
    }
}

fn say(ran: &mut Ran, reason: impl Into<String>) {
    ran.effects
        .push(effect("say", json!({ "reason": reason.into() })));
}

impl Editing {
    /// Whether anything is recorded, or on its way to its track.
    pub fn recording(&self) -> bool {
        self.tracks.values().any(|t| t.recording.is_some())
    }

    /// What member `member`'s transport tools read of recording: whether one
    /// is under way, and whether bars are counted and played before one.
    pub(super) fn recording_reads(&self, member: MemberId) -> (bool, bool, bool) {
        self.tracks
            .get(&member)
            .map_or((false, false, false), |tracks| {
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
            Some(false) => say(ran, "the last recording is still being written"),
            None => {
                if let Err(why) = self.start_recording(member, tracks, looping, ids, ran) {
                    say(ran, why);
                }
            }
        }
    }

    /// The files the armed tracks are recorded into, and what is written of
    /// the device into each.
    fn takes_out(&mut self, member: MemberId) -> Result<(Vec<Take>, Vec<TakeOut>), String> {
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
        let inputs = engine.open_input()?;
        let multitrack = editor.multitrack();
        let (mut takes, mut outs, mut chosen) = (Vec::new(), Vec::new(), HashSet::new());
        for (n, track) in multitrack.tracks.iter().enumerate() {
            if !armed.contains(&track.id) {
                continue;
            }
            let name = track
                .name
                .clone()
                .unwrap_or_else(|| format!("Track {}", n + 1));
            let from = recording::inputs_of(track, inputs);
            if from.is_empty() {
                return Err(format!("{name}: the device has none of its inputs"));
            }
            let file = format!("{}.wav", rendering::job_file_name(&name));
            let path = import::unique(&place, &file, &mut chosen);
            outs.push(TakeOut {
                inputs: from,
                path: path.clone(),
            });
            takes.push(Take {
                track: track.id,
                name,
                path,
            });
        }
        let folder = place.folder_of(AUDIO);
        clausters_core::platform::files::create_dir_all(&folder)
            .map_err(|e| format!("{folder}: {e}"))?;
        Ok((takes, outs))
    }

    fn start_recording(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        looping: bool,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> Result<(), String> {
        let (takes, outs) = self.takes_out(member)?;
        let (range, cursor) = self.multitrack_view(member);
        let (punch, counts) = match self.member(member) {
            Some(Member::Multitrack(editor)) => {
                let multitrack = editor.multitrack();
                (multitrack.punch, Counts::of_multitrack(&multitrack))
            }
            _ => return Err("the member is not a multitrack".into()),
        };
        let engine = self.engine.as_ref().ok_or("the window has no engine")?;
        let punched = punch.map(|p| (tracks.frame(p.start.0), tracks.frame(p.end.0)));
        let behind = "the punch is behind where the recording starts";
        let secs = |frame: u64| frame as f64 / tracks.rate;

        let rolling = tracks
            .playback
            .transport()
            .filter(|t| engine.rolling(*t))
            .and_then(|t| engine.position(t));
        let mut recording = Recording {
            takes,
            start: 0,
            looping: None,
            end: None,
            within: None,
            began: None,
            latency: 0,
            idle: None,
            stage: Stage::Rolling,
        };
        // where what is kept starts
        let kept;
        if let Some(here) = rolling {
            let mut at = here + (AHEAD * tracks.rate) as u64;
            let ahead = at - here;
            let mut end = None;
            match tracks.playback.pass() {
                Some(Pass::Loop { from, to }) if here < to => {
                    recording.looping = Some((from, to));
                    if at >= to {
                        at = from + (at - to) % (to - from);
                    }
                }
                Some(Pass::Until { end: until, .. }) => end = until,
                _ => {}
            }
            if recording.looping.is_none() && punched.is_some_and(|(_, to)| to <= at) {
                return Err(behind.into());
            }
            recording.start = at;
            recording.end = end.into_iter().chain(punched.map(|(_, to)| to)).min();
            recording.began = Some((engine.clock() + ahead) as i64);
            recording.within = punch;
            kept = punched.map_or(at, |(from, _)| from.max(at));
            tracks
                .playback
                .write(at, &outs, ids)
                .map_err(|e| e.to_string())?;
        } else {
            let view = tracks.view(range, cursor);
            let (mut start, mut pass) = tracks.playback.space(looping, view);
            if let Pass::Until { end, .. } = &mut pass {
                // **a recording goes on past the contents**: it is ended by the
                // selection, the punch or a hand
                if range.is_none() {
                    *end = None;
                }
                if punched.is_some_and(|(_, to)| to <= start) {
                    return Err(behind.into());
                }
                *end = end.iter().copied().chain(punched.map(|(_, to)| to)).min();
                recording.end = *end;
            }
            if let Pass::Loop { from, to } = pass {
                recording.looping = Some((from, to));
            }
            kept = punched.map_or(start, |(from, _)| from.max(start));
            recording.within = punch;
            let bars = tracks.playback.metronome().pre_roll();
            if bars > 0 {
                start = tracks.frame(counts.before(secs(kept), bars)).min(start);
                // what is played before is in the file and not on the track
                let first = recording.looping.map_or(kept, |(from, _)| from.min(kept));
                recording.within = recording
                    .within
                    .or_else(|| Some(Span::new(Second(secs(first)), Second(OPEN))));
            }
            recording.start = start;
            let count = tracks.playback.metronome().count_in();
            tracks
                .playback
                .record(start, pass, count, &outs, ids)
                .map_err(|e| e.to_string())?;
        }
        let drawn = Drawn {
            tracks: recording.takes.iter().map(|t| t.track).collect(),
            from: secs(kept),
            to: punch.map(|p| p.end.0),
        };
        tracks.recording = Some(recording);
        self.draw_recording(member, Some(drawn), ran);
        Ok(())
    }

    /// What member `member`'s window draws of a recording.
    fn draw_recording(&mut self, member: MemberId, drawn: Option<Drawn>, ran: &mut Ran) {
        if let Some(Member::Multitrack(editor)) = self.member_mut(member) {
            for correction in editor.draw_recording(drawn) {
                ran.effects
                    .push(json!({"kind": "set", "widget": correction.widget,
                        "props": correction.props}));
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
        let (clock, latency) = (engine.clock(), engine.round_trip());
        let tail = (TAIL * tracks.rate) as u64;
        let Some(recording) = tracks.recording.as_mut().filter(|r| r.rolls()) else {
            return;
        };
        let lasted = recording.lasted(clock);
        if let Some(began) = recording.began.filter(|_| lasted > 0) {
            recording.latency = latency;
            recording.stage = Stage::Arriving {
                lasted,
                until: began.max(0) as u64 + lasted + latency + tail,
            };
        } else {
            // called off before its first sample: no file was made
            tracks.recording = None;
            let _ = tracks.playback.end_takes(ids);
        }
        self.draw_recording(member, None, ran);
    }

    /// The clock of the first sample of a recording, noted once it rolls.
    fn recording_seen(&self, tracks: &mut Tracks) {
        let Some(engine) = self.engine.as_ref() else {
            return;
        };
        let transport = tracks.playback.transport().filter(|t| engine.rolling(*t));
        let Some(recording) = tracks.recording.as_mut() else {
            return;
        };
        if recording.began.is_some() {
            return;
        }
        let at = transport.and_then(|t| engine.position(t));
        if let Some(at) = at.filter(|at| *at > recording.start) {
            recording.began = Some(engine.clock() as i64 - (at - recording.start) as i64);
            tracks.playback.set_rolling(true);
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
            .filter(|(_, tracks)| tracks.recording.is_some())
            .map(|(member, _)| *member)
            .collect();
        let mut out = Vec::new();
        for member in members {
            let Some(mut tracks) = self.tracks.remove(&member) else {
                continue;
            };
            let mut ran = Ran::default();
            self.recording_goes_on(member, &mut tracks, caller, ids, &mut ran);
            self.hear(member, &mut tracks, ids);
            self.tracks.insert(member, tracks);
            if !ran.effects.is_empty() || ran.render.is_some() {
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
        match &mut recording.stage {
            Stage::Rolling => {
                let ended = match (recording.began, recording.end) {
                    // its own end, with the transport stopped there or not
                    (Some(_), Some(end)) if recording.looping.is_none() => {
                        recording.lasted(clock) >= end - recording.start || !under_way
                    }
                    (Some(_), _) => !under_way,
                    // between a count and the pass neither may be seen to roll
                    (None, _) if !under_way => {
                        let since = *recording.idle.get_or_insert(clock);
                        clock > since + rate as u64
                    }
                    (None, _) => {
                        recording.idle = None;
                        false
                    }
                };
                if ended {
                    self.recording_ended(member, tracks, ids, ran);
                }
            }
            Stage::Arriving { lasted, until } => {
                if clock >= *until {
                    recording.stage = Stage::Closing {
                        lasted: *lasted,
                        gone: clock + GONE,
                        until: clock + (PATIENCE * rate) as u64,
                        seen: Vec::new(),
                    };
                    let _ = tracks.playback.end_takes(ids);
                }
            }
            // its node is still going, and with it the file's end
            Stage::Closing { gone, .. } if clock < *gone => {}
            Stage::Closing {
                lasted,
                until,
                seen,
                ..
            } => {
                let needed = *lasted + recording.latency;
                let read: Vec<u64> = recording
                    .takes
                    .iter()
                    .map(|take| caller.header(&take.path).map_or(0, |h| h.frames))
                    .collect();
                let whole = read == *seen && read.iter().all(|frames| *frames >= needed);
                *seen = read;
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
        let secs = |frames: u64| frames as f64 / tracks.rate;
        let span = |(from, to): (u64, u64)| Span::new(Second(secs(from)), Second(secs(to)));
        let passes = recording::passes(&Rolled {
            from: secs(recording.start),
            lasted: secs(lasted),
            looping: recording.looping.map(span),
            within: recording.within,
            latency: secs(recording.latency),
        });
        let multitrack = editor.multitrack().clone();
        let mut taken = editor.known_sources();
        let (mut files, mut recorded) = (Vec::new(), Vec::new());
        for take in &recording.takes {
            let mut info = None;
            let read = sources::take(&take.path, &place, &mut |path| {
                let header = caller.header(path)?;
                info = Some(header.clone());
                Ok(header)
            });
            let (file, measure) = match read {
                Ok(read) => read,
                Err(why) => {
                    say(ran, format!("{} was not recorded: {why}", take.name));
                    continue;
                }
            };
            let source = clausters_document::multitrack::picture::fresh_source(&multitrack, &taken);
            taken.push(source);
            let duration = file.frames as f64 / file.rate.max(1.0);
            files.push(File {
                source,
                placed: clausters_document::multitrack::import::Imported {
                    source,
                    duration,
                    length: Second(duration),
                    name: Some(take.name.clone()),
                    channels: Some(file.channels as usize),
                },
                held: Held::Take(file),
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
                    passes: passes.clone(),
                });
            }
        }
        if files.is_empty() {
            return;
        }
        let importing = Importing {
            files,
            at: secs(recording.start),
            track: None,
            label: "record",
            tempo: None,
            place: !recorded.is_empty() && !passes.is_empty(),
            recorded,
        };
        let import = Command::Import(Box::new(importing));
        match self.run_multitrack_operation(member, import, caller, ids, ran) {
            Ok((Some(Landed::Import(importing)), _)) => {
                self.place_import(member, tracks, *importing, ids, ran);
            }
            Ok(_) => {}
            // a save or a render holds the multitrack: once more, later
            Err(_) if !last => tracks.recording = Some(recording),
            Err(why) => say(
                ran,
                format!("the recording is in the multitrack's audio folder: {why}"),
            ),
        }
    }

    /// **The device's inputs a track is armed or monitored with, open**, or
    /// said why not.
    pub(super) fn wants_inputs(&mut self, member: MemberId, ran: &mut Ran) {
        let Some(Member::Multitrack(editor)) = self.member(member) else {
            return;
        };
        let wanted = !editor.armed().is_empty()
            || editor
                .multitrack()
                .tracks
                .iter()
                .any(|t| !t.monitor.is_off());
        if let Some(engine) = self.engine.as_mut().filter(|_| wanted)
            && let Err(why) = engine.open_input()
        {
            say(ran, why);
        }
    }

    /// **What is heard and metered of the inputs, as things now are**: an
    /// armed track's level while it does not play what it holds, and its sound
    /// as its track's `monitor` says, at the track's gain and pan and silent
    /// where the track is.
    pub(super) fn hear(&mut self, member: MemberId, tracks: &mut Tracks, ids: &mut IdSpaces) {
        let (Some(engine), Some(Member::Multitrack(editor))) = (
            self.engine.as_ref(),
            self.seats.get(member as usize).map(|s| &s.member),
        ) else {
            return;
        };
        let open = engine.inputs();
        if open == 0 {
            return;
        }
        let rolling = tracks.playback.under_way(&|t| engine.rolling(t));
        let recording = tracks.recording.as_ref().is_some_and(Recording::rolls);
        let armed = editor.armed();
        let multitrack = editor.multitrack();
        let of_interest = |t: &&clausters_document::multitrack::Track| {
            armed.contains(&t.id) || !t.monitor.is_off()
        };
        let mut inputs = Vec::new();
        if multitrack.tracks.iter().any(|t| of_interest(&t)) {
            let silenced = routing::silenced(&multitrack);
            for track in multitrack.tracks.iter().filter(of_interest) {
                let armed = armed.contains(&track.id);
                let heard = track.monitor.heard(armed, rolling, recording);
                if heard || (armed && (recording || !rolling)) {
                    inputs.push(Input {
                        track: track.id.0,
                        inputs: recording::inputs_of(track, open),
                        heard: heard && !track.muted && !silenced.contains(&track.id),
                        gain: track.level,
                        pan: track.pan,
                    });
                }
            }
        }
        drop(multitrack);
        // an id space run out leaves them unheard
        let _ = tracks.playback.hear(&inputs, ids);
    }
}
