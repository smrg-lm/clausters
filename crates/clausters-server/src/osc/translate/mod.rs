//! OSC message -> engine command translation, shared between the real-time
//! server ([`crate::osc::server`]) and the NRT renderer
//! ([`crate::server::render`]).
//!
//! [`CmdTranslator`] owns everything that turning a message into fully built
//! [`Cmd`]s requires: the def tables, the node->def mirror that resolves
//! `/node_set` control names, and the auto node-ID counter. It covers the
//! schedulable subset of the protocol (`/synth_new`, node/group commands,
//! `/bus_set`) plus the synchronous def-table commands (`/def_send synth`, `/def_free`).
//! Buffer commands parse into NRT jobs with [`parse_buffer_msg`].
//!
//! # Where things live
//!
//! - `graph` -- instancing a GraphDef: its private buses, its member nodes and
//!   the named surface they answer to.
//! - `midi` -- the bindings, and the voices a channel-voice message actuates.
//! - `queries` -- what the translator *reports*: the def tables, the buffer
//!   pool and the tree mirror, as reply arguments.
//! - `buffers` -- the `/buffer_*` commands, parsed into NRT jobs.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rosc::OscType;

use crate::dsp::buffer::{Buffer, BufferPool, empty_pool_with};
use crate::dsp::{
    Limits, MAX_UGEN_CMD_ARGS, NUM_AUDIO_BUSES, NUM_CONTROL_BUSES, UGenCmd, ugen_cmd_selector,
};
#[cfg(feature = "faust")]
use crate::faust::synth::{FaustDef, FaustSynth};
use crate::midi::{ChannelVoiceMessage, MidiBinding, MidiBindings, convert};
use crate::node::{AddAction, Birth, Group, Place, ROOT_NODE_ID, SynthNode};
use crate::osc::args::Args;
#[cfg(feature = "synth")]
use crate::osc::graph::ugen_usage;
use crate::osc::graph::{BusUsage, GroupOrder, MirrorBody, TreeMirror};
use crate::osc::graphdef::{
    BusRate, ControlValue, GraphDefSpec, GraphInstance, GraphVoice, MAX_GRAPH_DEPTH, MemberKind,
    ResolvedSurface, VOICE_SLOT, bus_channel, graph_audio_reserved, graph_control_reserved,
};
use crate::server::engine::Cmd;
use crate::server::meters::Meters;
use crate::server::nrt::NrtJob;
#[cfg(feature = "synth")]
use crate::synthdef::instance::UGenSynth;
#[cfg(feature = "synth")]
use crate::synthdef::{SynthDef, SynthDefSpec, compile, default_spec};
use clausters_core::wire::registry::{NodeIdPartition, Registry};

#[cfg(feature = "faust")]
use crate::osc::graph::faust_usage;

mod buffers;
mod events;
mod graph;
mod typed;
pub use typed::Control;
pub(crate) mod midi;
#[cfg(all(
    any(feature = "plugin-clap", feature = "plugin-vst3"),
    target_os = "linux"
))]
pub(crate) mod plugin;
mod queries;
#[cfg(any(feature = "synth", feature = "faust"))]
pub(crate) mod voices;

pub use buffers::{BUFFER_JOBS, parse_buffer_gen, parse_buffer_msg};
pub(crate) use buffers::{allocated, mirror_buffer, pooled, readable};

/// What a live node was built from, mirrored per node ID so `/node_set` can
/// resolve control names off the audio thread.
#[derive(Clone)]
pub enum NodeDef {
    #[cfg(feature = "synth")]
    UGen(Arc<SynthDef>),
    #[cfg(feature = "faust")]
    Faust(Arc<FaustDef>),
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    Plugin(
        Arc<crate::plugin::PluginDef>,
        u64,
        Arc<crate::plugin::PluginAdmin>,
    ),
    /// A `Voices` node of a SynthDef or a FaustDef.
    #[cfg(any(feature = "synth", feature = "faust"))]
    Voices(Arc<voices::VoicesDef>),
    /// What sends what it reads out of a MIDI port, by the port's name.
    MidiOut(Arc<str>),
}

impl NodeDef {
    #[cfg_attr(
        not(any(
            feature = "synth",
            feature = "faust",
            all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            )
        )),
        allow(unused_variables)
    )]
    pub fn control_index(&self, name: &str) -> Option<u32> {
        match self {
            #[cfg(feature = "synth")]
            NodeDef::UGen(def) => def.control_index(name),
            #[cfg(feature = "faust")]
            NodeDef::Faust(def) => def.control_index(name),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            NodeDef::Plugin(def, ..) => def.control_index(name),
            #[cfg(any(feature = "synth", feature = "faust"))]
            NodeDef::Voices(v) => v.control_index(name),
            NodeDef::MidiOut(_) => (name == "notes").then_some(0),
        }
    }

    /// Whether a node of this def reads notes: a plugin, a `Voices` node.
    pub fn reads_notes(&self) -> bool {
        match self {
            NodeDef::MidiOut(_) => true,
            #[cfg(any(feature = "synth", feature = "faust"))]
            NodeDef::Voices(_) => true,
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            NodeDef::Plugin(..) => true,
            // A plugin-only build has no other variant left for this arm.
            #[allow(unreachable_patterns)]
            _ => false,
        }
    }

    /// **Whether a node of this def may act on the nodes beside it, or on its
    /// group, when it ends**: a done action past freeing or pausing the node
    /// itself, or one a signal or a control says.
    pub fn acts_around(&self) -> bool {
        match self {
            #[cfg(feature = "synth")]
            NodeDef::UGen(def) => def.acts_around(),
            #[allow(unreachable_patterns)]
            _ => false,
        }
    }

    /// Whether a note may carry one of the node's controls -- a voice's, set
    /// for that note alone. A plugin's controls are the instance's.
    pub fn takes_note_controls(&self) -> bool {
        #[cfg(any(feature = "synth", feature = "faust"))]
        if let NodeDef::Voices(_) = self {
            return true;
        }
        false
    }

    /// Control name by index, for `/group_queryTree.reply`.
    #[cfg_attr(
        not(any(
            feature = "synth",
            feature = "faust",
            all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            )
        )),
        allow(unused_variables)
    )]
    pub fn control_name(&self, index: usize) -> Option<&str> {
        match self {
            #[cfg(feature = "synth")]
            NodeDef::UGen(def) => def.control_names.get(index).map(String::as_str),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            NodeDef::Plugin(def, ..) => def.names.get(index).map(String::as_str),
            #[cfg(feature = "faust")]
            NodeDef::Faust(def) => match index.checked_sub(def.params.len()) {
                None => def.params.get(index).map(|p| p.name.as_str()),
                Some(at) => crate::faust::node::reserved(def.sidechain(), def.reduction)
                    .nth(at)
                    .map(|(name, _)| name),
            },
            #[cfg(any(feature = "synth", feature = "faust"))]
            NodeDef::Voices(v) => match index == v.controls {
                true => Some("notes"),
                false => v.inner.control_name(index),
            },
            NodeDef::MidiOut(_) => (index == 0).then_some("notes"),
        }
    }

    /// Number of addressable UGens (`/node_ugenCmd`), or `None` for defs with no UGen
    /// vector (a Faust synth is one opaque block, not a UGen graph).
    fn ugen_count(&self) -> Option<usize> {
        match self {
            #[cfg(feature = "synth")]
            NodeDef::UGen(def) => Some(def.ugens.len()),
            #[cfg(feature = "faust")]
            NodeDef::Faust(_) => None,
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            NodeDef::Plugin(..) => None,
            #[cfg(any(feature = "synth", feature = "faust"))]
            NodeDef::Voices(v) => v.inner.ugen_count(),
            NodeDef::MidiOut(_) => None,
        }
    }

    /// Default control values of a fresh instance.
    fn control_defaults(&self) -> Vec<f32> {
        match self {
            #[cfg(feature = "synth")]
            NodeDef::UGen(def) => def.control_defaults.clone(),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            NodeDef::Plugin(def, ..) => def.defaults.clone(),
            #[cfg(feature = "faust")]
            NodeDef::Faust(def) => {
                // UI params at their inits, then the reserved controls
                let reserved = crate::faust::node::reserved(def.sidechain(), def.reduction);
                let params = def.params.iter().map(|p| p.init);
                params.chain(reserved.map(|(_, value)| value)).collect()
            }
            #[cfg(any(feature = "synth", feature = "faust"))]
            NodeDef::Voices(v) => {
                let mut defaults = v.inner.control_defaults();
                defaults.push(-1.0);
                defaults
            }
            NodeDef::MidiOut(_) => vec![-1.0],
        }
    }

    /// Bus usage of an instance with these control values.
    #[cfg_attr(
        not(any(
            feature = "synth",
            feature = "faust",
            all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            )
        )),
        allow(unused_variables)
    )]
    fn usage(&self, controls: &[f32]) -> (BusUsage, Vec<u32>) {
        match self {
            #[cfg(feature = "synth")]
            NodeDef::UGen(def) => ugen_usage(def, controls),
            #[cfg(feature = "faust")]
            NodeDef::Faust(def) => faust_usage(def, controls),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            NodeDef::Plugin(def, ..) => def.usage(controls),
            // Every voice reads and writes the buses one would.
            #[cfg(any(feature = "synth", feature = "faust"))]
            NodeDef::Voices(v) => v.inner.usage(&controls[..v.controls.min(controls.len())]),
            NodeDef::MidiOut(_) => (BusUsage::default(), Vec::new()),
        }
    }
}

/// A node on its way into the engine, as the tables here will hold it
/// ([`CmdTranslator::admit_synth`]).
struct Contender {
    birth: Birth,
    /// `None` for a group.
    def: Option<NodeDef>,
    body: MirrorBody,
    target: i32,
    action: AddAction,
}

/// A def's spare instance, keyed by def name, with the def it was built for.
#[cfg(all(
    any(feature = "plugin-clap", feature = "plugin-vst3"),
    target_os = "linux"
))]
type PluginSpares = HashMap<
    String,
    (
        Arc<crate::plugin::PluginDef>,
        Box<crate::plugin::PluginSynth>,
    ),
>;

pub struct CmdTranslator {
    latency: HashMap<i32, usize>,
    compensation_identity: HashMap<i32, u64>,
    /// The nodes that bring what is heard live ([`Self::live_node`]).
    live: HashSet<i32>,
    compensation_objects: HashMap<i32, usize>,
    next_compensation_identity: u64,
    audio_bus_count: usize,
    /// How many control buses the engine has: the range of a control that
    /// names one.
    #[cfg_attr(
        not(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        )),
        allow(dead_code)
    )]
    control_bus_count: usize,
    /// The control buses themselves, for a server that has them: what a
    /// control mapped to one was left at when the map is undone.
    pub(crate) control_buses: Option<crate::dsp::ControlBuses>,
    compensation_report: crate::dsp::compensation::Report,
    compensation_dirty: bool,
    /// The groups a sort was asked of while [`CmdTranslator::sort_once`] holds
    /// them, in the order they were; `None` where a sort is done as asked.
    unsorted: Option<Vec<i32>>,
    /// The mirror's revision the current plan was built from; `None` before
    /// the first.
    compensation_revision: Option<u64>,
    /// Faust instances bake the sample rate in at `/synth_new` time.
    #[cfg_attr(
        not(any(
            feature = "faust",
            all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            )
        )),
        allow(dead_code)
    )]
    sample_rate: f32,
    /// The engine's random generators, which every synth built here draws
    /// from ([`crate::dsp::rand`]). It belongs to the engine -- one per server
    /// or per offline render -- rather than to the process, so a score's
    /// noise depends only on the score and on the seed, never on what else
    /// the process built. A translator of its own starts with a table of its
    /// own, from entropy; a server's is handed the engine's
    /// ([`CmdTranslator::set_generators`]).
    generators: Arc<crate::dsp::rand::Generators>,
    /// The load table the synths built here hand their I/O threads (`DiskIn`,
    /// `DiskOut`). A table nobody reads until [`CmdTranslator::set_meters`]
    /// hands over the server's -- which an offline render and a test never do,
    /// having no `/server_load` to answer.
    #[cfg_attr(not(feature = "synth"), allow(dead_code))]
    meters: Arc<Meters>,
    /// Where within its first sample the bundle being translated falls,
    /// scsynth's subsample offset (`[0, 1)`; 0 outside a timed bundle): what
    /// a synth built for it reports through `SubsampleOffset`
    /// ([`CmdTranslator::set_subsample`]).
    #[cfg_attr(not(feature = "synth"), allow(dead_code))]
    subsample: f32,
    /// Whether what is translated runs at once
    /// ([`CmdTranslator::translate_now`]), and not at a time of its own.
    now: bool,
    /// Loaded SynthDefs; starts with the built-in "default".
    #[cfg(feature = "synth")]
    pub synth_defs: HashMap<String, Arc<SynthDef>>,
    /// Mirror of which def each live node was built from. Maintained from
    /// `/synth_new` and from collected garbage (see [`CmdTranslator::forget_node`]).
    pub node_defs: HashMap<i32, NodeDef>,
    /// **Which node each id names here**: the one the mirror, `node_defs` and
    /// every other table by id describe. An end or a rejection that comes back
    /// from the engine is of this one or of another the id has named, and only
    /// the first forgets anything ([`CmdTranslator::forget_ended`]).
    born: HashMap<i32, Birth>,
    /// The nodes asked for under an id that is still taken here, oldest first.
    /// The engine decides: the one before may have ended by itself and not be
    /// back yet, and then the newcomer lives; else it is rejected, and the
    /// node that lives is untouched by the attempt.
    contenders: HashMap<i32, Vec<Contender>>,
    /// The serial of the next group ([`Birth::Group`]).
    next_group: u64,
    /// Registry of the server's auto node-id range (`/synth_new -1`, GraphDef
    /// members): ids return on `/node_end` (or on engine rejection), so the
    /// range recycles instead of counting up. Sized by the node-id partition
    /// (`NodeIdPartition::from_max_nodes`).
    auto_ids: Registry,
    /// Compiled Faust defs by name, refcounted (every instance holds a clone).
    #[cfg(feature = "faust")]
    pub faust_defs: HashMap<String, Arc<FaustDef>>,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    pub plugin_defs: HashMap<String, Arc<crate::plugin::PluginDef>>,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    offline_plugins: bool,
    /// The synths are an offline render's: their streams wait for their
    /// threads (`BuildCtx::offline`).
    pub(crate) offline: bool,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    /// The live engine's counters, read for the device callback length a new
    /// plugin pipeline must cover; `None` reads as no callback yet.
    pub(crate) device: Option<Arc<crate::server::engine::Counters>>,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    /// **The controls set of a node whose plugin's state is being loaded**,
    /// since the load was asked for: they came after it, so they stand over
    /// what it brings.
    pub(crate) loading: HashMap<i32, std::collections::BTreeMap<u32, f32>>,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    /// One ready instance per plugin def, built off the network thread, so a
    /// `/synth_new` takes a running helper instead of starting one.
    plugin_spares: std::cell::RefCell<PluginSpares>,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    /// Defs whose spare a `/synth_new` just took, for the server to rebuild.
    spare_requests: std::cell::RefCell<Vec<String>>,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    plugin_note_queues: HashMap<plugin::MidiAddress, std::collections::VecDeque<i32>>,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    plugin_note_counts: HashMap<i32, usize>,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    next_plugin_note: i32,
    /// Network-side tree mirror: topology, per-node controls and bus usage,
    /// auto-sorted groups. Fed by the same commands the engine gets.
    pub mirror: TreeMirror,
    /// Mirror of the engine's buffer pool, kept in step with `/buffer_*` results
    /// (installed by the server). Read when building a Faust instance so its
    /// `soundfile` zones can be filled from a server buffer.
    pub buffers: BufferPool,
    /// Per-channel MIDI bindings and the live voice table. Channel-voice
    /// messages actuate nodes through [`Self::translate_midi`].
    pub midi: MidiBindings,
    /// What the MIDI outputs' nodes send, where they are offered.
    pub midi_outs: Option<crate::midi::outs::Outs>,
    /// Loaded GraphDefs by name, the live instances by their group id,
    /// and the private-bus allocators they draw from.
    pub graph_defs: HashMap<String, Arc<GraphDefSpec>>,
    pub graph_instances: HashMap<i32, GraphInstance>,
    /// Per-voice sub-graphs spawned by `/graph_newVoice` (or MIDI notes), keyed by
    /// their sub-group id.
    pub graph_voices: HashMap<i32, GraphVoice>,
    /// The members marked `ends`, by node id, and the group each one's
    /// graph is: what [`CmdTranslator::member_ended`] frees.
    pub graph_ends: HashMap<i32, i32>,
    /// Slots whose last member just ended on its own: nothing is left in
    /// them to run, so the server frees them ([`CmdTranslator::take_emptied_slots`]).
    emptied_slots: Vec<i32>,
    graph_audio_buses: Registry,
    graph_control_buses: Registry,
    /// The event buses an instrument binding's node reads: the top half of
    /// the event-bus space, as the graphs' share of the audio buses is.
    binding_buses: Registry,
    /// Boot-time pool capacities. `max_group_children` sizes every non-root
    /// group this translator builds (`/group_new`, `/synth_new`'s graph subgroups);
    /// `max_ugen_inputs` caps accepted inputs when compiling a def; the buffer
    /// pool `buffers` is already sized to `max_buffers` (its `len()` is the
    /// buffer-index bound). Kept so `/server_query` can report them.
    limits: Limits,
}

impl CmdTranslator {
    /// Translator with the default bus counts and pool limits (used by the NRT
    /// renderer and tests). The live server passes its configured counts via
    /// [`with_limits`](Self::with_limits).
    pub fn new(sample_rate: f32) -> Self {
        Self::with_buses(sample_rate, NUM_AUDIO_BUSES, NUM_CONTROL_BUSES)
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Reseeds the generators from `seed` -- how a caller asks for *this*
    /// take rather than a new one. The offline renderer calls it with the
    /// seed it resolved (see [`crate::server::render::RenderConfig::seed`])
    /// before the render runs; a running server reseeds through the engine
    /// instead (`Cmd::Seed`), since its audio thread is drawing.
    pub fn set_seed(&mut self, seed: u64) {
        self.generators.reseed(seed);
    }

    /// Hands over the engine's generators, so the synths built here draw
    /// from the table the engine reseeds.
    pub fn set_generators(&mut self, generators: Arc<crate::dsp::rand::Generators>) {
        self.generators = generators;
    }

    /// Builds the plugin nodes made here as an offline render's are: each
    /// block waits for its helper's result rather than playing silence when
    /// the result is late. The offline renderer turns it on; so does a test
    /// that drives the engine by hand and asserts what a block holds, which
    /// a live helper only promises when the machine keeps its deadline.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    pub fn set_offline_plugins(&mut self, offline: bool) {
        self.offline_plugins = offline;
    }

    /// The generators the synths built here draw from.
    pub fn generators(&self) -> &Arc<crate::dsp::rand::Generators> {
        &self.generators
    }

    /// Hands over the server's load table, so the disk threads of the synths
    /// built from here on are read by `/server_load`.
    pub fn set_meters(&mut self, meters: Arc<Meters>) {
        self.meters = meters;
    }

    /// Configured bus counts with default pool limits.
    pub fn with_buses(sample_rate: f32, audio_buses: usize, control_buses: usize) -> Self {
        Self::with_limits(sample_rate, audio_buses, control_buses, Limits::default())
    }

    /// Fully configured: bus counts plus the boot-time pool [`Limits`].
    pub fn with_limits(
        sample_rate: f32,
        audio_buses: usize,
        control_buses: usize,
        limits: Limits,
    ) -> Self {
        let limits = limits.clamped();
        // The top half of each bus space is private to GraphDef instances --
        // a share of what was configured rather than a fixed count, so booting
        // a server with more buses actually buys a multitrack more tracks.
        let audio_reserved = graph_audio_reserved(audio_buses);
        let control_reserved = graph_control_reserved(control_buses);
        // Every node-id range scales from the node table's capacity -- the
        // resource that actually bounds concurrent nodes (shared formula,
        // reported to clients over `/server_query`).
        let partition = NodeIdPartition::from_max_nodes(limits.max_nodes);
        #[cfg(feature = "synth")]
        let synth_defs = {
            let mut synth_defs = HashMap::new();
            let default = compile(default_spec()).expect("built-in default def must compile");
            synth_defs.insert(default.name.clone(), Arc::new(default));
            synth_defs
        };
        Self {
            latency: HashMap::new(),
            compensation_identity: HashMap::new(),
            live: HashSet::new(),
            compensation_objects: HashMap::new(),
            next_compensation_identity: 0,
            audio_bus_count: audio_buses,
            control_bus_count: control_buses,
            control_buses: None,
            compensation_report: Default::default(),
            compensation_dirty: false,
            unsorted: None,
            compensation_revision: None,
            sample_rate,
            generators: crate::dsp::rand::Generators::seeded(
                clausters_core::math::rng::entropy_seed(),
            ),
            meters: Meters::detached(),
            #[cfg(feature = "synth")]
            synth_defs,
            node_defs: HashMap::new(),
            born: HashMap::new(),
            contenders: HashMap::new(),
            next_group: 1,
            auto_ids: Registry::new(partition.auto_base, partition.auto_capacity),
            #[cfg(feature = "faust")]
            faust_defs: HashMap::new(),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            plugin_defs: HashMap::new(),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            offline_plugins: false,
            offline: false,
            subsample: 0.0,
            now: false,
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            device: None,
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            loading: Default::default(),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            plugin_spares: Default::default(),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            spare_requests: Default::default(),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            plugin_note_queues: HashMap::new(),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            plugin_note_counts: HashMap::new(),
            #[cfg(all(
                any(feature = "plugin-clap", feature = "plugin-vst3"),
                target_os = "linux"
            ))]
            next_plugin_note: -2,
            mirror: TreeMirror::new(),
            buffers: empty_pool_with(limits.max_buffers),
            midi: MidiBindings::new(partition.midi_base, partition.midi_capacity),
            midi_outs: None,
            graph_defs: HashMap::new(),
            graph_instances: HashMap::new(),
            graph_voices: HashMap::new(),
            graph_ends: HashMap::new(),
            emptied_slots: Vec::new(),
            graph_audio_buses: Registry::new((audio_buses - audio_reserved) as i64, audio_reserved),
            graph_control_buses: Registry::new(
                (control_buses - control_reserved) as i64,
                control_reserved,
            ),
            binding_buses: {
                let half = clausters_core::wire::ids::binding_event_reserved(limits.event_buses);
                Registry::new((limits.event_buses - half) as i64, half)
            },
            limits,
        }
    }

    /// **Starts over for the engine behind `handle`**, which has none of the
    /// nodes of the one before: the tree, the ids and everything kept by node
    /// are new, and what is the server's -- the defs, the buffers, the MIDI
    /// bindings (`OscServer`'s `bind_again`) -- stays. Answers the nodes that were
    /// there, each with whether it was a group and the name it had.
    pub(in crate::osc) fn renew(
        &mut self,
        handle: &crate::server::engine::EngineHandle,
    ) -> Vec<(i32, bool, String)> {
        let mut ended: Vec<(i32, bool, String)> = self
            .born
            .iter()
            .map(|(&id, birth)| {
                let group = matches!(birth, Birth::Group(_));
                (id, group, self.group_name(id).to_string())
            })
            .collect();
        // the ones inside before the groups they were in, as a group's end is
        // told; ids are given from the outside in
        ended.sort_unstable_by_key(|(id, group, _)| (*group, std::cmp::Reverse(*id)));
        let mut next = Self::with_limits(
            handle.sample_rate,
            handle.audio_buses,
            handle.control_buses().len(),
            handle.limits,
        );
        next.control_buses = Some(handle.control_buses().clone());
        next.set_meters(Arc::clone(handle.meters()));
        next.set_generators(Arc::clone(handle.generators()));
        next.offline = self.offline;
        // a serial or an identity is never given twice: what the old engine
        // still hands back is told from what the new one has
        next.next_group = self.next_group;
        next.next_compensation_identity = self.next_compensation_identity;
        next.mirror.after(&self.mirror);
        next.buffers = std::mem::take(&mut self.buffers);
        next.midi.after(&mut self.midi);
        next.midi_outs = self.midi_outs.take();
        if let Some(outs) = &mut next.midi_outs {
            outs.all_ended();
        }
        next.graph_defs = std::mem::take(&mut self.graph_defs);
        #[cfg(feature = "synth")]
        {
            next.synth_defs = std::mem::take(&mut self.synth_defs);
        }
        #[cfg(feature = "faust")]
        {
            next.faust_defs = std::mem::take(&mut self.faust_defs);
        }
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        {
            next.plugin_defs = std::mem::take(&mut self.plugin_defs);
            next.offline_plugins = self.offline_plugins;
            next.device = Some(handle.shared_counters());
            // a spare is made for a rate: those there were are asked for again
            next.spare_requests = std::mem::take(&mut self.spare_requests);
            let spares = self.plugin_spares.borrow();
            next.spare_requests.get_mut().extend(spares.keys().cloned());
        }
        *self = next;
        ended
    }

    /// A non-root group sized to the configured `--max-graph-children`.
    fn new_group(&mut self) -> Group {
        let serial = self.next_group;
        self.next_group += 1;
        Group {
            serial,
            ..Group::with_capacity(self.limits.max_group_children)
        }
    }

    /// **A synth goes to the engine as node `id`, and its place here with
    /// it**: every synth's one way in. Answers its parent when the id is its
    /// own from now on, and `None` while another node holds it
    /// ([`Self::contenders`]).
    #[allow(clippy::too_many_arguments)]
    fn admit_synth(
        &mut self,
        id: i32,
        def_name: &str,
        made: (Box<dyn SynthNode>, NodeDef),
        controls: Vec<f32>,
        target: i32,
        action: AddAction,
        cmds: &mut Vec<Cmd>,
    ) -> Option<i32> {
        let (synth, def) = made;
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        let (synth, def) = {
            let (mut synth, mut def) = (synth, def);
            if let Some(admin) = synth.settle()
                && let NodeDef::Plugin(_, generation, held) = &mut def
            {
                (*generation, *held) = (synth.incarnation(), admin);
            }
            (synth, def)
        };
        if let (NodeDef::MidiOut(port), Some(outs)) = (&def, &mut self.midi_outs) {
            outs.made(id, port);
        }
        let (usage, bus_controls) = def.usage(&controls);
        let usage = usage.clamp_audio(self.audio_bus_count);
        let birth = Birth::of_synth(synth.as_ref());
        cmds.push(Cmd::AddSynth {
            id,
            target,
            action,
            synth,
            usage: crate::dsp::StageMask::of(&usage),
        });
        let body = MirrorBody::Synth {
            def_name: def_name.to_string(),
            controls,
            usage: Box::new(usage),
            bus_controls,
            maps: Vec::new(),
        };
        self.admit(
            id,
            Contender {
                birth,
                def: Some(def),
                body,
                target,
                action,
            },
        )
    }

    /// [`Self::admit_synth`], for a group.
    fn admit_group(
        &mut self,
        id: i32,
        auto: bool,
        target: i32,
        action: AddAction,
        cmds: &mut Vec<Cmd>,
    ) -> Option<i32> {
        let group = self.new_group();
        let birth = Birth::of_group(&group);
        cmds.push(Cmd::AddGroup {
            id,
            target,
            action,
            group,
        });
        self.admit(
            id,
            Contender {
                birth,
                def: None,
                body: MirrorBody::group(auto),
                target,
                action,
            },
        )
    }

    fn admit(&mut self, id: i32, node: Contender) -> Option<i32> {
        if self.mirror.get(id).is_some() {
            self.contenders.entry(id).or_default().push(node);
            return None;
        }
        // The one before was freed and is not back yet: what is still kept of
        // it goes now, since its end will no longer be this id's.
        if self.born.contains_key(&id) {
            self.forget_node(id);
        }
        self.born.insert(id, node.birth);
        if let Some(def) = node.def {
            self.node_defs.insert(id, def);
        }
        self.mirror
            .insert(id, node.body, node.target, node.action)
            .ok()
    }

    /// **The engine is done with a node**: freed, or never let in. Forgets it
    /// if the id still names it here, and answers whether it did; the first of
    /// those that waited for the id then has it.
    pub fn forget_ended(&mut self, id: i32, birth: Birth) -> bool {
        if self.born.get(&id) != Some(&birth) {
            if let Some(waiting) = self.contenders.get_mut(&id) {
                waiting.retain(|node| node.birth != birth);
                if waiting.is_empty() {
                    self.contenders.remove(&id);
                }
            }
            return false;
        }
        self.forget_node(id);
        if let Some(mut waiting) = self.contenders.remove(&id) {
            let next = waiting.remove(0);
            if !waiting.is_empty() {
                self.contenders.insert(id, waiting);
            }
            self.admit(id, next);
        }
        true
    }

    /// Whether the id of an ended node already names another.
    pub fn renamed(&self, id: i32, ended: Birth) -> bool {
        self.born.get(&id).is_some_and(|now| *now != ended)
    }

    /// Total defs of both families, for `/server_status.reply`.
    pub fn def_count(&self) -> usize {
        #[allow(unused_mut)]
        let mut n = 0;
        #[cfg(feature = "synth")]
        {
            n += self.synth_defs.len();
        }
        #[cfg(feature = "faust")]
        {
            n += self.faust_defs.len();
        }
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        {
            n += self.plugin_defs.len();
        }
        n
    }

    /// Sets where within its first sample the bundle being translated falls,
    /// for the synths it builds: `exact` is the bundle's time in samples, the
    /// node starting at the sample nearest it, and the offset is scsynth's,
    /// `exact + 1/2` less its floor. A bundle that is not timed is `None`, 0.
    pub fn set_subsample(&mut self, exact: Option<f64>) {
        self.subsample = exact.map_or(0.0, |t| {
            let x = t + 0.5;
            (x - x.floor()) as f32
        });
    }

    /// Builds a synth instance from either def table. Faust instantiation
    /// (`createCDSPInstance` + `init`) allocates -- fine, this never runs on
    /// the audio thread; the boxed instance reaches it fully built.
    pub fn make_synth(&self, name: &str) -> Result<(Box<dyn SynthNode>, NodeDef), String> {
        #[cfg(feature = "synth")]
        if let Some(def) = self.synth_defs.get(name) {
            let synth = Box::new(UGenSynth::built(
                Arc::clone(def),
                self.sample_rate,
                &self.generators,
                Arc::clone(&self.meters),
                self.offline,
                self.subsample,
            ));
            return Ok((synth, NodeDef::UGen(Arc::clone(def))));
        }
        #[cfg(feature = "faust")]
        if let Some(def) = self.faust_defs.get(name) {
            let synth = FaustSynth::new(Arc::clone(def), self.sample_rate, &self.buffers)?;
            return Ok((Box::new(synth), NodeDef::Faust(Arc::clone(def))));
        }
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        if let Some(def) = self.plugin_defs.get(name) {
            let synth = if self.offline_plugins {
                crate::plugin::PluginSynth::offline(Arc::clone(def), self.sample_rate)?
            } else {
                let depth = def.live_depth(self.device_frames());
                // A spare of a def since replaced, or sized for a shorter
                // callback than the device now runs, is not this def's.
                let spare = self
                    .plugin_spares
                    .borrow_mut()
                    .remove(name)
                    .filter(|(of, spare)| Arc::ptr_eq(of, def) && spare.depth() >= depth);
                self.spare_requests.borrow_mut().push(name.to_string());
                match spare {
                    Some((_, synth)) => *synth,
                    None => crate::plugin::PluginSynth::new(
                        Arc::clone(def),
                        self.sample_rate,
                        self.device_frames(),
                    )?,
                }
            };
            let generation = synth.incarnation();
            let admin = synth.administration();
            return Ok((
                Box::new(synth),
                NodeDef::Plugin(Arc::clone(def), generation, admin),
            ));
        }
        if let Some(port) = clausters_core::wire::midi::out_port(name) {
            if self.midi_outs.is_none() {
                return Err(format!(
                    "{name}: a server has no MIDI outputs, which are an application's"
                ));
            }
            let node = crate::node::midi_out::MidiOutNode::default();
            return Ok((Box::new(node), NodeDef::MidiOut(Arc::from(port))));
        }
        Err(format!("SynthDef not found: {name}"))
    }

    /// **The defs of the MIDI outputs are offered from here on**
    /// ([`crate::midi::outs`]), to an application that takes what they send.
    pub fn offer_midi_outputs(&mut self) {
        self.midi_outs.get_or_insert_default();
    }

    /// Defs whose spare was taken since the last call.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    pub(crate) fn take_spare_requests(&self) -> Vec<String> {
        std::mem::take(&mut self.spare_requests.borrow_mut())
    }

    /// Whether `name` has a spare waiting.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    pub(crate) fn has_spare(&self, name: &str) -> bool {
        self.plugin_spares.borrow().contains_key(name)
    }

    /// Keep a spare built for `def` while `def` is still the one under
    /// `name`; otherwise it is handed back, for the caller to drop.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    pub(crate) fn offer_spare(
        &self,
        name: String,
        def: Arc<crate::plugin::PluginDef>,
        synth: Box<crate::plugin::PluginSynth>,
    ) -> Option<Box<crate::plugin::PluginSynth>> {
        let current = self
            .plugin_defs
            .get(&name)
            .is_some_and(|d| Arc::ptr_eq(d, &def));
        let mut spares = self.plugin_spares.borrow_mut();
        if !current || spares.contains_key(&name) {
            return Some(synth);
        }
        spares.insert(name, (def, synth));
        None
    }

    /// Hand back the spares whose def was freed or replaced.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    pub(crate) fn stale_spares(&self) -> Vec<Box<crate::plugin::PluginSynth>> {
        let mut spares = self.plugin_spares.borrow_mut();
        let stale: Vec<String> = spares
            .iter()
            .filter(|(name, (def, _))| {
                !self
                    .plugin_defs
                    .get(*name)
                    .is_some_and(|d| Arc::ptr_eq(d, def))
            })
            .map(|(name, _)| name.clone())
            .collect();
        stale
            .iter()
            .filter_map(|name| spares.remove(name).map(|(_, synth)| synth))
            .collect()
    }

    /// The longest device callback the live engine has run, in frames.
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    pub(crate) fn device_frames(&self) -> u32 {
        self.device.as_ref().map_or(0, |c| {
            c.device_frames.load(std::sync::atomic::Ordering::Relaxed)
        })
    }

    /// A group's `/group_name`, `""` when it has none (and for a synth). What
    /// `/node_start` names the newborn with.
    pub fn group_name(&self, id: i32) -> &str {
        self.mirror.name_of(id)
    }

    /// The name of a group that has just died, claimed for its `/node_end`.
    /// The mirror drops a node when its command is translated, so by the time
    /// the engine confirms the death the entry is gone and only the epitaph
    /// is left.
    pub fn take_group_epitaph(&mut self, id: i32) -> String {
        self.mirror
            .take_epitaph(id)
            .map(String::from)
            .unwrap_or_default()
    }

    /// Drops the mirror entries of a node the engine freed or rejected -- and,
    /// for a GraphDef's slot or instance, what `/node_free` would have dropped:
    /// its translator state and its private buses.
    pub fn forget_node(&mut self, id: i32) {
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        {
            self.plugin_note_queues.retain(|(node, ..), _| *node != id);
            self.plugin_note_counts.remove(&id);
        }

        let parent = self.mirror.parent(id);
        self.latency.remove(&id);
        self.compensation_identity.remove(&id);
        self.live.remove(&id);
        self.compensation_objects.remove(&id);
        self.node_defs.remove(&id);
        self.born.remove(&id);
        self.mirror.remove(id);
        self.free_graph_node(id);
        // A slot whose members have all ended has nothing left to run -- a
        // voice released through its gate, whose envelope freed the member.
        // A slot freed whole is out of the mirror before its members come
        // back, so this never names one already going.
        if let Some(slot) = parent
            && self
                .graph_voices
                .get(&slot)
                .is_some_and(|voice| voice.children.is_empty())
            && self.mirror.children(slot).is_some_and(|c| c.is_empty())
            && !self.emptied_slots.contains(&slot)
        {
            self.emptied_slots.push(slot);
        }
    }

    /// **The slots left with nothing to run**, since the last call: each one
    /// a graph voice whose members all ended on their own. The server frees
    /// them, as a member marked `ends` frees its graph, so a def need not mark
    /// a voice's generator for the voice to go when its note does.
    pub fn take_emptied_slots(&mut self) -> Vec<i32> {
        std::mem::take(&mut self.emptied_slots)
    }

    /// **Commands that were built and never ran** -- a cleared timed bundle, an
    /// unrun lane entry: the nodes they would have made never existed, so the
    /// mirror forgets them and a server-minted id goes back to its range. A
    /// shell that ran is empty and has nothing here.
    pub fn forget_unrun(&mut self, cmds: &[Cmd]) {
        for cmd in cmds {
            let (id, birth) = match cmd {
                Cmd::AddSynth { id, synth, .. } => (*id, Birth::of_synth(synth.as_ref())),
                Cmd::AddGroup { id, group, .. } => (*id, Birth::of_group(group)),
                _ => continue,
            };
            self.forget_refused(id, birth);
            self.release_node_id(id);
        }
    }

    /// **Forgets a node that never ran**: [`Self::forget_node`], and a
    /// member's `ends` with it.
    ///
    /// A lane builds a slot ahead of the position and forgets it when new
    /// data comes before it runs. Its graph's state would leak its buses on
    /// every edit, and a stale `ends` would free whatever group took the id
    /// next. (A node the engine freed keeps its `ends` until its `/node_end`,
    /// which is what reads it.)
    pub fn forget_refused(&mut self, id: i32, birth: Birth) {
        if self.born.get(&id) == Some(&birth) {
            self.graph_ends.remove(&id);
        }
        self.forget_ended(id, birth);
    }

    /// Re-sorts every auto group on the ancestor chain starting at `group`,
    /// appending the move commands (and updating the mirror). A removal
    /// invalidates no topological order, so a free asks for it only where the
    /// node freed may have been on a cycle.
    fn resort_from(&mut self, group: Option<i32>, cmds: &mut Vec<Cmd>) {
        let Some(mut group) = group else { return };
        if let Some(unsorted) = &mut self.unsorted {
            if !unsorted.contains(&group) {
                unsorted.push(group);
            }
            return;
        }
        loop {
            if self.mirror.is_auto_group(group)
                && let Some(order) = self.mirror.sorted_children(group)
            {
                self.put_in_order(group, order, cmds);
            }
            match self.mirror.parent(group) {
                Some(parent) => group = parent,
                None => break,
            }
        }
    }

    /// **Does `change` and sorts after it**, what it touched and no more than
    /// once each: a sort in between would be one of nodes half connected, and
    /// the units of a cycle keep the order the last sort left them in.
    fn sort_once<T>(
        &mut self,
        cmds: &mut Vec<Cmd>,
        change: impl FnOnce(&mut Self, &mut Vec<Cmd>) -> T,
    ) -> T {
        let outer = self.unsorted.replace(Vec::new());
        let done = change(self, cmds);
        let held = std::mem::replace(&mut self.unsorted, outer);
        for group in held.unwrap_or_default() {
            self.resort_from(Some(group), cmds);
        }
        done
    }

    /// Puts the children of `group` in `order`, in the engine and in the mirror.
    fn put_in_order(&mut self, group: i32, order: Vec<i32>, cmds: &mut Vec<Cmd>) {
        for pair in order.windows(2) {
            cmds.push(Cmd::MoveNode {
                id: pair[1],
                target: pair[0],
                place: Place::After,
            });
        }
        self.mirror.set_children_order(group, order);
    }

    /// Re-analyzes a synth's bus usage after its controls changed.
    fn refresh_usage(&mut self, id: i32) {
        let Some(def) = self.node_defs.get(&id) else {
            return;
        };
        let Some((_, controls)) = self.mirror.synth_info(id) else {
            return;
        };
        let (base, _) = def.usage(controls);
        let usage = self.mirror.fold_maps_into_usage(id, base);
        self.mirror
            .set_usage(id, usage.clamp_audio(self.audio_bus_count));
    }

    /// After a control change altered a synth's effective bus usage:
    /// re-analyze, ship the fresh masks to the engine (the scheduler keeps
    /// its own copy), and re-sort the parent auto group.
    fn reanalyze_and_resort(&mut self, id: i32, cmds: &mut Vec<Cmd>) {
        self.refresh_usage(id);
        if self.mirror.synth_info(id).is_some() {
            let usage = crate::dsp::StageMask::of(&self.mirror.usage_of(id));
            cmds.push(Cmd::SetUsage { id, usage });
        }
        self.resort_from(self.mirror.parent(id), cmds);
    }

    /// The synth nodes a `/node_set`/`/node_map`/`/node_mapAudio` targets. A synth targets
    /// itself; a **group** propagates the named controls to every synth/faust
    /// in its subtree, recursing through subgroups and stopping at each synth
    /// -- scsynth's group semantics, "transfer the named parameters down to the
    /// subgroups until a synth/faust def is reached". A node whose name has no
    /// matching control is simply skipped (its `control_key` is `None`).
    /// Unknown ids yield an empty list, so the caller can `/fail`.
    ///
    /// A GraphDef instance group is intercepted *before* this (its named
    /// surface, not raw member propagation -- see [`Self::graph_set`]), so it
    /// never reaches here.
    fn control_targets(&self, id: i32) -> Vec<i32> {
        match self.mirror.get(id).map(|n| &n.body) {
            Some(MirrorBody::Synth { .. }) => vec![id],
            Some(MirrorBody::Group { .. }) => {
                let mut out = Vec::new();
                self.collect_subtree_synths(id, &mut out);
                out
            }
            // Not mirrored but a def we know (defensive: a synth whose mirror
            // insert was rejected) still sets itself.
            None if self.node_defs.contains_key(&id) => vec![id],
            None => Vec::new(),
        }
    }

    fn collect_subtree_synths(&self, group: i32, out: &mut Vec<i32>) {
        let Some(children) = self.mirror.children(group) else {
            return;
        };
        for child in children.iter().copied() {
            match self.mirror.get(child).map(|n| &n.body) {
                Some(MirrorBody::Synth { .. }) => out.push(child),
                Some(MirrorBody::Group { .. }) => self.collect_subtree_synths(child, out),
                None => {}
            }
        }
    }

    /// True iff `id` is unknown (neither in the tree mirror nor a node whose
    /// def we still hold), so a `/node_set`/`/node_map` on it should `/fail`. An
    /// empty group is *known* -- propagation is just a no-op.
    fn node_unknown(&self, id: i32) -> bool {
        self.mirror.get(id).is_none() && !self.node_defs.contains_key(&id)
    }

    /// The walk every control command shares: refuse an unknown `id`, read
    /// what the command asks of each synth it targets
    /// ([`Self::control_targets`]) against that synth's def, and only then
    /// write it, so a command refused at its last argument has done nothing.
    /// A synth whose bus usage the writes changed is analyzed again.
    fn for_each_target(
        &mut self,
        id: i32,
        cmds: &mut Vec<Cmd>,
        read: impl Fn(&ControlsOf, &mut Vec<ControlWrite>) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.node_unknown(id) {
            return Err(format!("node {id} not found"));
        }
        let mut asked = Vec::new();
        for node in self.control_targets(id) {
            let Some(def) = self.node_defs.get(&node) else {
                continue;
            };
            let count = match self.mirror.synth_info(node) {
                Some((_, controls)) => controls.len(),
                None => def.control_defaults().len(),
            };
            let of = ControlsOf {
                def,
                count: count as u32,
                alone: node == id,
            };
            let mut writes = Vec::new();
            read(&of, &mut writes)?;
            asked.push((node, writes));
        }
        for (node, writes) in asked {
            let mut hit = false;
            for write in writes {
                hit |= match write {
                    ControlWrite::Set(index, value) => self.write_control(node, index, value, cmds),
                    ControlWrite::Map { index, bus, audio } => {
                        self.map_control(node, index, bus, audio, cmds)
                    }
                };
            }
            if hit {
                self.reanalyze_and_resort(node, cmds);
            }
        }
        Ok(())
    }

    /// Writes one control: the engine command, the mirror's value, and -- an
    /// explicit set clears any mapping on that control, as in scsynth -- the
    /// mirror's map. Returns whether the node's bus usage changed (a control
    /// used as a bus index, or a dropped audio map).
    fn write_control(&mut self, node: i32, index: u32, value: f32, cmds: &mut Vec<Cmd>) -> bool {
        cmds.push(Cmd::SetControl {
            id: node,
            index,
            value,
        });
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        if let Some(set) = self.loading.get_mut(&node) {
            set.insert(index, value);
        }
        let hit = self.mirror.set_control(node, index, value);
        self.mirror.set_map(node, index, -1, false) | hit
    }

    /// Maps one control to a bus (`-1` unbinds): the engine command and the
    /// mirror's map. Returns whether the node's bus usage changed.
    fn map_control(
        &mut self,
        node: i32,
        index: u32,
        bus: i32,
        audio: bool,
        cmds: &mut Vec<Cmd>,
    ) -> bool {
        // Undone, the control stays at what the bus last gave, which is what
        // a query answers from here on.
        if bus < 0
            && let Some(was) = self.mirror.control_bus(node, index)
            && let Some(buses) = &self.control_buses
        {
            let value = buses.get(was);
            // The engine is told it, since a synth that ran no block since
            // the bus changed never read it. One undone at a time of its own
            // reads the bus there.
            if self.now {
                cmds.push(Cmd::SetControl {
                    id: node,
                    index,
                    value,
                });
            }
            self.mirror.set_control(node, index, value);
        }
        cmds.push(Cmd::MapControl {
            id: node,
            index,
            bus,
            audio,
        });
        self.mirror.set_map(node, index, bus, audio)
    }

    /// `/node_map` (control bus) and `/node_mapAudio` (audio bus): bind controls to
    /// buses the synth reads at the start of every block, `bus = -1` to
    /// unbind. Same pair-wise parsing as `/node_set`; an audio map (or mapping a
    /// control used as a bus index) re-analyzes the node's bus usage. Like
    /// `/node_set`, a group target propagates the maps over its subtree.
    fn map_controls(
        &mut self,
        msg: &rosc::OscMessage,
        audio: bool,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        let Some(OscType::Int(id)) = msg.args.first() else {
            return Err("expected: id, then control/bus pairs".into());
        };
        let pairs: Vec<(Control, i32)> = (msg.args[1..].as_chunks::<2>().0.iter())
            .filter_map(|[control, bus]| Some((Control::of(control)?, int_value(bus)?)))
            .collect();
        self.map_node(*id, &pairs, audio, cmds)
    }

    /// `/node_setRange nodeID [ctrl numControls val...]...`: like `/node_set`, but each
    /// group sets a **consecutive range** of controls starting at `ctrl`
    /// (resolved by name or index). A group target propagates over its subtree.
    fn set_controls_n(
        &mut self,
        msg: &rosc::OscMessage,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        let Some(OscType::Int(id)) = msg.args.first() else {
            return Err("expected: id, then (control, numControls, values...) groups".into());
        };
        let groups = &msg.args[1..];
        self.for_each_target(*id, cmds, |of, writes| {
            let mut rest = groups;
            while !rest.is_empty() {
                let [ctrl, OscType::Int(count), tail @ ..] = rest else {
                    return Err("expected (control, numControls, values...) groups".into());
                };
                let given = usize::try_from(*count).map_err(|_| "numControls must be >= 0")?;
                if tail.len() < given {
                    return Err("fewer values than numControls".into());
                }
                let values = tail[..given]
                    .iter()
                    .map(|v| float_value(v).ok_or("expected number values"))
                    .collect::<Result<Vec<f32>, _>>()?;
                for (index, value) in of.range(ctrl, *count)?.zip(values) {
                    writes.push(ControlWrite::Set(index, value));
                }
                rest = &tail[given..];
            }
            Ok(())
        })
    }

    /// `/node_fill nodeID [ctrl numControls value]...`: fills a consecutive range
    /// of controls with a single value (each group a `(ctrl, numControls,
    /// value)` triple). Propagates over a group target like `/node_set`.
    fn fill_controls(&mut self, msg: &rosc::OscMessage, cmds: &mut Vec<Cmd>) -> Result<(), String> {
        let Some(OscType::Int(id)) = msg.args.first() else {
            return Err("expected: id, then (control, numControls, value) triples".into());
        };
        let triples = &msg.args[1..];
        if !triples.len().is_multiple_of(3) {
            return Err("expected (control, numControls, value) triples".into());
        }
        self.for_each_target(*id, cmds, |of, writes| {
            for group in triples.chunks(3) {
                let [ctrl, OscType::Int(count), val] = group else {
                    return Err("expected (control, numControls, value) triples".into());
                };
                let value = float_value(val).ok_or("expected number value")?;
                for index in of.range(ctrl, *count)? {
                    writes.push(ControlWrite::Set(index, value));
                }
            }
            Ok(())
        })
    }

    /// `/node_mapRange` / `/node_mapAudioRange`: like `/node_map`/`/node_mapAudio`, but each group
    /// `(ctrl, busIndex, numControls)` maps `numControls` **consecutive**
    /// controls to `numControls` **consecutive** buses starting at `busIndex`
    /// (`busIndex = -1` unbinds the whole range).
    fn map_controls_n(
        &mut self,
        msg: &rosc::OscMessage,
        audio: bool,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        let Some(OscType::Int(id)) = msg.args.first() else {
            return Err("expected: id, then (control, busIndex, numControls) groups".into());
        };
        let groups = &msg.args[1..];
        if !groups.len().is_multiple_of(3) {
            return Err("expected (control, busIndex, numControls) groups".into());
        }
        self.for_each_target(*id, cmds, |of, writes| {
            for group in groups.chunks(3) {
                let [ctrl, OscType::Int(bus), OscType::Int(count)] = group else {
                    return Err("expected int busIndex and numControls".into());
                };
                for (offset, index) in of.range(ctrl, *count)?.enumerate() {
                    // -1 unbinds every control in the range; else buses advance.
                    let bus = match *bus {
                        ..0 => -1,
                        first => first.saturating_add(offset as i32),
                    };
                    writes.push(ControlWrite::Map { index, bus, audio });
                }
            }
            Ok(())
        })
    }

    /// `/node_order addAction targetID nodeID...`: moves several nodes to one
    /// position in listed order. `addAction` 0 = head of the target group, 1 =
    /// tail, 2 = before the target node, 3 = after it. The first node goes to
    /// the position; each following node lands right after the previous one, so
    /// they keep the given order. Auto-sorted groups (`/group_sortMode`) reject
    /// manual moves, same as `/node_before`.
    fn order_nodes(&mut self, msg: &rosc::OscMessage, cmds: &mut Vec<Cmd>) -> Result<(), String> {
        let [OscType::Int(action), OscType::Int(target), nodes @ ..] = msg.args.as_slice() else {
            return Err("expected: addAction, targetID, then node IDs".into());
        };
        // The first move is relative to the target; the rest chain after the
        // previous node so the list order is preserved.
        let (mut place, mut anchor) = match action {
            0 => (Place::Head, *target),
            1 => (Place::Tail, *target),
            2 => (Place::Before, *target),
            3 => (Place::After, *target),
            _ => {
                return Err("addAction must be 0 (head), 1 (tail), 2 (before) or 3 (after)".into());
            }
        };
        let nodes = int_rows::<1>(nodes, "expected int node IDs")?;
        self.all_or_none(nodes.len(), |t| {
            for [id] in nodes {
                t.move_one(id, anchor, place, cmds)?;
                place = Place::After;
                anchor = id;
            }
            Ok(())
        })
    }

    /// `/group_head` / `/group_tail groupID nodeID...`: moves each node to the head/tail
    /// of the given group (pairs of `groupID, nodeID`).
    fn move_to_group(&mut self, msg: &rosc::OscMessage, cmds: &mut Vec<Cmd>) -> Result<(), String> {
        let place = if msg.addr == "/group_head" {
            Place::Head
        } else {
            Place::Tail
        };
        if msg.args.is_empty() || !msg.args.len().is_multiple_of(2) {
            return Err("expected (groupID, nodeID) pairs".into());
        }
        let pairs = int_rows(&msg.args, "expected int (groupID, nodeID) pairs")?;
        self.all_or_none(pairs.len(), |t| {
            for [group, id] in pairs {
                t.move_one(id, group, place, cmds)?;
            }
            Ok(())
        })
    }

    /// **Does all of a list of `len` changes to the tree, or none.** Whether
    /// one is refused can depend on the ones before it (a group that fills, a
    /// name that is taken), so they are done in order and the tree is put
    /// back as it was when one fails; the commands go with the refusal
    /// ([`Self::translate`]). A list of one is refused before it does
    /// anything, and keeps no copy.
    fn all_or_none(
        &mut self,
        len: usize,
        run: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let before = (len > 1).then(|| self.mirror.clone());
        let done = run(self);
        if done.is_err()
            && let Some(mirror) = before
        {
            self.mirror = mirror;
        }
        done
    }

    /// One node move shared by `/node_order`, `/node_before`, `/node_after`,
    /// `/group_head` and `/group_tail`, typed: emits the `Cmd::MoveNode` and
    /// re-sorts the affected auto ancestors. `target` is a sibling
    /// (Before/After) or the destination group (Head/Tail). In an auto-sorted
    /// group a node only changes places with a sibling, where the buses leave
    /// the order of the two open ([`Self::place_beside`]).
    pub fn move_one(
        &mut self,
        id: i32,
        target: i32,
        place: Place,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        // The destination group is the target itself (Head/Tail) or the
        // target's parent (Before/After); manual moves into it are the auto
        // group's job.
        let dest = match place {
            Place::Head | Place::Tail => target,
            Place::Before | Place::After => self.mirror.parent(target).unwrap_or(target),
        };
        if self.mirror.is_auto_group(dest) {
            let beside = matches!(place, Place::Before | Place::After);
            if beside && self.mirror.parent(id) == Some(dest) {
                return self.place_beside(dest, id, target, place, cmds);
            }
            return Err(format!(
                "group {dest} is auto-sorted (/group_sortMode): a node is moved only beside \
                 another of it there"
            ));
        }
        // The engine leaves a node where it is when the group it would go to
        // is full, and has no answer for a move: it is given here.
        let room = match dest {
            ROOT_NODE_ID => self.limits.max_nodes,
            _ => self.limits.max_group_children,
        };
        if self.mirror.parent(id) != Some(dest)
            && self.mirror.children(dest).is_some_and(|c| c.len() >= room)
        {
            return Err(format!("group {dest} is full ({room} nodes)"));
        }
        cmds.push(Cmd::MoveNode { id, target, place });
        if let Some((old_parent, new_parent)) = self.mirror.move_node(id, target, place) {
            self.resort_from(Some(old_parent), cmds);
            if new_parent != old_parent {
                self.resort_from(Some(new_parent), cmds);
            }
        }
        Ok(())
    }

    /// **Puts `id` before or after its sibling `target` in the auto-sorted
    /// group `group`**, where the buses leave that open: the units of a cycle
    /// (the inserts of a chain, each replacing the one bus) and the ones
    /// nothing connects keep the order the sort finds them in. Refused, with
    /// the group as it was, where the sort puts the two the other way round.
    fn place_beside(
        &mut self,
        group: i32,
        id: i32,
        target: i32,
        place: Place,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        let was = self.mirror.children(group).unwrap_or_default().to_vec();
        let mut order: Vec<i32> = was.iter().copied().filter(|n| *n != id).collect();
        let Some(at) = order.iter().position(|n| *n == target) else {
            return Ok(()); // beside itself
        };
        let first = matches!(place, Place::Before);
        order.insert(if first { at } else { at + 1 }, id);
        self.mirror.set_children_order(group, order.clone());
        let sorted = self.mirror.sorted_children(group).unwrap_or(order);
        let at = |node| sorted.iter().position(|n| *n == node);
        if (at(id) < at(target)) != first {
            self.mirror.set_children_order(group, was);
            return Err(format!(
                "group {group} is auto-sorted (/group_sortMode), and its buses put {id} {} {target}",
                if first { "after" } else { "before" }
            ));
        }
        self.put_in_order(group, sorted, cmds);
        Ok(())
    }

    /// What the server was booted with.
    pub(crate) fn limits(&self) -> Limits {
        self.limits
    }

    /// **What `/bus_set`, `/bus_setRange` or `/bus_fill` writes**: each
    /// control bus and its value, the whole message read, or why it is
    /// refused. The immediate form writes them on the network thread, and the
    /// timed one ships a `Cmd::SetControlBus` for each.
    pub fn bus_writes(&self, msg: &rosc::OscMessage) -> Result<Vec<(usize, f32)>, String> {
        let mut args = Args::new(msg);
        let mut out = Vec::new();
        match msg.addr.as_str() {
            "/bus_set" => {
                args.expect_groups_of(2, "(busIndex, value) pairs")?;
                while !args.is_empty() {
                    let index = args.index()?;
                    self.control_bus_range(index, 1)?;
                    out.push((index, args.float()?));
                }
            }
            "/bus_setRange" => {
                if args.is_empty() {
                    return Err("expected (busIndex, numBuses, values...) groups".into());
                }
                while !args.is_empty() {
                    let (base, count) = (args.index()?, args.index()?);
                    if args.len() < count {
                        return Err(format!(
                            "numBuses is {count} but only {} values follow",
                            args.len()
                        ));
                    }
                    for index in self.control_bus_range(base, count)? {
                        out.push((index, args.float()?));
                    }
                }
            }
            _ => {
                args.expect_groups_of(3, "(busIndex, numBuses, value) triples")?;
                while !args.is_empty() {
                    let (base, count, value) = (args.index()?, args.index()?, args.float()?);
                    out.extend(self.control_bus_range(base, count)?.map(|i| (i, value)));
                }
            }
        }
        Ok(out)
    }

    /// The `count` control buses from `base`, or a refusal when the server
    /// has not that many.
    pub fn control_bus_range(
        &self,
        base: usize,
        count: usize,
    ) -> Result<std::ops::Range<usize>, String> {
        let held = self.control_bus_count;
        match base.checked_add(count) {
            Some(end) if end <= held => Ok(base..end),
            _ if count == 1 => Err(format!("no control bus {base}: the server has {held}")),
            _ => Err(format!(
                "no {count} control buses from {base}: the server has {held}"
            )),
        }
    }

    /// `/node_ugenCmd nodeID ugenIndex commandName args...`: a typed command addressed
    /// to one UGen instance -- the discoverable replacement for scsynth's
    /// untyped `/node_ugenCmd`. The command name is hashed to a stable selector and
    /// the numeric args are packed inline (no heap crosses to the audio
    /// thread). Validates the node is a UGen synth and the index is in range;
    /// the specific commands a UGen understands land with that UGen.
    fn ugen_command(&mut self, msg: &rosc::OscMessage, cmds: &mut Vec<Cmd>) -> Result<(), String> {
        let [
            OscType::Int(id),
            OscType::Int(ugen_index),
            OscType::String(name),
            rest @ ..,
        ] = msg.args.as_slice()
        else {
            return Err("expected: nodeID, ugenIndex, commandName, args...".into());
        };
        let Some(def) = self.node_defs.get(id) else {
            return Err(format!("synth {id} not found"));
        };
        let Some(count) = def.ugen_count() else {
            return Err(format!("node {id} is not a UGen synth"));
        };
        let ugen_index = u32::try_from(*ugen_index).map_err(|_| "ugenIndex must be >= 0")?;
        if ugen_index as usize >= count {
            return Err(format!(
                "ugenIndex {ugen_index} out of range (synth has {count})"
            ));
        }
        if rest.len() > MAX_UGEN_CMD_ARGS {
            return Err(format!("at most {MAX_UGEN_CMD_ARGS} command args"));
        }
        let mut args = [0.0; MAX_UGEN_CMD_ARGS];
        for (slot, arg) in args.iter_mut().zip(rest) {
            *slot = float_value(arg).ok_or("expected number command args")?;
        }
        cmds.push(Cmd::UGenCommand {
            id: *id,
            ugen_index,
            command: UGenCmd {
                selector: ugen_cmd_selector(name),
                args,
                num_args: rest.len() as u8,
            },
        });
        Ok(())
    }

    /// `/def_send synth`: compile a SynthDef JSON blob into the def table. Returns the
    /// def name, so the caller can persist the spec under it.
    #[cfg(feature = "synth")]
    pub fn d_recv(&mut self, args: &[OscType]) -> Result<String, String> {
        let bytes = crate::osc::args::json_payload(args)?;
        let spec: SynthDefSpec =
            serde_json::from_slice(bytes).map_err(|e| format!("invalid JSON: {e}"))?;
        self.define_synth(spec)
    }

    /// **Compiles SynthDef `spec` into the def table**: `/def_send synth`,
    /// typed. Answers the def's name.
    #[cfg(feature = "synth")]
    pub fn define_synth(&mut self, spec: SynthDefSpec) -> Result<String, String> {
        let def = compile(spec)?;
        // `compile` already enforced the hard ceiling; reject anything past the
        // stricter boot-time `--max-ugen-inputs` too (default: the ceiling).
        if let Some((i, u)) = def
            .ugens
            .iter()
            .enumerate()
            .find(|(_, u)| u.inputs.len() > self.limits.max_ugen_inputs)
        {
            return Err(format!(
                "ugens[{i}]: inputs ({}) exceed --max-ugen-inputs ({})",
                u.inputs.len(),
                self.limits.max_ugen_inputs
            ));
        }
        let name = def.name.clone();
        self.synth_defs.insert(name.clone(), Arc::new(def));
        Ok(name)
    }

    /// `/def_send synth` on a server built without the SynthDef family.
    #[cfg(not(feature = "synth"))]
    pub fn d_recv(&mut self, _args: &[OscType]) -> Result<String, String> {
        Err("server built without synthdef support".into())
    }

    /// `/def_free name...`. Live synths keep their `Arc<SynthDef>`: scsynth
    /// semantics. Same for Faust factories (instances refcount them).
    pub fn d_free(&mut self, args: &[OscType]) -> Result<(), String> {
        let mut names = Vec::with_capacity(args.len());
        for arg in args {
            let OscType::String(name) = arg else {
                return Err("expected synthdef names".into());
            };
            names.push(name.clone());
        }
        self.free_defs(&names);
        Ok(())
    }

    /// `/def_send graph <json>`: parse and validate a GraphDef spec, store it under
    /// its name. Returns the name so the caller can persist it. Cheap (no
    /// JIT): a GraphDef only references other defs, each carrying its own
    /// compile/cache.
    pub fn d_graph(&mut self, args: &[OscType]) -> Result<String, String> {
        let bytes = crate::osc::args::json_payload(args)?;
        let spec: GraphDefSpec =
            serde_json::from_slice(bytes).map_err(|e| format!("invalid JSON: {e}"))?;
        self.define_graph(spec)
    }

    /// **Stores GraphDef `spec` under its name**, validated: `/def_send
    /// graph`, typed. Answers the name.
    pub fn define_graph(&mut self, spec: GraphDefSpec) -> Result<String, String> {
        spec.validate()?;
        let name = spec.name.clone();
        self.graph_defs.insert(name.clone(), Arc::new(spec));
        Ok(name)
    }

    /// Drops a GraphDef. Live instances keep running (they hold no reference
    /// to the def). Folded into `/def_free` alongside the synth/faust tables.
    pub fn graph_def_free(&mut self, name: &str) {
        self.graph_defs.remove(name);
    }

    /// Allocates one id from the auto range (`/synth_new -1`, GraphDef groups and
    /// members). Exhaustion is an explicit error, never a wrap: the range
    /// recycles as nodes die, so running out means the table-scaled margin is
    /// genuinely full of live or in-flight nodes.
    fn alloc_auto_id(&mut self) -> Result<i32, String> {
        self.auto_ids.alloc(1).map(|id| id as i32).ok_or_else(|| {
            format!(
                "out of auto node ids ({} in use): ids recycle when their nodes end",
                self.auto_ids.in_use()
            )
        })
    }

    /// Allocates `n` auto ids, all or nothing -- a shortfall hands back what
    /// it took, so no id is lost to a half-built instance.
    fn alloc_auto_ids(&mut self, n: usize) -> Result<Vec<i32>, String> {
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            match self.auto_ids.alloc(1) {
                Some(id) => out.push(id as i32),
                None => {
                    let err = format!(
                        "out of auto node ids ({} in use): ids recycle when their nodes end",
                        self.auto_ids.in_use()
                    );
                    self.release_auto_ids(&out);
                    return Err(err);
                }
            }
        }
        Ok(out)
    }

    /// Returns freshly allocated auto ids on a failed instantiation.
    fn release_auto_ids(&mut self, ids: &[i32]) {
        for &id in ids {
            let _ = self.auto_ids.release(id as i64, 1);
        }
    }

    /// Returns a dead (or rejected) node's id to whichever server-owned range
    /// it belongs -- the auto range or the MIDI voice range. Ids outside both
    /// are the clients' business (their own registries recycle them from the
    /// same `/node_end` notifications). Every node death reports here, so no
    /// server-allocated id is ever lost.
    pub fn release_node_id(&mut self, id: i32) {
        if let Some(outs) = &mut self.midi_outs {
            outs.ended(id);
        }
        let id = id as i64;
        if self.auto_ids.contains(id) {
            let _ = self.auto_ids.release(id, 1);
        } else {
            self.midi.release_id(id);
        }
    }

    /// [`translate`](Self::translate) for a command that runs at once, in the
    /// engine's next block.
    pub fn translate_now(
        &mut self,
        msg: &rosc::OscMessage,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        self.now = true;
        let result = self.translate(msg, cmds);
        self.now = false;
        result
    }

    /// Translates one schedulable message into commands, appending to `cmds`.
    /// Everything allocating (boxed synths, name resolution) happens now;
    /// nothing reaches the engine until the caller ships the batch.
    pub fn translate(&mut self, msg: &rosc::OscMessage, cmds: &mut Vec<Cmd>) -> Result<(), String> {
        let begin = cmds.len();
        let result = self.translate_command(msg, cmds);
        // A refused command does nothing: the part of it that was read goes
        // back, or in a timed bundle it would be sent with the rest.
        if result.is_err() {
            let undone = cmds.split_off(begin);
            self.forget_unrun(&undone);
        }
        self.prepare_compensation(cmds, begin);
        result
    }

    /// **How late what a device of `outputs` outputs is given is**, in
    /// samples: what the plan of the latencies adds to every path
    /// (`dsp::compensation`).
    pub fn late(&self, outputs: usize) -> usize {
        self.compensation_report.late(outputs)
    }

    /// Retry the current plan when its producer publication was refused.
    pub(crate) fn invalidate_compensation(&mut self) {
        self.compensation_dirty = true;
    }

    /// **Takes note of the processors `cmds` bring**: the latency each one
    /// declares and which object it is. A lane builds a note ahead of its
    /// time this way: the plan that counts it goes out on the next turn, well
    /// before the note, and no plan is swapped where the note starts.
    pub(crate) fn observe_processors(&mut self, cmds: &[Cmd]) {
        for cmd in cmds {
            match cmd {
                Cmd::AddSynth { id, synth, .. } | Cmd::RestartSynth { id, synth, .. } => {
                    self.latency.insert(*id, synth.latency());
                    let object = synth.as_ref() as *const dyn SynthNode as *const () as usize;
                    if self.compensation_objects.insert(*id, object) != Some(object) {
                        self.next_compensation_identity =
                            self.next_compensation_identity.wrapping_add(1);
                        self.compensation_identity
                            .insert(*id, self.next_compensation_identity);
                    }
                }
                _ => {}
            }
        }
    }

    /// Build and allocate the global latency plan on the command-producing
    /// thread. Every builder, including asynchronous processor replacements,
    /// calls this before publishing its batch.
    pub fn prepare_compensation(&mut self, cmds: &mut Vec<Cmd>, begin: usize) {
        // Every serving turn asks, and almost every turn nothing has moved: a
        // plan is a walk of the whole mirror, so it is rebuilt only when the
        // mirror changed, the batch brings a processor, or a refused
        // publication asked for it again.
        let brings = cmds[begin..]
            .iter()
            .any(|cmd| matches!(cmd, Cmd::AddSynth { .. } | Cmd::RestartSynth { .. }));
        if !brings
            && !self.compensation_dirty
            && self.compensation_revision == Some(self.mirror.revision())
        {
            return;
        }
        self.observe_processors(&cmds[begin..]);
        /// Where a walk of the tree stands: the group the order counted on
        /// starts at, whether the node's own group is in it, and whether all
        /// under it is ([`GroupOrder::Compensated`]).
        #[derive(Clone, Copy)]
        struct Under {
            domain: i32,
            admitted: bool,
            whole: bool,
        }
        fn visit(
            mirror: &TreeMirror,
            id: i32,
            under: Under,
            latency: &HashMap<i32, usize>,
            out: &mut Vec<crate::dsp::compensation::AnalyzedNode>,
        ) {
            if mirror.synth_info(id).is_some() {
                out.push(crate::dsp::compensation::AnalyzedNode {
                    id,
                    usage: mirror.usage_of(id),
                    latency: latency.get(&id).copied().unwrap_or(0),
                    automatic: under.admitted,
                    domain: under.domain,
                    identity: 0,
                    live: false,
                    runtime_usage: crate::dsp::StageMask::of(&mirror.usage_of(id)),
                });
            } else if let Some(children) = mirror.children(id) {
                let order = mirror.order_of(id);
                let whole = under.whole || order == Some(GroupOrder::Compensated);
                let next = whole || order == Some(GroupOrder::Sorted);
                let under = Under {
                    domain: if next && under.admitted {
                        under.domain
                    } else {
                        id
                    },
                    admitted: next,
                    whole,
                };
                for &child in children {
                    visit(mirror, child, under, latency, out);
                }
            }
        }
        let mut nodes = Vec::new();
        let top = Under {
            domain: 0,
            admitted: false,
            whole: false,
        };
        visit(&self.mirror, 0, top, &self.latency, &mut nodes);
        for node in &mut nodes {
            node.live = self.live.contains(&node.id);
            node.identity = self
                .compensation_identity
                .get(&node.id)
                .copied()
                .unwrap_or(0);
            #[cfg(feature = "synth")]
            if let Some(NodeDef::UGen(def)) = self.node_defs.get(&node.id)
                && let Some((_, controls)) = self.mirror.synth_info(node.id)
            {
                node.usage = self.mirror.fold_maps_into_usage(
                    node.id,
                    crate::osc::graph::ugen_audio_usage(def, controls),
                );
            }
            let mut bounded = BusUsage::default();
            for bus in node.usage.reads() {
                bounded.mark_bus(bus.min(self.audio_bus_count - 1), true, false);
            }
            for bus in node.usage.writes() {
                let bounded_bus = bus.min(self.audio_bus_count - 1);
                bounded.mark_bus(bounded_bus, false, true);
                if node.usage.replaces(bus) {
                    bounded.mark_replaced(bounded_bus);
                }
            }
            for bus in node.usage.control_reads() {
                bounded.mark_control(bus, true, false);
            }
            for bus in node.usage.control_writes() {
                bounded.mark_control(bus, false, true);
            }
            bounded.dynamic = node.usage.dynamic;
            node.usage = bounded;
        }
        let mut report = crate::dsp::compensation::analyze(&nodes);
        for node in &nodes {
            report.objects.push(
                self.compensation_objects
                    .get(&node.id)
                    .copied()
                    .unwrap_or(0),
            );
            let mut routes = Vec::new();
            if let Some(MirrorBody::Synth {
                controls,
                bus_controls,
                maps,
                ..
            }) = self.mirror.get(node.id).map(|n| &n.body)
            {
                for (index, value) in controls.iter().enumerate() {
                    let routing = bus_controls.contains(&(index as u32));
                    let map = maps.iter().find(|&&(control, ..)| control == index as u32);
                    if routing || map.is_some() {
                        let (bus, audio) = map.map_or((-1, false), |&(_, bus, audio)| (bus, audio));
                        routes.push(crate::dsp::compensation::RouteState {
                            index,
                            value: routing.then_some(value.to_bits()),
                            bus,
                            audio,
                        });
                    }
                }
            }
            report.routes.push(routes);
        }
        let moved = report.planned() != self.compensation_report.planned();
        if self.compensation_dirty && (report.delays() || self.compensation_report.delays())
            || moved
        {
            cmds.push(Cmd::SetCompensation(Box::new(
                crate::dsp::compensation::Plan::new(&report),
            )));
        }
        self.compensation_dirty = false;
        self.compensation_report = report;
        self.compensation_revision = Some(self.mirror.revision());
    }

    fn translate_command(
        &mut self,
        msg: &rosc::OscMessage,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        match msg.addr.as_str() {
            "/bus_event" => self.bus_event(msg, cmds),
            "/voices_new" => {
                #[cfg(any(feature = "synth", feature = "faust"))]
                {
                    self.voices_new(msg, cmds)
                }
                #[cfg(not(any(feature = "synth", feature = "faust")))]
                {
                    Err("Voices nodes need a def family in this build".into())
                }
            }
            "/voices_map" => {
                #[cfg(any(feature = "synth", feature = "faust"))]
                {
                    self.voices_map(msg, cmds)
                }
                #[cfg(not(any(feature = "synth", feature = "faust")))]
                {
                    Err("Voices nodes need a def family in this build".into())
                }
            }
            "/node_event" => self.node_event(msg, cmds),
            "/plugin_event" => {
                #[cfg(all(
                    any(feature = "plugin-clap", feature = "plugin-vst3"),
                    target_os = "linux"
                ))]
                {
                    self.plugin_event(msg, cmds)
                }
                #[cfg(not(all(
                    any(feature = "plugin-clap", feature = "plugin-vst3"),
                    target_os = "linux"
                )))]
                {
                    Err("native plugin events unavailable in this engine".into())
                }
            }
            "/synth_new" => {
                let [
                    OscType::String(name),
                    OscType::Int(id),
                    OscType::Int(action),
                    OscType::Int(target),
                    rest @ ..,
                ] = msg.args.as_slice()
                else {
                    return Err("expected: name, id, addAction, targetID".into());
                };
                let action = AddAction::from_i32(*action).ok_or("add action must be 0-4")?;
                let controls: Vec<(Control, f32)> = rest
                    .chunks(2)
                    .filter_map(|pair| {
                        Some((Control::of(&pair[0])?, pair.get(1).and_then(float_value)?))
                    })
                    .collect();
                self.new_synth(name, *id, action, *target, &controls, cmds)
                    .map(|_| ())
            }
            "/node_set" => {
                let Some(OscType::Int(id)) = msg.args.first() else {
                    return Err("expected: id, then control/value pairs".into());
                };
                // A GraphDef instance resolves names against its named surface
                // (never the private member nodes); a plain group propagates
                // to its subtree; a synth sets itself.
                let controls: Vec<(Control, f32)> = msg.args[1..]
                    .chunks(2)
                    .filter_map(|pair| {
                        Some((Control::of(&pair[0])?, pair.get(1).and_then(float_value)?))
                    })
                    .collect();
                self.set_node(*id, &controls, cmds)
            }
            "/node_map" => self.map_controls(msg, false, cmds),
            "/node_mapAudio" => self.map_controls(msg, true, cmds),
            "/node_setRange" => self.set_controls_n(msg, cmds),
            "/node_fill" => self.fill_controls(msg, cmds),
            "/node_mapRange" => self.map_controls_n(msg, false, cmds),
            "/node_mapAudioRange" => self.map_controls_n(msg, true, cmds),
            "/node_order" => self.order_nodes(msg, cmds),
            "/group_head" | "/group_tail" => self.move_to_group(msg, cmds),
            // instantiate a GraphDef as a wired group with private buses.
            "/graph_new" => self.graph_new(msg, cmds),
            "/graph_addSlot" => self.graph_slot(msg, cmds),
            "/graph_moveSlot" => self.graph_move_slot(msg, cmds),
            "/graph_map" => self.graph_map(msg, cmds),
            // spawn a per-voice sub-graph inside an instance.
            "/graph_newVoice" => self.graph_voice(msg, cmds),
            // MIDI binding config (no engine command; pure translator state).
            "/midi_bind" => self.midi_bind(msg, cmds),
            "/midi_bindZone" => self.midi_bind_zone(msg, cmds),
            "/midi_unbind" => self.midi_unbind(msg, cmds),
            "/midi_map" => self.midi_map(msg, cmds),
            "/midi_ump" => self.midi_ump(msg, cmds),
            "/node_free" => {
                for [id] in int_rows(&msg.args, "expected int node IDs")? {
                    self.free_node(id, cmds);
                }
                Ok(())
            }
            "/node_run" => {
                // Pairs of (nodeID, flag): flag 0 pauses the node, non-zero
                // resumes it. A paused node stays in the tree (no mirror change).
                for [id, flag] in int_rows(&msg.args, "expected int (nodeID, flag) pairs")? {
                    self.run_node(id, flag != 0, cmds)?;
                }
                Ok(())
            }
            "/node_before" | "/node_after" => {
                let place = if msg.addr == "/node_before" {
                    Place::Before
                } else {
                    Place::After
                };
                let pairs = int_rows(&msg.args, "expected int (nodeID, targetID) pairs")?;
                self.all_or_none(pairs.len(), |t| {
                    for [id, target] in pairs {
                        t.move_one(id, target, place, cmds)?;
                    }
                    Ok(())
                })
            }
            // `/group_new (id, addAction, targetID [, name])...` -- a group is
            // born named, in one message, because that is when a client knows
            // what it is building; `/group_name` is left for renaming. The
            // name is optional per group, so the arguments are read with a
            // cursor rather than in fixed chunks: a string right after a
            // triple is that group's label.
            "/group_new" => {
                let mut groups = Vec::new();
                let mut i = 0;
                while i < msg.args.len() {
                    let Some(
                        [
                            OscType::Int(id),
                            OscType::Int(action),
                            OscType::Int(target),
                            ..,
                        ],
                    ) = msg.args.get(i..i + 3)
                    else {
                        return Err("expected int (id, addAction, targetID) triples".into());
                    };
                    i += 3;
                    let name = match msg.args.get(i) {
                        Some(OscType::String(name)) => {
                            i += 1;
                            Some(name.as_str())
                        }
                        _ => None,
                    };
                    let action = AddAction::from_i32(*action).ok_or("add action must be 0-4")?;
                    groups.push((*id, action, *target, name));
                }
                self.all_or_none(groups.len(), |t| {
                    for (id, action, target, name) in groups {
                        t.add_group(id, action, target, name, cmds)?;
                    }
                    Ok(())
                })
            }
            "/group_freeAll" | "/group_deepFree" => {
                for [id] in int_rows(&msg.args, "expected int group IDs")? {
                    if msg.addr == "/group_freeAll" {
                        cmds.push(Cmd::FreeAllInGroup { id });
                        self.mirror.free_all(id);
                    } else {
                        cmds.push(Cmd::DeepFreeGroup { id });
                        self.mirror.deep_free(id);
                        self.free_graph_node(id);
                    }
                }
                Ok(())
            }
            // `/group_name groupID name` -- labels a group so a client can
            // address it by path (`/group_query`) and read it back in every
            // node report. An empty name clears the label. Network-thread
            // only: the engine never hears about it, so no `Cmd` is queued.
            "/group_name" => {
                if msg.args.is_empty() || !msg.args.len().is_multiple_of(2) {
                    return Err("expected (groupID, name) pairs".into());
                }
                self.all_or_none(msg.args.len() / 2, |t| {
                    for pair in msg.args.chunks(2) {
                        let [OscType::Int(group), OscType::String(name)] = pair else {
                            return Err("expected (int groupID, string name) pairs".into());
                        };
                        t.mirror.set_name(*group, name)?;
                    }
                    Ok(())
                })
            }
            // `/group_parallel groupID mode` -- mode 1 runs the group's
            // children in dependency stages on the engine's worker pool
            // (sequential without workers); mode 0 returns to strict order.
            "/group_parallel" => {
                if msg.args.is_empty() || !msg.args.len().is_multiple_of(2) {
                    return Err("expected (groupID, mode) pairs".into());
                }
                let pairs = int_rows(&msg.args, "expected int (groupID, mode) pairs")?;
                self.all_or_none(pairs.len(), |t| {
                    for [id, mode] in pairs {
                        t.parallel_group(id, mode != 0, cmds)?;
                    }
                    Ok(())
                })
            }
            // `/group_sortMode groupID mode` -- mode 1 sorts the group's
            // children by their bus connections now and on every future
            // change; mode 0 returns it to manual ordering, and mode 2 too,
            // said to be the signal's: latencies are compensated under it.
            "/group_sortMode" => {
                if msg.args.is_empty() || !msg.args.len().is_multiple_of(2) {
                    return Err("expected (groupID, mode) pairs".into());
                }
                let pairs = int_rows(&msg.args, "expected int (groupID, mode) pairs")?;
                self.all_or_none(pairs.len(), |t| {
                    for [group, mode] in pairs {
                        t.order_group(group, GroupOrder::of(mode)?, cmds)?;
                    }
                    Ok(())
                })
            }
            // The immediate form writes the shared atomics on the network
            // thread, but a scheduled write must land at its exact sample on
            // the engine.
            "/server_seed" => {
                // With a seed, reseed the engine's generators at the sample
                // the command runs; with none, it is a query, which the
                // server answers itself.
                if let Some(arg) = msg.args.first() {
                    cmds.push(Cmd::Seed(seed_arg(arg)?));
                }
                Ok(())
            }
            "/bus_set" | "/bus_setRange" | "/bus_fill" => {
                let writes = self.bus_writes(msg)?.into_iter();
                cmds.extend(writes.map(|(index, value)| Cmd::SetControlBus { index, value }));
                Ok(())
            }
            "/node_ugenCmd" => self.ugen_command(msg, cmds),
            // **Several transports on one sample**, or one started by what
            // another plays (a count before a pass): what a timed bundle or a
            // lane's message rolls stands where it was left. A play from a
            // beat reads the grid, which is the network side's.
            "/transport_play" | "/transport_stop" => {
                let [OscType::Int(k)] = msg.args.as_slice() else {
                    return Err(format!(
                        "expected the transport alone: a timed {} moves no position",
                        msg.addr
                    ));
                };
                cmds.push(Cmd::TransportRun {
                    transport: self.limits.transport(*k)?,
                    rolling: msg.addr == "/transport_play",
                });
                Ok(())
            }
            other => Err(format!("{other} cannot be scheduled in a timed bundle")),
        }
    }
}

/// `/def_send faust name payload` arguments: the payload string is Faust source or
/// a JSON box tree (the caller sniffs the leading `{`).
pub fn parse_def_send_faust(args: &[OscType]) -> Result<(String, String), String> {
    let (name, def) = match args {
        [OscType::String(name), OscType::String(src), ..] => (name.clone(), src.clone()),
        [OscType::String(name), OscType::Blob(src), ..] => (
            name.clone(),
            String::from_utf8(src.clone()).map_err(|_| "def blob is not UTF-8".to_string())?,
        ),
        _ => return Err("expected: name, JSON or Faust source".into()),
    };
    if name.is_empty() {
        return Err("empty def name".into());
    }
    Ok((name, def))
}

/// Control reference: by name (resolved against the def) or by index.
pub fn control_key(arg: &OscType, def: &NodeDef) -> Option<u32> {
    match arg {
        OscType::String(name) => def.control_index(name),
        OscType::Int(i) if *i >= 0 => Some(*i as u32),
        _ => None,
    }
}

/// One control of one synth, as a control command asks for it.
enum ControlWrite {
    Set(u32, f32),
    Map { index: u32, bus: i32, audio: bool },
}

/// The controls of one synth a control command reaches, to read what it asks
/// for against.
struct ControlsOf<'a> {
    def: &'a NodeDef,
    count: u32,
    /// Whether the command names this synth, and not a group it is in.
    alone: bool,
}

impl ControlsOf<'_> {
    /// The `count` controls from `ctrl`. A synth named by itself has them all
    /// or the command is refused; one in a group takes those it has, as
    /// `/node_set` leaves out a synth with no such control.
    fn range(&self, ctrl: &OscType, count: i32) -> Result<std::ops::Range<u32>, String> {
        let count = u32::try_from(count).map_err(|_| "numControls must be >= 0")?;
        let base = match control_key(ctrl, self.def) {
            Some(base) => base,
            None if self.alone => return Err("unknown control".into()),
            None => return Ok(0..0),
        };
        let end = base.saturating_add(count);
        if self.alone && end > self.count {
            return Err(format!(
                "no {count} controls from {base}: the synth has {}",
                self.count
            ));
        }
        Ok(base..end.min(self.count))
    }
}

/// `args` in rows of `N` ints, all of them read, or `what` was expected.
fn int_rows<const N: usize>(args: &[OscType], what: &str) -> Result<Vec<[i32; N]>, String> {
    if !args.len().is_multiple_of(N) {
        return Err(what.into());
    }
    args.chunks(N)
        .map(|row| {
            let mut out = [0; N];
            for (slot, arg) in out.iter_mut().zip(row) {
                *slot = int_value(arg).ok_or(what)?;
            }
            Ok(out)
        })
        .collect()
}

pub use crate::osc::args::float_value;

/// A bus index argument (`/node_map`/`/node_mapAudio`): a plain int, `-1` to unbind.
pub fn int_value(arg: &OscType) -> Option<i32> {
    match arg {
        OscType::Int(i) => Some(*i),
        _ => None,
    }
}

/// A seed as `/server_seed` takes it: an int, a 64-bit int, or a decimal
/// string (the form a seed is reported in, since an OSC int is 32 bits and
/// not every client sends 64).
pub(crate) fn seed_arg(arg: &OscType) -> Result<u64, String> {
    match arg {
        OscType::Int(n) => Ok(*n as u32 as u64),
        OscType::Long(n) => Ok(*n as u64),
        OscType::String(s) => s
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("a seed is a non-negative integer, not {s:?}")),
        _ => Err("expected a seed: an int, a 64-bit int or a decimal string".into()),
    }
}
