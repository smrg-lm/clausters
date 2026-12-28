//! **How a sequence is read into a page**: the options a reading decides by,
//! and the ones a sequence stores so that every view that opens it as a page
//! reads it alike (`notation.reading`).
//!
//! The options are plain data, and are not behind the `notation` feature: a
//! sequence checks the reading it is given whatever is compiled in, and the
//! reading itself is `transcription::read`'s.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use clausters_core::events::event::render::Type;

use super::EventSequence;

/// **How a sequence is read into a score**: what the events do not say and a
/// reader has to. Every field has a default, so `{}` is a reading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Transcription {
    /// The meter, as `"3/4"`. Left out, the sequence's own where it was
    /// rendered from a score, else `4/4`.
    pub meter: Option<String>,
    /// The key, as a tonic name (`"F"`, `"Bb"`). Left out, the sequence's own,
    /// else the signature most of its notes are in.
    pub key: Option<String>,
    /// The clef of every staff the sequence does not say one for. Left out,
    /// each staff's is chosen by its register.
    pub clef: Option<String>,
    /// Which written value is one beat, as its denominator: `4` for a quarter.
    pub beat_unit: i64,
    /// The smallest written value an onset is snapped to, as its denominator:
    /// `16` for a sixteenth.
    pub division: i64,
    /// The tuplets a beat may be read as, each the parts it is divided in:
    /// `[3]` admits triplets, read in a beat they fit clearly better. Empty, a
    /// beat is read in `division` alone -- but for the tuplets the events
    /// themselves state in their `value`. Left out, the ones the notes were
    /// written on ([`Transcription::tuplets_of`]), in the beats they are on
    /// exactly.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tuplets: Option<Vec<i64>>,
    /// The most voices found on one staff.
    pub voices: usize,
    /// Whether levels are read back as dynamics and hairpins.
    pub dynamics: bool,
}

impl Default for Transcription {
    fn default() -> Self {
        Self {
            meter: None,
            key: None,
            clef: None,
            beat_unit: 4,
            division: 16,
            tuplets: None,
            voices: 2,
            dynamics: true,
        }
    }
}

/// How far from a point of a grid, in beats, a note still starts on it: more
/// than a file's ticks round a time by, and less than a hand is off.
const ON_GRID: f64 = 2e-3;

/// **The tuplets a beat may be written in**, each choice with how many notes
/// they are of, from none to all of them.
pub const TUPLETS: [&[i64]; 4] = [&[], &[3], &[3, 5], &[3, 5, 6, 7]];

/// **The parts a beat is divided in by tuplets of `of` notes**, down to the
/// ones written in the shortest value: triplets with a sixteenth are three
/// eighths to a beat, and six sixteenths.
#[must_use]
pub fn parts_of(of: &[i64], division: i64) -> Vec<i64> {
    let mut parts: Vec<i64> = Vec::new();
    for &n in of {
        let mut p = n;
        // a beat is a quarter, and what divides it in `p` is written as the
        // plain value that divides it in the power of two under `p`
        while p == n || 4 * (1 << p.ilog2()) <= division {
            parts.push(p);
            p *= 2;
        }
    }
    parts.sort_unstable();
    parts.dedup();
    parts
}

impl Transcription {
    /// **The reading a sequence states** (`notation.reading`), any option it
    /// leaves out at its default -- and the default reading where it states
    /// none, or one that does not read.
    #[must_use]
    pub fn of(sequence: &EventSequence) -> Self {
        sequence
            .reading()
            .and_then(|reading| serde_json::from_value(reading.clone()).ok())
            .unwrap_or_default()
    }

    /// Whether `at`, in beats, is on a grid of `parts` to a beat.
    pub(super) fn on(at: f64, parts: f64) -> bool {
        let steps = at * parts;
        (steps - steps.round()).abs() / parts < ON_GRID
    }

    /// The parts of a beat the division is.
    fn plain(&self) -> f64 {
        self.division.max(1) as f64 / self.beat_unit.max(1) as f64
    }

    /// **The tuplets a beat of `sequence` is read as**, each the parts it is
    /// divided in: the ones the reading states, else the ones its notes were
    /// written on.
    ///
    /// Those are the fewest that hold every note of the beats something was
    /// written in, on the division or on a tuplet -- and none where most beats
    /// hold a note on neither, which is what a hand played: one near a third
    /// of a beat there is as likely a loose eighth.
    #[must_use]
    pub fn tuplets_of(&self, sequence: &EventSequence) -> Vec<i64> {
        if let Some(stated) = &self.tuplets {
            return stated.iter().copied().filter(|parts| *parts > 1).collect();
        }
        let plain = self.plain();
        let mut beats: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
        for event in &sequence.events {
            if Type::of(event.keys()) == Type::Note {
                let at = event.at.0;
                beats
                    .entry((at + ON_GRID).floor() as i64)
                    .or_default()
                    .push(at);
            }
        }
        let holds = |parts: &[i64], notes: &[f64]| {
            (notes.iter())
                .all(|at| Self::on(*at, plain) || parts.iter().any(|n| Self::on(*at, *n as f64)))
        };
        let all = parts_of(TUPLETS[TUPLETS.len() - 1], self.division);
        let written: Vec<&Vec<f64>> = beats.values().filter(|b| holds(&all, b)).collect();
        if written.len() * 2 < beats.len() {
            return Vec::new();
        }
        TUPLETS
            .iter()
            .map(|of| parts_of(of, self.division))
            .find(|parts| written.iter().all(|notes| holds(parts, notes)))
            .unwrap_or_default()
    }

    /// **The sequence's reading with `given` over it**: each option `given`
    /// names in place of the sequence's, and every other one the sequence's,
    /// else its default -- so `{}` is the sequence's own reading, and an
    /// opener that asks for another meter keeps the rest of it.
    ///
    /// # Errors
    /// When `given` is not an object, or an option in it does not read.
    pub fn over(sequence: &EventSequence, given: &Value) -> Result<Self, String> {
        let Some(given) = given.as_object() else {
            return match given {
                Value::Null => Ok(Self::of(sequence)),
                _ => Err("a reading is written as an object of its options".into()),
            };
        };
        let mut options: Map<String, Value> = sequence
            .reading()
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        options.extend(given.iter().map(|(k, v)| (k.clone(), v.clone())));
        serde_json::from_value(Value::Object(options))
            .map_err(|e| format!("the transcription could not be read: {e}"))
    }
}

impl EventSequence {
    /// **Whether it stands as its page is written**: it is written as notation
    /// and each of its notes states its written value and starts where one can
    /// be written. An edit of what is played -- a note moved off the grid, one
    /// drawn with no value -- leaves a page that has to be read again.
    #[must_use]
    pub fn stands_written(&self) -> bool {
        self.page
            && (self.events.iter())
                .filter(|event| Type::of(event.keys()) == Type::Note)
                .all(|event| {
                    let keys = event.keys();
                    // a grace note starts where it is played, before its note
                    let written = keys.contains_key("grace") || placed(event.at.0);
                    keys.contains_key("value") && written
                })
    }
}

/// Whether a note can be written at beat `at`: on a written value, plain or of
/// a tuplet, exactly, as a page places one and a hand does only on a grid.
fn placed(at: f64) -> bool {
    (1..=15).step_by(2).any(|of| {
        let steps = at * f64::from(of) * 64.0;
        (steps - steps.round()).abs() < 1e-5
    })
}

/// **How long a note is written, in beats**: its `dur`, which a pattern or a
/// page stated. A note that states none was drawn or played and is written
/// from what it sounds, its `sustain`; one that states neither lasts a beat.
#[must_use]
pub fn written_length(keys: &Map<String, Value>) -> f64 {
    ["dur", "sustain"]
        .iter()
        .find_map(|key| keys.get(*key).and_then(Value::as_f64))
        .unwrap_or(1.0)
}

/// **The written value of `beats`**, in whole notes, as `[n, d]`, counted in
/// `beat_unit` beats a whole note -- `None` where no written value is that
/// long (a plain or dotted value, or a tuplet's of 3, 5, 6 or 7).
#[must_use]
pub fn written_value(beats: f64, beat_unit: i64) -> Option<Value> {
    let whole = beats / beat_unit.max(1) as f64;
    if whole <= 0.0 {
        return None;
    }
    for base in [1_i64, 3, 5, 7] {
        let mut d = base;
        while d <= 1024 * base {
            let n = (whole * d as f64).round();
            if n >= 1.0 && (n / d as f64 - whole).abs() < 1e-9 {
                let n = n as i64;
                let g = gcd(n, d);
                return Some(serde_json::json!([n / g, d / g]));
            }
            d *= 2;
        }
    }
    None
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 {
        a.abs().max(1)
    } else {
        gcd(b, a % b)
    }
}
