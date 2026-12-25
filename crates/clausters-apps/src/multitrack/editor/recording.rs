//! **What a window says of recording**: which tracks are armed, what is heard
//! of their inputs, the span a recording is kept to, and the recording asked
//! for. The run itself is the editing context's
//! (`crate::editing::multitrack_recording`).
//!
//! **Arming is the window's** and no edit: it says what the next recording
//! writes on, and a file opened again records on nothing until a hand says
//! so. Whether a track is safe from recording and how its input is
//! monitored are the track's, kept with the multitrack and undone.

use clausters_document::NodeId;
use clausters_document::multitrack::edit::{MultitrackIntent, SpanKind};
use clausters_document::multitrack::recording::{Monitor, of_notes};
use clausters_document::multitrack::{Span, Track};
use clausters_document::timebase::Second;
use serde_json::{Map, Value, json};

use super::{Correction, MultitrackEditor, Outcome, TransportVerb};
use crate::transport::{COUNT_IN, PRE_ROLL, PUNCH, RECORD};
use crate::turn::verb_args;

/// The verb that arms a track, or lets it go.
pub const ARM: &str = "arm";
/// The verb that keeps a track from being recorded on.
pub const RECORD_SAFE: &str = "record_safe";
/// The verb that says whether a track's input is heard.
pub const MONITOR: &str = "monitor";

/// The verbs, by name.
pub const RECORDING_VERBS: &[&str] =
    &[RECORD, ARM, RECORD_SAFE, MONITOR, PUNCH, COUNT_IN, PRE_ROLL];

/// **What a verb is handed by a script**, beside its name.
#[derive(Debug, Clone, Default, serde::Deserialize)]
struct Args {
    /// The track; those held when none is named.
    #[serde(default)]
    track: Option<u64>,
    /// Whether it is armed, or safe; the other state when it is not said.
    #[serde(default)]
    on: Option<bool>,
    /// How its input is monitored; the next way when it is not said.
    #[serde(default)]
    monitor: Option<Monitor>,
    /// How many bars, none turning it off; the other state when not said.
    #[serde(default)]
    bars: Option<u32>,
    /// The punch's start and end, in seconds.
    #[serde(default)]
    start: Option<f64>,
    #[serde(default)]
    end: Option<f64>,
}

/// **What a recording draws while it lasts**: the tracks it writes on and the
/// span of them, in seconds, whose end is the play cursor until it gets to
/// `to`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drawn {
    pub(crate) tracks: Vec<NodeId>,
    pub(crate) from: f64,
    pub(crate) to: Option<f64>,
}

/// **How far a take is that no track holds yet**: work the multitrack does not
/// have, which a close asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnderWay {
    /// It is being recorded.
    Rolling,
    /// It ended and its files are being written.
    Arriving,
}

/// Why `track` is not recorded on, if it is not.
fn refuses(track: &Track) -> Option<&'static str> {
    if track.is_folder() {
        Some("a group or a folder is not recorded on")
    } else if track.feed.bus().is_some() {
        Some("a track that plays a bus is not recorded on")
    } else if track.frozen.is_some() {
        Some("the track is frozen")
    } else if track.record_safe {
        Some("the track is record safe")
    } else {
        None
    }
}

impl MultitrackEditor {
    /// **The tracks the next recording writes on**, in their order.
    #[must_use]
    pub fn armed(&self) -> Vec<NodeId> {
        self.multitrack()
            .tracks
            .iter()
            .filter(|t| self.armed.contains(&t.id) && refuses(t).is_none())
            .map(|t| t.id)
            .collect()
    }

    /// **The tracks that take what comes in**, armed or monitored, and whether
    /// what each takes is notes ([`of_notes`]) or a sound.
    pub(crate) fn taking(&self) -> impl Iterator<Item = (NodeId, bool)> {
        let armed = self.armed();
        let multitrack = self.multitrack();
        let taking = |t: &&Track| armed.contains(&t.id) || !t.monitor.is_off();
        let notes = |t: &Track| of_notes(t, |source| self.sequence(source).is_some());
        let taking: Vec<(NodeId, bool)> = (multitrack.tracks.iter())
            .filter(taking)
            .map(|t| (t.id, notes(t)))
            .collect();
        taking.into_iter()
    }

    /// Whether a recording is being written.
    #[must_use]
    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    /// The take under way, or none: the context's, told as it moves.
    pub(crate) fn set_under_way(&mut self, take: Option<UnderWay>) {
        self.under_way = take;
    }

    /// The take under way, if there is one.
    pub(crate) fn under_way(&self) -> Option<UnderWay> {
        self.under_way
    }

    /// The recording drawn over the tracks, or none.
    pub(crate) fn draw_recording(&mut self, drawn: Option<Drawn>) -> Vec<Correction> {
        if self.recording == drawn {
            return Vec::new();
        }
        self.recording = drawn;
        self.recording_corrections()
    }

    /// **The multitrack's props of recording**: `armed` and `monitors`, the
    /// tracks by name and how each is monitored, and `recording`, the span
    /// being written on each track, in the axis' samples.
    pub(super) fn recording_props(&self) -> Map<String, Value> {
        let named = |tracks: &[NodeId]| {
            let names: Vec<String> = tracks.iter().map(|t| t.0.to_string()).collect();
            names.join(" ")
        };
        let armed = named(&self.armed());
        let units = |secs: f64| (secs * self.rate).round();
        let monitors: Vec<Value> = self
            .multitrack()
            .tracks
            .iter()
            .filter(|t| !t.monitor.is_off())
            .flat_map(|t| [json!(t.id.0.to_string()), json!(t.monitor)])
            .collect();
        let recording: Vec<Value> = self
            .recording
            .iter()
            .flat_map(|r| {
                let end = r.to.map_or(-1.0, units);
                r.tracks
                    .iter()
                    .flat_map(move |t| [json!(t.0.to_string()), json!(units(r.from)), json!(end)])
            })
            .collect();
        let props = json!({"armed": armed, "monitors": monitors, "recording": recording});
        props.as_object().cloned().unwrap_or_default()
    }

    fn recording_corrections(&self) -> Vec<Correction> {
        let widget = self.widget.map(i64::from);
        widget
            .map(|widget| Correction {
                widget,
                props: Value::Object(self.recording_props()),
            })
            .into_iter()
            .collect()
    }

    /// The tracks a verb acts on: the one named, or those held.
    fn asked_tracks(&self, track: Option<u64>) -> Result<Vec<Track>, String> {
        let named = track.map_or_else(|| self.held_tracks(), |t| vec![NodeId(t)]);
        if named.is_empty() {
            return Err("no track is held".into());
        }
        let multitrack = self.multitrack();
        named
            .iter()
            .map(|id| multitrack.track(*id).cloned().ok_or("no such track".into()))
            .collect()
    }

    /// **One of recording's verbs**, from the window or a script. The
    /// headers' two switches name the track alone.
    pub(super) fn recording_verb(
        &mut self,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.has_document() {
            return (Some("no file is open".into()), Vec::new());
        }
        let args = verb_args(values).unwrap_or_else(|| Args {
            track: values
                .first()
                .map(crate::turn::text)
                .and_then(|t| t.parse().ok()),
            ..Args::default()
        });
        match self.recording_asked(tag, &args, out) {
            Ok(answered) => answered,
            Err(why) => (Some(why), Vec::new()),
        }
    }

    fn recording_asked(
        &mut self,
        tag: &str,
        args: &Args,
        out: &mut Outcome,
    ) -> Result<(Option<String>, Vec<Correction>), String> {
        match tag {
            RECORD => {
                out.transport = Some(TransportVerb::Record {
                    looping: self.looping,
                });
            }
            COUNT_IN => out.transport = Some(TransportVerb::CountIn { bars: args.bars }),
            PRE_ROLL => out.transport = Some(TransportVerb::PreRoll { bars: args.bars }),
            PUNCH => return self.punch(args, out),
            ARM => {
                let tracks = self.asked_tracks(args.track)?;
                let on = args
                    .on
                    .unwrap_or_else(|| !tracks.iter().all(|t| self.armed.contains(&t.id)));
                for track in &tracks {
                    if !on {
                        self.armed.remove(&track.id);
                    } else if let Some(why) = refuses(track) {
                        return Err(why.into());
                    } else {
                        self.armed.insert(track.id);
                    }
                }
                out.inputs = true;
                return Ok((None, self.recording_corrections()));
            }
            RECORD_SAFE => {
                let tracks = self.asked_tracks(args.track)?;
                let on = args
                    .on
                    .unwrap_or_else(|| !tracks.iter().all(|t| t.record_safe));
                return Ok(
                    self.each_track(&tracks, "make a track record safe", out, |t| {
                        t.record_safe = on;
                    }),
                );
            }
            MONITOR => {
                let tracks = self.asked_tracks(args.track)?;
                let to = args.monitor.unwrap_or_else(|| tracks[0].monitor.next());
                out.inputs = true;
                return Ok(
                    self.each_track(&tracks, "set how a track is monitored", out, |t| {
                        t.monitor = to;
                    }),
                );
            }
            _ => {}
        }
        Ok((None, Vec::new()))
    }

    /// `edit` on each of `tracks`, one entry of the history.
    fn each_track(
        &mut self,
        tracks: &[Track],
        label: &str,
        out: &mut Outcome,
        edit: impl Fn(&mut Track),
    ) -> (Option<String>, Vec<Correction>) {
        let mut every = self.multitrack().tracks.clone();
        for track in every
            .iter_mut()
            .filter(|t| tracks.iter().any(|a| a.id == t.id))
        {
            edit(track);
        }
        if every == self.multitrack().tracks {
            return (None, Vec::new());
        }
        let intent = MultitrackIntent::SetTracks { tracks: every };
        self.mixed(super::landing::to_payloads(&[intent]), label, out)
    }

    /// **The punch**: the span named or selected, or with neither the one
    /// there is taken away.
    fn punch(
        &mut self,
        args: &Args,
        out: &mut Outcome,
    ) -> Result<(Option<String>, Vec<Correction>), String> {
        let span = match (args.start, args.end) {
            (Some(start), Some(end)) if end > start && start >= 0.0 => Some((start, end)),
            (None, None) => self.range(),
            _ => return Err("a punch goes from a start to an end after it".into()),
        };
        let span = span.map(|(from, to)| Span::new(Second(from), Second(to)));
        let held = self.multitrack().punch;
        if span.is_none() && held.is_none() {
            return Err("select the time to punch in over".into());
        }
        // the switch pressed again over the same selection takes it away
        let span = span.filter(|s| args.start.is_some() || held != Some(*s));
        let label = if span.is_some() {
            "set the punch"
        } else {
            "take the punch away"
        };
        let intent = MultitrackIntent::SetRange {
            range: SpanKind::Punch,
            span,
        };
        Ok(self.mixed(super::landing::to_payloads(&[intent]), label, out))
    }
}
