//! **The stretch of time a recording is**, a multitrack's and a roll's: where
//! on the timeline it begins, what its transport loops over and where it ends
//! by itself, followed by the engine's clock from the sample it began on.

use clausters_document::multitrack::Span;
use clausters_document::multitrack::recording::{self, Rolled};
use clausters_document::timebase::Second;
use clausters_editing::pass::Pass;

use super::held::HeldEngine;

/// How far ahead of a rolling transport a recording starts, in seconds: what
/// making its files takes.
const AHEAD: f64 = 0.1;

/// **One stretch**, in the engine's samples.
#[derive(Clone, Debug, Default)]
pub(super) struct Stretch {
    /// Where on the timeline it begins.
    pub(super) start: u64,
    /// The span it loops over.
    pub(super) looping: Option<(u64, u64)>,
    /// Where it ends by itself.
    pub(super) end: Option<u64>,
    /// The engine's clock as it began, once it has.
    pub(super) began: Option<i64>,
    /// Where its transport stood when it was asked for, which is where the
    /// engine says it is until it has taken the pass in.
    stood: Option<u64>,
    /// The clock when nothing of it was last seen rolling before it began.
    idle: Option<u64>,
}

impl Stretch {
    /// **One that is `pass`**, from sample `start`.
    pub(super) fn of(start: u64, pass: Pass) -> Stretch {
        let mut out = Stretch {
            start,
            ..Stretch::default()
        };
        match pass {
            Pass::Loop { from, to } => out.looping = Some((from, to)),
            Pass::Until { end, .. } => out.end = end,
        }
        out
    }

    /// Where `transport` stands as this is asked for, before its pass is.
    pub(super) fn stands(&mut self, engine: &dyn HeldEngine, transport: i32) {
        self.stood = engine.position(transport);
    }

    /// **One that joins a pass under way**, `here` on the timeline at the
    /// engine's `clock`: it begins a little ahead, and ends where the pass
    /// does.
    pub(super) fn joining(pass: Option<Pass>, here: u64, clock: u64, rate: f64) -> Stretch {
        let ahead = (AHEAD * rate) as u64;
        let mut out = Stretch {
            start: here + ahead,
            began: Some((clock + ahead) as i64),
            ..Stretch::default()
        };
        match pass {
            Some(Pass::Loop { from, to }) if here < to => {
                out.looping = Some((from, to));
                if out.start >= to {
                    out.start = from + (out.start - to) % (to - from);
                }
            }
            Some(Pass::Until { end, .. }) => out.end = end,
            _ => {}
        }
        out
    }

    /// How long it had rolled at the engine's `clock`, no longer than to its
    /// own end.
    pub(super) fn lasted(&self, clock: u64) -> u64 {
        let rolled = self
            .began
            .map_or(0, |began| (clock as i64 - began).max(0) as u64);
        match self.end {
            Some(end) if self.looping.is_none() => rolled.min(end.saturating_sub(self.start)),
            _ => rolled,
        }
    }

    /// The clock of its first sample, noted once `transport` rolls: told to
    /// roll and still where it stood, it waits for its cue. Whether it was
    /// noted now.
    pub(super) fn seen(&mut self, engine: &dyn HeldEngine, transport: Option<i32>) -> bool {
        if self.began.is_some() {
            return false;
        }
        let at = transport
            .filter(|t| engine.rolling(*t))
            .and_then(|t| engine.position(t))
            .filter(|at| *at > self.start && Some(*at) != self.stood);
        self.began = at.map(|at| engine.clock() as i64 - (at - self.start) as i64);
        self.began.is_some()
    }

    /// **Whether it is over at the engine's `clock`**, with a pass `under_way`
    /// or not.
    pub(super) fn over(&mut self, clock: u64, under_way: bool, rate: f64) -> bool {
        match (self.began, self.end) {
            // its own end, with the transport stopped there or not
            (Some(_), Some(end)) if self.looping.is_none() => {
                self.lasted(clock) >= end.saturating_sub(self.start) || !under_way
            }
            (Some(_), _) => !under_way,
            // between a count and the pass neither may be seen to roll
            (None, _) if !under_way => {
                let since = *self.idle.get_or_insert(clock);
                clock > since + rate as u64
            }
            (None, _) => {
                self.idle = None;
                false
            }
        }
    }

    /// **The passes it made** in `lasted` samples, `late` samples into its
    /// file, only `within` kept.
    pub(super) fn passes(
        &self,
        lasted: u64,
        late: u64,
        within: Option<Span>,
        rate: f64,
    ) -> Vec<recording::Pass> {
        let secs = |frames: u64| frames as f64 / rate;
        recording::passes(&Rolled {
            from: secs(self.start),
            lasted: secs(lasted),
            looping: (self.looping)
                .map(|(from, to)| Span::new(Second(secs(from)), Second(secs(to)))),
            within,
            latency: secs(late),
        })
    }
}
