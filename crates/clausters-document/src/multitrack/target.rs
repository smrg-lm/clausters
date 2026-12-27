//! **What a curve of the multitrack drives**: an owner and a port.
//!
//! A curve hangs from a track or a region ([`Automation`]), and what it moves
//! is a port of a node of that holder's: its strip's `gain`, `pan`, `width`
//! or `mute`, and later a send's or an effect's. So a target is two names,
//! the **owner** inside the holder (none for its strip; `send/0`, `fx/1` for
//! what the holder will hold) and the **port** on it, written in the curve's
//! target as `{"port": "pan"}` or `{"owner": "send/0", "port": "gain"}`. A
//! file that says `{"port": "gain"}`, as every multitrack written before this
//! did, names the strip's gain, and reads as the same target.
//!
//! What a port's values are is the strip's table
//! (`clausters_core::graphs::mixer::ports`), and this module holds the one
//! rule the document keeps about it: **a toggle or a stepped port's curve
//! only steps** ([`check`]), and a value written between its steps snaps to
//! one ([`snapped`]).

use clausters_core::graphs::mixer::{
    self,
    ports::{self, Port},
};
use serde_json::{Map, Value};

use crate::NodeId;
use crate::multitrack::edit::MultitrackIntent;
use crate::multitrack::{Automation, Multitrack, Region, Track};
use crate::{Opaque, Point, Second};

/// What a curve drives: a port of its holder's strip, or of a node the holder
/// holds.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CurveTarget {
    /// The node inside the holder, as a path (`send/0`, `fx/1`); `None` for
    /// the holder's own strip.
    pub owner: Option<String>,
    /// The port on it.
    pub port: String,
}

impl CurveTarget {
    /// The holder's own strip's `port`.
    pub fn strip(port: impl Into<String>) -> Self {
        Self {
            owner: None,
            port: port.into(),
        }
    }

    /// **What a curve's target says**, or `None` for one that names no port:
    /// a sequence's `{"cc": 7}`, an opaque table nobody here reads.
    pub fn read(target: &Opaque) -> Option<Self> {
        let port = target.0.get("port")?.as_str()?.to_string();
        let owner = target
            .0
            .get("owner")
            .and_then(Value::as_str)
            .filter(|owner| !owner.is_empty())
            .map(str::to_string);
        Some(Self { owner, port })
    }

    /// The target as a curve holds it: `{"port": ...}`, and `"owner"` only
    /// where it is not the strip.
    pub fn write(&self) -> Opaque {
        let mut out = Map::new();
        if let Some(owner) = &self.owner {
            out.insert("owner".into(), Value::from(owner.clone()));
        }
        out.insert("port".into(), Value::from(self.port.clone()));
        Opaque(Value::Object(out))
    }

    /// **What the port is**, out of the strip's table: `None` for a port the
    /// strip has not, and for any owner but the strip, whose ports are not
    /// written yet.
    pub fn port(&self) -> Option<&'static Port> {
        if self.owner.is_some() {
            return None;
        }
        ports::strip_port(&self.port)
    }
}

/// The port a curve drives, when its target names one of the strip's.
pub fn port_of<T: crate::timebase::Axis>(automation: &Automation<T>) -> Option<&'static Port> {
    CurveTarget::read(&automation.target)?.port()
}

/// **The values a curve's parameter takes**, and so what its segments may be:
/// a port of the strip's by the strip's table, and a control of an effect's
/// that has steps (a switch, a list) by what the curve keeps of its def's
/// ([`ControlFacts::step`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Takes {
    /// What the port takes.
    Port(&'static Port),
    /// Every `step` from `min` to `max`, and nothing between.
    Steps {
        /// The lowest.
        min: f64,
        /// The highest.
        max: f64,
        /// From each to the next.
        step: f64,
    },
}

impl Takes {
    /// Whether it has values between any two of its own.
    pub fn continuous(&self) -> bool {
        matches!(self, Self::Port(port) if port.domain == ports::Domain::Continuous)
    }

    /// Whether a segment may have `shape`: any on a continuous parameter,
    /// and one that jumps on the others ([`Port::admits_shape`]).
    pub fn admits_shape(&self, shape: i32) -> bool {
        match self {
            Self::Port(port) => port.admits_shape(shape),
            Self::Steps { .. } => STEPS.admits_shape(shape),
        }
    }

    /// The shape of a segment nobody chose ([`Port::default_shape`]).
    pub fn default_shape(&self) -> i32 {
        match self {
            Self::Port(port) => port.default_shape(),
            Self::Steps { .. } => STEPS.default_shape(),
        }
    }

    /// `value` as the parameter takes it ([`Port::snap`]): the nearest step,
    /// and itself where it is one but for a control's single precision.
    pub fn snap(&self, value: f64) -> f64 {
        match self {
            Self::Port(port) => port.snap(value),
            Self::Steps { min, max, step } => {
                let near = (min + ((value - min) / step).round() * step).clamp(*min, *max);
                match (near - value).abs() < step * 1e-3 {
                    true => value,
                    false => near,
                }
            }
        }
    }
}

/// How a control with steps is drawn over: as a stepped port of the strip's.
const STEPS: Port = Port {
    name: "",
    domain: ports::Domain::Stepped,
    unit: "",
    min: 0.0,
    max: 1.0,
    initial: 0.0,
    values: &[],
};

/// What the parameter `automation` drives takes, where it is known: `None`
/// for a control of an effect's with no steps, which takes any value.
pub fn takes<T: crate::timebase::Axis>(automation: &Automation<T>) -> Option<Takes> {
    if let Some(port) = port_of(automation) {
        return Some(Takes::Port(port));
    }
    let of = |key: &str| automation.target.0.get(key).and_then(Value::as_f64);
    let (min, max, step) = (of("min")?, of("max")?, of("step")?);
    (step > 0.0 && max > min).then_some(Takes::Steps { min, max, step })
}

/// The shape of the segment `point` starts, as a point carries it: `shape`
/// in its data, and linear where it states none.
fn shape_of<T: crate::timebase::Axis>(point: &Point<T>) -> i32 {
    point
        .data
        .0
        .get("shape")
        .and_then(Value::as_f64)
        .map_or(clausters_core::math::envshape::SHAPE_LINEAR, |s| s as i32)
}

/// **Why `points` cannot be a curve of `port`**, or `None` when they can: a
/// segment of a shape the port does not take. The last point starts no
/// segment, so its shape is nobody's.
fn refusal(port: &Takes, points: &[Point<Second>]) -> Option<&'static str> {
    let starts = points.len().saturating_sub(1);
    points[..starts]
        .iter()
        .any(|point| !port.admits_shape(shape_of(point)))
        .then_some("a curve of a toggle or a stepped port only steps")
}

/// **The points as the port takes them**, when any value moved: each snapped
/// to the parameter's values ([`Takes::snap`]). `None` when every value was one.
pub fn snapped(port: &Takes, points: &[Point<Second>]) -> Option<Vec<Point<Second>>> {
    let moved = points.iter().any(|p| port.snap(p.value) != p.value);
    moved.then(|| {
        points
            .iter()
            .map(|p| Point {
                value: port.snap(p.value),
                ..p.clone()
            })
            .collect()
    })
}

/// **The points with every segment in a shape the port takes**: on a toggle
/// or a stepped port, a point whose segment would ramp is given the port's
/// own shape ([`Takes::default_shape`], a hold). What a verb that cuts a
/// curve (`super::area`) writes its new points with, since a cut point says
/// no shape and would read as a ramp. Unchanged on a continuous port.
pub fn conformed(port: &Takes, points: &mut [Point<Second>]) {
    for point in points.iter_mut() {
        if port.admits_shape(shape_of(point)) {
            continue;
        }
        let mut data = match point.data.0.take() {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        data.insert("shape".into(), Value::from(port.default_shape()));
        point.data = Opaque(Value::Object(data));
    }
}

/// **Whether an intent writes a curve its port refuses**: a ramp on a toggle
/// or a stepped port, or (written whole, by a script) a value off its steps.
///
/// Checked before an intent applies, as its ids are (`ids::check`). Only the
/// curves the intent *changes* are read, so a multitrack an older build wrote
/// with a ramp on a mute still takes every other edit; it is the new ramp that
/// is refused. A curve's points alone ([`MultitrackIntent::SetAutomation`])
/// are refused for a ramp and snapped for a value, which is what a hand
/// dragging a point between the steps meant.
pub fn check(multitrack: &Multitrack, intent: &MultitrackIntent) -> Result<(), &'static str> {
    let changed = |curve: &Automation<Second>| multitrack.automation(curve.id) != Some(curve);
    let whole = |curve: &Automation<Second>| -> Result<(), &'static str> {
        let Some(port) = takes(curve).filter(|_| changed(curve)) else {
            return Ok(());
        };
        if let Some(reason) = refusal(&port, &curve.points) {
            return Err(reason);
        }
        if snapped(&port, &curve.points).is_some() {
            return Err("a curve of a toggle or a stepped port takes only its values");
        }
        Ok(())
    };
    match intent {
        MultitrackIntent::SetTracks { tracks } => tracks
            .iter()
            .flat_map(|track| &track.automation)
            .try_for_each(whole),
        MultitrackIntent::SetTakeLane { regions, .. } => regions
            .iter()
            .flat_map(|region| &region.automation)
            .try_for_each(whole),
        MultitrackIntent::SetAutomation { automation, points } => {
            let port = multitrack.automation(*automation).and_then(takes);
            match port.and_then(|port| refusal(&port, points)) {
                Some(reason) => Err(reason),
                None => Ok(()),
            }
        }
        _ => Ok(()),
    }
}

/// **What an effect's def says of a control**, which only the catalog knows:
/// what whoever asks for a curve over it hands to the curve.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ControlFacts {
    /// The value its def leaves it at.
    pub value: f64,
    /// **The range it is drawn over**, lowest first. The curve keeps it in
    /// its target, so its lane needs no catalog to draw it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<(f64, f64)>,
    /// **Whether that range turns exponentially**, a frequency's: the curve
    /// keeps it beside the range, and its lane is drawn as its control turns.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exp: bool,
    /// **From each value it takes to the next**, for a control that has none
    /// between, a switch or a list: the curve keeps it beside the range and
    /// goes in steps ([`Takes`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    /// What a person reads for it, its effect's name with it: two effects
    /// may both have a `freq`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ControlFacts {
    /// The facts as a gesture states them: an object, or its value alone.
    pub fn read(said: &Value) -> Option<Self> {
        match said.as_f64() {
            Some(value) => Some(Self {
                value,
                range: None,
                exp: false,
                step: None,
                name: None,
            }),
            None => serde_json::from_value(said.clone()).ok(),
        }
    }

    /// Writes what `made`, a curve over the control, keeps of them.
    pub fn told(&self, made: &mut Automation<Second>) {
        if let (Some((min, max)), Some(target)) = (self.range, made.target.0.as_object_mut()) {
            target.insert("min".into(), Value::from(min));
            target.insert("max".into(), Value::from(max));
            if self.exp {
                target.insert("warp".into(), Value::from("exp"));
            }
            if let Some(step) = self.step {
                target.insert("step".into(), Value::from(step));
            }
        }
        if self.name.is_some() {
            made.name.clone_from(&self.name);
        }
    }
}

/// **A curve over `target` with no points yet**, shown, named after its
/// port: what a hand or a script asking for a parameter's curve gets. It
/// drives nothing ([`Multitrack::curve_of`] asks for points), so the
/// parameter's own value is what is heard and its controls stay the
/// hand's; its lane draws that value as a resting line ([`resting_line`]),
/// and the first point put on the lane starts the automation.
pub fn blank_curve(id: crate::NodeId, target: &CurveTarget) -> Automation<Second> {
    let mut made = Automation::new(id, target.write());
    made.name = Some(target.port.clone());
    made.visible = true;
    made
}

/// **The line a curve with no points is drawn as**: flat at `value` from
/// `0` to `span`, its first segment of the port's shape
/// ([`Takes::default_shape`], so a mute's is a step) or linear for an
/// effect's control with no steps. A hand that moves it, or puts a point on it, writes
/// its points into the curve.
pub fn resting_line(takes: Option<Takes>, value: f64, span: f64) -> Vec<Point<Second>> {
    let linear = clausters_core::math::envshape::SHAPE_LINEAR;
    let shape = takes.map_or(linear, |takes| takes.default_shape());
    vec![
        Point {
            at: Second(0.0),
            value,
            data: if shape == linear {
                Opaque::none()
            } else {
                Opaque(serde_json::json!({ "shape": shape }))
            },
        },
        Point {
            at: Second(span.max(f64::MIN_POSITIVE)),
            value,
            data: Opaque::none(),
        },
    ]
}

/// **How far a track's curve reaches**: the end of the last region on any
/// track, and a second where nothing is placed, so a line over an empty
/// multitrack is still a line.
pub fn track_span(multitrack: &Multitrack) -> f64 {
    multitrack
        .tracks
        .iter()
        .flat_map(|t| &t.take_lanes)
        .flat_map(|lane| &lane.regions)
        .map(|region| region.end().0)
        .fold(1.0f64, f64::max)
}

/// **The value `port` of a track's strip stands at now**: the track's own
/// field for a port it has one for, the table's initial value otherwise.
pub fn track_value(track: &Track, port: &Port) -> f64 {
    match port.name {
        mixer::GAIN => super::picture::level_of(track),
        mixer::PAN => track.pan,
        mixer::WIDTH => track.width,
        mixer::MUTE => f64::from(u8::from(track.muted)),
        _ => port.initial,
    }
}

/// **The value `port` of a region's strip stands at now**, as
/// [`track_value`] reads a track's.
pub fn region_value(region: &Region, port: &Port) -> f64 {
    match port.name {
        mixer::GAIN => region.level,
        mixer::PAN => region.pan,
        mixer::MUTE => f64::from(u8::from(region.muted)),
        _ => port.initial,
    }
}

/// **The value the parameter a curve targets stands at without it**: a
/// port of the holder's strip by [`track_value`] or [`region_value`], a
/// control of one of its effects by the value the effect holds. `None`
/// for a target that names neither, or a control the effect holds no
/// value of.
pub(super) fn resting(
    target: &CurveTarget,
    strip: impl Fn(&Port) -> f64,
    effects: &[super::Effect],
) -> Option<f64> {
    match &target.owner {
        None => ports::strip_port(&target.port).map(strip),
        Some(owner) => {
            let effect = super::effects::effect_of(owner)?;
            let effect = effects.iter().find(|e| e.id == effect)?;
            effect.values.get(&target.port).copied()
        }
    }
}

/// **A track's curve as it is drawn**: its points, or its resting line
/// where it has none.
pub fn track_points(
    multitrack: &Multitrack,
    track: &Track,
    curve: &Automation<Second>,
) -> Option<Vec<Point<Second>>> {
    if !curve.points.is_empty() {
        return None;
    }
    let target = CurveTarget::read(&curve.target)?;
    let value = resting(
        &target,
        |port| track_value(track, port),
        super::effects::named_among(track, &target),
    )?;
    Some(resting_line(takes(curve), value, track_span(multitrack)))
}

/// **A region's curve as it is drawn**: its resting line where it has no
/// points, across the region.
pub fn region_points(region: &Region, curve: &Automation<Second>) -> Option<Vec<Point<Second>>> {
    if !curve.points.is_empty() {
        return None;
    }
    let target = CurveTarget::read(&curve.target)?;
    let value = resting(&target, |port| region_value(region, port), &region.effects)?;
    Some(resting_line(takes(curve), value, region.length.0))
}

/// **The edit that gives `owner` a curve over its strip's `port`**: a track's
/// across the multitrack, a region's across the region, flat at the value the
/// port stands at now (the track's or the region's own field, the table's
/// initial value where it has none). Where the owner has a curve over that
/// port already, the edit only shows it: one curve per port.
///
/// A port written `fx/<id>/<control>` is a control of the effect `id` of
/// the owner's chain: its curve stands at the effect's value of it, or at
/// the def's where the effect leaves it there, which `control` says with the
/// rest only the catalog knows of it ([`ControlFacts`]).
///
/// `None` for an owner the multitrack does not hold, a port the strip has
/// not, an effect the owner's chain has not or a control with no value to
/// stand at, and a curve already shown. The one door for a hand's menu and a
/// script's verb, so the two make the same curve.
pub fn add_curve(
    multitrack: &Multitrack,
    owner: crate::NodeId,
    port: &str,
    control: Option<&ControlFacts>,
) -> Option<MultitrackIntent> {
    if let Some((effect, name)) = port.strip_prefix("fx/").and_then(|p| p.split_once('/')) {
        return add_effect_curve(multitrack, owner, effect.parse().ok()?, name, control);
    }
    let port = ports::strip_port(port)?;
    let driving = |curves: &[Automation<Second>]| {
        curves
            .iter()
            .find(|curve| CurveTarget::read(&curve.target) == Some(CurveTarget::strip(port.name)))
            .map(|curve| (curve.id, curve.visible))
    };
    let shown = |(automation, visible): (crate::NodeId, bool)| {
        (!visible).then_some(MultitrackIntent::ShowAutomation {
            automation,
            visible: true,
        })
    };
    let id = crate::NodeId(super::picture::fresh_id(multitrack));
    if let Some(track) = multitrack.track(owner) {
        if let Some(held) = driving(&track.automation) {
            return shown(held);
        }
        let mut tracks = multitrack.tracks.clone();
        let held = tracks.iter_mut().find(|t| t.id == owner)?;
        held.automation
            .push(blank_curve(id, &CurveTarget::strip(port.name)));
        return Some(MultitrackIntent::SetTracks { tracks });
    }
    let (_, lane, region) = multitrack.locate(owner)?;
    if let Some(held) = driving(&region.automation) {
        return shown(held);
    }
    let mut regions = lane.regions.clone();
    let held = regions.iter_mut().find(|r| r.id == owner)?;
    held.automation
        .push(blank_curve(id, &CurveTarget::strip(port.name)));
    Some(MultitrackIntent::SetTakeLane {
        take_lane: lane.id,
        regions,
    })
}

/// **The edit that gives `owner` a curve over `control` of its effect
/// `effect`**, with no points, across the multitrack for a track and
/// across the region for a region; where the owner has one already, the
/// edit only shows it. Where the effect leaves the control at the def's
/// value, the edit writes that value, which `facts` says, into the effect, so
/// the curve's resting line has a value to stand at and nothing heard
/// changes.
fn add_effect_curve(
    multitrack: &Multitrack,
    owner: crate::NodeId,
    effect: u64,
    control: &str,
    facts: Option<&ControlFacts>,
) -> Option<MultitrackIntent> {
    let target = CurveTarget {
        owner: Some(super::effects::owner_path(effect)),
        port: control.to_string(),
    };
    let held = |curves: &[Automation<Second>]| {
        curves
            .iter()
            .find(|curve| CurveTarget::read(&curve.target).as_ref() == Some(&target))
            .map(|curve| {
                (!curve.visible).then_some(MultitrackIntent::ShowAutomation {
                    automation: curve.id,
                    visible: true,
                })
            })
    };
    // the control's value, written where the effect left it at the def's
    let valued = |chain: &mut [super::Effect]| -> Option<()> {
        let effect = chain.iter_mut().find(|e| e.id == effect)?;
        if !effect.values.contains_key(control) {
            effect.values.insert(control.to_string(), facts?.value);
        }
        Some(())
    };
    let id = crate::NodeId(super::picture::fresh_id(multitrack));
    let mut curve = blank_curve(id, &target);
    if let Some(facts) = facts {
        facts.told(&mut curve);
    }
    if let Some(track) = multitrack.track(owner) {
        if let Some(shown) = held(&track.automation) {
            return shown;
        }
        let mut tracks = multitrack.tracks.clone();
        let made = tracks.iter_mut().find(|t| t.id == owner)?;
        valued(if effect == super::effects::INSTRUMENT {
            made.instrument.as_mut_slice()
        } else {
            &mut made.effects
        })?;
        made.automation.push(curve);
        return Some(MultitrackIntent::SetTracks { tracks });
    }
    let (_, lane, region) = multitrack.locate(owner)?;
    if let Some(shown) = held(&region.automation) {
        return shown;
    }
    let mut regions = lane.regions.clone();
    let made = regions.iter_mut().find(|r| r.id == owner)?;
    valued(&mut made.effects)?;
    made.automation.push(curve);
    Some(MultitrackIntent::SetTakeLane {
        take_lane: lane.id,
        regions,
    })
}

/// **Every curve of `multitrack` whose id is in `ids`, turned on or off**
/// (`Automation::enabled`): a track's, a box's or the master's. A curve
/// that is off stays where it is, drawn and edited, and drives nothing:
/// what it targets plays its own value. `enabled` `None` gives each the
/// other state of the first named. One edit of the tracks and one of the
/// master, each only where something moved; an error names an id that is
/// no curve.
pub fn curves_enabled(
    multitrack: &Multitrack,
    ids: &[NodeId],
    enabled: Option<bool>,
) -> Result<Vec<MultitrackIntent>, String> {
    let first = ids
        .first()
        .and_then(|id| curve_anywhere(multitrack, *id))
        .ok_or("no curve is named")?;
    let to = enabled.unwrap_or(!first.enabled);
    edited_curves(multitrack, ids, |curves| {
        for curve in curves.iter_mut().filter(|c| ids.contains(&c.id)) {
            curve.enabled = to;
        }
    })
}

/// **Every curve of `multitrack` whose id is in `ids`, removed**, with its
/// points and its regions: a track's, a box's or the master's. What it
/// targeted plays its own value again. One edit of the tracks and one of
/// the master, each only where something went; an error names an id that
/// is no curve.
pub fn curves_removed(
    multitrack: &Multitrack,
    ids: &[NodeId],
) -> Result<Vec<MultitrackIntent>, String> {
    edited_curves(multitrack, ids, |curves| {
        curves.retain(|c| !ids.contains(&c.id))
    })
}

/// The curve with id `id`, on a track, a box or the master.
fn curve_anywhere(multitrack: &Multitrack, id: NodeId) -> Option<&Automation<Second>> {
    multitrack
        .automation(id)
        .or_else(|| multitrack.master.automation.iter().find(|c| c.id == id))
}

/// **`edit` applied to every list of curves in `multitrack`**: each
/// track's, each box's and the master's, as the edits that state what
/// moved, after checking every id names a curve.
fn edited_curves(
    multitrack: &Multitrack,
    ids: &[NodeId],
    edit: impl Fn(&mut Vec<Automation<Second>>),
) -> Result<Vec<MultitrackIntent>, String> {
    if ids.is_empty() {
        return Err("no curve is named".into());
    }
    if let Some(id) = ids
        .iter()
        .find(|id| curve_anywhere(multitrack, **id).is_none())
    {
        return Err(format!("no curve {}", id.0));
    }
    let mut tracks = multitrack.tracks.clone();
    for track in &mut tracks {
        edit(&mut track.automation);
        for region in track
            .take_lanes
            .iter_mut()
            .flat_map(|lane| lane.regions.iter_mut())
        {
            edit(&mut region.automation);
        }
    }
    let mut master = multitrack.master.clone();
    edit(&mut master.automation);
    let mut out = Vec::new();
    if tracks != multitrack.tracks {
        out.push(MultitrackIntent::SetTracks { tracks });
    }
    if master != multitrack.master {
        out.push(MultitrackIntent::SetMaster { master });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {

    /// **A parameter finds the curve that drives it** by the target that
    /// curve names, on the holder that holds it; one with no points, one
    /// turned off and one over another port do not.
    #[test]
    fn a_parameter_finds_the_curve_that_drives_it() {
        let mut multitrack = Multitrack::default();
        let track = crate::multitrack::Track::new(NodeId(1), NodeId(2));
        multitrack.tracks.push(track);
        let mut curve = Automation::new(NodeId(5), CurveTarget::strip("gain").write());
        let gain = Parameter::strip(ChainOwner::Track(NodeId(1)), "gain");
        multitrack.tracks[0].automation.push(curve.clone());
        assert!(
            multitrack.curve_of(&gain).is_none(),
            "no points, nothing said"
        );
        curve.points = vec![Point {
            at: crate::Second(0.0),
            value: 0.5,
            data: crate::Opaque::none(),
        }];
        multitrack.tracks[0].automation = vec![curve.clone()];
        assert_eq!(multitrack.curve_of(&gain).map(|c| c.id), Some(NodeId(5)));
        let pan = Parameter::strip(ChainOwner::Track(NodeId(1)), "pan");
        assert!(multitrack.curve_of(&pan).is_none(), "another port");
        let master = Parameter::strip(ChainOwner::Master, "gain");
        assert!(multitrack.curve_of(&master).is_none(), "another holder");
        multitrack.tracks[0].automation[0].enabled = false;
        assert!(multitrack.curve_of(&gain).is_none(), "turned off");
        multitrack.tracks[0].automation[0].enabled = true;
        multitrack.tracks[0].automation_mode = Some(crate::multitrack::AutomationMode::Off);
        assert!(
            multitrack.curve_of(&gain).is_none(),
            "its track's automation off: the strip plays its own value"
        );
        let send = Parameter::send(NodeId(1), 2, "gain");
        assert_eq!(send.target.owner.as_deref(), Some("send/2"));
    }

    /// **A curve is turned off and on, and removed, wherever it is**: a
    /// track's, a box's and the master's, as one edit of the tracks and one
    /// of the master; an id that is no curve is refused.
    #[test]
    fn curves_are_turned_off_and_removed_wherever_they_are() {
        use crate::multitrack::{Region, Track};
        let point = |value: f64| Point {
            at: crate::Second(0.0),
            value,
            data: crate::Opaque::none(),
        };
        let curve = |id: u64| {
            let mut c = Automation::new(NodeId(id), CurveTarget::strip("gain").write());
            c.points = vec![point(0.5)];
            c
        };
        let mut multitrack = Multitrack::default();
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.automation.push(curve(10));
        let mut region = Region::new(
            NodeId(3),
            crate::Second(0.0),
            crate::Second(1.0),
            crate::multitrack::Content::Unknown(Value::Null),
        );
        region.automation.push(curve(11));
        track.take_lanes[0].regions.push(region);
        multitrack.tracks.push(track);
        multitrack.master.automation.push(curve(12));
        let apply_all = |m: &mut Multitrack, intents: Vec<MultitrackIntent>| {
            for intent in &intents {
                let _ = apply(m, intent, &Against::unstated(), &Rules::none());
            }
            intents.len()
        };

        let off = curves_enabled(&multitrack, &[NodeId(10), NodeId(11), NodeId(12)], None).unwrap();
        assert_eq!(
            apply_all(&mut multitrack, off),
            2,
            "the tracks and the master"
        );
        assert!(!multitrack.tracks[0].automation[0].enabled);
        assert!(!multitrack.tracks[0].take_lanes[0].regions[0].automation[0].enabled);
        assert!(!multitrack.master.automation[0].enabled);
        let gain = Parameter::strip(ChainOwner::Track(NodeId(1)), "gain");
        assert!(multitrack.curve_of(&gain).is_none(), "it drives nothing");
        let on = curves_enabled(&multitrack, &[NodeId(11)], Some(true)).unwrap();
        assert_eq!(apply_all(&mut multitrack, on), 1, "the master did not move");
        assert!(multitrack.tracks[0].take_lanes[0].regions[0].automation[0].enabled);

        let gone = curves_removed(&multitrack, &[NodeId(10), NodeId(12)]).unwrap();
        apply_all(&mut multitrack, gone);
        assert!(multitrack.tracks[0].automation.is_empty());
        assert!(multitrack.master.automation.is_empty());
        assert_eq!(
            multitrack.tracks[0].take_lanes[0].regions[0]
                .automation
                .len(),
            1
        );
        assert!(curves_removed(&multitrack, &[NodeId(10)]).is_err(), "gone");
        assert!(
            curves_enabled(&multitrack, &[], None).is_err(),
            "none named"
        );
    }

    use super::*;
    use crate::multitrack::effects::ChainOwner;
    use crate::multitrack::parameters::Parameter;
    use serde_json::json;

    #[test]
    fn an_old_gain_target_is_the_strip_s_gain() {
        let old = Opaque(json!({"port": "gain"}));
        let read = CurveTarget::read(&old).expect("a port");
        assert_eq!(read, CurveTarget::strip("gain"));
        assert_eq!(read.write(), old, "written back as it was");
        assert_eq!(read.port().map(|p| p.unit), Some("gain"));
    }

    #[test]
    fn an_owner_inside_the_holder_is_kept_and_has_no_strip_port() {
        let send = Opaque(json!({"owner": "send/0", "port": "gain"}));
        let read = CurveTarget::read(&send).expect("a port");
        assert_eq!(read.owner.as_deref(), Some("send/0"));
        assert_eq!(read.write(), send);
        assert!(read.port().is_none(), "a send's ports are not written yet");
        assert!(CurveTarget::read(&Opaque(json!({"cc": 7}))).is_none());
    }
    use crate::NodeId;
    use crate::intent::{Against, Rules};
    use crate::multitrack::Track;
    use crate::multitrack::edit::apply;

    fn point(at: f64, value: f64, shape: Option<i32>) -> Point<Second> {
        Point {
            at: Second(at),
            value,
            data: shape.map_or_else(Opaque::none, |s| Opaque(json!({"shape": s}))),
        }
    }

    /// A track 1 with a mute curve 10 that steps.
    fn muted() -> Multitrack {
        let mut track = Track::new(NodeId(1), NodeId(2));
        let mut curve = Automation::new(NodeId(10), Opaque(json!({"port": "mute"})));
        curve.points = vec![point(0.0, 0.0, Some(8)), point(1.0, 1.0, None)];
        track.automation.push(curve);
        let mut multitrack = Multitrack::new();
        multitrack.tracks = vec![track];
        multitrack
    }

    fn set(
        multitrack: &mut Multitrack,
        intent: MultitrackIntent,
    ) -> crate::intent::Outcome<MultitrackIntent> {
        apply(multitrack, &intent, &Against::unstated(), &Rules::none())
    }

    #[test]
    fn a_toggle_curve_refuses_a_ramp() {
        let mut multitrack = muted();
        let ramp = vec![point(0.0, 0.0, None), point(1.0, 1.0, None)];
        let outcome = set(
            &mut multitrack,
            MultitrackIntent::SetAutomation {
                automation: NodeId(10),
                points: ramp.clone(),
            },
        );
        assert!(!outcome.applied);
        // Written whole, as a script adds one, it is refused too.
        let mut tracks = multitrack.tracks.clone();
        tracks[0].automation[0].points = ramp;
        assert!(!set(&mut multitrack, MultitrackIntent::SetTracks { tracks }).applied);
    }

    #[test]
    fn a_toggle_curve_s_point_between_its_steps_snaps() {
        let mut multitrack = muted();
        let outcome = set(
            &mut multitrack,
            MultitrackIntent::SetAutomation {
                automation: NodeId(10),
                points: vec![point(0.0, 0.7, Some(8)), point(1.0, 0.1, None)],
            },
        );
        assert!(outcome.applied && outcome.reason.is_some(), "transformed");
        let values: Vec<f64> = multitrack.tracks[0].automation[0]
            .points
            .iter()
            .map(|p| p.value)
            .collect();
        assert_eq!(values, [1.0, 0.0]);
    }

    #[test]
    fn a_port_s_curve_is_added_blank_and_drawn_at_its_value_and_shown_once() {
        let mut multitrack = muted();
        multitrack.tracks[0].pan = -0.5;
        let intent = add_curve(&multitrack, NodeId(1), "pan", None).expect("a curve");
        assert!(set(&mut multitrack, intent).applied);
        let curve = &multitrack.tracks[0].automation[1];
        assert_eq!(
            CurveTarget::read(&curve.target),
            Some(CurveTarget::strip("pan"))
        );
        assert!(curve.visible && curve.points.is_empty(), "no points yet");
        let pan = Parameter::strip(
            crate::multitrack::effects::ChainOwner::Track(NodeId(1)),
            "pan",
        );
        assert!(multitrack.curve_of(&pan).is_none(), "it drives nothing");
        let drawn = drawn(&multitrack, curve.id);
        assert!(drawn.resting && drawn.points.len() == 2);
        assert!(
            drawn.points.iter().all(|p| p.value == -0.5),
            "the track's pan"
        );
        // Asked again, there is nothing to add and nothing to show.
        assert!(add_curve(&multitrack, NodeId(1), "pan", None).is_none());
        assert!(
            add_curve(&multitrack, NodeId(1), "volume", None).is_none(),
            "no such port"
        );
        // A mute's curve steps from the start, so it is admitted.
        let mut fresh = Multitrack::new();
        fresh.tracks = vec![Track::new(NodeId(1), NodeId(2))];
        let intent = add_curve(&fresh, NodeId(1), "mute", None).expect("a curve");
        assert!(set(&mut fresh, intent).applied);
    }

    /// The picture of the curve `id`, as its lane draws it.
    fn drawn(multitrack: &Multitrack, id: NodeId) -> crate::multitrack::picture::Curve {
        crate::multitrack::picture::curves(multitrack)
            .into_iter()
            .chain(crate::multitrack::picture::layers(multitrack))
            .find(|c| c.automation == id)
            .expect("drawn")
    }

    /// **A control of an effect is a curve target**: drawn at the effect's
    /// value of it, or at the def's where the effect leaves it there, and
    /// none for an effect the chain has not or a value nobody gives.
    #[test]
    fn an_effect_s_control_gets_a_curve_at_its_value() {
        let mut multitrack = muted();
        let mut effect = crate::multitrack::Effect::new(2, "darken");
        effect.values.insert("freq".into(), 600.0);
        multitrack.tracks[0].effects.push(effect);
        let intent = add_curve(&multitrack, NodeId(1), "fx/2/freq", None).expect("a curve");
        assert!(set(&mut multitrack, intent).applied);
        let curve = multitrack.tracks[0].automation.last().expect("added");
        assert_eq!(
            CurveTarget::read(&curve.target),
            Some(CurveTarget {
                owner: Some("fx/2".into()),
                port: "freq".into()
            })
        );
        assert!(curve.visible && curve.points.is_empty());
        let id = curve.id;
        assert!(
            drawn(&multitrack, id)
                .points
                .iter()
                .all(|p| p.value == 600.0)
        );
        assert!(add_curve(&multitrack, NodeId(1), "fx/2/freq", None).is_none());
        // the def's value, which only the caller knows, kept in the effect
        assert!(add_curve(&multitrack, NodeId(1), "fx/2/q", None).is_none());
        let mut facts = ControlFacts {
            value: 0.7,
            range: Some((0.1, 10.0)),
            exp: true,
            step: None,
            name: Some("darken q".into()),
        };
        let intent = add_curve(&multitrack, NodeId(1), "fx/2/q", Some(&facts)).expect("a curve");
        assert!(set(&mut multitrack, intent).applied);
        assert_eq!(multitrack.tracks[0].effects[0].values.get("q"), Some(&0.7));
        let q = multitrack.tracks[0].automation.last().expect("added");
        // with its range and its name, which leave what it targets as it is
        assert_eq!(q.name.as_deref(), Some("darken q"));
        assert_eq!(q.target.0["min"], 0.1);
        assert_eq!(q.target.0["max"], 10.0);
        let q = q.id;
        assert!(add_curve(&multitrack, NodeId(1), "fx/2/q", Some(&facts)).is_none());
        facts.range = None;
        assert!(drawn(&multitrack, q).points.iter().all(|p| p.value == 0.7));
        assert!(add_curve(&multitrack, NodeId(1), "fx/9/q", Some(&facts)).is_none());

        // the track's instrument is one more, and goes with its curves
        assert!(add_curve(&multitrack, NodeId(1), "fx/0/cutoff", Some(&facts)).is_none());
        let lead = crate::multitrack::Effect::new(0, "lead");
        multitrack.tracks[0].instrument = Some(lead);
        let intent = add_curve(&multitrack, NodeId(1), "fx/0/cutoff", Some(&facts));
        assert!(set(&mut multitrack, intent.expect("a curve")).applied);
        let cutoff = multitrack.tracks[0].automation.last().expect("added").id;
        let line = drawn(&multitrack, cutoff).points;
        assert!(line.iter().all(|p| p.value == 0.7));
        let mut tracks = multitrack.tracks.clone();
        tracks[0].instrument = Some(crate::multitrack::Effect::new(0, "pad"));
        assert!(set(&mut multitrack, MultitrackIntent::SetTracks { tracks }).applied);
        assert!(multitrack.automation(cutoff).is_none());
        assert!(multitrack.automation(q).is_some(), "the effect's stays");
    }

    /// A ramp an older build wrote is not this edit's: the other tracks'
    /// edits still apply over it.
    #[test]
    fn an_old_ramp_does_not_block_other_edits() {
        let mut multitrack = muted();
        multitrack.tracks[0].automation[0].points[0].data = Opaque::none();
        let mut tracks = multitrack.tracks.clone();
        tracks[0].pan = -0.5;
        assert!(set(&mut multitrack, MultitrackIntent::SetTracks { tracks }).applied);
        assert_eq!(multitrack.tracks[0].pan, -0.5);
    }

    /// **A list's or a switch's curve goes in steps**, as a mute's: at rest,
    /// as a hand moves a point of it, and never by a ramp.
    #[test]
    fn a_curve_of_a_control_with_steps_only_steps() {
        let mut multitrack = muted();
        let facts = ControlFacts {
            value: 0.0,
            range: Some((0.0, 1.0)),
            exp: false,
            step: Some(1.0 / 3.0),
            name: None,
        };
        multitrack.tracks[0].effects = vec![crate::multitrack::Effect::new(2, "darken")];
        let intent = add_curve(&multitrack, NodeId(1), "fx/2/mode", Some(&facts)).unwrap();
        assert!(set(&mut multitrack, intent).applied);
        let curve = multitrack.tracks[0].automation.last().unwrap().clone();
        let taken = takes(&curve).expect("its steps");
        assert!(!super::super::trims::admits(Some(taken)));
        let resting = track_points(&multitrack, &multitrack.tracks[0], &curve).unwrap();
        assert!(taken.admits_shape(shape_of(&resting[0])));

        let points = |shape: i32, value: f64| {
            let data = Opaque(serde_json::json!({ "shape": shape }));
            let point = |at, value, data| Point {
                at: Second(at),
                value,
                data,
            };
            MultitrackIntent::SetAutomation {
                automation: curve.id,
                points: vec![point(0.0, 0.0, data), point(1.0, value, Opaque::none())],
            }
        };
        let hold = taken.default_shape();
        let ramp = clausters_core::math::envshape::SHAPE_LINEAR;
        assert!(check(&multitrack, &points(ramp, 1.0)).is_err());
        assert!(set(&mut multitrack, points(hold, 0.6)).applied);
        let kept = multitrack.automation(curve.id).unwrap().points[1].value;
        assert_eq!(kept, 2.0 / 3.0);
        // a control's own single precision is one of its steps
        let single = f64::from(2.0f32 / 3.0);
        assert_eq!(taken.snap(single), single);
    }
}
