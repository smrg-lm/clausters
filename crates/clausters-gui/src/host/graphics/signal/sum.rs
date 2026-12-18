//! **What a group's row draws: the sum of what reaches it**, one signal on the
//! row's own axis rather than a picture of each box over the others.
//!
//! A group sums its tracks, so its row is read as one signal. Its column is
//! the **sum of the columns** of what it holds there -- the peaks summed where
//! the zoom reads peaks, the samples summed where it reads samples -- each
//! part at the level it sounds at ([`super::gain`]). Summing peaks gives the
//! envelope a sum can reach, which is what a row read as a level wants; it
//! costs one column read per part, the reads the overlaid pictures cost
//! before, and one quad per column instead of one per part.
//!
//! **A group inside a group is a part of it**, and its sum is read once: the
//! column a nested group answers is kept for the frame ([`Columns`]), so the
//! row of the group around it adds it rather than reading its tracks again.
//!
//! [`SumDef`] is the owned statement a multitrack hands the frame; [`Sum`] is
//! that statement resolved against the frame's slots, which is what the trace
//! reads ([`super::trace::Trace::Sum`]).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use super::gain::Gain;
use super::trace::Trace;

/// **A group's sum, as stated**: its key, which names its columns in the
/// frame's memo, its parts, and whether a group holds it -- the one case its
/// columns are read twice in a frame, and so the one case they are kept.
#[derive(Debug, Clone, PartialEq)]
pub struct SumDef {
    /// The number its picture is kept under, which also names its columns:
    /// the drawing element's slot key, which this layer only carries.
    pub key: i64,
    pub parts: Vec<SumPart>,
    pub nested: bool,
}

/// What a part of a sum reads.
#[derive(Debug, Clone, PartialEq)]
pub enum SumSource {
    /// A run of a box over its take, by the number of the slot its picture
    /// is in.
    Take(i64),
    /// A group the group holds, summed already.
    Group(Arc<SumDef>),
}

/// **One part of a sum**: what it reads, where it is on the row's axis
/// (`from..to`, in the row's frames), the source frame at `from` and how
/// many source frames one frame of the row is, signed for a box read
/// backwards. Its level is what the faders it passes do to it; a take's
/// part carries its box's gain and the channel each of
/// the row's channels reads of it.
#[derive(Debug, Clone, PartialEq)]
pub struct SumPart {
    pub source: SumSource,
    pub from: f64,
    pub to: f64,
    pub origin: f64,
    pub rate: f64,
    /// What reaches the group of it: its track's fader, and those of the
    /// groups between.
    pub level: f32,
    pub gain: Option<Gain>,
    pub route: Option<Vec<i32>>,
    /// **How many of the row's channels it reaches**: its route's, its
    /// take's, a group's its own sum's -- known where the part is made, so
    /// nothing asks for it again while the row is drawn.
    pub channels: usize,
}

impl SumDef {
    /// **The row's channels**: the most any part reaches, so the row has a
    /// lane for each of them.
    pub fn channels(&self) -> usize {
        self.parts
            .iter()
            .map(|p| p.channels)
            .max()
            .unwrap_or(1)
            .max(1)
    }

    /// **The slots of the takes it reads**, at any depth, in order.
    pub fn takes(&self) -> Box<dyn Iterator<Item = i64> + '_> {
        Box::new(
            self.parts
                .iter()
                .flat_map(|p| -> Box<dyn Iterator<Item = i64> + '_> {
                    match &p.source {
                        SumSource::Take(key) => Box::new(std::iter::once(*key)),
                        SumSource::Group(group) => group.takes(),
                    }
                }),
        )
    }
}

impl SumPart {
    /// The source frame the row's frame `x` reads.
    pub fn source_at(&self, x: f64) -> f64 {
        self.origin + (x - self.from) * self.rate
    }

    /// **The source span the row's span `[a, b)` reads**, in order, clipped
    /// to the part; `None` where the two do not meet.
    pub fn source_span(&self, a: f64, b: f64) -> Option<(f64, f64)> {
        let (a, b) = (a.max(self.from), b.min(self.to));
        if b <= a {
            return None;
        }
        let (x, y) = (self.source_at(a), self.source_at(b));
        Some((x.min(y), x.max(y)))
    }

    /// **Which of its source's `channels` the row's channel `ch` reads**:
    /// the route's, a mono take's one channel for every row, or the same
    /// channel where the take has it.
    pub fn channel(&self, ch: usize, channels: usize) -> Option<usize> {
        match &self.route {
            Some(route) => route
                .get(ch)
                .and_then(|&c| usize::try_from(c).ok())
                .filter(|&c| c < channels),
            None if channels == 1 => Some(0),
            None => (ch < channels).then_some(ch),
        }
    }
}

/// **The columns a frame has summed**, by the sum, the channel and the span:
/// what lets a group read a group it holds once per frame.
pub type Columns = RefCell<HashMap<(i64, usize, u64, u64), (f32, f32)>>;

/// A part resolved against the frame's slots.
pub struct Part<'a> {
    pub trace: Trace<'a>,
    pub def: &'a SumPart,
}

/// **A sum resolved against the frame's slots**: what the trace reads.
pub struct Sum<'a> {
    pub key: i64,
    /// Only the parts the span drawn meets, in the order they start: a
    /// column asks only those that reach it ([`Sum::near`]).
    pub parts: Vec<Part<'a>>,
    /// How far the parts up to each one reach, the most of their ends, which
    /// rises with the order they start in.
    reach: Vec<f64>,
    pub columns: &'a Columns,
    channels: usize,
    nested: bool,
    frames: usize,
}

impl<'a> Sum<'a> {
    /// **Resolves `def` over the row's `span`** with `take`, which finds a
    /// slot's samples: the parts the span does not meet are left out, so a
    /// column asks only what is on screen, and so is a part whose samples
    /// are not there yet.
    pub fn resolve(
        def: &'a SumDef,
        span: (f64, f64),
        take: &impl Fn(i64) -> Option<Trace<'a>>,
        columns: &'a Columns,
    ) -> Sum<'a> {
        let mut parts: Vec<Part<'a>> = def
            .parts
            .iter()
            .filter(|part| part.to > span.0 && part.from < span.1)
            .filter_map(|part| {
                let trace = match &part.source {
                    SumSource::Take(key) => take(*key)?,
                    // a group's part is on the row's own axis
                    SumSource::Group(group) => {
                        Trace::Sum(Box::new(Sum::resolve(group, span, take, columns)))
                    }
                };
                Some(Part { trace, def: part })
            })
            .collect();
        parts.sort_by(|a, b| a.def.from.total_cmp(&b.def.from));
        let reach = parts
            .iter()
            .scan(f64::NEG_INFINITY, |most, p| {
                *most = most.max(p.def.to);
                Some(*most)
            })
            .collect();
        Sum {
            key: def.key,
            parts,
            reach,
            columns,
            channels: def.channels(),
            nested: def.nested,
            frames: def
                .parts
                .iter()
                .map(|p| p.to.max(0.0).ceil() as usize)
                .max()
                .unwrap_or(0),
        }
    }

    /// How far the row's axis reaches: the end of the last part.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// The row's channels ([`SumDef::channels`]).
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// **The parts that may meet the row's span `[a, b]`**: those that start
    /// by `b`, from the first whose run of parts reaches past `a` -- two
    /// searches, so a column asks the parts near it and not every part of
    /// the row. Each still says whether it meets the span.
    fn near(&self, a: f64, b: f64) -> &[Part<'a>] {
        let first = self.reach.partition_point(|&r| r <= a);
        let end = self.parts.partition_point(|p| p.def.from <= b);
        self.parts.get(first..end).unwrap_or_default()
    }

    /// Whether every part can read its samples one by one.
    pub fn has_raw(&self) -> bool {
        self.parts.iter().all(|p| p.trace.has_raw())
    }

    /// **Whether every part the row's span `[a, b)` meets has its samples
    /// there**.
    pub fn reads(&self, a: usize, b: usize) -> bool {
        // a span no part meets has no samples to read, so the line stops
        let near = self.near(a as f64, b as f64);
        let met = near
            .iter()
            .any(|p| p.def.source_span(a as f64, b as f64).is_some());
        met && near.iter().all(|p| {
            p.def.source_span(a as f64, b as f64).is_none_or(|(x, y)| {
                let (x, y) = (x.floor().max(0.0) as usize, y.ceil().max(0.0) as usize);
                p.trace.reads(x, (y + 1).min(p.trace.frames()).max(x + 1))
            })
        })
    }

    /// **The column of the row's channel `ch` over `[s0, s1)`**: each part's
    /// column at its gain, summed -- or what this frame already summed.
    pub fn column(&self, ch: usize, per_px: f64, s0: f64, s1: f64) -> (f32, f32) {
        let key = (self.key, ch, s0.to_bits(), s1.to_bits());
        if self.nested
            && let Some(&kept) = self.columns.borrow().get(&key)
        {
            return kept;
        }
        let (mut lo, mut hi) = (0.0f32, 0.0f32);
        let mut met = false;
        for part in self.near(s0, s1) {
            let Some((a, b)) = part.def.source_span(s0, s1) else {
                continue;
            };
            let Some(c) = part.def.channel(ch, part.trace.channels()) else {
                continue;
            };
            let (l, h) = part
                .trace
                .column(c, per_px * part.def.rate.abs(), a, b.max(a + 1e-9));
            if l > h {
                continue;
            }
            let g = part.def.level
                * part.def.gain.as_ref().map_or(1.0, |g| {
                    let (fade, amp) = g.factors(a, b);
                    fade * amp
                });
            lo += l * g;
            hi += h * g;
            met = true;
        }
        // **where no part is there is nothing to draw**, as between two
        // boxes on a track, and not a silence
        if !met {
            (lo, hi) = (f32::INFINITY, f32::NEG_INFINITY);
        }
        if self.nested {
            self.columns.borrow_mut().insert(key, (lo, hi));
        }
        (lo, hi)
    }

    /// **The row's sample at `s`**: each part's there, at its gain, summed.
    pub fn at(&self, ch: usize, s: f64) -> f32 {
        let mut sum = 0.0;
        for part in self.near(s, s) {
            if s < part.def.from || s >= part.def.to {
                continue;
            }
            let Some(c) = part.def.channel(ch, part.trace.channels()) else {
                continue;
            };
            let at = part.def.source_at(s);
            let g = part.def.level * part.def.gain.as_ref().map_or(1.0, |g| g.at(at));
            sum += part.trace.at(c, at) * g;
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(key: i64, from: f64, to: f64) -> SumPart {
        SumPart {
            source: SumSource::Take(key),
            from,
            to,
            origin: 0.0,
            rate: 1.0,
            level: 1.0,
            gain: None,
            route: None,
            channels: 1,
        }
    }

    /// **A group's column is its parts' summed, and a group inside it is
    /// read once**: two takes overlapping add their peaks where they meet,
    /// and the outer group reads the inner one's column from the memo.
    #[test]
    fn a_sum_adds_its_parts_columns_and_reads_a_nested_group_once() {
        let a: Vec<f32> = vec![0.5; 100];
        let b: Vec<f32> = vec![-0.25; 100];
        let take = |key: i64| match key {
            1 => Some(Trace::samples(&a, 1)),
            2 => Some(Trace::samples(&b, 1)),
            _ => None,
        };
        let inner = Arc::new(SumDef {
            key: -2,
            parts: vec![part(2, 50.0, 150.0)],
            nested: true,
        });
        let outer = SumDef {
            key: -1,
            nested: false,
            parts: vec![
                part(1, 0.0, 100.0),
                SumPart {
                    source: SumSource::Group(inner.clone()),
                    origin: 0.0,
                    ..part(0, 0.0, 150.0)
                },
            ],
        };
        // the inner group's own part reads its take from where it starts
        let columns = Columns::default();
        let sum = Sum::resolve(&outer, (0.0, 150.0), &take, &columns);
        assert_eq!(sum.frames(), 150);
        assert_eq!(sum.column(0, 10.0, 0.0, 10.0), (0.5, 0.5));
        let (lo, hi) = sum.column(0, 10.0, 60.0, 70.0);
        assert!((lo - 0.25).abs() < 1e-6 && (hi - 0.25).abs() < 1e-6);
        assert_eq!(sum.column(0, 10.0, 120.0, 130.0), (-0.25, -0.25));
        // the nested group's column was kept for its own row
        assert!(
            columns
                .borrow()
                .contains_key(&(-2, 0, 60f64.to_bits(), 70f64.to_bits()))
        );
        assert!((sum.at(0, 75.0) - 0.25).abs() < 1e-6);
        assert!(
            !columns.borrow().keys().any(|k| k.0 == -1),
            "a group no group holds keeps nothing"
        );
        // **a column asks the parts near it**, not every part of the row:
        // a hundred boxes in a row, and a column inside one meets that one
        let row: Vec<SumPart> = (0..100)
            .map(|i| part(1, i as f64 * 10.0, i as f64 * 10.0 + 10.0))
            .collect();
        let long = SumDef {
            key: -3,
            nested: false,
            parts: row,
        };
        let many = Sum::resolve(&long, (0.0, 1000.0), &take, &columns);
        assert_eq!(many.parts.len(), 100);
        assert!(many.near(502.0, 504.0).len() <= 2);
        assert_eq!(many.column(0, 1.0, 502.0, 504.0), (0.5, 0.5));
        // a span that meets only the first take resolves only it
        assert_eq!(
            Sum::resolve(&outer, (0.0, 20.0), &take, &columns)
                .parts
                .len(),
            2
        );
        assert_eq!(
            Sum::resolve(&outer, (110.0, 150.0), &take, &columns)
                .parts
                .len(),
            1
        );
    }
}
