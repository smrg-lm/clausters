//! **Track templates**: a track whole, saved to make new ones.
//!
//! A template ([`TrackTemplate`]) is a track with nothing placed on it: its
//! strip (fader, pan, width, mute), its effects, its instrument, its width
//! and timebase, its sends and its output, and its curves when asked; the
//! buses its routing names travel with it, so a new track made from it in
//! another multitrack finds them ([`instantiate`]). Its take lanes are
//! empty, and it is neither frozen nor anybody's folder.
//!
//! A template is written to a file of its own ([`TrackTemplate::to_json`],
//! [`TrackTemplate::from_json`]): it is not the multitrack's, and the same
//! one makes tracks in any of them.

use serde::{Deserialize, Serialize};

use super::edit::MultitrackIntent;
use super::{Bus, Multitrack, TakeLane, Track};
use crate::NodeId;

/// What a template file says it is.
pub const FORMAT: &str = "clausters-track-template";

/// The version of the template's format this writes.
pub const VERSION: u32 = 1;

/// **A track template**: a track and the buses its routing names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackTemplate {
    /// What the file is ([`FORMAT`]).
    pub format: String,
    /// Its format's version ([`VERSION`]).
    pub version: u32,
    /// The track, with nothing placed on it.
    pub track: Track,
    /// The buses its output, its sends and its feed name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buses: Vec<Bus>,
}

impl TrackTemplate {
    /// The template as its file holds it.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// **A template read from its file**.
    ///
    /// # Errors
    /// For what is not a track template, or one of a newer format.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let read: Self =
            serde_json::from_str(text).map_err(|e| format!("not a track template: {e}"))?;
        if read.format != FORMAT {
            return Err(format!("not a track template: it says {:?}", read.format));
        }
        if read.version > VERSION {
            return Err(format!(
                "a track template of version {}, newer than this reads ({VERSION})",
                read.version
            ));
        }
        Ok(read)
    }
}

/// **A template of `track`**: the track with nothing placed on it, and its
/// curves when `curves` says so. `None` for a track that is not here.
pub fn template_of(multitrack: &Multitrack, track: NodeId, curves: bool) -> Option<TrackTemplate> {
    let mut held = multitrack.track(track)?.clone();
    for lane in &mut held.take_lanes {
        lane.regions.clear();
    }
    held.take_lanes.truncate(1);
    held.active = 0;
    held.frozen = None;
    held.children.clear();
    held.route_children = false;
    held.folder = false;
    if !curves {
        held.automation.clear();
    } else {
        for curve in &mut held.automation {
            curve.regions.clear();
        }
    }
    let mut named: Vec<NodeId> = held.sends.iter().map(|s| s.to).collect();
    named.extend(held.output.bus());
    named.extend(held.feed.bus());
    named.extend(super::routing::keys(&held));
    let buses = multitrack
        .buses
        .iter()
        .filter(|b| named.contains(&b.id))
        .cloned()
        .collect();
    Some(TrackTemplate {
        format: FORMAT.into(),
        version: VERSION,
        track: held,
        buses,
    })
}

/// **A new track made from `template`** in `multitrack`, after the track
/// `after` (at the end when `None`), named `name` when given: new ids for
/// it, its take lane and its curves; each bus it names found in the
/// multitrack by its name and width, or added. Answers the edits (the buses
/// when one is added, then the tracks) and the new track's id.
pub fn instantiate(
    multitrack: &Multitrack,
    template: &TrackTemplate,
    after: Option<NodeId>,
    name: Option<String>,
) -> (Vec<MultitrackIntent>, NodeId) {
    let mut mint = super::ids::fresh(multitrack);
    let mut next = || {
        let id = NodeId(mint);
        mint += 1;
        id
    };
    let mut buses = multitrack.buses.clone();
    let mut renamed: Vec<(NodeId, NodeId)> = Vec::new();
    for bus in &template.buses {
        let found = buses
            .iter()
            .find(|b| b.name.is_some() && b.name == bus.name && b.channels == bus.channels)
            .map(|b| b.id);
        let id = found.unwrap_or_else(|| {
            let mut added = bus.clone();
            added.id = next();
            let id = added.id;
            buses.push(added);
            id
        });
        renamed.push((bus.id, id));
    }
    let bus_of = |id: NodeId| {
        renamed
            .iter()
            .find(|(was, _)| *was == id)
            .map(|(_, now)| *now)
    };
    let mut track = template.track.clone();
    track.id = next();
    track.take_lanes = vec![TakeLane::new(next())];
    track.active = 0;
    for curve in &mut track.automation {
        curve.id = next();
    }
    if let Some(name) = name {
        track.name = Some(name);
    }
    if let super::Output::Bus(bus) = track.output {
        track.output = bus_of(bus).map_or(super::Output::Parent, super::Output::Bus);
    }
    track.feed = match track.feed.bus() {
        Some(bus) => bus_of(bus).map_or(super::Feed::Regions, super::Feed::Bus),
        None => track.feed,
    };
    track.sends.retain_mut(|send| {
        bus_of(send.to).is_some_and(|to| {
            send.to = to;
            true
        })
    });
    for effect in &mut track.effects {
        effect.sidechain = effect.sidechain.and_then(bus_of);
    }
    let id = track.id;
    let mut tracks = multitrack.tracks.clone();
    let at = after
        .and_then(|a| tracks.iter().position(|t| t.id == a))
        .map_or(tracks.len(), |i| i + 1);
    tracks.insert(at, track);
    let mut out = Vec::new();
    if buses != multitrack.buses {
        out.push(MultitrackIntent::SetBuses { buses });
    }
    out.push(MultitrackIntent::SetTracks { tracks });
    (out, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multitrack::edit::apply;
    use crate::multitrack::routing::Send;
    use crate::multitrack::{Automation, Effect, Region, Window};
    use crate::timebase::Second;
    use crate::{Lifetime, Opaque, SourceId, SourceRef};

    fn applied(m: &Multitrack, intents: &[MultitrackIntent]) -> Multitrack {
        let mut out = m.clone();
        for intent in intents {
            let done = apply(
                &mut out,
                intent,
                &crate::intent::Against::unstated(),
                &crate::intent::Rules::none(),
            );
            assert!(done.applied, "{intent:?}: {:?}", done.reason);
        }
        out
    }

    fn source() -> SourceRef {
        SourceRef {
            source: SourceId(1),
            lifetime: Lifetime::Session,
            generation: 0,
            range: None,
        }
    }

    fn vocal() -> Multitrack {
        let mut track = Track::new(NodeId(1), NodeId(2)).named("vocal");
        track.level = 0.5;
        track.effects = vec![Effect::new(1, "darken")];
        track.sends = vec![Send::new(1, NodeId(9))];
        track.automation = vec![Automation::new(
            NodeId(5),
            Opaque(serde_json::json!({"port": "gain"})),
        )];
        track.take_lanes[0].regions = vec![Region::new(
            NodeId(3),
            Second(0.0),
            Second(1.0),
            super::super::Content::window(Window {
                source: source(),
                start: 0.0,
                duration: 1.0,
            }),
        )];
        let mut reverb = Bus::new(NodeId(9), 2);
        reverb.name = Some("reverb".into());
        Multitrack {
            tracks: vec![track],
            buses: vec![reverb],
            ..Multitrack::default()
        }
    }

    /// **A template keeps the strip, the effects and the routing, and
    /// nothing placed**; with curves only when asked.
    #[test]
    fn a_template_is_the_track_with_nothing_placed() {
        let m = vocal();
        let t = template_of(&m, NodeId(1), false).unwrap();
        assert!(t.track.take_lanes[0].regions.is_empty());
        assert_eq!(t.track.level, 0.5);
        assert_eq!(t.track.effects.len(), 1);
        assert!(t.track.automation.is_empty(), "no curves unless asked");
        assert_eq!(t.buses.len(), 1, "the bus its send names travels with it");
        let with = template_of(&m, NodeId(1), true).unwrap();
        assert_eq!(with.track.automation.len(), 1);
        assert_eq!(TrackTemplate::from_json(&t.to_json()).unwrap(), t);
    }

    /// **A track made from a template**: new ids, its send on the bus of
    /// the same name; into a multitrack without that bus, the bus added.
    #[test]
    fn a_template_makes_a_track_and_finds_its_buses() {
        let m = vocal();
        let t = template_of(&m, NodeId(1), true).unwrap();
        let (intents, id) = instantiate(&m, &t, Some(NodeId(1)), Some("vocal 2".into()));
        let after = applied(&m, &intents);
        let made = after.track(id).unwrap();
        assert_eq!(after.tracks[1].id, id, "after the track named");
        assert_eq!(made.name.as_deref(), Some("vocal 2"));
        assert_eq!(made.sends[0].to, NodeId(9), "the bus that is here");
        assert_eq!(after.buses.len(), 1);
        assert_ne!(made.automation[0].id, NodeId(5), "its curves are new");
        let elsewhere = Multitrack::default();
        let (intents, id) = instantiate(&elsewhere, &t, None, None);
        let after = applied(&elsewhere, &intents);
        assert_eq!(after.buses.len(), 1, "the bus added");
        assert_eq!(after.track(id).unwrap().sends[0].to, after.buses[0].id);
    }
}
