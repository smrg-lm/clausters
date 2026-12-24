//! **A parameter of the multitrack, by its name**, and the one small edit that
//! sets some.
//!
//! A fader moved, a send's level, a control of an effect are one number each,
//! and everything that writes one (a hand, a script, a plugin's own editor, a
//! snapshot recalled) states it as [`MultitrackIntent::SetParameters`]: the
//! parameters by name, each with its value. Stating the tracks whole is for
//! what changes the list.
//!
//! **The name is a text** ([`Parameter`]'s `Display` and `FromStr`), the same
//! in a file, on the wire and in a script: the holder, the node it holds when
//! the port is not its strip's, and the port.
//!
//! ```text
//! track/10/gain          track/10/send/2/gain      track/10/fx/1/freq
//! master/pan             region/7/mute             region/7/fx/3/room
//! ```
//!
//! An effect's control may hold **no value**, being at its def's default, so
//! what is stated for one may be none; every other parameter has one.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use clausters_core::graphs::mixer::{self, ports};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::edit::MultitrackIntent;
use super::effects::{ChainOwner, effect_of, owner_path};
use super::links::{LinkSet, MixLink, propagate_sets};
use super::routing::{send_of, send_path};
use super::target::{self, CurveTarget};
use super::{Automation, AutomationMode, Effect, Multitrack, Region, Track};
use crate::NodeId;
use crate::intent::Outcome;
use crate::timebase::Second;

/// **Parameters, each with its value**: `None` for an effect's control at its
/// def's default.
pub type Values = BTreeMap<Parameter, Option<f64>>;

/// **A parameter of the multitrack**: one port of one object -- a track's
/// volume, a send's level, the master's pan, an effect's control in any
/// chain -- named as a curve over it names it: the holder, and the target
/// on it.
///
/// It is **one value with many views and many writers**: a knob, a slider,
/// a header's dial, a curve in a lane, a control of a def's own interface,
/// a plugin's own editor show it; a hand on any of them, a script, a
/// plugin's editor and its curve write it. Each names the parameter and
/// none names another, which is what keeps them together, and what lets a
/// new holder, view or writer be added without touching the rest.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Parameter {
    /// The object whose port it is: a track, a region or the master.
    pub holder: ChainOwner,
    /// The port, on the holder's strip or on a node it holds (`fx/<id>`,
    /// `send/<id>`).
    pub target: CurveTarget,
}

impl Parameter {
    /// **`port` of `holder`'s own strip**: a track's volume, the master's pan.
    pub fn strip(holder: ChainOwner, port: impl Into<String>) -> Self {
        Self {
            holder,
            target: CurveTarget::strip(port),
        }
    }

    /// **`port` of effect `effect` in `holder`'s chain**.
    pub fn effect(holder: ChainOwner, effect: u64, port: impl Into<String>) -> Self {
        Self {
            holder,
            target: CurveTarget {
                owner: Some(owner_path(effect)),
                port: port.into(),
            },
        }
    }

    /// **`port` of send `send` of track `track`**.
    pub fn send(track: NodeId, send: u64, port: impl Into<String>) -> Self {
        Self {
            holder: ChainOwner::Track(track),
            target: CurveTarget {
                owner: Some(send_path(send)),
                port: port.into(),
            },
        }
    }
}

impl fmt::Display for Parameter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.holder {
            ChainOwner::Track(id) => write!(f, "track/{}/", id.0)?,
            ChainOwner::Region(id) => write!(f, "region/{}/", id.0)?,
            ChainOwner::Master => write!(f, "master/")?,
            ChainOwner::Processes(id) => write!(f, "processes/{}/", id.0)?,
        }
        if let Some(owner) = &self.target.owner {
            write!(f, "{owner}/")?;
        }
        f.write_str(&self.target.port)
    }
}

impl FromStr for Parameter {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let read = || -> Option<Self> {
            let (kind, left) = text.split_once('/')?;
            let id = |left: &'_ str| -> Option<(NodeId, usize)> {
                let (id, _) = left.split_once('/')?;
                Some((NodeId(id.parse().ok()?), id.len() + 1))
            };
            let (holder, left) = match kind {
                "master" => (ChainOwner::Master, left),
                "track" => id(left).map(|(id, at)| (ChainOwner::Track(id), &left[at..]))?,
                "region" => id(left).map(|(id, at)| (ChainOwner::Region(id), &left[at..]))?,
                "processes" => id(left).map(|(id, at)| (ChainOwner::Processes(id), &left[at..]))?,
                _ => return None,
            };
            // the node it holds is two steps, and what is left is the port,
            // whose name is its def's and may have a step in it
            let held = |node: &str| -> Option<usize> {
                let left = left.strip_prefix(node)?.strip_prefix('/')?;
                let (id, _) = left.split_once('/')?;
                id.parse::<u64>().ok()?;
                Some(node.len() + 1 + id.len())
            };
            let (owner, port) = match held("fx").or_else(|| held("send")) {
                Some(at) => (Some(left[..at].to_string()), &left[at + 1..]),
                None => (None, left),
            };
            (!port.is_empty()).then(|| Self {
                holder,
                target: CurveTarget {
                    owner,
                    port: port.to_string(),
                },
            })
        };
        read().ok_or_else(|| format!("{text:?} names no parameter"))
    }
}

impl Serialize for Parameter {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Parameter {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

impl Multitrack {
    /// **The curves `holder` holds**, or `None` when it names nothing here.
    pub fn automation_of(&self, holder: ChainOwner) -> Option<&Vec<Automation<Second>>> {
        match holder {
            ChainOwner::Track(id) => self.track(id).map(|t| &t.automation),
            ChainOwner::Region(id) => self.locate(id).map(|(_, _, r)| &r.automation),
            ChainOwner::Master => Some(&self.master.automation),
            ChainOwner::Processes(_) => None,
        }
    }

    /// **The curve that drives `parameter`**: the one of its holder's whose
    /// target is the parameter's, when it is on and has points to say
    /// something; `None` when the parameter is its own value.
    pub fn curve_of(&self, parameter: &Parameter) -> Option<&Automation<Second>> {
        // **a track whose automation is off plays its strip's own values**
        // (`nodes`), so none of its curves drives anything
        if let ChainOwner::Track(id) = parameter.holder
            && self
                .track(id)
                .is_some_and(|t| t.automation_mode == Some(AutomationMode::Off))
        {
            return None;
        }
        self.automation_of(parameter.holder)?.iter().find(|curve| {
            curve.enabled
                && !curve.points.is_empty()
                && CurveTarget::read(&curve.target).as_ref() == Some(&parameter.target)
        })
    }

    /// **The value `parameter` holds itself**, whatever drives it: `None`
    /// where it names nothing here ([`holds`](Self::holds)), and for an
    /// effect's control at its def's default.
    pub fn value_of(&self, parameter: &Parameter) -> Option<f64> {
        let target = &parameter.target;
        match parameter.holder {
            ChainOwner::Track(id) => value_on(self.track(id)?, target),
            ChainOwner::Region(id) => {
                let (_, _, region) = self.locate(id)?;
                target::resting(target, |p| target::region_value(region, p), &region.effects)
            }
            ChainOwner::Master => {
                let master = &self.master;
                let strip = |port: &ports::Port| match port.name {
                    mixer::GAIN => master.level,
                    mixer::PAN => master.pan,
                    _ => port.initial,
                };
                target::resting(target, strip, &master.effects)
            }
            ChainOwner::Processes(_) => None,
        }
    }

    /// **Whether `parameter` names something here that can be set**: a port
    /// its holder keeps a value of, a send of the track, an effect of the
    /// chain (whose controls are its def's, which is not known here).
    pub fn holds(&self, parameter: &Parameter) -> bool {
        let target = &parameter.target;
        if let Some(owner) = &target.owner {
            return match (effect_of(owner), send_of(owner)) {
                (Some(effect), _) => {
                    self.chain_set(parameter.holder).is_some()
                        && self.effect(parameter.holder, effect).is_some()
                        && !target.port.is_empty()
                }
                _ => self.value_of(parameter).is_some(),
            };
        }
        let ports: &[&str] = match parameter.holder {
            ChainOwner::Track(_) => &[mixer::GAIN, mixer::PAN, mixer::WIDTH, mixer::MUTE],
            ChainOwner::Region(_) => &[mixer::GAIN, mixer::PAN, mixer::MUTE],
            ChainOwner::Master => &[mixer::GAIN, mixer::PAN],
            ChainOwner::Processes(_) => &[],
        };
        ports.contains(&target.port.as_str()) && self.value_of(parameter).is_some()
    }

    /// The chain `owner` holds that a hand sets: every one but a region's
    /// processes, which a render does.
    fn chain_set(&self, owner: ChainOwner) -> Option<&Vec<Effect>> {
        match owner {
            ChainOwner::Processes(_) => None,
            _ => self.chain(owner),
        }
    }

    /// Writes `value` where `parameter` holds it; nothing where it names
    /// nothing.
    fn write(&mut self, parameter: &Parameter, value: Option<f64>) {
        let target = &parameter.target;
        match parameter.holder {
            ChainOwner::Track(id) => {
                if let Some(track) = self.track_mut(id) {
                    write_track(track, target, value);
                }
            }
            holder if target.owner.is_some() => {
                if let Some(chain) = self.chain_mut(holder) {
                    write_effect(chain, target, value);
                }
            }
            ChainOwner::Region(id) => {
                if let (Some(region), Some(value)) = (super::regions::region_mut(self, id), value) {
                    write_region(region, &target.port, value);
                }
            }
            ChainOwner::Master => match (target.port.as_str(), value) {
                (mixer::GAIN, Some(value)) => self.master.level = value,
                (mixer::PAN, Some(value)) => self.master.pan = value,
                _ => {}
            },
            ChainOwner::Processes(_) => {}
        }
    }
}

/// A switch as a port's value: on is `1`.
fn switch(on: bool) -> f64 {
    f64::from(u8::from(on))
}

/// Whether `target` names a control of the track's instrument.
fn of_instrument(target: &CurveTarget) -> bool {
    target.owner.as_deref().and_then(effect_of) == Some(super::effects::INSTRUMENT)
}

/// The value `target` holds on `track`, as [`Multitrack::value_of`] reads it.
fn value_on(track: &Track, target: &CurveTarget) -> Option<f64> {
    let Some(send) = target.owner.as_deref().and_then(send_of) else {
        let effects = if of_instrument(target) {
            track.instrument.as_slice()
        } else {
            &track.effects
        };
        return target::resting(target, |p| target::track_value(track, p), effects);
    };
    let send = track.sends.iter().find(|s| s.id == send)?;
    match target.port.as_str() {
        mixer::GAIN => Some(send.level),
        mixer::PAN => Some(send.pan),
        mixer::MUTE => Some(switch(send.muted)),
        _ => None,
    }
}

fn write_track(track: &mut Track, target: &CurveTarget, value: Option<f64>) {
    if let Some(send) = target.owner.as_deref().and_then(send_of) {
        let (Some(send), Some(value)) = (track.sends.iter_mut().find(|s| s.id == send), value)
        else {
            return;
        };
        match target.port.as_str() {
            mixer::GAIN => send.level = value,
            mixer::PAN => send.pan = value,
            mixer::MUTE => send.muted = value != 0.0,
            _ => {}
        }
        return;
    }
    if target.owner.is_some() {
        let effects = if of_instrument(target) {
            track.instrument.as_mut_slice()
        } else {
            &mut track.effects
        };
        return write_effect(effects, target, value);
    }
    let Some(value) = value else {
        return;
    };
    match target.port.as_str() {
        mixer::GAIN => super::picture::set_level(track, value),
        mixer::PAN => track.pan = value,
        mixer::WIDTH => track.width = value,
        mixer::MUTE => track.muted = value != 0.0,
        _ => {}
    }
}

fn write_region(region: &mut Region, port: &str, value: f64) {
    match port {
        mixer::GAIN => region.level = value,
        mixer::PAN => region.pan = value,
        mixer::MUTE => region.muted = value != 0.0,
        _ => {}
    }
}

fn write_effect(chain: &mut [Effect], target: &CurveTarget, value: Option<f64>) {
    let effect = target.owner.as_deref().and_then(effect_of);
    let Some(effect) = chain.iter_mut().find(|e| Some(e.id) == effect) else {
        return;
    };
    match value {
        Some(value) => effect.values.insert(target.port.clone(), value),
        None => effect.values.remove(&target.port),
    };
}

/// **Why `parameter` cannot be set to `value`**, or `None` when it can: a
/// value is refused where its port has no such place, never moved to one.
fn refusal(multitrack: &Multitrack, parameter: &Parameter, value: Option<f64>) -> Option<String> {
    if !multitrack.holds(parameter) {
        return Some(format!("there is no {parameter}"));
    }
    let effect = parameter.target.owner.as_deref().and_then(effect_of);
    let Some(value) = value else {
        return effect
            .is_none()
            .then(|| format!("{parameter} always has a value"));
    };
    if !value.is_finite() {
        return Some(format!("{parameter} takes a number"));
    }
    if effect.is_some() {
        return None;
    }
    let takes = match parameter.target.port.as_str() {
        mixer::GAIN | mixer::WIDTH => (value < 0.0).then_some("zero or more"),
        mixer::PAN => (!(-1.0..=1.0).contains(&value)).then_some("a place from -1 to 1"),
        _ => (value != 0.0 && value != 1.0).then_some("0 or 1"),
    };
    takes.map(|takes| format!("{parameter} is {takes}"))
}

/// **Sets `values`**, all of them or none: one that names nothing, or a value
/// its port does not take, refuses the edit.
pub(super) fn set(multitrack: &mut Multitrack, values: &Values) -> Outcome<MultitrackIntent> {
    let stated = MultitrackIntent::SetParameters {
        values: values.clone(),
    };
    if let Some(reason) = values
        .iter()
        .find_map(|(parameter, value)| refusal(multitrack, parameter, *value))
    {
        return Outcome::refused(stated, reason);
    }
    let mut moved = false;
    for (parameter, value) in values {
        if multitrack.value_of(parameter) != *value {
            multitrack.write(parameter, *value);
            moved = true;
        }
    }
    if moved {
        Outcome::changed(stated)
    } else {
        Outcome::unchanged(stated)
    }
}

/// What `values` hold now, or `None` when one of them names nothing.
pub fn held(multitrack: &Multitrack, values: &Values) -> Option<Values> {
    values
        .keys()
        .map(|p| {
            multitrack
                .holds(p)
                .then(|| (p.clone(), multitrack.value_of(p)))
        })
        .collect()
}

/// What an edit of `values` is told apart by: the parameters it names.
pub(super) fn key(values: &Values) -> String {
    let names: Vec<String> = values.keys().map(ToString::to_string).collect();
    names.join(" ")
}

/// **`values` with what their mix links carry**: the parameters of the other
/// members that an edit of these moves, by [`super::links::propagate`]'s rule.
/// `None` when no link adds any.
///
/// **A parameter `values` names is never carried onto**: what was said of it
/// stands. So the edit that puts these back names every member and moves each
/// to where it was, and a member that stopped at the end of its range does
/// not move twice.
pub(super) fn linked<'a>(
    multitrack: &Multitrack,
    values: &Values,
    sets: impl Iterator<Item = &'a LinkSet>,
) -> Option<Values> {
    linked_from(multitrack, &Values::new(), values, sets)
}

/// **`values` as a gesture that began at `start` states them**: with what the
/// document's mix links and `quick`, a window's own, carry, counted from where
/// each member stood at `start` and never from the step before. So a step left
/// out changes nothing, and a member a drag took to the end of its range comes
/// back with it.
pub fn with_links(
    multitrack: &Multitrack,
    start: &Values,
    values: &Values,
    quick: Option<&LinkSet>,
) -> Values {
    let sets = multitrack.links.iter().chain(quick);
    linked_from(multitrack, start, values, sets).unwrap_or_else(|| values.clone())
}

fn linked_from<'a>(
    multitrack: &Multitrack,
    start: &Values,
    values: &Values,
    sets: impl Iterator<Item = &'a LinkSet>,
) -> Option<Values> {
    let named = |id: &NodeId| {
        values
            .keys()
            .any(|p| matches!(p.holder, ChainOwner::Track(t) if t == *id))
    };
    let sets: Vec<&LinkSet> = sets.filter(|s| s.active && !s.mix.is_empty()).collect();
    if !sets.iter().any(|s| s.members.iter().any(named)) {
        return None;
    }
    let mut before: Vec<Track> = multitrack.tracks.iter().map(mix_of).collect();
    write_all(&mut before, start);
    let mut after = before.clone();
    write_all(&mut after, values);
    // the members named whatever they end at, so a run of edits of one
    // parameter names the same ones each time
    let mut names: Vec<Parameter> = values.keys().cloned().collect();
    for set in &sets {
        for name in names.clone() {
            names.extend(counterparts(set, &name, &before));
        }
    }
    let after = propagate_sets(&before, after, sets.into_iter());
    let mut out = values.clone();
    for (was, now) in before.iter().zip(&after) {
        for (parameter, value) in moved(was, now) {
            out.entry(parameter).or_insert(Some(value));
        }
    }
    for name in names {
        if let ChainOwner::Track(id) = name.holder
            && let Some(track) = after.iter().find(|t| t.id == id)
        {
            let value = value_on(track, &name.target);
            out.entry(name).or_insert(value);
        }
    }
    (out.len() > values.len()).then_some(out)
}

/// Writes the tracks' parameters of `values` into `tracks`.
fn write_all(tracks: &mut [Track], values: &Values) {
    for (parameter, value) in values {
        if let ChainOwner::Track(id) = parameter.holder
            && let Some(track) = tracks.iter_mut().find(|t| t.id == id)
        {
            write_track(track, &parameter.target, *value);
        }
    }
}

/// **What `set` makes of `parameter` on its other members**: the same port of
/// their strips, their sends to the same bus, the same control of the effect
/// at the same place in their chains.
fn counterparts(set: &LinkSet, parameter: &Parameter, tracks: &[Track]) -> Vec<Parameter> {
    let target = &parameter.target;
    let ChainOwner::Track(id) = parameter.holder else {
        return Vec::new();
    };
    let Some(of) = tracks.iter().find(|t| t.id == id) else {
        return Vec::new();
    };
    let owner = target.owner.as_deref();
    let shared = match (owner, target.port.as_str()) {
        (Some(owner), mixer::GAIN | mixer::MUTE) if send_of(owner).is_some() => MixLink::Sends,
        (Some(owner), _) if effect_of(owner).is_some() => MixLink::Inserts,
        (None, mixer::GAIN) => MixLink::Gain,
        (None, mixer::PAN) => MixLink::Pan,
        (None, mixer::MUTE) => MixLink::Mute,
        _ => return Vec::new(),
    };
    if !set.mix.contains(&shared) || !set.members.contains(&id) {
        return Vec::new();
    }
    let port = target.port.as_str();
    let mut out = Vec::new();
    for track in tracks {
        if track.id == id || !set.members.contains(&track.id) {
            continue;
        }
        match shared {
            MixLink::Sends => {
                let to = of
                    .sends
                    .iter()
                    .find(|s| owner.and_then(send_of) == Some(s.id));
                let sends = track
                    .sends
                    .iter()
                    .filter(|s| to.is_some_and(|t| t.to == s.to));
                out.extend(sends.map(|s| Parameter::send(track.id, s.id, port)));
            }
            MixLink::Inserts => {
                let at = of
                    .effects
                    .iter()
                    .position(|e| owner.and_then(effect_of) == Some(e.id));
                if let Some(at) = at
                    && let Some(effect) = track.effects.get(at)
                    && effect.def == of.effects[at].def
                {
                    let holder = ChainOwner::Track(track.id);
                    out.push(Parameter::effect(holder, effect.id, port));
                }
            }
            _ => out.push(Parameter::strip(ChainOwner::Track(track.id), port)),
        }
    }
    out
}

/// `track` with only what a mix link reads of it: no regions and no curves,
/// and its effects without their plugins' states.
fn mix_of(track: &Track) -> Track {
    let mut out = Track::new(track.id, track.id);
    out.level = super::picture::level_of(track);
    out.pan = track.pan;
    out.muted = track.muted;
    out.soloed = track.soloed;
    out.sends.clone_from(&track.sends);
    out.effects = track
        .effects
        .iter()
        .map(|e| Effect {
            values: e.values.clone(),
            ..Effect::new(e.id, e.def.clone())
        })
        .collect();
    out
}

/// The parameters of `now` whose values are not `was`'s.
fn moved(was: &Track, now: &Track) -> Vec<(Parameter, f64)> {
    let holder = ChainOwner::Track(now.id);
    let mut out = Vec::new();
    if was.level != now.level {
        out.push((Parameter::strip(holder, mixer::GAIN), now.level));
    }
    if was.pan != now.pan {
        out.push((Parameter::strip(holder, mixer::PAN), now.pan));
    }
    if was.muted != now.muted {
        out.push((Parameter::strip(holder, mixer::MUTE), switch(now.muted)));
    }
    for (was, send) in was.sends.iter().zip(&now.sends) {
        if was.level != send.level {
            out.push((Parameter::send(now.id, send.id, mixer::GAIN), send.level));
        }
        if was.muted != send.muted {
            out.push((
                Parameter::send(now.id, send.id, mixer::MUTE),
                switch(send.muted),
            ));
        }
    }
    for (was, effect) in was.effects.iter().zip(&now.effects) {
        for (control, value) in &effect.values {
            if was.values.get(control) != Some(value) {
                out.push((Parameter::effect(holder, effect.id, control), *value));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
