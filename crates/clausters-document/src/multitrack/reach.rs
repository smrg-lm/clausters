//! **What an edit reaches**: which of the things made from a multitrack an
//! edit of it changes, so a holder makes again those and no others.
//!
//! A multitrack is drawn, read into the engine and planned, and each of those
//! is made of some of it. An edit of a level changes one number of the plan
//! and no region, no note and no picture of a box; said here, by the intent
//! and never by comparing what came out, it costs that number.
//!
//! **What is not known to be narrow is whole**: an intent with no answer of its
//! own reaches everything, which is always right and only slower.

use std::collections::BTreeSet;

use clausters_core::graphs::mixer;

use super::edit::MultitrackIntent;
use super::effects::{ChainOwner, INSTRUMENT, effect_of};
use super::links::restated;
use super::parameters::Parameter;
use super::routing::send_of;
use super::target::CurveTarget;
use super::{Automation, Multitrack};
use crate::{NodeId, Second};

/// What an edit reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reach {
    /// The plan: a number of it, or its shape.
    pub plan: bool,
    /// What the regions read: the tracks' takes.
    pub regions: bool,
    /// What the boxes of notes play.
    pub notes: bool,
    /// The effects of the chains: which there are and the defs they name.
    pub chains: bool,
    /// The whole picture. Where it is not, the parts of it below.
    pub picture: bool,
    /// Where the boxes are: their place, their length, what each shows of its
    /// source and its fades, of the [`tracks`] reached.
    pub boxes: bool,
    /// What a parameter is worth.
    pub values: bool,
    /// The curves' points, the resting lines and the fades' envelopes among
    /// them.
    pub points: bool,
    /// The levels the boxes are drawn at, and the pans a sum adds them with.
    pub levels: bool,
    /// Which tracks and boxes are silent.
    pub silent: bool,
    /// The level of a send, which is what reaches a group.
    pub sends: bool,
    /// The value of an effect's control.
    pub effects: bool,
    /// A property of a region.
    pub properties: bool,
    /// What the timeline holds of its own: markers, sections, the punch, the tempo.
    pub timeline: bool,
}

impl Default for Reach {
    fn default() -> Self {
        Self::ALL
    }
}

impl Reach {
    /// Everything.
    pub const ALL: Self = Self {
        plan: true,
        regions: true,
        notes: true,
        chains: true,
        picture: true,
        boxes: true,
        values: true,
        points: true,
        levels: true,
        silent: true,
        sends: true,
        effects: true,
        properties: true,
        timeline: true,
    };

    /// Nothing.
    pub const NONE: Self = Self {
        plan: false,
        regions: false,
        notes: false,
        chains: false,
        picture: false,
        boxes: false,
        values: false,
        points: false,
        levels: false,
        silent: false,
        sends: false,
        effects: false,
        properties: false,
        timeline: false,
    };

    /// What either reaches.
    #[must_use]
    pub fn with(self, other: Self) -> Self {
        Self {
            plan: self.plan || other.plan,
            regions: self.regions || other.regions,
            notes: self.notes || other.notes,
            chains: self.chains || other.chains,
            picture: self.picture || other.picture,
            boxes: self.boxes || other.boxes,
            values: self.values || other.values,
            points: self.points || other.points,
            levels: self.levels || other.levels,
            silent: self.silent || other.silent,
            sends: self.sends || other.sends,
            effects: self.effects || other.effects,
            properties: self.properties || other.properties,
            timeline: self.timeline || other.timeline,
        }
    }

    /// Whether what sounds is reached.
    pub fn sounds(self) -> bool {
        self.plan || self.regions || self.notes || self.chains
    }

    /// **What `intent` reaches of `multitrack`**, which holds what it names: as
    /// it stands before the edit or after it. What a link carries it to is
    /// reached with it ([`restated`]).
    pub fn of(intent: &MultitrackIntent, multitrack: &Multitrack) -> Self {
        let carried = restated(multitrack, intent);
        match carried.as_ref().unwrap_or(intent) {
            MultitrackIntent::SetParameters { values } => values
                .keys()
                .map(|parameter| Self::of_value(parameter, multitrack))
                .fold(Self::NONE, Self::with),
            MultitrackIntent::SetAutomation { automation, .. } => {
                let of_region = multitrack
                    .regions()
                    .any(|region| region.automation.iter().any(|c| c.id == *automation));
                // one over the instrument is what its notes play through
                let of_instrument = (multitrack.automation(*automation))
                    .and_then(|curve| CurveTarget::read(&curve.target))
                    .and_then(|target| effect_of(target.owner.as_deref()?))
                    == Some(INSTRUMENT);
                Self {
                    regions: of_region,
                    // a box's curve is its strip's, after its notes
                    notes: of_instrument,
                    chains: false,
                    timeline: false,
                    ..Self::ALL
                }
            }
            // which curves are drawn, and nothing that is heard
            MultitrackIntent::ShowAutomation { .. } => Self {
                plan: false,
                regions: false,
                notes: false,
                chains: false,
                timeline: false,
                ..Self::ALL
            },
            // what is written about a track, which its field shows
            MultitrackIntent::SetComment { .. } => Self {
                properties: true,
                ..Self::NONE
            },
            // the timeline's own, which its ruler draws
            MultitrackIntent::SetMarker { .. }
            | MultitrackIntent::RemoveMarker { .. }
            | MultitrackIntent::SetRange { .. } => Self {
                timeline: true,
                ..Self::NONE
            },
            // the boxes of a track or of the two it crosses between; what
            // plays them is made again, and no parameter but the fields a
            // box's place and fades are
            MultitrackIntent::PlaceRegion { .. }
            | MultitrackIntent::TrimRegion { .. }
            | MultitrackIntent::FadeRegion { .. } => Self {
                chains: false,
                picture: false,
                values: false,
                levels: false,
                silent: false,
                sends: false,
                effects: false,
                timeline: false,
                ..Self::ALL
            },
            _ => Self::ALL,
        }
    }

    /// What a value of `parameter` reaches.
    fn of_value(parameter: &Parameter, multitrack: &Multitrack) -> Self {
        let strip = parameter.target.owner.is_none();
        let effect = parameter.target.owner.as_deref().and_then(effect_of);
        let region = matches!(parameter.holder, ChainOwner::Region(_));
        let send = parameter
            .target
            .owner
            .as_deref()
            .and_then(send_of)
            .is_some();
        // a curve with no points is drawn as the value it would drive
        let rests = multitrack
            .automation_of(parameter.holder)
            .into_iter()
            .flatten()
            .any(|curve| curve.points.is_empty() && reads(curve, parameter));
        let mute = strip && parameter.target.port == mixer::MUTE;
        Self {
            plan: true,
            values: true,
            regions: region && strip,
            // which of its messages a silenced box places, and what an
            // instrument's value says on every note
            notes: mute || effect == Some(INSTRUMENT),
            levels: region && strip,
            // the fades of the one it crosses with
            boxes: region && mute,
            properties: region && strip,
            points: rests || (region && strip),
            silent: mute,
            sends: send,
            effects: effect.is_some(),
            ..Self::NONE
        }
    }
}

/// **The tracks whose boxes and curves `intent` reaches** in `multitrack`, as it
/// stands before the edit: what is compared to say what moved, of an edit that
/// does not reach the whole picture ([`Reach::picture`]), of which this says
/// nothing.
pub fn tracks(intent: &MultitrackIntent, multitrack: &Multitrack) -> BTreeSet<NodeId> {
    let holding = |region: NodeId| multitrack.locate(region).map(|(track, ..)| track.id);
    let carried = restated(multitrack, intent);
    match carried.as_ref().unwrap_or(intent) {
        MultitrackIntent::SetParameters { values } => values
            .keys()
            .filter_map(|parameter| match parameter.holder {
                ChainOwner::Track(track) => Some(track),
                ChainOwner::Region(region) | ChainOwner::Processes(region) => holding(region),
                ChainOwner::Master => None,
            })
            .collect(),
        MultitrackIntent::PlaceRegion { region, track, .. } => {
            holding(*region).into_iter().chain([*track]).collect()
        }
        MultitrackIntent::TrimRegion { region, .. }
        | MultitrackIntent::FadeRegion { region, .. } => holding(*region).into_iter().collect(),
        _ => BTreeSet::new(),
    }
}

/// **`multitrack` with the tracks `only` and no other**, and what it states of
/// all of them: what the boxes of those tracks are read from, at what those
/// tracks hold.
pub fn part(multitrack: &Multitrack, only: &BTreeSet<NodeId>) -> Multitrack {
    Multitrack {
        tracks: multitrack
            .tracks
            .iter()
            .filter(|track| only.contains(&track.id))
            .cloned()
            .collect(),
        defaults: multitrack.defaults.clone(),
        links: multitrack.links.clone(),
        ..Multitrack::new()
    }
}

/// Whether `curve` is over `parameter`.
fn reads(curve: &Automation<Second>, parameter: &Parameter) -> bool {
    CurveTarget::read(&curve.target).as_ref() == Some(&parameter.target)
}
