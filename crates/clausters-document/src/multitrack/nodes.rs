//! **From a multitrack to the nodes that play it** -- the instance plan.
//!
//! [`clausters_core::graphs::mixer`] says what a track and a clip *are* on the server;
//! this says which of them a given [`Multitrack`] needs, wired to which
//! buffers, at which frames, with which levels. Between the two there is
//! nothing left for a client to decide, which is the point: a multitrack plays the
//! same in both of them because neither of them works it out.
//!
//! What a caller still owns is what only a caller can know -- where a source's
//! samples actually are (a buffer number is a running server's fact, not a
//! document's) and what a node's id is. Everything in between is here.
//!
//! # Why the arithmetic is here and not in a client
//!
//! Three rules, and each was written twice before this module existed:
//!
//! - **Seconds to frames.** A region sits in seconds and a reader counts
//!   frames, so something has to cross, through the sample rate. Two crossings
//!   are two places for a box to land in a different place.
//! - **The mixer's rule about solo.** The document records that a track *was
//!   marked* soloed and deliberately stops there ([`Track::soloed`]); what a
//!   solo anywhere does to everything else is the mixer's, and this is the
//!   mixer.
//! - **Which slot a box goes in.** A mono take is panned into a track and a
//!   stereo take is balanced, so the source's width picks the clip def -- and a
//!   client that guessed would produce a multitrack that sounds different in the
//!   other client.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use clausters_core::graphs::mixer;
use clausters_core::graphs::plugin_catalog::REDUCTION;
use clausters_core::timing::tempomap::TempoMap;

use crate::multitrack::effects::{ChainOwner, INSTRUMENT};
use crate::multitrack::tables::{Of, Placed, Table, Tables};
use crate::multitrack::{Automation, Content, Multitrack, Track};
use crate::timebase::Axis;
use crate::{NodeId, Second, SourceId};

/// What a caller knows about a source that the document does not: where its
/// samples are on a running server, and how wide they are.
///
/// A buffer number is not a property of a multitrack -- the same multitrack opened twice
/// has two of them -- which is exactly why the document holds a source id and a
/// multitrack table holds this.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SourceInfo {
    /// The server buffer holding the samples.
    pub buffer: i32,
    /// How many channels it has, which is what decides the clip's wiring.
    pub channels: usize,
    /// **How long the source lasts**, in its own seconds, when the caller
    /// knows: a window that reaches past it is cut there, so a reader never
    /// reads past the last frame -- where `BufRd` would hold that frame on the
    /// track as a constant for as long as the box stays open. `None` cuts
    /// nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
}

/// One reader: one channel of one box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedReader {
    /// **The gains it writes the clip's two channels at**: its own channel
    /// at unity with none, a column of the region's matrix with one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gains: Option<[f32; 2]>,
    /// Which channel of the source it takes.
    pub channel: usize,
    /// The buffer it reads.
    pub buffer: i32,
    /// Where the box begins on the transport, in frames.
    pub at: f64,
    /// How long it lasts, in frames.
    pub span: f64,
    /// The **second of the source** its own zero reads.
    ///
    /// Seconds, because the frame that is depends on the rate those samples
    /// were written at and the buffer is what knows it: the reader crosses it
    /// with `BufSampleRate` (`mixer::START`). A plan that crossed it here
    /// would need every source's rate to say a number the server already has.
    pub start: f64,
    /// Whether the window wraps past the end of the source.
    pub looping: bool,
    /// **How fast it reads its source**, as a factor over the source's own
    /// pitch -- the region's `playrate`, negative when it reads backwards,
    /// and nothing else. The rest of the
    /// reading speed is the source's rate against the engine's, which the
    /// reader takes off the buffer (`mixer::RATE`).
    pub rate: f64,
    /// **The region's fade in**, in frames from where the box starts -- its
    /// own `fade_in`, `0` for none (`mixer::FADE_IN`).
    #[serde(default)]
    pub fade_in: f64,
    /// The region's fade out, in frames before where the box ends.
    #[serde(default)]
    pub fade_out: f64,
    /// The two fades' segment shapes and curvatures, `(shape, curve)` --
    /// `clausters_core::math::envshape` numbers (`mixer::FADE_IN_SHAPE` ...).
    #[serde(default = "equal_power")]
    pub fade_in_shape: (i32, f64),
    #[serde(default = "equal_power")]
    pub fade_out_shape: (i32, f64),
}

/// **A box of notes' edges**: where it is on the transport and the fades it
/// plays its voices through (`mixer::input_def`) -- what a reader carries for
/// a box of samples, with nothing to read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedEdges {
    /// Where the box begins on the transport, in frames.
    pub at: f64,
    /// How long it lasts, in frames.
    pub span: f64,
    /// The fade in, in frames from where it starts.
    pub fade_in: f64,
    /// The fade out, in frames before where it ends.
    pub fade_out: f64,
    /// The two fades' segment shapes and curvatures, `(shape, curve)`.
    pub fade_in_shape: (i32, f64),
    pub fade_out_shape: (i32, f64),
}

fn equal_power() -> (i32, f64) {
    (clausters_core::math::envshape::SHAPE_WELCH, 0.0)
}

/// One curve, ready to be heard: the port it drives and the table a reader
/// follows.
///
/// **The table is sampled here** rather than handed over as break-points,
/// because sampling it is arithmetic and arithmetic written twice is two
/// answers. What a caller does with it is write it into a buffer and start a
/// `mt.curve` over it -- which is the only part that needs a running server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedCurve {
    /// The automation this is, by the identity the document gives it.
    pub id: NodeId,
    /// The port it drives, resolved against the instance it is on.
    pub port: String,
    /// **The effect of its holder's chain it drives**, by the effect's id,
    /// when it drives one (an owner `fx/<id>`): the port is then the
    /// effect's control, on the slot the effect is in. `None` for the
    /// holder's own strip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<u64>,
    /// **The send of its track it drives**, by the send's id, when it drives
    /// one (an owner `send/<id>`): the port is the send's `gain`, `pan` or
    /// `mute`, on the slot the send is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send: Option<u64>,
    /// Where the table's first sample sits on the transport, in frames.
    pub at: f64,
    /// How many frames one sample of the table covers.
    pub step: f64,
    /// The values, one per `step` frames. Before the first and after the last a
    /// reader clamps -- which is a curve holding its ends, and what every
    /// automation does.
    pub table: Table,
}

impl PlannedCurve {
    /// Whether it drives its holder's own strip, rather than an effect or a
    /// send of it.
    pub fn is_strip(&self) -> bool {
        self.effect.is_none() && self.send.is_none()
    }
}

/// **A bus at one end of a track's routing**: which, and how wide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedRoute {
    /// The bus, by its identity in the document.
    pub bus: NodeId,
    /// How wide it is.
    pub channels: usize,
}

/// **One send of a track**, as the strip in its tap's slot plays it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedSend {
    /// Its id in its track.
    pub id: u64,
    /// The bus it writes.
    pub to: PlannedRoute,
    /// Where it reads its track.
    pub tap: mixer::Tap,
    /// Its level, linear.
    pub gain: f32,
    /// Where it places its signal on a wider bus.
    pub pan: f32,
    /// `1.0` when it is muted.
    pub mute: f32,
}

/// **The master**: its fader, its balance, its curves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedMaster {
    /// Its fader, linear.
    pub gain: f32,
    /// Its balance.
    pub pan: f32,
    /// The curves over its ports and its effects' controls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<PlannedCurve>,
}

impl Default for PlannedMaster {
    fn default() -> Self {
        Self {
            gain: 1.0,
            pan: 0.0,
            curves: Vec::new(),
        }
    }
}

/// One clip: a box, its strip and what it sounds from -- its readers, for a
/// box of samples, or the bus its voices write, for a box of notes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedClip {
    /// The region this plays, which is the identity the editor knows it by.
    pub region: NodeId,
    /// What it is called, for whoever reads the server's tree.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The slot of its track it is added to -- the source's width picks it,
    /// and a box of notes has one of its own (`mixer::VOICE_SLOT`).
    pub slot: String,
    /// Its own gain, before the track's: [`crate::multitrack::Region::level`].
    pub gain: f32,
    /// Its own pan, before the track's: [`crate::multitrack::Region::pan`].
    #[serde(default)]
    pub pan: f32,
    /// `1.0` when this box alone is silenced.
    pub mute: f32,
    /// One per channel of the source. None for a box of notes.
    pub readers: Vec<PlannedReader>,
    /// The curves over **this box alone** -- its own gain, its fades.
    pub curves: Vec<PlannedCurve>,
    /// **How wide the bus this box's voices sound into is**, for a box of
    /// notes; `0` for a box of samples. The bus is the caller's to allocate,
    /// as a buffer is: its voices are told it as their `out`, and the clip
    /// reads it where a box of samples reads its source.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub voices: usize,
    /// **A box of notes' edges**, which its voice bus is heard through; `None`
    /// for a box of samples, whose readers carry them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edges: Option<PlannedEdges>,
    /// **The region's effects**, inserted on its clip's source.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<PlannedEffect>,
    /// **The region's own take, read by the application**: a region with
    /// effects or a pan is read apart from its track's take, so they process it
    /// alone, and its clip plays this stream ([`plan_fed`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed: Option<PlannedFeed>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// **One effect of a chain, as it is inserted**: the def its slot holds, the
/// values of its controls, and whether it is bypassed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedEffect {
    /// The effect, by its id in its chain.
    pub id: u64,
    /// What it is called, for whoever reads the server's tree: its own def,
    /// whatever graph fits it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// **The def the slot holds**: the effect's own, or for one of another
    /// width than its bus the graph that fits it (`mixer::fitted_graph`,
    /// made by [`Plan::fit_effects`]).
    pub def: String,
    /// The values of its controls, by name.
    pub ports: Vec<(String, f32)>,
    /// **What its def leaves each control at**, by name: where a control goes
    /// back to when the effect's value of it, or the curve over it, goes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub defaults: BTreeMap<String, f32>,
    /// Bypassed: heard as what it is given, and paused.
    pub bypass: bool,
    /// How wide the bus it is an insert on is.
    pub channels: usize,
    /// The session's bus that feeds its sidechain, when it names one there is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<PlannedRoute>,
    /// Its def's sidechain, as [`Plan::fit_effects`] reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidechain: Option<SidechainInput>,
    /// **How many control buses it says its gain reduction on**, by its
    /// `reduction` port: as many as its def, or one for each copy of a mono
    /// one ([`Plan::fit_effects`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reduction: usize,
    /// **Whether what it is given is read past its slot**, by a view of it:
    /// it keeps it on a bus of its own and not on the one its chain shares.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shows_given: bool,
    /// **How wide its def is where its bus is mono** and it is played wider
    /// than it, folded back (`mixer::fitted_graph`); none otherwise.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub widened: usize,
}

impl PlannedEffect {
    /// **The channels what feeds its sidechain has, and those the sidechain
    /// reads**, where it is fed: by the bus it names, or by what the effect
    /// is given.
    fn fed(&self) -> Option<(usize, usize)> {
        let side = self.sidechain.as_ref()?;
        match &self.key {
            Some(route) => Some((route.channels, side.channels)),
            None if side.unconnected => None,
            None => Some((self.channels, side.channels)),
        }
    }

    /// The widths of the route its sidechain is folded through
    /// (`mixer::fitted_graph`), when it is fed at another width.
    pub fn key_route(&self) -> Option<(usize, usize)> {
        self.fed().filter(|(from, to)| from != to)
    }

    /// **The widths of every route its graph folds through**: its
    /// sidechain's, and there and back where it is wider than its bus.
    pub fn routes(&self) -> impl Iterator<Item = (usize, usize)> + use<> {
        let wide = (self.widened > 0).then_some((self.channels, self.widened));
        let back = wide.map(|(bus, def)| (def, bus));
        self.key_route().into_iter().chain(wide).chain(back)
    }
}

/// **A def's sidechain, as a chain feeds it.**
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SidechainInput {
    /// The control that says its first bus.
    pub control: String,
    /// How many channels it reads.
    pub channels: usize,
    /// **Whether a negative bus is one it knows for unconnected**, as a
    /// plugin's is: with no bus named it is told so, and the plugin does what
    /// its own rule says. Any other def then listens to what it is given.
    #[serde(default)]
    pub unconnected: bool,
}

/// **A track's instrument as one node** ([`PlannedTrack::instrument`]): it
/// writes a bus of its own, which the track reads before its effects as it
/// reads a bus it is fed by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedInstrument {
    /// The def it is made of.
    pub def: String,
    /// The values of its controls, by name.
    pub ports: Vec<(String, f32)>,
    /// What its def leaves the controls at, as [`PlannedEffect::defaults`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub defaults: BTreeMap<String, f32>,
    /// How wide what it writes is, as [`Plan::fit_effects`] reads off its def.
    pub channels: usize,
}

/// `track`'s instrument, when it is one node over the regions it plays.
fn planned_instrument(track: &Track) -> Option<PlannedInstrument> {
    let held = track.instrument.as_ref().filter(|i| i.plugin.is_some())?;
    (track.feed == super::Feed::Regions).then(|| PlannedInstrument {
        def: held.def.clone(),
        ports: ports_of(held),
        defaults: BTreeMap::new(),
        channels: 0,
    })
}

/// An effect's values as the ports they are written to.
fn ports_of(effect: &crate::multitrack::Effect) -> Vec<(String, f32)> {
    let ports = effect.values.iter();
    ports.map(|(name, v)| (name.clone(), *v as f32)).collect()
}

/// **A chain as its holder inserts it**: each effect of `chain`, on a bus
/// `channels` wide, in order.
pub fn planned_chain(chain: &[crate::multitrack::Effect], channels: usize) -> Vec<PlannedEffect> {
    chain
        .iter()
        .map(|effect| PlannedEffect {
            id: effect.id,
            name: effect.def.clone(),
            def: effect.def.clone(),
            ports: ports_of(effect),
            defaults: BTreeMap::new(),
            bypass: effect.bypass,
            channels: channels.max(1),
            // as wide as the bus there is, once the plan has them (`key_buses`)
            key: effect
                .sidechain
                .map(|bus| PlannedRoute { bus, channels: 0 }),
            sidechain: None,
            reduction: 0,
            shows_given: false,
            widened: 0,
        })
        .collect()
}

/// **What a def is to a chain**: how many channels of audio it reads, and
/// the names of its controls -- what the caller learned from the def store,
/// which [`Plan::fit_effects`] fits each effect to its bus with.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EffectDef {
    /// Channels of audio it reads.
    pub inputs: usize,
    /// Channels of audio it writes, which an instrument is fitted by.
    #[serde(default)]
    pub outputs: usize,
    /// Its controls' names.
    pub controls: Vec<String>,
    /// Its second input of audio, where it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidechain: Option<SidechainInput>,
    /// How many channels it says its gain reduction for.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reduction: usize,
    /// Whether a view of it draws what it is given, as an equalizer's does
    /// behind its bands.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shows_given: bool,
    /// What each control is where nothing sets it, by name.
    #[serde(default)]
    pub defaults: BTreeMap<String, f32>,
}

fn unity() -> f32 {
    1.0
}

fn to_master() -> bool {
    true
}

fn goes_to_master(to_master: &bool) -> bool {
    *to_master
}

/// **A track's own take**, read by whoever holds the multitrack's engine:
/// the buffer each channel's reader plays, and how long the take lasts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedFeed {
    /// The fed buffer of each channel of the track.
    pub buffers: Vec<i32>,
    /// How long the take lasts, in frames.
    pub frames: f64,
}

/// One track: its strip and the clips on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedTrack {
    /// The track this is, by the identity the document gives it.
    pub track: NodeId,
    /// How wide it is.
    pub channels: usize,
    /// What it is called, for whoever reads the server's tree.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The graph it is -- its own width picks it (`mixer::track_name`),
    /// whatever the master's is.
    pub graph: String,
    /// Its fader, linear.
    pub gain: f32,
    /// Its image: [`Track::pan`].
    #[serde(default)]
    pub pan: f32,
    /// How wide its image is: [`Track::width`].
    #[serde(default = "unity")]
    pub width: f32,
    /// `1.0` when it is muted: its own mute, a hand's.
    pub mute: f32,
    /// **`1.0` when a solo elsewhere or a folder's mute silences it**
    /// ([`super::routing::silenced`]), a port of its own beside its mute.
    #[serde(default)]
    pub solo_mute: f32,
    /// **What its VCAs scale it by** ([`super::links::vca_of`]), a gain of
    /// its own beside its fader; a curve over `vca` when a VCA has one.
    #[serde(default = "unity")]
    pub vca: f32,
    /// **The bus it is fed by**, for a bus track or a return.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<PlannedRoute>,
    /// **The bus its output goes to**, when it goes to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<PlannedRoute>,
    /// **Whether its output goes to the master**; one that goes neither there
    /// nor to a bus is heard by its sends alone.
    #[serde(default = "to_master", skip_serializing_if = "goes_to_master")]
    pub to_master: bool,
    /// **Its sends**, each a strip in its tap's slot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<PlannedSend>,
    /// The clips to add to it, in the order they are on the timeline.
    pub clips: Vec<PlannedClip>,
    /// The curves over the track.
    pub curves: Vec<PlannedCurve>,
    /// **Curves only read** ([`plan_fed`]): a box's mute, which its take
    /// already sounds, so no port of a node takes it. Each still writes its
    /// bus, which is what every view of the parameter shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shown: Vec<PlannedCurve>,
    /// **The track's take, read by the application** ([`plan_fed`]): its
    /// regions of samples are this, not clips.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed: Option<PlannedFeed>,
    /// **The node its notes are given**, when its instrument is a hosted
    /// plugin; a synth's def is made for each note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrument: Option<PlannedInstrument>,
    /// **The track's effects**, inserted on its mix before its fader.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<PlannedEffect>,
    /// **The slot its meters fill** (`mixer::meter_slot`), which is where
    /// they read it: after its fader unless [`Track::meter_tap`] says
    /// otherwise.
    #[serde(default = "post_meters")]
    pub meters: String,
}

fn post_meters() -> String {
    mixer::METER_SLOT.to_string()
}

/// The whole multitrack as instances: one graph, and everything else a slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    /// The graph to instantiate -- `mt.multitrack.<channels>`.
    pub graph: String,
    /// How wide the master is.
    pub channels: usize,
    /// The tracks, in the order the document shows them.
    pub tracks: Vec<PlannedTrack>,
    /// Every `(source width, track width)` pair the multitrack uses, which is what
    /// [`clausters_core::graphs::mixer::defs_for`] is handed.
    pub widths: Vec<(usize, usize)>,
    /// **The master's effects**, inserted on its mix before its fader.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub master_effects: Vec<PlannedEffect>,
    /// **The graphs a mono effect on a wider bus is played through**
    /// (`mixer::fitted_graph`), each sent before the slot that holds it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graphs: Vec<serde_json::Value>,
    /// **The routes its keyed effects fold their sidechain through**
    /// (`mixer::route_def`), by their two widths.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub routes: std::collections::BTreeSet<(usize, usize)>,
    /// **The session's buses** a track reads or writes, by identity and
    /// width: what the caller allocates and hands to both ends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buses: Vec<PlannedRoute>,
    /// What each bus of the session that has a name is called, by its id, for
    /// whoever reads the server's tree.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bus_names: BTreeMap<u64, String>,
    /// **The strips a send or an instrument plays through**, `(from, to)`
    /// widths (`mixer::routing_def`), each sent before one is made.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strips: Vec<(usize, usize)>,
    /// **The master's** fader, balance and curves.
    #[serde(default)]
    pub master: PlannedMaster,
}

impl Plan {
    /// **Every effect fitted to the bus it is an insert on**, as `defs` says
    /// each def is: one as wide as its bus is inserted as it is, a mono one
    /// on a wider bus is played on each channel and a wider one on a mono bus
    /// is given it on every channel and folded back, by a graph of its own
    /// (`mixer::fitted_graph`, added to [`Plan::graphs`]), and one `defs` does
    /// not know, or of another width, is left out -- it would read or write
    /// channels its bus has not. A track's instrument takes its width from its
    /// def, and one that writes nothing, or more than a track may be, is left
    /// out too. Answers the ones left out.
    pub fn fit_effects(&mut self, defs: &HashMap<String, EffectDef>) -> Vec<LeftOut> {
        let mut graphs: Vec<serde_json::Value> = Vec::new();
        let mut left = Vec::new();
        let mut unmade = Vec::new();
        let mut fit = |holder: ChainOwner, chain: &mut Vec<PlannedEffect>| {
            let out = fit_chain(chain, defs, &mut graphs);
            left.extend(out.into_iter().map(|(effect, why)| LeftOut {
                holder,
                effect,
                why,
            }));
        };
        for track in &mut self.tracks {
            let holder = ChainOwner::Track(track.track);
            fit(holder, &mut track.effects);
            if let Some(instrument) = &mut track.instrument {
                let def = defs.get(&instrument.def);
                instrument.channels = def.map_or(0, |d| d.outputs);
                instrument.defaults = def.map(|d| d.defaults.clone()).unwrap_or_default();
                if (1..=mixer::MAX_TRACK_CHANNELS).contains(&instrument.channels) {
                    let pair = (instrument.channels, track.channels);
                    if !self.strips.contains(&pair) {
                        self.strips.push(pair);
                    }
                } else {
                    let why = match def {
                        None => Unfit::Unknown,
                        Some(_) if instrument.channels == 0 => Unfit::NoOutput,
                        Some(def) => Unfit::Width {
                            def: def.outputs,
                            bus: track.channels,
                        },
                    };
                    track.instrument = None;
                    unmade.push(LeftOut {
                        holder,
                        effect: INSTRUMENT,
                        why,
                    });
                }
            }
            for clip in &mut track.clips {
                fit(ChainOwner::Region(clip.region), &mut clip.effects);
            }
        }
        fit(ChainOwner::Master, &mut self.master_effects);
        self.graphs = graphs;
        self.routes = self
            .chains_mut()
            .flat_map(|chain| chain.iter().flat_map(PlannedEffect::routes))
            .collect();
        left.extend(unmade);
        left
    }
}

impl Plan {
    /// Every chain of effects of the plan.
    fn chains_mut(&mut self) -> impl Iterator<Item = &mut Vec<PlannedEffect>> {
        self.tracks
            .iter_mut()
            .flat_map(|track| {
                let clips = track.clips.iter_mut().map(|clip| &mut clip.effects);
                std::iter::once(&mut track.effects).chain(clips)
            })
            .chain(std::iter::once(&mut self.master_effects))
    }

    /// **The buses that feed the sidechains of its effects**, each told as
    /// wide as it is and added to the plan's; one the multitrack has not is
    /// none.
    fn key_buses(&mut self, multitrack: &Multitrack) {
        let mut named = Vec::new();
        for effect in self.chains_mut().flatten() {
            effect.key = effect
                .key
                .and_then(|route| planned_route(multitrack, route.bus));
            named.extend(effect.key);
        }
        for route in named {
            if !self.buses.contains(&route) {
                self.buses.push(route);
            }
        }
    }
}

/// Bus `bus` of the multitrack, as wide as a track may read it.
fn planned_route(multitrack: &Multitrack, bus: NodeId) -> Option<PlannedRoute> {
    multitrack.bus(bus).map(|b| PlannedRoute {
        bus,
        channels: b.channels.clamp(1, mixer::MAX_TRACK_CHANNELS),
    })
}

/// **Why an effect is not heard**: what its def is to the bus it is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfit {
    /// Nobody holds a def of its name.
    Unknown,
    /// An effect's def that reads no audio, as an instrument's.
    NoInput,
    /// An instrument's def that writes no audio.
    NoOutput,
    /// It is `def` channels wide and its bus is `bus`, and neither is one.
    Width {
        /// The def's channels.
        def: usize,
        /// The bus's.
        bus: usize,
    },
}

impl std::fmt::Display for Unfit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown => write!(f, "the server has no def of that name"),
            Self::NoInput => write!(f, "it takes no audio, as an instrument does"),
            Self::NoOutput => write!(f, "it gives no audio"),
            Self::Width { def, bus } => write!(f, "it has {def} channels and its bus {bus}"),
        }
    }
}

/// **An effect left out of what is played**: whose chain it is in, its id
/// there, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeftOut {
    /// The holder of its chain.
    pub holder: ChainOwner,
    /// Its id in it.
    pub effect: u64,
    /// Why.
    pub why: Unfit,
}

/// **One chain fitted to the bus it is on**, by the rule of
/// [`Plan::fit_effects`], the graphs an effect of another width plays through
/// added to `graphs` once each. Answers the ids of the effects left out, each
/// with why.
pub fn fit_chain(
    chain: &mut Vec<PlannedEffect>,
    defs: &HashMap<String, EffectDef>,
    graphs: &mut Vec<serde_json::Value>,
) -> Vec<(u64, Unfit)> {
    let mut left = Vec::new();
    chain.retain_mut(|effect| match fit(effect, defs) {
        Ok(None) => true,
        Ok(Some(graph)) => {
            effect.def = graph["name"].as_str().unwrap_or_default().to_string();
            if !graphs.iter().any(|g| g["name"] == graph["name"]) {
                graphs.push(graph);
            }
            true
        }
        Err(why) => {
            left.push((effect.id, why));
            false
        }
    });
    left
}

/// One effect told what its def says of it, and the graph it plays through
/// where it is not inserted as it is.
fn fit(
    effect: &mut PlannedEffect,
    defs: &HashMap<String, EffectDef>,
) -> Result<Option<serde_json::Value>, Unfit> {
    let def = defs.get(&effect.def).ok_or(Unfit::Unknown)?;
    let (width, bus) = (def.inputs, effect.channels);
    let unfit = Unfit::Width { def: width, bus };
    let whole = width == bus;
    // folded back from as many channels as it was given
    let widened = !whole && bus == 1 && def.outputs == width;
    if width == 0 {
        return Err(Unfit::NoInput);
    }
    if !whole && !widened && width != 1 {
        return Err(unfit);
    }
    effect.widened = if widened { width } else { 0 };
    effect.defaults.clone_from(&def.defaults);
    effect.sidechain.clone_from(&def.sidechain);
    effect.shows_given = def.shows_given;
    effect.reduction = match def.reduction {
        0 => 0,
        said if whole || widened => said,
        _ => bus,
    };
    // a control a def does not list is a port of the graph still
    let mut controls = def.controls.clone();
    let reduction = (def.reduction > 0).then(|| REDUCTION.to_string());
    let unlisted = def.sidechain.iter().map(|side| side.control.clone());
    for control in unlisted.chain(reduction) {
        if !controls.contains(&control) {
            controls.push(control);
        }
    }
    // fed at another width: folded to its own beside it
    let key = (def.sidechain.as_ref())
        .zip(effect.key_route())
        .map(|(side, route)| (side.control.as_str(), route));
    if whole && key.is_none() {
        return Ok(None);
    }
    mixer::fitted_graph(&effect.def, &controls, (bus, width), key)
        .map(Some)
        .map_err(|_| unfit)
}

/// **The port of its holder's strip an automation drives**, or `None` for one
/// that names nothing the plan can drive.
///
/// The target is an owner and a port ([`super::target::CurveTarget`]); the
/// plan drives any port of the holder's own strip -- whichever one the curve
/// names -- and leaves out a curve whose owner is a node the plan does not
/// make yet (a send, an effect) or whose target names no port at all, rather
/// than guessing at it.
pub fn curve_port<T: Axis>(automation: &Automation<T>) -> Option<&str> {
    let names_owner = automation
        .target
        .0
        .get("owner")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|owner| !owner.is_empty());
    if names_owner {
        return None;
    }
    automation.target.0.get("port")?.as_str()
}

/// What a break-point curve says at `at`, holding its ends.
///
/// **Each segment as its first point shapes it**, through
/// [`clausters_core::math::envshape::shape_value`] -- the function the GUI host draws
/// the same curve with, so what is heard is what is on screen. The shape rides
/// in [`crate::Point::data`] as the multitrack editor writes it (`shape`, an
/// envelope shape number, and `curve`); a point that states none is linear.
///
/// It used to be linear always, on the grounds that `data` is opaque here. The
/// editor had already settled what those two keys mean -- its projection draws
/// them and its reading writes them -- so a bent segment was drawn bent and
/// heard straight (found 2026-09-13, by ear).
pub fn value_at<T: Axis>(points: &[crate::Point<T>], at: T) -> f64 {
    let at = at.number();
    let first = &points[0];
    if at <= first.at.number() {
        return first.value;
    }
    for pair in points.windows(2) {
        if at < pair[1].at.number() {
            return shaped(&pair[0], &pair[1])(at);
        }
    }
    points[points.len() - 1].value
}

/// **A curve's two values at `at`**: the one it comes in with and the one it
/// goes on from, which part where it jumps -- a step at its start, a hold at
/// its end, two points at one place. The points are never empty.
pub fn sides_at<T: Axis>(points: &[crate::Point<T>], at: T) -> (f64, f64) {
    let at = at.number();
    let (first, last) = (&points[0], &points[points.len() - 1]);
    let pairs = || points.windows(2);
    let before = match pairs().find(|p| p[0].at.number() < at && at <= p[1].at.number()) {
        Some(pair) => shaped(&pair[0], &pair[1])(at),
        None if at <= first.at.number() => first.value,
        None => last.value,
    };
    let after = match pairs().find(|p| p[0].at.number() <= at && at < p[1].at.number()) {
        Some(pair) => shaped(&pair[0], &pair[1])(at),
        None if at < first.at.number() => first.value,
        None => last.value,
    };
    (before, after)
}

/// **The segment from `a` to `b`**, as `a` shapes it: its value at a number
/// inside it, its shape read once.
fn shaped<'a, T: Axis>(
    a: &'a crate::Point<T>,
    b: &'a crate::Point<T>,
) -> impl Fn(f64) -> f64 + use<'a, T> {
    let from = a.at.number();
    let span = b.at.number() - from;
    let data = a.data.0.as_object();
    let number = |key: &str| {
        data.and_then(|d| d.get(key))
            .and_then(serde_json::Value::as_f64)
    };
    let shape = number("shape").map_or(clausters_core::math::envshape::SHAPE_LINEAR, |s| s as i32);
    let curve = number("curve").unwrap_or(0.0) as f32;
    let (first, last) = (a.value, b.value);
    move |at| {
        if span <= 0.0 {
            return last;
        }
        f64::from(clausters_core::math::envshape::shape_value(
            shape,
            curve,
            first as f32,
            last as f32,
            ((at - from) / span) as f32,
        ))
    }
}

/// **A curve read straight on**: [`value_at`] at `from` and at every `step`
/// after it, handed to `each` with its place in the run. The segment is
/// found once and walked, so a run costs its values and not the curve's
/// points for each of them.
pub fn values_over<T: Axis>(
    points: &[crate::Point<T>],
    from: f64,
    step: f64,
    n: usize,
    mut each: impl FnMut(usize, f64),
) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    let mut next = points.partition_point(|p| p.at.number() <= from);
    let mut k = 0;
    while k < n {
        // the run up to the next point: before the first and after the last
        // a curve holds its ends
        let ends = points.get(next).map(|p| p.at.number());
        let segment = next
            .checked_sub(1)
            .and_then(|a| Some(shaped(points.get(a)?, points.get(next)?)));
        while k < n {
            let at = from + k as f64 * step;
            if ends.is_some_and(|end| at >= end) {
                break;
            }
            let value = match &segment {
                Some(shaped) => shaped(at),
                None if next == 0 => first.value,
                None => last.value,
            };
            each(k, value);
            k += 1;
        }
        next += 1;
    }
}

/// **A curve's points cut at `at`**, a number on the curve's own axis: the
/// points before the cut, and the points after it measured from the cut.
///
/// **Neither half jumps.** Each side ends or starts on the value the curve has
/// at the cut ([`value_at`]; where it steps there, the first half ends on the
/// value it steps from), so what either half says next to the cut is what the
/// whole said there, a curve entirely on one side included, which still
/// reaches the other half as the value it holds. The segment the cut falls in
/// goes on in the second half with the shape it had: the point it started
/// from lends its data. A curve with no points has nothing to cut, and both
/// halves are empty.
///
/// What a note's split cuts its curves with (`events::split`) and what a
/// region's split cuts its automation with (`multitrack::edit`): one cut, on
/// either axis.
pub fn cut_points<T: Axis>(
    points: &[crate::Point<T>],
    at: f64,
) -> (Vec<crate::Point<T>>, Vec<crate::Point<T>>) {
    if points.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let there = value_at(points, T::at(at));
    // a step at the cut is on the seam: the first half ends where it starts
    let before = (points.iter().find(|p| p.at.number() == at)).map_or(there, |p| p.value);
    let mut head: Vec<crate::Point<T>> = points
        .iter()
        .filter(|p| p.at.number() < at)
        .cloned()
        .collect();
    let mut tail: Vec<crate::Point<T>> = points
        .iter()
        .filter(|p| p.at.number() > at)
        .map(|p| crate::Point {
            at: T::at(p.at.number() - at),
            ..p.clone()
        })
        .collect();
    let shaping = points
        .iter()
        .rev()
        .find(|p| p.at.number() <= at)
        .map(|p| p.data.clone())
        .unwrap_or_default();
    head.push(crate::Point {
        at: T::at(at),
        value: before,
        data: crate::Opaque::default(),
    });
    tail.insert(
        0,
        crate::Point {
            at: T::at(0.0),
            value: there,
            data: shaping,
        },
    );
    (head, tail)
}

/// **Two curves joined into one**, the inverse of [`cut_points`]: `first`'s
/// points up to `end`, where the first holder ends, then `second`'s, moved by
/// `offset`, where the second holder starts -- both numbers on the first's
/// axis. **The first's last value holds until the second's first point**:
/// across a gap between the two, and up to a first point the second places
/// after its start, the curve says what the first said at its end, and it
/// changes at the second's first point, so neither side says what it did not.
/// Where the second starts before the first ends, the first is cut there.
/// Either may be empty: the first alone is cut at `end` when it goes past it,
/// and the second alone is moved.
///
/// What a note held on into the next cuts its curves with (`events`'
/// articulation) and what a region's join joins its automation with
/// (`multitrack::edit`): one join, on either axis.
pub fn join_points<T: Axis>(
    first: &[crate::Point<T>],
    end: f64,
    second: &[crate::Point<T>],
    offset: f64,
) -> Vec<crate::Point<T>> {
    let moved = second.iter().map(|p| crate::Point {
        at: T::at(p.at.number() + offset),
        ..p.clone()
    });
    if first.is_empty() {
        return moved.collect();
    }
    let starts = second.first().map(|p| p.at.number() + offset);
    let end = starts.map_or(end, |starts| end.min(starts));
    let mut out = if first.iter().any(|p| p.at.number() >= end) {
        cut_points(first, end).0
    } else {
        first.to_vec()
    };
    let Some(starts) = starts else {
        return out;
    };
    let held = value_at(&out, T::at(end));
    if starts > out.last().map_or(end, |p| p.at.number()) {
        out.push(crate::Point {
            at: T::at(starts),
            value: held,
            data: crate::Opaque::default(),
        });
    }
    // a seam a cut made: the two ends meet on one value, said once
    if let (Some(last), Some(next)) = (out.last(), second.first())
        && last.at.number() == starts
        && last.value == next.value
    {
        out.pop();
    }
    out.extend(moved);
    out
}

/// **A curve's span `[start, end]` read out**, measured from `start`: the
/// points inside, and a point at each end on the value the curve has there
/// ([`cut_points`]), so the span says what the whole said over it. A curve
/// with no points has no span to read, and answers none.
///
/// What a copy of an area takes from a curve lane, and what a region that
/// moves with its track's automation carries.
pub fn span_points<T: Axis>(
    points: &[crate::Point<T>],
    start: f64,
    end: f64,
) -> Vec<crate::Point<T>> {
    if points.is_empty() {
        return Vec::new();
    }
    let (_, tail) = cut_points(points, start);
    cut_points(&tail, (end - start).max(0.0)).0
}

/// **A curve with its span `[start, end]` replaced** by `inside`, measured
/// from `start` and `length` long: the curve before `start`, then `inside`,
/// then the curve after `end`, moved to follow `inside`'s end. **The curve
/// outside the span keeps every value it had**: each side is cut on the
/// value the curve had at the cut ([`cut_points`]), and where the values
/// across a seam differ the two points stand at one instant, a step.
///
/// The one primitive of the area's curve verbs: an overwrite is `inside`
/// over a span of its own length; a clear is no `inside` over the span's
/// length, a line from the value before it to the value after it; a delete
/// of time is no `inside` and no length, the after side closing up; an
/// insert of time is an empty span and a length, the value at the cut held
/// across it. A curve with no points is `inside` alone, moved.
pub fn splice_points<T: Axis>(
    points: &[crate::Point<T>],
    start: f64,
    end: f64,
    inside: &[crate::Point<T>],
    length: f64,
) -> Vec<crate::Point<T>> {
    let moved = |p: &crate::Point<T>, by: f64| crate::Point {
        at: T::at(p.at.number() + by),
        ..p.clone()
    };
    let mut out: Vec<crate::Point<T>> = Vec::new();
    if !points.is_empty() {
        out = cut_points(points, start).0;
    }
    out.extend(inside.iter().map(|p| moved(p, start)));
    if !points.is_empty() {
        let tail = cut_points(points, end).1;
        out.extend(tail.iter().map(|p| moved(p, start + length)));
    }
    // a point said twice at one instant and one value is said once, shaping
    // what follows as the later one did
    out.dedup_by(|later, earlier| {
        let same = earlier.at.number() == later.at.number() && earlier.value == later.value;
        if same {
            earlier.data = std::mem::take(&mut later.data);
        }
        same
    });
    out
}

/// **A curve as a table on the frame axis**: `value` asked at every `step`
/// frames from `first` through `last`, the last sample at or past it -- or
/// the one value at `first` when the span is empty.
///
/// What a caller hands is the curve *through its own axis*: a track's
/// automation is on the timeline, a clip's is the box's own time, a
/// sequence's curve and a note's curve are beats through a tempo map. Each
/// says how a frame becomes a place on its curve, and the table is sampled
/// here, once, for all of them.
pub fn tabulate(first: f64, last: f64, step: f64, value: impl Fn(f64) -> f64) -> Vec<f32> {
    if last <= first || step <= 0.0 {
        return vec![value(first) as f32];
    }
    let count = ((last - first) / step).ceil() as usize + 1;
    (0..count)
        .map(|i| value(first + i as f64 * step) as f32)
        .collect()
}

/// A curve [`curves_with`] may plan: its identity, its port and whether that is
/// its holder's strip's.
pub(crate) struct Wanted<'a> {
    id: NodeId,
    port: &'a str,
    strip: bool,
}

/// The curves over one thing, as tables on the **frame** axis.
///
/// `origin` is the second the curve's own axis starts at: a track's automation
/// is on the timeline and a clip's is the box's own time, which is the whole
/// difference between the two places a curve lives.
pub(crate) fn curves(
    automation: &[Automation<Second>],
    origin: f64,
    step: f64,
    rate: f64,
    tables: &mut Tables,
) -> Vec<PlannedCurve> {
    // a lone trim adds to its port's initial value
    let initial = |target: &super::target::CurveTarget| target.port().map_or(0.0, |p| p.initial);
    curves_with(automation, &initial, |_| true, origin, step, rate, tables)
}

/// **The curves over one thing**, as [`curves`], each trim folded into the
/// curve of its target first ([`super::trims::played`]), a lone one over
/// what `fixed` says the holder's own value is. Only the ones `wanted` takes
/// are tabulated, each by `tables` where it is the one there was.
pub(crate) fn curves_with(
    automation: &[Automation<Second>],
    fixed: &dyn Fn(&super::target::CurveTarget) -> f64,
    wanted: impl Fn(&Wanted<'_>) -> bool,
    origin: f64,
    step: f64,
    rate: f64,
    tables: &mut Tables,
) -> Vec<PlannedCurve> {
    let automation = super::trims::played(automation, fixed);
    let frames = |secs: f64| secs * rate;
    let mut out = Vec::new();
    for curve in automation.iter() {
        if !curve.enabled || curve.points.is_empty() {
            continue;
        }
        // The holder's strip's port, or a control of an effect of its chain.
        let target = super::target::CurveTarget::read(&curve.target);
        let owner = target.as_ref().and_then(|t| t.owner.as_deref());
        let effect = owner.and_then(super::effects::effect_of);
        let send = owner.and_then(super::routing::send_of);
        let port = match (curve_port(curve), effect.or(send), &target) {
            (Some(port), _, _) => port.to_string(),
            (None, Some(_), Some(target)) => target.port.clone(),
            _ => continue,
        };
        let strip = effect.is_none() && send.is_none();
        if !wanted(&Wanted {
            id: curve.id,
            port: &port,
            strip,
        }) {
            continue;
        }
        let first = frames(origin + curve.points[0].at.get());
        let last = frames(origin + curve.points[curve.points.len() - 1].at.get());
        let same = |of: &Of| {
            matches!(of, Of::Points { points, origin: from, rate: at, step: every }
                if (*from, *at, *every) == (origin, rate, step) && *points == curve.points)
        };
        let table = tables.table(curve.id, same, || {
            let samples = tabulate(first, last, step, |frame| {
                value_at(&curve.points, Second(frame / rate - origin))
            });
            let of = Of::Points {
                points: curve.points.clone(),
                origin,
                rate,
                step,
            };
            (of, samples)
        });
        out.push(PlannedCurve {
            id: curve.id,
            port,
            effect,
            send,
            at: first,
            step,
            table,
        });
    }
    out
}

/// **What a track's fader is at**, as the mixer wants it.
///
/// [`Track::level`] is the number and this is only its width: a multitrack is read
/// in `f64` because that is what a document says and played in `f32` because
/// that is what a control is.
pub fn track_gain(track: &Track) -> f32 {
    crate::multitrack::picture::level_of(track) as f32
}

/// **What silences a track**: its own mute, somebody else's solo, or the
/// mute of a folder that holds it.
///
/// The document records that a track was *marked* soloed and stops there,
/// because what a mark does to everything else is a rule about a mixer and not
/// a fact about a multitrack. This is that rule, in one place: with nothing soloed
/// every unmuted track plays; with anything soloed, only the soloed ones do,
/// and a track that is both soloed and muted is still muted -- a mute is a
/// statement about *this* track and a solo is a statement about the others.
pub fn track_mute(multitrack: &Multitrack, track: &Track) -> f32 {
    let silent = track.muted || super::routing::silenced(multitrack).contains(&track.id);
    if silent { 1.0 } else { 0.0 }
}

/// **Everything the multitrack holds that does not sound**, by the rules the
/// plan plays it by: each track its own mute, a solo elsewhere or a folder
/// muted over it silences ([`track_mute`]) or a muted VCA scales to nothing
/// (`vca_stage`), and each region muted under no curve over its mute
/// ([`super::read::silenced`]). What a picture of what sounds leaves out or
/// greys. Only what stands still is read: a curve, an effect or anything
/// else that changes in time is not.
pub fn silent(multitrack: &Multitrack) -> BTreeSet<NodeId> {
    let silenced = super::routing::silenced(multitrack);
    let vca_muted = |track: &Track| {
        super::links::vca_of(multitrack, track.id)
            .iter()
            .any(|vca| multitrack.track(*vca).is_some_and(|held| held.muted))
    };
    let mut out: BTreeSet<NodeId> = multitrack
        .tracks
        .iter()
        .filter(|t| t.muted || silenced.contains(&t.id) || vca_muted(t))
        .map(|t| t.id)
        .collect();
    out.extend(
        multitrack
            .regions()
            .filter(|r| super::read::silenced(r))
            .map(|r| r.id),
    );
    out
}

/// **One track's strip and curves**, around the clips planned for it.
///
/// Its fader, image and mute are its fields, and a curve over any of them
/// drives that port instead. **A mute curve does not undo a solo**: a track
/// somebody else's solo silences is silent whatever its own mute curve says,
/// so that curve is not planned while the solo holds -- the mixer's rule
/// ([`track_mute`]) over a mute the curve would otherwise own.
fn planned_track(
    multitrack: &Multitrack,
    (track, channels): (&Track, usize),
    clips: Vec<PlannedClip>,
    sample_rate: f64,
    soloed_away: &std::collections::BTreeSet<NodeId>,
    tables: &mut Tables,
) -> PlannedTrack {
    let route = |bus: NodeId| planned_route(multitrack, bus);
    let input = track.feed.bus().and_then(route);
    // a track fed by a bus is as wide as the bus
    let channels = input.map_or(channels, |r| r.channels);
    // A track's curves are on the timeline, which is the whole difference
    // between the two places a curve lives.
    let fixed = |target: &super::target::CurveTarget| super::trims::strip_value(track, target);
    // a track whose automation is off plays its strip's own values
    let heard: &[Automation<Second>] = if track.automation_mode == Some(super::AutomationMode::Off)
    {
        &[]
    } else {
        &track.automation
    };
    let mut curves = curves_with(
        heard,
        &fixed,
        |_| true,
        0.0,
        mixer::CURVE_STEP,
        sample_rate,
        tables,
    );
    let (vca, vca_curve) = vca_stage(multitrack, track, sample_rate, tables);
    curves.extend(vca_curve);
    let sends = track
        .sends
        .iter()
        .filter_map(|send| {
            Some(PlannedSend {
                id: send.id,
                to: route(send.to)?,
                tap: send.tap.mixer(),
                gain: send.level as f32,
                pan: send.pan as f32,
                mute: if send.muted { 1.0 } else { 0.0 },
            })
        })
        .collect();
    let output = super::routing::output_of(multitrack, track);
    PlannedTrack {
        track: track.id,
        channels,
        name: track.name.clone().unwrap_or_default(),
        graph: mixer::track_name(channels),
        gain: track_gain(track),
        pan: track.pan as f32,
        width: track.width as f32,
        mute: if track.muted { 1.0 } else { 0.0 },
        solo_mute: if soloed_away.contains(&track.id) {
            1.0
        } else {
            0.0
        },
        vca,
        input,
        output: output.bus().and_then(route),
        to_master: output == super::Output::Master,
        sends,
        clips: if input.is_some() { Vec::new() } else { clips },
        curves,
        shown: Vec::new(),
        feed: None,
        instrument: planned_instrument(track),
        effects: planned_chain(&track.effects, channels),
        meters: mixer::meter_slot(track.meter_tap.mixer()),
    }
}

/// **What the VCAs over `track` scale it by**: the product of each one's
/// fader (nothing while it is muted), and, when any of them has a curve over
/// its gain, that product as a curve of its own over the strip's `vca` port,
/// each VCA with a curve read through its curve and held at its ends. The
/// curve's id is made from the track's, past every id a document mints.
fn vca_stage(
    multitrack: &Multitrack,
    track: &Track,
    rate: f64,
    tables: &mut Tables,
) -> (f32, Option<PlannedCurve>) {
    let mut level = 1.0f64;
    let mut scaled: Vec<Placed> = Vec::new();
    for vca in super::links::vca_of(multitrack, track.id) {
        let Some(held) = multitrack.track(vca) else {
            continue;
        };
        if held.muted {
            return (0.0, None);
        }
        let initial =
            |target: &super::target::CurveTarget| target.port().map_or(0.0, |p| p.initial);
        let gain = |c: &Wanted<'_>| c.strip && c.port == mixer::GAIN;
        let step = mixer::CURVE_STEP;
        let curve = curves_with(&held.automation, &initial, gain, 0.0, step, rate, tables)
            .into_iter()
            .next();
        match curve {
            Some(curve) => scaled.push(Placed {
                at: curve.at,
                step: curve.step,
                table: curve.table,
            }),
            None => level *= track_gain(held) as f64,
        }
    }
    if scaled.is_empty() {
        return (level as f32, None);
    }
    // the product, over the span every table covers
    let first = scaled.iter().map(|t| t.at).fold(f64::INFINITY, f64::min);
    let last = scaled
        .iter()
        .map(|t| t.at + t.step * (t.table.len().max(1) - 1) as f64)
        .fold(f64::NEG_INFINITY, f64::max);
    let step = mixer::CURVE_STEP;
    let read = |t: &Placed, frame: f64| -> f64 {
        let at = ((frame - t.at) / t.step).round().max(0.0) as usize;
        f64::from(t.table[at.min(t.table.len() - 1)])
    };
    let id = NodeId(u64::MAX - track.id.0);
    let same =
        |made: &Of| matches!(made, Of::Product { level: l, of } if *l == level && *of == scaled);
    let table = tables.table(id, same, || {
        let samples = tabulate(first, last, step, |frame| {
            level * scaled.iter().map(|t| read(t, frame)).product::<f64>()
        });
        let of = Of::Product {
            level,
            of: scaled.clone(),
        };
        (of, samples)
    });
    let curve = PlannedCurve {
        id,
        port: mixer::VCA.to_string(),
        effect: None,
        send: None,
        at: first,
        step,
        table,
    };
    (level as f32, Some(curve))
}

/// **The buses and the strips a plan's routing needs**, and the master's
/// strip: what [`plan_voiced`] adds once its tracks are planned.
fn routed(multitrack: &Multitrack, plan: &mut Plan, sample_rate: f64, tables: &mut Tables) {
    let mut buses: Vec<PlannedRoute> = Vec::new();
    let mut strips: Vec<(usize, usize)> = Vec::new();
    for track in &plan.tracks {
        let ends = track
            .input
            .iter()
            .chain(track.output.iter())
            .chain(track.sends.iter().map(|s| &s.to));
        for route in ends {
            if !buses.contains(route) {
                buses.push(*route);
            }
        }
        for send in &track.sends {
            let pair = (track.channels, send.to.channels);
            if !strips.contains(&pair) {
                strips.push(pair);
            }
        }
    }
    plan.buses = buses;
    plan.strips = strips;
    plan.key_buses(multitrack);
    plan.master = PlannedMaster {
        gain: multitrack.master.level as f32,
        pan: multitrack.master.pan as f32,
        curves: curves(
            &multitrack.master.automation,
            0.0,
            mixer::CURVE_STEP,
            sample_rate,
            tables,
        ),
    };
}

/// The tempo map a multitrack holds, as the shared core holds one: what a
/// ruler draws its beats and bars from and a snap to them reads. It places
/// nothing, since a multitrack is in seconds.
///
/// A multitrack that never said a tempo did not say one, and the document
/// refuses to invent one -- that would be the format deciding a musical
/// question. So the default arrives from the caller, in beats per second.
pub fn tempo_map(multitrack: &Multitrack, default_tempo: f64) -> TempoMap {
    let changes: Vec<clausters_core::timing::tempomap::TempoChange> = multitrack
        .tempo
        .iter()
        .map(|t| clausters_core::timing::tempomap::TempoChange {
            beats: t.at.get(),
            tempo: t.tempo,
            ramp: t.ramp,
        })
        .collect();
    TempoMap::from_changes(&changes, default_tempo).unwrap_or_else(|_| TempoMap::new(default_tempo))
}

/// **The plan for a multitrack**: what to instantiate, wired to what, at what frame.
///
/// `sources` answers where a source's samples are; a region whose source it
/// does not know is left out of the plan rather than planned as silence, so a
/// take that has not finished loading is simply not playing yet and the multitrack
/// is otherwise whole.
///
/// No tempo is asked for: every position is in seconds, so the plan is the
/// sample rate's alone.
///
/// A box over a sequence is not planned here: which boxes play notes is
/// something only whoever holds the sequences knows ([`plan_voiced`]).
pub fn plan(
    multitrack: &Multitrack,
    sample_rate: f64,
    sources: &HashMap<SourceId, SourceInfo>,
) -> Plan {
    plan_voiced(
        multitrack,
        sample_rate,
        sources,
        &BTreeSet::new(),
        &mut Tables::default(),
    )
}

/// **[`plan`], with the boxes that play notes**: each region `voiced` names
/// is a clip of its track too, over the bus its voices sound into
/// ([`PlannedClip::voices`]) where a box of samples is over its readers.
///
/// So a box of notes is a source of sound inside its track, as a box of
/// samples is: the track's strip -- its gain, its curves, its mute, its meter
/// -- is after both, and the box has a strip of its own, with the same ports
/// and the same curves over them. What a note is before that is its own: its
/// def, its velocity, the curves inside it.
///
/// `voiced` is the caller's because a sequence is: the document names a
/// source and does not say whether samples or events are behind it.
///
/// `tables` holds the curves' tables of the plan before: one whose curve did
/// not move is given again and not made, and the plan is the same plan.
pub fn plan_voiced(
    multitrack: &Multitrack,
    sample_rate: f64,
    sources: &HashMap<SourceId, SourceInfo>,
    voiced: &BTreeSet<NodeId>,
    tables: &mut Tables,
) -> Plan {
    tables.begin();
    let plan = planned(
        multitrack,
        sample_rate,
        sources,
        voiced,
        &HashMap::new(),
        tables,
    );
    tables.end();
    plan
}

/// **How wide `track` plays**: as wide as the takes it is fed, its own and
/// those of its regions read apart, two where a region is panned on one
/// channel ([`super::read::played_width`], into a master of `out`), and what
/// it says it is where it is fed none. Worked out here and never written into the track, whose width is
/// the document's.
fn width_of(track: &Track, feeds: &HashMap<NodeId, PlannedFeed>, out: usize) -> usize {
    let regions = track
        .active_take_lane()
        .into_iter()
        .flat_map(|l| &l.regions);
    let panned = (regions.clone())
        .any(|region| feeds.contains_key(&region.id) && super::read::is_panned(region));
    std::iter::once(track.id)
        .chain(regions.map(|region| region.id))
        .filter_map(|reader| feeds.get(&reader))
        .map(|feed| feed.buffers.len().min(mixer::MAX_TRACK_CHANNELS))
        .max()
        .filter(|&channels| channels > 0)
        .map(|width| super::read::played_width(width, out, panned))
        .unwrap_or_else(|| track.channels.max(1))
}

/// [`plan_voiced`], the tables begun, each track as wide as `feeds` makes
/// it.
fn planned(
    multitrack: &Multitrack,
    sample_rate: f64,
    sources: &HashMap<SourceId, SourceInfo>,
    voiced: &BTreeSet<NodeId>,
    feeds: &HashMap<NodeId, PlannedFeed>,
    tables: &mut Tables,
) -> Plan {
    // **a frozen track plays its render** in place of its regions and its
    // effects
    let played = super::render::played(multitrack);
    let multitrack: &Multitrack = &played;
    let frames = |secs: f64| secs * sample_rate;
    let mut widths: Vec<(usize, usize)> = Vec::new();
    let mut tracks = Vec::new();
    let soloed_away = super::routing::silenced(multitrack);

    for track in &multitrack.tracks {
        // **a VCA's track has no node**: its gain is its members'; nor has
        // a folder that does not sum, which only holds tracks
        if super::links::is_vca(multitrack, track.id) || !track.has_strip() {
            continue;
        }
        let channels = width_of(track, feeds, multitrack.channels);
        let mut clips = Vec::new();
        let Some(lane) = track.active_take_lane() else {
            tracks.push(planned_track(
                multitrack,
                (track, channels),
                clips,
                sample_rate,
                &soloed_away,
                tables,
            ));
            continue;
        };
        for region in &lane.regions {
            if voiced.contains(&region.id) {
                let pair = (mixer::VOICE_CHANNELS, channels);
                if !widths.contains(&pair) {
                    widths.push(pair);
                }
                // **Its fades, as a box of samples has them**: a region's edges
                // are the region's whatever fills it.
                let (edge_in, edge_out) = lane.edges(region, &multitrack.defaults);
                let span = frames(region.length.get()).max(0.0);
                let edges = PlannedEdges {
                    at: frames(region.position.get()),
                    span,
                    fade_in: frames(edge_in.length).min(span),
                    fade_out: frames(edge_out.length).min(span),
                    fade_in_shape: (edge_in.shape, edge_in.curve),
                    fade_out_shape: (edge_out.shape, edge_out.curve),
                };
                clips.push(PlannedClip {
                    region: region.id,
                    name: region.name.clone().unwrap_or_default(),
                    slot: mixer::VOICE_SLOT.to_string(),
                    gain: region.level as f32,
                    pan: region.pan as f32,
                    mute: if region.muted { 1.0 } else { 0.0 },
                    readers: Vec::new(),
                    curves: curves(
                        &region.automation,
                        region.position.get(),
                        mixer::CURVE_STEP,
                        sample_rate,
                        tables,
                    ),
                    voices: mixer::VOICE_CHANNELS,
                    edges: Some(edges),
                    effects: planned_chain(&region.effects, mixer::VOICE_CHANNELS),
                    feed: None,
                });
                continue;
            }
            let Content::Window {
                window,
                looping,
                playrate,
                ..
            } = &region.content
            else {
                // A fill this build does not know: carried by the document
                // and played by nothing.
                continue;
            };
            let Some(info) = sources.get(&window.source.source).copied() else {
                continue;
            };
            let at = frames(region.position.get());
            let end = frames(region.position.get() + region.length.get());
            // **The window ends where the source does**, when it does not
            // loop: what is left of the source past the window's start, read
            // at the box's playrate, is as long as the box may sound. Cut here
            // rather than in the reader's gate, which runs every sample of
            // every reader.
            let mut span = (end - at).max(0.0);
            if let Some(duration) = info.duration
                && !*looping
                && *playrate > 0.0
            {
                // backwards, what is left is what is before the start
                let left = if region.reverse {
                    window.start
                } else {
                    duration - window.start
                };
                span = span.min(frames(left.max(0.0) / *playrate));
            }
            // **The region's fades**, at its edges -- not its window's: a box
            // cut short of its source fades where it is cut. Its own, or the
            // multitrack's default where it states none.
            let (edge_in, edge_out) = lane.edges(region, &multitrack.defaults);
            let (fade_in, fade_out) = (
                frames(edge_in.length).min(span),
                frames(edge_out.length).min(span),
            );
            // **The region's matrix**, when it states one the clip's two
            // channels can carry: each reader's column of it
            let inputs = info.channels.max(1);
            let matrix = region
                .matrix
                .as_ref()
                .map(|m| m.core(inputs))
                .filter(|m| m.outputs() <= 2 && inputs <= 2);
            let width = matrix.as_ref().map_or(inputs, |m| m.outputs().max(1));
            let readers = (0..inputs)
                .map(|channel| PlannedReader {
                    gains: matrix.as_ref().map(|m| {
                        [
                            m.gain(0, channel),
                            if m.outputs() > 1 {
                                m.gain(1, channel)
                            } else {
                                0.0
                            },
                        ]
                    }),
                    channel,
                    buffer: info.buffer,
                    at,
                    span,
                    // The window's own start is in the source's **seconds**,
                    // the unit a recording measures in and no tempo scales --
                    // the same one `picture::Box::start` reports and both
                    // clients write -- and it crosses to a frame against the
                    // buffer's own rate, which is the reader's to ask.
                    start: window.start,
                    looping: *looping,
                    // signed: a region read backwards reads its buffer back
                    rate: region.rate(),
                    fade_in,
                    fade_out,
                    fade_in_shape: (edge_in.shape, edge_in.curve),
                    fade_out_shape: (edge_out.shape, edge_out.curve),
                })
                .collect();
            let pair = (width, channels);
            if !widths.contains(&pair) {
                widths.push(pair);
            }
            clips.push(PlannedClip {
                region: region.id,
                name: region.name.clone().unwrap_or_default(),
                slot: mixer::clip_slot(width),
                gain: region.level as f32,
                pan: region.pan as f32,
                mute: if region.muted { 1.0 } else { 0.0 },
                readers,
                // A box's curves are the box's own time, so they start where it
                // does: a fade drawn at its beginning is at *its* zero and not
                // at the multitrack's.
                curves: curves(
                    &region.automation,
                    region.position.get(),
                    mixer::CURVE_STEP,
                    sample_rate,
                    tables,
                ),
                voices: 0,
                edges: None,
                effects: planned_chain(&region.effects, width),
                feed: None,
            });
        }
        tracks.push(planned_track(
            multitrack,
            (track, channels),
            clips,
            sample_rate,
            &soloed_away,
            tables,
        ));
    }

    let channels = multitrack.channels.max(1);
    let mut plan = Plan {
        graph: mixer::multitrack_name(channels),
        channels,
        tracks,
        widths,
        master_effects: planned_chain(&multitrack.master.effects, channels),
        graphs: Vec::new(),
        routes: Default::default(),
        buses: Vec::new(),
        bus_names: (multitrack.buses.iter())
            .filter_map(|bus| Some((bus.id.0, bus.name.clone()?)))
            .collect(),
        strips: Vec::new(),
        master: PlannedMaster::default(),
    };
    routed(multitrack, &mut plan, sample_rate, tables);
    plan
}

/// **The plan for a multitrack whose tracks the application reads**: every
/// track's regions of samples are its take, read into the buffers `feeds`
/// names by track and played by one reader per channel; its boxes of notes
/// (`voiced`) are clips over their voices, as in [`plan_voiced`]. A track is
/// as wide as its take, at most [`mixer::MAX_TRACK_CHANNELS`]; one `feeds`
/// does not name has no take yet and plays its notes alone. A region with
/// effects is read apart, and `feeds` names its feed by the region's id.
pub fn plan_fed(
    multitrack: &Multitrack,
    sample_rate: f64,
    voiced: &BTreeSet<NodeId>,
    feeds: &HashMap<NodeId, PlannedFeed>,
    tables: &mut Tables,
) -> Plan {
    tables.begin();
    let mut plan = planned(
        multitrack,
        sample_rate,
        &HashMap::new(),
        voiced,
        feeds,
        tables,
    );
    // a lone trim adds to its port's initial value
    let initial = |target: &super::target::CurveTarget| target.port().map_or(0.0, |p| p.initial);
    let played = super::render::played(multitrack);
    let multitrack: &Multitrack = &played;
    for track in &mut plan.tracks {
        // a track fed by a bus plays the bus, never its regions
        if track.input.is_some() {
            continue;
        }
        // **A box's mute is its take's**, and its curve is read for the
        // views of it alone (its gain curve is an envelope over its level,
        // which no view shows); a box a clip plays (notes) keeps its own on
        // the clip
        if let Some(held) = multitrack.track(track.track)
            && let Some(lane) = held.active_take_lane()
        {
            let clipped: BTreeSet<NodeId> = track
                .clips
                .iter()
                .flat_map(|clip| clip.curves.iter().map(|curve| curve.id))
                .collect();
            for region in &lane.regions {
                track.shown.extend(curves_with(
                    &region.automation,
                    &initial,
                    |c| c.strip && c.port == mixer::MUTE && !clipped.contains(&c.id),
                    region.position.get(),
                    mixer::CURVE_STEP,
                    sample_rate,
                    tables,
                ));
            }
        }
        // **A region with effects or a pan is read apart**
        // (`read::reads_apart`), and so is fed: into a feed of its own its clip plays, pans
        // and its effects process: its level, its window and its edges are
        // the reader's, so its strip's gain is at unity, and only the curves
        // over its pan and its effects are its clip's.
        if let Some(held) = multitrack.track(track.track)
            && let Some(lane) = held.active_take_lane()
        {
            for region in &lane.regions {
                let Some(feed) = feeds.get(&region.id) else {
                    continue;
                };
                if super::read::silenced(region) {
                    continue;
                }
                let mut feed = feed.clone();
                feed.buffers.truncate(mixer::MAX_TRACK_CHANNELS);
                let channels = feed.buffers.len().max(1);
                // its pan is its clip's, the take having no place for it
                let curves = curves_with(
                    &region.automation,
                    &initial,
                    |c| !c.strip || c.port == mixer::PAN,
                    region.position.get(),
                    mixer::CURVE_STEP,
                    sample_rate,
                    tables,
                );
                track.clips.push(PlannedClip {
                    region: region.id,
                    name: region.name.clone().unwrap_or_default(),
                    slot: mixer::fed_clip_slot(channels, track.channels),
                    gain: 1.0,
                    pan: region.pan as f32,
                    mute: 0.0,
                    readers: Vec::new(),
                    curves,
                    voices: 0,
                    edges: None,
                    effects: planned_chain(&region.effects, channels),
                    feed: Some(feed),
                });
            }
        }
        let Some(feed) = feeds.get(&track.track) else {
            continue;
        };
        let mut feed = feed.clone();
        feed.buffers.truncate(mixer::MAX_TRACK_CHANNELS);
        if !feed.buffers.is_empty() {
            track.channels = feed.buffers.len();
            track.graph = mixer::track_name(track.channels);
        }
        track.feed = Some(feed);
    }
    // the clips read apart were not there when the routing was planned
    plan.key_buses(multitrack);
    tables.end();
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multitrack::Tempo;
    use crate::multitrack::Window;
    use crate::multitrack::{Region, TakeLane};
    use crate::timebase::{Beat, Second};
    use crate::{Lifetime, SourceRef};

    fn points(list: &[(f64, f64)]) -> Vec<crate::Point<f64>> {
        list.iter()
            .map(|&(at, value)| crate::Point {
                at,
                value,
                data: crate::Opaque::default(),
            })
            .collect()
    }

    /// **A cut on a step is on its seam**: the first half ends on the value it
    /// steps from and the second starts on the one it steps to, so a span
    /// written twice from one place leaves the curve before it as it was.
    #[test]
    fn a_cut_on_a_step_keeps_the_values_on_both_sides() {
        let whole = points(&[(0.0, 0.0), (1.0, 0.0), (1.0, 8.0), (3.0, 8.0)]);
        let (head, tail) = cut_points(&whole, 1.0);
        assert_eq!(head, points(&[(0.0, 0.0), (1.0, 0.0)]));
        assert_eq!(tail[0].value, 8.0);
        let inside = points(&[(0.0, 5.0), (1.0, 6.0)]);
        let once = splice_points(&whole, 1.0, 2.0, &inside, 1.0);
        assert_eq!(value_at(&once, 0.9), 0.0);
        assert_eq!(splice_points(&once, 1.0, 2.0, &inside, 1.0), once);
    }

    /// **A join undoes a cut**: the two halves of a curve joined where they
    /// were cut say what the whole said, at every point.
    #[test]
    fn a_join_of_a_cut_is_the_curve_it_was() {
        let whole = points(&[(0.0, 0.0), (1.0, 1.0), (3.0, 0.0)]);
        let (head, tail) = cut_points(&whole, 2.0);
        let joined = join_points(&head, 2.0, &tail, 2.0);
        for at in [0.0, 0.5, 1.5, 2.0, 2.5, 3.0, 4.0] {
            assert!((value_at(&joined, at) - value_at(&whole, at)).abs() < 1e-9);
        }
    }

    /// **The first's last value holds until the second's first point**, and
    /// the first is cut where the second starts when they overlap.
    #[test]
    fn a_join_holds_the_first_s_last_value_until_the_second_s_first() {
        let first = points(&[(0.0, 0.0), (1.0, 1.0)]);
        let second = points(&[(0.5, 0.25), (1.0, 0.5)]);
        let joined = join_points(&first, 2.0, &second, 3.0);
        assert_eq!(value_at(&joined, 3.4), 1.0, "held across the gap");
        assert_eq!(value_at(&joined, 3.5), 0.25, "the second from its first");
        let overlapped = join_points(&points(&[(0.0, 0.0), (4.0, 1.0)]), 4.0, &second, 1.0);
        assert_eq!(value_at(&overlapped, 1.25), 0.3125, "the first, cut at 1.5");
        assert_eq!(value_at(&overlapped, 1.5), 0.25);
        assert!(overlapped.windows(2).all(|w| w[0].at <= w[1].at));
    }

    fn sources() -> HashMap<SourceId, SourceInfo> {
        HashMap::from([
            (
                SourceId(1),
                SourceInfo {
                    buffer: 10,
                    channels: 1,
                    duration: None,
                },
            ),
            (
                SourceId(2),
                SourceInfo {
                    buffer: 11,
                    channels: 2,
                    duration: None,
                },
            ),
        ])
    }

    fn region(id: u64, source: u64, at: f64, len: f64) -> Region {
        let content = Content::Window {
            window: Window {
                source: SourceRef {
                    source: SourceId(source),
                    lifetime: Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.0,
                duration: len,
            },
            playrate: 1.0,
            args: crate::Opaque::none(),
            looping: false,
        };
        Region::new(NodeId(id), Second(at), Second(len), content)
    }

    fn multitrack() -> Multitrack {
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.take_lanes[0] = TakeLane {
            regions: vec![region(3, 1, 0.0, 2.0), region(4, 2, 2.0, 2.0)],
            ..TakeLane::new(NodeId(2))
        };
        Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        }
    }

    /// **A box's level and pan are its clip strip's**: the gain the track's
    /// fader multiplies, and the pan before the track's.
    #[test]
    fn a_box_s_level_and_pan_are_its_clip_strip_s() {
        let mut held = multitrack();
        let region = &mut held.tracks[0].take_lanes[0].regions[0];
        region.level = 0.5;
        region.pan = -0.25;
        let plan = plan(&held, 48_000.0, &sources());
        let clips = &plan.tracks[0].clips;
        assert_eq!((clips[0].gain, clips[0].pan), (0.5, -0.25));
        assert_eq!((clips[1].gain, clips[1].pan), (1.0, 0.0), "unity, centred");
    }

    /// **A box lands at its seconds, in frames.** The second box starts two
    /// seconds in, which is two seconds of frames and not two of anything else.
    #[test]
    fn a_box_is_planned_in_frames_off_its_seconds() {
        let plan = plan(&multitrack(), 48_000.0, &sources());
        let clips = &plan.tracks[0].clips;
        assert_eq!(clips[0].readers[0].at, 0.0);
        assert_eq!(clips[0].readers[0].span, 2.0 * 48_000.0);
        assert_eq!(clips[1].readers[0].at, 2.0 * 48_000.0);
        assert_eq!(
            clips[0].readers[0].start, 0.0,
            "and the window's own start is in the source's seconds, crossed by the reader"
        );
    }

    /// **A box longer than its source sounds only as long as the source
    /// does**: a reader never reads past the last frame, where the frame would
    /// be held on the track. What is left past the window's start is read at
    /// the box's playrate; a looping box is not cut, and a source whose length
    /// nobody said is not either.
    #[test]
    fn a_box_longer_than_its_source_ends_where_the_source_does() {
        let mut stated = sources();
        stated.get_mut(&SourceId(1)).unwrap().duration = Some(0.5);
        let span = |multitrack: &Multitrack, sources: &HashMap<SourceId, SourceInfo>| {
            plan(multitrack, 48_000.0, sources).tracks[0].clips[0].readers[0].span
        };
        let with = |start: f64, rate: f64, loops: bool| {
            let mut multitrack = multitrack();
            let Content::Window {
                window,
                playrate,
                looping,
                ..
            } = &mut multitrack.tracks[0].take_lanes[0].regions[0].content
            else {
                panic!("a window");
            };
            window.start = start;
            *playrate = rate;
            *looping = loops;
            multitrack
        };
        assert_eq!(
            span(&multitrack(), &stated),
            0.5 * 48_000.0,
            "the source's half second"
        );
        assert_eq!(
            span(&with(0.25, 0.5, false), &stated),
            0.5 * 48_000.0,
            "a quarter second left, at half speed"
        );
        assert_eq!(
            span(&with(0.0, 1.0, true), &stated),
            2.0 * 48_000.0,
            "a loop is not cut"
        );
        assert_eq!(
            span(&multitrack(), &sources()),
            2.0 * 48_000.0,
            "and a source of no stated length is not either"
        );
    }

    /// **The window's start stays in seconds and the playrate reaches the
    /// reader.** The frame a second lands on depends on the rate those samples
    /// were written at, which the buffer knows and this does not: a plan that
    /// crossed it here would read a 44.1 kHz take from the wrong frame in a
    /// 48 kHz multitrack, by 8.8%. What the plan does say is the box's own
    /// playrate, which is the half of the reading speed that is a decision.
    #[test]
    fn a_window_reaches_the_reader_in_seconds_with_its_playrate() {
        let mut multitrack = multitrack();
        let region = &mut multitrack.tracks[0].take_lanes[0].regions[0];
        let Content::Window {
            window, playrate, ..
        } = &mut region.content
        else {
            panic!("a window");
        };
        window.start = 1.5;
        *playrate = 2.0;

        let plan = plan(&multitrack, 48_000.0, &sources());
        let reader = &plan.tracks[0].clips[0].readers[0];
        assert_eq!(reader.start, 1.5, "a second and a half of the source");
        assert_eq!(reader.rate, 2.0, "read twice as fast");
        // And the placement is untouched: how fast a box reads its source says
        // nothing about where it sits or how long it lasts.
        assert_eq!(reader.at, 0.0);
        assert_eq!(reader.span, 2.0 * 48_000.0);
    }

    /// **A tempo moves no box.** The multitrack is in seconds, and the tempo map
    /// it holds is read by a ruler and a snap: a plan with a ritardando in the
    /// map is the plan without one.
    #[test]
    fn a_tempo_in_the_multitrack_moves_nothing_in_the_plan() {
        let mut slower = multitrack();
        slower.set_tempo(Tempo::at(Beat(0.0), 2.0));
        slower.set_tempo(Tempo::at(Beat(1.0), 0.5).ramping());
        assert_eq!(
            plan(&slower, 48_000.0, &sources()),
            plan(&multitrack(), 48_000.0, &sources())
        );
    }

    /// **The source's width picks the slot**, because a mono take is panned
    /// into the track and a stereo one is balanced -- one reader against two.
    #[test]
    fn the_source_width_picks_the_slot_and_the_readers() {
        let plan = plan(&multitrack(), 48_000.0, &sources());
        let clips = &plan.tracks[0].clips;
        assert_eq!(clips[0].slot, mixer::clip_slot(1));
        assert_eq!(clips[0].readers.len(), 1);
        assert_eq!(clips[1].slot, mixer::clip_slot(2));
        assert_eq!(clips[1].readers.len(), 2);
        assert_eq!(clips[1].readers[1].channel, 1);
        assert_eq!(plan.widths, vec![(1, 2), (2, 2)]);
    }

    /// **The track's width picks its slot**, and the master's has no say: a
    /// mono track in a stereo multitrack is a mono track.
    #[test]
    fn the_track_width_picks_its_slot() {
        let mut multitrack = multitrack();
        multitrack.channels = 2;
        multitrack.tracks[0].channels = 1;
        let plan = plan(&multitrack, 48_000.0, &sources());
        assert_eq!(plan.channels, 2);
        assert_eq!(plan.tracks[0].channels, 1);
        assert_eq!(plan.tracks[0].graph, mixer::track_name(1));
        // And the sources on it are clips of a mono track.
        assert_eq!(plan.widths, vec![(1, 1), (2, 1)]);

        multitrack.tracks[0].channels = 2;
        let plan = super::plan(&multitrack, 48_000.0, &sources());
        assert_eq!(plan.tracks[0].graph, mixer::track_name(2));
    }

    /// **A source nobody can find is not planned**, rather than planned as
    /// silence: a take still loading is not playing yet, and the rest of the
    /// multitrack is whole.
    #[test]
    fn a_source_with_no_buffer_is_left_out() {
        let mut table = sources();
        table.remove(&SourceId(2));
        let plan = plan(&multitrack(), 48_000.0, &table);
        assert_eq!(plan.tracks[0].clips.len(), 1);
        assert_eq!(plan.widths, vec![(1, 2)]);
    }

    /// **A solo anywhere silences everything else**, which is the mixer's rule
    /// and the reason the document only records the mark.
    #[test]
    fn a_solo_anywhere_silences_the_tracks_that_are_not() {
        let mut p = multitrack();
        p.tracks.push(Track::new(NodeId(5), NodeId(6)));
        assert_eq!(
            track_mute(&p, &p.tracks[0]),
            0.0,
            "nothing soloed, all play"
        );

        p.tracks[1].soloed = true;
        assert_eq!(track_mute(&p, &p.tracks[0]), 1.0, "the others go quiet");
        assert_eq!(track_mute(&p, &p.tracks[1]), 0.0);

        p.tracks[1].muted = true;
        assert_eq!(
            track_mute(&p, &p.tracks[1]),
            1.0,
            "a mute is about this track and a solo about the others, so a mute wins"
        );
    }

    /// **What does not sound is listed whole**: a region muted, a track a
    /// solo elsewhere silences, and a track under a muted VCA, with the VCA.
    #[test]
    fn what_does_not_sound_is_a_muted_region_a_solo_elsewhere_and_a_muted_vca() {
        let mut p = multitrack();
        p.tracks.push(Track::new(NodeId(5), NodeId(6)));
        let region = p.tracks[0].take_lanes[0].regions[0].id;
        assert!(!silent(&p).contains(&region));
        p.tracks[0].take_lanes[0].regions[0].muted = true;
        assert!(silent(&p).contains(&region), "a region muted");
        p.tracks[1].soloed = true;
        let first = p.tracks[0].id;
        assert!(silent(&p).contains(&first), "a solo elsewhere");
        assert!(!silent(&p).contains(&NodeId(5)), "the soloed one sounds");
        p.tracks[1].soloed = false;
        p.tracks.push(Track::new(NodeId(7), NodeId(8)));
        p.links.push(crate::multitrack::links::LinkSet {
            vca: Some(NodeId(7)),
            ..crate::multitrack::links::LinkSet::new(NodeId(9), vec![NodeId(5)])
        });
        assert!(!silent(&p).contains(&NodeId(5)));
        p.tracks[2].muted = true;
        let quiet = silent(&p);
        assert!(
            quiet.contains(&NodeId(5)) && quiet.contains(&NodeId(7)),
            "a muted VCA"
        );
    }

    /// **A track that said nothing about its level is at full**, and a multitrack
    /// written before the fader was a field still plays at the level it was
    /// saved with.
    #[test]
    fn a_tracks_fader_is_its_own_field_and_an_old_one_still_reads() {
        let mut p = multitrack();
        assert_eq!(track_gain(&p.tracks[0]), 1.0);
        p.tracks[0].level = 0.25;
        assert_eq!(track_gain(&p.tracks[0]), 0.25);
        p.tracks[0].level = 1.0;
        p.tracks[0].config = crate::Opaque(serde_json::json!({"level": 0.5}));
        assert_eq!(track_gain(&p.tracks[0]), 0.5);
    }

    /// **A box of notes is a clip of its track**, over a bus of its own and no
    /// reader: named by whoever holds the sequences, since a source id does
    /// not say what is behind it. It has the box's own mute, and no buffer is
    /// asked of the source table -- a sequence is in none.
    #[test]
    fn a_box_of_notes_is_a_clip_over_the_bus_its_voices_write() {
        let mut multitrack = multitrack();
        multitrack.tracks[0].take_lanes[0].regions[1].muted = true;
        // Region 4 plays notes; region 3 reads samples.
        let voiced = BTreeSet::from([NodeId(4)]);
        let table = HashMap::from([(
            SourceId(1),
            SourceInfo {
                buffer: 10,
                channels: 1,
                duration: None,
            },
        )]);
        let planned = plan_voiced(
            &multitrack,
            48_000.0,
            &table,
            &voiced,
            &mut Tables::default(),
        );
        let clips = &planned.tracks[0].clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].voices, 0, "a box of samples has readers");
        assert_eq!(clips[0].readers.len(), 1);
        let notes = &clips[1];
        assert_eq!(notes.region, NodeId(4));
        assert_eq!(notes.slot, mixer::VOICE_SLOT);
        assert_eq!(notes.voices, mixer::VOICE_CHANNELS);
        assert!(notes.readers.is_empty());
        assert_eq!(notes.mute, 1.0, "the box's own mute is its strip's");
        let region = multitrack.tracks[0].take_lanes[0].regions[1].clone();
        let edges = notes.edges.as_ref().expect("a box of notes has its edges");
        assert_eq!(edges.at, region.position.get() * 48_000.0);
        assert_eq!(edges.span, region.length.get() * 48_000.0);
        assert_eq!(
            edges.fade_in,
            crate::multitrack::DEFAULT_FADE * 48_000.0,
            "and fades in by the multitrack's default, as a box of samples does"
        );
        assert!(
            clips[0].edges.is_none(),
            "a box of samples' readers carry them"
        );
        assert!(
            planned
                .widths
                .contains(&(mixer::VOICE_CHANNELS, planned.tracks[0].channels)),
            "and its strip's width is asked for"
        );
        assert!(
            plan(&multitrack, 48_000.0, &table).tracks[0]
                .clips
                .iter()
                .all(|clip| clip.voices == 0),
            "a plan nobody named a box of notes to has none"
        );
    }
}

#[cfg(test)]
mod json_tests {
    use super::*;

    /// **The plan reads the multitrack a client writes**, including one that left out
    /// a field it had nothing to say about.
    ///
    /// The two structures are one format in two languages, and a field that
    /// round-trips in the type and not through the JSON is exactly the kind of
    /// gap nothing else catches. This one is worth a test rather than a
    /// comment: [`SegmentSource`](crate::SegmentSource) is untagged, so a
    /// `SourceRef` missing a defaulted field does not fail -- the window quietly
    /// becomes opaque content, drawn as a box and played by nothing.
    #[test]
    fn a_multitrack_written_by_a_client_plans() {
        let written = r#"{"tracks":[{"id":1,"take_lanes":[{"id":2,"regions":[
            {"id":3,"position":0.0,"length":2.0,"content":{"fill":"window",
             "window":{"source":{"source":1,"lifetime":"session"},
                       "start":0.0,"duration":2.0}}}]}]}]}"#;
        let multitrack: Multitrack = serde_json::from_str(written).expect("it reads");
        assert_eq!(multitrack.tracks.len(), 1);
        assert_eq!(
            multitrack.tracks[0]
                .active_take_lane()
                .expect("a take lane")
                .regions
                .len(),
            1
        );

        let table = HashMap::from([(
            crate::SourceId(1),
            SourceInfo {
                buffer: 7,
                channels: 1,
                duration: None,
            },
        )]);
        let plan = plan(&multitrack, 48_000.0, &table);
        assert_eq!(plan.tracks[0].clips.len(), 1, "the box is planned");
        assert_eq!(plan.tracks[0].clips[0].readers[0].buffer, 7);
    }
}

#[cfg(test)]
mod curve_tests {
    use super::*;
    use crate::multitrack::{Automation, TakeLane, Track};
    use crate::timebase::Second;

    fn curve(id: u64, target: serde_json::Value, points: &[(f64, f64)]) -> Automation<Second> {
        Automation {
            target: crate::Opaque(target),
            points: points
                .iter()
                .map(|&(at, value)| crate::Point {
                    at: Second(at),
                    value,
                    data: crate::Opaque::none(),
                })
                .collect(),
            ..Automation::new(NodeId(id), crate::Opaque::none())
        }
    }

    /// **A track whose automation is off plays no curve**, and a trim is
    /// folded into the curve it trims: one table per port.
    #[test]
    fn an_off_track_plays_no_curve_and_a_trim_is_folded() {
        let mut trim = curve(11, serde_json::json!({"port": "gain"}), &[(0.0, -6.0206)]);
        trim.trim = true;
        let mut multitrack = track_with(vec![
            curve(10, serde_json::json!({"port": "gain"}), &[(0.0, 1.0)]),
            trim,
        ]);
        let planned = plan(&multitrack, 48_000.0, &HashMap::new());
        let [table] = &planned.tracks[0].curves[..] else {
            panic!("one table for the port")
        };
        assert!((table.table[0] - 0.5).abs() < 1e-3, "the trim folded in");
        multitrack.tracks[0].automation_mode = Some(super::super::AutomationMode::Off);
        let planned = plan(&multitrack, 48_000.0, &HashMap::new());
        assert!(planned.tracks[0].curves.is_empty());
    }

    fn track_with(automation: Vec<Automation<Second>>) -> Multitrack {
        let mut track = Track::new(NodeId(1), NodeId(2));
        track.take_lanes[0] = TakeLane::new(NodeId(2));
        track.automation = automation;
        Multitrack {
            tracks: vec![track],
            ..Multitrack::default()
        }
    }

    /// **A curve becomes a table on the frame axis, and it holds its ends.** A
    /// reader clamps past either end, which is what an automation does: before
    /// its first point it is at the first value and after its last at the last.
    #[test]
    fn a_curve_is_sampled_into_a_table_that_holds_its_ends() {
        let multitrack = track_with(vec![curve(
            10,
            serde_json::json!({"port": "gain"}),
            &[(0.0, 0.0), (1.0, 1.0)],
        )]);
        let plan = plan(&multitrack, 48_000.0, &HashMap::new());
        let [table] = &plan.tracks[0].curves[..] else {
            panic!("one curve, got {:?}", plan.tracks[0].curves.len())
        };
        assert_eq!(table.port, "gain");
        assert_eq!(table.at, 0.0, "it starts at its first point");
        assert_eq!(table.step, mixer::CURVE_STEP);
        // One second, sampled every 64 frames.
        assert_eq!(table.table.len(), 48_000 / 64 + 1);
        assert!(table.table[0].abs() < 1e-6, "it starts at its first value");
        assert!((table.table[table.table.len() - 1] - 1.0).abs() < 1e-3);
        // Linear between the two, so the middle is the middle.
        let middle = table.table[table.table.len() / 2];
        assert!(
            (middle - 0.5).abs() < 0.02,
            "linear between points: {middle}"
        );
    }

    /// **A bent segment is heard bent** (found 2026-09-13, by ear: an envelope
    /// bent on screen changed nothing in the sound). The segment takes the shape
    /// its first point states, through the function the host draws it with.
    #[test]
    fn a_curve_is_sampled_with_the_shape_its_points_state() {
        let mut bent = curve(
            10,
            serde_json::json!({"port": "gain"}),
            &[(0.0, 0.0), (1.0, 1.0)],
        );
        bent.points[0].data = crate::Opaque(serde_json::json!({"shape": 5, "curve": 4.0}));
        let multitrack = track_with(vec![bent]);
        let plan = plan(&multitrack, 48_000.0, &HashMap::new());
        let table = &plan.tracks[0].curves[0].table;
        let middle = table[table.len() / 2];
        let drawn = clausters_core::math::envshape::shape_value(5, 4.0, 0.0, 1.0, 0.5);
        assert!(
            (middle - drawn).abs() < 0.02,
            "the table follows the drawn shape: {middle} against {drawn}"
        );
        assert!((middle - 0.5).abs() > 0.1, "and not the straight line");
    }

    /// **A curve that names nothing is not heard.** The target is opaque and the
    /// crate owns only one shape in it; anything else is a curve this cannot
    /// resolve, and guessing at it would drive a port nobody asked for.
    #[test]
    fn a_curve_whose_target_names_no_port_is_left_out() {
        let multitrack = track_with(vec![
            curve(10, serde_json::json!({"plugin": 3}), &[(0.0, 1.0)]),
            curve(11, serde_json::Value::Null, &[(0.0, 1.0)]),
        ]);
        let plan = plan(&multitrack, 48_000.0, &HashMap::new());
        assert!(plan.tracks[0].curves.is_empty());
    }

    /// **A curve switched off is kept and not heard**, which is what
    /// arming one means: the multitrack still holds it, and nothing drives the port.
    #[test]
    fn a_disabled_curve_is_not_planned() {
        let mut held = curve(10, serde_json::json!({"port": "gain"}), &[(0.0, 1.0)]);
        held.enabled = false;
        let multitrack = track_with(vec![held]);
        assert!(
            plan(&multitrack, 48_000.0, &HashMap::new()).tracks[0]
                .curves
                .is_empty()
        );
    }

    /// **A box's curve is the box's own time.** A fade drawn at the start of a
    /// clip two seconds in begins two seconds in, not at the top of the timeline --
    /// which is the whole difference between the two places a curve lives.
    #[test]
    fn a_clips_curve_starts_where_the_clip_does() {
        let mut multitrack = track_with(Vec::new());
        let mut region = crate::multitrack::Region::new(
            NodeId(3),
            Second(2.0),
            Second(1.0),
            Content::Window {
                window: crate::multitrack::Window {
                    source: crate::SourceRef {
                        source: crate::SourceId(1),
                        lifetime: crate::Lifetime::Session,
                        generation: 0,
                        range: None,
                    },
                    start: 0.0,
                    duration: 1.0,
                },
                playrate: 1.0,
                args: crate::Opaque::none(),
                looping: false,
            },
        );
        region.automation = vec![curve(
            20,
            serde_json::json!({"port": "gain"}),
            &[(0.0, 0.0), (1.0, 1.0)],
        )];
        multitrack.tracks[0].take_lanes[0].regions = vec![region];
        let table = HashMap::from([(
            crate::SourceId(1),
            SourceInfo {
                buffer: 5,
                channels: 1,
                duration: None,
            },
        )]);
        let plan = plan(&multitrack, 48_000.0, &table);
        let curve = &plan.tracks[0].clips[0].curves[0];
        assert_eq!(curve.at, 2.0 * 48_000.0, "two seconds in, in frames");
    }
    /// **Every strip port is a curve target**: a track's pan, width and mute
    /// curves drive those ports, and its pan and width are its strip's
    /// otherwise.
    #[test]
    fn a_track_s_pan_width_and_mute_curves_drive_their_ports() {
        let mut multitrack = track_with(vec![
            curve(
                10,
                serde_json::json!({"port": "pan"}),
                &[(0.0, -1.0), (1.0, 1.0)],
            ),
            curve(
                11,
                serde_json::json!({"port": "width"}),
                &[(0.0, 0.0), (1.0, 2.0)],
            ),
            curve(
                12,
                serde_json::json!({"port": "mute"}),
                &[(0.0, 0.0), (1.0, 1.0)],
            ),
        ]);
        multitrack.tracks[0].pan = 0.5;
        multitrack.tracks[0].width = 0.25;
        let plan = plan(&multitrack, 48_000.0, &HashMap::new());
        let track = &plan.tracks[0];
        let ports: Vec<&str> = track.curves.iter().map(|c| c.port.as_str()).collect();
        assert_eq!(ports, ["pan", "width", "mute"]);
        assert_eq!((track.pan, track.width), (0.5, 0.25));
        assert!(
            (track.curves[0].table[0] + 1.0).abs() < 1e-6,
            "pan from the left"
        );
    }

    /// **A mute curve does not undo a solo**: under another track's solo the
    /// track is silenced by its own port, and its mute curve, which drives
    /// the hand's mute, is planned as it is.
    #[test]
    fn a_mute_curve_does_not_undo_a_solo() {
        let mut multitrack = track_with(vec![curve(
            12,
            serde_json::json!({"port": "mute"}),
            &[(0.0, 0.0)],
        )]);
        let mut other = Track::new(NodeId(5), NodeId(6));
        other.soloed = true;
        multitrack.tracks.push(other);
        let plan = plan(&multitrack, 48_000.0, &HashMap::new());
        assert_eq!(plan.tracks[0].curves.len(), 1);
        assert_eq!(plan.tracks[0].mute, 0.0, "the hand's mute is its own");
        assert_eq!(plan.tracks[0].solo_mute, 1.0, "the solo's is the solo's");
    }

    /// **A curve over a send is the send's**, not the strip's: planned with
    /// the send's id, to drive the slot the send is in.
    #[test]
    fn a_curve_owned_by_a_send_is_the_send_s() {
        let multitrack = track_with(vec![curve(
            10,
            serde_json::json!({"owner": "send/1", "port": "gain"}),
            &[(0.0, 1.0)],
        )]);
        let plan = plan(&multitrack, 48_000.0, &HashMap::new());
        let curve = &plan.tracks[0].curves[0];
        assert_eq!((curve.send, curve.port.as_str()), (Some(1), "gain"));
        assert!(!curve.is_strip());
    }

    /// **A region's pan curve drives its clip's pan**, beside its gain curve.
    #[test]
    fn a_region_s_pan_curve_drives_its_clip_s_pan() {
        let mut multitrack = track_with(Vec::new());
        let mut region = crate::multitrack::Region::new(
            NodeId(3),
            Second(0.0),
            Second(1.0),
            Content::window(crate::multitrack::Window {
                source: crate::SourceRef {
                    source: crate::SourceId(1),
                    lifetime: crate::Lifetime::Session,
                    generation: 0,
                    range: None,
                },
                start: 0.0,
                duration: 1.0,
            }),
        );
        region.automation = vec![
            curve(20, serde_json::json!({"port": "gain"}), &[(0.0, 1.0)]),
            curve(21, serde_json::json!({"port": "pan"}), &[(0.0, -0.5)]),
        ];
        multitrack.tracks[0].take_lanes[0].regions = vec![region];
        let table = HashMap::from([(
            crate::SourceId(1),
            SourceInfo {
                buffer: 5,
                channels: 1,
                duration: None,
            },
        )]);
        let plan = plan(&multitrack, 48_000.0, &table);
        let ports: Vec<&str> = plan.tracks[0].clips[0]
            .curves
            .iter()
            .map(|c| c.port.as_str())
            .collect();
        assert_eq!(ports, ["gain", "pan"]);
    }

    /// **A plan makes the tables of the curves that moved and no other**, and
    /// is the plan made from nothing: a level makes none, one curve's points
    /// its own, a VCA's curve its own and the product over each member.
    #[test]
    fn a_plan_makes_again_only_the_tables_that_moved() {
        let mut multitrack = Multitrack::default();
        let curve = |id: u64, value: f64| {
            let mut curve = Automation::new(
                NodeId(id),
                crate::Opaque(serde_json::json!({"port": "gain"})),
            );
            curve.points = [0.0, 60.0]
                .map(|at| crate::Point {
                    at: Second(at),
                    value,
                    data: crate::Opaque::default(),
                })
                .to_vec();
            curve
        };
        for k in 1..=8u64 {
            let mut track = Track::new(NodeId(10 * k), NodeId(10 * k + 1));
            track.automation.push(curve(10 * k + 2, 0.5));
            multitrack.tracks.push(track);
        }
        // the last scales the first two
        let vca = serde_json::json!({"id": 900, "members": [10, 20], "vca": 80});
        multitrack.links.push(serde_json::from_value(vca).unwrap());
        let sources = HashMap::new();
        let mut tables = Tables::default();
        let mut planned = |multitrack: &Multitrack| {
            let plan = plan_voiced(
                multitrack,
                48_000.0,
                &sources,
                &BTreeSet::new(),
                &mut tables,
            );
            assert_eq!(plan, plan_anew(multitrack, &sources), "the same plan");
            (tables.made(), plan)
        };
        let (made, first) = planned(&multitrack);
        assert!(made >= 8);
        multitrack.tracks[0].level = 0.25;
        let (made, second) = planned(&multitrack);
        assert_eq!(made, 0, "a level makes none");
        let shared = |plan: &Plan, k: usize| plan.tracks[k].curves[0].table.clone();
        assert!(
            shared(&first, 0).is(&shared(&second, 0)),
            "and compares none"
        );
        multitrack.tracks[3].automation[0].points[0].value = 0.75;
        assert_eq!(planned(&multitrack).0, 1, "a curve, its own");
        multitrack.tracks[7].automation[0].points[0].value = 0.75;
        assert_eq!(planned(&multitrack).0, 3, "a VCA's, and its members'");
    }

    fn plan_anew(multitrack: &Multitrack, sources: &HashMap<SourceId, SourceInfo>) -> Plan {
        plan(multitrack, 48_000.0, sources)
    }
}
