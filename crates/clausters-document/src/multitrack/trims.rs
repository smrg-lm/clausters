//! **Trim curves**: a second curve on a port, added to the first.
//!
//! A trim ([`Automation::trim`]) adjusts a port relative to what drives it
//! without rewriting it: its values are **added** to the curve of the same
//! target, in decibels over a gain (a trim of `-6` halves the level, wherever
//! the main curve is) and as a plain offset over a pan, a width or an
//! effect's control, held to the port's range. A toggle has no trim: a mute
//! offset is no mute. With no main curve beside it, a trim adds to the
//! strip's own value ([`folded`]'s `fixed`).
//!
//! What plays is the two folded into one ([`folded`]), sampled where either
//! has a point, and closer where a segment of either is not a line, so the
//! node plan drives one port with one table. **Coalescing** ([`coalesce`])
//! writes that fold into the main curve and takes the trim away, as one
//! edit.

use clausters_core::graphs::mixer::ports::Port;

use super::edit::MultitrackIntent;
use super::nodes::value_at;
use super::target::{CurveTarget, Takes, port_of};
use super::{Automation, Multitrack};
use crate::NodeId;
use crate::Point;
use crate::timebase::Second;

fn point(at: Second, value: f64) -> Point<Second> {
    Point {
        at,
        value,
        data: crate::Opaque::none(),
    }
}

/// How many samples a segment that is not a line is folded at.
const SUBDIVISIONS: usize = 16;

/// The range a trim's lane is drawn over, in its unit: decibels over a gain,
/// an offset as wide as the port's range otherwise.
pub fn range(port: Option<&Port>) -> (f64, f64) {
    match port {
        Some(p) if p.unit == "gain" => (-24.0, 24.0),
        Some(p) => {
            let w = p.max - p.min;
            (-w, w)
        }
        None => (-1.0, 1.0),
    }
}

/// **Whether a curve may have a trim**, by what its parameter takes: any but
/// a toggle's or a stepped one's.
pub fn admits(takes: Option<Takes>) -> bool {
    takes.is_none_or(|takes| takes.continuous())
}

/// **A value with a trim added**: `trim` decibels over a gain, an offset
/// held to the port's range otherwise.
pub fn added(port: Option<&Port>, value: f64, trim: f64) -> f64 {
    match port {
        Some(p) if p.unit == "gain" => value * 10f64.powf(trim / 20.0),
        Some(p) => (value + trim).clamp(p.min, p.max),
        None => value + trim,
    }
}

fn shape_of(point: &Point<Second>) -> i32 {
    point
        .data
        .0
        .get("shape")
        .and_then(serde_json::Value::as_f64)
        .map_or(clausters_core::math::envshape::SHAPE_LINEAR, |s| s as i32)
}

/// The instants a fold samples: every point of either curve, and more
/// between two where a segment of either is not a line.
fn instants(main: &[Point<Second>], trim: &[Point<Second>]) -> Vec<f64> {
    let mut at: Vec<f64> = main.iter().chain(trim).map(|p| p.at.0).collect();
    for points in [main, trim] {
        for pair in points.windows(2) {
            if shape_of(&pair[0]) != clausters_core::math::envshape::SHAPE_LINEAR {
                let (a, b) = (pair[0].at.0, pair[1].at.0);
                at.extend((1..SUBDIVISIONS).map(|i| a + (b - a) * i as f64 / SUBDIVISIONS as f64));
            }
        }
    }
    at.sort_by(f64::total_cmp);
    at.dedup();
    at
}

/// **`main` with `trim` added**, as one curve's points: sampled where either
/// has a point (and closer where one bends), each a line to the next. With
/// no main curve, `fixed` is what the trim adds to.
pub fn folded(
    main: Option<&Automation<Second>>,
    trim: &Automation<Second>,
    fixed: f64,
) -> Vec<Point<Second>> {
    let port = main.and_then(port_of).or_else(|| port_of(trim));
    let main_points: &[Point<Second>] = main.map_or(&[], |m| m.points.as_slice());
    if trim.points.is_empty() {
        return main_points.to_vec();
    }
    instants(main_points, &trim.points)
        .into_iter()
        .map(|at| {
            let base = if main_points.is_empty() {
                fixed
            } else {
                value_at(main_points, Second(at))
            };
            point(
                Second(at),
                added(port, base, value_at(&trim.points, Second(at))),
            )
        })
        .collect()
}

/// **The curves a holder plays**: each trim folded into the curve of its
/// target (the trim taken away), and one with no curve beside it made a
/// curve over `fixed`'s value for its target. What the node plan tabulates.
pub fn played<'a>(
    automation: &'a [Automation<Second>],
    fixed: &dyn Fn(&CurveTarget) -> f64,
) -> std::borrow::Cow<'a, [Automation<Second>]> {
    if !automation.iter().any(|c| c.trim) {
        return automation.into();
    }
    let mut out: Vec<Automation<Second>> = automation.iter().filter(|c| !c.trim).cloned().collect();
    for trim in automation.iter().filter(|c| c.trim && c.enabled) {
        let Some(target) = CurveTarget::read(&trim.target) else {
            continue;
        };
        let main = out
            .iter_mut()
            .find(|c| c.enabled && CurveTarget::read(&c.target).as_ref() == Some(&target));
        match main {
            Some(main) => {
                main.points = folded(Some(main), trim, 0.0);
            }
            None => {
                let mut made = trim.clone();
                made.trim = false;
                made.points = folded(None, trim, fixed(&target));
                out.push(made);
            }
        }
    }
    out.into()
}

/// **Trim `trim` coalesced**: its fold written into the curve of its target
/// on the same track (a new curve there when there is none, over the strip's
/// value), and the trim taken away. One edit.
///
/// # Errors
/// **A trim made over `target`**, shown and flat at nothing added, named
/// after its port (`gain trim`) so a lane of it says what it trims.
pub fn made(id: NodeId, target: crate::Opaque) -> Automation<Second> {
    let mut trim = Automation::new(id, target);
    trim.trim = true;
    trim.visible = true;
    let port = port_of(&trim).map_or("curve", |p| p.name);
    trim.name = Some(format!("{port} trim"));
    trim
}

/// For a curve that is not a track's trim.
pub fn coalesce(multitrack: &Multitrack, trim: NodeId) -> Result<Vec<MultitrackIntent>, String> {
    let mut tracks = multitrack.tracks.clone();
    let track = tracks
        .iter_mut()
        .find(|t| t.automation.iter().any(|c| c.id == trim))
        .ok_or_else(|| format!("no curve {} on a track", trim.0))?;
    let at = track
        .automation
        .iter()
        .position(|c| c.id == trim)
        .expect("found");
    let held = track.automation.remove(at);
    if !held.trim {
        return Err("only a trim curve coalesces".into());
    }
    let target = CurveTarget::read(&held.target);
    let fixed = target.as_ref().map_or(0.0, |t| strip_value(track, t));
    let main = track
        .automation
        .iter_mut()
        .find(|c| !c.trim && CurveTarget::read(&c.target) == target);
    match main {
        Some(main) => main.points = folded(Some(main), &held, 0.0),
        None => {
            let mut made = held.clone();
            made.trim = false;
            made.points = folded(None, &held, fixed);
            track.automation.insert(at, made);
        }
    }
    Ok(vec![MultitrackIntent::SetTracks { tracks }])
}

/// **What a track's strip says for `target`** where no curve drives it: its
/// fader, pan or width, a send's level or pan, an effect's control; the
/// port's initial value for what it does not say.
pub fn strip_value(track: &super::Track, target: &CurveTarget) -> f64 {
    use clausters_core::graphs::mixer::{GAIN, PAN, WIDTH};
    let owner = target.owner.as_deref();
    if let Some(effect) = owner.and_then(super::effects::effect_of) {
        return track
            .effects
            .iter()
            .find(|e| e.id == effect)
            .and_then(|e| e.values.get(&target.port).copied())
            .unwrap_or(0.0);
    }
    if let Some(send) = owner.and_then(super::routing::send_of) {
        let send = track.sends.iter().find(|s| s.id == send);
        return match target.port.as_str() {
            PAN => send.map_or(0.0, |s| s.pan),
            _ => send.map_or(1.0, |s| s.level),
        };
    }
    match target.port.as_str() {
        GAIN => track.level,
        PAN => track.pan,
        WIDTH => track.width,
        other => target
            .port()
            .map_or(0.0, |p| if p.name == other { p.initial } else { 0.0 }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Opaque;
    use crate::multitrack::Track;

    fn curve(id: u64, port: &str, trim: bool, points: &[(f64, f64)]) -> Automation<Second> {
        let mut c = Automation::new(NodeId(id), Opaque(serde_json::json!({"port": port})));
        c.trim = trim;
        c.points = points
            .iter()
            .map(|(at, v)| point(Second(*at), *v))
            .collect();
        c
    }

    /// **A trim of -6 dB halves a gain wherever the main curve is**, and a
    /// pan trim adds, held to the range.
    #[test]
    fn a_trim_adds_in_decibels_over_a_gain_and_plainly_over_a_pan() {
        let main = curve(1, "gain", false, &[(0.0, 1.0), (2.0, 0.5)]);
        let trim = curve(2, "gain", true, &[(0.0, -6.0206), (2.0, -6.0206)]);
        let f = folded(Some(&main), &trim, 0.0);
        assert!((value_at(&f, Second(0.0)) - 0.5).abs() < 1e-3);
        assert!((value_at(&f, Second(2.0)) - 0.25).abs() < 1e-3);
        let pan = curve(3, "pan", false, &[(0.0, 0.8)]);
        let nudge = curve(4, "pan", true, &[(0.0, 0.5)]);
        assert_eq!(
            folded(Some(&pan), &nudge, 0.0)[0].value,
            1.0,
            "held to the range"
        );
    }

    /// **The plan plays one curve per port**: the trim folded into its main
    /// curve, and a lone trim made a curve over the strip's value.
    #[test]
    fn what_plays_is_the_trim_folded() {
        let automation = [
            curve(1, "gain", false, &[(0.0, 1.0)]),
            curve(2, "gain", true, &[(0.0, -6.0206)]),
            curve(3, "pan", true, &[(0.0, 0.25)]),
        ];
        let played = played(&automation, &|t| if t.port == "pan" { 0.5 } else { 1.0 });
        assert_eq!(played.len(), 2);
        assert!((played[0].points[0].value - 0.5).abs() < 1e-3);
        assert!(!played[1].trim);
        assert_eq!(played[1].points[0].value, 0.75, "over the strip's pan");
    }

    /// **A coalesce writes the fold into the main curve** and the trim is
    /// gone, in one edit.
    #[test]
    fn a_coalesce_folds_the_trim_and_takes_it_away() {
        let mut track = Track::new(NodeId(10), NodeId(11));
        track.automation = vec![
            curve(1, "gain", false, &[(0.0, 1.0), (4.0, 1.0)]),
            curve(2, "gain", true, &[(0.0, 0.0), (4.0, -6.0206)]),
        ];
        let m = Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        };
        let intents = coalesce(&m, NodeId(2)).unwrap();
        let MultitrackIntent::SetTracks { tracks } = &intents[0] else {
            panic!("the tracks stated");
        };
        assert_eq!(tracks[0].automation.len(), 1);
        let main = &tracks[0].automation[0];
        assert!((value_at(&main.points, Second(4.0)) - 0.5).abs() < 1e-3);
        assert!(coalesce(&m, NodeId(1)).is_err(), "only a trim coalesces");
    }
}
