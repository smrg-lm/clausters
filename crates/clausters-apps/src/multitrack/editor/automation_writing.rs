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
use clausters_document::multitrack::effects::ChainOwner;
use clausters_document::multitrack::nodes::{splice_points, value_at};
use clausters_document::multitrack::parameters::Parameter;
use clausters_document::multitrack::target::{ControlFacts, CurveTarget, conformed, takes};
use clausters_document::multitrack::{Automation, AutomationMode, Track};
use clausters_document::timebase::Second;
use clausters_document::{NodeId, Opaque, Point};

/// The least time between two values a pass keeps, in seconds.
const THIN: f64 = 0.01;

/// **One parameter's pass**: what a hand held it at, and when.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Pass {
    track: NodeId,
    /// The parameter on the track: its strip's port, a send's, an
    /// effect's.
    target: CurveTarget,
    mode: AutomationMode,
    /// A switch's: its values are steps.
    steps: bool,
    /// `(seconds, value)`, in the order the hand moved it.
    values: Vec<(f64, f64)>,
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
        match (value, held) {
            (Some(value), Some(i)) => {
                let pass = &mut self.passes[i];
                if pass.values.last().is_none_or(|(t, _)| at - t >= THIN) {
                    pass.values.push((at, f64::from(value)));
                }
                Vec::new()
            }
            (Some(value), None) => {
                self.passes.push(Pass {
                    track,
                    target: target.clone(),
                    mode,
                    steps: latch,
                    values: vec![(at, f64::from(value))],
                });
                Vec::new()
            }
            // a touch and a trim end as the hand lets go
            (None, Some(i)) if matches!(mode, AutomationMode::Touch | AutomationMode::Trim) => {
                let pass = self.passes.remove(i);
                self.passes_written(&[pass], at)
            }
            (None, _) => Vec::new(),
        }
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
        (self.passes_written(&passes, at), released)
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

    /// **The passes written into their curves**, ending at `end`: the
    /// tracks stated whole, one edit.
    fn passes_written(&self, passes: &[Pass], end: f64) -> Vec<MultitrackIntent> {
        let multitrack = self.multitrack().clone();
        let mut tracks = multitrack.tracks.clone();
        let mut fresh = clausters_document::multitrack::ids::fresh(&multitrack);
        for pass in passes {
            let Some(track) = tracks.iter_mut().find(|t| t.id == pass.track) else {
                continue;
            };
            let CurveTarget { owner, port } = &pass.target;
            let facts = (owner.as_ref())
                .and_then(|owner| self.control_facts(pass.track, &format!("{owner}/{port}")));
            write_pass(track, pass, facts.as_ref(), end, &mut fresh);
        }
        if tracks == multitrack.tracks {
            return Vec::new();
        }
        vec![MultitrackIntent::SetTracks { tracks }]
    }
}

/// **`pass` written into its curve on `track`**, ending at `end`; one made
/// for it keeps what `facts` says of its control.
fn write_pass(
    track: &mut Track,
    pass: &Pass,
    facts: Option<&ControlFacts>,
    end: f64,
    fresh: &mut u64,
) {
    let Some(&(start, _)) = pass.values.first() else {
        return;
    };
    let trim = pass.mode == AutomationMode::Trim;
    let main = track
        .automation
        .iter()
        .find(|c| targets(c, &pass.target, false))
        .cloned();
    let mut values: Vec<(f64, f64)> = pass.values.clone();
    if trim {
        // each value as its offset from what drives the port there, in the
        // unit the trim is added in (`trims::added`)
        let gain = pass.target.port().is_some_and(|p| p.unit == "gain");
        for (at, value) in &mut values {
            let base = main.as_ref().filter(|c| !c.points.is_empty()).map_or_else(
                || clausters_document::multitrack::trims::strip_value(track, &pass.target),
                |c| value_at(&c.points, Second(*at)),
            );
            *value = if gain {
                20.0 * (value.max(1e-9) / base.max(1e-9)).log10()
            } else {
                *value - base
            };
        }
    }
    let end = end.max(start);
    let holds = matches!(pass.mode, AutomationMode::Latch | AutomationMode::Write);
    if holds
        && let Some(&(last_at, last)) = values.last()
        && end > last_at
    {
        values.push((end, last));
    }
    let end = end.max(values.last().map_or(start, |(t, _)| *t));
    let made = if pass.steps { holding } else { point };
    let inside: Vec<Point<Second>> = values
        .iter()
        .map(|(at, value)| made(at - start, *value))
        .collect();
    let at = match track
        .automation
        .iter()
        .position(|c| targets(c, &pass.target, trim))
    {
        Some(at) => at,
        None => {
            let id = NodeId(*fresh);
            *fresh += 1;
            let target = pass.target.write();
            let made = if trim {
                clausters_document::multitrack::trims::made(id, target)
            } else {
                let mut made = Automation::new(id, target);
                made.visible = true;
                if let Some(facts) = facts {
                    facts.told(&mut made);
                }
                made
            };
            track.automation.push(made);
            track.automation.len() - 1
        }
    };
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

    fn pass(mode: AutomationMode, values: &[(f64, f64)]) -> Pass {
        Pass {
            track: NodeId(1),
            target: CurveTarget::strip("gain"),
            mode,
            steps: false,
            values: values.to_vec(),
        }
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
            &pass(AutomationMode::Touch, &[(2.0, 0.5), (3.0, 0.25)]),
            None,
            3.0,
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
            &pass(AutomationMode::Latch, &[(2.0, 0.5)]),
            None,
            6.0,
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
        write_pass(
            &mut track,
            &pass(AutomationMode::Trim, &[(2.0, 0.5), (3.0, 0.5)]),
            None,
            3.0,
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
}
