//! **Effects in the multitrack**: a chain on a track, on a region and on the
//! master, each effect a def and the values of its controls.
//!
//! To the server a def is a plugin: a SynthDef, a FaustDef, a GraphDef and a
//! hosted plugin's def each declare what they read and write, so an effect
//! is **a def named by its name in the def store**, whatever its family, and
//! the values its controls are set to. Nothing here plays one: the node plan
//! ([`super::nodes`]) states each chain as the effects its holder's strip
//! inserts, in order, on the bus the strip reads.
//!
//! - **Its order is the chain's**: the first effect reads what the strip was
//!   given and each one after it what the one before made.
//! - **A bypass is the effect's own state**, and is heard as a fade to what
//!   it was given; a bypassed effect is paused and costs nothing.
//! - **Removing one is a free**; what a reverb was ringing stops where it is,
//!   and the curves over its controls go with it, in the same edit.
//! - **Its latency is its def's**, and the server compensates it.
//! - **Its controls are curve targets**: a curve's owner `fx/<id>` and its
//!   port the control's name ([`super::target`]).
//!
//! # An effect's id names it in its chain
//!
//! An effect is addressed by its holder and its id, never by its place in the
//! chain, so a reorder leaves a curve over one of its controls where it was.
//! The id is **its chain's own** and not the multitrack's: a region split in
//! two gives both halves the chain it had, with the same ids, and the curves
//! each half keeps still name the effect they drove.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::edit::MultitrackIntent;
use super::routing::send_of;
use super::target::CurveTarget;
use super::{Automation, Extra, Multitrack};
use crate::{NodeId, Second};

/// **One effect**: a def, the values of its controls, and whether it is
/// bypassed. What it is is also its preset: the same fields with another id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    /// Its identity **in its chain** (the module docs).
    pub id: u64,
    /// The def it is, by its name in the def store: a SynthDef, a FaustDef,
    /// a GraphDef or a plugin's def.
    pub def: String,
    /// What a hand calls it, when not its def's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// **The values of its controls**, by control name; a control not here
    /// is at its def's default.
    #[serde(default, skip_serializing_if = "crate::value::omit_empty_table")]
    pub values: BTreeMap<String, f64>,
    /// **Bypassed**: heard as what it is given, and paused.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub bypass: bool,
    /// **The bus its sidechain is fed by**, for a def with a second input of
    /// audio (`plugin_catalog::Sidechain`): what is sent there is what it
    /// listens to, whatever it processes. `None` listens to what it is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidechain: Option<NodeId>,
    /// **A plugin's own state**, opaque, as the server saves and loads it
    /// (`/plugin_saveState`): what its controls do not say. Its bytes, as
    /// the reference's `state` writes them. The application reads it from
    /// the node that plays the effect at each save and each render, and
    /// gives it back to a node it makes (`/plugin_loadState`); a render
    /// plays it through a def made from the reference in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<Value>,
    /// **What makes a plugin's def again**, where its def is a hosted
    /// plugin's: its binary, its id, its ports and the state it starts in
    /// (`/def_send plugin`). A multitrack opened where the def was never
    /// made makes it from this rather than playing it as missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<clausters_core::graphs::plugin_catalog::PluginReference>,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

impl Effect {
    /// What it is called: its own name, or its def's.
    pub fn called(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.def)
    }

    /// An effect of `def`, at its defaults, with id `id`.
    pub fn new(id: u64, def: impl Into<String>) -> Self {
        Self {
            id,
            def: def.into(),
            name: None,
            values: BTreeMap::new(),
            bypass: false,
            sidechain: None,
            state: None,
            plugin: None,
            extra: Extra::new(),
        }
    }

    /// The owner path a curve over one of its controls names: `fx/<id>`.
    pub fn owner(&self) -> String {
        owner_path(self.id)
    }
}

/// **The instrument every server has**, which no store keeps: what notes play
/// where nothing names one.
pub const DEFAULT_INSTRUMENT: &str = "default";

/// **The id a track's instrument has** where it is named beside the chain it
/// plays into: no effect's, since an effect's ids start at one ([`mint`]).
pub const INSTRUMENT: u64 = 0;

/// **The controls a note always says**, its pitch, its level, its gate and
/// where it sounds: no value of an instrument's stands for them.
pub const NOTE_CONTROLS: [&str; 4] = ["freq", "amp", "gate", "out"];

/// [`super::Track::instrument`] as it is written: the def's name where that
/// is all it is, else the whole of it.
pub(super) mod instrument {
    use super::{Effect, INSTRUMENT};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum Written {
        Def(String),
        Whole(Box<Effect>),
    }

    pub fn serialize<S: Serializer>(held: &Option<Effect>, to: S) -> Result<S::Ok, S::Error> {
        held.as_ref()
            .map(|held| {
                if *held == Effect::new(INSTRUMENT, held.def.clone()) {
                    Written::Def(held.def.clone())
                } else {
                    Written::Whole(Box::new(held.clone()))
                }
            })
            .serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Effect>, D::Error> {
        Ok(
            Option::<Written>::deserialize(from)?.map(|written| match written {
                Written::Def(def) => Effect::new(INSTRUMENT, def),
                Written::Whole(held) => Effect {
                    id: INSTRUMENT,
                    ..*held
                },
            }),
        )
    }
}

/// The owner path of effect `id` in a curve's target: `fx/<id>`.
pub fn owner_path(id: u64) -> String {
    format!("fx/{id}")
}

/// The effect an owner path names, when it names one: `fx/<id>` is `id`.
pub fn effect_of(owner: &str) -> Option<u64> {
    owner.strip_prefix("fx/")?.parse().ok()
}

/// **The id an effect added to `chain` takes**: one past the highest there.
pub fn mint(chain: &[Effect]) -> u64 {
    chain.iter().map(|e| e.id).max().map_or(1, |id| id + 1)
}

/// **`curves` without the ones over an effect that went**: one `held` has
/// and `now` has not.
pub(super) fn drop_curves_left(
    held: &[Effect],
    now: &[Effect],
    curves: &mut Vec<Automation<Second>>,
) {
    let there = |chain: &[Effect], id: u64| chain.iter().any(|e| e.id == id);
    curves.retain(|curve| match named_by(curve) {
        Some(id) => !there(held, id) || there(now, id),
        None => true,
    });
}

/// The effect whose control `curve` drives, when it drives one.
fn named_by(curve: &Automation<Second>) -> Option<u64> {
    effect_of(CurveTarget::read(&curve.target)?.owner.as_deref()?)
}

/// The send one of whose ports `curve` drives, when it drives one.
fn send_named_by(curve: &Automation<Second>) -> Option<u64> {
    send_of(CurveTarget::read(&curve.target)?.owner.as_deref()?)
}

/// **[`drop_curves_left`] over `tracks` as they are about to stand**, each
/// track's chain and each region's against the one it has, and each track's
/// sends, whose next one takes the number of the one that went.
pub(super) fn drop_tracks_curves_left(multitrack: &Multitrack, tracks: &mut [super::Track]) {
    for track in tracks {
        if let Some(held) = multitrack.track(track.id) {
            drop_curves_left(&held.effects, &track.effects, &mut track.automation);
            let there = |track: &super::Track, id| track.sends.iter().any(|s| s.id == id);
            let (curves, sends) = (&mut track.automation, &track.sends);
            curves.retain(|curve| match send_named_by(curve) {
                Some(id) => !there(held, id) || sends.iter().any(|s| s.id == id),
                None => true,
            });
            // another instrument's controls are others, whatever their names
            let plays = |track: &super::Track| track.instrument.as_ref().map(|i| i.def.clone());
            if plays(held) != plays(track) {
                (track.automation).retain(|curve| named_by(curve) != Some(INSTRUMENT));
            }
        }
        let regions = track.take_lanes.iter_mut().flat_map(|l| &mut l.regions);
        for region in regions.filter(|r| r.automation.iter().any(|c| named_by(c).is_some())) {
            if let Some((_, _, held)) = multitrack.locate(region.id) {
                drop_curves_left(&held.effects, &region.effects, &mut region.automation);
            }
        }
    }
}

/// **A chain that lets go of an effect a curve drives, stated as what holds
/// both**: the tracks, or the master, whose landing takes the curve along
/// (`drop_curves_left`), so an undo brings the two back. `None` for any
/// other edit, which is stated as it is.
pub fn restated(multitrack: &Multitrack, intent: &MultitrackIntent) -> Option<MultitrackIntent> {
    let MultitrackIntent::SetEffects { owner, effects } = intent else {
        return None;
    };
    let curves = match owner {
        ChainOwner::Track(id) => &multitrack.track(*id)?.automation,
        ChainOwner::Region(id) => &multitrack.locate(*id)?.2.automation,
        ChainOwner::Master => &multitrack.master.automation,
        ChainOwner::Processes(_) => return None,
    };
    let mut kept = curves.clone();
    drop_curves_left(multitrack.chain(*owner)?, effects, &mut kept);
    if kept.len() == curves.len() {
        return None;
    }
    let mut next = Multitrack {
        tracks: multitrack.tracks.clone(),
        master: multitrack.master.clone(),
        ..Multitrack::default()
    };
    next.chain_mut(*owner)?.clone_from(effects);
    Some(match owner {
        ChainOwner::Master => MultitrackIntent::SetMaster {
            master: next.master,
        },
        _ => MultitrackIntent::SetTracks {
            tracks: next.tracks,
        },
    })
}

/// **A chain read from outside, made whole**: an id held twice is given to
/// the first, and each later one takes a new one.
pub fn repair(chain: &mut [Effect]) {
    let mut seen = std::collections::BTreeSet::new();
    let mut next = mint(chain);
    for effect in chain.iter_mut() {
        if !seen.insert(effect.id) {
            effect.id = next;
            seen.insert(next);
            next += 1;
        }
    }
}

/// **What holds a chain**: a track, a region, or the master -- and a
/// region's processes, the list a render applied over what it read before
/// ([`super::render::Processed`]), which is read as a chain and set only by
/// a render.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChainOwner {
    /// The track with this id.
    Track(NodeId),
    /// The region with this id.
    Region(NodeId),
    /// The master.
    Master,
    /// The processes of the region with this id.
    Processes(NodeId),
}

impl ChainOwner {
    /// The id it names, for a track or a region.
    pub fn id(self) -> Option<NodeId> {
        match self {
            Self::Track(id) | Self::Region(id) | Self::Processes(id) => Some(id),
            Self::Master => None,
        }
    }
}

/// **The effects `target` names one of**, on `track`: its instrument alone
/// for a control of it, else its chain.
pub(super) fn named_among<'a>(track: &'a super::Track, target: &CurveTarget) -> &'a [Effect] {
    match target.owner.as_deref().and_then(effect_of) {
        Some(INSTRUMENT) => track.instrument.as_slice(),
        _ => &track.effects,
    }
}

impl Multitrack {
    /// **The chain `owner` holds**, or `None` when it names nothing here.
    pub fn chain(&self, owner: ChainOwner) -> Option<&Vec<Effect>> {
        match owner {
            ChainOwner::Track(id) => self.track(id).map(|t| &t.effects),
            ChainOwner::Region(id) => self.locate(id).map(|(_, _, r)| &r.effects),
            ChainOwner::Master => Some(&self.master.effects),
            ChainOwner::Processes(id) => {
                static NONE: Vec<Effect> = Vec::new();
                self.locate(id).map(|(_, _, r)| {
                    r.processed
                        .as_ref()
                        .map_or(&NONE, |processed| &processed.processes)
                })
            }
        }
    }

    /// **Effect `id` of `owner`'s chain**, or for [`INSTRUMENT`] the track's
    /// instrument.
    pub fn effect(&self, owner: ChainOwner, id: u64) -> Option<&Effect> {
        match owner {
            ChainOwner::Track(track) if id == INSTRUMENT => self.track(track)?.instrument.as_ref(),
            _ => self.chain(owner)?.iter().find(|e| e.id == id),
        }
    }

    /// [`Self::effect`], to be edited.
    pub fn effect_mut(&mut self, owner: ChainOwner, id: u64) -> Option<&mut Effect> {
        match owner {
            ChainOwner::Track(track) if id == INSTRUMENT => {
                self.track_mut(track)?.instrument.as_mut()
            }
            _ => self.chain_mut(owner)?.iter_mut().find(|e| e.id == id),
        }
    }

    /// **Track `track`'s instrument as a row over its effects**: the one it
    /// has, or one of no def where its notes play the default. `None` where
    /// it plays no notes: a track fed by a bus, or one that names no
    /// instrument and holds boxes, none over a sequence, as `sequence` says of
    /// a source.
    pub fn instrument_row(
        &self,
        track: NodeId,
        sequence: impl Fn(crate::SourceId) -> bool,
    ) -> Option<Effect> {
        let track = self.track(track)?;
        if track.feed != super::Feed::Regions {
            return None;
        }
        if let Some(held) = &track.instrument {
            return Some(held.clone());
        }
        let mut regions = track.take_lanes.iter().flat_map(|l| &l.regions).peekable();
        let plays =
            regions.peek().is_none() || regions.any(|r| r.content.source().is_some_and(&sequence));
        plays.then(|| Effect::new(INSTRUMENT, ""))
    }

    /// **Every def the multitrack plays through**: the effects of the master,
    /// of each track and of its regions, and the tracks' instruments.
    pub fn effects(&self) -> impl Iterator<Item = &Effect> {
        let tracks = self.tracks.iter().flat_map(|t| {
            let regions = t.take_lanes.iter().flat_map(|l| &l.regions);
            t.instrument
                .iter()
                .chain(&t.effects)
                .chain(regions.flat_map(|r| &r.effects))
        });
        self.master.effects.iter().chain(tracks)
    }

    /// [`Self::effects`], to be edited.
    pub fn effects_mut(&mut self) -> impl Iterator<Item = &mut Effect> {
        let tracks = self.tracks.iter_mut().flat_map(|t| {
            let regions = t.take_lanes.iter_mut().flat_map(|l| &mut l.regions);
            t.instrument
                .iter_mut()
                .chain(&mut t.effects)
                .chain(regions.flat_map(|r| &mut r.effects))
        });
        self.master.effects.iter_mut().chain(tracks)
    }

    /// **`effects` as `owner`'s chain takes them**: an effect it has not yet
    /// keeps its id unless something else still names it, a mix snapshot or a
    /// curve, and takes one past them all then, so what named an effect that
    /// is gone never comes to name another.
    pub fn with_ids_of_its_own(&self, owner: ChainOwner, mut effects: Vec<Effect>) -> Vec<Effect> {
        let held = self.chain(owner).map_or(&[][..], |chain| chain);
        let (curves, stored): (
            &[Automation<Second>],
            Vec<&[super::snapshots::EffectValues]>,
        ) = match owner {
            ChainOwner::Track(id) => (
                self.track(id).map_or(&[], |t| &t.automation),
                self.snapshots
                    .iter()
                    .flat_map(|s| s.strips.iter().filter(|strip| strip.track == id))
                    .map(|strip| &strip.effects[..])
                    .collect(),
            ),
            ChainOwner::Region(id) => (
                self.locate(id).map_or(&[], |(_, _, r)| &r.automation),
                Vec::new(),
            ),
            ChainOwner::Master => (
                &self.master.automation,
                self.snapshots
                    .iter()
                    .map(|s| &s.master.effects[..])
                    .collect(),
            ),
            ChainOwner::Processes(_) => return effects,
        };
        let named: std::collections::BTreeSet<u64> = curves
            .iter()
            .filter_map(named_by)
            .chain(stored.into_iter().flatten().map(|e| e.id))
            .collect();
        let mut next = mint(&effects).max(named.last().map_or(1, |id| id + 1));
        for effect in &mut effects {
            if effect.id != INSTRUMENT
                && named.contains(&effect.id)
                && !held.iter().any(|e| e.id == effect.id)
            {
                effect.id = next;
                next += 1;
            }
        }
        effects
    }

    /// The chain `owner` holds, to be edited: none for a region's
    /// processes, which a render sets.
    pub fn chain_mut(&mut self, owner: ChainOwner) -> Option<&mut Vec<Effect>> {
        match owner {
            ChainOwner::Track(id) => self.track_mut(id).map(|t| &mut t.effects),
            ChainOwner::Region(id) => self
                .tracks
                .iter_mut()
                .flat_map(|t| t.take_lanes.iter_mut())
                .flat_map(|l| l.regions.iter_mut())
                .find(|r| r.id == id)
                .map(|r| &mut r.effects),
            ChainOwner::Master => Some(&mut self.master.effects),
            ChainOwner::Processes(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multitrack::{Content, Region, Window};

    /// **An instrument is written as its def's name** while it is nothing
    /// more, as a file always held it, and whole with its values.
    #[test]
    fn an_instrument_is_written_as_a_name_or_whole() {
        let mut track = super::super::Track::new(NodeId(1), NodeId(2));
        track.instrument = Some(Effect::new(INSTRUMENT, "lead"));
        let written = serde_json::to_value(&track).unwrap();
        assert_eq!(written["instrument"], "lead");
        assert_eq!(
            serde_json::from_value::<super::super::Track>(written).unwrap(),
            track
        );
        let held = track.instrument.as_mut().unwrap();
        held.values.insert("cutoff".into(), 800.0);
        let written = serde_json::to_value(&track).unwrap();
        assert_eq!(written["instrument"]["values"]["cutoff"], 800.0);
        assert_eq!(
            serde_json::from_value::<super::super::Track>(written).unwrap(),
            track
        );
        let mut multitrack = Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        };
        let owner = ChainOwner::Track(NodeId(1));
        multitrack.effect_mut(owner, INSTRUMENT).unwrap().state = Some(serde_json::json!([1]));
        assert_eq!(multitrack.effect(owner, INSTRUMENT).unwrap().def, "lead");
        assert_eq!(multitrack.effects().count(), 1);

        // the row over its effects: its own, or the default's where it plays
        // notes
        let row = |multitrack: &Multitrack, notes: bool| {
            let row = multitrack.instrument_row(NodeId(1), |_| notes);
            row.map(|row| row.def)
        };
        assert_eq!(row(&multitrack, false).as_deref(), Some("lead"));
        multitrack.tracks[0].instrument = None;
        assert_eq!(row(&multitrack, false).as_deref(), Some(""), "empty yet");
        multitrack.tracks[0].take_lanes[0].place(Region::new(
            NodeId(3),
            crate::Second(0.0),
            crate::Second(1.0),
            Content::window(Window {
                source: crate::SourceRef {
                    source: crate::SourceId(1),
                    lifetime: crate::Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.0,
                duration: 1.0,
            }),
        ));
        assert_eq!(row(&multitrack, true).as_deref(), Some(""));
        assert_eq!(row(&multitrack, false), None, "samples alone");
        multitrack.tracks[0].feed = super::super::Feed::Bus(NodeId(9));
        assert_eq!(row(&multitrack, true), None);
    }

    #[test]
    fn an_effect_s_id_is_its_chain_s_own_and_repaired_there() {
        let mut chain = vec![
            Effect::new(1, "eq"),
            Effect::new(1, "verb"),
            Effect::new(4, "comp"),
        ];
        repair(&mut chain);
        let ids: Vec<u64> = chain.iter().map(|e| e.id).collect();
        assert_eq!(ids, vec![1, 5, 4]);
        assert_eq!(mint(&chain), 6);
        assert_eq!(effect_of(&chain[1].owner()), Some(5));
        assert_eq!(effect_of("send/0"), None);
    }

    /// A track (1) with a region (3), and a master, each with one effect (1)
    /// and a curve over its `amount`, and the track with one over its gain.
    fn driven() -> Multitrack {
        let curve = |id: u64, target: Value| {
            serde_json::from_value::<Automation<Second>>(serde_json::json!({
                "id": id, "target": target, "points": [{"at": 0.0, "value": 0.5}]
            }))
            .unwrap()
        };
        let over = |id| curve(id, serde_json::json!({"owner": "fx/1", "port": "amount"}));
        let mut track = super::super::Track::new(NodeId(1), NodeId(2));
        track.effects = vec![Effect::new(1, "comp")];
        track.automation = vec![over(20), curve(21, serde_json::json!({"port": "gain"}))];
        // a fill of no kind this build knows: what a box reads is no matter
        let content = serde_json::from_value(serde_json::json!({"fill": "none"})).unwrap();
        let mut region = Region::new(NodeId(3), Second(0.0), Second(1.0), content);
        region.effects = vec![Effect::new(1, "comp")];
        region.automation = vec![over(22)];
        track.take_lanes[0].regions = vec![region];
        let mut multitrack = Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        };
        multitrack.master.effects = vec![Effect::new(1, "comp")];
        multitrack.master.automation = vec![over(23)];
        multitrack
    }

    /// **The curves of an effect removed go with it**, whichever chain it was
    /// in and however the edit states it, the others stay, and an undo brings
    /// both back; an effect that stays keeps its curves.
    #[test]
    fn an_effect_removed_takes_its_curves() {
        use crate::intent::{Against, Rules};
        use crate::multitrack::edit::{apply, current};
        let curves = |m: &Multitrack| -> Vec<u64> {
            let track = &m.tracks[0];
            let region = &track.take_lanes[0].regions[0];
            let all = track.automation.iter().chain(&region.automation);
            all.chain(&m.master.automation).map(|c| c.id.0).collect()
        };
        for (owner, left) in [
            (ChainOwner::Track(NodeId(1)), [21, 22, 23]),
            (ChainOwner::Region(NodeId(3)), [20, 21, 23]),
            (ChainOwner::Master, [20, 21, 22]),
        ] {
            let mut multitrack = driven();
            let before = multitrack.clone();
            let state = |effects| MultitrackIntent::SetEffects { owner, effects };
            let more = state(vec![Effect::new(1, "comp"), Effect::new(2, "eq")]);
            assert!(restated(&multitrack, &more).is_none(), "nothing goes");
            let none = state(Vec::new());
            let intent = restated(&multitrack, &none).expect("stated with its curves");
            let inverse = current(&multitrack, &intent).unwrap();
            let done = apply(&mut multitrack, &none, &Against::default(), &Rules::none());
            assert!(done.applied, "{done:?}");
            assert!(multitrack.chain(owner).unwrap().is_empty());
            assert_eq!(curves(&multitrack), left, "{owner:?}");
            let back = apply(
                &mut multitrack,
                &inverse,
                &Against::default(),
                &Rules::none(),
            );
            assert!(back.applied, "{back:?}");
            assert_eq!(multitrack.tracks, before.tracks);
            assert_eq!(multitrack.master, before.master);
        }
    }

    /// **The curves of a send removed go with it**, as an effect's do, and the
    /// next one, which takes its number, is not driven by them; the track's own
    /// and another send's stay, and an undo brings them back.
    #[test]
    fn a_send_removed_takes_its_curves() {
        use crate::intent::{Against, Rules};
        use crate::multitrack::Send;
        use crate::multitrack::edit::{apply, current};
        let over = |id, send: u64| {
            let target = serde_json::json!({"owner": format!("send/{send}"), "port": "mute"});
            serde_json::from_value::<Automation<Second>>(serde_json::json!({
                "id": id, "target": target, "points": [{"at": 0.0, "value": 0.0}]
            }))
            .unwrap()
        };
        let mut multitrack = driven();
        let own = multitrack.tracks[0].automation.len();
        multitrack.tracks[0].sends = vec![Send::new(1, NodeId(40)), Send::new(2, NodeId(41))];
        (multitrack.tracks[0].automation).extend([over(60, 1), over(61, 2)]);
        let before = multitrack.clone();
        let mut tracks = multitrack.tracks.clone();
        tracks[0].sends.pop();
        let intent = MultitrackIntent::SetTracks { tracks };
        let inverse = current(&multitrack, &intent).unwrap();
        let mut apply = |intent| {
            let done = apply(&mut multitrack, intent, &Against::default(), &Rules::none());
            assert!(done.applied, "{done:?}");
            multitrack.tracks.clone()
        };
        let curves = &apply(&intent)[0].automation;
        assert_eq!(curves.len(), own + 1);
        assert!(curves.iter().all(|curve| curve.id != NodeId(61)));
        assert_eq!(apply(&inverse), before.tracks);
    }

    /// **An id something still names is not given again**: a mix snapshot of
    /// an effect that is gone, or a curve an older file left over one.
    #[test]
    fn a_new_effect_takes_no_id_still_named() {
        let owner = ChainOwner::Track(NodeId(1));
        let mut multitrack = driven();
        let ids = |m: &Multitrack, chain: &[Effect]| -> Vec<u64> {
            let chain = m.with_ids_of_its_own(owner, chain.to_vec());
            chain.iter().map(|e| e.id).collect()
        };
        let held = [Effect::new(1, "comp"), Effect::new(2, "eq")];
        assert_eq!(ids(&multitrack, &held), [1, 2], "the one it has stays");
        multitrack.tracks[0].effects.clear();
        assert_eq!(ids(&multitrack, &held[..1]), [2], "a curve names 1");
        multitrack.tracks[0].automation.clear();
        assert_eq!(ids(&multitrack, &held[..1]), [1]);
        multitrack.snapshots = serde_json::from_value(serde_json::json!([{
            "id": 50, "master": {"level": 1.0},
            "strips": [{"track": 1, "level": 1.0,
                        "effects": [{"id": 1, "def": "comp", "values": {}}]}]
        }]))
        .unwrap();
        assert_eq!(ids(&multitrack, &held[..1]), [2], "a snapshot does");
    }

    #[test]
    fn an_effect_writes_only_what_it_says() {
        let mut effect = Effect::new(2, "verb");
        assert_eq!(
            serde_json::to_value(&effect).unwrap(),
            serde_json::json!({"id": 2, "def": "verb"})
        );
        effect.values.insert("room".into(), 0.5);
        effect.bypass = true;
        let back: Effect = serde_json::from_value(serde_json::to_value(&effect).unwrap()).unwrap();
        assert_eq!(back, effect);
        let owner: ChainOwner = serde_json::from_value(serde_json::json!({"track": 3})).unwrap();
        assert_eq!(owner, ChainOwner::Track(NodeId(3)));
        let master: ChainOwner = serde_json::from_value(serde_json::json!("master")).unwrap();
        assert_eq!(master, ChainOwner::Master);
    }
}
