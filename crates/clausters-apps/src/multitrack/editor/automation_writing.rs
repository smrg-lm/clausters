//! **Automation written by a hand while the transport rolls**: the modes
//! of a track that write (`clausters_document::multitrack::AutomationMode`).
//!
//! A hand on any view of a parameter a curve moves holds it (a header's
//! dial, a strip's fader or send, an effect's control, a plugin's own
//! editor), and what is heard while it holds is the playback's. When the
//! parameter is a track's (its strip's ports, its sends', its chain's
//! effects') and the track's mode writes and the transport rolls, the
//! window also keeps each value with the instant the transport was at
//! ([`MultitrackEditor::hold_written`]), a **pass** per parameter, and
//! writes the pass into the parameter's curve as one edit:
//!
//! - **Touch**: when the hand lets go; past it the curve is as it was.
//! - **Latch**: when the transport stops, the last value held to there.
//! - **Write**: the same, from where the hand took the control.
//! - **Trim**: when the hand lets go, into the trim curve of the port
//!   (made when there is none), each value written as its offset from the
//!   curve, as the trim adds it (`trims::added`): decibels over a gain.
//!
//! **A curve is armed by itself too** ([`MultitrackEditor::arm_curves`]): on
//! a track whose mode does not write, a hand on what an armed curve moves
//! writes into it as a touch does. It is no part of a recording: the track
//! need not be armed for one, and what writes is the transport rolling.
//!
//! **A pass is written as it is played** ([`Simplifier`]): its values are
//! the points of straight segments that pass each of them within what the
//! lane shows, settled one after the other, so what the window draws while
//! the hand moves ([`MultitrackEditor::curves_grown`]) is what is written as
//! it ends, and each turn says only the points that are new.
//!
//! The span a pass covers is replaced and the curve outside it keeps every
//! value it had (`nodes::splice_points`).
//!
//! **A switch latches** (a toggle's or a list's click: a mute, a plugin's
//! mode), as the field latches a switched control in every mode that
//! writes: it has no let-go, so its click holds it from there until the
//! transport stops ([`MultitrackEditor::latched`]), and its pass is a
//! latch's in any mode that writes, its values steps, since a switch has
//! nothing between them and no trim.

use super::*;
use clausters_core::math::simplify::Simplifier;
use clausters_core::math::warp::Warp;
use clausters_document::multitrack::effects::ChainOwner;
use clausters_document::multitrack::nodes::{cut_points, splice_points, value_at};
use clausters_document::multitrack::parameters::Parameter;
use clausters_document::multitrack::target::{ControlFacts, CurveTarget, conformed, takes};
use clausters_document::multitrack::{Automation, AutomationMode, Track};
use clausters_document::timebase::Second;
use clausters_document::{NodeId, Opaque, Point};

/// How far from a value the curve written may pass, as a share of the lane's
/// height: under half a pixel of one two hundred high, and a twentieth of a
/// decibel near the top of a fader.
const TOLERANCE: f32 = 1.0 / 500.0;

/// How long a hand may say nothing before its value is taken to stand, in
/// seconds: a hand at rest sends no value, and the curve goes on with it.
const STANDS: f64 = 0.1;

/// **One parameter's pass**: what a hand held it at, and when.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Pass {
    track: NodeId,
    /// The parameter on the track: its strip's port, a send's, an
    /// effect's.
    target: CurveTarget,
    mode: AutomationMode,
    values: Values,
    /// The height its curve is drawn over.
    scale: Scale,
    /// How many of its points the window was told for good, and of which
    /// statement of its curves; none before it was told any.
    told: Option<(u64, usize)>,
    /// Where the transport leaves the stretch it is written over, playing a
    /// chain of sections.
    leaves: Option<f64>,
}

/// **What a pass keeps of its values**, each `(seconds, value)`.
#[derive(Debug, Clone, PartialEq)]
enum Values {
    /// A hand's, moved: straight segments that pass them.
    Line(Simplifier),
    /// A switch's: every change, each holding to the next, and the instant
    /// the last one holds to.
    Steps(Vec<(f64, f64)>, f64),
}

/// The range a curve is drawn over and the law of its height.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Scale {
    range: (f64, f64),
    law: Warp,
}

impl Scale {
    /// Of a curve over `target`: a strip's level is a fader's, and any other
    /// goes as its target says. A trim is an offset, and straight.
    fn of(target: &serde_json::Value, trim: bool) -> Scale {
        let read = CurveTarget::read(&Opaque(target.clone()));
        let level = read.is_some_and(|t| t.port().is_some_and(|port| port.is_level()));
        let law = match target.get("warp").and_then(serde_json::Value::as_str) {
            _ if trim => Warp::Curve,
            _ if level => Warp::Fader,
            Some(name) => Warp::from_name(name),
            None => Warp::Curve,
        };
        Scale {
            range: clausters_editing::points::range(target),
            law,
        }
    }

    /// Between what values the curve may pass where the hand was at `value`.
    fn within(&self, value: f64) -> (f64, f64) {
        let (lo, hi) = (self.range.0 as f32, self.range.1 as f32);
        let unit = self.law.unit(value as f32, lo, hi, 0.0);
        let at = |unit: f32| f64::from(self.law.value(unit, lo, hi, 0.0));
        (
            at(unit - TOLERANCE).min(value),
            at(unit + TOLERANCE).max(value),
        )
    }
}

impl Pass {
    /// The hand is at `value` at `at`; an instant before the last one, which
    /// a loop goes back to, is not this pass's, nor one past where the
    /// transport left it.
    fn hold(&mut self, at: f64, value: f64) {
        if self.leaves.is_some_and(|leaves| at > leaves) {
            return;
        }
        match &mut self.values {
            Values::Line(line) => {
                if line.last().is_none_or(|(last, _)| at >= last) {
                    line.push(at, value, self.scale.within(value));
                }
            }
            Values::Steps(steps, until) => {
                if steps
                    .last()
                    .is_none_or(|last| at >= last.0 && value != last.1)
                {
                    steps.push((at, value));
                }
                *until = until.max(at);
            }
        }
    }

    /// The last value, and when it was said.
    fn last(&self) -> Option<(f64, f64)> {
        match &self.values {
            Values::Line(line) => line.last(),
            Values::Steps(steps, until) => steps.last().map(|(_, value)| (*until, *value)),
        }
    }

    /// The last value stands until `at`.
    fn stands(&mut self, at: f64) {
        let at = self.leaves.map_or(at, |leaves| at.min(leaves));
        if let Some((last, value)) = self.last()
            && at > last
        {
            self.hold(at, value);
        }
    }

    /// The points from the `n`th on, and how many of them all are settled:
    /// those no later value moves.
    fn points(&self, n: usize) -> (Vec<Point<Second>>, usize) {
        match &self.values {
            Values::Line(line) => (
                line.from(n).map(|(at, value)| point(at, value)).collect(),
                line.kept().len(),
            ),
            Values::Steps(steps, _) => (
                (steps.iter().skip(n))
                    .map(|(at, value)| holding(*at, *value))
                    .collect(),
                steps.len(),
            ),
        }
    }

    fn trims(&self) -> bool {
        self.mode == AutomationMode::Trim
    }
}

fn point(at: f64, value: f64) -> Point<Second> {
    Point {
        at: Second(at),
        value,
        data: Opaque::none(),
    }
}

/// A point holding its value to the next, as a switch's are.
fn holding(at: f64, value: f64) -> Point<Second> {
    Point {
        data: Opaque(serde_json::json!({
            "shape": clausters_core::math::envshape::SHAPE_HOLD
        })),
        ..point(at, value)
    }
}

fn targets(curve: &Automation<Second>, target: &CurveTarget, trim: bool) -> bool {
    curve.trim == trim && CurveTarget::read(&curve.target).as_ref() == Some(target)
}

/// The verb that arms curves, or lets them go.
pub const ARM_CURVE: &str = "curve_arm";

impl MultitrackEditor {
    /// **A hand on a parameter a curve moves**, at `at` seconds of a
    /// rolling transport (`None` while it is stopped): kept in its pass
    /// when the parameter is a track's and the track's mode writes, `value`
    /// `None` as it lets go; a switch's click (`latch`) kept as latched
    /// until the transport stops. Answers the edits a pass that ends here
    /// writes (a touch or a trim let go). A region's and the master's
    /// parameters have no mode, so a hand on them writes nothing.
    pub fn hold_written(
        &mut self,
        parameter: &Parameter,
        value: Option<f32>,
        at: Option<f64>,
        latch: bool,
    ) -> Vec<MultitrackIntent> {
        let Some(at) = at else {
            return Vec::new();
        };
        if latch && !self.latched.contains(parameter) {
            self.latched.push(parameter.clone());
        }
        let ChainOwner::Track(track) = parameter.holder else {
            return Vec::new();
        };
        let target = &parameter.target;
        let mode = {
            let multitrack = self.multitrack();
            let armed = || {
                multitrack
                    .curve_of(parameter)
                    .is_some_and(|curve| self.curves_armed.contains(&curve.id))
            };
            multitrack
                .track(track)
                .and_then(|t| match t.automation_mode {
                    Some(mode) if mode.writes() => Some(mode),
                    Some(AutomationMode::Off) => None,
                    _ => armed().then_some(AutomationMode::Touch),
                })
                // a switch latches in any mode that writes
                .map(|m| if latch { AutomationMode::Latch } else { m })
        };
        let Some(mode) = mode else {
            return Vec::new();
        };
        let held = self
            .passes
            .iter()
            .position(|p| p.track == track && &p.target == target);
        let value = value.map(|value| match mode {
            AutomationMode::Trim => (self.multitrack().track(track))
                .map_or(0.0, |track| offset(track, target, f64::from(value), at)),
            _ => f64::from(value),
        });
        match (value, held) {
            (Some(value), Some(i)) => {
                self.passes[i].hold(at, value);
                Vec::new()
            }
            (Some(value), None) => {
                let scale = self.scale_of(track, target, mode == AutomationMode::Trim);
                let mut pass = Pass {
                    track,
                    target: target.clone(),
                    mode,
                    values: match latch {
                        true => Values::Steps(Vec::new(), at),
                        false => Values::Line(Simplifier::new()),
                    },
                    scale,
                    told: None,
                    leaves: self.chain_leaves(at),
                };
                pass.hold(at, value);
                self.passes.push(pass);
                Vec::new()
            }
            // a touch and a trim end as the hand lets go
            (None, Some(i)) if matches!(mode, AutomationMode::Touch | AutomationMode::Trim) => {
                let pass = self.passes.remove(i);
                self.passes_written(vec![pass], at)
            }
            (None, _) => Vec::new(),
        }
    }

    /// Where a transport at `at` jumps to another section, playing the chain:
    /// what is past it on the timeline it does not play next.
    fn chain_leaves(&self, at: f64) -> Option<f64> {
        if !self.plays_chain || self.range.is_some() {
            return None;
        }
        let spans = clausters_document::multitrack::sections::spans(&self.multitrack());
        let held = (spans.iter()).find(|span| (span.start.0..span.end.0).contains(&at));
        held.map(|span| span.end.0)
    }

    /// **The curves a hand on their control writes into** while the multitrack
    /// plays: those armed, and every one of a track whose mode writes.
    #[must_use]
    pub fn curves_armed(&self) -> Vec<NodeId> {
        self.multitrack()
            .tracks
            .iter()
            .flat_map(|track| {
                let writes = track.automation_mode.is_some_and(AutomationMode::writes);
                track.automation.iter().map(move |curve| (writes, curve.id))
            })
            .filter(|(writes, id)| *writes || self.curves_armed.contains(id))
            .map(|(_, id)| id)
            .collect()
    }

    /// **`curves` armed, or let go** (`on`; the other state where it is not
    /// said): a hand on what an armed curve moves writes into it while the
    /// multitrack plays, for as long as the hand holds it, or as the track's
    /// mode says where that writes. The window's state and no edit, but for
    /// what an armed curve needs to be heard under the hand: it is turned on,
    /// and one with no points is given the line it rests at.
    pub(super) fn arm_curves(
        &mut self,
        curves: &[NodeId],
        on: Option<bool>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if curves.is_empty() {
            let why = "a curve is armed: hold one by its header, or show one on a track held";
            return (Some(why.into()), Vec::new());
        }
        let on = on.unwrap_or_else(|| {
            let armed = self.curves_armed();
            !curves.iter().all(|id| armed.contains(id))
        });
        let multitrack = self.multitrack().clone();
        let mut tracks = multitrack.tracks.clone();
        for id in curves {
            let Some((track, at)) = tracks.iter_mut().find_map(|track| {
                let at = track.automation.iter().position(|c| c.id == *id)?;
                Some((track, at))
            }) else {
                return (Some("only a track's curve is armed".into()), Vec::new());
            };
            match track.automation_mode {
                Some(AutomationMode::Off) if on => {
                    return (Some("the track's automation is off".into()), Vec::new());
                }
                Some(mode) if mode.writes() && !on => {
                    let why = "the track's automation mode writes into every curve: \
                               set it to Read to arm them one by one";
                    return (Some(why.into()), Vec::new());
                }
                _ => {}
            }
            if on {
                let rests = clausters_document::multitrack::target::track_points(
                    &multitrack,
                    track,
                    &track.automation[at],
                );
                let curve = &mut track.automation[at];
                curve.enabled = true;
                if let Some(line) = rests {
                    curve.points = line;
                }
            }
        }
        for id in curves {
            if on {
                self.curves_armed.insert(*id);
            } else {
                self.curves_armed.remove(id);
            }
        }
        let (reason, mut corrections) = if tracks == multitrack.tracks {
            (None, Vec::new())
        } else {
            let intent = MultitrackIntent::SetTracks { tracks };
            self.mixed(super::landing::to_payloads(&[intent]), "arm a curve", out)
        };
        corrections.extend(self.recording_corrections());
        (reason, corrections)
    }

    /// **The transport stopped at `at`** (`None` where it was not rolling):
    /// every pass still open written, a latch and a write holding their
    /// last value to there, and the switches a hand latched let go, which
    /// the caller gives back to their curves.
    pub fn end_passes(&mut self, at: Option<f64>) -> (Vec<MultitrackIntent>, Vec<Parameter>) {
        let released = std::mem::take(&mut self.latched);
        let Some(at) = at.filter(|_| !self.passes.is_empty()) else {
            return (Vec::new(), released);
        };
        let passes = std::mem::take(&mut self.passes);
        (self.passes_written(passes, at), released)
    }

    /// Whether a hand's pass is open.
    #[must_use]
    pub fn writing(&self) -> bool {
        !self.passes.is_empty()
    }

    /// **The switches a hand latched**, held until the transport stops.
    #[must_use]
    pub fn latched(&self) -> &[Parameter] {
        &self.latched
    }

    /// The scale of the curve a pass over `target` writes into, the one there
    /// is or the one it makes.
    fn scale_of(&self, track: NodeId, target: &CurveTarget, trim: bool) -> Scale {
        let there = (self.multitrack().track(track))
            .and_then(|t| t.automation.iter().find(|c| targets(c, target, trim)))
            .map(|c| c.target.0.clone());
        let said = there.unwrap_or_else(|| {
            let facts = self.facts_of(track, target);
            made(NodeId(0), target, trim, facts.as_ref()).target.0
        });
        Scale::of(&said, trim)
    }

    /// What the catalog says of the control `target` names on `track`.
    fn facts_of(&self, track: NodeId, target: &CurveTarget) -> Option<ControlFacts> {
        let owner = target.owner.as_ref()?;
        self.control_facts(track, &format!("{owner}/{}", target.port))
    }

    /// **What the passes under way added to the curves on the screen** by
    /// `now`, in the timeline's seconds: the points since the window was
    /// last told, and the curve as it is from there on. All of a pass where
    /// the curves were stated again since. A pass that makes its curve has
    /// none on the screen until it ends.
    pub(crate) fn curves_grown(&mut self, now: f64) -> Vec<Value> {
        let stated = self.stated.get();
        let mut passes = std::mem::take(&mut self.passes);
        let mut pieces = Vec::new();
        for pass in &mut passes {
            let holds = matches!(pass.values, Values::Steps(..));
            if pass
                .last()
                .is_some_and(|(at, _)| holds || now - at >= STANDS)
            {
                pass.stands(now);
            }
            let first = (pass.told)
                .filter(|(of, _)| *of == stated)
                .map_or(0, |(_, n)| n.saturating_sub(1));
            let (points, settled) = pass.points(first);
            let (Some(from), Some((to, _))) = (points.first().map(|p| p.at.0), pass.last()) else {
                continue;
            };
            let multitrack = self.multitrack();
            let Some(curve) = multitrack.track(pass.track).and_then(|t| {
                (t.automation.iter()).find(|c| targets(c, &pass.target, pass.trims()))
            }) else {
                continue;
            };
            let points = piece(curve, (first == 0, from, to), points);
            let rate = self.rate;
            let frame = |secs: f64| clausters_core::timing::tempoclock::secs_to_samples(secs, rate);
            let quads: Vec<f64> = (points.iter())
                .flat_map(|p| clausters_editing::points::quad(frame(p.at.0) as f64, p))
                .collect();
            pieces.push(json!({"curve": curve.id.0.to_string(),
                "from": frame(from), "to": frame(to), "points": quads}));
            pass.told = Some((stated, settled));
        }
        self.passes = passes;
        pieces
    }

    /// **The passes written into their curves**, ending at `end`, each
    /// holding its last value to there: the tracks stated whole, one edit.
    fn passes_written(&self, passes: Vec<Pass>, end: f64) -> Vec<MultitrackIntent> {
        let multitrack = self.multitrack().clone();
        let mut tracks = multitrack.tracks.clone();
        let mut fresh = clausters_document::multitrack::ids::fresh(&multitrack);
        for mut pass in passes {
            pass.stands(end);
            let Some(track) = tracks.iter_mut().find(|t| t.id == pass.track) else {
                continue;
            };
            let facts = self.facts_of(pass.track, &pass.target);
            write_pass(track, &pass, facts.as_ref(), &mut fresh);
        }
        if tracks == multitrack.tracks {
            return Vec::new();
        }
        vec![MultitrackIntent::SetTracks { tracks }]
    }
}

/// `value` as its offset from what drives `target` on `track` at `at`, in the
/// unit a trim is added in (`trims::added`).
fn offset(track: &Track, target: &CurveTarget, value: f64, at: f64) -> f64 {
    let main = (track.automation.iter())
        .find(|c| targets(c, target, false) && !c.points.is_empty())
        .map(|c| value_at(&c.points, Second(at)));
    let base =
        main.unwrap_or_else(|| clausters_document::multitrack::trims::strip_value(track, target));
    if target.port().is_some_and(|p| p.unit == "gain") {
        20.0 * (value.max(1e-9) / base.max(1e-9)).log10()
    } else {
        value - base
    }
}

/// The curve a pass over `target` makes where there is none, which keeps what
/// `facts` says of its control.
fn made(
    id: NodeId,
    target: &CurveTarget,
    trim: bool,
    facts: Option<&ControlFacts>,
) -> Automation<Second> {
    if trim {
        return clausters_document::multitrack::trims::made(id, target.write());
    }
    let mut made = Automation::new(id, target.write());
    made.visible = true;
    if let Some(facts) = facts {
        facts.told(&mut made);
    }
    made
}

/// **A stretch of a pass as `curve` holds it once written**, from `from` to
/// `to`: `points`, the pass' own, then the curve's value at the seam with
/// the shape its segment goes on with, and before them, where the pass
/// `begins` with them, its value there. What [`write_pass`] leaves of the
/// span, out of the segments the two ends cut and no other.
fn piece(
    curve: &Automation<Second>,
    (begins, from, to): (bool, f64, f64),
    mut points: Vec<Point<Second>>,
) -> Vec<Point<Second>> {
    let there = &curve.points;
    let cut = |at: f64| {
        let after = there.partition_point(|p| p.at.0 <= at);
        cut_points(
            &there[after.saturating_sub(1)..(after + 1).min(there.len())],
            at,
        )
    };
    if begins && let Some(head) = cut(from).0.pop() {
        points.insert(0, head);
    }
    if let Some(seam) = cut(to).1.into_iter().next() {
        points.push(Point {
            at: Second(to),
            ..seam
        });
    }
    if let Some(takes) = takes(curve) {
        conformed(&takes, &mut points);
    }
    points
}

/// **`pass` written into its curve on `track`**, one made for it where there
/// is none.
fn write_pass(track: &mut Track, pass: &Pass, facts: Option<&ControlFacts>, fresh: &mut u64) {
    let (mut inside, _) = pass.points(0);
    let (Some(start), Some((end, _))) = (inside.first().map(|p| p.at.0), pass.last()) else {
        return;
    };
    for point in &mut inside {
        point.at = Second(point.at.0 - start);
    }
    let there = (track.automation.iter()).position(|c| targets(c, &pass.target, pass.trims()));
    let at = there.unwrap_or_else(|| {
        let id = NodeId(*fresh);
        *fresh += 1;
        (track.automation).push(made(id, &pass.target, pass.trims(), facts));
        track.automation.len() - 1
    });
    let curve = &mut track.automation[at];
    curve.points = splice_points(&curve.points, start, end, &inside, end - start);
    // a toggle's or a stepped port's curve only steps, a point the splice
    // cut included
    if let Some(takes) = takes(curve) {
        conformed(&takes, &mut curve.points);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pass over the gain, held at `values` and ending at `end`.
    fn pass(mode: AutomationMode, values: &[(f64, f64)], end: f64) -> Pass {
        let trim = mode == AutomationMode::Trim;
        let mut pass = Pass {
            track: NodeId(1),
            target: CurveTarget::strip("gain"),
            mode,
            values: Values::Line(Simplifier::new()),
            scale: Scale::of(&CurveTarget::strip("gain").write().0, trim),
            told: None,
            leaves: None,
        };
        for (at, value) in values {
            pass.hold(*at, *value);
        }
        pass.stands(end);
        pass
    }

    /// **A pass ends where a chain leaves its section**: what the hand does in
    /// the next one, further on the timeline, writes nothing over what lies
    /// between them.
    #[test]
    fn a_pass_does_not_reach_past_the_section_it_is_in() {
        let mut pass = pass(AutomationMode::Touch, &[(1.0, 0.5)], 1.0);
        pass.leaves = Some(4.0);
        pass.hold(2.0, 0.6);
        pass.hold(30.0, 0.9);
        pass.stands(31.0);
        assert_eq!(pass.last(), Some((4.0, 0.6)));
    }

    fn track_with_curve() -> Track {
        let mut track = Track::new(NodeId(1), NodeId(2));
        let mut curve = Automation::new(NodeId(5), CurveTarget::strip("gain").write());
        curve.points = vec![point(0.0, 1.0), point(10.0, 1.0)];
        track.automation = vec![curve];
        track
    }

    /// **A touch writes its span and the curve after it is as it was.**
    #[test]
    fn a_touch_writes_its_span_and_gives_the_curve_back() {
        let mut track = track_with_curve();
        let mut fresh = 100;
        write_pass(
            &mut track,
            &pass(AutomationMode::Touch, &[(2.0, 0.5), (3.0, 0.25)], 3.0),
            None,
            &mut fresh,
        );
        let points = &track.automation[0].points;
        assert!((value_at(points, Second(2.5)) - 0.375).abs() < 1e-9);
        assert!((value_at(points, Second(1.0)) - 1.0).abs() < 1e-9, "before");
        assert!((value_at(points, Second(5.0)) - 1.0).abs() < 1e-9, "after");
    }

    /// **A latch holds its last value to the stop.**
    #[test]
    fn a_latch_holds_its_last_value_to_the_stop() {
        let mut track = track_with_curve();
        let mut fresh = 100;
        write_pass(
            &mut track,
            &pass(AutomationMode::Latch, &[(2.0, 0.5)], 6.0),
            None,
            &mut fresh,
        );
        let points = &track.automation[0].points;
        assert!((value_at(points, Second(5.0)) - 0.5).abs() < 1e-9);
        assert!(
            (value_at(points, Second(8.0)) - 1.0).abs() < 1e-9,
            "past the stop"
        );
    }

    /// **A trim writes offsets into a trim curve it makes**: the hand at half
    /// over a curve at one is -6 dB.
    #[test]
    fn a_trim_writes_offsets_into_a_trim_curve() {
        let mut track = track_with_curve();
        let mut fresh = 100;
        let gain = CurveTarget::strip("gain");
        let half = |at| offset(&track_with_curve(), &gain, 0.5, at);
        write_pass(
            &mut track,
            &pass(
                AutomationMode::Trim,
                &[(2.0, half(2.0)), (3.0, half(3.0))],
                3.0,
            ),
            None,
            &mut fresh,
        );
        let trim = track
            .automation
            .iter()
            .find(|c| c.trim)
            .expect("a trim curve");
        assert!((value_at(&trim.points, Second(2.5)) + 6.0206).abs() < 1e-3);
        assert_eq!(track.automation[0].points.len(), 2, "the curve kept");
    }

    /// **A hand at rest leaves its value standing**: after a pause the curve
    /// goes from where it was, not from where the hand last moved.
    #[test]
    fn a_hand_at_rest_leaves_its_value_standing() {
        let mut held = pass(AutomationMode::Touch, &[(2.0, 0.5)], 4.0);
        held.hold(4.0, 0.25);
        let mut track = track_with_curve();
        write_pass(&mut track, &held, None, &mut 100);
        let points = &track.automation[0].points;
        assert!((value_at(points, Second(3.9)) - 0.5).abs() < 1e-9);
    }

    /// **What is drawn as it is written is what is written**: the pieces told
    /// one after the other, each over the span it says, leave the points the
    /// pass writes as it ends; and one costs what was added and not the pass.
    #[test]
    fn the_pieces_told_are_the_curve_written() {
        let mut track = track_with_curve();
        let bend = crate::multitrack::editor::Opaque(json!({"shape": 5, "curve": -4.0}));
        track.automation[0].points = vec![point(0.0, 1.0), point(4.0, 0.2), point(10.0, 1.8)];
        track.automation[0].points[1].data = bend;
        let mut held = pass(AutomationMode::Latch, &[(1.0, 1.0)], 1.0);
        let mut drawn = track.automation[0].points.clone();
        let (mut settled, mut most) = (0usize, 0);
        for i in 1..800 {
            let at = 1.0 + f64::from(i) * 0.01;
            held.hold(at, 1.0 + 0.8 * (at * 2.0).sin());
            if i % 10 != 0 {
                continue;
            }
            let first = settled.saturating_sub(1);
            let (points, now) = held.points(first);
            let from = points[0].at.0;
            let said = piece(&track.automation[0], (first == 0, from, at), points);
            most = most.max(said.len());
            settled = now;
            let a = drawn.partition_point(|p| p.at.0 < from);
            let b = drawn.partition_point(|p| p.at.0 <= at);
            drawn.splice(a..b, said);
        }
        let end = held.last().expect("held").0;
        let last = drawn.partition_point(|p| p.at.0 <= end);
        assert!(last > 10 && most < 12, "{last} points, {most} at once");
        // what came after the last piece
        let (points, _) = held.points(settled.saturating_sub(1));
        let from = points[0].at.0;
        let said = piece(&track.automation[0], (false, from, end), points);
        let a = drawn.partition_point(|p| p.at.0 < from);
        let b = drawn.partition_point(|p| p.at.0 <= end);
        drawn.splice(a..b, said);
        write_pass(&mut track, &held, None, &mut 100);
        let written = &track.automation[0].points;
        assert_eq!(drawn.len(), written.len());
        for (a, b) in drawn.iter().zip(written) {
            assert!((a.at.0 - b.at.0).abs() < 1e-9 && (a.value - b.value).abs() < 1e-9);
            assert_eq!(a.data, b.data, "at {}", a.at.0);
        }
    }
}
