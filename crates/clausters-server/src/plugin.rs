//! Isolated native plugin defs and block-staged synth nodes.
//!
//! References persist identities, port routing and optional opaque state, never
//! plugin binaries. Helpers are constructed and retired on non-audio threads.
use clausters_core::graphs::plugin_catalog::REDUCTION;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::dsp::event_bus::Expression;
use crate::dsp::events::{BusEvent, Kind};
use crate::dsp::{BusUsage, ProcessCtx, ReplyKind, ReplyMsg};
use crate::node::{ControlMap, SynthNode};
use clausters_core::wire::midi::Message;
use clausters_core::wire::plugin_shm::SPAN_CLEARS;
use clausters_core::wire::plugin_shm::{
    Config, Event, EventKind, EventList, FRAMES, Failure, Job, MAX_DEPTH, SPANS, Span,
};
use clausters_plugin_host::format::PluginInfo;
use clausters_plugin_host::runtime::{
    AudioInstance, DEFAULT_TIMEOUT, Instance, helper_path, probe,
};
use serde::{Deserialize, Serialize};

static GENERATION: AtomicU64 = AtomicU64::new(1_000_000);

pub use clausters_core::graphs::plugin_catalog::{PluginReference, PortReference};
/// On-disk record preserves the original name across filename sanitizing.
#[derive(Serialize, Deserialize)]
pub struct PluginRecord {
    pub name: String,
    pub reference: PluginReference,
    /// What the probe found, so a restored def loads no plugin until a node
    /// asks for one. Absent from a record written before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<PluginSurface>,
}
/// A probed def's surface: the metadata and the control defaults the
/// initial state gave. A node's instance is checked against it when it loads.
#[derive(Clone, Serialize, Deserialize)]
pub struct PluginSurface {
    pub info: PluginInfo,
    pub defaults: Vec<f32>,
    pub initial_state: bool,
}
/// Validated reference and the control surface shared by all its live nodes.
pub struct PluginDef {
    pub reference: PluginReference,
    pub info: PluginInfo,
    pub names: Vec<String>,
    pub defaults: Vec<f32>,
    /// What else names a control: its port's or parameter's alias, mapped to
    /// the native-id name (`clausters_core::graphs::plugin_catalog`).
    pub aliases: std::collections::HashMap<String, String>,
    initial_state: bool,
}
impl PluginDef {
    /// Probe in disposable helpers, then activate and validate the initial state.
    pub fn probe(reference: PluginReference, sample_rate: f32) -> Result<Self, String> {
        let present = !reference.state.is_empty();
        Self::probe_inner(reference, sample_rate, present)
    }
    /// Probe a captured state, including a valid empty image.
    pub fn probe_state(reference: PluginReference, sample_rate: f32) -> Result<Self, String> {
        Self::probe_inner(reference, sample_rate, true)
    }
    fn probe_inner(
        reference: PluginReference,
        sample_rate: f32,
        initial_state: bool,
    ) -> Result<Self, String> {
        if !matches!(reference.format.as_str(), "clap" | "vst3") {
            return Err("unsupported plugin format".into());
        }
        let helper = helper_path()?;
        let info = probe(
            &helper,
            Path::new(&reference.path),
            &reference.id,
            DEFAULT_TIMEOUT,
        )?;
        let mut def = Self::described(reference, info, initial_state)?;
        let mut instance = def.instance(sample_rate, def.reference.depth)?;
        // State can change parameter defaults, but cannot change the loaded surface.
        def.info = instance.metadata().clone();
        def.info.parameters.sort_by_key(|p| p.id);
        for (i, p) in def.info.parameters.iter().enumerate() {
            def.defaults[i] = instance.parameter(p.id)? as f32;
        }
        drop(instance);
        def.aliases = def.info.control_aliases().into_iter().collect();
        Ok(def)
    }
    /// The def a probe described, with each control's default before any
    /// state is applied.
    fn described(
        reference: PluginReference,
        mut info: PluginInfo,
        initial_state: bool,
    ) -> Result<Self, String> {
        reference.check(&info)?;
        info.parameters.sort_by_key(|p| p.id);
        let mut def = Self {
            reference,
            info,
            names: Vec::new(),
            defaults: Vec::new(),
            aliases: Default::default(),
            initial_state,
        };
        for p in &def.info.parameters {
            def.names.push(format!("param:{}", p.id));
            def.defaults.push(p.default as f32);
        }
        for (prefix, ports, routes) in [
            ("in", &def.info.inputs, &def.reference.inputs),
            ("out", &def.info.outputs, &def.reference.outputs),
        ] {
            for p in ports {
                def.names.push(format!("{prefix}:{}", p.id));
                def.defaults
                    .push(routes.iter().find(|r| r.id == p.id).unwrap().bus as f32);
            }
        }
        // Each note input reads the event bus its control names; none until
        // one is set.
        for p in &def.info.note_inputs {
            def.names.push(format!("notes:{}", p.id));
            def.defaults.push(-1.0);
        }
        // Where it writes the gain reduction it reports; nowhere until set.
        if def.info.reduction().is_some() {
            def.names.push(REDUCTION.into());
            def.defaults.push(-1.0);
        }
        Ok(def)
    }
    /// What a stored record keeps of this def.
    pub fn surface(&self) -> PluginSurface {
        PluginSurface {
            info: self.info.clone(),
            defaults: self.defaults.clone(),
            initial_state: self.initial_state,
        }
    }
    /// A stored def, rebuilt from its record without loading the plugin. A
    /// binary that has since changed its ports or parameters is found when a
    /// node first loads an instance, which then fails.
    pub fn restore(reference: PluginReference, surface: PluginSurface) -> Result<Self, String> {
        if !matches!(reference.format.as_str(), "clap" | "vst3") {
            return Err("unsupported plugin format".into());
        }
        if !Path::new(&reference.path).exists() {
            return Err(format!("plugin binary {} not found", reference.path));
        }
        let mut def = Self::described(reference, surface.info, surface.initial_state)?;
        if surface.defaults.len() != def.names.len() {
            return Err("stored plugin surface does not match its controls".into());
        }
        def.defaults = surface.defaults;
        def.aliases = def.info.control_aliases().into_iter().collect();
        Ok(def)
    }
    /// The pipeline a live instance gets: the reference's depth, raised to
    /// cover one whole device callback. A callback of `n` blocks runs them
    /// back to back, so a result due inside it can only come from a job
    /// published in an earlier callback.
    pub fn live_depth(&self, device_frames: u32) -> u32 {
        self.reference
            .depth
            .max((device_frames as usize).div_ceil(FRAMES) as u32)
            .min(MAX_DEPTH)
    }
    fn config(&self, sample_rate: f32, depth: u32) -> Config {
        Config {
            generation: GENERATION.fetch_add(1, Ordering::Relaxed),
            sample_rate: sample_rate as f64,
            sample_origin: 0,
            inputs: self.info.inputs.iter().map(|p| p.channels).sum(),
            outputs: self.info.outputs.iter().map(|p| p.channels).sum(),
            depth,
            reserved: 0,
        }
    }
    fn instance(&self, sample_rate: f32, depth: u32) -> Result<Instance, String> {
        let instance = Instance::load_with_state(
            &helper_path()?,
            Path::new(&self.reference.path),
            &self.reference.id,
            self.config(sample_rate, depth),
            DEFAULT_TIMEOUT,
            self.initial_state
                .then_some(self.reference.state.as_slice()),
        )?;
        self.check_instance(&instance)?;
        Ok(instance)
    }
    /// Whether `instance` has the ports and the parameters a node of this def
    /// is played by.
    fn check_instance(&self, instance: &Instance) -> Result<(), String> {
        let info = instance.metadata();
        let ports = |ports: &[clausters_plugin_host::format::AudioPort]| {
            ports.iter().map(|p| (p.id, p.channels)).collect::<Vec<_>>()
        };
        if ports(&info.inputs) != ports(&self.info.inputs)
            || ports(&info.outputs) != ports(&self.info.outputs)
            || info
                .parameters
                .iter()
                .map(|p| p.id)
                .collect::<std::collections::HashSet<_>>()
                != self.info.parameters.iter().map(|p| p.id).collect()
        {
            return Err("plugin instance surface changed".into());
        }
        Ok(())
    }
    /// The same recipe carrying `state` as its initial state: the image a
    /// node's restart restores after a save, without probing the plugin again
    /// (a save changes no surface).
    pub fn with_state(&self, state: Vec<u8>) -> Self {
        Self {
            reference: PluginReference {
                state,
                ..self.reference.clone()
            },
            info: self.info.clone(),
            names: self.names.clone(),
            defaults: self.defaults.clone(),
            aliases: self.aliases.clone(),
            initial_state: true,
        }
    }
    /// The first note-input control: the controls from here on are the
    /// event buses the note inputs read, in their order.
    pub fn notes_control(&self) -> usize {
        self.info.parameters.len() + self.info.inputs.len() + self.info.outputs.len()
    }
    /// The parameter it reports its gain reduction with, and the control that
    /// says the control bus it is written to, both by index.
    fn reduction(&self) -> Option<(usize, usize)> {
        let id = self.info.reduction()?.id;
        let parameter = self.info.parameters.iter().position(|p| p.id == id)?;
        let control = self.names.iter().position(|n| n == REDUCTION)?;
        Some((parameter, control))
    }
    /// A control by its native-id name or by its alias.
    pub fn control_index(&self, name: &str) -> Option<u32> {
        let name = self.aliases.get(name).map_or(name, String::as_str);
        self.names.iter().position(|n| n == name).map(|n| n as u32)
    }
    /// Exactly the bus sets that processing reads and writes, and which of
    /// them it works on in place.
    pub fn usage(&self, values: &[f32]) -> (BusUsage, Vec<u32>) {
        let mut usage = BusUsage::default();
        let mut indices = Vec::new();
        let mut index = self.info.parameters.len();
        let main_input = self.info.main_input().map(|p| p.id);
        let main_output = self.info.main_output().map(|p| p.id);
        let mut worked = 0..0;
        for (read, ports) in [(true, &self.info.inputs), (false, &self.info.outputs)] {
            for port in ports {
                // A negative bus leaves the port unconnected.
                let first = values.get(index).copied().unwrap_or(0.0);
                if first >= 0.0 {
                    let from = first as usize;
                    let buses = from..from.saturating_add(port.channels as usize);
                    for bus in buses.clone() {
                        usage.mark_bus(bus, read, !read);
                        // worked on in place, as `process` writes it
                        if !read && Some(port.id) == main_output && worked.contains(&bus) {
                            usage.mark_replaced(bus);
                        }
                    }
                    if read && Some(port.id) == main_input {
                        worked = buses;
                    }
                }
                indices.push(index as u32);
                index += 1;
            }
        }
        (usage, indices)
    }
}
/// Whether a [`ReplyKind::PluginControl`] reply is a plugin asking to be
/// restarted.
pub(crate) fn asks_restart(msg: &ReplyMsg) -> bool {
    msg.values().get(1) == Some(&(EventKind::Restart as u32 as f32))
}
/// Per-node administrative lease and block-boundary quiescence handshake.
/// Only the non-RT worker locks the socket; the callback touches atomics alone.
pub struct PluginAdmin {
    phase: AtomicU32,
    /// Shared with the instance that takes this one's place when it is
    /// restarted: one process, one socket.
    control: Arc<std::sync::Mutex<clausters_plugin_host::runtime::Administration>>,
    /// The first generation of the process it administers, which a restart the
    /// plugin asked for leaves as it was.
    instance: u64,
    /// The latency it activated with.
    latency: u32,
    renewing: AtomicBool,
    /// How many restarts in a row left its latency as it was.
    futile: u32,
}
/// How many restarts in a row may leave a plugin's latency as it was before it
/// is taken as it is: one that asks at each start would never sound.
const FUTILE: u32 = 4;
impl PluginAdmin {
    /// Which process it administers, through every restart the plugin asks for.
    pub fn instance(&self) -> u64 {
        self.instance
    }
    /// Whether the plugin is being restarted because it asked: its process
    /// answers all along.
    pub fn renewing(&self) -> bool {
        self.renewing.load(Ordering::Acquire)
    }
    /// Whether a restart it asks for is made.
    pub fn renews(&self) -> bool {
        self.futile < FUTILE
    }
    /// Reserve this generation; overlapping state/restart requests are rejected.
    pub fn reserve(&self) -> Result<(), String> {
        self.phase
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| "plugin state operation already pending".into())
    }
    pub fn pending(&self) -> bool {
        !self.renewing() && matches!(self.phase.load(Ordering::Acquire), 1 | 2)
    }
    /// A failed transaction remains silent until explicit recovery.
    pub fn abort(&self) {
        self.renewing.store(false, Ordering::Release);
        self.phase.store(3, Ordering::Release);
    }
    /// Wait until the callback has stopped submitting jobs at a block boundary,
    /// before a state load replaces this generation.
    pub fn wait_boundary(&self) -> Result<(), String> {
        let start = std::time::Instant::now();
        while self.phase.load(Ordering::Acquire) != 2 {
            if start.elapsed() >= DEFAULT_TIMEOUT {
                return Err("plugin state boundary timeout".into());
            }
            std::thread::sleep(std::time::Duration::from_micros(50));
        }
        Ok(())
    }
    /// Operate the editor off RT without reserving or silencing the audio plane.
    pub fn editor(
        &self,
        command: clausters_plugin_host::format::EditorCommand,
    ) -> Result<clausters_plugin_host::format::EditorState, String> {
        if self.pending() {
            return Err("plugin state operation already pending".into());
        }
        self.control
            .lock()
            .map_err(|_| "plugin control poisoned")?
            .editor(command)
    }
    /// Convert values on the control worker and helper main thread.
    pub fn value_text(
        &self,
        id: u32,
        value: f64,
        text: Option<String>,
    ) -> Result<(f64, String), String> {
        if self.pending() {
            return Err("plugin state operation already pending".into());
        }
        self.control
            .lock()
            .map_err(|_| "plugin control poisoned")?
            .value_text(id, value, text)
    }
    /// Capture the live state while the instance keeps processing: saving
    /// is a main-thread call both formats allow during processing.
    pub fn save(&self) -> Result<Vec<u8>, String> {
        if self.pending() {
            return Err("plugin state operation already pending".into());
        }
        self.control
            .lock()
            .map_err(|_| "plugin state control poisoned")?
            .save_state()
    }
}

#[derive(Clone, Copy)]
struct HeldNote {
    source: u128,
    id: i32,
    native: i32,
    port: i16,
    channel: i16,
    key: i16,
    released: bool,
}
#[derive(Clone, Copy)]
struct Pedal {
    source: u128,
    port: i16,
    channel: i16,
    /// The channel its message named, which a pedal of every channel has too.
    named: u8,
    down: bool,
}
/// Maximum concurrently owned native notes in one persistent instance.
pub const HELD_NOTES: usize = 256;
/// Most parameter changes one job carries; the rest of the list is the notes'.
const PARAMETER_EVENTS: usize = clausters_core::wire::plugin_shm::EVENTS * 3 / 4;
/// One persistent helper, one bounded producer and preallocated block staging.
/// Dropped through the engine's garbage FIFO, never inside the audio callback.
pub struct PluginSynth {
    def: Arc<PluginDef>,
    audio: AudioInstance,
    admin: Arc<PluginAdmin>,
    state_loaded: bool,
    /// Whether it is the instance it takes the place of, started again: the
    /// plugin holds what that one was told ([`Self::renewed`]).
    renewed: bool,
    values: Vec<f32>,
    sent: Vec<f32>,
    maps: Vec<ControlMap>,
    /// The parameter that says its gain reduction and the control that says
    /// where ([`PluginDef::reduction`]).
    reduction: Option<(usize, usize)>,
    input: Vec<f32>,
    output: Vec<f32>,
    job: Job,
    open: bool,
    offline: bool,
    fault: u32,
    reported: bool,
    pending: EventList,
    note_ports: Vec<i16>,
    dialects: Vec<u32>,
    notes: Vec<Option<HeldNote>>,
    pedals: Vec<Option<Pedal>>,
    next_note: i32,
    tempo: f64,
    ended: [i32; clausters_core::wire::plugin_shm::EVENTS],
    ended_count: usize,
    /// The plugin starts afresh at its next span ([`SynthNode::reset`]).
    clears: bool,
    control_events: EventList,
    deferred: [Event; HELD_NOTES],
    deferred_count: usize,
    /// Notes named by their key that a lane's or a transport's release cut,
    /// as `(source, port, channel, key)`: the note-off their writer still
    /// owes them is theirs, and must not end a new note on the same key.
    orphans: [Option<(u128, i16, i16, i16)>; ORPHANS],
    next_orphan: usize,
    /// Set while a bus's events are sent: what does not fit a job goes out
    /// first in the next one rather than failing the instance, since a bus
    /// carries what its writers wrote, not what one job holds.
    spreading: bool,
}
/// Cut notes whose late note-off is remembered.
const ORPHANS: usize = 64;
impl PluginSynth {
    /// A live instance whose pipeline covers device callbacks of up to
    /// `device_frames` frames (zero before the first callback).
    pub fn new(def: Arc<PluginDef>, sample_rate: f32, device_frames: u32) -> Result<Self, String> {
        let depth = def.live_depth(device_frames);
        Self::with_mode(def, sample_rate, depth, false)
    }
    /// Build a synchronous helper endpoint exclusively for the offline renderer.
    pub(crate) fn offline(def: Arc<PluginDef>, sample_rate: f32) -> Result<Self, String> {
        let depth = def.reference.depth;
        Self::with_mode(def, sample_rate, depth, true)
    }
    fn with_mode(
        def: Arc<PluginDef>,
        sample_rate: f32,
        depth: u32,
        offline: bool,
    ) -> Result<Self, String> {
        let instance = def.instance(sample_rate, depth)?;
        let admin = PluginAdmin {
            phase: AtomicU32::new(0),
            control: Arc::new(std::sync::Mutex::new(instance.administration()?)),
            instance: instance.generation(),
            latency: instance.metadata().latency,
            renewing: AtomicBool::new(false),
            futile: 0,
        };
        Self::over(def, instance, admin, offline)
    }
    /// **The plugin of `admin` restarted as it asked**, in its own process: its
    /// state and its editor's window stay, and the latency is the new one. It
    /// waits for the node to stop feeding it, which `offline` it has already.
    /// `None` when something else is replacing the instance.
    pub fn renewed(
        def: Arc<PluginDef>,
        admin: &PluginAdmin,
        sample_rate: f32,
        depth: u32,
        offline: bool,
    ) -> Result<Option<Self>, String> {
        if admin.reserve().is_err() {
            return Ok(None);
        }
        admin.renewing.store(true, Ordering::Release);
        if offline {
            admin.phase.store(2, Ordering::Release);
        } else {
            admin.wait_boundary()?;
        }
        let instance = admin
            .control
            .lock()
            .map_err(|_| "plugin control poisoned")?
            .renew(def.config(sample_rate, depth))?;
        def.check_instance(&instance)?;
        let latency = instance.metadata().latency;
        let next = PluginAdmin {
            phase: AtomicU32::new(0),
            control: Arc::clone(&admin.control),
            instance: admin.instance,
            latency,
            renewing: AtomicBool::new(false),
            futile: if latency == admin.latency {
                admin.futile + 1
            } else {
                0
            },
        };
        let mut renewed = Self::over(def, instance, next, offline)?;
        renewed.renewed = true;
        Ok(Some(renewed))
    }
    /// The node over a loaded instance.
    fn over(
        def: Arc<PluginDef>,
        instance: Instance,
        admin: PluginAdmin,
        offline: bool,
    ) -> Result<Self, String> {
        let admin = Arc::new(admin);
        let audio = AudioInstance::new(instance)?;
        let note_ports = def
            .info
            .note_inputs
            .iter()
            .map(|port| {
                audio
                    .metadata()
                    .note_inputs
                    .iter()
                    .position(|native| native.id == port.id && native.dialects == port.dialects)
                    .map(|index| index as i16)
                    .ok_or("plugin note-port surface changed")
            })
            .collect::<Result<Vec<_>, _>>()?;
        if audio.metadata().note_inputs.len() != def.info.note_inputs.len() {
            return Err("plugin note-port surface changed".into());
        }
        let dialects = audio
            .metadata()
            .note_inputs
            .iter()
            .map(|port| port.dialects)
            .collect();
        let inputs = audio
            .metadata()
            .inputs
            .iter()
            .map(|p| p.channels as usize)
            .sum::<usize>();
        let outputs = audio
            .metadata()
            .outputs
            .iter()
            .map(|p| p.channels as usize)
            .sum::<usize>();
        Ok(Self {
            values: def.defaults.clone(),
            sent: def.defaults[..def.info.parameters.len()].to_vec(),
            maps: vec![ControlMap::UNMAPPED; def.names.len()],
            reduction: def.reduction(),
            def,
            audio,
            admin,
            state_loaded: false,
            renewed: false,
            input: vec![0.0; inputs * FRAMES],
            output: vec![0.0; outputs * FRAMES],
            job: Job::default(),
            open: false,
            offline,
            fault: 0,
            reported: false,
            pending: EventList::default(),
            note_ports,
            dialects,
            notes: vec![None; HELD_NOTES],
            pedals: vec![None; 64],
            next_note: 0,
            tempo: 120.0,
            ended: [0; clausters_core::wire::plugin_shm::EVENTS],
            ended_count: 0,
            clears: false,
            control_events: EventList::default(),
            deferred: [Event::default(); HELD_NOTES],
            deferred_count: 0,
            orphans: [None; ORPHANS],
            next_orphan: 0,
            spreading: false,
        })
    }
    /// **Its parameters set before it plays**, offline: a render counts the
    /// latencies before its first block, and a plugin may settle its own only
    /// once it has processed with them. It is told in a block of silence of
    /// its own and activated again, as a live one is where it asks for it,
    /// and what that block left in it is cleared before it plays. `None` where every
    /// parameter is at its default, which it was activated with.
    fn settled(&mut self) -> Result<Option<Arc<PluginAdmin>>, String> {
        let parameters = self.sent.len();
        if !self.offline || self.values[..parameters] == self.sent[..] {
            return Ok(None);
        }
        let config = self.audio.config();
        let mut events = EventList::default();
        // what a full job leaves goes in the next, while any is taken
        loop {
            self.job = Job::default();
            for index in 0..parameters {
                self.parameter(index, 0);
            }
            if self.job.events.count == 0 || self.audio.failure() != 0 {
                break;
            }
            self.job.spans[0] = Span {
                frames: FRAMES as u32,
                active: 1,
                tempo: self.tempo,
                ..Span::default()
            };
            self.job.span_count = 1;
            self.audio.receive(&mut self.output, &mut events);
            self.audio.publish_offline(&self.job, &self.input);
        }
        self.job = Job::default();
        let def = Arc::clone(&self.def);
        let rate = config.sample_rate as f32;
        let Some(mut next) = Self::renewed(def, &self.admin, rate, config.depth, true)? else {
            return Ok(None);
        };
        next.values.clone_from(&self.values);
        next.sent.clone_from(&self.sent);
        next.renewed = false;
        next.clears = true;
        *self = next;
        Ok(Some(self.administration()))
    }
    /// Pipeline delay of this instance, in engine blocks.
    pub fn depth(&self) -> u32 {
        self.audio.depth()
    }
    /// Administrative handle for this live generation, never shared by a def.
    pub fn administration(&self) -> Arc<PluginAdmin> {
        Arc::clone(&self.admin)
    }
    /// A load replaces parameter values but keeps routing and live maps.
    pub fn loaded_state(&mut self) {
        self.state_loaded = true;
    }
    fn fail(&mut self, failure: Failure) {
        self.audio.fail(failure);
        self.output.fill(0.0);
    }
    fn emit(&mut self, event: Event) {
        let ok = if self.open {
            self.job.events.push(event)
        } else {
            self.pending.push(event)
        };
        if ok {
            return;
        }
        // A release is never lost and never fails the instance for want of
        // room: it goes out first in the next job. A stop with a full
        // keyboard held is spread over a few blocks instead.
        let release = event.kind == EventKind::NoteOff as u32
            || event.kind == EventKind::NoteChoke as u32
            || (event.kind == EventKind::Midi as u32
                && matches!(
                    Message::parse(&event.id.to_le_bytes()),
                    Some(
                        Message::NoteOff { .. }
                            | Message::Control {
                                controller: 64,
                                value: 0,
                                ..
                            }
                    )
                ));
        if (release || self.spreading) && self.deferred_count < self.deferred.len() {
            self.deferred[self.deferred_count] = Event { offset: 0, ..event };
            self.deferred_count += 1;
        } else {
            self.fail(Failure::Capacity);
        }
    }
    fn native_note(&mut self, event: Event) {
        let dialects = self.dialects[event.port as usize];
        if dialects & 1 != 0 {
            self.emit(event);
        } else {
            let status = if event.kind == EventKind::NoteOn as u32 {
                0x90
            } else {
                0x80
            };
            self.emit(Event {
                kind: EventKind::Midi as u32,
                id: (status | event.channel as u32)
                    | ((event.key as u32) << 8)
                    | (((event.value * 127.0).round() as u32) << 16),
                ..event
            });
        }
    }
    fn owned(&self, note: HeldNote, source: u128, event: Event) -> bool {
        note.source == source
            && note.port == event.port
            && (event.channel == -1 || note.channel == event.channel)
            && (event.key == -1 || note.key == event.key)
            && (event.note_id == -1 || note.id == event.note_id)
    }
    fn note_event(&mut self, source: u128, mut event: Event) {
        if event.kind == EventKind::NoteOn as u32 {
            if self.notes.iter().flatten().any(|n| {
                (event.note_id >= 0
                    && n.source == source
                    && n.id == event.note_id
                    && n.port == event.port)
                    || (self.dialects[event.port as usize] & 1 == 0
                        && n.port == event.port
                        && n.channel == event.channel
                        && n.key == event.key)
            }) {
                self.fail(Failure::Protocol);
                return;
            }
            let Some(slot) = self.notes.iter_mut().find(|n| n.is_none()) else {
                self.fail(Failure::Capacity);
                return;
            };
            let Some(next) = self.next_note.checked_add(1) else {
                self.fail(Failure::Capacity);
                return;
            };
            self.next_note = next;
            *slot = Some(HeldNote {
                source,
                id: event.note_id,
                native: next,
                port: event.port,
                channel: event.channel,
                key: event.key,
                released: false,
            });
            event.note_id = next;
            self.native_note(event);
            return;
        }
        // A key's note-off its writer still owed a note that was cut is that
        // note's, and ends nothing new.
        if event.kind == EventKind::NoteOff as u32
            && event.note_id == -1
            && let Some(slot) = self.orphans.iter_mut().find(|o| {
                o.is_some_and(|(s, p, c, k)| {
                    s == source && p == event.port && c == event.channel && k == event.key
                })
            })
        {
            *slot = None;
            return;
        }
        for i in 0..self.notes.len() {
            let Some(note) = self.notes[i] else {
                continue;
            };
            if !self.owned(note, source, event)
                || (event.kind == EventKind::NoteOff as u32 && note.released)
            {
                continue;
            }
            if event.kind == EventKind::NoteOff as u32
                && self.pedals.iter().flatten().any(|p| {
                    p.source == source
                        && p.port == note.port
                        && (p.channel == -1 || p.channel == note.channel)
                        && p.down
                })
            {
                self.notes[i].as_mut().unwrap().released = true;
                break;
            }
            let native = Event {
                note_id: note.native,
                channel: note.channel,
                key: note.key,
                ..event
            };
            if event.kind == EventKind::Expression as u32 {
                self.emit(native);
            } else {
                self.notes[i] = None;
                self.native_note(native);
            }
            // A MIDI release without an identity releases the oldest matching attack.
            if event.kind == EventKind::NoteOff as u32 {
                break;
            }
        }
    }
    fn midi_event(&mut self, source: u128, event: Event) {
        let message = Message::parse(&event.id.to_le_bytes()).map(Message::played);
        let channel = if event.channel == -1 {
            -1
        } else {
            (event.id & 15) as i16
        };
        let address = Event {
            channel,
            note_id: -1,
            key: -1,
            ..event
        };
        match message {
            Some(
                note @ (Message::NoteOn { key, velocity, .. }
                | Message::NoteOff { key, velocity, .. }),
            ) => self.note_event(
                source,
                Event {
                    kind: if matches!(note, Message::NoteOn { .. }) {
                        EventKind::NoteOn
                    } else {
                        EventKind::NoteOff
                    } as u32,
                    key: i16::from(key),
                    value: f64::from(velocity) / 127.0,
                    ..address
                },
            ),
            Some(Message::Control {
                controller: 64,
                value,
                ..
            }) => {
                let index = self
                    .pedals
                    .iter()
                    .position(|p| {
                        p.is_some_and(|p| {
                            p.source == source && p.port == event.port && p.channel == channel
                        })
                    })
                    .or_else(|| self.pedals.iter().position(Option::is_none));
                let Some(index) = index else {
                    self.fail(Failure::Capacity);
                    return;
                };
                let down = value >= 64;
                self.pedals[index] = if down {
                    Some(Pedal {
                        source,
                        port: event.port,
                        channel,
                        named: (event.id & 15) as u8,
                        down,
                    })
                } else {
                    None
                };
                if self.dialects[event.port as usize] & 6 != 0 {
                    self.emit(event);
                }
                if !down {
                    for i in 0..self.notes.len() {
                        if let Some(note) = self.notes[i]
                            && note.source == source
                            && note.port == event.port
                            && (channel == -1 || note.channel == channel)
                            && note.released
                        {
                            self.notes[i] = None;
                            self.native_note(Event {
                                kind: EventKind::NoteOff as u32,
                                note_id: note.native,
                                key: note.key,
                                value: 0.0,
                                ..address
                            });
                        }
                    }
                }
            }
            Some(Message::Control {
                controller: 120 | 123,
                ..
            }) => self.note_event(
                source,
                Event {
                    kind: EventKind::NoteChoke as u32,
                    ..address
                },
            ),
            _ if self.dialects[event.port as usize] & 6 != 0 => self.emit(event),
            message => {
                let (id, key, value) = match message {
                    Some(Message::PolyPressure { key, pressure, .. }) => {
                        (6, i16::from(key), f64::from(pressure) / 127.0)
                    }
                    Some(Message::Pressure { pressure, .. }) => {
                        (6, -1, f64::from(pressure) / 127.0)
                    }
                    Some(Message::Bend { value, .. }) => {
                        (2, -1, (f64::from(value) - 8192.0) / 4096.0)
                    }
                    Some(Message::Control {
                        controller, value, ..
                    }) => match controller {
                        7 => (0, -1, f64::from(value) / 127.0),
                        10 => (1, -1, f64::from(value) / 63.5 - 1.0),
                        11 => (4, -1, f64::from(value) / 127.0),
                        74 => (5, -1, f64::from(value) / 127.0),
                        _ => {
                            self.fail(Failure::Protocol);
                            return;
                        }
                    },
                    _ => {
                        self.fail(Failure::Protocol);
                        return;
                    }
                };
                self.note_event(
                    source,
                    Event {
                        kind: EventKind::Expression as u32,
                        id,
                        key,
                        value,
                        ..address
                    },
                );
            }
        }
    }
    /// Choke every held note `released` selects. Bounded scan over the fixed
    /// note table; no allocation.
    /// Ends every note whose source `released` selects and lets its pedals
    /// go, saying so to a plugin that was told they were down: one left
    /// down there would hold every note after it.
    fn release_where(&mut self, offset: usize, released: impl Fn(u128) -> bool) {
        for i in 0..self.notes.len() {
            let Some(note) = self.notes[i] else {
                continue;
            };
            if !released(note.source) {
                continue;
            }
            if note.id == -1 {
                self.orphans[self.next_orphan] =
                    Some((note.source, note.port, note.channel, note.key));
                self.next_orphan = (self.next_orphan + 1) % ORPHANS;
            }
            self.notes[i] = None;
            self.native_note(Event {
                offset: offset as u32,
                kind: EventKind::NoteChoke as u32,
                note_id: note.native,
                port: note.port,
                channel: note.channel,
                key: note.key,
                ..Event::default()
            });
        }
        for i in 0..self.pedals.len() {
            let Some(pedal) = self.pedals[i].filter(|p| released(p.source)) else {
                continue;
            };
            self.pedals[i] = None;
            if self.dialects[pedal.port as usize] & 6 != 0 {
                self.emit(Event {
                    offset: offset as u32,
                    kind: EventKind::Midi as u32,
                    id: 0xb0 | u32::from(pedal.named) | (64 << 8),
                    port: pedal.port,
                    channel: pedal.channel,
                    ..Event::default()
                });
            }
        }
    }
    fn parameter(&mut self, index: usize, offset: usize) {
        if self.sent[index] == self.values[index] {
            return;
        }
        let p = &self.def.info.parameters[index];
        if p.flags & 8 != 0 {
            return;
        } // CLAP_PARAM_IS_READONLY
        let value = self.values[index] as f64;
        if !value.is_finite() || !((p.min as f32)..=(p.max as f32)).contains(&(value as f32)) {
            self.fail(Failure::Protocol);
            return;
        }
        // A burst of edits waits for room rather than failing the instance:
        // what is not sent stays unsent and goes out in a later slice, and
        // a quarter of the list stays free for notes.
        if self.job.events.count as usize >= PARAMETER_EVENTS {
            return;
        }
        if !self.job.events.push(Event {
            offset: offset as u32,
            kind: EventKind::Parameter as u32,
            id: p.id,
            value,
            note_id: -1,
            port: -1,
            channel: -1,
            key: -1,
            ..Event::default()
        }) {
            self.fail(Failure::Capacity);
        }
        self.sent[index] = self.values[index];
    }
}
impl PluginSynth {
    /// Tells the plugin the parameters that changed since it was last told,
    /// those a control bus drives read first.
    fn parameters(&mut self, ctx: &ProcessCtx) {
        for i in 0..self.values.len() {
            let map = self.maps[i];
            if map.bus >= 0 && !map.audio {
                self.values[i] = ctx.buses.control_value(map.bus as usize);
            }
        }
        for i in 0..self.sent.len() {
            self.parameter(i, ctx.offset);
        }
    }

    /// **One event read from note input `port`'s bus** (or addressed to the
    /// node), sent to the plugin in the port's dialect: native notes and
    /// expressions where the port takes them, MIDI where it takes only that,
    /// and what the port has no spelling for dropped -- a bus carries what
    /// any reader might want, and a reader takes what it can play.
    fn bus_event(&mut self, port: usize, e: &BusEvent) {
        self.spreading = true;
        self.read_bus_event(port, e);
        self.spreading = false;
    }

    fn read_bus_event(&mut self, port: usize, e: &BusEvent) {
        let Some(&native_port) = self.note_ports.get(port) else {
            return;
        };
        let dialects = self.dialects[native_port as usize];
        let native = dialects & 1 != 0;
        let midi = dialects & 6 != 0;
        let base = Event {
            offset: e.offset,
            port: port as i16,
            channel: e.channel,
            key: e.key,
            note_id: e.note_id,
            ..Event::default()
        };
        let bytes = |status: u8, d1: u8, d2: u8| Event {
            kind: EventKind::Midi as u32,
            id: u32::from(status) | (u32::from(d1) << 8) | (u32::from(d2) << 16),
            channel: e.channel,
            note_id: -1,
            key: -1,
            ..base
        };
        let channel = e.channel.clamp(0, 15) as u8;
        let data7 = |v: f64| (v.clamp(0.0, 1.0) * 127.0).round() as u8;
        let expression = |index: u32, value: f64| Event {
            kind: EventKind::Expression as u32,
            id: index,
            value,
            ..base
        };
        let event = match e.kind {
            Kind::NoteOn => {
                if e.joins >= 0 && self.join(native_port, e) {
                    return;
                }
                self.end_clashing(e.source, native_port, e);
                // A note past what the instance holds is not played: on a
                // shared bus that is a writer's excess, not a fault.
                if self.notes.iter().all(Option::is_some) {
                    return;
                }
                Event {
                    kind: EventKind::NoteOn as u32,
                    value: e.value,
                    ..base
                }
            }
            Kind::NoteOff => Event {
                kind: EventKind::NoteOff as u32,
                value: e.value,
                ..base
            },
            Kind::Choke => Event {
                kind: EventKind::NoteChoke as u32,
                ..base
            },
            Kind::Expression if native => expression(e.index, e.value),
            Kind::Expression if midi => match Expression::from_u32(e.index) {
                Some(Expression::Pressure) if e.key >= 0 => {
                    bytes(0xa0 | channel, e.key as u8, data7(e.value))
                }
                Some(Expression::Pressure) if e.note_id < 0 => {
                    bytes(0xd0 | channel, data7(e.value), 0)
                }
                Some(Expression::Tuning) if e.key < 0 && e.note_id < 0 => {
                    let v = ((e.value / 2.0).clamp(-1.0, 1.0) * 8191.0 + 8192.0).round() as u32;
                    bytes(0xe0 | channel, (v & 127) as u8, ((v >> 7) & 127) as u8)
                }
                Some(Expression::Brightness) if e.key < 0 && e.note_id < 0 => {
                    bytes(0xb0 | channel, 74, data7(e.value))
                }
                Some(Expression::Volume) if e.key < 0 && e.note_id < 0 => {
                    bytes(0xb0 | channel, 7, data7(e.value))
                }
                Some(Expression::Pan) if e.key < 0 && e.note_id < 0 => {
                    bytes(0xb0 | channel, 10, data7(e.value))
                }
                Some(Expression::Expression) if e.key < 0 && e.note_id < 0 => {
                    bytes(0xb0 | channel, 11, data7(e.value))
                }
                _ => return,
            },
            Kind::Expression => return,
            Kind::Controller => match (e.index, native) {
                (7, true) => expression(Expression::Volume as u32, e.value),
                (10, true) => expression(Expression::Pan as u32, e.value),
                (11, true) => expression(Expression::Expression as u32, e.value),
                (74, true) => expression(Expression::Brightness as u32, e.value),
                // The pedal and the all-notes-off messages are read as MIDI
                // whatever the dialect: the instance holds what they mean.
                (64 | 120 | 123, _) => bytes(0xb0 | channel, e.index as u8, data7(e.value)),
                (cc, false) if midi => bytes(0xb0 | channel, cc as u8, data7(e.value)),
                _ => return,
            },
            Kind::Bend if native => expression(Expression::Tuning as u32, e.value * 2.0),
            Kind::Bend if midi => {
                let v = (e.value.clamp(-1.0, 1.0) * 8191.0 + 8192.0).round() as u32;
                bytes(0xe0 | channel, (v & 127) as u8, ((v >> 7) & 127) as u8)
            }
            Kind::Pressure if native => expression(Expression::Pressure as u32, e.value),
            Kind::Pressure if midi => bytes(0xd0 | channel, data7(e.value), 0),
            Kind::Program if midi => bytes(0xc0 | channel, e.index as u8, 0),
            Kind::Bend | Kind::Pressure | Kind::Program | Kind::Control => return,
        };
        self.plugin_event(e.source, event);
    }

    /// A note-on that continues the note `e.joins` of its source. On the
    /// same key the held note goes on as the new one (a tie); on another key
    /// the new note sounds before the old one ends -- legato, which the plugin
    /// plays as it plays overlapping notes (a mono synth glides). A change of
    /// key is a new note in every dialect, never a retuning of the held one:
    /// a retuning is an inflection, and a join is an articulation. False when
    /// the source holds no such note, which then starts as any.
    fn join(&mut self, port: i16, e: &BusEvent) -> bool {
        let Some(i) = self.notes.iter().position(|n| {
            n.is_some_and(|n| n.source == e.source && n.id == e.joins && n.port == port)
        }) else {
            return false;
        };
        let held = self.notes[i].expect("found above");
        if held.key == e.key {
            if let Some(note) = self.notes[i].as_mut() {
                note.id = e.note_id;
            }
            return true;
        }
        // The new key sounds before the old one ends, so the line does not
        // break.
        self.note_event(
            e.source,
            Event {
                offset: e.offset,
                kind: EventKind::NoteOn as u32,
                note_id: e.note_id,
                port,
                channel: e.channel,
                key: e.key,
                value: e.value,
                ..Event::default()
            },
        );
        if let Some(j) = self
            .notes
            .iter()
            .position(|n| n.is_some_and(|n| n.native == held.native))
        {
            self.notes[j] = None;
            self.native_note(Event {
                offset: e.offset,
                kind: EventKind::NoteOff as u32,
                note_id: held.native,
                port,
                channel: held.channel,
                key: held.key,
                ..Event::default()
            });
        }
        true
    }

    /// What a new note would collide with ends first, as a retrigger: the
    /// source's note of the same id, and on a MIDI port, whatever sounds on
    /// the same channel and key. A bus is shared, so a collision is a
    /// writer's ordinary overlap and never a fault.
    fn end_clashing(&mut self, source: u128, port: i16, e: &BusEvent) {
        let keyed = self.dialects[port as usize] & 1 == 0;
        for i in 0..self.notes.len() {
            let Some(note) = self.notes[i] else {
                continue;
            };
            let same_id = e.note_id >= 0 && note.source == source && note.id == e.note_id;
            let same_key = keyed && note.channel == e.channel && note.key == e.key;
            if note.port != port || !(same_id || same_key) {
                continue;
            }
            self.notes[i] = None;
            self.native_note(Event {
                offset: e.offset,
                kind: EventKind::NoteOff as u32,
                note_id: note.native,
                port,
                channel: note.channel,
                key: note.key,
                ..Event::default()
            });
        }
    }
}

impl SynthNode for PluginSynth {
    fn reads_notes(&self) -> bool {
        true
    }

    fn settle(&mut self) -> Option<Arc<PluginAdmin>> {
        self.settled().unwrap_or_else(|why| {
            tracing::warn!(target: crate::logging::OSC_TARGET, "plugin not set before it plays: {why}");
            self.fail(Failure::Process);
            None
        })
    }

    fn note_event(&mut self, event: &BusEvent) {
        if !self.def.info.note_inputs.is_empty() {
            self.bus_event(0, event);
        }
    }

    fn prepare_slice(&mut self, ctx: &ProcessCtx, active: bool) {
        if self.admin.phase.load(Ordering::Acquire) >= 2 {
            return;
        }
        if !self.open {
            self.open = true;
            self.job = Job::default();
            // Deferred releases first, at the job's first sample, then what
            // arrived while no job was open.
            let mut sent = 0;
            while sent < self.deferred_count && self.job.events.push(self.deferred[sent]) {
                sent += 1;
            }
            self.deferred.copy_within(sent..self.deferred_count, 0);
            self.deferred_count -= sent;
            let pending = std::mem::take(&mut self.pending);
            for event in pending.values.iter().take(pending.count as usize) {
                self.emit(*event);
            }
            self.input.fill(0.0);
            let mut events = EventList::default();
            self.audio.receive(&mut self.output, &mut events);
            for event in events.values.iter().take(events.count as usize) {
                // the history's keys, pressed in its editor, or the restart it
                // asks for: nothing of its own changes, and whoever owns the
                // edits, or the instance, is told
                if event.is_step() || event.is_restart() {
                    if !self.control_events.push(*event) {
                        self.fail(Failure::Capacity);
                        break;
                    }
                    continue;
                }
                if matches!(event.kind, 4 | 8 | 9 | 10)
                    && event.note_id == -1
                    && event.port == -1
                    && event.channel == -1
                    && event.key == -1
                {
                    let Some(index) = self
                        .def
                        .info
                        .parameters
                        .iter()
                        .position(|p| p.id == event.id)
                    else {
                        self.fail(Failure::Protocol);
                        break;
                    };
                    let parameter = &self.def.info.parameters[index];
                    if !event.value.is_finite()
                        || (event.kind == 4
                            && !(parameter.min..=parameter.max).contains(&event.value))
                    {
                        self.fail(Failure::Protocol);
                        break;
                    }
                    if event.kind == 4 && self.maps[index].bus < 0 {
                        self.values[index] = event.value as f32;
                        self.sent[index] = event.value as f32;
                    } else if event.kind == 4 {
                        // A bus map remains authoritative after an editor edit.
                        self.sent[index] = f32::NAN;
                    }
                    if !self.control_events.push(*event) {
                        self.fail(Failure::Capacity);
                        break;
                    }
                }
                if event.kind == EventKind::NoteEnd as u32 {
                    for index in 0..self.notes.len() {
                        if let Some(note) = self.notes[index]
                            && (event.note_id == note.native
                                || (event.note_id == -1
                                    && (event.port == -1 || note.port == event.port)
                                    && (event.channel == -1 || note.channel == event.channel)
                                    && (event.key == -1 || note.key == event.key)))
                        {
                            self.notes[index] = None;
                            if note.id < -1 {
                                if self.ended_count == self.ended.len() {
                                    self.fail(Failure::Capacity);
                                } else {
                                    self.ended[self.ended_count] = note.id;
                                    self.ended_count += 1;
                                }
                            }
                        }
                    }
                }
            }
            // A node introduced mid-block has no input before its first slice.
            if ctx.offset != 0 {
                self.job.spans[0] = Span {
                    frames: ctx.offset as u32,
                    tempo: 120.0,
                    ..Span::default()
                };
                self.job.span_count = 1;
            }
        }
        let n = self.job.span_count as usize;
        if n == SPANS {
            self.fail(Failure::Capacity);
            return;
        }
        self.job.spans[n] = Span {
            offset: ctx.offset as u32,
            frames: ctx.frames as u32,
            active: u32::from(active)
                | match std::mem::take(&mut self.clears) {
                    true => SPAN_CLEARS,
                    false => 0,
                },
            playing: u32::from(ctx.transport.rolling),
            position: ctx.transport.position.min(i64::MAX as u64) as i64,
            tempo: self.tempo,
        };
        self.job.span_count += 1;
        // A frozen node is told its parameters here, since nothing of it is
        // processed: what it saves is then what it was set to, and a latency
        // they move is known before it plays.
        if !active {
            self.parameters(ctx);
        }
        // What the note inputs' buses hold for this slice.
        let first = self.def.notes_control();
        for port in 0..self.def.info.note_inputs.len() {
            let bus = self.values[first + port];
            if bus < 0.0 {
                continue;
            }
            let events = ctx.buses.events();
            for e in events.read(bus as u32, ctx.offset, ctx.frames) {
                self.bus_event(port, e);
            }
        }
    }
    fn finish_block(&mut self) {
        if self.open {
            if self.offline {
                self.audio.publish_offline(&self.job, &self.input);
            } else {
                self.audio.publish(&self.job, &self.input);
            }
            self.open = false;
        }
        if self.admin.phase.load(Ordering::Acquire) == 1 {
            self.admin.phase.store(2, Ordering::Release);
        }
        if self.admin.phase.load(Ordering::Acquire) == 3 {
            self.audio.fail(Failure::Protocol);
        }
        self.fault = self.audio.failure();
    }
    fn process(&mut self, ctx: &mut ProcessCtx) {
        if self.admin.phase.load(Ordering::Acquire) >= 2 {
            return;
        }
        for i in 0..self.values.len() {
            let map = self.maps[i];
            if map.bus >= 0 && map.audio {
                self.values[i] = ctx
                    .buses
                    .audio((map.bus as usize).min(ctx.buses.audio_count() - 1))[ctx.offset];
            }
        }
        self.parameters(ctx);
        if let Some((parameter, control)) = self.reduction
            && self.values[control] >= 0.0
        {
            // told as the gain it applies: a range above zero says what is
            // taken away
            let taken = self.def.info.parameters[parameter].min >= 0.0;
            let sign = if taken { -1.0 } else { 1.0 };
            let bus = self.values[control] as usize;
            ctx.buses.control.set(bus, sign * self.values[parameter]);
        }
        let range = ctx.offset..ctx.offset + ctx.frames;
        let mut control = self.def.info.parameters.len();
        let mut channel = 0;
        // the buses its main input reads, which its main output works on in
        // place: the two are one path, and a sidechain is not of it
        let mut worked = 0..0;
        let main_input = self.def.info.main_input().map(|p| p.id);
        let main_output = self.def.info.main_output().map(|p| p.id);
        for port in &self.def.info.inputs {
            // An unconnected (negative) or missing bus reads silence.
            let connected = self.values[control] >= 0.0;
            let first = self.values[control].max(0.0) as usize;
            if connected && Some(port.id) == main_input {
                worked = first..first.saturating_add(port.channels as usize);
            }
            for ch in 0..port.channels as usize {
                let staged =
                    &mut self.input[channel * FRAMES + range.start..channel * FRAMES + range.end];
                if connected && first.saturating_add(ch) < ctx.buses.audio_count() {
                    staged
                        .copy_from_slice(&ctx.buses.audio(first.saturating_add(ch))[range.clone()]);
                } else {
                    staged.fill(0.0);
                }
                channel += 1;
            }
            control += 1;
        }
        channel = 0;
        for port in &self.def.info.outputs {
            let connected = self.values[control] >= 0.0;
            let first = self.values[control].max(0.0) as usize;
            for ch in 0..port.channels as usize {
                let bus = first.saturating_add(ch);
                if connected && bus < ctx.buses.audio_count() {
                    let made =
                        &self.output[channel * FRAMES + range.start..channel * FRAMES + range.end];
                    let insert = Some(port.id) == main_output && worked.contains(&bus);
                    // SAFETY: the scheduler owns these buses through this node's StageMask.
                    unsafe { ctx.buses.put(bus, range.start, made, insert) };
                }
                channel += 1;
            }
            control += 1;
        }
    }
    fn set_control(&mut self, index: u32, value: f32) {
        if self
            .def
            .info
            .parameters
            .get(index as usize)
            .is_some_and(|p| p.flags & 8 != 0)
        {
            self.fail(Failure::Protocol);
            return;
        }
        if let Some(v) = self.values.get_mut(index as usize) {
            *v = value;
            self.maps[index as usize] = ControlMap::UNMAPPED;
        }
    }
    fn map_control(&mut self, index: u32, bus: i32, audio: bool) {
        if self
            .def
            .info
            .parameters
            .get(index as usize)
            .is_some_and(|p| p.flags & 8 != 0)
        {
            self.fail(Failure::Protocol);
            return;
        }
        if let Some(m) = self.maps.get_mut(index as usize) {
            *m = ControlMap { bus, audio };
        }
    }
    /// The plugin is asked at the next span, and the notes it held are over.
    fn reset(&mut self) {
        self.clears = true;
        for note in self.notes.iter_mut().filter_map(Option::take) {
            if note.id < -1 && self.ended_count < self.ended.len() {
                self.ended[self.ended_count] = note.id;
                self.ended_count += 1;
            }
        }
    }
    fn plugin_tempo(&mut self, bpm: f64) {
        self.tempo = bpm;
    }
    fn plugin_event(&mut self, source: u128, mut event: Event) {
        if event.port < 0 || event.port as usize >= self.def.info.note_inputs.len() {
            self.fail(Failure::Protocol);
            return;
        }
        event.port = self.note_ports[event.port as usize];
        if event.kind == EventKind::Midi as u32 {
            self.midi_event(source, event);
        } else {
            self.note_event(source, event);
        }
    }
    fn release_notes(&mut self, lane: Option<i32>, offset: usize) {
        let from_lane = |source: u128| {
            lane.is_none_or(|lane| {
                source >> 96 == 1 && ((source >> 32) & 0xffff_ffff) == lane as u32 as u128
            })
        };
        self.release_where(offset, from_lane);
    }
    fn release_transport_notes(&mut self, transport: usize, offset: usize) {
        let governed = |source: u128| {
            source >> 96 == 1 && ((source >> 64) & u32::MAX as u128) == transport as u128
        };
        self.release_where(offset, governed);
    }
    fn incarnation(&self) -> u64 {
        self.audio.generation()
    }
    fn control_state(&self, index: usize) -> Option<(f32, ControlMap)> {
        self.values.get(index).map(|v| (*v, self.maps[index]))
    }
    fn told(&self, index: usize) -> Option<f32> {
        self.sent.get(index).copied()
    }
    fn restore_controls_from(&mut self, prior: &dyn SynthNode) {
        for i in 0..self.values.len() {
            if let Some((value, map)) = prior.control_state(i) {
                if !self.state_loaded || i >= self.sent.len() {
                    self.values[i] = value;
                }
                self.maps[i] = map;
            }
            if self.renewed
                && i < self.sent.len()
                && let Some(told) = prior.told(i)
            {
                self.sent[i] = told;
            }
        }
    }
    fn ugen_count(&self) -> usize {
        1
    }
    fn latency(&self) -> usize {
        self.audio.depth() as usize * FRAMES + self.audio.metadata().latency as usize
    }
    fn has_replies(&self) -> bool {
        true
    }
    fn drain_replies(&mut self, node_id: i32, sink: &mut dyn FnMut(ReplyMsg)) {
        for event in self
            .control_events
            .values
            .iter()
            .take(self.control_events.count as usize)
        {
            let mut msg = ReplyMsg::new(ReplyKind::PluginControl, event.id as i32, "");
            msg.node_id = node_id;
            msg.push_value(event.value as f32);
            msg.push_value(event.kind as f32);
            let generation = self.audio.generation();
            for shift in [0, 16, 32, 48] {
                msg.push_value(((generation >> shift) & 65535) as f32);
            }
            sink(msg);
        }
        self.control_events.count = 0;
        for &token in &self.ended[..self.ended_count] {
            let mut msg = ReplyMsg::new(ReplyKind::PluginNoteEnd, token, "");
            msg.node_id = node_id;
            sink(msg);
        }
        self.ended_count = 0;
        if self.fault != 0 && !self.reported {
            let mut msg = ReplyMsg::new(ReplyKind::Fault, self.fault as i32, "Plugin");
            msg.node_id = node_id;
            sink(msg);
            self.reported = true;
        }
    }
}

#[cfg(all(test, feature = "plugin-clap"))]
mod offline_tests {
    use super::*;
    use crate::dsp::{Buses, ControlBuses, TransportCtx};

    fn instrument(name: &str) -> Arc<PluginDef> {
        let directory =
            std::env::temp_dir().join(format!("clausters-plugin-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("fixture.clap");
        assert!(
            std::process::Command::new("cc")
                .args([
                    "-std=c11",
                    "-O2",
                    "-fPIC",
                    "-shared",
                    "-I../../third_party/clap/include",
                    "../clausters-plugin-host/tests/fixtures/clap.c",
                    "-o"
                ])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let reference = serde_json::from_value(serde_json::json!({"format":"clap", "path":path, "id":"org.clausters.fixture.instrument", "inputs":[], "outputs":[{"id":0,"channels":1,"bus":0}]})).unwrap();
        Arc::new(PluginDef::probe(reference, 48000.0).unwrap())
    }

    fn context(buses: &Buses, offset: usize, frames: usize) -> ProcessCtx<'_> {
        ProcessCtx {
            sample_rate: 48000.0,
            full_sample_rate: 48000.0,
            buses,
            buffers: &[],
            local_buffers: &[],
            offset,
            frames,
            transport: TransportCtx::default(),
            server: crate::dsp::ServerFacts::default(),
        }
    }

    #[test]
    fn a_release_burst_larger_than_a_job_is_deferred_rather_than_failed() {
        let mut synth = PluginSynth::new(instrument("releases"), 48000.0, 0).unwrap();
        let buses = Buses::new(ControlBuses::new(16), 16);
        let held = clausters_core::wire::plugin_shm::EVENTS + 26;
        for block in 0..6 {
            synth.prepare_slice(&context(&buses, 0, FRAMES), true);
            if block < 3 {
                for key in (block * held / 3)..((block + 1) * held / 3) {
                    synth.plugin_event(
                        1,
                        Event {
                            kind: EventKind::NoteOn as u32,
                            port: 0,
                            channel: 0,
                            key: key as i16,
                            note_id: key as i32,
                            value: 0.5,
                            ..Default::default()
                        },
                    );
                }
            }
            if block == 3 {
                assert_eq!(synth.notes.iter().flatten().count(), held);
                synth.release_notes(None, 0);
                assert_eq!(
                    synth.deferred_count,
                    held - clausters_core::wire::plugin_shm::EVENTS
                );
            }
            synth.finish_block();
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert_eq!(synth.fault, 0, "block {block}");
        }
        assert_eq!(synth.deferred_count, 0);
        assert!(synth.notes.iter().all(Option::is_none));
    }

    /// A plugin that is told the pedal in MIDI is told it is up when the
    /// notes it holds are released, or it would hold every note after.
    #[test]
    fn releasing_the_notes_lets_go_of_a_pedal_the_plugin_was_told() {
        let mut synth = PluginSynth::new(instrument("pedal"), 48000.0, 0).unwrap();
        synth.dialects.iter_mut().for_each(|d| *d |= 2);
        let buses = Buses::new(ControlBuses::new(16), 16);
        synth.prepare_slice(&context(&buses, 0, FRAMES), true);
        let pedal = |value: u32| 0xb3 | (64 << 8) | (value << 16);
        synth.plugin_event(
            1,
            Event {
                kind: EventKind::Midi as u32,
                id: pedal(127),
                ..Default::default()
            },
        );
        synth.release_notes(None, 0);
        let events = synth.job.events;
        let told: Vec<u32> = events.values[..events.count as usize]
            .iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(told, [pedal(127), pedal(0)]);
        assert!(synth.pedals.iter().all(Option::is_none));
    }

    /// `/synth_new` takes the def's spare -- the very instance, already
    /// running -- and asks for the next; a spare of a replaced def is not
    /// taken and is handed back.
    #[test]
    fn a_new_node_takes_the_spare_and_a_replaced_def_drops_it() {
        use crate::osc::translate::CmdTranslator;
        let def = instrument("spare");
        let translator = {
            let mut t = CmdTranslator::new(48000.0);
            t.plugin_defs.insert("keys".into(), Arc::clone(&def));
            t
        };
        let spare = Box::new(PluginSynth::new(Arc::clone(&def), 48000.0, 0).unwrap());
        let generation = spare.incarnation();
        assert!(
            translator
                .offer_spare("keys".into(), Arc::clone(&def), spare)
                .is_none()
        );
        assert!(translator.has_spare("keys"));
        let (synth, _) = translator.make_synth("keys").unwrap();
        assert_eq!(synth.incarnation(), generation);
        assert!(!translator.has_spare("keys"));
        assert_eq!(translator.take_spare_requests(), ["keys"]);
        // Without a spare the node is still built, synchronously.
        let (other, _) = translator.make_synth("keys").unwrap();
        assert_ne!(other.incarnation(), generation);
        // A spare built for a def that has since been replaced is refused.
        let old = instrument("spare-old");
        let stale = Box::new(PluginSynth::new(Arc::clone(&old), 48000.0, 0).unwrap());
        assert!(translator.offer_spare("keys".into(), old, stale).is_some());
    }

    /// A 2048-frame device callback runs 32 blocks back to back: a result due
    /// inside it can only come from the previous callback. Sized for the
    /// callback, the pipeline delivers; sized for single blocks, it starves.
    #[test]
    fn the_pipeline_covers_a_device_callback_of_many_blocks() {
        let def = instrument("callback");
        assert_eq!(
            def.live_depth(0),
            clausters_core::wire::plugin_shm::DEFAULT_DEPTH
        );
        assert_eq!(def.live_depth(2048), 32);
        assert_eq!(def.live_depth(1 << 20), MAX_DEPTH);
        let buses = Buses::new(ControlBuses::new(16), 16);
        for (device_frames, starves) in [(2048, false), (0, true)] {
            let mut synth = PluginSynth::new(Arc::clone(&def), 48000.0, device_frames).unwrap();
            for _ in 0..8 {
                for _ in 0..32 {
                    synth.prepare_slice(&context(&buses, 0, FRAMES), true);
                    synth.finish_block();
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            assert_eq!(
                synth.fault == Failure::Starved as u32,
                starves,
                "device callback of {device_frames} frames"
            );
            if !starves {
                assert_eq!(synth.fault, 0);
            }
        }
    }

    /// **A plugin reset while it is frozen forgets what it was sounding**: a
    /// note held is over, and what it plays next is another.
    #[test]
    fn a_plugin_reset_while_frozen_is_silent_when_it_goes_on() {
        let mut synth = PluginSynth::offline(instrument("reset"), 48000.0).unwrap();
        let buses = Buses::new(ControlBuses::new(16), 16);
        let block = |synth: &mut PluginSynth, active: bool| {
            let mut ctx = context(&buses, 0, FRAMES);
            ctx.transport.rolling = active;
            synth.prepare_slice(&ctx, active);
            synth.finish_block();
            assert_eq!(synth.fault, 0);
            synth.output.iter().any(|sample| *sample != 0.0)
        };
        let note = Event {
            kind: EventKind::NoteOn as u32,
            key: 60,
            note_id: 1,
            value: 0.5,
            ..Default::default()
        };
        block(&mut synth, true);
        synth.plugin_event(1, note);
        assert!((0..8).any(|_| block(&mut synth, true)), "the note");
        for resets in [false, true] {
            block(&mut synth, false);
            if resets {
                synth.reset();
            }
            (0..8).for_each(|_| _ = block(&mut synth, false));
            let heard = (0..8).any(|_| block(&mut synth, true));
            assert_eq!(heard, !resets);
        }
    }

    #[test]
    fn offline_and_live_helpers_agree_on_frozen_spans_and_transport_jumps() {
        let def = instrument("slices");
        let mut live = PluginSynth::new(Arc::clone(&def), 48000.0, 0).unwrap();
        let mut offline = PluginSynth::offline(def, 48000.0).unwrap();
        let buses = Buses::new(ControlBuses::new(16), 16);
        let mut position = 0;
        let mut heard = false;
        for block in 0..20 {
            if block == 7 {
                position = 48000;
            }
            for (offset, frames) in [(0, 13), (13, 18), (31, 33)] {
                let active = !(3..6).contains(&block) && !(block == 2 && offset == 13);
                let ctx = ProcessCtx {
                    sample_rate: 48000.0,
                    full_sample_rate: 48000.0,
                    buses: &buses,
                    buffers: &[],
                    local_buffers: &[],
                    offset,
                    frames,
                    transport: TransportCtx {
                        position,
                        rolling: active,
                        ..Default::default()
                    },
                    server: crate::dsp::ServerFacts::default(),
                };
                for synth in [&mut live, &mut offline] {
                    synth.plugin_tempo(if block < 7 { 90.0 } else { 150.0 });
                    synth.prepare_slice(&ctx, active);
                    if block == 0 && offset == 13 {
                        synth.plugin_event(
                            1,
                            Event {
                                offset: 13,
                                kind: EventKind::NoteOn as u32,
                                port: 0,
                                channel: 0,
                                key: 60,
                                note_id: 1,
                                value: 0.5,
                                ..Default::default()
                            },
                        );
                    }
                    if block == 3 && offset == 0 {
                        synth.release_notes(None, 0);
                    }
                    if block == 5 && offset == 31 {
                        synth.plugin_event(
                            2,
                            Event {
                                offset: 31,
                                kind: EventKind::NoteOn as u32,
                                port: 0,
                                channel: 0,
                                key: 64,
                                note_id: 2,
                                value: 0.5,
                                ..Default::default()
                            },
                        );
                    }
                }
                if active {
                    position += frames as u64;
                }
            }
            live.finish_block();
            offline.finish_block();
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert_eq!(live.fault, 0);
            assert_eq!(offline.fault, 0);
            assert_eq!(live.output, offline.output);
            heard |= offline.output.iter().any(|value| *value > 1.0);
        }
        assert!(heard, "the resumed note must reflect the transport jump");
    }
}
