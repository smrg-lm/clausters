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
//! - **Removing one is a free**; what a reverb was ringing stops where it is.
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

use super::{Extra, Multitrack};
use crate::NodeId;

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
    /// An effect of `def`, at its defaults, with id `id`.
    pub fn new(id: u64, def: impl Into<String>) -> Self {
        Self {
            id,
            def: def.into(),
            name: None,
            values: BTreeMap::new(),
            bypass: false,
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
