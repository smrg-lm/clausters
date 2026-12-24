//! **Mix snapshots**: the strips' values, stored and recalled.
//!
//! A snapshot ([`Snapshot`]) holds what each strip was set to when it was
//! taken ([`take`]): a track's fader, pan, width, mute and solo, its sends'
//! levels, pans and mutes, its effects' values and bypass, its instrument's
//! values, and the master's fader, balance and effects. Recalling it ([`recall`]) writes those back,
//! all of them or only the attributes asked ([`Attribute`]), as **one edit**:
//! the tracks and the master stated whole, so an undo puts back the mix as
//! it was. What a snapshot names that is gone (a track, a send, an effect,
//! an instrument another one replaced) is left alone, and what is new since is not touched.
//!
//! The snapshots are the multitrack's, saved with it and set whole by
//! `SetSnapshots`; taking one and removing one are that edit.

use std::collections::BTreeMap;

use clausters_core::graphs::mixer;
use serde::{Deserialize, Serialize};
use serde_json::Map;

use super::edit::MultitrackIntent;
use super::effects::ChainOwner;
use super::parameters::{Parameter, Values};
use super::{Effect, Extra, Multitrack, Track};
use crate::NodeId;

/// **What a recall writes back**, one attribute of a strip at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attribute {
    /// A fader.
    Level,
    /// A pan, or the master's balance.
    Pan,
    /// A track's width.
    Width,
    /// A track's mute.
    Mute,
    /// A track's solo.
    Solo,
    /// The sends' levels, pans and mutes.
    Sends,
    /// The effects' values and bypass, and the instruments' values.
    Effects,
}

/// Every attribute, in the order a form lists them.
pub const ATTRIBUTES: [Attribute; 7] = [
    Attribute::Level,
    Attribute::Pan,
    Attribute::Width,
    Attribute::Mute,
    Attribute::Solo,
    Attribute::Sends,
    Attribute::Effects,
];

/// **A send's values** in a snapshot, by its id in its track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SendValues {
    /// The send.
    pub id: u64,
    /// Its level, as a linear gain.
    pub level: f64,
    /// Its pan.
    #[serde(default)]
    pub pan: f64,
    /// Silenced.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub muted: bool,
}

/// **An effect's values** in a snapshot, by its id in its chain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectValues {
    /// The effect, or [`INSTRUMENT`](super::effects::INSTRUMENT) for the
    /// track's instrument.
    pub id: u64,
    /// The def it was, whose controls the values are; one that is another by
    /// the time of the recall is left alone. A snapshot that names none is
    /// recalled by the id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub def: Option<String>,
    /// Its controls' values, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, f64>,
    /// Bypassed.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub bypass: bool,
}

/// **One track's strip** in a snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Strip {
    /// The track.
    pub track: NodeId,
    /// Its fader, as a linear gain.
    pub level: f64,
    /// Its pan.
    #[serde(default)]
    pub pan: f64,
    /// Its width.
    #[serde(default = "one")]
    pub width: f64,
    /// Muted.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub muted: bool,
    /// Soloed.
    #[serde(default, skip_serializing_if = "crate::value::omit_false")]
    pub soloed: bool,
    /// Its sends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<SendValues>,
    /// Its effects, and its instrument after them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectValues>,
}

fn one() -> f64 {
    1.0
}

/// **The master's strip** in a snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasterValues {
    /// Its fader.
    pub level: f64,
    /// Its balance.
    #[serde(default)]
    pub pan: f64,
    /// Its effects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectValues>,
}

/// **A mix snapshot**: the strips' values when it was taken.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Its identity.
    pub id: NodeId,
    /// What it is called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The tracks' strips, in the multitrack's order when it was taken.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strips: Vec<Strip>,
    /// The master's.
    pub master: MasterValues,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

fn effect_values<'a>(effects: impl IntoIterator<Item = &'a Effect>) -> Vec<EffectValues> {
    effects
        .into_iter()
        .map(|e| EffectValues {
            id: e.id,
            def: Some(e.def.clone()),
            values: e.values.clone(),
            bypass: e.bypass,
        })
        .collect()
}

fn strip_of(track: &Track) -> Strip {
    Strip {
        track: track.id,
        level: track.level,
        pan: track.pan,
        width: track.width,
        muted: track.muted,
        soloed: track.soloed,
        sends: track
            .sends
            .iter()
            .map(|s| SendValues {
                id: s.id,
                level: s.level,
                pan: s.pan,
                muted: s.muted,
            })
            .collect(),
        effects: effect_values(track.effects.iter().chain(&track.instrument)),
    }
}

/// **A snapshot of `multitrack`'s mix as it is now**, with id `id`.
pub fn take(multitrack: &Multitrack, id: NodeId, name: Option<String>) -> Snapshot {
    Snapshot {
        id,
        name,
        strips: multitrack.tracks.iter().map(strip_of).collect(),
        master: MasterValues {
            level: multitrack.master.level,
            pan: multitrack.master.pan,
            effects: effect_values(&multitrack.master.effects),
        },
        extra: Extra::new(),
    }
}

/// What `stored` holds of `holder`'s `effects`, by id: their values into
/// `values`, a control the snapshot has none of at its def's default, and
/// their bypasses into the effects themselves.
fn effects_from<'a>(
    holder: ChainOwner,
    effects: impl IntoIterator<Item = &'a mut Effect>,
    stored: &[EffectValues],
    values: &mut Values,
) {
    for effect in effects {
        let named = |s: &&EffectValues| {
            s.id == effect.id && s.def.as_ref().is_none_or(|def| *def == effect.def)
        };
        if let Some(stored) = stored.iter().find(named) {
            for control in effect.values.keys().chain(stored.values.keys()) {
                values.insert(
                    Parameter::effect(holder, stored.id, control),
                    stored.values.get(control).copied(),
                );
            }
            effect.bypass = stored.bypass;
        }
    }
}

/// **The edits that recall `snapshot`'s `attributes`**: the parameters it
/// holds, stated together, and the tracks or a chain where a solo or a
/// bypass moved; nothing when the mix is already that. A track, a send or
/// an effect the snapshot names that is gone is left alone.
///
/// Every parameter of it is named, the ones that stand already too, so a
/// mix link carries nothing over what the snapshot says.
pub fn recall(
    multitrack: &Multitrack,
    snapshot: &Snapshot,
    attributes: &[Attribute],
) -> Vec<MultitrackIntent> {
    let has = |a| attributes.contains(&a);
    let switch = |on: bool| Some(f64::from(u8::from(on)));
    let mut values = Values::new();
    let mut tracks = multitrack.tracks.clone();
    for strip in &snapshot.strips {
        let Some(track) = tracks.iter_mut().find(|t| t.id == strip.track) else {
            continue;
        };
        let holder = ChainOwner::Track(strip.track);
        let mut state = |port: &str, value| {
            values.insert(Parameter::strip(holder, port), value);
        };
        if has(Attribute::Level) {
            state(mixer::GAIN, Some(strip.level));
        }
        if has(Attribute::Pan) {
            state(mixer::PAN, Some(strip.pan));
        }
        if has(Attribute::Width) {
            state(mixer::WIDTH, Some(strip.width));
        }
        if has(Attribute::Mute) {
            state(mixer::MUTE, switch(strip.muted));
        }
        if has(Attribute::Solo) {
            track.soloed = strip.soloed;
        }
        if has(Attribute::Sends) {
            for stored in &strip.sends {
                if track.sends.iter().any(|s| s.id == stored.id) {
                    let mut state = |port: &str, value| {
                        values.insert(Parameter::send(strip.track, stored.id, port), value);
                    };
                    state(mixer::GAIN, Some(stored.level));
                    state(mixer::PAN, Some(stored.pan));
                    state(mixer::MUTE, switch(stored.muted));
                }
            }
        }
        if has(Attribute::Effects) {
            let held = track.effects.iter_mut().chain(&mut track.instrument);
            effects_from(holder, held, &strip.effects, &mut values);
        }
    }
    let mut chain = multitrack.master.effects.clone();
    let mut state = |port: &str, value| {
        values.insert(Parameter::strip(ChainOwner::Master, port), Some(value));
    };
    if has(Attribute::Level) {
        state(mixer::GAIN, snapshot.master.level);
    }
    if has(Attribute::Pan) {
        state(mixer::PAN, snapshot.master.pan);
    }
    if has(Attribute::Effects) {
        let stored = &snapshot.master.effects;
        effects_from(ChainOwner::Master, &mut chain, stored, &mut values);
    }
    // what is no parameter is stated first, since it is stated with the
    // values that stand now
    let mut out = Vec::new();
    if tracks != multitrack.tracks {
        out.push(MultitrackIntent::SetTracks { tracks });
    }
    if chain != multitrack.master.effects {
        out.push(MultitrackIntent::SetEffects {
            owner: ChainOwner::Master,
            effects: chain,
        });
    }
    if values.iter().any(|(p, v)| multitrack.value_of(p) != *v) {
        out.push(MultitrackIntent::SetParameters { values });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multitrack::edit::apply;
    use crate::multitrack::routing::Send;

    fn mixed() -> Multitrack {
        let mut a = Track::new(NodeId(1), NodeId(2));
        a.level = 0.5;
        a.effects = vec![Effect::new(1, "darken")];
        let mut send = Send::new(1, NodeId(9));
        send.level = 0.25;
        a.sends = vec![send];
        let b = Track::new(NodeId(3), NodeId(4));
        let mut m = Multitrack {
            tracks: vec![a, b],
            buses: vec![crate::multitrack::Bus::new(NodeId(9), 2)],
            ..Multitrack::default()
        };
        m.master.level = 0.8;
        m
    }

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

    /// **A snapshot recalled puts the mix back**: the faders, the sends,
    /// the effects and the master as they were taken.
    #[test]
    fn a_recall_puts_the_mix_back_as_it_was_taken() {
        let m = mixed();
        let shot = take(&m, NodeId(20), Some("verse".into()));
        let mut moved = m.clone();
        moved.tracks[0].level = 1.0;
        moved.tracks[0].muted = true;
        moved.tracks[0].sends[0].level = 1.0;
        moved.tracks[0].effects[0]
            .values
            .insert("freq".into(), 300.0);
        moved.master.level = 0.1;
        let back = applied(&moved, &recall(&moved, &shot, &ATTRIBUTES));
        assert_eq!(back.tracks, m.tracks);
        assert_eq!(back.master, m.master);
        assert!(
            recall(&m, &shot, &ATTRIBUTES).is_empty(),
            "nothing to recall over the same mix"
        );
    }

    /// **A recall by attribute writes only those**: the faders back, the
    /// mute left as it is now.
    #[test]
    fn a_recall_of_the_faders_leaves_the_mutes() {
        let m = mixed();
        let shot = take(&m, NodeId(20), None);
        let mut moved = m.clone();
        moved.tracks[0].level = 1.0;
        moved.tracks[0].muted = true;
        let back = applied(&moved, &recall(&moved, &shot, &[Attribute::Level]));
        assert_eq!(back.tracks[0].level, 0.5);
        assert!(back.tracks[0].muted, "the mute is not the faders'");
    }

    /// **An instrument's values are the mix's too**: a recall puts them back,
    /// one the snapshot has none of at its def's default, and another
    /// instrument put in its place keeps its own.
    #[test]
    fn a_recall_puts_an_instrument_s_values_back() {
        use crate::multitrack::effects::INSTRUMENT;
        let mut m = mixed();
        let mut bell = Effect::new(INSTRUMENT, "bell");
        bell.values.insert("decay".into(), 0.5);
        m.tracks[1].instrument = Some(bell);
        let shot = take(&m, NodeId(20), None);
        let mut moved = m.clone();
        let held = moved.tracks[1].instrument.as_mut().unwrap();
        held.values.insert("decay".into(), 2.0);
        held.values.insert("bright".into(), 1.0);
        let back = applied(&moved, &recall(&moved, &shot, &ATTRIBUTES));
        assert_eq!(back.tracks, m.tracks);

        let mut other = moved.clone();
        other.tracks[1].instrument.as_mut().unwrap().def = "pad".into();
        let back = applied(&other, &recall(&other, &shot, &ATTRIBUTES));
        assert_eq!(back.tracks[1].instrument, other.tracks[1].instrument);
    }

    /// What is gone since is left alone, and what is new is not touched.
    #[test]
    fn a_recall_leaves_what_the_snapshot_does_not_know() {
        let m = mixed();
        let shot = take(&m, NodeId(20), None);
        let mut moved = m.clone();
        moved.tracks.remove(1);
        moved.tracks.push(Track::new(NodeId(30), NodeId(31)));
        moved.tracks[1].level = 0.3;
        moved.tracks[0].level = 1.0;
        let back = applied(&moved, &recall(&moved, &shot, &ATTRIBUTES));
        assert_eq!(back.tracks[0].level, 0.5);
        assert_eq!(
            back.tracks[1].level, 0.3,
            "a new track is not the snapshot's"
        );
    }
}
