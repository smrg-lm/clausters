//! **How a sequence is counted**: its meters, by the measure each starts, and
//! where the bars they make fall in its beats; with the change of either its
//! tempo map or its meters that is asked at one place.
//!
//! The meters are the page's grid (`notation.grid.meters`), which a reading
//! into a page writes its measures from, so a roll's bars and the page's are
//! one list. What a tempo changed at a beat makes of the map is the
//! multitrack's rule ([`crate::multitrack::counted`]).

use clausters_core::events::event::notation::{fifths_of, key_of};
use clausters_core::events::event::render;
use clausters_core::timing::tempomap::{Breakpoint, Curve, Shape, TempoMap};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{EventSequence, Format};
use crate::multitrack::Tempo;
use crate::multitrack::counted::{self, Asked, DEFAULT_METER, meter_checked};
use crate::timebase::Beat;

/// **A meter, from the measure it starts on**, counted from zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meter {
    /// The measure.
    #[serde(default)]
    pub measure: usize,
    /// Beats to a bar.
    pub count: u32,
    /// The note value that gets the beat, `4` for a quarter.
    pub unit: u32,
}

/// Why a page's meters are not a roll's to write.
const PAGE_METERS: &str =
    "a page's meters are written on the page: its notes are spelled in its bars";

/// Two places nearer than this are one.
const SAME: f64 = 1e-6;

/// The finest note value a bar of another length is counted in.
const FINEST: u32 = 64;

/// **Where a sequence's bars fall**, in its beats: flat `beat length number`
/// triples, each a run of bars `length` beats long from `beat` until the next
/// run, the last one going on -- the first of them numbered `number`, as a
/// page numbers it (an anacrusis is bar 0, the first whole bar 1).
///
/// The bars are the page's: the meters by measure and the bars of another
/// length of the sequence's `notation.grid`, or the meter its reading names
/// (`notation.reading.meter`), counted in the reading's beat unit. A sequence
/// that states neither has none, and the roll's ruler counts bars of its own.
pub fn bars(sequence: &EventSequence) -> Vec<f64> {
    let section = sequence.notation.as_ref();
    let reading = super::reading::Transcription::of(sequence);
    let beats = reading.beat_unit.max(1) as f64;
    // (measure, count, unit) of each meter, and (measure, length in whole
    // notes) of each bar of another length
    let ratio = |value: &Value| -> Option<f64> {
        let pair = value.as_array()?;
        let (n, d) = (pair.first()?.as_f64()?, pair.get(1)?.as_f64()?);
        (d != 0.0).then_some(n / d)
    };
    let grid = section.and_then(|n| n.get("grid"));
    let mut meters: Vec<(usize, f64)> = grid
        .and_then(|g| g.get("meters"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let count = m.get("count")?.as_f64()?;
            let unit = m.get("unit")?.as_f64()?;
            let measure = m.get("measure").and_then(Value::as_u64).unwrap_or(0) as usize;
            (count > 0.0 && unit > 0.0).then_some((measure, count / unit))
        })
        .collect();
    if meters.is_empty() {
        let stated = reading.meter.as_deref().and_then(|meter| {
            let (n, d) = meter.split_once('/')?;
            let (n, d): (f64, f64) = (n.trim().parse().ok()?, d.trim().parse().ok()?);
            (n > 0.0 && d > 0.0).then_some(n / d)
        });
        match stated {
            Some(bar) => meters.push((0, bar)),
            None => return Vec::new(),
        }
    }
    meters.sort_by_key(|(measure, _)| *measure);
    let irregular: Vec<(usize, f64)> = grid
        .and_then(|g| g.get("irregular"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|pair| {
            let pair = pair.as_array()?;
            let len = ratio(pair.get(1)?)?;
            let measure = pair.first()?.as_u64()? as usize;
            (len > 0.0).then_some((measure, len))
        })
        .collect();
    let meter_at = |measure: usize| {
        meters
            .iter()
            .rev()
            .find(|(m, _)| *m <= measure)
            .map_or(meters[0].1, |(_, bar)| *bar)
    };
    let length = |measure: usize| {
        irregular
            .iter()
            .find(|(m, _)| *m == measure)
            .map_or_else(|| meter_at(measure), |(_, len)| *len)
    };
    // a bar 0 shorter than its meter is an anacrusis, and the first whole bar
    // is bar 1
    let pickup = irregular
        .iter()
        .any(|(m, len)| *m == 0 && *len < meter_at(0));
    let mut changes: Vec<usize> = std::iter::once(0)
        .chain(meters.iter().map(|(m, _)| *m))
        .chain(irregular.iter().flat_map(|(m, _)| [*m, m + 1]))
        .collect();
    changes.sort_unstable();
    changes.dedup();
    let mut out = Vec::new();
    let mut at = 0.0;
    let mut measure = 0;
    for (k, change) in changes.iter().enumerate() {
        // the beats from where the last run started to this one
        while measure < *change {
            at += length(measure) * beats;
            measure += 1;
        }
        let number = if pickup { measure } else { measure + 1 };
        let bar = length(measure) * beats;
        // a run that changes nothing of the one before it is that run
        let same = out.len() >= 3 && out[out.len() - 2] == bar;
        if !same || k == 0 {
            out.extend([at, bar, number as f64]);
        }
    }
    out
}

/// The bars of `sequence`, as [`bars`] says them, those of a 4/4 where it
/// states none.
#[must_use]
pub fn bars_read(sequence: &EventSequence) -> Vec<f64> {
    let stated = bars(sequence);
    if !stated.is_empty() {
        return stated;
    }
    let beats = super::reading::Transcription::of(sequence).beat_unit.max(1) as f64;
    let (count, unit) = DEFAULT_METER;
    vec![0.0, f64::from(count) / f64::from(unit) * beats, 1.0]
}

/// The measure `beat` is in, counted from zero.
fn measure_at(sequence: &EventSequence, beat: f64) -> usize {
    let bars = bars_read(sequence);
    let first = bars[2];
    let run = bars
        .as_chunks::<3>()
        .0
        .iter()
        .rfind(|run| run[0] <= beat + SAME)
        .unwrap_or(&[0.0, 4.0, 1.0]);
    let into = ((beat - run[0]) / run[1] + SAME).floor().max(0.0);
    (run[2] - first + into) as usize
}

/// Where measure `measure` starts, in beats.
fn beat_of(sequence: &EventSequence, measure: usize) -> f64 {
    let bars = bars_read(sequence);
    let number = bars[2] + measure as f64;
    let run = bars
        .as_chunks::<3>()
        .0
        .iter()
        .rfind(|run| run[2] <= number)
        .unwrap_or(&[0.0, 4.0, 1.0]);
    run[0] + (number - run[2]) * run[1]
}

impl EventSequence {
    /// **The meters it states**, in order: its grid's, or the one its reading
    /// names. None where it states neither.
    #[must_use]
    pub fn meters(&self) -> Vec<Meter> {
        let stated = self
            .notation
            .as_ref()
            .and_then(|n| n.get("grid"))
            .and_then(|g| g.get("meters"))
            .and_then(|m| serde_json::from_value::<Vec<Meter>>(m.clone()).ok())
            .unwrap_or_default();
        if !stated.is_empty() {
            return stated;
        }
        let reading = super::reading::Transcription::of(self);
        let named = reading.meter.as_deref().and_then(|m| {
            let (count, unit) = m.split_once('/')?;
            Some(Meter {
                measure: 0,
                count: count.trim().parse().ok()?,
                unit: unit.trim().parse().ok()?,
            })
        });
        named.into_iter().collect()
    }

    /// **The key in force at `beat`**, a tonic name, as its page has it: the
    /// last change before it, or the one it opens in -- which its reading
    /// names, or its page. `None` where neither says one.
    #[must_use]
    pub fn key_at(&self, beat: f64) -> Option<String> {
        let reading = super::reading::Transcription::of(self);
        let section = self.notation.as_ref();
        // a meter its reading names is a page of that meter throughout
        let grid = section.filter(|_| reading.meter.is_none());
        let changes: Vec<(usize, String)> = grid
            .and_then(|section| section.get("grid")?.get("keys"))
            .and_then(|keys| serde_json::from_value(keys.clone()).ok())
            .unwrap_or_default();
        let changed = (!changes.is_empty())
            .then(|| measure_at(self, beat))
            .and_then(|measure| {
                let before = changes.into_iter().filter(|(from, _)| *from <= measure);
                before.max_by_key(|(from, _)| *from)
            });
        let own = || section?.get("key")?.as_str().map(str::to_owned);
        changed.map(|(_, key)| key).or(reading.key).or_else(own)
    }

    /// The key signature in force at `beat`, in fifths; none is C's.
    #[must_use]
    pub fn fifths_at(&self, beat: f64) -> i32 {
        let key = self.key_at(beat);
        key.as_deref().map_or(0, fifths_of)
    }

    /// **`key` written into the keys of a note at `beat`** as
    /// [`render::set_key`] writes it, a written pitch it moves spelled in the
    /// key signature in force there.
    pub fn set_key_at(&self, keys: &mut Map<String, Value>, beat: f64, key: &str, value: Value) {
        if keys.contains_key("pitches") {
            render::set_key_in(keys, key, value, self.fifths_at(beat));
        } else {
            render::set_key(keys, key, value);
        }
    }

    /// Where the bar meter `meter` starts, in beats.
    #[must_use]
    pub fn meter_beat(&self, meter: &Meter) -> f64 {
        beat_of(self, meter.measure)
    }

    /// **Its meters as a file says them**, at `ppq` ticks per beat: each a
    /// tick, the count and the unit, where its bars change. A bar of another
    /// length than its meter's, an anacrusis, is a meter of its own.
    #[must_use]
    pub fn midi_meters(&self, ppq: u16) -> Vec<(u32, u32, u32)> {
        let bars = bars(self);
        let runs = bars.as_chunks::<3>().0;
        let (Some(first), meters) = (runs.first(), self.meters()) else {
            return Vec::new();
        };
        let whole = super::reading::Transcription::of(self).beat_unit.max(1) as f64;
        let mut starts: Vec<f64> = (runs.iter().map(|run| run[0]))
            .chain(meters.iter().map(|m| self.meter_beat(m)))
            .collect();
        starts.sort_by(f64::total_cmp);
        starts.dedup_by(|a, b| (*a - *b).abs() < SAME);
        let mut out: Vec<(u32, u32, u32)> = Vec::new();
        for at in starts {
            let run = runs.iter().rfind(|run| run[0] <= at + SAME);
            let run = run.unwrap_or(first);
            let measure = (run[2] - first[2] + ((at - run[0]) / run[1]).round()) as usize;
            let Some(meter) = meters.iter().rfind(|m| m.measure <= measure) else {
                continue;
            };
            // the bar's own length, in the coarsest unit that counts it
            let said = std::iter::successors(Some(meter.unit), |unit| Some(unit * 2))
                .take_while(|unit| *unit <= FINEST.max(meter.unit))
                .find_map(|unit| {
                    let count = run[1] / whole * f64::from(unit);
                    let exact = count >= 1.0 - SAME && (count - count.round()).abs() < SAME;
                    exact.then(|| (count.round() as u32, unit))
                });
            let (count, unit) = said.unwrap_or((meter.count, meter.unit));
            if out.last().is_none_or(|(_, c, u)| (*c, *u) != (count, unit)) {
                let tick = (at * f64::from(ppq.max(1))).round().max(0.0) as u32;
                out.push((tick, count, unit));
            }
        }
        out
    }

    /// **The meters a file states**, at `ppq` ticks per beat, as its own: each
    /// from the bar it starts. One that comes inside a bar cuts it short, and
    /// one a sequence cannot be counted by is left out.
    pub fn read_midi_meters(&mut self, ppq: u16, marks: &[(u32, u32, u32)]) {
        let whole = super::reading::Transcription::of(self).beat_unit.max(1) as u64;
        let whole = whole * u64::from(ppq.max(1));
        let mut said: Vec<_> = (marks.iter())
            .filter(|(_, count, unit)| meter_checked(*count, *unit).is_ok())
            .copied()
            .collect();
        said.sort_by_key(|(tick, ..)| *tick);
        if said.is_empty() {
            return;
        }
        let mut meters: Vec<Meter> = Vec::new();
        let mut short: Vec<Value> = Vec::new();
        let (mut measure, mut from) = (0, 0u64);
        let (mut count, mut unit) = DEFAULT_METER;
        for (tick, next, of) in said {
            let bar = (whole * u64::from(count) / u64::from(unit)).max(1);
            let past = u64::from(tick) - from;
            measure += (past / bar) as usize;
            let rest = past % bar;
            if rest > 0 {
                short.push(json!([measure, [rest, whole]]));
                measure += 1;
            }
            (count, unit, from) = (next, of, u64::from(tick));
            meters.retain(|m| m.measure != measure);
            if (meters.last()).is_none_or(|m| (m.count, m.unit) != (count, unit)) {
                meters.push(Meter {
                    measure,
                    count,
                    unit,
                });
            }
        }
        self.count_by(meters, short);
    }

    /// **Its key signature as a file says it**: its count of sharps, flats
    /// negative, where the sequence states one.
    #[must_use]
    pub fn midi_key(&self) -> Option<i32> {
        self.key_said().map(fifths_of)
    }

    /// **The key signature a file states**, as its own. One of more signs than
    /// there are is left out.
    pub fn read_midi_key(&mut self, fifths: Option<i32>) {
        if let Some(fifths) = fifths.filter(|n| n.abs() <= 7) {
            self.state_key(key_of(fifths));
        }
    }

    /// The key the sequence is written in, by its tonic, where it states one.
    #[must_use]
    pub fn key_said(&self) -> Option<&str> {
        let section = self.notation.as_ref()?;
        ["/reading/key", "/key"]
            .iter()
            .find_map(|path| section.pointer(path)?.as_str())
    }

    /// Writes the key into the `notation` section.
    pub(super) fn state_key(&mut self, key: &str) {
        let section = self.notation.get_or_insert_with(|| json!({}));
        if let Some(section) = section.as_object_mut() {
            section.insert("key".into(), json!(key));
        }
    }

    /// Puts `meters` and the bars of another length in place of what its grid
    /// said.
    pub(super) fn count_by(&mut self, meters: Vec<Meter>, irregular: Vec<Value>) {
        let page = std::mem::replace(&mut self.page, false);
        // checked by whoever read them, and no page's
        let _ = self.set_meters(meters);
        self.page = page;
        if let Some(Value::Object(section)) = &mut self.notation
            && let Some(Value::Object(grid)) = section.get_mut("grid")
        {
            grid.remove("irregular");
            if !irregular.is_empty() {
                grid.insert("irregular".into(), Value::Array(irregular));
            }
        }
    }

    /// Writes `meters` into the `notation` section's grid, the first of them
    /// at the first measure, and takes out the one its reading named, which
    /// a page would read in their place.
    pub(super) fn set_meters(&mut self, mut meters: Vec<Meter>) -> Result<(), String> {
        if self.format() == Format::Notation {
            return Err(PAGE_METERS.into());
        }
        for meter in &meters {
            meter_checked(meter.count, meter.unit)?;
        }
        meters.sort_by_key(|m| m.measure);
        meters.dedup_by_key(|m| m.measure);
        if meters.first().is_some_and(|m| m.measure > 0) {
            let (count, unit) = DEFAULT_METER;
            let first = Meter {
                measure: 0,
                count,
                unit,
            };
            meters.insert(0, first);
        }
        let mut section = match self.notation.take() {
            Some(Value::Object(map)) => map,
            Some(other) => {
                self.notation = Some(other);
                return Err("the sequence's notation section is not an object".into());
            }
            None => Map::new(),
        };
        if let Some(Value::Object(reading)) = section.get_mut("reading") {
            reading.remove("meter");
            if reading.is_empty() {
                section.remove("reading");
            }
        }
        let mut grid = match section.remove("grid") {
            Some(Value::Object(grid)) => grid,
            _ => Map::new(),
        };
        grid.remove("meters");
        if !(grid.is_empty() && meters.is_empty()) {
            grid.insert("meters".into(), json!(meters));
            section.insert("grid".into(), Value::Object(grid));
        }
        self.notation = (!section.is_empty()).then_some(Value::Object(section));
        Ok(())
    }

    /// **The tempo changes its map says**, as a list a person edits: a
    /// segment that bends to the next one ramps, whatever its shape.
    #[must_use]
    pub fn tempo_changes(&self) -> Vec<Tempo> {
        let points = self.tempo_map.as_ref().map(TempoMap::breakpoints);
        points
            .unwrap_or_default()
            .into_iter()
            .map(|p| Tempo {
                ramp: !p.curve.is_step(),
                ..Tempo::at(Beat(p.beats), p.tempo)
            })
            .collect()
    }

    /// The map `changes` say, `None` for none. A ramp that was there keeps
    /// the shape it had.
    fn map_changed(&self, changes: &[Tempo]) -> Result<Option<TempoMap>, String> {
        if changes.is_empty() {
            return Ok(None);
        }
        let was = self.tempo_map.as_ref().map(TempoMap::breakpoints);
        let was = was.unwrap_or_default();
        let shape_at = |beat: f64| {
            was.iter()
                .find(|p| (p.beats - beat).abs() < SAME)
                .and_then(|p| match p.curve {
                    Curve::Shaped { shape, .. } => Some(shape),
                    Curve::Step => None,
                })
                .unwrap_or(Shape::Linear)
        };
        let points: Vec<Breakpoint> = counted::map_of(changes)
            .breakpoints()
            .into_iter()
            .map(|mut point| {
                if let Curve::Shaped { shape, .. } = &mut point.curve {
                    *shape = shape_at(point.beats);
                }
                point
            })
            .collect();
        TempoMap::from_breakpoints(&points)
            .map(Some)
            .map_err(|e| e.to_string())
    }

    /// **The tempo map with the change `asked` for at `beat`**
    /// ([`counted::with_tempo`]).
    ///
    /// # Errors
    /// What [`counted::with_tempo`] refuses.
    pub fn with_tempo(&self, beat: f64, asked: &Asked) -> Result<Option<TempoMap>, String> {
        self.map_changed(&counted::with_tempo(&self.tempo_changes(), beat, asked)?)
    }

    /// The tempo map without the change in force at `beat`.
    ///
    /// # Errors
    /// Where none is in force there.
    pub fn without_tempo(&self, beat: f64) -> Result<Option<TempoMap>, String> {
        self.map_changed(&counted::without_tempo(&self.tempo_changes(), beat)?)
    }

    /// The place among `meters` of the one in force at `beat`.
    fn meter_in_force(&self, meters: &[Meter], beat: f64) -> Option<usize> {
        let measure = measure_at(self, beat);
        meters.iter().rposition(|m| m.measure <= measure)
    }

    /// **The meters with the one `asked` for from the bar that holds `beat`
    /// on**, as [`counted::with_meter`] writes one on a multitrack's.
    ///
    /// # Errors
    /// A bar that is none, or a move with no change to move.
    pub fn with_meter(&self, beat: f64, asked: &Asked) -> Result<Vec<Meter>, String> {
        let mut meters = self.meters();
        let held = self.meter_in_force(&meters, beat);
        let (count, unit) = held.map_or(DEFAULT_METER, |i| (meters[i].count, meters[i].unit));
        let (count, unit) =
            meter_checked(asked.beats.unwrap_or(count), asked.unit.unwrap_or(unit))?;
        let measure = match asked.to {
            None => measure_at(self, beat),
            Some(to) => {
                let i = held.ok_or("there is no meter change to move")?;
                if meters[i].measure == 0 {
                    return Err("the first meter is where the timeline starts".into());
                }
                meters.remove(i);
                measure_at(self, to)
            }
        };
        meters.retain(|m| m.measure != measure);
        meters.push(Meter {
            measure,
            count,
            unit,
        });
        meters.sort_by_key(|m| m.measure);
        Ok(meters)
    }

    /// The meters without the one in force at `beat`.
    ///
    /// # Errors
    /// Where none is in force there.
    pub fn without_meter(&self, beat: f64) -> Result<Vec<Meter>, String> {
        let mut meters = self.meters();
        let i = self
            .meter_in_force(&meters, beat)
            .ok_or("there is no meter change here")?;
        meters.remove(i);
        Ok(meters)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::EventsIntent;

    fn asked(beats: u32, unit: u32) -> Asked {
        Asked {
            beats: Some(beats),
            unit: Some(unit),
            ..Asked::default()
        }
    }

    fn metered(seq: &mut EventSequence, meters: Vec<Meter>) {
        let change = seq.edit(EventsIntent::SetMeters { meters }).unwrap();
        assert!(change.applied);
    }

    /// **The meters are the page's grid**: written by measure, read by the
    /// bars a ruler draws, and in the place of the one its reading named.
    #[test]
    fn a_meter_is_written_by_its_measure() {
        let mut seq = EventSequence {
            notation: Some(json!({"reading": {"meter": "3/4", "division": 8}})),
            ..EventSequence::default()
        };
        assert_eq!(seq.meters().len(), 1);
        // beat 7 is in the third bar of 3/4
        let meters = seq.with_meter(7.0, &asked(4, 4)).unwrap();
        metered(&mut seq, meters);
        assert_eq!(bars(&seq), [0.0, 3.0, 1.0, 6.0, 4.0, 3.0]);
        assert_eq!(
            seq.notation.as_ref().unwrap()["reading"],
            json!({"division": 8})
        );
        // the first bars in 5/4: the change stays on the third
        let meters = seq.with_meter(0.0, &asked(5, 4)).unwrap();
        metered(&mut seq, meters);
        assert_eq!(bars(&seq), [0.0, 5.0, 1.0, 10.0, 4.0, 3.0]);
        let moved = Asked {
            to: Some(18.5),
            ..Asked::default()
        };
        let meters = seq.with_meter(12.0, &moved).unwrap();
        assert_eq!(meters[1].measure, 4);
        assert!(seq.with_meter(2.0, &moved).is_err(), "the first stays");
        let meters = seq.without_meter(12.0).unwrap();
        assert_eq!(meters.len(), 1);
        seq.page = true;
        assert!(seq.edit(EventsIntent::SetMeters { meters }).is_err());
    }

    /// A sequence with no meter is counted in 4/4, and one with none left
    /// holds no grid.
    #[test]
    fn a_sequence_with_no_meter_is_counted_in_four() {
        let mut seq = EventSequence::default();
        let meters = seq.with_meter(9.0, &asked(3, 4)).unwrap();
        metered(&mut seq, meters);
        assert_eq!(bars(&seq), [0.0, 4.0, 1.0, 8.0, 3.0, 3.0]);
        metered(&mut seq, Vec::new());
        assert_eq!(seq.notation, None);
    }

    /// **A ramp keeps its shape** when another change is written, and a
    /// sequence with no change left states no map.
    #[test]
    fn a_tempo_is_written_on_the_map() {
        let mut seq = EventSequence::default();
        let mut map = TempoMap::new(1.0);
        map.shaped(0.0, 1.0, 2.0, 8.0, Shape::Exponential).unwrap();
        seq.tempo_map = Some(map);
        let far = Asked {
            tempo: Some(3.0),
            ..Asked::default()
        };
        let map = seq.with_tempo(16.0, &far).unwrap().unwrap();
        assert_eq!(map.tempo_at(20.0), 3.0);
        assert_eq!(
            map.tempo_at(4.0),
            seq.tempo_map.as_ref().unwrap().tempo_at(4.0)
        );
        seq.tempo_map = Some(TempoMap::new(2.0));
        assert_eq!(seq.without_tempo(3.0).unwrap(), None);
    }
}
