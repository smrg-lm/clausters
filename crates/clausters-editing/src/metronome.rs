//! **The metronome every editor has**: clicks on the beats while its
//! transport rolls, and the bars counted before a recording.
//!
//! A click is a note of [`clausters_core::graphs::metronome`]'s def on an
//! event lane of the editor's own transport, so a locate, a loop and a stop
//! are the transport's and nothing is sent per pass. It is written straight to
//! the hardware: no strip, no meter and no render has it.
//!
//! **The count-in is a transport of its own.** The editor's transport stands,
//! located and cued where the pass starts, while another plays a lane of
//! clicks whose last entry is a message that rolls the first. The pass so
//! starts on the exact sample the count ends, and calling the count off is a
//! stop of the transport that counts.
//!
//! Each playback holds one ([`crate::playback::MultitrackPlayback`],
//! [`crate::notes_playback::NotesPlayback`]) and says where the beats are
//! ([`Counts`]); this makes the clicks.

use clausters_core::events::event::render::Arg;
use clausters_core::events::event_lane::{
    EventLaneData, EventLaneDestination, EventLaneMessage, EventLaneNote, Release,
};
use clausters_core::graphs::metronome as click;
use clausters_core::timing::counting::bars_in;
use clausters_core::timing::tempomap::TempoMap;
use clausters_core::wire::ids::{IdError, IdSpaces};
use clausters_document::events::EventSequence;
use clausters_document::events::counted as sequence_bars;
use clausters_document::multitrack::{Multitrack, counted::DEFAULT_METER};

use crate::apply::{Medium, Step};
use crate::instance::{Op, Place};
use crate::pass::{Held, Pass, following, locate, pass_ops, samples};

/// The group the clicks sound in, which names their lane.
const CLICKS: &str = "metronome";

/// The group the count's clicks sound in, which names its lane.
const COUNT: &str = "metronome/count";

/// The most bars a count-in or a pre-roll takes.
pub const MOST_BARS: u32 = 16;

/// The bars a count-in or a pre-roll has until it is told another number.
pub const BARS: u32 = 1;

/// How far past where it is asked to reach a lane of clicks goes, in seconds:
/// a pass that is open rolls on past the contents, and the clicks with it.
const AHEAD_SECS: f64 = 1_800.0;

/// How near the end of its clicks a pass gets before more are laid.
const NEAR_SECS: f64 = 300.0;

/// How long past its last beat the transport that counts runs, in samples:
/// what it rolls is rolled on that beat, and an end mark there would stop it
/// first.
const PAST: u64 = 64;

/// **Where the beats are**: the bars, what each one's beat is and the tempo.
#[derive(Clone, Debug, PartialEq)]
pub struct Counts {
    /// Runs of bars of one length, `beat length number` (`bars_in`).
    pub bars: Vec<[f64; 3]>,
    /// `(beat, step)`: from that beat on, a click every `step` beats.
    pub steps: Vec<(f64, f64)>,
    /// Which second each beat is.
    pub map: TempoMap,
}

/// The runs a flat list of `beat length number` triples says, those of
/// [`DEFAULT_METER`] where it says none.
fn runs(flat: &[f64]) -> Vec<[f64; 3]> {
    let runs = flat.as_chunks::<3>().0;
    if runs.is_empty() {
        let (beats, unit) = DEFAULT_METER;
        return vec![[0.0, f64::from(beats) * 4.0 / f64::from(unit), 1.0]];
    }
    runs.to_vec()
}

impl Counts {
    /// **A multitrack's beats**: its meter map's and its tempo map's, a
    /// click on each of the meter's beats.
    #[must_use]
    pub fn of_multitrack(multitrack: &Multitrack) -> Counts {
        let steps = multitrack
            .meter
            .iter()
            .map(|m| (m.at.0.max(0.0), 4.0 / f64::from(m.unit.max(1))));
        Counts {
            bars: runs(&crate::multitrack::bars(multitrack)),
            // before the first meter the bars are of 4/4
            steps: std::iter::once((f64::NEG_INFINITY, 1.0))
                .chain(steps)
                .collect(),
            map: crate::multitrack::tempo_map(multitrack),
        }
    }

    /// **A sequence's beats**, the bars its page or its roll shows.
    #[must_use]
    pub fn of_sequence(sequence: &EventSequence) -> Counts {
        let bars = runs(&sequence_bars::bars_read(sequence));
        // a beat of the sequence is a quarter, and a meter's its unit
        let steps = sequence
            .meters()
            .iter()
            .map(|m| (sequence.meter_beat(m), 4.0 / f64::from(m.unit.max(1))))
            .collect::<Vec<_>>();
        Counts {
            bars,
            steps: std::iter::once((f64::NEG_INFINITY, 1.0))
                .chain(steps)
                .collect(),
            map: crate::notes_playback::map(sequence),
        }
    }

    /// The beats a click is from the next, at `beat`.
    fn step(&self, beat: f64) -> f64 {
        self.steps
            .iter()
            .rfind(|(from, _)| *from <= beat + 1e-9)
            .map_or(1.0, |(_, step)| *step)
            .max(1.0 / 64.0)
    }

    /// The bars that start on `[from, to]`, and the one `from` is inside.
    fn bars(&self, from: f64, to: f64) -> Vec<(f64, f64, i64)> {
        bars_in(&self.bars, from, to)
    }

    /// **Every click before second `to`**: its beat, and whether a bar starts
    /// on it.
    fn clicks(&self, to: f64) -> Vec<(f64, bool)> {
        let end = self.map.beats_at(to);
        let bars = self.bars(0.0, end);
        let mut out = Vec::new();
        for (i, &(at, len, _)) in bars.iter().enumerate() {
            // a bar the next run cuts short ends where that run begins
            let until = bars.get(i + 1).map_or(at + len, |next| next.0).min(end);
            let step = self.step(at);
            let mut k = 0u32;
            loop {
                let beat = at + f64::from(k) * step;
                if beat >= until - 1e-9 {
                    break;
                }
                out.push((beat, k == 0));
                k += 1;
            }
        }
        out
    }

    /// **The second `bars` bars before second `at`** -- never before the
    /// first: where a pre-roll starts, as far into its bar as `at` is into
    /// the one it is in.
    #[must_use]
    pub fn before(&self, at: f64, bars: u32) -> f64 {
        let beat = self.map.beats_at(at);
        let starts = self.bars(0.0, beat + 1e-9);
        let Some(&(from, len, _)) = starts.last() else {
            return 0.0;
        };
        let into = ((beat - from) / len).clamp(0.0, 1.0);
        let back = starts.iter().rev().nth(bars as usize);
        back.map_or(0.0, |(start, len, _)| {
            self.map.secs_at(start + into * len).max(0.0)
        })
    }

    /// **`bars` bars as they are counted before second `at`**, at the tempo
    /// and in the meter of that place: the second each click is after the
    /// count's start, whether a bar starts on it, and how long it all lasts.
    fn counted(&self, at: f64, bars: u32) -> (Vec<(f64, bool)>, f64) {
        let beat = self.map.beats_at(at);
        let length = self
            .bars(beat, beat)
            .first()
            .map_or(4.0, |(_, len, _)| *len);
        let step = self.step(beat);
        let secs = 1.0 / self.map.tempo_at(beat).max(1e-6);
        let per_bar = (length / step - 1e-9).ceil().max(1.0) as u32;
        let mut out = Vec::new();
        for bar in 0..bars {
            for k in 0..per_bar {
                let beats = f64::from(bar) * length + f64::from(k) * step;
                out.push((beats * secs, k == 0));
            }
        }
        (out, f64::from(bars) * length * secs)
    }
}

/// A click as its lane's note `id`, at `sample`.
fn note(id: usize, sample: u64, bar: bool, rate: f64, outputs: usize) -> EventLaneNote {
    let (freq, amp) = if bar {
        (click::BAR_HERTZ, click::AMP.1)
    } else {
        (click::HERTZ, click::AMP.0)
    };
    EventLaneNote {
        id: id as u32,
        start: sample,
        end: sample + (click::SECS * rate) as u64,
        destination: EventLaneDestination::Def(click::click_name(outputs)),
        controls: vec![("freq".into(), freq), ("amp".into(), amp)],
        release: Release::Free,
        joins: None,
    }
}

/// What a lane of clicks was made from.
#[derive(Clone, Debug, PartialEq)]
struct Laid {
    counts: Counts,
    rate: f64,
    reach: f64,
}

/// **An editor's metronome**: its switch, the bars counted and played before
/// a recording, and what it has made.
#[derive(Clone, Debug)]
pub struct Metronome {
    on: bool,
    /// The bars counted before a recording, while that is on.
    count_in: Switch,
    /// The bars played before a recording, while that is on.
    pre_roll: Switch,
    outputs: usize,
    /// The click's def went out.
    sent: bool,
    /// The clicks' lane, by its group's node.
    lane: Option<i32>,
    laid: Option<Laid>,
    /// The transport that counts, and its lane.
    count: Held,
    count_lane: Option<i32>,
}

/// A number of bars that is on or off, and keeps its number while off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Switch {
    on: bool,
    bars: u32,
}

impl Switch {
    /// Told `bars`, on over that many (none, off); told nothing, turned.
    fn turn(&mut self, bars: Option<u32>) {
        match bars {
            Some(0) => self.on = false,
            Some(n) => {
                *self = Switch {
                    on: true,
                    bars: n.min(MOST_BARS),
                }
            }
            None => self.on = !self.on,
        }
    }

    fn get(self) -> u32 {
        if self.on { self.bars } else { 0 }
    }
}

impl Default for Metronome {
    fn default() -> Self {
        let off = Switch {
            on: false,
            bars: BARS,
        };
        Metronome {
            on: false,
            count_in: off,
            pre_roll: off,
            outputs: 2,
            sent: false,
            lane: None,
            laid: None,
            count: Held::taken(),
            count_lane: None,
        }
    }
}

impl Metronome {
    /// Whether the beats sound while the transport rolls.
    #[must_use]
    pub fn on(&self) -> bool {
        self.on
    }

    /// The switch turned. What it sounds follows on [`Self::lay`].
    pub fn turn(&mut self) {
        self.on = !self.on;
    }

    /// How many bars are counted before a recording: none while it is off.
    #[must_use]
    pub fn count_in(&self) -> u32 {
        self.count_in.get()
    }

    /// The count-in turned, or put on over `bars` (none: off).
    pub fn set_count_in(&mut self, bars: Option<u32>) {
        self.count_in.turn(bars);
    }

    /// How many bars are played before a recording: none while it is off.
    #[must_use]
    pub fn pre_roll(&self) -> u32 {
        self.pre_roll.get()
    }

    /// The pre-roll turned, or put on over `bars` (none: off).
    pub fn set_pre_roll(&mut self, bars: Option<u32>) {
        self.pre_roll.turn(bars);
    }

    /// How many outputs the device has, as last told.
    #[must_use]
    pub fn outputs(&self) -> usize {
        self.outputs
    }

    /// How many outputs the device has.
    pub fn set_outputs(&mut self, outputs: usize) {
        self.outputs = outputs.max(1);
    }

    /// The transport that counts, once there has been a count.
    #[must_use]
    pub fn count_transport(&self) -> Option<i32> {
        self.count.get()
    }

    /// The click's def, the first time.
    fn def(&mut self) -> Vec<Op> {
        if std::mem::replace(&mut self.sent, true) {
            return Vec::new();
        }
        vec![
            Op::Def {
                family: "synth".into(),
                spec: click::click_def(self.outputs),
            },
            Op::Barrier,
        ]
    }

    /// **Whether a pass at second `at` is near the end of the clicks laid**,
    /// so more are due.
    #[must_use]
    pub fn runs_short(&self, at: f64) -> bool {
        self.on
            && self
                .laid
                .as_ref()
                .is_none_or(|laid| at + NEAR_SECS > laid.reach)
    }

    /// **Lays the clicks**, on `transport`, for contents that last to second
    /// `reach`: the lane made the first time, its data sent when the beats
    /// moved or a pass got near the end of what is laid, and the lane freed
    /// when the switch is off. Its group is made before node `before`, the
    /// playback's own group at the top of the tree: beside it, so what the
    /// playback frees and makes again leaves the clicks as they are.
    #[allow(clippy::too_many_arguments)]
    pub fn lay<M: Medium>(
        &mut self,
        medium: &mut M,
        ids: &mut IdSpaces,
        transport: i32,
        before: &str,
        counts: impl FnOnce() -> Counts,
        reach: f64,
        rate: f64,
    ) -> Result<Vec<Step>, IdError> {
        if !self.on {
            return self.lift(medium, ids);
        }
        let counts = counts();
        let near = |laid: &Laid| reach + NEAR_SECS <= laid.reach;
        if let Some(laid) = &self.laid
            && laid.counts == counts
            && laid.rate == rate
            && near(laid)
        {
            return Ok(Vec::new());
        }
        let mut steps = Vec::new();
        if self.lane.is_none() {
            let mut ops = self.def();
            ops.push(Op::Group {
                handle: CLICKS.into(),
                place: Place::Before(before.into()),
            });
            ops.push(Op::Compensate {
                handle: CLICKS.into(),
            });
            steps.extend(medium.apply(ops, ids)?);
            let Some(lane) = medium.node(CLICKS) else {
                return Ok(steps);
            };
            steps.extend(medium.apply_plain(vec![Op::Lane {
                transport,
                lane,
                target: lane,
            }]));
            self.lane = Some(lane);
        }
        let laid = Laid {
            counts,
            rate,
            reach: reach + AHEAD_SECS,
        };
        if let Some(lane) = self.lane {
            let notes = laid.counts.clicks(laid.reach).into_iter();
            let data = EventLaneData {
                notes: notes
                    .enumerate()
                    .map(|(i, (beat, bar))| {
                        let secs = laid.counts.map.secs_at(beat).max(0.0);
                        note(i, (secs * rate).round() as u64, bar, rate, self.outputs)
                    })
                    .collect(),
                ..EventLaneData::default()
            };
            steps.extend(medium.apply_plain(vec![Op::LaneSet {
                lane,
                data: data.to_text(),
            }]));
            self.laid = Some(laid);
        }
        Ok(steps)
    }

    /// The clicks' lane and its group freed.
    fn lift<M: Medium>(
        &mut self,
        medium: &mut M,
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        self.laid = None;
        let Some(lane) = self.lane.take() else {
            return Ok(Vec::new());
        };
        medium.apply(vec![Op::LaneFree { lane }, freed(CLICKS)], ids)
    }

    /// **Counts `bars` bars and then rolls `transport`**, which stands where
    /// its pass starts, at second `at` of `counts`: what goes where the roll
    /// itself would.
    #[allow(clippy::too_many_arguments)]
    pub fn count<M: Medium>(
        &mut self,
        medium: &mut M,
        ids: &mut IdSpaces,
        transport: i32,
        counts: &Counts,
        at: f64,
        bars: u32,
        rate: f64,
    ) -> Result<Vec<Step>, IdError> {
        let count = self.count.alloc(ids)?;
        let mut steps = Vec::new();
        if self.count_lane.is_none() {
            let mut ops = self.def();
            ops.extend(following(COUNT, count));
            steps.extend(medium.apply(ops, ids)?);
            let Some(lane) = medium.node(COUNT) else {
                return Ok(steps);
            };
            steps.extend(medium.apply_plain(vec![Op::Lane {
                transport: count,
                lane,
                target: lane,
            }]));
            self.count_lane = Some(lane);
        }
        let Some(lane) = self.count_lane else {
            return Ok(steps);
        };
        let (clicks, lasts) = counts.counted(at, bars);
        let end = (lasts * rate).round() as u64;
        let data = EventLaneData {
            notes: clicks
                .into_iter()
                .enumerate()
                .map(|(i, (secs, bar))| {
                    note(i, (secs * rate).round() as u64, bar, rate, self.outputs)
                })
                .collect(),
            messages: vec![EventLaneMessage {
                position: end,
                addr: "/transport_play".into(),
                args: vec![Arg::Int(transport)],
            }],
            ..EventLaneData::default()
        };
        let mut ops = pass_ops(
            count,
            &Pass::Until {
                end: Some(end + PAST),
                back: 0,
            },
            &samples,
        );
        ops.push(Op::LaneSet {
            lane,
            data: data.to_text(),
        });
        ops.extend(locate(Some(count), 0, &samples));
        ops.push(Op::TransportRun {
            transport: count,
            rolling: true,
        });
        steps.extend(medium.apply_plain(ops));
        Ok(steps)
    }

    /// **A count in progress called off**: what it would have rolled stays
    /// where it stands.
    pub fn call_off(&self) -> Vec<Op> {
        self.count
            .get()
            .filter(|_| self.count_lane.is_some())
            .map(|transport| Op::TransportRun {
                transport,
                rolling: false,
            })
            .into_iter()
            .collect()
    }

    /// **Frees what it made**, its switches as they were, and gives back the
    /// transport that counts.
    pub fn clear<M: Medium>(
        &mut self,
        medium: &mut M,
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        let mut steps = self.lift(medium, ids)?;
        if let Some(lane) = self.count_lane.take() {
            let mut ops = self.count.get().map_or_else(Vec::new, |transport| {
                vec![Op::TransportRun {
                    transport,
                    rolling: false,
                }]
            });
            ops.extend([Op::LaneFree { lane }, freed(COUNT)]);
            steps.extend(medium.apply(ops, ids)?);
        }
        self.count.give_back(ids)?;
        Ok(steps)
    }
}

/// Node `handle` freed.
fn freed(handle: &str) -> Op {
    Op::Free {
        handle: handle.into(),
        forget: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3/4 from the start and 6/8 from the third bar, at two beats a second.
    fn counts() -> Counts {
        Counts {
            bars: vec![[0.0, 3.0, 1.0], [6.0, 3.0, 3.0]],
            steps: vec![(0.0, 1.0), (6.0, 0.5)],
            map: TempoMap::new(2.0),
        }
    }

    /// **A click on every beat of the meter in force**, a bar's first one
    /// told apart.
    #[test]
    fn the_clicks_are_the_meters_beats() {
        let clicks = counts().clicks(4.5);
        let beats: Vec<f64> = clicks.iter().map(|(beat, _)| *beat).collect();
        assert_eq!(
            beats,
            [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 6.5, 7.0, 7.5, 8.0, 8.5]
        );
        let bars: Vec<f64> = clicks.iter().filter(|c| c.1).map(|c| c.0).collect();
        assert_eq!(bars, [0.0, 3.0, 6.0]);
    }

    /// **A meter that comes inside a bar cuts it short**, and its clicks with
    /// it.
    #[test]
    fn a_bar_cut_short_clicks_until_the_next() {
        let cut = Counts {
            bars: vec![[0.0, 4.0, 1.0], [6.0, 2.0, 3.0]],
            steps: vec![(0.0, 1.0)],
            map: TempoMap::new(1.0),
        };
        let bars: Vec<f64> = cut
            .clicks(8.0)
            .iter()
            .filter(|c| c.1)
            .map(|c| c.0)
            .collect();
        assert_eq!(bars, [0.0, 4.0, 6.0]);
        assert_eq!(cut.clicks(8.0).len(), 8);
    }

    /// **A count is at the tempo and in the meter of where the pass
    /// starts**.
    #[test]
    fn a_count_is_of_the_place_the_pass_starts() {
        let (clicks, lasts) = counts().counted(0.0, 2);
        assert_eq!(clicks.len(), 6);
        assert_eq!(clicks[1], (0.5, false));
        assert_eq!(clicks[3], (1.5, true));
        assert_eq!(lasts, 3.0);
        assert_eq!(counts().counted(3.0, 1).0.len(), 6);
    }

    /// **A pre-roll starts on a bar**, and never before the first frame.
    #[test]
    fn a_pre_roll_starts_on_a_bar() {
        let counts = counts();
        assert_eq!(counts.before(3.0, 1), 1.5, "a bar before a bar line");
        let close = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} is not {b}");
        close(counts.before(3.2, 1), 1.7);
        close(counts.before(3.2, 2), 0.2);
        assert_eq!(counts.before(0.5, 4), 0.0);
        assert_eq!(counts.before(0.0, 1), 0.0);
    }

    /// **The number is kept while it is off.**
    #[test]
    fn a_switch_keeps_its_bars() {
        let mut metronome = Metronome::default();
        assert_eq!(metronome.count_in(), 0);
        metronome.set_count_in(Some(2));
        metronome.set_count_in(None);
        assert_eq!(metronome.count_in(), 0);
        metronome.set_count_in(None);
        assert_eq!(metronome.count_in(), 2);
        metronome.set_count_in(Some(0));
        assert_eq!(metronome.count_in(), 0);
        metronome.set_pre_roll(Some(999));
        assert_eq!(metronome.pre_roll(), MOST_BARS);
    }
}
