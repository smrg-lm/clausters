//! **The pass a transport is on**, as the engine publishes it beside its
//! position every block: whether it rolls, the span its position wraps inside
//! and the mark it stops on.
//!
//! A reader that carries a position on between two readings -- a play cursor
//! drawn between the blocks that publish it -- needs this, because only the
//! transport knows where its position turns back or stops. Carried without
//! it, a cursor over a loop shorter than a block ran past the loop's end by
//! up to a block before the next reading put it back.

/// What transport's position does next: see the module.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TransportPass {
    /// Whether it rolls. Stopped, its position holds.
    pub rolling: bool,
    /// The span `[start, end)` its position wraps inside, when it loops: one
    /// that reaches `end` goes on at `start`. On a chain of spans it is the
    /// jump out of the one it is in, whose `start` may be past its `end`.
    pub looping: Option<(u64, u64)>,
    /// The position it stops on when rolling with no loop, when it has an end
    /// mark.
    pub end: Option<u64>,
}

/// **One reading of a transport**, as one block published it: its clock (the
/// samples elapsed under it, which never jumps), its position and its pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransportReading {
    pub clock: u64,
    pub position: u64,
    pub pass: TransportPass,
    /// **How much of what it plays one sample of its position is**, as many
    /// times as at the speed it was recorded at: `1` unless an application
    /// plays it faster or slower. The position times this is where it is in
    /// what it plays, said with the position it goes with.
    pub speed: f64,
}

impl Default for TransportReading {
    fn default() -> Self {
        Self {
            clock: 0,
            position: 0,
            pass: TransportPass::default(),
            speed: 1.0,
        }
    }
}

impl TransportReading {
    /// **Where its position stands once its clock reads `clock`**: the
    /// position run on by what the clock advanced since this reading, on its
    /// pass. A reader carries the clock on between blocks, since it only ever
    /// advances, and places the position with this -- where a position read
    /// alone cannot tell a block that wrapped a loop back onto the same sample
    /// from a transport that stopped.
    pub fn position_at(&self, clock: f64) -> f64 {
        let from = self.position as f64;
        self.pass
            .carried(from, from + (clock - self.clock as f64).max(0.0))
    }
}

/// **A locate sent, until the engine is seen to have made it**: what is read
/// of the transport meanwhile is where it is leaving, for a block when it
/// stands or rolls, and for as long as its stop fades out, since a locate lands
/// then once it has frozen or a play calls the stop off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Locate {
    /// Where it goes.
    to: u64,
    /// What the engine published as it was sent.
    from: TransportReading,
}

impl Locate {
    /// One to `to`, sent as the engine publishes `from`.
    pub fn new(to: u64, from: TransportReading) -> Self {
        Self { to, from }
    }

    /// **Where it goes, while it is not made**: `now` is the pass it was sent
    /// on, run on by its clock and nothing else. `None` once the position is
    /// any other, or a transport that stood has rolled, and for one sent to
    /// where the transport already was. Whoever holds one drops it then: a
    /// pass may come back to the place it left.
    pub fn pending(&self, now: &TransportReading) -> Option<u64> {
        let ran = self.from.position_at(now.clock as f64).round() as u64;
        let stands = self.from.pass.rolling || now.clock == self.from.clock;
        (self.to != self.from.position && stands && now.position == ran).then_some(self.to)
    }
}

/// The word an absent end mark is published as.
const NO_END: u64 = u64::MAX;

impl TransportPass {
    /// **Where a position read as `from` stands once it has run on to
    /// `ahead`** (`ahead >= from`) on this pass: held where it is stopped,
    /// wrapped inside the loop it has not yet run past, and stopped on the end
    /// mark it has not yet passed. A loop wins over the mark, as it does in
    /// the engine, since the position wraps before it could reach it.
    pub fn carried(&self, from: f64, ahead: f64) -> f64 {
        if !self.rolling {
            return from;
        }
        if let Some((start, end)) = self.looping {
            let (start, end) = (start as f64, end as f64);
            // a position already past the loop's end runs on and never wraps
            return match from < end && ahead >= end {
                true if end > start => start + (ahead - end).rem_euclid(end - start),
                true => start + (ahead - end),
                false => ahead,
            };
        }
        match self.end.map(|end| end as f64) {
            Some(end) if from <= end => ahead.min(end),
            _ => ahead,
        }
    }

    /// The four words it is published as: rolling (0 or 1), the loop's start
    /// and end (both 0 when nothing loops) and the end mark (`u64::MAX` for
    /// none).
    pub fn to_words(self) -> [u64; 4] {
        let (start, end) = self.looping.unwrap_or((0, 0));
        [
            u64::from(self.rolling),
            start,
            end,
            self.end.unwrap_or(NO_END),
        ]
    }

    /// The pass four published words say: [`TransportPass::to_words`] read
    /// back.
    pub fn from_words([rolling, start, end, mark]: [u64; 4]) -> Self {
        Self {
            rolling: rolling != 0,
            looping: (end != start).then_some((start, end)),
            end: (mark != NO_END).then_some(mark),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rolling() -> TransportPass {
        TransportPass {
            rolling: true,
            ..TransportPass::default()
        }
    }

    #[test]
    fn a_straight_pass_runs_on() {
        assert_eq!(rolling().carried(100.0, 1124.0), 1124.0);
    }

    #[test]
    fn a_stopped_transport_holds() {
        assert_eq!(TransportPass::default().carried(100.0, 1124.0), 100.0);
    }

    #[test]
    fn a_loop_shorter_than_the_run_wraps_inside_it() {
        // one cycle of 109 frames, carried a block of 1024 past a reading
        let pass = TransportPass {
            looping: Some((1000, 1109)),
            ..rolling()
        };
        let at = pass.carried(1050.0, 2074.0);
        assert!((1000.0..1109.0).contains(&at), "{at}");
        assert_eq!(at, 1000.0 + (2074.0f64 - 1109.0).rem_euclid(109.0));
        // short of the end it runs straight
        assert_eq!(pass.carried(1050.0, 1100.0), 1100.0);
        // a position past the loop's end runs on, as the engine's does
        assert_eq!(pass.carried(1200.0, 1300.0), 1300.0);
    }

    #[test]
    fn a_jump_on_goes_on_past_it() {
        let pass = TransportPass {
            looping: Some((5000, 1000)),
            ..rolling()
        };
        assert_eq!(pass.carried(900.0, 1100.0), 5100.0);
        assert_eq!(pass.carried(900.0, 990.0), 990.0);
        assert_eq!(TransportPass::from_words(pass.to_words()), pass);
    }

    #[test]
    fn an_end_mark_stops_the_run_and_a_loop_wins_over_it() {
        let pass = TransportPass {
            end: Some(500),
            ..rolling()
        };
        assert_eq!(pass.carried(400.0, 900.0), 500.0);
        assert_eq!(pass.carried(600.0, 700.0), 700.0);
        let looped = TransportPass {
            looping: Some((0, 1000)),
            ..pass
        };
        assert_eq!(looped.carried(400.0, 900.0), 900.0);
    }

    #[test]
    fn a_locate_is_pending_until_the_position_leaves_its_run() {
        let at = |clock, position, rolling| TransportReading {
            clock,
            position,
            speed: 1.0,
            pass: TransportPass {
                rolling,
                ..TransportPass::default()
            },
        };
        // while the stop it was sent after fades out, the position runs on
        let fading = Locate::new(100, at(5000, 9000, true));
        assert_eq!(fading.pending(&at(5000, 9000, true)), Some(100));
        assert_eq!(fading.pending(&at(5256, 9256, true)), Some(100));
        assert_eq!(fading.pending(&at(5300, 100, false)), None);
        // standing, no clock says it landed and the position does
        let standing = Locate::new(100, at(5000, 9000, false));
        assert_eq!(standing.pending(&at(5000, 9000, false)), Some(100));
        assert_eq!(standing.pending(&at(5000, 100, false)), None);
        // a play it was sent before came to its end where it had stood
        assert_eq!(standing.pending(&at(9900, 9000, false)), None);
        // sent to where it stood, it is there
        assert_eq!(
            Locate::new(9000, at(5000, 9000, false)).pending(&at(5000, 9000, false)),
            None
        );
    }

    #[test]
    fn a_reading_places_its_position_by_its_clock() {
        // a loop of 512 frames read every block of 1024: the same position
        // each block, while the clock runs on
        let reading = TransportReading {
            clock: 10_240,
            position: 100,
            speed: 1.0,
            pass: TransportPass {
                looping: Some((0, 512)),
                ..rolling()
            },
        };
        assert_eq!(reading.position_at(10_240.0), 100.0);
        assert_eq!(reading.position_at(10_752.0), 100.0, "one loop on");
        assert_eq!(reading.position_at(10_540.0), 400.0);
        assert_eq!(reading.position_at(10_700.0), 48.0, "wrapped");
        // a clock behind the reading does not move it back
        assert_eq!(reading.position_at(10_000.0), 100.0);
    }

    #[test]
    fn the_words_read_back() {
        for pass in [
            TransportPass::default(),
            rolling(),
            TransportPass {
                looping: Some((0, 48_000)),
                end: Some(0),
                ..rolling()
            },
            TransportPass {
                end: Some(1 << 40),
                ..TransportPass::default()
            },
        ] {
            assert_eq!(TransportPass::from_words(pass.to_words()), pass);
        }
    }
}
