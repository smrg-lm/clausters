//! **The engine an editing application holds.**
//!
//! An editing application (the audio editor, the multitrack) is one program:
//! its windows, its domain and an engine of its own, in one process. This
//! crate is the engine half: the server's engine and command translator taken
//! as a library, spoken to with **built commands** pushed through the
//! engine's lock-free FIFO, never with OSC. There is no socket, no ring of
//! encoded packets and no network thread; the application is the only one
//! that talks to it.
//!
//! - [`AppEngine`] holds the engine's handle, the translator whose typed doors
//!   build the commands (`CmdTranslator::new_synth`, `new_graph`, ...), and,
//!   with the `realtime` feature, the audio device the engine runs on. Its
//!   [`AppEngine::pump`] takes back what the engine hands over (garbage, the
//!   ends of nodes) on the application's own turn.
//! - [`EngineMedium`] is a playback's medium over it
//!   ([`clausters_editing::apply::Medium`]): a playback written once answers
//!   ops, and this carries them out as commands at once, so it answers no
//!   steps to walk. Each playback has its own, with its own table of what its
//!   handles became, over one shared engine.
//!
//! The engine knows no file, no segment and no peaks: what it is handed is
//! nodes, buses, buffers and transport commands.

pub mod app;
/// A Faust def to compile in a page, and how a thread of one links what was
/// compiled ([`PageCompiler`]).
#[cfg(all(feature = "faust", target_arch = "wasm32"))]
pub use clausters::faust::{compiler::CompileJob, shared::set_linker as set_faust_linker};
/// Where the replies to a client of the engine in its own process go
/// ([`AppEngine::set_local_sink`]).
pub use clausters::osc::server::LocalSink;
/// How fast a device takes an engine's blocks, measured where they are
/// processed: a page's AudioWorklet does.
pub use clausters::server::device_rate::RateMeter;
/// What an engine publishes, read without its handle ([`AppEngine::reading`]).
pub use clausters::server::engine::EngineReading;
/// The engine's processing half, and the frames it processes a block at a
/// time: what a page's AudioWorklet runs ([`AppEngine::detached`]).
pub use clausters::server::engine::{BLOCK_SIZE, Engine, EngineHandle, Producer};
/// What an engine publishes in, in this process's memory or a file's
/// ([`AppEngine::on`]).
pub use clausters::server::ipc::Segment;
/// A sound file's header, through the decoder the clients read it with.
pub use clausters::server::nrt::{SoundInfo, probe_audio};
pub mod device;
mod following;
pub mod held;
pub mod listening;
pub mod steps;
pub mod take;

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use clausters::dsp::buffer::Buffer;
use clausters::node::{AddAction, ROOT_NODE_ID};
use clausters::osc::graph::GroupOrder;
use clausters::osc::graphdef::GraphDefSpec;
use clausters::osc::server::{Handed, NO_DEVICE, OscServer};
use clausters::osc::translate::{CmdTranslator, Control};
use clausters::server::engine::{Chain, Cmd, EndMark, idle_pair};
#[cfg(feature = "synth")]
use clausters::synthdef::SynthDefSpec;
use clausters_core::platform::unix_now;
use clausters_core::timing::tempomap::TempoMap;
use clausters_core::timing::transport_pass::{Locate, TransportReading};
use clausters_core::wire::ids::{IdError, IdShare, IdSpaces, ServerShape, Space};
use clausters_editing::apply::{Handles, Medium, Step};
use clausters_editing::instance::{Op, Place, Ports};

use device::{EngineConfig, EngineDevice, Opening};

/// **The share of the engine's ids the applications allocate from**: the
/// second half of every space. The engine is a server a client may reach
/// ([`OscServer::embedded`]), and two allocators over one space must take
/// disjoint slices of it, so the applications keep this one and a client of
/// the engine takes [`CLIENT_SHARE`].
pub const APPS_SHARE: IdShare = IdShare { index: 1, of: 2 };

/// **The share a client reaching the applications' engine allocates from**:
/// the first half of every space, beside [`APPS_SHARE`].
pub const CLIENT_SHARE: IdShare = IdShare { index: 0, of: 2 };

/// How many transports the engine an application opens has: an editor's
/// window takes one of its own, and the applications have half of them
/// ([`APPS_SHARE`]), so a server's default would leave room for a few
/// windows only.
const TRANSPORTS: usize = 64;

/// **How many DSP workers the engine and its renders run the parallel
/// groups on**: a multitrack's tracks are one (each writes buses of its
/// own), measured to render 64 tracks four times faster over eight workers
/// and to keep the worst real-time block inside its period over four. Half
/// the machine's threads, at most four, so the audio thread and the
/// application keep theirs; none on a machine of two threads or fewer. The
/// default only: a configuration may name another count
/// ([`EngineConfig::workers`]), and in real time the workers are woken only
/// while a callback's load asks for them. Parallel and sequential render the
/// same samples (`docs/parallel.md`).
pub fn workers() -> usize {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    if threads <= 2 {
        0
    } else {
        (threads / 2).min(4)
    }
}

/// A transport's loop or chain and its end mark, as last told.
#[derive(Clone, Default)]
struct Standing {
    looping: Option<(u64, u64)>,
    chain: Option<Chain>,
    end: Option<u64>,
}

/// **What something waits for** before it reaches the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// The end of this transport's cue.
    Cue(usize),
    /// The defs this transport's lanes play, read and being compiled.
    Defs(usize),
    /// The takes read ahead to be put in place of what plays
    /// ([`AppEngine::wait_for_take`]).
    Takes,
}

/// **One thing that waits** ([`Hold`]): a command, or an event lane made,
/// set or freed, which the engine takes in the order they were asked.
// A command is as wide as a synth's stage mask; these wait in a queue the
// application's turn drains, and a box apiece would allocate per command.
#[allow(clippy::large_enum_variant)]
enum Waiting {
    Cmd(Cmd),
    LaneNew {
        lane: i32,
        transport: usize,
        target: i32,
    },
    LaneSet {
        lane: i32,
        data: String,
        /// Whether `data` is what changed of its notes (`/lane_amend`).
        amends: bool,
    },
    LaneFree {
        lane: i32,
    },
}

/// **The tag the application's own requests to its engine go by** (a def
/// it makes for a document that names one, a plugin's editor it opens):
/// its replies are read for what a plugin's own editor moved and for why an
/// editor did not open ([`AppEngine::take_plugin_news`]); the rest, a
/// def's landing among them, is told otherwise (the defs' stamp).
pub const OWN_TAG: u32 = u32::MAX;

/// What the application's own tag was told of an edit: the node alone.
type EditHeard = (i32, i64, String, f64);

/// What the application's own tag was told, kept for its next turn.
#[derive(Debug, Default)]
struct Told {
    /// What plugins' own editors moved.
    edits: Vec<EditHeard>,
    /// Why an editor did not open.
    refusals: Vec<String>,
    /// The plugins that failed as they played: the node and why.
    faults: Vec<(i32, String)>,
    /// **The state capture asked and not answered yet**: its plugin's node,
    /// the fragments of its image as they come, and its end, `/done` or
    /// `/fail` (one capture at a time, as the protocol asks).
    saving: Option<Saving>,
}

/// One plugin's state being captured (`/plugin_saveState`).
#[derive(Debug)]
struct Saving {
    node: i32,
    fragments: Vec<Option<Vec<u8>>>,
    ended: Option<Result<(), String>>,
}

/// **How long a plugin is given to answer with its state**: a capture
/// runs on its host's main thread, between two of its own events.
const STATE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// The segment at `path`, made there or adopted, claimed by this process.
#[cfg(all(feature = "realtime", unix))]
fn served_segment(path: &std::path::Path) -> Result<Arc<clausters::server::ipc::Segment>, String> {
    use clausters::server::ipc::{Regions, Segment};
    let (segment, _) = Segment::open_or_create(path, Regions::default())
        .map_err(|e| format!("the segment at {}: {e}", path.display()))?;
    if !segment.claim_control() {
        return Err(format!(
            "the segment at {} is served by another process",
            path.display()
        ));
    }
    Ok(segment)
}

/// A segment is mapped from a file on Unix alone (`docs/ipc.md`).
#[cfg(all(feature = "realtime", not(unix)))]
fn served_segment(path: &std::path::Path) -> Result<Arc<clausters::server::ipc::Segment>, String> {
    Err(format!(
        "the segment at {}: this platform has none to map",
        path.display()
    ))
}

/// **One message for a MIDI output** ([`AppEngine::midi_sent`]): the port it
/// goes out of and the Unix second it is due, 0 for at once.
#[derive(Debug, Clone, PartialEq)]
pub struct MidiSent {
    pub port: Arc<str>,
    pub at: f64,
    pub bytes: Vec<u8>,
}

/// **The engine an application holds**: the server that serves it, whose
/// translator builds the application's commands and whose loop takes back
/// what the engine hands over, and the device it runs on when it has one.
///
/// The engine is served as a server's is ([`OscServer::embedded`]) so that a
/// client reaching it and the application share one translator, one mirror
/// of the node tree, one set of transports and one collection of garbage and
/// node ends; the application is the server's client in the process, with
/// typed doors instead of OSC.
pub struct AppEngine {
    server: OscServer,
    sample_rate: f32,
    channels: usize,
    /// **What processes it**; `None` for an engine driven by hand, block by
    /// block.
    device: Option<Box<dyn EngineDevice>>,
    /// What its device was opened with.
    config: EngineConfig,
    /// The inputs an engine driven by hand is fed ([`Self::set_inputs`]).
    inputs: usize,
    /// **The processing half nobody processes**, of an engine left without a
    /// device by a change none would take ([`Self::reopen`]): its commands
    /// wait there.
    idle: Option<Engine>,
    /// What became of the device, for the application to say
    /// ([`Self::take_device_said`]).
    device_said: Vec<(bool, String)>,
    /// How many recordings of MIDI it has begun ([`Self::record_midi`]).
    midi_recorded: i64,
    /// [`Self::midi_bus`], by the input it is of, once asked for.
    midi_buses: Vec<(Option<String>, i32)>,
    /// **What waits for a cue, or for a def**: the commands pushed after a
    /// transport's cue, held until the engine says the cue is over, so a play
    /// rolls once its readers hold the frames it starts on -- as a client waits
    /// for the cue's `/done` before it rolls a server's transport. A play whose
    /// notes name a def that is being compiled waits the same way. The commands
    /// and lane changes after it are in the order they were asked.
    held: VecDeque<(Hold, Vec<Waiting>)>,
    /// The takes [`Hold::Takes`] waits for, and the sample of the engine's
    /// clock each was asked at.
    takes: Vec<(std::sync::Weak<take::Pace>, u64)>,
    /// **The defs each transport's last play named and nobody has**, until the
    /// application takes them ([`Self::take_unfound`]).
    unfound: HashMap<usize, Vec<String>>,
    /// Whether each transport was last told to roll, and has not stopped on
    /// its end mark since.
    rolling: HashMap<usize, bool>,
    /// The speed each transport was last told to count at, where it was told
    /// one ([`Op::TransportRecount`]).
    speeds: HashMap<usize, f64>,
    /// **What is pushed while the application gathers it**
    /// ([`Self::gather`]).
    gathered: Option<Vec<Cmd>>,
    /// **The groups at the top of the tree a client freed nodes under**
    /// since the application last looked ([`Handed::Freed`],
    /// [`Self::settle_freed`]): what it made there may be gone, which its
    /// medium answers ([`EngineMedium`]'s `lost`).
    freed: std::collections::HashSet<i32>,
    /// **The event lanes it plays**, fed ahead of their transports on the
    /// application's turn ([`Self::pump`]), as a server's network loop feeds
    /// its own.
    lanes: clausters::osc::server::lanes::EventLanes,
    /// Each transport's loop and end mark, as last told: where a lane is fed
    /// from.
    standings: HashMap<usize, Standing>,
    /// The last locate sent to each transport, which is where it is said to be
    /// and its lanes are fed from until the engine makes it.
    locates: HashMap<usize, Locate>,
    /// **The take readers it plays**, as put by [`Self::install_take`]: what
    /// [`Self::fill_readers`] waits for.
    readers: Vec<std::sync::Weak<take::Pace>>,
    /// **Where the engine's sample 0 stands in Unix seconds**, as the server
    /// last placed it, published as the bits of an `f64` for a reader on
    /// another thread ([`Self::unix_epoch_cell`]).
    epoch: Arc<AtomicU64>,
    /// **Who compiles a Faust def for it**, in a page ([`PageCompiler`]).
    #[cfg(all(feature = "faust", target_arch = "wasm32"))]
    compiler: Option<Box<dyn PageCompiler>>,
    /// **The files its nodes write and read**, in a page, whose engine has no
    /// thread for them: served on the application's turn ([`Self::pump`]).
    #[cfg(all(feature = "synth", target_arch = "wasm32"))]
    streams: clausters::dsp::disk::Streams,
    /// **The segment a client reaches the engine through**, and the file it
    /// is mapped from, when it was opened with one ([`Self::open_at`]):
    /// given back and removed when the engine goes.
    #[cfg(feature = "realtime")]
    segment: Option<(Arc<clausters::server::ipc::Segment>, std::path::PathBuf)>,
    /// **What the application's own tag was told** ([`OWN_TAG`]), once it
    /// listens: from the first plugin's editor it opens.
    told: Option<Arc<Mutex<Told>>>,
}

#[cfg(feature = "realtime")]
impl Drop for AppEngine {
    fn drop(&mut self) {
        if let Some((segment, path)) = self.segment.take() {
            segment.release_control();
            clausters::server::ipc::remove_segment(&path);
        }
    }
}

impl std::fmt::Debug for AppEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppEngine")
            .field("sample_rate", &self.sample_rate)
            .field("channels", &self.channels)
            .finish()
    }
}

impl AppEngine {
    /// An engine over `handle`, driven by whoever holds its other half (an
    /// engine a test processes block by block): nothing is opened.
    pub fn over(handle: EngineHandle) -> AppEngine {
        let sample_rate = handle.sample_rate;
        let channels = handle.channels;
        let now = unix_now();
        let mut server = OscServer::embedded(handle, now);
        server.translator_mut().offer_midi_outputs();
        AppEngine {
            server,
            sample_rate,
            channels,
            device: None,
            config: EngineConfig::default(),
            inputs: 0,
            idle: None,
            device_said: Vec::new(),
            midi_recorded: 0,
            midi_buses: Vec::new(),
            held: VecDeque::new(),
            takes: Vec::new(),
            unfound: HashMap::new(),
            rolling: HashMap::new(),
            speeds: HashMap::new(),
            gathered: None,
            freed: std::collections::HashSet::new(),
            lanes: Default::default(),
            standings: HashMap::new(),
            locates: HashMap::new(),
            readers: Vec::new(),
            epoch: Arc::new(AtomicU64::new(now.to_bits())),
            #[cfg(all(feature = "faust", target_arch = "wasm32"))]
            compiler: None,
            #[cfg(all(feature = "synth", target_arch = "wasm32"))]
            streams: clausters::dsp::disk::Streams::new(f64::from(sample_rate)),
            #[cfg(feature = "realtime")]
            segment: None,
            told: None,
        }
    }

    /// **An engine with no device**, at `sample_rate` and `channels` wide,
    /// and the engine's half that processes it, for whoever drives it block
    /// by block: a page's AudioWorklet, a test. It is the engine
    /// `Self::open_at` opens in all but where its samples go, its taps and its
    /// meters in a segment of its own memory.
    pub fn detached(
        sample_rate: f32,
        channels: usize,
    ) -> (AppEngine, clausters::server::engine::Engine) {
        let (app, engine, _) = Self::detached_with_input(sample_rate, channels, 0);
        (app, engine)
    }

    /// [`Self::detached`] with `inputs` inputs, and where whoever drives it
    /// puts what comes in: interleaved, a block at a time.
    pub fn detached_with_input(
        sample_rate: f32,
        channels: usize,
        inputs: usize,
    ) -> (AppEngine, clausters::server::engine::Engine, Producer<f32>) {
        let opening = Opening {
            config: &EngineConfig::default(),
            exact: false,
            segment: Some(Segment::in_memory()),
            after: None,
        };
        let (engine, handle, ring) = opening.engine(sample_rate, channels, inputs);
        (AppEngine::over(handle), engine, ring)
    }

    /// **An engine on `device`**, opened with `config` and publishing in
    /// `segment`. What the device does not take of the configuration it has
    /// its own of, so an application starts whatever the machine has.
    ///
    /// # Errors
    /// Where the device opens nothing at all.
    pub fn on(
        mut device: Box<dyn EngineDevice>,
        config: &EngineConfig,
        segment: Option<Arc<Segment>>,
    ) -> Result<AppEngine, String> {
        let handle = device.open(Opening {
            config,
            exact: false,
            segment,
            after: None,
        })?;
        let mut engine = AppEngine::over(handle);
        engine.device = Some(device);
        engine.config = config.clone();
        engine.watch_device();
        Ok(engine)
    }

    /// **An engine on the machine's audio device, served at `shm`**:
    /// with a path, the engine runs over a segment mapped from that file
    /// (made there, or adopted when it is there and nobody serves it), whose
    /// ring a client reaches the engine through, served as a server's is
    /// ([`Self::serve`]); the file is removed when the engine goes. Refused
    /// when another process serves the segment, and on a platform with no
    /// segment to map (Windows). Its parallel groups run over the
    /// configuration's DSP threads and fork only while a callback's load asks
    /// for it (`docs/parallel.md`).
    #[cfg(feature = "realtime")]
    pub fn open_at(
        shm: Option<&std::path::Path>,
        config: &EngineConfig,
    ) -> Result<AppEngine, String> {
        let segment = shm.map(served_segment).transpose()?;
        let device = Box::new(device::Machine::default());
        let mut engine = AppEngine::on(device, config, segment.clone())?;
        if let (Some(segment), Some(path)) = (segment, shm) {
            engine
                .attach_ring(Arc::clone(&segment))
                .map_err(|e| e.to_string())?;
            engine.segment = Some((segment, path.to_path_buf()));
        }
        Ok(engine)
    }

    /// **What became of its device since it was last asked**: whether there is
    /// one, and a sentence.
    pub fn take_device_said(&mut self) -> Vec<(bool, String)> {
        std::mem::take(&mut self.device_said)
    }

    /// What its device was opened with.
    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    /// **Boots the engine again with `config`**, on a device opened with
    /// exactly that. Its server goes on: its clients, their ring and their
    /// subscriptions, the defs, the buffers and what each transport was told
    /// are what they were, everything counted in samples at the new rate
    /// (`OscServer::change_engine`). Its nodes are gone, the applications'
    /// among them, which make theirs again; every transport stands where it
    /// was. The input is open after if it was before.
    ///
    /// The device is let go of before the new one is opened, since the two
    /// may be one that takes a single program.
    ///
    /// # Errors
    /// What the device refused, the engine being **back on the configuration
    /// it had**, or on what the machine has where that is gone too. The sizes of
    /// `config` are the next engine's ([`EngineConfig::sized_as`]). With no
    /// device left at all, it is there and nothing processes it until it is
    /// opened again. An engine driven by hand has none to change.
    pub fn reopen(&mut self, config: &EngineConfig) -> Result<(), String> {
        let config = config.clone().sized_as(&self.config);
        let silent = self.idle.is_some();
        let opened = self.open_again(Some(&config));
        match (silent, self.idle.is_some()) {
            (_, true) => {
                let why = opened.as_ref().err().map_or("", String::as_str);
                self.server
                    .say_device(false, &format!("{NO_DEVICE}: {why}"));
            }
            (true, false) => self.server.say_device(true, "the audio device is open"),
            (false, false) => {}
        }
        opened
    }

    /// Whether the device its output is on was lost, said once
    /// ([`Self::go_on`]); an input lost is told of here, since nothing else
    /// changes.
    pub fn lost(&mut self) -> bool {
        let [output, input] = self.server.handle().counters().take_lost();
        if input && !output {
            let what = "the audio input was lost: nothing is heard or recorded from it";
            self.server.say_device(true, what);
        }
        output
    }

    /// **Goes on over what the machine has** where the device it was on is
    /// gone, as [`Self::reopen`] goes on over another configuration, and says
    /// so to the application and to the clients: the device it was opened on
    /// where it is there again, or the system's default. The configuration
    /// stays what was asked for.
    pub fn go_on(&mut self) {
        let opened = self.open_again(None);
        let name = self.device.as_ref().and_then(|device| device.name());
        match opened {
            Ok(()) => {
                let on = name.map_or_else(|| "another".into(), |name| format!("\"{name}\""));
                let what = format!("the audio device was lost: playing on {on}");
                self.server.say_device(true, &what);
            }
            Err(why) => {
                let what = format!("{NO_DEVICE}: the one there was is lost ({why})");
                self.server.say_device(false, &what);
            }
        }
    }

    /// Opens the device again, with `config` or, with none, with what it takes
    /// of the one it had.
    fn open_again(&mut self, config: Option<&EngineConfig>) -> Result<(), String> {
        let Some(mut device) = self.device.take() else {
            return Err("this engine has no audio device to change".into());
        };
        let input = device.inputs() > 0;
        device.close();
        self.idle = None;
        self.server.engine_stopped();
        let was = self.server.handle();
        let (after, segment) = (was.after(), was.segment().cloned());
        let mut open = |config: &EngineConfig, exact| {
            device.open(Opening {
                config,
                exact,
                segment: segment.clone(),
                after: Some(after.clone()),
            })
        };
        let (opened, mut refused) = match config.map(|config| (config, open(config, true))) {
            Some((config, Ok(handle))) => {
                self.config = config.clone();
                (Ok(handle), None)
            }
            Some((_, Err(why))) => {
                let before = open(&self.config, true);
                (before.or_else(|_| open(&self.config, false)), Some(why))
            }
            None => (open(&self.config, false), None),
        };
        let handle = opened.unwrap_or_else(|why| {
            tracing::error!("the applications' engine has no audio device: {why}");
            refused.get_or_insert(why);
            let (engine, handle) = idle_pair(self.server.handle(), after);
            self.idle = Some(engine);
            handle
        });
        self.device = Some(device);
        self.over_again(handle)?;
        self.watch_device();
        if input && let Err(why) = self.open_input() {
            tracing::warn!("the input was not opened again: {why}");
        }
        refused.map_or(Ok(()), Err)
    }

    /// Has the device watched for asking nothing, where it is the machine's.
    fn watch_device(&mut self) {
        let named = self.device.as_ref().is_some_and(|d| d.name().is_some());
        self.server.watch_clock(named && self.idle.is_none());
    }

    /// Goes on over the engine behind `handle`: nothing rolls on it, nothing
    /// waits for it, and it was told of no lane. Each transport counts at the
    /// speed it was told and stands where it did.
    fn over_again(&mut self, handle: EngineHandle) -> Result<(), String> {
        let ratio = f64::from(handle.sample_rate) / f64::from(self.sample_rate);
        let at = |samples: u64| (samples as f64 * ratio).round() as u64;
        let speeds = std::mem::take(&mut self.speeds);
        let stood: Vec<(usize, f64, u64)> = (speeds.iter())
            .filter(|(_, speed)| **speed != 1.0)
            .map(|(&t, &speed)| (t, speed, at(self.transport_position(t))))
            .collect();
        self.sample_rate = handle.sample_rate;
        self.channels = handle.channels;
        self.held.clear();
        self.takes.clear();
        self.gathered = None;
        self.rolling.clear();
        self.freed.clear();
        self.lanes = Default::default();
        for told in self.standings.values_mut() {
            told.looping = told.looping.map(|(from, to)| (at(from), at(to)));
            told.chain = told.chain.as_ref().map(|chain| chain.at_rate(ratio));
            told.end = told.end.map(at);
        }
        self.locates.clear();
        #[cfg(all(feature = "synth", target_arch = "wasm32"))]
        {
            // the files the nodes that are gone had open, closed
            self.streams.turn();
            self.streams = clausters::dsp::disk::Streams::new(f64::from(self.sample_rate));
        }
        self.server.change_engine(handle)?;
        // what was handed over is of what is gone
        let _ = self.server.take_handed();
        for (transport, speed, position) in stood {
            let told = self.standings.get(&transport).cloned().unwrap_or_default();
            self.push(vec![
                Cmd::TransportRecount {
                    transport,
                    speed,
                    span: told.looping.map(|(from, to)| from..to),
                    mark: None,
                },
                Cmd::TransportLocate {
                    transport,
                    position,
                },
            ]);
        }
        self.speeds = speeds;
        self.follow_wall();
        Ok(())
    }

    /// **The defs kept in `folders`** are the engine's from now on, the first
    /// folder written and the rest read under it
    /// (`clausters_core::formats::project::Data::layers`): every application
    /// plays them, and one a client of the engine sends is kept, as a server
    /// keeps it. Told again, for another project, what the ones before keep is
    /// given up; with no folder, nothing is kept.
    ///
    /// The applications' own defs are never written, and none of that name is
    /// read over them. Neither are the MIDI bindings and the graphs that start
    /// with a server: those are the server's.
    pub fn keep_defs(&mut self, folders: &[std::path::PathBuf]) {
        use clausters::server::defstore::DefStore;
        match DefStore::over(folders) {
            Ok(store) => self.server.attach_store(store.defs_only()),
            Err(e) => {
                self.server.detach_store();
                if !folders.is_empty() {
                    tracing::warn!("app engine: no def is kept: {e}");
                }
            }
        }
    }

    /// **The defs the last play of `transport` named and nobody has**, told
    /// once: their notes are silent.
    pub fn take_unfound(&mut self, transport: usize) -> Vec<String> {
        self.unfound.remove(&transport).unwrap_or_default()
    }

    /// **The defs lane `lane` plays, as the store has them now**: one read for
    /// it clears what the lane had built with the one before. Answers the ones
    /// nobody has.
    fn refresh_lane(&mut self, lane: i32) -> Vec<String> {
        let names = self.lanes.defs(lane, self.server.translator());
        let (read, missing) = self.server.refresh_defs(&names);
        if read && let Some(cmd) = self.lanes.clear(lane, false, self.server.translator_mut()) {
            let _ = self.server.handle_mut().send(cmd);
        }
        missing
    }

    /// Whether lane `lane` plays a def that is being compiled.
    fn lane_waits(&self, lane: i32) -> bool {
        self.server.compiles_restored()
            && self
                .server
                .awaits_defs(&self.lanes.defs(lane, self.server.translator()))
    }

    /// Whether a lane on `transport` does.
    fn transport_waits(&self, transport: usize) -> bool {
        self.server.compiles_restored()
            && self
                .lanes
                .on(transport)
                .into_iter()
                .any(|lane| self.lane_waits(lane))
    }

    /// **A play is about to roll `transport`**: what its lanes name is looked up
    /// again, and read when its record is another. Answers whether one of them
    /// is still being compiled, which the play waits for.
    fn ready_defs(&mut self, transport: usize) -> bool {
        let mut missing = Vec::new();
        for lane in self.lanes.on(transport) {
            missing.extend(self.refresh_lane(lane));
        }
        if self.transport_waits(transport) {
            return false;
        }
        missing.sort();
        missing.dedup();
        for lane in self.lanes.on(transport) {
            self.feed_lane(lane);
        }
        if missing.is_empty() {
            self.unfound.remove(&transport);
        } else {
            self.unfound.insert(transport, missing);
        }
        true
    }

    /// **The file of the segment a client reaches the engine through**, when
    /// it was opened with one ([`Self::open_at`]).
    #[cfg(feature = "realtime")]
    pub fn segment_path(&self) -> Option<&std::path::Path> {
        self.segment.as_ref().map(|(_, path)| path.as_path())
    }

    /// **Serves `segment`'s ring**: a client reaching the engine through it
    /// is served by [`Self::serve`]. What `Self::open_at` does with the
    /// segment it opens the device over; an engine driven by hand takes one
    /// this way (a test of what a client is answered).
    pub fn attach_ring(
        &mut self,
        segment: Arc<clausters::server::ipc::Segment>,
    ) -> std::io::Result<()> {
        use clausters::server::ipc::{IpcPeer, Role};
        self.server.attach_ipc(IpcPeer::new(segment, Role::Server))
    }

    /// **Where the engine's sample 0 stands in Unix seconds**, published for
    /// a reader that cannot lock the engine (a page's worklet answering a
    /// clock anchor): the bits of an `f64`, moved whenever the server places
    /// sample 0 again (`Self::follow_wall`).
    pub fn unix_epoch_cell(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.epoch)
    }

    /// **Keeps the Unix axis wall-clocked timetags land on with the wall
    /// clock**, before a client's packet is served: the server's rule
    /// (`OscServer::follow_wall`), so an engine whose audio stood still -- a
    /// page's, until its first gesture or while the page suspends it -- does
    /// not make a note sent "now" wait the gap out.
    fn follow_wall(&mut self) {
        if self.server.follow_wall(unix_now())
            && let Some(epoch) = self.server.unix_epoch()
        {
            self.epoch.store(epoch.to_bits(), Ordering::Release);
        }
    }

    /// **Serves one packet from a client in this process** tagged `tag`, as
    /// a ring's client is served, its replies handed to the sink set for the
    /// tag ([`Self::set_local_sink`]): how the program that holds the engine
    /// (the GUI host, for its bound widgets and its queries) is its client
    /// beside a script on the ring.
    pub fn serve_local(&mut self, bytes: &[u8], tag: u32) {
        self.follow_wall();
        self.server.serve_local(bytes, tag);
    }

    /// **Installs samples a client decoded as buffer `index`**
    /// (interleaved, `channels` wide, at `sample_rate`): a page's
    /// `/buffer_allocRead`, which the page decodes and hands over, through
    /// the server's own install path, so a client's `/buffer_query` sees it.
    pub fn install_samples(
        &mut self,
        index: usize,
        channels: usize,
        sample_rate: f64,
        samples: Vec<f32>,
    ) -> Result<(), String> {
        if channels == 0 || !samples.len().is_multiple_of(channels) {
            return Err(format!(
                "{} samples are not a multiple of {channels} channels",
                samples.len()
            ));
        }
        let frames = samples.len() / channels;
        let buffer = Buffer::new(samples, channels, frames, sample_rate);
        self.server.install_buffer(index, Arc::new(buffer))
    }

    /// **Where the replies to the client in this process tagged `tag` go**
    /// ([`Self::serve_local`]), its notifications included.
    pub fn set_local_sink(&mut self, tag: u32, sink: LocalSink) {
        self.server.set_local_sink(tag, sink);
    }

    /// **Opens or raises the native editor of plugin node `node`**, on this
    /// machine. From the first one the application listens to its own tag
    /// ([`OWN_TAG`]) and is told what an editor moves: its notifications
    /// asked for, and kept for [`Self::take_plugin_news`]. Whether it opened
    /// is told later, a refusal among the edits' reasons.
    pub fn open_plugin_editor(&mut self, node: i32) {
        use clausters_core::wire::osc::OscType;
        // an effect in a graph's slot is a group with the plugin among its
        // members: the editor is the plugin's
        let node = self.plugin_within(node).unwrap_or(node);
        self.listen();
        self.serve_own("/plugin_openEditor", vec![OscType::Int(node)]);
    }

    /// **What the application's own tag is told, from now on** ([`OWN_TAG`]):
    /// the sink that keeps it, set once, and the notifications asked for.
    fn listen(&mut self) -> Arc<Mutex<Told>> {
        use clausters_core::wire::osc::OscType;
        if let Some(told) = &self.told {
            return Arc::clone(told);
        }
        let told = Arc::new(Mutex::new(Told::default()));
        let into = Arc::clone(&told);
        self.server.set_local_sink(
            OWN_TAG,
            Box::new(move |bytes: &[u8]| keep_told(bytes, &into)),
        );
        self.told = Some(Arc::clone(&told));
        self.serve_own("/server_notify", vec![OscType::Int(1)]);
        told
    }

    /// **The state plugin node `node` is in now**, opaque, as its plugin
    /// saves it (`/plugin_saveState`): what its controls do not say, which
    /// a save of the document that holds it keeps. `node` may be a group
    /// the plugin is in (an effect's slot). Waits for the plugin's answer,
    /// serving the engine meanwhile, at most two seconds (`STATE_WAIT`).
    pub fn plugin_state(&mut self, node: i32) -> Result<Vec<u8>, String> {
        use clausters_core::wire::osc::OscType;
        let node = self
            .plugin_within(node)
            .ok_or("no plugin sounds at that node")?;
        let told = self.listen();
        told.lock().unwrap_or_else(|e| e.into_inner()).saving = Some(Saving {
            node,
            fragments: Vec::new(),
            ended: None,
        });
        self.serve_own("/plugin_saveState", vec![OscType::Int(node)]);
        let since = web_time::Instant::now();
        loop {
            let ended = {
                let mut told = told.lock().unwrap_or_else(|e| e.into_inner());
                if told.saving.as_ref().is_some_and(|s| s.ended.is_some()) {
                    told.saving.take()
                } else {
                    None
                }
            };
            if let Some(saving) = ended {
                saving.ended.expect("ended")?;
                return saving
                    .fragments
                    .into_iter()
                    .collect::<Option<Vec<_>>>()
                    .map(|parts| parts.concat())
                    .ok_or_else(|| "the plugin's state came with a fragment missing".into());
            }
            if since.elapsed() > STATE_WAIT {
                told.lock().unwrap_or_else(|e| e.into_inner()).saving = None;
                return Err("the plugin did not answer with its state".into());
            }
            if !self.serve() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }

    /// **Plugin node `node` put in `state`**, as its plugin loads it
    /// (`/plugin_loadState`): what a document keeps of it, given back to the
    /// node it is played by, with the `values` of its controls, which stand
    /// over what the state holds of them; one a bus drives stays the bus's.
    /// `node` may be a group the plugin is in. A
    /// refusal is told as an editor's is. Answers whether a plugin was there
    /// to take it.
    pub fn load_plugin_state(
        &mut self,
        node: i32,
        state: &[u8],
        values: &std::collections::BTreeMap<String, f64>,
    ) -> bool {
        use clausters_core::wire::osc::OscType;
        let Some(plugin) = self.plugin_within(node) else {
            return false;
        };
        self.serve_own(
            "/plugin_loadState",
            vec![OscType::Int(plugin), OscType::Blob(state.to_vec())],
        );
        let translator = self.server.translator();
        let def = translator.node_defs.get(&plugin);
        let driven = |control: &str| {
            def.and_then(|def| def.control_index(control))
                .and_then(|index| translator.mirror.control_bus(plugin, index))
                .is_some()
        };
        let mut set = vec![OscType::Int(node)];
        for (control, value) in values {
            if !driven(control) {
                set.push(OscType::String(control.clone()));
                set.push(OscType::Float(*value as f32));
            }
        }
        if set.len() > 1 {
            self.serve_own("/node_set", set);
        }
        true
    }

    /// **What the application's own tag was told of plugins** since the last
    /// call: what their editors moved, why one did not open, and the ones
    /// that failed as they played, whose windows cannot otherwise tell their
    /// silence from the music's. It listens from the first plugin there is.
    pub fn take_plugin_news(&mut self) -> clausters_apps::editing::held::PluginNews {
        use clausters_apps::editing::held::{PluginEdit, PluginNews};
        if self.told.is_none() {
            if !self.server.translator().holds_plugins() {
                return PluginNews::default();
            }
            self.listen();
        }
        let Some(told) = &self.told else {
            return PluginNews::default();
        };
        let (edits, refusals, faults) = {
            let mut told = told.lock().unwrap_or_else(|e| e.into_inner());
            (
                std::mem::take(&mut told.edits),
                std::mem::take(&mut told.refusals),
                std::mem::take(&mut told.faults),
            )
        };
        let mirror = &self.server.translator().mirror;
        let within = |node: i32| {
            let mut within = vec![node];
            while let Some(parent) = within.last().and_then(|n| mirror.parent(*n)) {
                within.push(parent);
            }
            within
        };
        PluginNews {
            edits: (edits.into_iter())
                .map(|(node, param, action, value)| PluginEdit {
                    within: within(node),
                    param,
                    action,
                    value,
                })
                .collect(),
            refusals,
            faults: (faults.into_iter())
                .map(|(node, why)| (within(node), why))
                .collect(),
        }
    }

    /// **The plugin node `node` is or holds**: itself, or the first plugin
    /// among what the group holds, depth first.
    fn plugin_within(&self, node: i32) -> Option<i32> {
        let translator = self.server.translator();
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            if translator.plugin_node(at) {
                return Some(at);
            }
            if let Some(children) = translator.mirror.children(at) {
                stack.extend(children.iter().rev());
            }
        }
        None
    }

    /// One command of the application's own, by address, served at once.
    pub fn serve_own(&mut self, addr: &str, args: Vec<clausters_core::wire::osc::OscType>) {
        use clausters_core::wire::osc::{OscMessage, OscPacket, encode};
        let message = OscMessage {
            addr: addr.into(),
            args,
        };
        if let Ok(bytes) = encode(&OscPacket::Message(message)) {
            self.serve_local(&bytes, OWN_TAG);
        }
    }

    /// **One turn of the server's loop for its clients**: what arrived on the
    /// ring served, and what the engine handed back collected for the
    /// application's next [`Self::pump`]. Answers whether anything arrived.
    /// A `/server_quit` a client sends does not end an engine an application
    /// holds: it is answered with a `/fail` saying so.
    pub fn serve(&mut self) -> bool {
        self.follow_wall();
        let before = self.server.ring_packets();
        let _never = self.server.step();
        self.server.ring_packets() != before
    }

    /// **How long its server may go without a turn** while nothing is asked of
    /// it ([`OscServer::tick`]): what whoever serves its clients rests for.
    pub fn tick(&self) -> std::time::Duration {
        self.server.tick()
    }

    /// The engine's rate.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// How many hardware outputs it has.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// **The shape of the engine's id spaces**: its node table, its buses,
    /// its buffers and its transports, as an allocator over it reads them.
    pub fn shape(&self) -> ServerShape {
        let handle = self.server.handle();
        ServerShape {
            max_nodes: handle.limits.max_nodes,
            audio_buses: handle.audio_buses,
            outputs: handle.channels,
            inputs: handle.input_channels,
            control_buses: handle.control_buses().len(),
            buffers: handle.limits.max_buffers,
            transports: handle.limits.transports,
            event_buses: handle.limits.event_buses,
        }
    }

    /// **Whether node `id` is in the engine's tree**: one an application
    /// made and anything freed since, by itself or by a client of the engine.
    pub fn has_node(&self, id: i32) -> bool {
        self.server.has_node(id)
    }

    /// **Whether node `id` stands where a client freed nodes** since the
    /// application last looked: gone, or a group at the top of the tree that
    /// a client's free reached under it.
    pub fn freed(&self, id: i32) -> bool {
        !self.server.has_node(id) || self.freed.contains(&id)
    }

    /// **The application has looked**: every playback that lost what it
    /// made has made it again, and what a client freed before now is not
    /// news any more.
    pub fn settle_freed(&mut self) {
        self.freed.clear();
    }

    /// How many times the engine's node tree has changed: equal to an
    /// earlier reading, no node has come or gone since.
    pub fn tree_revision(&self) -> u64 {
        self.server.tree_revision()
    }

    /// **A stamp of the defs the engine holds**: equal to an earlier one, no
    /// def has come, gone or been sent again since.
    pub fn def_stamp(&self) -> u64 {
        self.server.def_stamp()
    }

    /// The engine's handle, for what reads it directly: the transports'
    /// positions, the meters.
    pub fn handle(&self) -> &EngineHandle {
        self.server.handle()
    }

    /// **What the engine publishes**, for a window that draws its meters and
    /// playheads from another thread.
    pub fn reading(&self) -> clausters::server::engine::EngineReading {
        self.server.handle().reading()
    }

    /// The translator, for a command the typed doors build that no op names.
    pub fn translator(&mut self) -> &mut CmdTranslator {
        self.server.translator_mut()
    }

    /// **Pushes `cmds` to the engine**, after the latency plan they move.
    /// Answers whether the FIFO took them; a full one drops them, said in the
    /// log, as a full command ring is on a server.
    ///
    /// Commands after a transport's cue wait for the cue to be over
    /// ([`Self::pump`] sends them), and so does everything pushed meanwhile,
    /// a lane's change included, so the engine takes them in the order they
    /// were pushed.
    pub fn push(&mut self, cmds: Vec<Cmd>) -> bool {
        if cmds.is_empty() {
            return true;
        }
        if let Some(gathered) = self.gathered.as_mut() {
            gathered.extend(cmds);
            return true;
        }
        if let Some((_, waiting)) = self.held.back_mut() {
            waiting.extend(cmds.into_iter().map(Waiting::Cmd));
            return true;
        }
        self.send(cmds)
    }

    /// **What is pushed from here on goes as one batch** once
    /// [`Self::send_gathered`] says so: a change that several owners state a
    /// part of -- a take read at another speed is its buffers, its readers'
    /// span and the transport's count -- lands on one sample.
    pub fn gather(&mut self) {
        self.gathered.get_or_insert_default();
    }

    /// Sends what was gathered ([`Self::gather`]), and gathers no more.
    pub fn send_gathered(&mut self) {
        if let Some(cmds) = self.gathered.take() {
            self.push(cmds);
        }
    }

    /// **Where a take of `frames` frames is to be read from to go on in
    /// `transport`'s pass**: where it is now, through the loop it plays. None
    /// while it stands, when nothing would be missed.
    pub(crate) fn read_ahead(
        &self,
        transport: usize,
        frames: u64,
    ) -> Option<clausters::dsp::fed::ReadAhead> {
        if !self.rolling(transport) {
            return None;
        }
        let looping = self.standings.get(&transport).and_then(|told| told.looping);
        let frame = self.transport_position(transport);
        (frame < frames).then(|| clausters::dsp::fed::ReadAhead {
            frame,
            wrap: clausters::dsp::ListWrap::of(looping, 0.0, frames),
        })
    }

    /// **What is pushed from here on waits for `feed` to be read as far as it
    /// will be played from** ([`take::TakeFeed::ahead`]), so what plays is
    /// replaced with nothing missing and all of it on one sample: milliseconds,
    /// while what there was goes on sounding.
    pub(crate) fn wait_for_take(&mut self, feed: &take::TakeFeed) {
        let clock = self.server.handle().current_samples();
        self.takes.push((Arc::downgrade(feed.pace()), clock));
        if !matches!(self.held.back(), Some((Hold::Takes, _))) {
            self.held.push_back((Hold::Takes, Vec::new()));
        }
    }

    /// Whether every take waited for holds what has gone by since it was asked
    /// and the lead its reader wants past that.
    fn takes_read(&self) -> bool {
        let clock = self.server.handle().current_samples();
        self.takes.iter().all(|(pace, asked)| {
            let needed = clock.saturating_sub(*asked) + 2 * clausters::dsp::CUE_LEAD as u64;
            pace.upgrade().is_none_or(|pace| pace.holds(needed))
        })
    }

    /// **`change` behind what waits for a cue**, if anything does: answers
    /// it back when nothing waits, to be carried out now.
    fn wait_behind(&mut self, change: Waiting) -> Option<Waiting> {
        match self.held.back_mut() {
            Some((_, waiting)) => {
                waiting.push(change);
                None
            }
            None => Some(change),
        }
    }

    /// **What waited for a cue**, carried out in the order it was asked:
    /// the commands in batches between the lanes' changes, each through
    /// [`Self::push`], so a second cue among them holds what follows it.
    fn release(&mut self, waited: Vec<Waiting>) {
        let mut batch = Vec::new();
        for change in waited {
            match change {
                Waiting::Cmd(cmd) => batch.push(cmd),
                lane => {
                    self.push(std::mem::take(&mut batch));
                    self.lane(lane);
                }
            }
        }
        self.push(batch);
    }

    /// **`hold` is over**: what waited first for it goes.
    fn held_over(&mut self, hold: Hold) {
        if self.held.front().is_some_and(|(h, _)| *h == hold)
            && let Some((_, waited)) = self.held.pop_front()
        {
            let later = std::mem::take(&mut self.held);
            self.release(waited);
            self.held.extend(later);
        }
    }

    /// A lane's change, behind what waits for a cue or now.
    fn lane(&mut self, change: Waiting) {
        match self.wait_behind(change) {
            Some(Waiting::LaneNew {
                lane,
                transport,
                target,
            }) => {
                if let Some(cmd) =
                    self.lanes
                        .make(lane, transport, target, self.server.translator_mut())
                {
                    let _ = self.server.handle_mut().send(cmd);
                }
            }
            Some(Waiting::LaneSet { lane, data, amends }) => {
                let (json, translator) = (data.as_bytes(), self.server.translator_mut());
                let set = if amends {
                    self.lanes.amend(lane, json, translator)
                } else {
                    self.lanes.set(lane, json, translator)
                };
                match set {
                    Ok(cleared) => {
                        if let Some(cmd) = cleared {
                            let _ = self.server.handle_mut().send(cmd);
                        }
                        self.refresh_lane(lane);
                        self.feed_lane(lane);
                    }
                    Err(why) => tracing::warn!("app engine: lane {lane}: {why}"),
                }
            }
            Some(Waiting::LaneFree { lane }) => {
                if let Some(cmd) = self.lanes.free(lane, self.server.translator_mut()) {
                    let _ = self.server.handle_mut().send(cmd);
                }
            }
            Some(Waiting::Cmd(_)) | None => {}
        }
    }

    /// Sends `cmds` up to and including the first cue, and holds the rest
    /// under the transport it cues. A play whose notes wait for a def holds
    /// all of it ([`Self::ready_defs`]).
    fn send(&mut self, mut cmds: Vec<Cmd>) -> bool {
        let plays = cmds.iter().find_map(|cmd| match cmd {
            Cmd::TransportRun {
                transport,
                rolling: true,
            } => Some(*transport),
            _ => None,
        });
        if let Some(transport) = plays
            && !self.ready_defs(transport)
        {
            let waiting = cmds.into_iter().map(Waiting::Cmd).collect();
            self.held.push_back((Hold::Defs(transport), waiting));
            return true;
        }
        let cue = cmds
            .iter()
            .position(|cmd| matches!(cmd, Cmd::TransportCue { .. }));
        let mut cued = false;
        if let Some(at) = cue {
            // what follows waits, pushed with the cue or after it
            let rest = cmds.split_off(at + 1);
            if let Some(Cmd::TransportCue { transport }) = cmds.last() {
                let rest = rest.into_iter().map(Waiting::Cmd).collect();
                self.held.push_back((Hold::Cue(*transport), rest));
                cued = true;
            }
        }
        let mut jumped = Vec::new();
        let mut located = Vec::new();
        for cmd in &cmds {
            match cmd {
                Cmd::TransportRun { transport, rolling } => {
                    self.rolling.insert(*transport, *rolling);
                }
                Cmd::TransportLoop { transport, span } => {
                    let standing = self.standings.entry(*transport).or_default();
                    standing.looping = span.as_ref().map(|s| (s.start, s.end));
                    standing.chain = None;
                    jumped.push(*transport);
                }
                Cmd::TransportChain { transport, chain } => {
                    let standing = self.standings.entry(*transport).or_default();
                    standing.looping = None;
                    standing.chain = (!chain.is_empty()).then(|| chain.clone());
                    jumped.push(*transport);
                }
                Cmd::TransportEnd { transport, mark } => {
                    self.standings.entry(*transport).or_default().end = mark.map(|m| m.end);
                    jumped.push(*transport);
                }
                Cmd::TransportLocate {
                    transport,
                    position,
                } => located.push((*transport, *position)),
                _ => {}
            }
        }
        // **The lanes first, built for where it lands**: the position the
        // engine publishes is the old one until the locate lands, and an entry
        // waits for the position to reach it. Fed after, from the old position,
        // the next turn fed from past the place and its note never sounded.
        for &(transport, position) in &located {
            let from = self.reading().transport_reading(transport);
            let locate = Locate::new(position, from.unwrap_or_default());
            self.locates.insert(transport, locate);
            for lane in self.lanes.on(transport) {
                if let Some(cmd) = self.lanes.clear(lane, false, self.server.translator_mut()) {
                    let _ = self.server.handle_mut().send(cmd);
                }
                self.feed_lane_from(lane, transport, position);
            }
        }
        jumped.retain(|transport| !located.iter().any(|(t, _)| t == transport));
        self.server
            .translator_mut()
            .prepare_compensation(&mut cmds, 0);
        if cmds.is_empty() {
            return true;
        }
        // the server reports the transports these move, as a client's would
        self.server.observe_sent(&cmds);
        let sent = match self.server.handle_mut().send_batch(cmds) {
            Ok(()) => true,
            Err(_) => {
                tracing::warn!("app engine: the command FIFO is full; a batch was dropped");
                // **A cue dropped is never over**: what waited for it would
                // wait for good, and everything pushed after it with it,
                // whichever transport it is for. It goes with its batch.
                if cued {
                    self.held.pop_back();
                }
                false
            }
        };
        // **A transport that jumped feeds its lanes again** from where it now
        // stands; the engine releases what sounded on the jump itself.
        jumped.sort_unstable();
        jumped.dedup();
        for transport in jumped {
            self.lanes_jumped(transport);
        }
        sent
    }

    /// **Lane `lane` on transport `transport`**, its notes made at the tail
    /// of group `target` (`/lane_new`). Like a command, it waits behind a
    /// cue that is not over ([`Self::push`]).
    pub fn lane_new(&mut self, lane: i32, transport: usize, target: i32) {
        self.lane(Waiting::LaneNew {
            lane,
            transport,
            target,
        });
    }

    /// **Lane `lane`'s data**, replaced whole (`/lane_set`), and the lane
    /// fed from where its transport stands -- behind a cue that is not over.
    pub fn lane_set(&mut self, lane: i32, data: &str) {
        self.lane(Waiting::LaneSet {
            lane,
            data: data.to_string(),
            amends: false,
        });
    }

    /// **What changed of lane `lane`'s notes** (`/lane_amend`), as
    /// [`Self::lane_set`] otherwise.
    pub fn lane_amend(&mut self, lane: i32, data: &str) {
        self.lane(Waiting::LaneSet {
            lane,
            data: data.to_string(),
            amends: true,
        });
    }

    /// Lane `lane` freed (`/lane_free`): its notes released -- behind a cue
    /// that is not over.
    pub fn lane_free(&mut self, lane: i32) {
        self.lane(Waiting::LaneFree { lane });
    }

    /// Every lane on transport `transport` cleared and fed again.
    fn lanes_jumped(&mut self, transport: usize) {
        for lane in self.lanes.on(transport) {
            if let Some(cmd) = self.lanes.clear(lane, false, self.server.translator_mut()) {
                let _ = self.server.handle_mut().send(cmd);
            }
            self.feed_lane(lane);
        }
    }

    /// Where `transport`, read as `now`, was sent and has not gone yet.
    fn going(&self, transport: usize, now: &TransportReading) -> Option<u64> {
        self.locates.get(&transport)?.pending(now)
    }

    /// Lane `lane` topped up ahead of where its transport stands.
    fn feed_lane(&mut self, lane: i32) {
        let Some(transport) = self
            .lanes
            .all()
            .into_iter()
            .find(|(id, _)| *id == lane)
            .map(|(_, k)| k)
        else {
            return;
        };
        let now = (self.reading().transport_reading(transport)).unwrap_or_default();
        let position = self.going(transport, &now).unwrap_or(now.position);
        self.feed_lane_from(lane, transport, position);
    }

    /// Lane `lane`, on transport `transport`, topped up ahead of `position`.
    /// One whose def is being compiled is fed once it is there.
    fn feed_lane_from(&mut self, lane: i32, transport: usize, position: u64) {
        if self.lane_waits(lane) {
            return;
        }
        let told = self.standings.get(&transport).cloned().unwrap_or_default();
        let (step, rolls) = (
            self.reading().transport_step(transport),
            self.rolling(transport),
        );
        let standing = clausters::osc::server::lanes::Standing {
            position,
            window: (clausters::osc::server::lanes::LOOKAHEAD_SECS * f64::from(self.sample_rate))
                as u64,
            looping: told.looping,
            chain: (told.chain.as_ref()).map(|c| (c, c.step_of(step, position, rolls))),
            end: told.end,
        };
        let (handle, translator) = self.server.parts_mut();
        self.lanes.feed(lane, standing, translator, &mut |cmd| {
            handle.send(cmd).is_ok()
        });
    }

    /// **How many inputs the engine has**, asking for them where a person has
    /// to allow it ([`EngineDevice::open_input`]), or why it has none. An
    /// engine somebody else drives has the inputs it
    /// was made with.
    pub fn open_input(&mut self) -> Result<usize, String> {
        match self.device.as_mut() {
            Some(device) => device.open_input(),
            None if self.inputs == 0 => Err("the engine has no input to record".into()),
            None => Ok(self.inputs),
        }
    }

    /// How many inputs are open.
    pub fn inputs(&self) -> usize {
        let device = self.device.as_ref();
        device.map_or(self.inputs, |device| device.inputs())
    }

    /// **The inputs an engine driven by hand is fed**, for whoever drives it.
    pub fn set_inputs(&mut self, inputs: usize) {
        self.inputs = inputs;
    }

    /// **How late what is played along with it is read**, in samples: what
    /// the effects that play make all that is heard late by, from a sample's
    /// block to its being heard, and from a sound at the input to the block
    /// that reads it, as the two callbacks state them.
    pub fn round_trip(&self) -> u64 {
        self.device_trip() + self.late()
    }

    /// The part of [`Self::round_trip`] that is the effects'.
    pub fn late(&self) -> u64 {
        self.server.translator().late(self.channels) as u64
    }

    /// **One message of a MIDI input its application holds**, which came at
    /// `from` at the Unix instant `came`: kept by what is being recorded, played as a
    /// client's bindings say, and written on [`Self::midi_bus`].
    pub fn midi_in(&mut self, bytes: &[u8], came: f64, from: Option<&str>) {
        let sample = self.server.sample_of(came, unix_now());
        self.server.midi_in(bytes, sample, 0, from);
    }

    /// **The event bus what comes in at the MIDI input `only` names is
    /// written on**, or at every one for none, for whatever reads it to play:
    /// taken from `ids` the first time it is asked for. `None` where there is
    /// none left.
    pub fn midi_bus(&mut self, ids: &mut IdSpaces, only: Option<&str>) -> Option<i32> {
        let held = (self.midi_buses.iter()).find(|(held, _)| held.as_deref() == only);
        if let Some((_, bus)) = held {
            return Some(*bus);
        }
        let bus = ids.alloc(Space::EventBuses, 1).ok()?;
        let only = only.map(str::to_string);
        self.server
            .hear_midi(only.clone(), u32::try_from(bus).ok()?);
        self.midi_buses.push((only, bus as i32));
        Some(bus as i32)
    }

    /// **Records the MIDI that comes in** at the input `only` names, or at
    /// every one, while transport `transport` rolls, from the first time it is
    /// at position `at`, and answers the recording's number.
    ///
    /// # Errors
    /// What the server refuses.
    pub fn record_midi(
        &mut self,
        transport: usize,
        at: u64,
        only: Option<String>,
    ) -> Result<i64, String> {
        self.midi_recorded += 1;
        // past the ids a client gives
        let id = i64::from(i32::MAX) + self.midi_recorded;
        (self.server).record_midi(id, transport, Some(at), true, only)?;
        Ok(id)
    }

    /// **Recording `id` ended, as a Standard MIDI File**, each message as
    /// much earlier than it came as what plays is heard late, its beats
    /// counted by `tempo` from the file's start, `lead` samples before the
    /// recording's.
    ///
    /// # Errors
    /// No such recording.
    pub fn recorded_midi(
        &mut self,
        id: i64,
        tempo: &TempoMap,
        lead: u64,
    ) -> Result<Vec<u8>, String> {
        let late = self.midi_late();
        (self.server).recorded_midi(id, Some(tempo.clone()), late, lead)
    }

    /// **What recording `id` took since its `n`th message**, at the places
    /// [`Self::recorded_midi`] writes them, from the recording's start.
    pub fn midi_since(&self, id: i64, n: usize) -> Option<clausters::midi::recording::Came> {
        self.server.midi_since(id, n, self.midi_late())
    }

    /// **What its MIDI outputs sent since this was last asked**: each message
    /// for the port it names, at the Unix second what plays beside it is
    /// heard.
    pub fn midi_sent(&mut self) -> Vec<MidiSent> {
        let sent = match &mut self.server.translator_mut().midi_outs {
            Some(outs) => outs.take(),
            None => Vec::new(),
        };
        if sent.is_empty() {
            return Vec::new();
        }
        let handle = self.server.handle();
        let heard = handle.latency().heard().get();
        let epoch = heard.or_else(|| handle.device_epoch().get());
        let rate = f64::from(self.sample_rate);
        (sent.into_iter())
            .map(|sent| MidiSent {
                port: sent.port,
                at: epoch.map_or(0.0, |epoch| epoch + sent.sample as f64 / rate),
                bytes: sent.bytes,
            })
            .collect()
    }

    /// How late the device makes what is heard, which what is played along with
    /// it is taken back by. What the effects add is counted as each message
    /// comes ([`OscServer::record_midi`]).
    fn midi_late(&self) -> u64 {
        let handle = self.server.handle();
        let heard = handle.latency().output(handle.device_epoch().get());
        (heard.unwrap_or(0.0) * f64::from(self.sample_rate)).round() as u64
    }

    /// Recording `id` thrown away, if it is there.
    pub fn drop_midi(&mut self, id: i64) {
        let _ = self.server.drop_midi(id);
    }

    /// The part of [`Self::round_trip`] that is the device's.
    fn device_trip(&self) -> u64 {
        let handle = self.server.handle();
        let rate = f64::from(self.sample_rate);
        if let Some(secs) = self.device.as_ref().and_then(|d| d.round_trip()) {
            return (secs.max(0.0) * rate).round() as u64;
        }
        let device = handle.device_epoch().get();
        let latency = handle.latency();
        let secs =
            latency.output(device).unwrap_or(0.0) + latency.input(device, rate).unwrap_or(0.0);
        (secs * rate).round() as u64
    }

    /// **Where `transport` is**, in its samples, at the speed the application
    /// last told it to count at: a reading the engine published before the
    /// recount landed is said on the new count, or a place read just after a
    /// change of speed was another one. **A locate sent counts as made**, as it
    /// does in what a server answers, or a transport told to go back would be
    /// read where it was leaving, a stop's fade long.
    pub fn transport_position(&self, transport: usize) -> u64 {
        let Some(reading) = self.reading().transport_reading(transport) else {
            return 0;
        };
        if let Some(to) = self.going(transport, &reading) {
            return to;
        }
        match self.speeds.get(&transport) {
            Some(told) if *told != reading.speed => {
                (reading.position as f64 * reading.speed / told).round() as u64
            }
            _ => reading.position,
        }
    }

    /// **Whether transport `transport` rolls**, as the application last told
    /// it -- a play waiting on its cue included -- unless it stopped on its
    /// end mark since.
    pub fn rolling(&self, transport: usize) -> bool {
        let waiting = self.held.iter().rev().find_map(|(_, waited)| {
            waited.iter().rev().find_map(|change| match change {
                Waiting::Cmd(Cmd::TransportRun {
                    transport: t,
                    rolling,
                }) if *t == transport => Some(*rolling),
                _ => None,
            })
        });
        waiting.unwrap_or_else(|| self.rolling.get(&transport).copied().unwrap_or(false))
    }

    /// **Whether anything it runs may report back unasked**: a transport
    /// that rolls, whose end comes back as garbage, or a play waiting on its
    /// cue.
    pub fn busy(&self) -> bool {
        !self.held.is_empty() || self.rolling.values().any(|&r| r)
    }

    /// **Puts a take's fed streams in the pool**, one mono buffer per
    /// channel, `frames` long, at the buffers `buffers` names (allocated by
    /// [`Self::alloc_take`]), so channel `c`'s reader plays `buffers[c]`. Put
    /// again after an edit that changes the take's length: the readers keep
    /// their rings and refill from where they are.
    pub fn install_take(&mut self, feed: &take::TakeFeed, frames: u64, buffers: &[i32]) -> bool {
        self.readers.retain(|r| r.strong_count() > 0);
        if !self
            .readers
            .iter()
            .any(|r| std::ptr::eq(r.as_ptr(), Arc::as_ptr(feed.pace())))
        {
            self.readers.push(Arc::downgrade(feed.pace()));
        }
        let rate = self.sample_rate as f64;
        let cmds = buffers
            .iter()
            .enumerate()
            .filter_map(|(c, &bufnum)| {
                let stream = feed.stream(c)?;
                Some(Cmd::SetBuffer {
                    index: bufnum as usize,
                    buffer: Some(Arc::new(Buffer::fed_by(
                        Arc::clone(stream),
                        1,
                        frames as usize,
                        rate,
                    ))),
                })
            })
            .collect();
        self.push(cmds)
    }

    /// **Waits until every take reader it plays has filled what it can**,
    /// for an engine driven by hand: a device's callback leaves the readers
    /// the time between its bursts, and a loop that processes block after
    /// block leaves them none, so whoever drives it gives them their turn
    /// here rather than by sleeping. Blocks; never called in a page. A
    /// reader that has ended is not waited for.
    ///
    /// # Panics
    ///
    /// If a reader runs for a minute without ending a turn with nothing to
    /// do: it is stuck, and the loop would wait for it forever.
    pub fn fill_readers(&mut self) {
        self.readers.retain(|r| r.strong_count() > 0);
        for pace in self.readers.iter().filter_map(std::sync::Weak::upgrade) {
            pace.wait_filled();
        }
    }

    /// **The buffers a take of `channels` channels is played from**, one per
    /// channel, allocated from `ids`.
    pub fn alloc_take(channels: usize, ids: &mut IdSpaces) -> Result<Vec<i32>, IdError> {
        (0..channels.max(1))
            .map(|_| ids.alloc(Space::Buffers, 1).map(|b| b as i32))
            .collect()
    }

    /// **Takes back what the engine handed over**: one turn of the server's
    /// loop (freed nodes, buffers and bundles dropped off the audio thread,
    /// ended nodes forgotten, what a client sent served), then what the
    /// engine handed back for the application (a cue over, a transport
    /// stopped on its end mark, its lanes' spent entries), and its lanes
    /// topped up. Called on the application's turn.
    pub fn pump(&mut self) {
        self.follow_wall();
        #[cfg(all(feature = "faust", target_arch = "wasm32"))]
        self.take_compiled();
        #[cfg(all(feature = "synth", target_arch = "wasm32"))]
        self.streams.enter();
        self.server.step();
        // after the step, which dropped the nodes that were freed: their files
        // are closed on the same turn
        #[cfg(all(feature = "synth", target_arch = "wasm32"))]
        self.streams.turn();
        for handed in self.server.take_handed() {
            match handed {
                Handed::Ended(transport) => {
                    self.rolling.insert(transport, false);
                    self.lanes_jumped(transport);
                }
                // a client rolled or stopped it: a panic, a script
                Handed::Run(transport, rolling) => {
                    self.rolling.insert(transport, rolling);
                }
                Handed::Freed(tops) => self.freed.extend(tops),
                Handed::Device { open, what } => self.device_said.push((open, what)),
                Handed::LaneSpent { tag, start, fired } => {
                    self.lanes
                        .spent(tag, &start, fired, self.server.translator_mut());
                }
                // the cue is over: what waited for it goes
                Handed::Cued(transport) => {
                    self.held_over(Hold::Cue(transport));
                }
            }
        }
        // the defs a play waited for are there
        if let Some(&(hold @ Hold::Defs(transport), _)) = self.held.front()
            && !self.transport_waits(transport)
        {
            self.held_over(hold);
        }
        // the takes read ahead hold what they are to play
        if matches!(self.held.front(), Some((Hold::Takes, _))) && self.takes_read() {
            self.takes.clear();
            self.held_over(Hold::Takes);
        }
        let reading = self.reading();
        self.locates.retain(|transport, locate| {
            let now = reading.transport_reading(*transport);
            now.is_some_and(|now| locate.pending(&now).is_some())
        });
        // **The lanes topped up**, each ahead of its transport
        for (lane, _) in self.lanes.all() {
            self.feed_lane(lane);
        }
        // last, so what this turn queued is asked for on it
        #[cfg(all(feature = "faust", target_arch = "wasm32"))]
        self.ask_to_compile();
    }
}

/// **The page's Faust compiler, as the engine reaches it.** Natively the server
/// compiles on a thread of its own. A page's compiler is a worker that answers
/// later, so the engine hands it what its server queued and takes back what it
/// answered on the application's turn ([`AppEngine::pump`]).
#[cfg(all(feature = "faust", target_arch = "wasm32"))]
pub trait PageCompiler: Send {
    /// Asks for `job`, answered by its ticket.
    fn ask(&mut self, job: CompileJob);
    /// What was answered since it was last asked.
    fn answered(&mut self) -> Vec<Compiled>;
}

/// **One compile answered**: the module and the compiler's description of it, or
/// the compiler's own words for why not.
#[cfg(all(feature = "faust", target_arch = "wasm32"))]
pub struct Compiled {
    pub ticket: u64,
    pub outcome: Result<(Vec<u8>, String), String>,
}

#[cfg(all(feature = "faust", target_arch = "wasm32"))]
impl AppEngine {
    /// **Who compiles a Faust def for this engine**, from now on.
    pub fn compile_with(&mut self, compiler: Box<dyn PageCompiler>) {
        self.compiler = Some(compiler);
    }

    /// What was compiled, each def linked into this thread's instance: the
    /// server's next turn answers whoever sent it.
    fn take_compiled(&mut self) {
        let Some(compiler) = self.compiler.as_mut() else {
            return;
        };
        for Compiled { ticket, outcome } in compiler.answered() {
            let def =
                outcome.and_then(|(module, json)| clausters::faust::shared::link(&module, &json));
            self.server.finish_faust(ticket, def);
        }
    }

    /// What the server queued, handed to the compiler.
    fn ask_to_compile(&mut self) {
        let Some(compiler) = self.compiler.as_mut() else {
            return;
        };
        for job in self.server.take_faust_jobs() {
            compiler.ask(job);
        }
    }
}

/// How soon the ring is looked at again after a turn that served a packet.
#[cfg(not(target_arch = "wasm32"))]
const RING_BUSY: std::time::Duration = std::time::Duration::from_millis(1);
/// The longest it rests while nobody writes: a script's first command after a
/// silence waits at most this long, and a host at rest wakes for its ring
/// about thirty times a second.
#[cfg(not(target_arch = "wasm32"))]
const RING_REST: std::time::Duration = std::time::Duration::from_millis(32);

/// **The thread that serves `engine`'s ring** ([`AppEngine::serve`]): a
/// client of the engine is served while the application does nothing. The
/// segment has no signal a writer can wake a reader with, so it looks: at
/// once again after a turn that served a packet, and at a rest that doubles
/// up to `RING_REST`, or to what a client subscribed to needs, while nothing
/// arrives. It ends when the engine goes.
#[cfg(not(target_arch = "wasm32"))]
pub fn serve_ring(
    engine: &Arc<Mutex<AppEngine>>,
) -> std::io::Result<clausters_core::platform::threads::Spawned> {
    let weak = Arc::downgrade(engine);
    clausters_core::platform::threads::spawn("app-engine-ring", move || {
        let mut rest = RING_BUSY;
        loop {
            let Some(engine) = weak.upgrade() else {
                return;
            };
            let (served, tick) = engine
                .lock()
                .map(|mut engine| (engine.serve(), engine.tick()))
                .unwrap_or((false, RING_REST));
            drop(engine);
            rest = if served {
                RING_BUSY
            } else {
                (rest * 2).min(RING_REST).min(tick)
            };
            std::thread::sleep(rest);
        }
    })
}

/// **A playback's medium over an engine the application holds**: each op
/// becomes the engine's commands at once, so nothing is left to walk.
///
/// The table of what this playback's handles became is its own, as an
/// endpoint's [`clausters_editing::apply::Applier`] is, over the one engine
/// every playback of the application shares.
#[derive(Debug, Clone)]
pub struct EngineMedium {
    engine: Arc<Mutex<AppEngine>>,
    handles: Handles,
}

impl EngineMedium {
    /// A medium over `engine` that has made nothing yet.
    pub fn new(engine: Arc<Mutex<AppEngine>>) -> EngineMedium {
        EngineMedium {
            engine,
            handles: Handles::default(),
        }
    }

    /// The node a handle became.
    pub fn node(&self, handle: &str) -> Option<i32> {
        self.handles.node(handle)
    }

    /// Port `port` of what `handle` became, `node`, driven from control bus
    /// `bus`, or given back with a negative one: a graph's port, or the control
    /// of a node that is one synth.
    fn map(
        &self,
        t: &mut CmdTranslator,
        (handle, node): (&str, i32),
        port: &str,
        bus: i32,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        if self.handles.is_synth(handle) {
            return t.map_node(node, &[(Control::Name(port), bus)], false, cmds);
        }
        t.map_port(node, port, bus, false, cmds)
    }

    /// The ports as the controls a typed door writes ([`Handles::controls`]).
    fn ports(&self, ports: &Ports) -> Vec<(String, f32)> {
        self.handles.controls(ports)
    }

    /// One op, built into `cmds`. A command the translator refuses is a
    /// defect of the playback that asked for it, said in the log: on a server
    /// it would be a `/fail` nobody waits for.
    fn one(
        &mut self,
        op: Op,
        engine: &mut AppEngine,
        ids: &mut IdSpaces,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), IdError> {
        if let Op::Def { spec, .. } = &op
            && let Some(name) = spec.get("name").and_then(serde_json::Value::as_str)
        {
            engine.server.own_def(name);
        }
        let t = engine.server.translator_mut();
        let result: Result<(), String> = match op {
            Op::Def { family, spec } => match family.as_str() {
                #[cfg(feature = "synth")]
                "synth" => serde_json::from_value::<SynthDefSpec>(spec)
                    .map_err(|e| e.to_string())
                    .and_then(|spec| t.define_synth(spec))
                    .map(|_| ()),
                "graph" => serde_json::from_value::<GraphDefSpec>(spec)
                    .map_err(|e| e.to_string())
                    .and_then(|spec| t.define_graph(spec))
                    .map(|_| ()),
                other => Err(format!("no {other} def family in this engine")),
            },
            // The engine is in this process and a def is loaded as it is
            // sent: there is nothing to wait for.
            Op::Barrier => Ok(()),
            Op::Graph {
                handle,
                parent,
                graph,
                ports,
                name,
            } => match self.node(&parent) {
                None => Ok(()),
                Some(target) => {
                    let node = self.handles.new_node(handle.clone(), ids)?;
                    let ports = self.ports(&ports);
                    let called = self.handles.called(&handle, name.as_deref());
                    t.new_graph(&graph, node, AddAction::Tail, target, &ports, cmds)
                        .and_then(|node| t.mirror.set_name(node, &called.unwrap_or_default()))
                }
            },
            Op::Rename { from, to } => {
                self.handles.rename(&from, to);
                Ok(())
            }
            Op::Name { handle, name } => match self.node(&handle) {
                Some(node) => {
                    let called = self.handles.called(&handle, Some(&name));
                    t.mirror.set_name(node, &called.unwrap_or_default())
                }
                None => Ok(()),
            },
            Op::Order { handle, place } => {
                let (beside, at) = match &place {
                    Place::Before(node) => (node, clausters::node::Place::Before),
                    Place::After(node) => (node, clausters::node::Place::After),
                    Place::In(group) => (group, clausters::node::Place::Tail),
                };
                match (self.node(&handle), self.node(beside)) {
                    (Some(node), Some(beside)) => t.move_one(node, beside, at, cmds),
                    _ => Ok(()),
                }
            }
            Op::Follow { handle, transport } => {
                let (node, name) = self.handles.new_group(handle, None, ids)?;
                t.add_group(node, AddAction::Tail, ROOT_NODE_ID, Some(&name), cmds)
                    .map(|()| {
                        cmds.push(Cmd::TransportFollow {
                            transport: transport as usize,
                            id: node,
                        })
                    })
            }
            Op::Governed {
                handle,
                parent,
                transport,
            } => match self.node(&parent) {
                None => Ok(()),
                Some(target) => {
                    let place = Place::In(parent);
                    let (node, name) = self.handles.new_group(handle, Some(&place), ids)?;
                    t.add_group(node, AddAction::Tail, target, Some(&name), cmds)
                        .map(|()| {
                            cmds.push(Cmd::TransportGroup {
                                transport: transport as usize,
                                id: node,
                            })
                        })
                }
            },
            Op::Compensate { handle } => match self.node(&handle) {
                Some(node) => t.order_group(node, GroupOrder::Compensated, cmds),
                None => Ok(()),
            },
            Op::Parallel { handle } => match self.node(&handle) {
                Some(node) => t
                    .order_group(node, GroupOrder::Sorted, cmds)
                    .and_then(|()| t.parallel_group(node, true, cmds)),
                None => Ok(()),
            },
            Op::AudioBus { handle, channels } => {
                self.handles.new_bus(handle, channels, true, ids)?;
                Ok(())
            }
            Op::Bus { handle, channels } => {
                self.handles.new_bus(handle, channels, false, ids)?;
                Ok(())
            }
            Op::Run { handle, run } => match self.node(&handle) {
                Some(node) => t.run_node(node, run, cmds),
                None => Ok(()),
            },
            Op::Group { handle, place } => {
                let (at, action) = match &place {
                    Place::Before(node) => (node, AddAction::Before),
                    Place::After(node) => (node, AddAction::After),
                    Place::In(group) => (group, AddAction::Tail),
                };
                match self.node(at) {
                    None => Ok(()),
                    Some(target) => {
                        let (node, name) = self.handles.new_group(handle, Some(&place), ids)?;
                        t.add_group(node, action, target, Some(&name), cmds)
                    }
                }
            }
            Op::Slot {
                handle,
                target,
                slot,
                ports,
            } => match self.node(&target) {
                None => Ok(()),
                Some(instance) => {
                    let node = self.handles.new_node(handle, ids)?;
                    let ports = self.ports(&ports);
                    t.add_slot(instance, &slot, node, None, &ports, cmds)
                        .map(|_| ())
                }
            },
            Op::Insert {
                handle,
                target,
                slot,
                def,
                ports,
            } => match self.node(&target) {
                None => Ok(()),
                Some(instance) => {
                    let node = self.handles.new_node(handle, ids)?;
                    let ports = self.ports(&ports);
                    t.add_slot(instance, &slot, node, Some(&def), &ports, cmds)
                        .map(|_| ())
                }
            },
            // A slot moved into another graph instance, re-wired there: the
            // translator's own `/graph_moveSlot`, which resolves its buses
            // against the new instance.
            Op::Move { handle, target } => match (self.node(&handle), self.node(&target)) {
                (Some(slot), Some(target)) => t.translate(
                    &clausters::rosc::OscMessage {
                        addr: "/graph_moveSlot".into(),
                        args: vec![
                            clausters::rosc::OscType::Int(slot),
                            clausters::rosc::OscType::Int(target),
                        ],
                    },
                    cmds,
                ),
                _ => Ok(()),
            },
            Op::Synth {
                handle,
                def,
                target,
                ports,
            } => match self.node(&target) {
                None => Ok(()),
                Some(group) => {
                    let node = self.handles.new_synth(handle, ids)?;
                    let ports = self.ports(&ports);
                    let controls: Vec<(Control, f32)> = ports
                        .iter()
                        .map(|(name, value)| (Control::Name(name), *value))
                        .collect();
                    t.new_synth(&def, node, AddAction::Tail, group, &controls, cmds)
                        .map(|_| ())
                }
            },
            Op::Voices {
                handle,
                def,
                target,
                voices,
                ports,
            } => match self.node(&target) {
                None => Ok(()),
                Some(group) => {
                    use clausters_core::wire::osc::{OscMessage, OscType};
                    let node = self.handles.new_node(handle, ids)?;
                    let mut args = clausters_editing::apply::voices_args(def, node, group, voices);
                    for (name, value) in self.ports(&ports) {
                        args.extend([OscType::String(name), OscType::Float(value)]);
                    }
                    let addr = "/voices_new".into();
                    t.translate(&OscMessage { addr, args }, cmds)
                }
            },
            Op::Buffer { handle, samples } => {
                let bufnum = self.handles.new_buffer(handle, ids)?;
                let frames = samples.len().max(1);
                let mut data = samples;
                data.resize(frames, 0.0);
                let buffer = Buffer::new(data, 1, frames, engine.sample_rate as f64);
                cmds.push(Cmd::SetBuffer {
                    index: bufnum as usize,
                    buffer: Some(Arc::new(buffer)),
                });
                Ok(())
            }
            Op::Set { handle, ports } => match self.node(&handle) {
                None => Ok(()),
                Some(node) => {
                    let ports = self.ports(&ports);
                    let controls: Vec<(Control, f32)> = ports
                        .iter()
                        .map(|(name, value)| (Control::Name(name), *value))
                        .collect();
                    t.set_node(node, &controls, cmds)
                }
            },
            Op::Map { handle, port, bus } => match (self.node(&handle), self.handles.bus(&bus)) {
                (Some(node), Some((index, _))) => self.map(t, (&handle, node), &port, index, cmds),
                _ => Ok(()),
            },
            Op::Unmap { handle, port } => match self.node(&handle) {
                Some(node) => self.map(t, (&handle, node), &port, -1, cmds),
                None => Ok(()),
            },
            Op::Free { handle, forget } => {
                if let Some(node) = self.handles.free_node(&handle, &forget) {
                    t.free_node(node, cmds);
                }
                Ok(())
            }
            Op::FreeBus { handle } => {
                self.handles.free_bus(&handle, ids);
                Ok(())
            }
            Op::FreeBuffer { handle } => {
                if let Some(bufnum) = self.handles.free_buffer(&handle, ids) {
                    cmds.push(Cmd::SetBuffer {
                        index: bufnum as usize,
                        buffer: None,
                    });
                }
                Ok(())
            }
            Op::FreeDef { names } => {
                t.free_defs(&names);
                Ok(())
            }
            Op::TransportRun { transport, rolling } => {
                cmds.push(Cmd::TransportRun {
                    transport: transport as usize,
                    rolling,
                });
                Ok(())
            }
            Op::TransportLocate { transport, sample } => {
                cmds.push(Cmd::TransportLocate {
                    transport: transport as usize,
                    position: sample.max(0) as u64,
                });
                Ok(())
            }
            Op::TransportLoop { transport, span } => {
                cmds.push(Cmd::TransportLoop {
                    transport: transport as usize,
                    span: loop_of(span),
                });
                Ok(())
            }
            Op::TransportChain {
                transport,
                spans,
                repeats,
            } => {
                let frame = |at: i64| at.max(0) as u64;
                let spans: Vec<_> = spans.iter().map(|(a, b)| (frame(*a), frame(*b))).collect();
                cmds.push(Cmd::TransportChain {
                    transport: transport as usize,
                    // a span with nothing in it is none to play
                    chain: Chain::new(&spans, repeats).unwrap_or_default(),
                });
                Ok(())
            }
            Op::TransportEnd { transport, mark } => {
                cmds.push(Cmd::TransportEnd {
                    transport: transport as usize,
                    mark: end_of(mark),
                });
                Ok(())
            }
            Op::TransportFade { transport, samples } => {
                cmds.push(Cmd::TransportFade {
                    transport: transport as usize,
                    samples: samples.max(0) as u64,
                });
                Ok(())
            }
            Op::TransportCue { transport } => {
                cmds.push(Cmd::TransportCue {
                    transport: transport as usize,
                });
                Ok(())
            }
            Op::Live { handle, live } => {
                if let Some(node) = self.node(&handle) {
                    t.live_node(node, live);
                }
                Ok(())
            }
            Op::TransportOpen { transport, open } => {
                cmds.push(Cmd::TransportOpen {
                    transport: transport as usize,
                    open,
                });
                Ok(())
            }
            Op::TransportReset { transport } => {
                cmds.push(Cmd::TransportReset {
                    transport: transport as usize,
                });
                Ok(())
            }
            Op::TransportRecount {
                transport,
                speed,
                span,
                mark,
            } => {
                engine.speeds.insert(transport as usize, speed);
                cmds.push(Cmd::TransportRecount {
                    transport: transport as usize,
                    speed,
                    span: loop_of(span),
                    mark: end_of(mark),
                });
                Ok(())
            }
            Op::FillBus { handle, value } => {
                if let Some((first, channels)) = self.handles.bus(&handle) {
                    cmds.extend((0..channels).map(|offset| Cmd::SetControlBus {
                        index: first as usize + offset,
                        value,
                    }));
                }
                Ok(())
            }
            // An event lane: its data fed ahead of the transport on the
            // application's turn ([`AppEngine::pump`]).
            Op::Lane {
                transport,
                lane,
                target,
            } => {
                engine.push(std::mem::take(cmds));
                engine.lane_new(lane, transport as usize, target);
                Ok(())
            }
            Op::LaneSet { lane, data } => {
                engine.push(std::mem::take(cmds));
                engine.lane_set(lane, &data);
                Ok(())
            }
            Op::LaneAmend { lane, data } => {
                engine.push(std::mem::take(cmds));
                engine.lane_amend(lane, &data);
                Ok(())
            }
            Op::LaneFree { lane } => {
                engine.push(std::mem::take(cmds));
                engine.lane_free(lane);
                Ok(())
            }
        };
        if let Err(why) = result {
            tracing::warn!("app engine: {why}");
        }
        Ok(())
    }
}

/// The loop an op states, as the engine takes it: none that is empty.
fn loop_of(span: Option<(i64, i64)>) -> Option<std::ops::Range<u64>> {
    span.filter(|(start, end)| start < end)
        .map(|(start, end)| start.max(0) as u64..end.max(0) as u64)
}

/// The end mark an op states: a negative return is none.
fn end_of(mark: Option<(i64, i64)>) -> Option<EndMark> {
    mark.map(|(end, back)| EndMark {
        end: end.max(0) as u64,
        back: (back >= 0).then_some(back as u64),
    })
}

impl Medium for EngineMedium {
    fn apply(&mut self, ops: Vec<Op>, ids: &mut IdSpaces) -> Result<Vec<Step>, IdError> {
        let engine = Arc::clone(&self.engine);
        let mut engine = engine.lock().unwrap_or_else(|e| e.into_inner());
        let mut cmds = Vec::new();
        let mut outcome = Ok(());
        for op in ops {
            if !self.handles.admits(&op) {
                continue;
            }
            let handle = op.makes().cloned();
            if let Err(e) = self.one(op, &mut engine, ids, &mut cmds) {
                self.handles.fell_short(handle);
                outcome = outcome.and(Err(e));
            }
        }
        engine.push(cmds);
        outcome.map(|()| Vec::new())
    }

    fn bus(&self, handle: &str) -> Option<(i32, usize)> {
        self.handles.bus(handle)
    }

    fn node(&self, handle: &str) -> Option<i32> {
        self.handles.node(handle)
    }

    fn buffer(&self, handle: &str) -> Option<i32> {
        self.handles.buffer(handle)
    }

    fn node_count(&self) -> usize {
        self.handles.node_count()
    }

    fn midi_outputs(&self) -> bool {
        true
    }

    fn lost(&self) -> bool {
        let engine = self.engine.lock().unwrap_or_else(|e| e.into_inner());
        self.handles.lost(|node| !engine.freed(node))
    }

    fn forget_lost(&mut self) {
        let engine = self.engine.lock().unwrap_or_else(|e| e.into_inner());
        self.handles.forget_lost(|node| engine.has_node(node));
    }
}

/// **What the application's own tag is told, kept**: a plugin's editor's
/// edit, and a refusal of a plugin's editor; the rest is nobody's.
fn keep_told(bytes: &[u8], told: &Mutex<Told>) {
    use clausters_core::wire::osc::{OscPacket, OscType, decode_packet};
    let Ok(OscPacket::Message(message)) = decode_packet(bytes) else {
        return;
    };
    let mut told = told.lock().unwrap_or_else(|e| e.into_inner());
    let number = |arg: Option<&OscType>| match arg {
        Some(OscType::Int(n)) => Some(f64::from(*n)),
        Some(OscType::Float(n)) => Some(f64::from(*n)),
        Some(OscType::Double(n)) => Some(*n),
        Some(OscType::Long(n)) => Some(*n as f64),
        _ => None,
    };
    match message.addr.as_str() {
        "/plugin_edit" => {
            let args = &message.args;
            let (Some(node), Some(param), Some(OscType::String(action)), Some(value)) = (
                number(args.first()),
                number(args.get(1)),
                args.get(2),
                number(args.get(3)),
            ) else {
                return;
            };
            // a native id is its 32-bit pattern in the OSC int
            let param = i64::from(param as i32 as u32);
            told.edits.push((node as i32, param, action.clone(), value));
        }
        "/plugin_saveState.reply" => {
            let args = &message.args;
            let (Some(node), Some(at), Some(of), Some(OscType::Blob(bytes))) = (
                number(args.first()),
                number(args.get(1)),
                number(args.get(2)),
                args.get(3),
            ) else {
                return;
            };
            let Some(saving) = told.saving.as_mut().filter(|s| s.node == node as i32) else {
                return;
            };
            let (at, of) = (at as usize, of as usize);
            if saving.fragments.is_empty() {
                saving.fragments = vec![None; of];
            }
            let agrees = saving.fragments.len() == of;
            match saving.fragments.get_mut(at) {
                Some(slot @ None) if agrees => *slot = Some(bytes.clone()),
                _ => {
                    saving.ended =
                        Some(Err("the plugin's state came in pieces that disagree".into()));
                }
            }
        }
        "/done" => {
            let saved = matches!(message.args.first(), Some(OscType::String(s)) if s == "/plugin_saveState");
            if saved
                && let Some(saving) = told.saving.as_mut()
                && number(message.args.get(1)) == Some(f64::from(saving.node))
                && saving.ended.is_none()
            {
                saving.ended = Some(Ok(()));
            }
        }
        "/node_fault" => {
            if let (Some(node), Some(OscType::String(kind)), Some(OscType::String(why))) = (
                number(message.args.first()),
                message.args.get(1),
                message.args.get(3),
            ) && kind == "Plugin"
            {
                told.faults.push((node as i32, why.clone()));
            }
        }
        "/fail" => {
            let text = |i: usize| match message.args.get(i) {
                Some(OscType::String(s)) => s.clone(),
                _ => String::new(),
            };
            if text(0) == "/plugin_saveState" {
                if let Some(saving) = told.saving.as_mut() {
                    saving.ended = Some(Err(text(1)));
                }
            } else if text(0).starts_with("/plugin_") {
                told.refusals.push(text(1));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A client cannot stop the engine an application holds**: its
    /// `/server_quit` is answered with a `/fail` that says why, and the
    /// engine goes on answering.
    #[test]
    fn a_client_s_quit_fails_on_an_engine_an_application_holds() {
        use clausters_core::wire::osc::{OscMessage, OscPacket, OscType, decode_packet, encode};
        let (mut app, _engine) = AppEngine::detached(48_000.0, 2);
        let replies = Arc::new(Mutex::new(Vec::<OscMessage>::new()));
        let kept = Arc::clone(&replies);
        app.set_local_sink(
            7,
            Box::new(move |bytes| {
                if let Ok(OscPacket::Message(m)) = decode_packet(bytes) {
                    kept.lock().unwrap().push(m);
                }
            }),
        );
        let ask = |addr: &str| {
            encode(&OscPacket::Message(OscMessage {
                addr: addr.into(),
                args: vec![],
            }))
            .unwrap()
        };
        app.serve_local(&ask("/server_quit"), 7);
        app.serve_local(&ask("/server_status"), 7);
        let replies = replies.lock().unwrap();
        let fail = &replies[0];
        assert_eq!(fail.addr, "/fail");
        assert!(
            matches!(&fail.args[..], [OscType::String(cmd), OscType::String(why)]
                if cmd == "/server_quit" && why.contains("an application holds this engine")),
            "{fail:?}"
        );
        assert!(
            replies.iter().any(|m| m.addr == "/server_status.reply"),
            "the engine stopped answering: {replies:?}"
        );
    }

    /// **A lane's change waits behind a cue as a command does**: a lane
    /// made after a cue is not made before the cue is over, and is made in
    /// its turn once it is.
    #[test]
    fn a_lane_made_after_a_cue_waits_for_it() {
        let (mut app, mut engine) = AppEngine::detached(48_000.0, 2);
        app.push(vec![Cmd::TransportCue { transport: 1 }]);
        app.lane_new(5, 1, ROOT_NODE_ID);
        assert!(app.lanes.all().is_empty(), "made ahead of the cue");
        assert!(matches!(app.held.back(), Some((Hold::Cue(1), waited)) if waited.len() == 1));
        let mut out = vec![0.0f32; BLOCK_SIZE * 2];
        for _ in 0..64 {
            engine.process_block(&mut out);
            app.pump();
            if app.held.is_empty() {
                break;
            }
        }
        assert!(app.held.is_empty(), "the cue never ended");
        assert_eq!(app.lanes.all(), vec![(5, 1)]);
        // nothing waits now: a lane is made at once
        app.lane_free(5);
        assert!(app.lanes.all().is_empty());
    }

    /// **A cue the full command FIFO dropped holds nothing**: what was
    /// pushed with it is dropped with it, and what is pushed later is sent
    /// rather than waiting for the end of a cue the engine never had.
    #[test]
    fn a_cue_the_fifo_dropped_holds_nothing_after_it() {
        let (mut app, mut engine) = AppEngine::detached(48_000.0, 2);
        let locate = || Cmd::TransportLocate {
            transport: 1,
            position: 0,
        };
        let mut filled = false;
        for _ in 0..1_000_000 {
            if !app.push(vec![locate()]) {
                filled = true;
                break;
            }
        }
        assert!(filled, "the FIFO never filled");
        let play = vec![
            Cmd::TransportCue { transport: 1 },
            Cmd::TransportRun {
                transport: 1,
                rolling: true,
            },
        ];
        assert!(!app.push(play), "the FIFO took the cue");
        assert!(app.held.is_empty(), "a dropped cue holds what follows");
        let mut out = vec![0.0f32; BLOCK_SIZE * 2];
        engine.process_block(&mut out);
        app.pump();
        assert!(
            app.push(vec![locate()]),
            "a locate after it was held or dropped"
        );
    }

    /// A client's message, served as a ring's client is.
    fn client(app: &mut AppEngine, addr: &str, args: Vec<clausters_core::wire::osc::OscType>) {
        use clausters_core::wire::osc::{OscMessage, OscPacket, encode};
        let bytes = encode(&OscPacket::Message(OscMessage {
            addr: addr.into(),
            args,
        }))
        .unwrap();
        app.serve_local(&bytes, 7);
    }

    /// **A client's panic is the application's to learn**: its stop of a
    /// transport the application plays reaches the engine and is handed on,
    /// and its free of the tree makes the application's medium say it lost
    /// what it made -- where the application's own free does not.
    #[test]
    fn a_clients_panic_is_handed_to_the_application() {
        use clausters_core::wire::osc::OscType;
        let (app, mut engine) = AppEngine::detached(48_000.0, 2);
        let app = Arc::new(Mutex::new(app));
        let mut ids = IdSpaces::new(app.lock().unwrap().shape(), APPS_SHARE);
        let transport = ids.alloc(Space::Transports, 1).unwrap() as i32;
        let mut medium = EngineMedium::new(Arc::clone(&app));
        medium
            .apply(
                vec![
                    Op::Follow {
                        handle: "top".into(),
                        transport,
                    },
                    Op::Governed {
                        handle: "governed".into(),
                        parent: "top".into(),
                        transport,
                    },
                    Op::TransportRun {
                        transport,
                        rolling: true,
                    },
                ],
                &mut ids,
            )
            .unwrap();
        let mut out = vec![0.0f32; BLOCK_SIZE * 2];
        let mut turn = |app: &Arc<Mutex<AppEngine>>| {
            engine.process_block(&mut out);
            app.lock().unwrap().pump();
        };
        turn(&app);
        assert!(app.lock().unwrap().rolling(transport as usize));
        assert!(!medium.lost());
        // the application's own free is not a loss
        medium
            .apply(
                vec![Op::Free {
                    handle: "governed".into(),
                    forget: Vec::new(),
                }],
                &mut ids,
            )
            .unwrap();
        turn(&app);
        assert!(!medium.lost(), "its own free");
        // a client's panic: every transport stopped, the tree freed
        client(
            &mut app.lock().unwrap(),
            "/transport_stop",
            vec![OscType::Int(transport)],
        );
        client(
            &mut app.lock().unwrap(),
            "/group_deepFree",
            vec![OscType::Int(ROOT_NODE_ID)],
        );
        turn(&app);
        turn(&app);
        let reading = app.lock().unwrap().reading();
        let pass = reading.transport_reading(transport as usize).unwrap().pass;
        assert!(!pass.rolling, "the client's stop reached the engine");
        assert!(
            !app.lock().unwrap().rolling(transport as usize),
            "and was handed on"
        );
        assert!(medium.lost(), "what it made stood where the client freed");
        medium.forget_lost();
        assert!(
            medium.node("top").is_some(),
            "a group the free left is still its own"
        );
        // looked at, it is not news on the next turn
        app.lock().unwrap().settle_freed();
        turn(&app);
        assert!(!medium.lost());
    }

    /// **The engine is one server**: a node the application makes is in the
    /// mirror a client of the engine is served from, and a transport it
    /// stops on its end mark is the server's to report as well as the
    /// application's to learn.
    #[test]
    fn the_application_and_a_client_share_one_server() {
        let (mut app, mut engine) = AppEngine::detached(48_000.0, 2);
        let group = 1_000;
        let mut cmds = Vec::new();
        app.translator()
            .add_group(group, AddAction::Tail, ROOT_NODE_ID, None, &mut cmds)
            .unwrap();
        app.push(cmds);
        assert!(app.translator().mirror.get(group).is_some(), "one mirror");
        app.push(vec![
            Cmd::TransportEnd {
                transport: 1,
                mark: Some(EndMark {
                    end: BLOCK_SIZE as u64,
                    back: None,
                }),
            },
            Cmd::TransportRun {
                transport: 1,
                rolling: true,
            },
        ]);
        assert!(app.rolling(1));
        let mut out = vec![0.0f32; BLOCK_SIZE * 2];
        for _ in 0..8 {
            engine.process_block(&mut out);
            app.pump();
        }
        assert!(!app.rolling(1), "the end the server took was handed on");
        let shape = app.shape();
        assert_eq!(shape.transports, TRANSPORTS, "as the one on a device has");
        assert!(
            app.handle().segment().is_some(),
            "and taps a client streams a bus from"
        );
        assert_ne!(APPS_SHARE, CLIENT_SHARE);
    }

    /// **A window reads the engine's audio buses from another thread**: the
    /// newest samples of one it asked to be recorded, and nothing of another.
    #[test]
    fn a_bus_a_window_watches_is_read_off_the_engine() {
        use clausters_core::wire::osc::OscType;
        let (mut app, mut engine) = AppEngine::detached(48_000.0, 2);
        let reading = app.reading();
        let mut newest = [1.0f32; 16];
        assert!(reading.audio(5, &mut newest).is_none(), "nobody asked");
        let mut out = vec![0.0f32; BLOCK_SIZE * 2];
        for on in [1, 0] {
            app.serve_own("/bus_tap", vec![OscType::Int(5), OscType::Int(on)]);
            engine.process_block(&mut out);
            app.pump();
            assert_eq!(reading.audio(5, &mut newest).is_some(), on == 1);
        }
        assert_eq!(newest, [0.0; 16], "the bus's own samples");
        assert!(reading.audio_window() >= 2048);
        assert_eq!(reading.level(5), 0.0);
    }

    /// **A client reaches the application's engine over its segment's
    /// ring**: what it sends is served by the engine's server, its answer
    /// comes back on the ring, and a turn with nothing on the ring says so,
    /// which is what lets the ring's thread rest.
    #[test]
    fn a_client_is_served_over_the_ring() {
        use clausters::rosc::{OscMessage, OscPacket, encoder};
        use clausters::server::ipc::{DEFAULT_PEER, IpcPeer, Regions, Role, Segment};
        let (mut app, _engine) = AppEngine::detached(48_000.0, 2);
        let segment = Segment::in_memory_sized(Regions {
            control_buses: 64,
            audio_buses: 16,
            taps: 0,
            tap_frames: BLOCK_SIZE,
        });
        app.attach_ring(Arc::clone(&segment)).unwrap();
        let client = IpcPeer::new(segment, Role::Client);
        assert!(!app.serve(), "nothing on the ring");
        let status = encoder::encode(&OscPacket::Message(OscMessage {
            addr: "/server_status".into(),
            args: vec![],
        }))
        .unwrap();
        assert!(client.push(DEFAULT_PEER, &status));
        assert!(app.serve(), "a packet served");
        let mut buf = vec![0u8; 65_536];
        let (_, len) = client.try_pop(&mut buf).expect("an answer on the ring");
        let OscPacket::Message(reply) = clausters::osc::decode_packet(&buf[..len]).unwrap() else {
            panic!("a message");
        };
        assert_eq!(reply.addr, "/server_status.reply");
    }
    /// **An engine whose audio stood still keeps its axis on the wall**: a
    /// page's engine processes nothing until the page's first gesture, and a
    /// timetag sent "now" afterwards waited the gap out (a note seconds
    /// late). The next turn places sample 0 again, and publishes it.
    #[test]
    fn a_gap_in_the_audio_moves_sample_zero() {
        let (mut app, _engine) = AppEngine::detached(48_000.0, 2);
        let cell = app.unix_epoch_cell();
        let opened = f64::from_bits(cell.load(Ordering::Acquire));
        assert!(!app.serve(), "nothing on the ring");
        assert_eq!(
            f64::from_bits(cell.load(Ordering::Acquire)),
            opened,
            "within the slip"
        );
        std::thread::sleep(std::time::Duration::from_millis(250));
        app.serve();
        let moved = f64::from_bits(cell.load(Ordering::Acquire)) - opened;
        assert!(
            (0.2..2.0).contains(&moved),
            "sample 0 moved by the gap: {moved}"
        );
    }
}
