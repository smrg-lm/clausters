//! **How a time is written, and read back, in the unit its ruler counts in**:
//! clock time, samples, bars and beats, or a timecode.
//!
//! [`TimeUnit`] is what a time ruler counts in, and [`Counting`] is one time
//! under it: written ([`Counting::write`]), read from what a hand types
//! ([`Counting::read`]), and turned by one of its parts, the bar, the beat,
//! the minutes or the frames ([`Counting::turn`]). The rulers' labels, a
//! cursor's reading and a time field all write by [`clock`], [`bar_beat`] and
//! [`timecode`], so a field and the ruler over it name one place the same way.
//!
//! **A place and a length are not written alike** ([`Place`]). A place in
//! bars and beats is counted from one, `1:1` where the axis begins, and a
//! length from zero, `2:0` for two bars. And under a tempo or a meter that
//! changes a length in bars and beats depends on where it lies, so it is
//! written from the place it starts at ([`Place::From`]) or up to the one it
//! ends at ([`Place::UpTo`]): the whole bars it goes through, each taken from
//! the same beat of its bar, and the beats left over.
//!
//! **A change is a length with a sign** ([`Counting::write_change`],
//! [`Counting::read_change`], [`Counting::turn_change`]): how far a time is
//! moved, `+1:0.000` a bar later, counted from where it is moved from.

use std::ops::Range;

use super::tempomap::TempoMap;
use super::timecode::{self, FrameRate};

/// What a time ruler counts in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimeUnit<'a> {
    /// `h:mm:ss.mmm`-style clock time (on a ruler of samples, needs the
    /// sample rate).
    Seconds,
    /// Plain sample counts (the fallback of a ruler when no rate is known).
    Samples,
    /// Musical time on the client's beat grid: `tempo` in beats per second
    /// (the client `Clock` convention), `beat_at` the beat position of sample
    /// 0, `quant` the beats per bar (`<= 0` = no bar grid). A ruler falls back
    /// to sample counts when the rate or tempo is unknown.
    ///
    /// **A beat is not a length of time**, and `map` is what says where each
    /// one falls. With no map the axis is one tempo, so beats are evenly
    /// spaced and `tempo`/`beat_at` are the whole answer. With one, they are
    /// not: the multitrack's [`TempoMap`] places every tick through `secs_at`, so
    /// the marks crowd where it is fast and spread where it is slow, over an
    /// axis that never stopped measuring samples. The map also supplies its
    /// own anchoring, so `beat_at` says nothing where it is present.
    ///
    /// **`bars` are the page's**, where the axis has them: runs of bars of
    /// one length (`beat length number`, [`bars_in`]), so a meter that
    /// changes, an anacrusis and a bar of another length are counted as a
    /// page counts them. Empty, `quant` is the length of every bar.
    Beats {
        tempo: f64,
        beat_at: f64,
        quant: f64,
        map: Option<&'a TempoMap>,
        bars: &'a [[f64; 3]],
    },
    /// Timecode at a frame rate, `HH:MM:SS:FF` (a ruler of samples needs the
    /// sample rate, and falls back to sample counts without one).
    Timecode(FrameRate),
}

/// **The bars a run list puts on `[b0, b1]`**, in beats: `(beat, length,
/// number)` of each bar that starts there, and of the one `b0` is inside.
/// A run is `[beat, length, number]`: bars of `length` beats from `beat`,
/// the first numbered `number`, until the next run begins; the last goes on.
#[must_use]
pub fn bars_in(runs: &[[f64; 3]], b0: f64, b1: f64) -> Vec<(f64, f64, i64)> {
    let mut out = Vec::new();
    for (k, &[from, len, number]) in runs.iter().enumerate() {
        if len <= 0.0 {
            continue;
        }
        let until = runs.get(k + 1).map_or(f64::INFINITY, |next| next[0]);
        if until <= b0 || from > b1 {
            continue;
        }
        let mut i = ((b0 - from) / len).floor().max(0.0) as i64;
        loop {
            let at = from + i as f64 * len;
            if at >= until - 1e-9 || at > b1 || out.len() > 20_000 {
                break;
            }
            out.push((at, len, number as i64 + i));
            i += 1;
        }
    }
    out
}

/// How near a beat is to a bar line, or a rounded one to the next, to be on
/// it.
const ON: f64 = 1e-9;

/// **A bar**: the beat it starts at, the beats it lasts, its number, and how
/// many bars it is after the first one of its axis.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bar {
    at: f64,
    len: f64,
    number: i64,
    ordinal: i64,
}

/// **The bars of an axis**: the page's runs, or bars of one length.
#[derive(Debug, Clone, Copy)]
struct Bars<'a> {
    quant: f64,
    runs: &'a [[f64; 3]],
}

/// One run of bars: where it begins and how long its bars are, the number of
/// its first, where it ends, how many bars it has and how many are before it.
#[derive(Debug, Clone, Copy)]
struct Run {
    from: f64,
    len: f64,
    number: i64,
    until: f64,
    count: i64,
    before: i64,
}

impl Run {
    /// The `i`th bar of the run, the last one cut where the next run begins.
    /// Before the first, a run goes on backwards.
    fn bar(&self, i: i64) -> Bar {
        let at = self.from + i as f64 * self.len;
        Bar {
            at,
            len: self.len.min(self.until - at),
            number: self.number + i,
            ordinal: self.before + i,
        }
    }

    /// The bar of the run beat `b` is in.
    fn bar_at(&self, b: f64) -> Bar {
        let i = ((b - self.from) / self.len + ON).floor() as i64;
        self.bar(i.min(self.count - 1))
    }
}

impl<'a> Bars<'a> {
    /// The bars of `quant` beats or of `runs`; `None` for an axis with none.
    fn new(quant: f64, runs: &'a [[f64; 3]]) -> Option<Self> {
        (quant > 0.0 || runs.iter().any(|run| run[1] > 0.0)).then_some(Self { quant, runs })
    }

    /// The runs, in order: the page's, or the one of `quant`.
    fn runs(&self) -> impl Iterator<Item = Run> + 'a {
        let one = [[0.0, self.quant, 1.0]];
        let paged = self.runs.iter().any(|run| run[1] > 0.0);
        let runs: Vec<[f64; 3]> = if paged {
            self.runs.iter().copied().filter(|r| r[1] > 0.0).collect()
        } else {
            one.to_vec()
        };
        let mut before = 0;
        (0..runs.len()).map(move |k| {
            let [from, len, number] = runs[k];
            let until = runs.get(k + 1).map_or(f64::INFINITY, |next| next[0]);
            let count = if until.is_finite() {
                ((until - from) / len - ON).ceil().max(1.0) as i64
            } else {
                i64::MAX / 4
            };
            let run = Run {
                from,
                len,
                number: number as i64,
                until,
                count,
                before,
            };
            before += count;
            run
        })
    }

    /// The bar beat `b` is in.
    fn at(&self, b: f64) -> Bar {
        let mut runs = self.runs();
        let mut run = runs.next().expect("an axis with bars has a run");
        for next in runs {
            if next.from <= b + ON {
                run = next;
            }
        }
        run.bar_at(b)
    }

    /// The bar `ordinal` bars after the first one.
    fn nth(&self, ordinal: i64) -> Bar {
        let mut runs = self.runs();
        let mut run = runs.next().expect("an axis with bars has a run");
        for next in runs {
            if next.before <= ordinal {
                run = next;
            }
        }
        run.bar(ordinal - run.before)
    }

    /// The bar numbered `number`: the first of that number, where a page
    /// numbers two alike.
    fn numbered(&self, number: i64) -> Bar {
        let mut first = None;
        let mut last = None;
        for run in self.runs() {
            first.get_or_insert(run);
            let i = number - run.number;
            if (0..run.count).contains(&i) {
                return run.bar(i);
            }
            last = Some(run);
        }
        let run = first
            .filter(|run| number < run.number)
            .or(last)
            .expect("an axis with bars has a run");
        run.bar(number - run.number)
    }

    /// **The beat `n` bars after beat `b`**, at the same beat of its bar, or
    /// at the end of one too short to have it.
    fn shift(&self, b: f64, n: i64) -> f64 {
        let bar = self.at(b);
        let to = self.nth(bar.ordinal.saturating_add(n));
        to.at + (b - bar.at).min(to.len)
    }

    /// The whole bars from beat `b0` to `b1`, counted onwards from `b0`, and
    /// the beats left over.
    fn from(&self, b0: f64, b1: f64) -> (i64, f64) {
        let bars = self.at(b1).ordinal - self.at(b0).ordinal;
        let fits = |n: i64| self.shift(b0, n) <= b1 + ON;
        let n = if fits(bars) { bars } else { bars - 1 }.max(0);
        (n, (b1 - self.shift(b0, n)).max(0.0))
    }

    /// The whole bars from beat `b0` to `b1`, counted back from `b1`, and the
    /// beats left over.
    fn up_to(&self, b0: f64, b1: f64) -> (i64, f64) {
        let bars = self.at(b1).ordinal - self.at(b0).ordinal;
        let fits = |n: i64| self.shift(b1, -n) >= b0 - ON;
        let n = if fits(bars) { bars } else { bars - 1 }.max(0);
        (n, (self.shift(b1, -n) - b0).max(0.0))
    }
}

/// **A grid of `step` beats, counted from the start of each bar**: what a
/// hand's edits land on, and the lines drawn down a view. Every bar starts on
/// a line, so in a bar the step does not divide (quarters in 7/8) the last
/// step is a short one. The bars are those of `runs` ([`bars_in`]), else of
/// `quant` beats, else there are none and the steps are counted from zero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatGrid<'a> {
    pub step: f64,
    pub quant: f64,
    pub runs: &'a [[f64; 3]],
}

impl BeatGrid<'_> {
    /// **The line nearest beat `b`**, halfway going to the later one; `b`
    /// itself with no step.
    #[must_use]
    pub fn snap(&self, b: f64) -> f64 {
        if self.step <= 0.0 || !b.is_finite() {
            return b;
        }
        let Some(bars) = Bars::new(self.quant, self.runs) else {
            return TempoMap::snap_beats(b, self.step);
        };
        let bar = bars.at(b);
        let into = b - bar.at;
        let near = TempoMap::snap_beats(into, self.step);
        // the next bar's line, where it is as near as the step's or nearer
        if near >= bar.len - ON || bar.len - into <= (near - into).abs() {
            bar.at + bar.len
        } else {
            bar.at + near
        }
    }

    /// **The second nearest `s` that falls on a line**: `s` read as a beat
    /// through `map`, snapped, and back. A line is a beat, so under a changing
    /// tempo the lines crowd and spread with it, and a note snapped through an
    /// accelerando lands where the beat ruler draws the line.
    #[must_use]
    pub fn snap_secs(&self, map: &TempoMap, s: f64) -> f64 {
        if self.step > 0.0 && s.is_finite() {
            map.secs_at(self.snap(map.beats_at(s)))
        } else {
            s
        }
    }

    /// **The line after beat `b`**, itself on one: a step on, or the next
    /// bar's where it comes first.
    #[must_use]
    pub fn next(&self, b: f64) -> f64 {
        let Some(bars) = Bars::new(self.quant, self.runs) else {
            return b + self.step;
        };
        let bar = bars.at(b);
        (b + self.step).min(bar.at + bar.len)
    }

    /// **The lines from beat `b0` to `b1`**, each with whether a bar starts on
    /// it, no two closer than `gap` where `width` is how wide the beats between
    /// two are drawn. A bar too narrow for its steps has them twice as far
    /// apart, and so on up to its start alone; bars narrower than that are
    /// every second one, every fourth... Each bar decides from its own width,
    /// so a line drawn is drawn wherever the view starts.
    #[must_use]
    pub fn lines(
        &self,
        (b0, b1): (f64, f64),
        width: impl Fn(f64, f64) -> f64,
        gap: f64,
    ) -> Vec<(f64, bool)> {
        let mut out = Vec::new();
        let bars = Bars::new(self.quant, self.runs);
        let (Some(bars), true) = (bars, b1 >= b0 && gap > 0.0) else {
            return out;
        };
        for run in bars.runs() {
            if run.until <= b0 || run.from > b1 {
                continue;
            }
            let mut i = ((b0 - run.from) / run.len).floor().max(0.0) as i64;
            while i < run.count {
                let bar = run.bar(i);
                if bar.at > b1 {
                    break;
                }
                let wide = width(bar.at, bar.at + run.len);
                if !(wide > 0.0 && wide.is_finite()) {
                    break;
                }
                let mut every = 1i64;
                while wide * (every as f64) < gap && every < 1 << 40 {
                    every *= 2;
                }
                let of = bar.number - 1;
                if of.rem_euclid(every) == 0 {
                    if bar.at >= b0 {
                        out.push((bar.at, true));
                    }
                    if every == 1 {
                        self.steps(&bar, (b0, b1), wide / run.len, gap, &mut out);
                    }
                }
                // past the bars no density near this one draws
                let stride = (every / 4).max(1);
                i += stride - of.rem_euclid(stride);
            }
        }
        out
    }

    /// The lines inside `bar`, whose beats are `wide` each.
    fn steps(
        &self,
        bar: &Bar,
        (b0, b1): (f64, f64),
        wide: f64,
        gap: f64,
        out: &mut Vec<(f64, bool)>,
    ) {
        let mut step = self.step;
        let divides = |of: f64, step: f64| (of / step - (of / step).round()).abs() < 1e-6;
        while step > 0.0 && step * wide < gap {
            // twice as far apart, while it divides the beat and then the bar
            step = if step < 1.0 - ON {
                if divides(1.0, 2.0 * step) {
                    2.0 * step
                } else if divides(1.0, step) {
                    1.0
                } else {
                    return;
                }
            } else if divides(bar.len, 2.0 * step) {
                2.0 * step
            } else {
                return;
            };
        }
        if step <= 0.0 {
            return;
        }
        let mut k = ((b0 - bar.at) / step).ceil().max(1.0);
        loop {
            let at = bar.at + k * step;
            // clear of the next bar's own line, and in view
            let left = bar.len - k * step;
            if at > b1 || left < ON || left * wide < gap.min(step * wide) * 0.5 {
                return;
            }
            out.push((at, false));
            k += 1.0;
        }
    }
}

/// `v` to `decimals` places. A value on the half between two goes up however
/// the arithmetic it came from fell, so one length is written the same from
/// where it starts and back from where it ends.
fn rounded(v: f64, decimals: usize) -> f64 {
    let scale = 10f64.powi(decimals as i32);
    (v * scale + 1e-6f64.copysign(v)).round() / scale
}

/// **`secs` as clock time**: `h:mm:ss.mmm` past an hour and `m:ss.mmm` past a
/// minute, with `decimals` places; below a minute, the seconds alone, or
/// `0:ss.mmm` with `minutes`. It is rounded before it is parted, so no part
/// ever reads sixty.
#[must_use]
pub fn clock(secs: f64, decimals: usize, minutes: bool) -> String {
    let total = rounded(secs.abs(), decimals);
    let sign = if secs < 0.0 && total > 0.0 { "-" } else { "" };
    let h = (total / 3600.0).floor();
    let m = ((total - h * 3600.0) / 60.0).floor();
    // the last place again, which the subtraction leaves a hair off
    let s = rounded(total - h * 3600.0 - m * 60.0, decimals);
    let width = decimals + if decimals > 0 { 3 } else { 2 };
    if h > 0.0 {
        format!("{sign}{h:.0}:{m:02.0}:{s:0width$.decimals$}")
    } else if m > 0.0 || minutes {
        format!("{sign}{m:.0}:{s:0width$.decimals$}")
    } else {
        format!("{sign}{s:.decimals$}")
    }
}

/// **Beat `beats` as `bar:beat`**, both counted from one, the beat with
/// `decimals` places: over the page's `runs` of bars ([`bars_in`]), else over
/// bars of `quant` beats, else the beats alone, counted from zero. It is
/// rounded before it is parted, so a beat a hair before a bar line reads as
/// that bar's first.
#[must_use]
pub fn bar_beat(beats: f64, quant: f64, runs: &[[f64; 3]], decimals: usize) -> String {
    let Some(bars) = Bars::new(quant, runs) else {
        return format!("{beats:.decimals$}");
    };
    let mut bar = bars.at(beats);
    let mut beat = rounded(beats - bar.at, decimals);
    if beat >= bar.len - ON {
        bar = bars.nth(bar.ordinal + 1);
        beat = 0.0;
    }
    format!("{}:{:.decimals$}", bar.number, beat + 1.0)
}

/// **What a time is, to be written**: a place on the axis, or a length and
/// where it lies, in seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Place {
    /// A place on the axis.
    #[default]
    At,
    /// A length that starts at this second.
    From(f64),
    /// A length that ends at this second.
    UpTo(f64),
}

/// How many places a time field writes its last part with: milliseconds, and
/// thousandths of a beat.
const PLACES: usize = 3;

/// **One time under a ruler**: the unit it counts in, the sample rate its
/// samples are of, and whether the time is a place or a length.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Counting<'a> {
    pub unit: TimeUnit<'a>,
    pub sample_rate: f64,
    pub place: Place,
}

/// The digits of a figure a hand typed, and nothing that only a parser reads
/// as a number (`inf`, `1e5`, a sign).
fn figure(text: &str) -> Option<f64> {
    let text = text.trim();
    let plain = text.chars().all(|c| c.is_ascii_digit() || c == '.');
    (plain && text.contains(|c: char| c.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// The whole number a figure is, for one that has no fraction.
fn whole(text: &str) -> Option<i64> {
    let text = text.trim();
    (!text.is_empty() && text.chars().all(|c| c.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// `text` without its minus sign, and whether it had one.
fn signed(text: &str) -> (bool, &str) {
    match text.trim().strip_prefix('-') {
        Some(body) => (true, body.trim_start()),
        None => (false, text.trim()),
    }
}

impl<'a> Counting<'a> {
    /// The unit as this time can be written in it: samples need a rate and
    /// beats a tempo, and without one it is clock time.
    fn unit(&self) -> TimeUnit<'a> {
        match self.unit {
            TimeUnit::Samples if self.sample_rate <= 0.0 => TimeUnit::Seconds,
            TimeUnit::Beats { tempo, map, .. } if tempo <= 0.0 && map.is_none() => {
                TimeUnit::Seconds
            }
            unit => unit,
        }
    }

    /// The beat second `secs` falls on.
    fn beat(&self, secs: f64) -> f64 {
        match self.unit {
            TimeUnit::Beats { map: Some(map), .. } => map.beats_at(secs),
            TimeUnit::Beats { tempo, beat_at, .. } => beat_at + secs * tempo,
            _ => secs,
        }
    }

    /// The second beat `beat` falls on.
    fn second(&self, beat: f64) -> f64 {
        let beat = TempoMap::settle_beat(beat);
        match self.unit {
            TimeUnit::Beats { map: Some(map), .. } => map.secs_at(beat),
            TimeUnit::Beats { tempo, beat_at, .. } => (beat - beat_at) / tempo,
            _ => beat,
        }
    }

    /// The bars of the axis, where it counts in them.
    fn bars(&self) -> Option<Bars<'a>> {
        match self.unit {
            TimeUnit::Beats { quant, bars, .. } => Bars::new(quant, bars),
            _ => None,
        }
    }

    /// **The time `secs`, written**: `1:02.500`, a sample count, `12:3.000`
    /// (`2:0.000` for a length), or `00:01:02:12`. Every part is there, the
    /// zeros too, but for the hours of a clock time under one.
    #[must_use]
    pub fn write(&self, secs: f64) -> String {
        match self.unit() {
            TimeUnit::Seconds => clock(secs, PLACES, true),
            TimeUnit::Samples => format!("{:.0}", (secs * self.sample_rate).round() + 0.0),
            TimeUnit::Timecode(rate) => timecode::timecode(secs, rate),
            TimeUnit::Beats { quant, bars, .. } => self.write_beats(secs, quant, bars),
        }
    }

    /// **This count of a change `secs` long**: the length it goes through, on
    /// the side of its place it goes to. A place that says no length counts
    /// from where the axis begins.
    fn toward(&self, secs: f64) -> Self {
        let place = match self.place {
            Place::At if secs < 0.0 => Place::UpTo(0.0),
            Place::At => Place::From(0.0),
            Place::From(at) if secs < 0.0 => Place::UpTo(at),
            Place::UpTo(at) if secs < 0.0 => Place::From(at),
            place => place,
        };
        Self { place, ..*self }
    }

    /// **The change `secs`, written**: its length after its sign, `+0:0.000`
    /// for none.
    #[must_use]
    pub fn write_change(&self, secs: f64) -> String {
        let text = self.toward(secs).write(secs.abs());
        let none = !text.contains(|c: char| ('1'..='9').contains(&c));
        let sign = if secs < 0.0 && !none { '-' } else { '+' };
        format!("{sign}{text}")
    }

    /// **The change `text` says, in seconds**: a length as [`Self::read`]
    /// reads one, later with `+` or no sign and earlier with `-`.
    #[must_use]
    pub fn read_change(&self, text: &str) -> Option<f64> {
        let (negative, body) = signed(text);
        let sign = if negative { -1.0 } else { 1.0 };
        let body = body.strip_prefix('+').unwrap_or(body);
        let length = self.toward(sign).read(body)?;
        Some(sign * length)
    }

    /// **The change `secs` with one of its parts turned by `by`**, as
    /// [`Self::turn`] turns a time: through none and on to the other side.
    #[must_use]
    pub fn turn_change(&self, secs: f64, back: usize, by: i64) -> f64 {
        let sign = if secs < 0.0 || (secs == 0.0 && by < 0) {
            -1.0
        } else {
            1.0
        };
        let count = self.toward(sign);
        let along = if sign < 0.0 { -by } else { by };
        let step = count.turn(0.0, back, along.abs());
        if along < 0 && step > secs.abs() + ON {
            return sign * (secs.abs() - step);
        }
        sign * count.turn(secs.abs(), back, along)
    }

    fn write_beats(&self, secs: f64, quant: f64, runs: &[[f64; 3]]) -> String {
        let (b0, b1) = match self.place {
            Place::At => return bar_beat(self.beat(secs), quant, runs, PLACES),
            Place::From(start) => (self.beat(start), self.beat(start + secs.max(0.0))),
            Place::UpTo(end) => (self.beat(end - secs.max(0.0)), self.beat(end)),
        };
        let Some(bars) = self.bars() else {
            return format!("{:.PLACES$}", b1 - b0);
        };
        let back = matches!(self.place, Place::UpTo(_));
        let (mut n, beats) = if back {
            bars.up_to(b0, b1)
        } else {
            bars.from(b0, b1)
        };
        let mut beats = rounded(beats, PLACES);
        // the beats left a hair short of the bar they would fill
        let more = if back {
            bars.shift(b1, -n) - bars.shift(b1, -(n + 1))
        } else {
            bars.shift(b0, n + 1) - bars.shift(b0, n)
        };
        if more > 0.0 && beats >= more - ON {
            (n, beats) = (n + 1, 0.0);
        }
        format!("{n}:{beats:.PLACES$}")
    }

    /// **The time `text` says, in seconds**, or `None` for text that is not
    /// one: neither what is no figure of the unit nor what falls before the
    /// axis' start, or is less than no length. A comma reads as a point.
    ///
    /// - Clock time: seconds (`12.5`), minutes and seconds (`1:02.5`), or
    ///   hours before them.
    /// - Samples: a whole count.
    /// - Bars and beats: a bar alone (`5`) or with its beat (`5:3.5`), and for
    ///   a length whole bars (`2`) or bars and beats (`0:1.5`); on an axis
    ///   with no bars, beats.
    /// - Timecode: as [`timecode::parse`] reads it, fewer fields counted from
    ///   the frames.
    #[must_use]
    pub fn read(&self, text: &str) -> Option<f64> {
        let text = text.replace(',', ".");
        let (negative, body) = signed(&text);
        let sign = if negative { -1.0 } else { 1.0 };
        let secs = match self.unit() {
            TimeUnit::Seconds => {
                let fields: Vec<&str> = body.split(':').collect();
                let (last, before) = fields.split_last()?;
                if before.len() > 2 {
                    return None;
                }
                let whole = before
                    .iter()
                    .try_fold(0.0, |at, field| Some((at + whole(field)? as f64) * 60.0))?;
                Some(sign * (whole + figure(last)?))
            }
            TimeUnit::Samples => Some(sign * whole(body)? as f64 / self.sample_rate),
            TimeUnit::Timecode(rate) => timecode::parse(&text, rate),
            TimeUnit::Beats { .. } => self.read_beats(negative, body),
        };
        secs.filter(|secs| *secs >= 0.0)
    }

    fn read_beats(&self, negative: bool, body: &str) -> Option<f64> {
        let (bar, beat) = match body.split_once(':') {
            Some((bar, beat)) => (whole(bar)?, Some(figure(beat)?)),
            None if self.bars().is_some() => (whole(body)?, None),
            None => (0, Some(figure(body)?)),
        };
        let Some(bars) = self.bars() else {
            // beats alone, and a bar on an axis that has none says nothing
            let beats = beat.filter(|_| !body.contains(':'))?;
            let beats = if negative { -beats } else { beats };
            return Some(match self.place {
                Place::At => self.second(beats),
                Place::From(start) => self.second(self.beat(start) + beats) - start,
                Place::UpTo(end) => end - self.second(self.beat(end) - beats),
            });
        };
        match self.place {
            Place::At => {
                let bar = bars.numbered(if negative { -bar } else { bar });
                let beat = beat.unwrap_or(1.0);
                (beat >= 1.0).then(|| self.second(bar.at + beat - 1.0))
            }
            _ if negative => None,
            Place::From(start) => {
                let to = bars.shift(self.beat(start), bar) + beat.unwrap_or(0.0);
                Some(self.second(to) - start)
            }
            Place::UpTo(end) => {
                let from = bars.shift(self.beat(end), -bar) - beat.unwrap_or(0.0);
                Some(end - self.second(from))
            }
        }
    }

    /// **The parts of a time written**, in order: where each run of digits is
    /// in `text` -- the bar, the beat and its thousandths; the hours, the
    /// minutes, the seconds and the milliseconds or the frames.
    #[must_use]
    pub fn parts(text: &str) -> Vec<Range<usize>> {
        let mut out: Vec<Range<usize>> = Vec::new();
        for (i, c) in text.char_indices() {
            if !c.is_ascii_digit() {
                continue;
            }
            match out.last_mut() {
                Some(part) if part.end == i => part.end = i + 1,
                _ => out.push(i..i + 1),
            }
        }
        out
    }

    /// **The part a step turns** when a hand names none, counted back from
    /// the last one as [`Self::turn`] counts: the seconds, the beat, the
    /// frames, or the samples.
    #[must_use]
    pub fn step_part(&self) -> usize {
        usize::from(matches!(
            self.unit(),
            TimeUnit::Seconds | TimeUnit::Beats { .. }
        ))
    }

    /// Whether the part `back` parts before the last is a fine one, which a
    /// hand turns by the thousand: milliseconds, thousandths of a beat,
    /// samples.
    #[must_use]
    pub fn fine(&self, back: usize) -> bool {
        back == 0 && !matches!(self.unit(), TimeUnit::Timecode(_))
    }

    /// Whether it is written in clock time, its unit or what it falls back
    /// to.
    #[must_use]
    pub fn is_clock(&self) -> bool {
        self.unit() == TimeUnit::Seconds
    }

    /// **`secs` with one of its parts turned by `by`**: a bar, a beat, a
    /// minute, a frame. The part is counted back from the last, since a time
    /// under an hour writes no hours. What the other parts say stays, and so
    /// does what is finer than any of them; a bar turned keeps the beat of the
    /// bar, wherever the tempo and the meter put it.
    #[must_use]
    pub fn turn(&self, secs: f64, back: usize, by: i64) -> f64 {
        match self.unit() {
            TimeUnit::Seconds => {
                let each = [0.001, 1.0, 60.0, 3600.0][back.min(3)];
                // a step of milliseconds back to a whole one leaves no trace
                let to = secs + by as f64 * each;
                let near = rounded(to, 9);
                if (to - near).abs() < 1e-12 { near } else { to }
            }
            TimeUnit::Samples => secs + by as f64 / self.sample_rate,
            TimeUnit::Timecode(rate) => {
                let was = timecode::frames_at(secs, rate);
                let to = if back == 0 {
                    was + by
                } else {
                    let nominal = i64::from(rate.nominal());
                    let each = nominal * [1, 60, 3600][(back - 1).min(2)];
                    let count = timecode::label_count(timecode::of_frames(was, rate), rate);
                    timecode::frames_of(timecode::of_label_count(count + by * each, rate), rate)
                };
                timecode::secs_at(to, rate) + (secs - timecode::secs_at(was, rate))
            }
            TimeUnit::Beats { .. } => {
                let bars = self.bars().filter(|_| back >= 2);
                let beats = by as f64 * if back == 0 { 0.001 } else { 1.0 };
                self.turn_beats(secs, bars, beats, by)
            }
        }
    }

    /// [`Self::turn`] on a beat axis: by `by` bars of `bars`, or by `beats`.
    fn turn_beats(&self, secs: f64, bars: Option<Bars>, beats: f64, by: i64) -> f64 {
        match (self.place, bars) {
            (Place::At, Some(bars)) => self.second(bars.shift(self.beat(secs), by)),
            (Place::At, None) => self.second(self.beat(secs) + beats),
            (Place::From(start), bars) => {
                let (b0, b1) = (self.beat(start), self.beat(start + secs));
                let to = match bars {
                    Some(bars) => {
                        let (n, left) = bars.from(b0, b1);
                        bars.shift(b0, (n + by).max(0)) + left
                    }
                    None => b1 + beats,
                };
                (self.second(to) - start).max(0.0)
            }
            (Place::UpTo(end), bars) => {
                let (b0, b1) = (self.beat(end - secs), self.beat(end));
                let from = match bars {
                    Some(bars) => {
                        let (n, left) = bars.up_to(b0, b1);
                        bars.shift(b1, -(n + by).max(0)) - left
                    }
                    None => b0 - beats,
                };
                (end - self.second(from)).max(0.0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timing::tempomap::TempoChange;

    fn under(unit: TimeUnit, place: Place) -> Counting {
        Counting {
            unit,
            sample_rate: 48_000.0,
            place,
        }
    }

    fn step(beats: f64, tempo: f64) -> TempoChange {
        TempoChange {
            beats,
            tempo,
            ramp: false,
        }
    }

    fn grid(step: f64, runs: &[[f64; 3]]) -> BeatGrid<'_> {
        BeatGrid {
            step,
            quant: 4.0,
            runs,
        }
    }

    /// A beat grid read through the map: under one tempo it is a fixed
    /// length, and through a change the lines move with the beats.
    #[test]
    fn a_beat_grid_moves_with_the_tempo() {
        let steady = TempoMap::new(2.0); // two beats a second
        assert_eq!(grid(0.25, &[]).snap_secs(&steady, 0.13), 0.125);
        let mut changing = TempoMap::new(1.0);
        changing.push(4.0, 2.0).unwrap(); // twice as fast from beat 4
        // beat 5 is at 4.5 seconds: 4 at one beat a second, one more at two
        let beats = grid(1.0, &[]);
        assert!((beats.snap_secs(&changing, 4.48) - 4.5).abs() < 1e-12);
        assert!((beats.snap_secs(&changing, 3.6) - 4.0).abs() < 1e-12);
    }

    /// **The steps are counted from each bar**: two bars of 7/8, three and a
    /// half quarters each, and then 3/4. A bar starts on a line, the step
    /// before it is short, and the lines drawn are the ones snapped to.
    #[test]
    fn a_grid_starts_again_at_each_bar() {
        let runs = [[0.0, 3.5, 1.0], [7.0, 3.0, 3.0]];
        let quarters = grid(1.0, &runs);
        for (from, to) in [(0.4, 0.0), (3.1, 3.0), (3.3, 3.5), (4.4, 4.5), (6.9, 7.0)] {
            assert_eq!(quarters.snap(from), to, "from {from}");
        }
        assert_eq!(quarters.next(3.0), 3.5, "a short step");
        assert_eq!(quarters.next(3.5), 4.5);
        // a step longer than the bar has the bars alone
        assert_eq!(grid(4.0, &runs).snap(8.9), 10.0);
        let lines = quarters.lines((0.0, 10.0), |a, b| (b - a) * 40.0, 7.0);
        let at: Vec<f64> = lines.iter().map(|l| l.0).collect();
        let all = [0.0, 1.0, 2.0, 3.0, 3.5, 4.5, 5.5, 6.5, 7.0, 8.0, 9.0, 10.0];
        assert_eq!(at, all);
        assert!(all.iter().all(|b| quarters.snap(*b) == *b));
        let bars: Vec<f64> = lines.iter().filter(|l| l.1).map(|l| l.0).collect();
        assert_eq!(bars, [0.0, 3.5, 7.0, 10.0]);
    }

    /// **The lines thin out as they crowd**: the sixteenths go, then the
    /// eighths, then the beats, then bars by twos, and none is nearer another
    /// than the gap. What is drawn grows with the width, never with the beats.
    #[test]
    fn lines_thin_out_as_they_crowd() {
        let sixteenths = grid(0.25, &[]);
        let drawn = |wide: f64| sixteenths.lines((0.0, 16.0), |a, b| (b - a) * wide, 8.0);
        assert_eq!(drawn(40.0).len(), 65);
        assert_eq!(drawn(20.0).len(), 33, "eighths");
        assert_eq!(drawn(8.0).len(), 17, "beats");
        assert_eq!(drawn(4.0).len(), 9, "halves");
        assert_eq!(drawn(2.0).len(), 5, "bars");
        assert_eq!(drawn(1.0).len(), 3, "every second bar");
        // triplets go to the beat, never to a line off it
        let triplets = grid(1.0 / 3.0, &[]);
        let lines = triplets.lines((0.0, 4.0), |a, b| (b - a) * 16.0, 8.0);
        assert_eq!(lines.len(), 5);
        // a day of bars over a thousand pixels, from either place
        let day = 345_600.0;
        let far = |b0: f64| sixteenths.lines((b0, day), |a, b| (b - a) * 1000.0 / day, 8.0);
        assert!(far(0.0).len() <= 126);
        let from: Vec<_> = far(1000.0);
        assert!(far(0.0).ends_with(&from), "the same ones from anywhere");
    }

    /// **One length is written the same from either end**: on the half between
    /// two thousandths, where the arithmetic falls to either side.
    #[test]
    fn a_length_reads_the_same_from_its_start_and_up_to_its_end() {
        let unit = TimeUnit::Beats {
            tempo: 1.25,
            beat_at: 0.0,
            quant: 4.0,
            map: None,
            bars: &[],
        };
        for quarter in 0..400 {
            let at = f64::from(quarter) * 0.2;
            for (place, secs) in [(Place::From(at), 0.01), (Place::UpTo(at + 1.0), 0.01)] {
                assert_eq!(under(unit, place).write(secs), "0:0.013", "{place:?}");
            }
        }
    }

    /// **A change is a length with a sign**, counted on the side it goes to,
    /// and is read as it is written.
    #[test]
    fn a_change_is_written_with_its_sign_and_read_back() {
        let count = under(beats(4.0), Place::From(4.0));
        for (secs, text) in [
            (0.0, "+0:0.000"),
            (2.0, "+1:0.000"),
            (-2.0, "-1:0.000"),
            (0.75, "+0:1.500"),
        ] {
            assert_eq!(count.write_change(secs), text);
            assert_eq!(count.read_change(text), Some(secs));
        }
        assert_eq!(count.read_change("1"), Some(2.0), "later with no sign");
        assert_eq!(count.read_change("- 0:1"), Some(-0.5));
        assert_eq!(count.read_change("--1"), None);
        assert_eq!(count.write_change(-1e-9), "+0:0.000");
        let clock = under(TimeUnit::Seconds, Place::At);
        assert_eq!(clock.write_change(-62.5), "-1:02.500");
        assert_eq!(clock.read_change("+1:02.5"), Some(62.5));
    }

    /// Under a tempo that changes, a bar later and a bar earlier are each the
    /// bar that is there.
    #[test]
    fn a_change_counts_the_bars_it_goes_through() {
        let map = TempoMap::from_changes(&[step(0.0, 2.0), step(8.0, 1.0)], 2.0).expect("a map");
        let unit = TimeUnit::Beats {
            tempo: 0.0,
            beat_at: 0.0,
            quant: 4.0,
            map: Some(&map),
            bars: &[],
        };
        let count = under(unit, Place::From(4.0));
        assert_eq!(count.write_change(4.0), "+1:0.000");
        assert_eq!(count.write_change(-2.0), "-1:0.000");
    }

    /// **A part of a change turned goes through none** and on to the other
    /// side.
    #[test]
    fn a_change_turned_goes_through_none() {
        let count = under(beats(4.0), Place::From(4.0));
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} for {b}");
        near(count.turn_change(0.0, 2, 1), 2.0);
        near(count.turn_change(0.0, 2, -1), -2.0);
        near(count.turn_change(2.0, 2, -1), 0.0);
        near(count.turn_change(0.5, 2, -1), -1.5);
        near(count.turn_change(-0.5, 1, 1), 0.0);
        near(count.turn_change(-0.5, 1, 2), 0.5);
        let frames = under(
            TimeUnit::Timecode(FrameRate::new(25.0, false).unwrap()),
            Place::At,
        );
        near(frames.turn_change(0.04, 0, -2), -0.04);
        near(frames.turn_change(0.0, 1, -1), -1.0);
    }

    /// Two beats a second, in bars of `quant`.
    fn beats(quant: f64) -> TimeUnit<'static> {
        TimeUnit::Beats {
            tempo: 2.0,
            beat_at: 0.0,
            quant,
            map: None,
            bars: &[],
        }
    }

    fn near(a: Option<f64>, b: f64) {
        let a = a.expect("a time");
        assert!((a - b).abs() < 1e-9, "{a} is not {b}");
    }

    #[test]
    fn clock_time_is_rounded_before_it_is_parted() {
        assert_eq!(clock(0.0, 3, false), "0.000");
        assert_eq!(clock(0.5, 3, true), "0:00.500");
        assert_eq!(clock(59.9996, 3, false), "1:00.000");
        assert_eq!(clock(3599.9999, 3, true), "1:00:00.000");
        assert_eq!(clock(3723.25, 3, true), "1:02:03.250");
        assert_eq!(clock(-2.5, 3, true), "-0:02.500");
        assert_eq!(clock(-0.0001, 3, true), "0:00.000");
        assert_eq!(clock(75.0, 0, false), "1:15");
    }

    #[test]
    fn a_beat_a_hair_before_a_bar_line_is_that_bar() {
        assert_eq!(bar_beat(3.999_99, 4.0, &[], 3), "2:1.000");
        assert_eq!(bar_beat(3.999_99, 4.0, &[], 5), "1:4.99999");
        assert_eq!(bar_beat(-1.0, 4.0, &[], 1), "0:4.0");
        assert_eq!(bar_beat(2.5, 0.0, &[], 2), "2.50");
        // an anacrusis of one, bars of four, then of three
        let runs = [[0.0, 1.0, 0.0], [1.0, 4.0, 1.0], [9.0, 3.0, 3.0]];
        assert_eq!(bar_beat(0.5, 4.0, &runs, 1), "0:1.5");
        assert_eq!(bar_beat(1.0, 4.0, &runs, 1), "1:1.0");
        assert_eq!(bar_beat(8.0, 4.0, &runs, 1), "2:4.0");
        assert_eq!(bar_beat(13.0, 4.0, &runs, 1), "4:2.0");
    }

    /// **What is written reads back**, in every unit, as a place and as a
    /// length.
    #[test]
    fn a_time_written_reads_back() {
        let runs = [[0.0, 4.0, 1.0], [8.0, 3.0, 3.0]];
        let paged = TimeUnit::Beats {
            tempo: 2.0,
            beat_at: 0.0,
            quant: 4.0,
            map: None,
            bars: &runs,
        };
        let map = TempoMap::from_changes(&[step(0.0, 2.0), step(8.0, 1.0), step(16.0, 3.0)], 2.0)
            .expect("a map");
        let mapped = TimeUnit::Beats {
            tempo: 0.0,
            beat_at: 0.0,
            quant: 4.0,
            map: Some(&map),
            bars: &[],
        };
        let frames = TimeUnit::Timecode(FrameRate::new(24.0, false).unwrap());
        let units = [
            TimeUnit::Seconds,
            TimeUnit::Samples,
            frames,
            beats(4.0),
            beats(0.0),
            paged,
            mapped,
        ];
        for unit in units {
            for place in [Place::At, Place::From(3.0), Place::UpTo(20.0)] {
                let count = under(unit, place);
                for secs in [0.0, 0.5, 1.0, 4.0, 7.0, 12.0] {
                    let text = count.write(secs);
                    near(count.read(&text), secs);
                }
            }
        }
    }

    #[test]
    fn a_time_is_read_as_a_hand_types_it() {
        let clock = under(TimeUnit::Seconds, Place::At);
        near(clock.read("12.5"), 12.5);
        near(clock.read(" 1:02,5 "), 62.5);
        near(clock.read("1:02:03.5"), 3723.5);
        for bad in [
            "-2", "", "x", ":", "1:", "1.5:00", "1:2:3:4", "1e3", "inf", "--1",
        ] {
            assert_eq!(clock.read(bad), None, "{bad:?}");
        }
        let bars = under(beats(4.0), Place::At);
        assert_eq!(bars.read("0:1"), None, "there is no bar before the first");
        near(bars.read("5"), 8.0);
        near(bars.read("5:3.5"), 9.25);
        for bad in ["5.5", "0:0", "5:0.5", "1:2:3", ""] {
            assert_eq!(bars.read(bad), None, "{bad:?}");
        }
        let long = under(beats(4.0), Place::From(1.0));
        near(long.read("2"), 4.0);
        near(long.read("0:1.5"), 0.75);
        let samples = under(TimeUnit::Samples, Place::At);
        near(samples.read("48000"), 1.0);
        assert_eq!(samples.read("4.8"), None);
        let frames = under(
            TimeUnit::Timecode(FrameRate::new(25.0, false).unwrap()),
            Place::At,
        );
        near(frames.read("1:12"), 1.48);
        assert_eq!(frames.read("1:25"), None, "a frame past the rate");
    }

    /// **A length in bars and beats is counted from where it lies**: the same
    /// four seconds are other bars and beats after a change of tempo, and the
    /// bars it goes through are each their own length.
    #[test]
    fn a_length_in_bars_is_counted_from_where_it_lies() {
        let map = TempoMap::from_changes(&[step(0.0, 2.0), step(8.0, 1.0)], 2.0).expect("a map");
        let unit = TimeUnit::Beats {
            tempo: 0.0,
            beat_at: 0.0,
            quant: 4.0,
            map: Some(&map),
            bars: &[],
        };
        // the change is at second 4
        assert_eq!(under(unit, Place::From(0.0)).write(4.0), "2:0.000");
        assert_eq!(under(unit, Place::From(4.0)).write(4.0), "1:0.000");
        assert_eq!(under(unit, Place::From(2.0)).write(4.0), "1:2.000");
        assert_eq!(under(unit, Place::UpTo(4.0)).write(4.0), "2:0.000");
        assert_eq!(under(unit, Place::UpTo(8.0)).write(4.0), "1:0.000");
        // a bar of four and one of three are two bars, from the downbeat or
        // from the second beat
        let runs = [[0.0, 4.0, 1.0], [4.0, 3.0, 2.0], [7.0, 4.0, 3.0]];
        let unit = TimeUnit::Beats {
            tempo: 1.0,
            beat_at: 0.0,
            quant: 4.0,
            map: None,
            bars: &runs,
        };
        assert_eq!(under(unit, Place::From(0.0)).write(7.0), "2:0.000");
        assert_eq!(under(unit, Place::From(1.0)).write(7.0), "2:0.000");
        assert_eq!(under(unit, Place::From(0.0)).write(6.0), "1:2.000");
        assert_eq!(under(unit, Place::UpTo(7.0)).write(7.0), "2:0.000");
        // a hair short of a bar is the bar
        assert_eq!(under(unit, Place::From(0.0)).write(3.999_99), "1:0.000");
    }

    #[test]
    fn the_parts_of_a_time_are_its_figures() {
        let parts = |text: &str| {
            Counting::parts(text)
                .into_iter()
                .map(|r| text[r].to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(parts("12:3.500"), ["12", "3", "500"]);
        assert_eq!(parts("-1:02:03.004"), ["1", "02", "03", "004"]);
        assert_eq!(parts("00:01:02;12"), ["00", "01", "02", "12"]);
        assert_eq!(parts("48000"), ["48000"]);
        let clock = under(TimeUnit::Seconds, Place::At);
        assert_eq!(clock.step_part(), 1);
        assert!(clock.fine(0) && !clock.fine(1));
        let samples = under(TimeUnit::Samples, Place::At);
        assert_eq!(samples.step_part(), 0);
        assert!(samples.fine(0));
        let frames = under(
            TimeUnit::Timecode(FrameRate::new(25.0, false).unwrap()),
            Place::At,
        );
        assert_eq!(frames.step_part(), 0);
        assert!(!frames.fine(0));
    }

    /// **A part turned leaves the others**, and what is finer than all.
    #[test]
    fn a_part_turned_leaves_the_others() {
        let clock = under(TimeUnit::Seconds, Place::At);
        let secs = 62.123_45;
        assert!((clock.turn(secs, 2, 2) - 182.123_45).abs() < 1e-9);
        assert!((clock.turn(secs, 1, -1) - 61.123_45).abs() < 1e-9);
        assert!((clock.turn(secs, 0, 10) - 62.133_45).abs() < 1e-9);
        assert!((clock.turn(0.0, 3, 1) - 3600.0).abs() < 1e-9);
        let bars = under(beats(4.0), Place::At);
        // 3:2.5 is beat 9.5, second 4.75
        assert_eq!(bars.write(4.75), "3:2.500");
        assert_eq!(bars.write(bars.turn(4.75, 2, 1)), "4:2.500");
        assert_eq!(bars.write(bars.turn(4.75, 1, -2)), "2:4.500");
        assert_eq!(bars.write(bars.turn(4.75, 0, 250)), "3:2.750");
        let long = under(beats(4.0), Place::From(1.0));
        assert_eq!(long.write(long.turn(2.5, 2, 1)), "2:1.000");
        assert_eq!(long.turn(0.5, 1, -5), 0.0, "no length is under none");
        let back = under(beats(4.0), Place::UpTo(8.0));
        assert_eq!(back.write(back.turn(2.5, 2, 1)), "2:1.000");
        // the first frame of a minute that drops two is ;02
        let ntsc = under(
            TimeUnit::Timecode(FrameRate::new(29.97, true).unwrap()),
            Place::At,
        );
        let at = ntsc.read("00:00:10;00").unwrap();
        assert_eq!(ntsc.write(ntsc.turn(at, 2, 1)), "00:01:10;00");
        assert_eq!(ntsc.write(ntsc.turn(at, 1, 50)), "00:01:00;02");
        assert_eq!(ntsc.write(ntsc.turn(at, 0, -1)), "00:00:09;29");
    }

    #[test]
    fn a_unit_with_no_rate_or_tempo_is_clock_time() {
        let count = Counting {
            unit: TimeUnit::Samples,
            sample_rate: 0.0,
            place: Place::At,
        };
        assert_eq!(count.write(1.5), "0:01.500");
        let unit = TimeUnit::Beats {
            tempo: 0.0,
            beat_at: 0.0,
            quant: 4.0,
            map: None,
            bars: &[],
        };
        assert_eq!(under(unit, Place::At).write(1.5), "0:01.500");
    }
}
