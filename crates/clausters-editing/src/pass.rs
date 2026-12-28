//! **The pass rules every editor plays by**: what the space bar plays, how a
//! pass ends, and what the position cursor does to the music
//! (`docs/app-behavior.md`, "The ends are before the first frame and past
//! the last", "A pass that ends on its own is taken in at once", "The cursor
//! moves the music").
//!
//! Written once and read by both playbacks -- the audio editor's over a take
//! and the multitrack's over its timeline -- so the two windows play, stop,
//! loop and follow a cursor alike. Each playback keeps only its unit: the
//! frame a caller counts in, crossed to the transport's samples by the
//! function it hands in.

use clausters_core::wire::ids::{IdError, IdSpaces, Space};
use serde::{Deserialize, Serialize};

use crate::instance::Op;

/// **The transport a playback plays on**: none until it takes one from the
/// id spaces the first time it needs it, which it gives back when it
/// closes, or one its caller named, which is the caller's and is not given
/// back. Every editor's playback holds its transport so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    at: Option<i32>,
    /// Whether it is taken from the id spaces, and so given back.
    owned: bool,
}

impl Held {
    /// No transport yet: one is taken from the id spaces when it is needed.
    #[must_use]
    pub fn taken() -> Self {
        Self {
            at: None,
            owned: true,
        }
    }

    /// Transport `transport`, the caller's to name and not given back.
    #[must_use]
    pub fn named(transport: i32) -> Self {
        Self {
            at: Some(transport),
            owned: false,
        }
    }

    /// The transport, or `None` before there is one.
    #[must_use]
    pub fn get(&self) -> Option<i32> {
        self.at
    }

    /// **The transport, taken from `ids` the first time**: one no other
    /// playback of this client holds, nor any other client of the server.
    /// [`IdError::Exhausted`] when every one is taken -- the server has a
    /// fixed number of them (`--transports`).
    pub fn alloc(&mut self, ids: &mut IdSpaces) -> Result<i32, IdError> {
        if let Some(transport) = self.at {
            return Ok(transport);
        }
        let transport = ids.alloc(Space::Transports, 1)? as i32;
        self.at = Some(transport);
        Ok(transport)
    }

    /// Gives back the transport it took, when it holds one; a named one
    /// stays.
    pub fn give_back(&mut self, ids: &mut IdSpaces) -> Result<(), IdError> {
        if self.owned
            && let Some(transport) = self.at.take()
        {
            ids.release(Space::Transports, i64::from(transport), 1)?;
        }
        Ok(())
    }
}

/// **How a pass ends**: it loops over a span, or it runs until an end and
/// goes back. Frames of whatever the caller counts in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Pass {
    /// Over and over, inside the half-open span.
    Loop {
        /// The first frame of the span.
        from: u64,
        /// The first frame past it.
        to: u64,
    },
    /// Until `end`, where the transport stops and is located to `back` --
    /// or on and on, with no end: a multitrack whose passes do not stop
    /// where its contents do.
    Until {
        /// The frame it stops on, if it stops.
        end: Option<u64>,
        /// The frame it goes back to.
        back: u64,
    },
    /// Through `spans` in their order, one after another wherever each is,
    /// and back to `back` at the end of the last, or over and over.
    Chain {
        /// Each `[from, to)`, as many times as it plays.
        spans: Vec<(u64, u64)>,
        /// Whether it starts over past the last.
        repeats: bool,
        /// The frame it goes back to.
        back: u64,
    },
}

/// **What a pass is read off**: the selection and the position cursor, in
/// the frames a playback counts in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct View {
    /// The span a sweep left, `[from, to)`.
    pub selection: Option<(u64, u64)>,
    /// The position cursor, which an editor always has: the first frame
    /// until it is moved.
    pub cursor: u64,
}

/// **What the space bar plays**, read off the view: where the pass starts
/// and how it ends.
///
/// A selection plays from its start, and with none the pass starts at the
/// position cursor. Looping, a selection repeats and so does everything up
/// to `end` with none. Not looping, the pass stops at the end of the
/// selection or at `end` and goes back to the position cursor. With no
/// `end` and no selection a pass runs on, and a loop over nothing has
/// nothing to repeat and runs on too.
pub fn space(
    looping: bool,
    selection: Option<(u64, u64)>,
    cursor: u64,
    end: Option<u64>,
) -> (u64, Pass) {
    let start = selection.map_or(cursor, |(from, _)| from);
    let back = cursor;
    let span = selection.or_else(|| end.map(|end| (0, end)));
    let pass = match span {
        Some((from, to)) if looping && to > from => Pass::Loop { from, to },
        _ => Pass::Until {
            end: selection.map(|(_, to)| to).or(end),
            back,
        },
    };
    (start, pass)
}

/// **What the space bar plays of a chain of `spans`**, none of them empty:
/// from the cursor where one of them holds it, and from the start of the
/// first otherwise, since nothing outside them is played.
pub fn through(spans: Vec<(u64, u64)>, repeats: bool, cursor: u64) -> (u64, Pass) {
    let held = spans.iter().any(|&(from, to)| (from..to).contains(&cursor));
    let start = match spans.first() {
        Some(&(from, _)) if !held => from,
        _ => cursor,
    };
    let back = cursor;
    let pass = Pass::Chain {
        spans,
        repeats,
        back,
    };
    (start, pass)
}

/// **A pass on an engine that is let go of**, to go on with on the next one:
/// how it ends, the view it was read off and where it had got to, in the
/// samples of a transport at `rate`.
#[derive(Clone, Debug, PartialEq)]
pub struct Left {
    pub pass: Pass,
    pub view: Option<View>,
    pub at: u64,
    pub rate: f64,
}

impl Left {
    /// The same, on a transport at `rate`.
    #[must_use]
    pub fn at_rate(self, rate: f64) -> Left {
        let to = |sample: u64| (sample as f64 * rate / self.rate).round() as u64;
        let span = |(from, end): (u64, u64)| (to(from), to(end));
        let pass = match self.pass {
            Pass::Loop { from, to: end } => Pass::Loop {
                from: to(from),
                to: to(end),
            },
            Pass::Until { end, back } => Pass::Until {
                end: end.map(to),
                back: to(back),
            },
            Pass::Chain {
                spans,
                repeats,
                back,
            } => Pass::Chain {
                spans: spans.into_iter().map(span).collect(),
                repeats,
                back: to(back),
            },
        };
        Left {
            pass,
            view: self.view.map(|view| View {
                selection: view.selection.map(span),
                cursor: to(view.cursor),
            }),
            at: to(self.at),
            rate,
        }
    }
}

/// **Whether a transport rolls, and whether its pass loops**: the state the
/// rules read, and what each rule answers in transport ops.
///
/// `transport` is `None` while a playback has none yet: the state still
/// moves, and nothing is asked of a transport that is not there. `at`
/// crosses a caller's frame to the transport's sample.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Passes {
    rolling: bool,
    /// The pass last asked for, which says how it ends.
    pass: Option<Pass>,
    paused: bool,
    /// What it stands over changed ([`Self::recount`], [`Self::keep`]), so its
    /// readers hold frames of what it was.
    recounted: bool,
}

impl Passes {
    /// Whether the transport was last told to roll.
    pub fn rolling(&self) -> bool {
        self.rolling
    }

    /// Whether the pass last asked for loops.
    pub fn looping(&self) -> bool {
        matches!(
            self.pass,
            Some(Pass::Loop { .. } | Pass::Chain { repeats: true, .. })
        )
    }

    /// **Whether the transport stands where a pause left it**: a play then
    /// resumes the pass in progress rather than starting one. A play, a stop
    /// and a cursor placed where nothing plays end the pause.
    pub fn paused(&self) -> bool {
        self.paused
    }

    /// **The paused pass is gone** -- the music it was of no longer plays
    /// there: the next play starts a pass rather than resuming one.
    pub fn end_pause(&mut self) {
        self.paused = false;
    }

    /// Sets whether the transport rolls, as its owner learned it did --
    /// a pass that ended on its own.
    pub fn set_rolling(&mut self, rolling: bool) {
        self.rolling = rolling;
    }

    /// **A pass, from `start`**: the loop or the end mark `pass` asks, the
    /// transport located and **cued** -- its readers read where it stands,
    /// so the first frame played is the take's and not a silence while the
    /// disk catches up -- and rolled.
    pub fn play(
        &mut self,
        transport: Option<i32>,
        start: u64,
        pass: Pass,
        at: &dyn Fn(u64) -> i64,
    ) -> Vec<Op> {
        let mut ops = self.stand(transport, start, pass, at);
        ops.extend(self.resume(transport));
        ops
    }

    /// **A pass ready to roll from `start`**, all of [`Self::play`] but the
    /// roll: something else rolls the transport, a count before it
    /// ([`crate::metronome`]), and the pass counts as playing from here.
    /// What an effect was still sounding where the last one stopped is
    /// forgotten: a pass begins from silence, and only one that is resumed
    /// goes on with it.
    pub fn stand(
        &mut self,
        transport: Option<i32>,
        start: u64,
        pass: Pass,
        at: &dyn Fn(u64) -> i64,
    ) -> Vec<Op> {
        let marks = transport.map_or_else(Vec::new, |t| pass_ops(t, &pass, at));
        self.pass = Some(pass);
        self.rolling = true;
        self.paused = false;
        self.recounted = false;
        let Some(transport) = transport else {
            return Vec::new();
        };
        let mut ops = vec![Op::TransportReset { transport }];
        ops.extend(marks);
        ops.push(Op::TransportLocate {
            transport,
            sample: at(start),
        });
        ops.push(Op::TransportCue { transport });
        ops
    }

    /// **The loop switch changed while it plays**: the pass in progress ends
    /// as `pass` now says, from where the transport stands -- nothing
    /// located, nothing restarted. Stopped, nothing: the next play reads the
    /// switch.
    pub fn set_pass(
        &mut self,
        transport: Option<i32>,
        pass: Pass,
        at: &dyn Fn(u64) -> i64,
    ) -> Vec<Op> {
        if !self.rolling {
            return Vec::new();
        }
        let ops = transport.map_or_else(Vec::new, |t| pass_ops(t, &pass, at));
        self.pass = Some(pass);
        ops
    }

    /// **The selection was redrawn while the pass loops**: the loop is now
    /// over `[from, to)`, from where the transport stands, and with `place`
    /// the transport goes to `from`. A sweep asks the span on every move and
    /// the place once, when it is let go: a transport past its loop's end
    /// runs on and never wraps, so a span drawn behind it is one it has to be
    /// put into. Nothing unless it rolls on a pass that loops.
    pub fn follow(
        &mut self,
        transport: Option<i32>,
        (from, to): (u64, u64),
        place: bool,
        at: &dyn Fn(u64) -> i64,
    ) -> Vec<Op> {
        if !self.rolling || !self.looping() || from >= to {
            return Vec::new();
        }
        self.pass = Some(Pass::Loop { from, to });
        let Some(transport) = transport else {
            return Vec::new();
        };
        let mut ops = pass_ops(transport, &Pass::Loop { from, to }, at);
        if place {
            ops.extend(locate(Some(transport), from, at));
        }
        ops
    }

    /// **What plays is read at `speed` from here on**, `at` its crossing:
    /// the transport stands on the same frame, whose sample is another one
    /// now, rolling or not as it was, and the pass under way, or the one a
    /// pause left, ends where it did. The frame is the engine's to keep:
    /// where the transport was last read is behind where it is, and a frame
    /// worked out from it moved with every change.
    pub fn recount(
        &mut self,
        transport: Option<i32>,
        speed: f64,
        at: &dyn Fn(u64) -> i64,
    ) -> Vec<Op> {
        let held = (self.pass.as_ref()).filter(|_| self.rolling || self.paused);
        let (span, mark) = held.map_or((None, None), |pass| pass_marks(pass, at));
        self.recounted = !self.rolling;
        let Some(transport) = transport else {
            return Vec::new();
        };
        let mut ops = vec![Op::TransportRecount {
            transport,
            speed,
            span,
            mark,
        }];
        // a chain counted on the old one is dropped with it
        ops.extend(held.and_then(|pass| chain_op(transport, pass, at)));
        ops
    }

    /// Rolls the transport again from where it stands, its readers ready
    /// there first where what they hold is of what it was.
    pub fn resume(&mut self, transport: Option<i32>) -> Vec<Op> {
        self.rolling = true;
        self.paused = false;
        let cue = std::mem::take(&mut self.recounted);
        let Some(transport) = transport else {
            return Vec::new();
        };
        let run = Op::TransportRun {
            transport,
            rolling: true,
        };
        let cue = cue.then_some(Op::TransportCue { transport });
        cue.into_iter().chain([run]).collect()
    }

    /// **Pauses where it stands**: a resume continues from there.
    pub fn pause(&mut self, transport: Option<i32>) -> Vec<Op> {
        self.rolling = false;
        self.paused = true;
        transport
            .map(|transport| Op::TransportRun {
                transport,
                rolling: false,
            })
            .into_iter()
            .collect()
    }

    /// **Stops and goes back to `back`**: the next play starts from the
    /// position cursor, not from where the pass ended.
    pub fn stop(&mut self, transport: Option<i32>, back: u64, at: &dyn Fn(u64) -> i64) -> Vec<Op> {
        let mut ops = self.pause(transport);
        self.paused = false;
        ops.extend(locate(transport, back, at));
        ops
    }

    /// **The position cursor moved to `frame` where nothing plays**: a
    /// stopped transport stands on it, so a play starts there, and a rolling
    /// one -- playing something else -- is left alone. A cursor placed in
    /// what plays moves the music ([`locate`]), which the caller decides.
    pub fn cue(&mut self, transport: Option<i32>, frame: u64, at: &dyn Fn(u64) -> i64) -> Vec<Op> {
        if self.rolling {
            return Vec::new();
        }
        self.paused = false;
        locate(transport, frame, at)
    }

    /// **What a pause stands over changed**: it stands on `frame`, a pause
    /// as it was, its pass ending as `pass` says, and a resume readies its
    /// readers there first.
    pub fn keep(
        &mut self,
        transport: Option<i32>,
        frame: u64,
        pass: Pass,
        at: &dyn Fn(u64) -> i64,
    ) -> Vec<Op> {
        let mut ops = transport.map_or_else(Vec::new, |t| pass_ops(t, &pass, at));
        self.pass = Some(pass);
        self.recounted = true;
        ops.extend(locate(transport, frame, at));
        ops
    }

    /// The pass under way, or the one a pause left.
    pub fn left(&self) -> Option<&Pass> {
        self.pass.as_ref().filter(|_| self.rolling || self.paused)
    }

    /// **A pass left on another engine is paused on this one**, on `frame`
    /// ([`Self::keep`]): a resume goes on with it.
    pub fn leave(
        &mut self,
        transport: Option<i32>,
        frame: u64,
        pass: Pass,
        at: &dyn Fn(u64) -> i64,
    ) -> Vec<Op> {
        self.rolling = false;
        self.paused = true;
        self.keep(transport, frame, pass, at)
    }

    /// **The position cursor was placed at `frame` in what plays**: rolling,
    /// the music goes on from it, its pass ending as `pass` says from there;
    /// stopped, the transport stands on it ([`Self::cue`]). The pass goes
    /// first, as in [`Self::play`]: a server feeds its lanes again on a change
    /// of pass, from where the transport has got to by then, so a change after
    /// the locate lost the note the locate landed on.
    pub fn place(
        &mut self,
        transport: Option<i32>,
        frame: u64,
        pass: Pass,
        at: &dyn Fn(u64) -> i64,
    ) -> Vec<Op> {
        if !self.rolling {
            return self.cue(transport, frame, at);
        }
        let mut ops = self.set_pass(transport, pass, at);
        ops.extend(locate(transport, frame, at));
        ops
    }
}

/// **The crossing of a playback that counts in the transport's samples**:
/// each frame is its own sample.
pub fn samples(frame: u64) -> i64 {
    frame as i64
}

/// Puts the transport at frame `frame`.
pub fn locate(transport: Option<i32>, frame: u64, at: &dyn Fn(u64) -> i64) -> Vec<Op> {
    transport
        .map(|transport| Op::TransportLocate {
            transport,
            sample: at(frame),
        })
        .into_iter()
        .collect()
}

/// **The group that follows `transport`**, everything of a playback inside it:
/// its sums in time with one another, whatever delays a part of them.
pub(crate) fn following(handle: &str, transport: i32) -> Vec<Op> {
    vec![
        Op::Follow {
            handle: handle.into(),
            transport,
        },
        Op::Compensate {
            handle: handle.into(),
        },
    ]
}

/// [`following`], and inside it `governed`, the group a stop freezes.
pub(crate) fn following_and_governed(handle: &str, governed: &str, transport: i32) -> Vec<Op> {
    let mut ops = following(handle, transport);
    ops.push(Op::Governed {
        handle: governed.into(),
        parent: handle.into(),
        transport,
    });
    ops
}

/// A span of a transport's samples: a loop's, or an end mark and its return.
type Span = (i64, i64);

/// The loop and the end mark `pass` is, in the transport's samples.
fn pass_marks(pass: &Pass, at: &dyn Fn(u64) -> i64) -> (Option<Span>, Option<Span>) {
    let until = |end: Option<u64>, back: u64| end.map(|end| (at(end), at(back)));
    match pass {
        Pass::Loop { from, to } => (Some((at(*from), at(*to))), None),
        Pass::Until { end, back } => (None, until(*end, *back)),
        // out of the last there is no jump, and it is the end of the pass
        Pass::Chain {
            spans,
            repeats,
            back,
        } => {
            let end = spans.last().filter(|_| !repeats).map(|(_, to)| *to);
            (None, until(end, *back))
        }
    }
}

/// The chain `pass` is, when it is one.
fn chain_op(transport: i32, pass: &Pass, at: &dyn Fn(u64) -> i64) -> Option<Op> {
    let Pass::Chain { spans, repeats, .. } = pass else {
        return None;
    };
    Some(Op::TransportChain {
        transport,
        spans: spans
            .iter()
            .map(|(from, to)| (at(*from), at(*to)))
            .collect(),
        repeats: *repeats,
    })
}

/// **The loop or the chain and the end mark `pass` asks of the transport**,
/// what it does not ask cleared: a loop takes the place of a chain, and a
/// chain of a loop.
pub fn pass_ops(transport: i32, pass: &Pass, at: &dyn Fn(u64) -> i64) -> Vec<Op> {
    let (span, mark) = pass_marks(pass, at);
    vec![
        chain_op(transport, pass, at).unwrap_or(Op::TransportLoop { transport, span }),
        Op::TransportEnd { transport, mark },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(frame: u64) -> i64 {
        frame as i64
    }

    /// **A change of speed carries the pass and no place**: the loop on the
    /// new count while it plays or is paused, none once it is over, and the
    /// readers readied again only where they stand on frames of the old one.
    #[test]
    fn a_recount_carries_the_pass_and_locates_nothing() {
        let half = |frame: u64| frame as i64 / 2;
        let loops = Pass::Loop { from: 100, to: 300 };
        let recount = |span| Op::TransportRecount {
            transport: 1,
            speed: 2.0,
            span,
            mark: None,
        };
        let run = Op::TransportRun {
            transport: 1,
            rolling: true,
        };
        let mut passes = Passes::default();
        passes.play(Some(1), 100, loops, &same);
        assert_eq!(
            passes.recount(Some(1), 2.0, &half),
            [recount(Some((50, 150)))]
        );
        passes.pause(Some(1));
        assert_eq!(
            passes.resume(Some(1)),
            std::slice::from_ref(&run),
            "as it was"
        );
        passes.pause(Some(1));
        assert_eq!(
            passes.recount(Some(1), 2.0, &half),
            [recount(Some((50, 150)))]
        );
        let cue = Op::TransportCue { transport: 1 };
        assert_eq!(passes.resume(Some(1)), [cue, run]);
        passes.stop(Some(1), 0, &half);
        assert_eq!(passes.recount(Some(1), 2.0, &half), [recount(None)]);
    }

    /// **The space bar's pass, read off the view**, for a take and for a
    /// multitrack whose passes run on.
    #[test]
    fn the_space_bar_plays_the_selection_or_from_the_cursor() {
        let end = Some(1000);
        // a selection plays from its start to its end and back to the cursor
        assert_eq!(
            space(false, Some((100, 200)), 50, end),
            (
                100,
                Pass::Until {
                    end: Some(200),
                    back: 50
                }
            )
        );
        // with none, from the cursor to the end
        assert_eq!(
            space(false, None, 50, end),
            (
                50,
                Pass::Until {
                    end: Some(1000),
                    back: 50
                }
            )
        );
        // looping, the selection, or everything
        assert_eq!(
            space(true, Some((100, 200)), 0, end).1,
            Pass::Loop { from: 100, to: 200 }
        );
        assert_eq!(
            space(true, None, 50, end),
            (50, Pass::Loop { from: 0, to: 1000 })
        );
        // a pass with no end runs on, and a loop over nothing does too
        assert_eq!(
            space(false, None, 50, None).1,
            Pass::Until {
                end: None,
                back: 50
            }
        );
        assert_eq!(
            space(true, None, 0, None).1,
            Pass::Until { end: None, back: 0 }
        );
        assert_eq!(
            space(true, None, 0, Some(0)).1,
            Pass::Until {
                end: Some(0),
                back: 0
            }
        );
    }

    /// **A chain plays from the cursor where one of its spans holds it**, and
    /// from its first otherwise; it stops at the end of its last, wherever on
    /// the axis that is, and one that repeats at none.
    #[test]
    fn a_chain_plays_from_the_cursor_inside_it_and_stops_past_its_last() {
        let spans = vec![(100, 200), (500, 600), (0, 50)];
        assert_eq!(through(spans.clone(), false, 520).0, 520);
        let (start, pass) = through(spans.clone(), false, 300);
        assert_eq!(start, 100);
        let chain = |repeats| Op::TransportChain {
            transport: 3,
            spans: vec![(100, 200), (500, 600), (0, 50)],
            repeats,
        };
        let end = |mark| Op::TransportEnd { transport: 3, mark };
        assert_eq!(
            pass_ops(3, &pass, &same),
            [chain(false), end(Some((50, 300)))]
        );
        let mut passes = Passes::default();
        let (start, pass) = through(spans, true, 300);
        let played = passes.play(Some(3), start, pass, &same);
        assert_eq!(played[1..3], [chain(true), end(None)]);
        assert!(passes.looping());
        // counted again, it is sent again
        assert_eq!(passes.recount(Some(3), 1.0, &same)[1..], [chain(true)]);
    }

    /// **A pass that runs on clears the end mark**, so the transport does
    /// not stop on the one a pass before it set.
    #[test]
    fn a_pass_with_no_end_clears_the_mark() {
        let ops = pass_ops(3, &Pass::Until { end: None, back: 0 }, &same);
        assert_eq!(
            ops,
            vec![
                Op::TransportLoop {
                    transport: 3,
                    span: None
                },
                Op::TransportEnd {
                    transport: 3,
                    mark: None
                },
            ]
        );
    }

    /// **The cursor moves the music only where it plays**: a cue stands a
    /// stopped transport on it and leaves a rolling one alone, and a loop
    /// follows a selection only while it rolls and loops.
    #[test]
    fn a_cue_moves_a_stopped_transport_and_a_loop_follows_while_rolling() {
        let mut passes = Passes::default();
        assert_eq!(
            passes.cue(Some(1), 40, &same),
            vec![Op::TransportLocate {
                transport: 1,
                sample: 40
            }]
        );
        assert!(passes.follow(Some(1), (0, 10), true, &same).is_empty());
        let played = passes.play(Some(1), 0, Pass::Loop { from: 0, to: 100 }, &same);
        assert!(matches!(
            played.last(),
            Some(Op::TransportRun { rolling: true, .. })
        ));
        assert!(passes.cue(Some(1), 40, &same).is_empty(), "it rolls");
        let followed = passes.follow(Some(1), (20, 40), true, &same);
        assert_eq!(
            followed.last(),
            Some(&Op::TransportLocate {
                transport: 1,
                sample: 20
            })
        );
        assert!(
            passes
                .set_pass(Some(1), Pass::Until { end: None, back: 0 }, &same)
                .len()
                == 2
        );
        assert!(
            passes.follow(Some(1), (20, 40), true, &same).is_empty(),
            "the pass no longer loops"
        );
        passes.stop(Some(1), 0, &same);
        assert!(!passes.rolling());
        assert!(
            passes
                .set_pass(Some(1), Pass::Loop { from: 0, to: 1 }, &same)
                .is_empty(),
            "stopped, the next play reads the switch"
        );
    }

    /// **A placed cursor moves the music where it plays**, and a pause is
    /// what a play resumes: a stop, a cue and a pause whose pass is gone end
    /// it.
    #[test]
    fn a_placed_cursor_moves_the_music_and_a_pause_is_resumed() {
        let mut passes = Passes::default();
        let until = Pass::Until {
            end: Some(100),
            back: 30,
        };
        assert_eq!(
            passes.place(Some(1), 30, until.clone(), &same),
            locate(Some(1), 30, &same),
            "stopped: it stands there"
        );
        passes.play(Some(1), 0, until.clone(), &same);
        let placed = passes.place(Some(1), 30, until.clone(), &same);
        let (pass, located) = placed.split_at(placed.len() - 1);
        assert_eq!(pass, &pass_ops(1, &until, &same)[..]);
        assert_eq!(located, &locate(Some(1), 30, &same)[..]);
        passes.pause(Some(1));
        assert!(passes.paused());
        passes.resume(Some(1));
        assert!(!passes.paused());
        passes.pause(Some(1));
        passes.cue(Some(1), 10, &same);
        assert!(!passes.paused(), "a cursor placed starts a pass afresh");
        passes.pause(Some(1));
        passes.end_pause();
        assert!(!passes.paused());
        passes.pause(Some(1));
        passes.stop(Some(1), 0, &same);
        assert!(!passes.paused());
    }
}
