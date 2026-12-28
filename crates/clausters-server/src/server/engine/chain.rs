//! **A chain of spans a transport plays in an order** (`/transport_chain`):
//! the position runs through one and goes on at the start of the next, on or
//! back along its axis, and once past the last starts over or runs on.
//!
//! A loop is the span the position wraps inside; a step of a chain is the
//! same edge with another place to go on at, so the engine puts the jump out
//! of the step in hand where a loop would be and moves it on as each is
//! crossed. Its readers read through it as they read through a loop's wrap.
//!
//! One implementation, asked by the audio thread, which walks it, and by
//! whoever feeds the event lanes ahead of it.

use std::ops::Range;

/// The spans, in the order they play, and whether they start over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chain {
    /// None is no chain: a transport that loops over one span or none.
    spans: Box<[(u64, u64)]>,
    repeats: bool,
}

impl Chain {
    /// `spans`, each `[start, end)`, played in their order, over and over with
    /// `repeats`. Two that follow each other on the axis are one: there is
    /// nothing to jump over between them.
    ///
    /// # Errors
    /// For a span with nothing in it.
    pub fn new(spans: &[(u64, u64)], repeats: bool) -> Result<Self, String> {
        let mut joined: Vec<(u64, u64)> = Vec::with_capacity(spans.len());
        for &(start, end) in spans {
            if end <= start {
                return Err("a chain's span needs 0 <= start < end".into());
            }
            match joined.last_mut() {
                Some(last) if last.1 == start => last.1 = end,
                _ => joined.push((start, end)),
            }
        }
        Ok(Self {
            spans: joined.into(),
            repeats,
        })
    }

    /// **The same spans of time at another rate**, `ratio` times this one's:
    /// one that would hold nothing keeps a sample.
    pub fn at_rate(&self, ratio: f64) -> Self {
        let at = |samples: u64| (samples as f64 * ratio).round() as u64;
        let spans = self.spans.iter().map(|&(start, end)| {
            let start = at(start);
            (start, at(end).max(start + 1))
        });
        Self {
            spans: spans.collect(),
            repeats: self.repeats,
        }
    }

    /// Whether it lists nothing.
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// **Which step the position `at` is in**, from step `from` on and round
    /// to it: `from` where its own span holds it or none does.
    fn step_at(&self, from: usize, at: u64) -> usize {
        let n = self.spans.len();
        (0..n)
            .map(|i| (from + i) % n)
            .find(|&k| self.spans[k].0 <= at && at < self.spans[k].1)
            .unwrap_or(from)
    }

    /// The step after `step`: the first after the last of one that repeats.
    pub fn after(&self, step: usize) -> Option<usize> {
        match step + 1 {
            next if next < self.spans.len() => Some(next),
            _ => (self.repeats && !self.is_empty()).then_some(0),
        }
    }

    /// **The jump out of `step`**, as a loop is said: the position that
    /// reaches `end` goes on at `start`, which is past it for a jump on.
    /// `None` out of the last step of a chain that does not repeat.
    pub fn jump(&self, step: usize) -> Option<Range<u64>> {
        let next = self.after(step)?;
        Some(self.spans[next].0..self.spans.get(step)?.1)
    }

    /// **Which step a transport last in `step` is in at `at`**, of this chain
    /// or of the one this takes the place of: from the one in hand on while it
    /// rolls, and from the first where it stands still, since a pass begins at
    /// the beginning.
    pub fn step_of(&self, step: usize, at: u64, rolling: bool) -> usize {
        let last = self.spans.len().saturating_sub(1);
        self.step_at(if rolling { step.min(last) } else { 0 }, at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the jump out of `step` goes on at, and where it is taken.
    fn jump(chain: &Chain, step: usize) -> Option<(u64, u64)> {
        chain.jump(step).map(|jump| (jump.start, jump.end))
    }

    #[test]
    fn a_chain_jumps_on_and_back_and_ends_or_starts_over() {
        let once = Chain::new(&[(10, 20), (40, 50), (0, 5)], false).unwrap();
        assert_eq!(jump(&once, 0), Some((40, 20)));
        assert_eq!(jump(&once, 1), Some((0, 50)));
        assert_eq!(jump(&once, 2), None);
        let over = Chain::new(&[(10, 20), (40, 50)], true).unwrap();
        assert_eq!(jump(&over, 1), Some((10, 50)));
        assert!(Chain::new(&[(5, 5)], false).is_err());
    }

    #[test]
    fn spans_that_follow_each_other_are_one() {
        let chain = Chain::new(&[(0, 10), (10, 20), (0, 10)], false).unwrap();
        assert_eq!(jump(&chain, 0), Some((0, 20)));
        assert_eq!(jump(&chain, 1), None);
    }

    #[test]
    fn a_position_is_in_the_step_in_hand_before_another_with_the_same_span() {
        let chain = Chain::new(&[(0, 10), (30, 40), (0, 10)], false).unwrap();
        assert_eq!(chain.step_at(0, 5), 0);
        assert_eq!(chain.step_at(1, 5), 2);
        assert_eq!(chain.step_at(2, 5), 2);
        assert_eq!(chain.step_at(2, 35), 1);
        // in none of them, the step in hand goes on
        assert_eq!(chain.step_at(1, 25), 1);
        // a chain in place of another goes on from the step in hand
        assert_eq!(chain.step_of(2, 5, true), 2);
        assert_eq!(chain.step_of(9, 5, true), 2);
        assert_eq!(chain.step_of(2, 5, false), 0, "a pass begins at the first");
    }
}
