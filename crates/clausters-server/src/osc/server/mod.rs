//! The OSC server: the network thread, and everything that answers a client.
//!
//! Allocating and doing I/O here is fine -- this is the side of the seam the
//! audio thread is protected from. It owns the [`EngineHandle`] and the def
//! store: defs are compiled and stored here, node commands are built here in
//! full (boxed synth included) and pushed to the engine's command FIFO, and the
//! garbage coming back from the audio thread is dropped here. Replies follow
//! scsynth semantics (see the `scsynth-osc` skill).
//!
//! The command set itself is not listed here -- `docs/schemas.md` is its
//! reference, and a copy of the list in a doc comment is a copy that goes
//! stale. What this module holds is [`OscServer`]: the struct, its shared
//! helpers (`OscServer::reply`, `OscServer::fail`, the two clocks behind
//! `OscServer::mono_secs`) and the types the rest of it passes around.
//!
//! # Where things live
//!
//! - `lifecycle` -- construction, the run loop, and its housekeeping.
//! - `transports` -- binding and draining UDP, TCP, WebSocket, MIDI and the
//!   shared-memory ring, all of them into one handler.
//! - `dispatch` -- address to handler, plus the two ways a message arrives
//!   early (a timetagged bundle, the `/sched_at` family).
//! - `commands` -- the handlers, one module per resource family.
//! - `streams` -- the subscriptions the server pushes without being asked
//!   again.
//! - `async_pipes` -- the NRT and Faust pipelines, and the `/server_sync`
//!   barrier over both.

use std::io;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use clausters_core::timing::transport_pass::Locate;
use clausters_core::wire::osc::{timetag_unix, unix_to_ntp};
use rosc::{OscBundle, OscMessage, OscPacket, OscTime, OscType, encoder};
use tracing::{error, info, warn};

use crate::dsp::ReplyKind;
#[cfg(feature = "faust")]
use crate::faust::compiler::{CacheJob, CompilePayload, CompileRequest, CompilerThread};
use crate::osc::ClientId;
use crate::osc::translate::{CmdTranslator, control_key, parse_buffer_gen, parse_buffer_msg};
use clausters_net::loopback;

use crate::server::clock_axis::TransportSample;
use crate::server::defstore::{self, DefKind, DefStore};
use crate::server::engine::cmd_target_nodes;
use crate::server::engine::{
    Chain, Cmd, EndMark, EngineHandle, Garbage, NodeEventKind, report_rejected,
};
use crate::server::nrt::{NrtAction, NrtJob, NrtRequest, NrtRunner};

mod async_pipes;
mod commands;
mod dispatch;
pub mod lanes;
mod lifecycle;
mod profile;
mod reboot;
pub use reboot::{HoldsDevice, NO_DEVICE};
mod restore;
mod streams;
mod transports;

/// The addresses the server answers, in the order the dispatch table holds
/// them (sorted). Exposed so a test can compare the command set against
/// `docs/schemas.md`; there is no other way to enumerate it, which is the
/// point of the table being data.
pub fn commands() -> Vec<&'static str> {
    dispatch::COMMANDS.iter().map(|(addr, _)| *addr).collect()
}

use crate::osc::args::{Answer, Args};

/// Default scsynth port.
pub const DEFAULT_PORT: u16 = 57110;

/// Largest UDP datagram we accept.
const RECV_BUF_SIZE: usize = crate::osc::LEAST_MAX_FRAME;

/// How long `recv_from` blocks before we take a garbage-collection pass.
const GC_INTERVAL: Duration = Duration::from_millis(100);

/// Fastest `/bus_stream` period a client can ask for (faster requests are
/// clamped, not failed): ~3x the interactive 30 Hz a GUI meter needs, and a
/// bound on how much reply traffic one client can subscribe to.
const MIN_STREAM_PERIOD: Duration = Duration::from_millis(10);

/// How long a **node notification** may sit in the event queue before the
/// command loop looks: the tick while any client has `/server_notify` on.
///
/// `/node_start`/`/node_end` are posted by the **audio thread**, which may not
/// send, lock or allocate -- so it cannot poke the loop's waker the way an NRT
/// worker does (`crate::osc::wake`). Promptness on this queue is therefore
/// bought with a poll rate, and the number is the one this file already chose
/// for "how often a subscribed client may be served": `MIN_STREAM_PERIOD`. A
/// client that asked to be told about the node tree is entitled to the same
/// cadence as one that asked to be told about a bus.
const NOTIFY_INTERVAL: Duration = MIN_STREAM_PERIOD;

/// What one `(index, value)` pair costs a `/bus_stream.reply` on the wire:
/// eight bytes of arguments and two of type-tag string. The address and the
/// tag string's own padding are the fixed overhead the carrier budget below
/// subtracts before dividing by this.
const STREAM_BUS_BYTES: usize = 10;

/// Most tap indices one `/bus_tapStream` subscription may list -- one `/bus_tapStream.reply`
/// blob goes out per tap per period, so this bounds the reply traffic.
const MAX_STREAM_TAPS: usize = 8;

/// Ceiling on buffers per `/buffer_stream` subscription -- a session draws a
/// handful of takes at once, and a client that wants more takes two.
const MAX_STREAM_BUFFERS: usize = 32;

/// Ceiling on the **bytes** of one overview reply (`/buffer_stream.reply`), so
/// a subscription that stalled does not answer in one message.
///
/// It is a byte count and not a bucket count because a bucket is not a size: a
/// bucket costs `channels * 3` floats, so 4096 of them are 96 kB of a stereo
/// take and 400 kB of an eight-channel one. The carriers have real limits and
/// the smallest of them is the shared ring's **64 KiB**, which drops what does
/// not fit *silently* -- a page that subscribed and got nothing back,
/// forever, is exactly what this ceiling exists to prevent. An eighth of the
/// ring leaves room for the several replies in the air while a session draws,
/// which is the same reasoning that sizes a client's `/buffer_getRange` chunk.
///
/// What is left over is sent by the next report, whose frontier is where the
/// report ended and not where the samples end.
const MAX_STREAM_BYTES: usize = 8 * 1024;

/// The above as a bucket count, for a buffer of `channels` channels: each
/// bucket carries `min`, `max` and mean square per channel.
fn max_stream_buckets(channels: usize) -> usize {
    (MAX_STREAM_BYTES / (channels.max(1) * 3 * 4)).max(1)
}

/// Largest `/bus_tapStream` window in samples for a **datagram-bounded** client
/// (UDP, and the 64 KiB IPC reply ring): a 32 KB blob (8192 * `f32`) leaves
/// room for the OSC envelope. A stream client (TCP/WebSocket) is bounded by
/// the configurable frame ceiling instead. Every window is also clamped
/// to half the tap ring, the `tap_read_latest` tear-free bound.
const MAX_TAP_WINDOW: usize = 8192;

enum Flow {
    Continue,
    Quit,
}

pub struct OscServer {
    /// The UDP front. `None` for a headless pulled server ([`Self::headless`]):
    /// commands come only through the attached ring, replies only through it,
    /// and the host drives the loop by calling [`Self::step`].
    socket: Option<UdpSocket>,
    handle: EngineHandle,
    /// Def tables, node->def mirror and message->command translation, shared
    /// with the NRT renderer (see [`crate::osc::translate`]).
    ///
    /// Owns the network-side buffer mirror (`translator.buffers`), updated
    /// when NRT results are installed: serves `/buffer_query` and gives `/buffer_read`,
    /// `/buffer_write` and `/buffer_zero` the current contents/shape, and a Faust
    /// instance its `soundfile` data.
    translator: CmdTranslator,
    nrt: NrtRunner,
    /// How much work one pulled serving turn may do ([`OscServer::step`]).
    /// Only the headless/pulled server reads it; the native run loop has a
    /// thread of its own and drains without a ceiling.
    budget: ServeBudget,
    /// Clients registered via `/server_notify 1`, each with the id its
    /// `/done` answered. The id is the client's for as long as it stays
    /// registered: another client leaving does not renumber it.
    clients: Vec<(ClientId, i32)>,
    /// What the serving turn handled, sent and finished, for
    /// `/server_profile`, and who asked for the per-synth timing.
    profile: profile::NetProfile,
    /// The id the next registration is answered with, from 1.
    next_notify_id: i32,
    /// Active `/bus_stream` subscriptions, at most one per client: the network
    /// counterpart of the shared-memory control-bus segment, for clients (a
    /// browser) that cannot map it. Pumped by the run loop.
    streams: Vec<BusStream>,
    /// Active `/bus_tapStream` subscriptions, at most one per client: the same
    /// network counterpart for the audio-tap rings. Pumped by the run loop.
    tap_streams: Vec<TapStream>,
    /// Active `/buffer_stream` subscriptions, at most one per client: the
    /// **overview** of samples as it is written, for a client that cannot map
    /// the region and watch it fill. Pumped by the run loop.
    buffer_streams: Vec<BufferStream>,
    /// Which audio bus each tap ring is recording (`-1` = free), and how many
    /// watchers asked for it. **The server owns the rings**: a client names a
    /// bus and never an index, so this table is the whole of the bus -> ring
    /// assignment (its inverse is published in the segment for readers).
    tap_rings: Vec<i32>,
    tap_refs: Vec<u32>,
    /// Scratch window for tap snapshots, sized to the largest subscribed
    /// window; reused across pumps.
    tap_buf: Vec<f32>,
    recv_buf: Vec<u8>,
    /// Where streams and timetags read time from (see [`TimeSource`]).
    clock: TimeSource,
    /// The shared-memory / in-process ring endpoint, when attached.
    ipc: Option<crate::server::ipc::IpcPeer>,
    /// **What the ring had no room for yet**, in order ([`RingBacklog`]):
    /// each turn puts what fits. Behind a cell because every reply is sent
    /// through a shared borrow.
    ring_backlog: std::cell::RefCell<RingBacklog>,
    /// **The device its engine runs on**, for a server that opens another when
    /// it is lost ([`Self::hold_device`]); an application that holds the device
    /// itself does that ([`Self::say_device`]).
    device: Option<Box<dyn HoldsDevice>>,
    /// The engine it goes on over while there is no device, which nothing
    /// processes.
    idle: Option<crate::server::engine::Engine>,
    /// Whether the device asks for blocks, where it is watched
    /// ([`Self::watch_clock`]).
    asked: Option<reboot::Asked>,
    /// **The gaps in the sound already said**, and when ([`Self::tell_xruns`]).
    xruns_told: ([u32; 2], Option<Instant>),
    /// **What is the embedding application's**, for a server an application
    /// holds in its process ([`OscServer::embedded`]): what the engine hands
    /// back that is the application's to act on, kept until it takes it
    /// ([`OscServer::take_handed`]). `None` for any other server, which
    /// keeps nothing.
    handed: Option<Vec<Handed>>,
    /// How many packets the ring has brought since the server started:
    /// what tells a loop that drives this server ([`OscServer::step`])
    /// whether a turn served anyone ([`OscServer::ring_packets`]).
    ring_packets: u64,
    /// **Where the replies to a client in this process go**, by its tag
    /// ([`ClientId::Local`], [`OscServer::set_local_sink`]).
    local_sinks: Vec<(u32, LocalSink)>,
    /// The segment itself, whether or not this server serves its rings. A
    /// server that attached to somebody else's segment reads the samples out
    /// of it and has no ring at all, so the two cannot be one field.
    segment: Option<std::sync::Arc<crate::server::ipc::Segment>>,
    /// Where the segment's file is, when it has one: what a buffer's region is
    /// named from -- on both sides, the server that writes the regions and the
    /// one that maps them.
    shm_path: Option<std::path::PathBuf>,
    /// Whether this server **owns** the samples: publishes a directory row
    /// and a region for every buffer it installs. Exactly one process may, so
    /// it follows the control-plane claim; a server that attached without it
    /// maps what the owner published and keeps its own allocations private.
    owns_samples: bool,
    /// Per buffer, the region file backing it -- kept so freeing one can unlink
    /// its name. Sized with the pool. Off Unix there are no regions and the
    /// list stays empty, which is why it is written and never read there.
    #[cfg_attr(not(unix), allow(dead_code))]
    shared_buffers: Vec<Option<std::path::PathBuf>>,
    /// TCP transport, when `listen_tcp` was called: accepts length-prefixed OSC
    /// connections multiplexed into the same loop. See [`clausters_net::tcp`].
    tcp: Option<clausters_net::tcp::TcpHub>,
    /// WebSocket transport, when `listen_ws` was called: the same OSC encoding
    /// over WebSocket binary messages, reachable from a browser. Multiplexed
    /// into the same loop as TCP. See [`clausters_net::ws`]. Native only: on
    /// wasm32 the engine lives in the page and is fed through the ring.
    #[cfg(not(target_arch = "wasm32"))]
    ws: Option<clausters_net::ws::WsHub>,
    /// Live MIDI input, when `listen_midi` was called: a virtual ALSA port
    /// whose decoded messages the loop drains. See [`crate::midi::live`].
    #[cfg(feature = "midi")]
    midi: Option<crate::midi::live::MidiHub>,
    /// **What is being recorded of the MIDI that comes in**, by the id
    /// `/midi_record` gave it.
    recordings: std::collections::BTreeMap<i64, crate::midi::recording::Recording>,
    /// The event buses the live input is heard through beside its bindings
    /// (`hear_midi`), each with the one input it is of, or every one.
    midi_buses: Vec<(Option<String>, u32)>,
    /// On-disk def persistence, when a data directory is configured. Defs
    /// loaded from it on startup; `/def_send` write to it,
    /// `/def_free` deletes from it.
    store: Option<DefStore>,
    /// Whether a persisted def that will not load is dropped from the store
    /// (`--prune-defs`) instead of warned about. Off by default: a build
    /// missing a def family fails to load one for a reason that is the
    /// build's, not the def's.
    prune_dead_defs: bool,
    /// What was read from `store`, and what is still being compiled of it.
    restored: restore::Restored,
    /// The defs of the program that holds this server, by the stem a record
    /// of that name would have ([`Self::own_def`]).
    own_defs: std::collections::HashSet<String>,
    /// The compiler thread is owned here and dies with the server.
    #[cfg(feature = "faust")]
    faust_compiler: CompilerThread,
    /// `/server_sync` barrier bookkeeping. Each async pipeline (NRT buffers, Faust
    /// compiles) completes FIFO on its own thread, so a monotonic
    /// submitted/drained counter per pipeline is enough: a `/server_sync` records the
    /// current submitted counts as its targets and is answered with `/server_sync.reply`
    /// once both drained counts have caught up. See [`Self::handle_server_sync`].
    nrt_submitted: u64,
    /// Replacing jobs (`nrt::replaces`) submitted to the NRT queue and not yet
    /// drained, per buffer index. Non-zero means the network-side mirror does
    /// not yet hold the buffer the queue is writing, which is what `NrtChain`
    /// needs to know (see `submit_nrt`).
    nrt_replacing: std::collections::HashMap<i32, u32>,
    nrt_drained: u64,
    faust_submitted: u64,
    faust_drained: u64,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    plugin_workers: commands::plugin::PluginWorkers,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    plugin_claims: std::collections::HashMap<String, u64>,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    /// The `/synth_getText` reads of a plugin on the control worker, by asker
    /// and node: one at a time each (`plugin_text_read`).
    text_reads: std::collections::HashSet<(ClientId, i32)>,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    /// Last ticket handed to a plugin `/def_send`; a later one supersedes it.
    plugin_tickets: u64,
    #[cfg(all(
        any(feature = "plugin-clap", feature = "plugin-vst3"),
        target_os = "linux"
    ))]
    /// Defs whose spare instance the build worker is preparing.
    plugin_spares_building: std::collections::HashSet<String>,
    pending_syncs: Vec<PendingSync>,
    /// Each transport's network-side state -- its grid, its rolling state, its
    /// bindings -- indexed by transport id and sized at boot (`--transports`).
    transports: Vec<Transport>,
    /// The chain of spans each transport plays, for those that play one.
    chains: std::collections::HashMap<usize, Chain>,
    /// **The event lanes** (`/lane_new`), by id: what each holds and what of
    /// it is on the engine's lane queue. See [`lanes`].
    lanes: lanes::EventLanes,
    /// `/server_errorMode` mode: post command failures to the server console. The `/fail`
    /// OSC reply is always sent; this only gates the console logging. On by
    /// default (matches scsynth's default error-posting).
    post_errors: bool,
    /// Frame ceiling for the stream transports (TCP/WebSocket), in bytes
    /// (`--max-frame`, default [`crate::osc::DEFAULT_MAX_FRAME`]). Bounds what
    /// the hubs accept and what transport-aware replies (the `/bus_tapStream`
    /// window) may grow to; advertised in `/server_query.reply` so clients size
    /// their requests from it. UDP keeps the datagram cap regardless.
    max_frame: usize,
    /// Ceiling on the bus indices one `/bus_stream` subscription may list
    /// (`--max-stream-buses`, default
    /// [`crate::osc::DEFAULT_MAX_STREAM_BUSES`]). What a client actually gets
    /// is this clamped by its carrier (`stream_bus_cap`), and that is the
    /// number `/server_query.reply` reports to it.
    max_stream_buses: usize,
    /// Ceiling for concurrent stream clients, TCP + WebSocket combined
    /// (`--max-clients`, default [`crate::osc::DEFAULT_MAX_CLIENTS`]).
    max_clients: usize,
    /// The live-client slots both stream fronts share, created when the first
    /// of them binds (so `set_max_clients` can still change the ceiling).
    client_slots: Option<std::sync::Arc<crate::osc::ClientSlots>>,
}

/// Where the replies to a client in the server's own process go: called with
/// each encoded packet, on the thread that served the request.
pub type LocalSink = Box<dyn Fn(&[u8]) + Send>;

/// **What the engine handed back that is the embedding application's**
/// ([`OscServer::embedded`]): a transport's cue over, a transport that stopped
/// on its end mark, an entry of one of the application's own event lanes
/// that left the engine. The server acts on what is its own (an end changes
/// the transport it broadcasts) and keeps these for the application.
pub enum Handed {
    /// Transport `0`'s cue is over: its readers hold the frames it starts on.
    Cued(usize),
    /// Transport `0` stopped on its end mark.
    Ended(usize),
    /// A client of the server rolled (`true`) or stopped transport `0`
    /// (`/transport_play`, `/transport_stop`, a panic among them), or a timed
    /// bundle or a lane's message did on its sample: the
    /// application learns what moved its transport besides itself.
    Run(usize, bool),
    /// A client freed nodes under these groups at the top of the tree (a
    /// panic's `/group_deepFree` on the root names them all): what the
    /// application made there may be gone.
    Freed(Vec<i32>),
    /// What became of the audio device ([`OscServer::say_device`]): whether
    /// there is one, and a sentence.
    Device { open: bool, what: String },
    /// An entry of an event lane the server does not hold left the engine.
    LaneSpent {
        tag: crate::server::engine::EventLaneTag,
        start: Vec<Cmd>,
        fired: bool,
    },
}

/// The shared transport: a DAW-style **rolling state** (play / stop / where
/// the transport is), plus an optional beat grid clients read to phase-align on the
/// master sample clock. The server stores and **broadcasts** all of it
/// (in-memory; resets on restart); with a group bound the engine also enforces
/// it. See [`OscServer::handle_transport`].
///
/// **It always exists**, which is why this is not an `Option` on the server.
/// Rolling, stopping and saying where the transport is need no beats -- an audio
/// editor addresses frames and has no tempo to declare -- so the thing that is
/// optional is the **grid**, not the transport. `defined` is what says whether
/// `origin_sample` and `tempo` mean anything, and it is the wire field of the
/// same name.
#[derive(Clone, Copy, Default)]
struct Transport {
    /// Whether a client has defined the beat grid (`/transport_set`). Until one
    /// has, the two fields below are 0 and only the commands that speak beats
    /// refuse.
    defined: bool,
    /// Beat `b` maps to sample `origin_sample + b*rate/tempo`. Meaningless
    /// while `defined` is false.
    origin_sample: i64,
    tempo: f64,
    playing: bool,
    /// The song position in **beats** -- the grid's spelling of the transport's
    /// position, which the engine keeps in samples. 0 while no grid is defined,
    /// where the sample spelling is still live.
    position: f64,
    /// The loop the position wraps inside, in **samples of the transport's axis**, or
    /// `None` when looping is off. Held here as well as in the engine so
    /// `/transport_query` can report it without asking the audio thread.
    loop_span: Option<(i64, i64)>,
    /// A locate this server has **sent** and the engine may not have applied
    /// yet ([`Locate`]). The engine
    /// publishes its position once per block, so a reply built in the same
    /// breath as a locate -- its own broadcast above all -- would otherwise
    /// report the place the transport is leaving, and a follower would re-cue its
    /// plan from there. Answered with this until the engine is seen to have
    /// made it.
    pending_locate: Option<Locate>,
    /// The group the transport governs, when one is bound (`/transport_group`).
    ///
    /// This is what separates the transport's two intensities. With no group
    /// bound it is what it has always been: a grid plus a rolling state the
    /// server stores and broadcasts, which clients obey by choice. With a group
    /// bound, the engine enforces it -- `/transport_stop` freezes that subtree
    /// and the transport clock, `/transport_play` thaws them.
    group: Option<i32>,
    /// The group that follows the transport (`/transport_follow`): its nodes
    /// read the transport and are never frozen by it.
    follow: Option<i32>,
    /// The end mark (`/transport_end`): where a rolling transport stops, and
    /// where it goes back to once it has. Held here for the reason the loop
    /// is: `/transport_query` reports it without asking the audio thread.
    end_mark: Option<(i64, Option<i64>)>,
    /// How long a stop and a play ramp, in samples (`/transport_fade`): `0`
    /// is no ramp. Held here for `/transport_query`, like the loop.
    fade: i64,
}

/// How often a subscription is served, and when it is next due. The three
/// subscriptions (`/bus_stream`, `/bus_tapStream`, `/buffer_stream`) pace
/// alike, so they share this.
#[derive(Clone, Copy)]
struct Pace {
    period: Duration,
    /// In [`OscServer::mono_secs`] seconds (wall or sample time).
    next_due: f64,
}

impl Pace {
    /// A pace of `period_ms`, clamped to [`MIN_STREAM_PERIOD`], first due one
    /// period after `now` -- the subscription answers its first snapshot
    /// itself.
    fn start(period_ms: i32, now: f64) -> Self {
        let period = Duration::from_millis(period_ms.max(0) as u64).max(MIN_STREAM_PERIOD);
        Pace {
            period,
            next_due: now + period.as_secs_f64(),
        }
    }

    /// Whether it is due at `now`; if so it is rebased on `now`, so a stall
    /// is followed by one snapshot and not a catch-up burst.
    fn due(&mut self, now: f64) -> bool {
        if now < self.next_due {
            return false;
        }
        self.next_due = now + self.period.as_secs_f64();
        true
    }
}

/// What a [`BusStream`] reads of the buses it lists.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BusReading {
    /// The value of a control bus (`/bus_stream`).
    Value,
    /// The published level of an audio bus (`/bus_levelStream`).
    Level,
}

impl BusReading {
    fn command(self) -> &'static str {
        match self {
            Self::Value => "/bus_stream",
            Self::Level => "/bus_levelStream",
        }
    }

    fn reply(self) -> &'static str {
        match self {
            Self::Value => "/bus_stream.reply",
            Self::Level => "/bus_levelStream.reply",
        }
    }
}

/// One client's `/bus_stream` or `/bus_levelStream` subscription: which buses
/// it watches, what it reads of them and when its next snapshot is due.
struct BusStream {
    client: ClientId,
    reading: BusReading,
    pace: Pace,
    buses: Vec<i32>,
}

/// One client's `/bus_tapStream` subscription: which audio taps it watches, the
/// window size of each `/bus_tapStream.reply` snapshot, and when the next one is due.
struct TapStream {
    client: ClientId,
    pace: Pace,
    /// Snapshot window in samples (<= [`MAX_TAP_WINDOW`], <= half the tap ring).
    frames: usize,
    /// The audio buses this subscription watches. It holds a watch on each for
    /// its lifetime, so a streaming client never issues `/bus_tap` itself.
    buses: Vec<i32>,
}

/// One client's `/buffer_stream` subscription: which buffers it watches, how
/// far each has been reported, and when the next report is due.
///
/// What it carries is the **summary** and not the samples: the buckets a
/// recording produced since the last report, which is what a picture of it
/// needs and is two orders of magnitude smaller than the audio.
struct BufferStream {
    client: ClientId,
    pace: Pace,
    /// The buffers this subscription watches, each with the frame its last
    /// report ended at -- so a report carries what is new and nothing else.
    buffers: Vec<(i32, u64)>,
    /// Samples per bucket, the pyramid's own level-0 granularity.
    bucket: usize,
}

/// A `/server_sync` waiting for the async pipelines to drain up to its targets.
struct PendingSync {
    client: ClientId,
    id: i32,
    nrt_target: u64,
    faust_target: u64,
    plugin_target: [u64; 3],
}

/// Where the server reads time from. `Wall` is the native default: streams
/// pace on the monotonic clock and NTP timetags convert through the system
/// wall clock, as always. `Sample` is the headless/pulled mode: both
/// derive from the **engine sample clock** -- the only clock a wasm build has,
/// and the natural one for a host that drives `process_block` itself (an
/// offline host makes streams and timetags follow render time, not wall
/// time). `unix_epoch` anchors sample 0 on the Unix axis so wall-clocked
/// clients' timetags still land correctly.
/// How far, in seconds, the headless mode's Unix axis may stray from the host's
/// wall clock before [`OscServer::follow_wall`] places it again.
pub const WALL_SLIP: f64 = 0.1;

enum TimeSource {
    /// Monotonic seconds since `epoch` (construction time).
    Wall { epoch: Instant },
    /// Seconds = engine sample clock / sample rate.
    Sample { unix_epoch: f64 },
}

impl OscServer {
    /// Monotonic seconds for stream pacing: wall time natively, engine sample
    /// time in the headless mode (so an offline drive paces streams in render
    /// time -- deterministic, and the only clock wasm has).
    fn mono_secs(&self) -> f64 {
        match &self.clock {
            TimeSource::Wall { epoch } => epoch.elapsed().as_secs_f64(),
            TimeSource::Sample { .. } => {
                self.handle.current_samples() as f64 / self.handle.sample_rate as f64
            }
        }
    }

    /// Unix seconds for NTP timetag conversion (`/clock_query.reply`, bundle
    /// scheduling): the system wall clock natively; in the headless mode the
    /// sample axis anchored at `unix_epoch`, so the advertised clock anchor
    /// and incoming timetags stay mutually consistent.
    fn unix_secs(&self) -> f64 {
        match &self.clock {
            TimeSource::Wall { .. } => SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64(),
            TimeSource::Sample { unix_epoch } => {
                unix_epoch + self.handle.current_samples() as f64 / self.handle.sample_rate as f64
            }
        }
    }

    /// **Keeps the headless mode's Unix axis on the wall clock** and answers
    /// whether it moved. `unix_now` is the host's wall clock (Unix seconds),
    /// read beside the engine's sample counter; where the two disagree by more
    /// than [`WALL_SLIP`], sample 0 is placed again so that now is `unix_now`.
    ///
    /// The axis is `unix_epoch + samples / rate`, which holds only while the
    /// engine renders without a gap. A host whose audio stops and starts again
    /// -- a page's `AudioContext`, suspended until the page's first gesture and
    /// whenever the page suspends it -- leaves the counter standing while the
    /// wall clock goes on, and every wall-clocked timetag afterwards would wait
    /// out the gap: a note sent "now" sounding seconds later. Within the slip
    /// nothing moves, so the axis stays sample-exact between gaps; the slip is
    /// wider than a host's callback jitter and than the audio clock's drift over
    /// any short run. The native wall mode reads the wall clock directly and
    /// ignores this.
    pub fn follow_wall(&mut self, unix_now: f64) -> bool {
        let samples = self.handle.current_samples() as f64 / self.handle.sample_rate as f64;
        match &mut self.clock {
            TimeSource::Sample { unix_epoch }
                if (unix_now - (*unix_epoch + samples)).abs() > WALL_SLIP =>
            {
                *unix_epoch = unix_now - samples;
                true
            }
            _ => false,
        }
    }

    /// The headless mode's Unix seconds at sample 0; `None` natively.
    pub fn unix_epoch(&self) -> Option<f64> {
        match &self.clock {
            TimeSource::Sample { unix_epoch } => Some(*unix_epoch),
            TimeSource::Wall { .. } => None,
        }
    }

    /// Sets the stream-transport frame ceiling (`--max-frame`), the largest
    /// OSC frame accepted from -- and sent to -- a TCP or WebSocket client.
    /// Clamped to at least the UDP receive buffer, so no transport ever
    /// carries less than a datagram. Call before [`Self::listen_tcp`] /
    /// [`Self::listen_ws`]: the hubs capture the ceiling when they bind.
    pub fn set_max_frame(&mut self, bytes: usize) {
        self.max_frame = bytes.max(crate::osc::LEAST_MAX_FRAME);
    }

    /// The engine's handle, for what reads it directly: its readings, its
    /// transports' positions.
    pub fn handle(&self) -> &EngineHandle {
        &self.handle
    }

    /// **The engine's handle, for an embedding application's commands**
    /// ([`Self::embedded`]): what it sends there it tells the server of with
    /// [`Self::observe_sent`].
    pub fn handle_mut(&mut self) -> &mut EngineHandle {
        &mut self.handle
    }

    /// **The translator**, whose typed doors build an embedding
    /// application's commands: the one this server's clients are served
    /// with, so the node tree, the buffers and the ids are one.
    pub fn translator(&self) -> &CmdTranslator {
        &self.translator
    }

    /// The same, to build with.
    pub fn translator_mut(&mut self) -> &mut CmdTranslator {
        &mut self.translator
    }

    /// **Whether node `id` is in the tree**, as the server's mirror holds it:
    /// a node freed by any client's command is gone from it at once.
    pub fn has_node(&self, id: i32) -> bool {
        self.translator.mirror.get(id).is_some()
    }

    /// How many times the node tree has changed: equal to an earlier reading,
    /// no node has come or gone since.
    pub fn tree_revision(&self) -> u64 {
        self.translator.mirror.revision()
    }

    /// **The data folders its store is over**, the one written first; none
    /// for a server that keeps nothing.
    pub fn data_folders(&self) -> Vec<std::path::PathBuf> {
        let store = self.store.as_ref();
        store.map_or_else(Vec::new, |store| store.folders().to_vec())
    }

    /// **A stamp of the defs held** (`CmdTranslator::def_stamp`): equal to
    /// an earlier one, no def has come, gone or been sent again since.
    pub fn def_stamp(&self) -> u64 {
        self.translator.def_stamp()
    }

    /// The handle and the translator at once, for an embedding application's
    /// command builder that sends as it builds (a lane fed ahead of its
    /// transport).
    pub fn parts_mut(&mut self) -> (&mut EngineHandle, &mut CmdTranslator) {
        (&mut self.handle, &mut self.translator)
    }

    /// **What the engine handed back for the embedding application** since
    /// it last took it ([`Handed`]); empty for a server no application
    /// holds.
    pub fn take_handed(&mut self) -> Vec<Handed> {
        self.handed.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// **Says where the engine's sample 0 stands on a wall-clocked client's
    /// axis**, in Unix seconds, for a server on the engine's sample clock
    /// ([`Self::embedded`], [`Self::headless`]): what a program that could
    /// not read the time when it built the server (a page's module) sets
    /// once it can. A server on the wall clock keeps its own.
    pub fn set_unix_epoch(&mut self, epoch: f64) {
        if let TimeSource::Sample { unix_epoch } = &mut self.clock {
            *unix_epoch = epoch;
        }
    }

    /// **How many packets the ring has brought** since the server started: a
    /// loop driving it with [`Self::step`] reads whether a turn served
    /// anyone, and rests longer while nobody writes.
    pub fn ring_packets(&self) -> u64 {
        self.ring_packets
    }

    /// **Says where the replies to the client in this process tagged `tag`
    /// go** ([`ClientId::Local`]): each packet the server answers it, a
    /// notification included, is handed to `sink`. Set again, it replaces
    /// the last.
    pub fn set_local_sink(&mut self, tag: u32, sink: LocalSink) {
        self.local_sinks.retain(|(t, _)| *t != tag);
        self.local_sinks.push((tag, sink));
    }

    /// **Serves one packet from the client in this process tagged `tag`**,
    /// as the ring's are served: decoded through the one door, its replies
    /// handed to the sink set for the tag. A packet that does not decode is
    /// said in the log and dropped; a `/server_quit` does not end a server a
    /// program holds ([`Self::embedded`]), which answers it with a `/fail`.
    pub fn serve_local(&mut self, bytes: &[u8], tag: u32) {
        match crate::osc::decode_packet(bytes) {
            Ok(packet) => {
                let _ = self.handle_packet(packet, ClientId::Local(tag));
            }
            Err(e) => warn!("malformed OSC packet from local client {tag}: {e}"),
        }
    }

    /// Keeps `handed` for the embedding application, when there is one.
    pub(in crate::osc::server) fn hand(&mut self, handed: Handed) {
        if let Some(kept) = &mut self.handed {
            kept.push(handed);
        }
    }

    /// **An embedding application sent `cmds` to the engine itself**: what
    /// they moved of a transport (rolling, its loop, its end mark, its fade,
    /// where it stands) is written into the transport this server reports,
    /// its lanes are fed again from where the transport now stands, and its
    /// clients are told, as they are of a client's transport command. So a
    /// script watching a transport an application plays sees it play.
    pub fn observe_sent(&mut self, cmds: &[Cmd]) {
        let mut moved = Vec::new();
        let mut jumped = Vec::new();
        for cmd in cmds {
            match cmd {
                Cmd::TransportRun { transport, rolling } => {
                    if let Some(t) = self.transports.get_mut(*transport) {
                        t.playing = *rolling;
                        moved.push(*transport);
                    }
                }
                Cmd::TransportLoop { transport, span } => {
                    if let Some(t) = self.transports.get_mut(*transport) {
                        t.loop_span = span.as_ref().map(|s| (s.start as i64, s.end as i64));
                        self.chains.remove(transport);
                        moved.push(*transport);
                        jumped.push(*transport);
                    }
                }
                Cmd::TransportChain { transport, chain } => {
                    if let Some(t) = self.transports.get_mut(*transport) {
                        t.loop_span = None;
                        self.keep_chain(*transport, chain.clone());
                        moved.push(*transport);
                        jumped.push(*transport);
                    }
                }
                Cmd::TransportEnd { transport, mark } => {
                    if let Some(t) = self.transports.get_mut(*transport) {
                        t.end_mark = mark.map(|m| (m.end as i64, m.back.map(|b| b as i64)));
                        moved.push(*transport);
                        jumped.push(*transport);
                    }
                }
                Cmd::TransportFade { transport, samples } => {
                    if let Some(t) = self.transports.get_mut(*transport) {
                        t.fade = *samples as i64;
                        moved.push(*transport);
                    }
                }
                // **The groups it binds are the server's to know**, as a
                // client's `/transport_group` is: a client's stop of the
                // transport then reaches the engine, and a freed group
                // unbinds it.
                Cmd::TransportGroup { transport, id } => {
                    if let Some(t) = self.transports.get_mut(*transport) {
                        t.group = (*id >= 0).then_some(*id);
                    }
                }
                Cmd::TransportFollow { transport, id } => {
                    if let Some(t) = self.transports.get_mut(*transport) {
                        t.follow = (*id >= 0).then_some(*id);
                    }
                }
                Cmd::TransportRecount { transport, .. } if *transport < self.transports.len() => {
                    moved.push(*transport);
                }
                Cmd::TransportLocate { transport, .. } if *transport < self.transports.len() => {
                    moved.push(*transport);
                    jumped.push(*transport);
                }
                _ => {}
            }
        }
        jumped.sort_unstable();
        jumped.dedup();
        for k in jumped {
            self.lanes_jumped(k);
        }
        moved.sort_unstable();
        moved.dedup();
        for k in moved {
            self.broadcast_transport(k);
        }
    }

    /// Sets the ceiling for concurrent stream clients, TCP + WebSocket
    /// combined (`--max-clients`); a connection past it is dropped at accept.
    /// Call before [`Self::listen_tcp`] / [`Self::listen_ws`]: the shared
    /// slot pool is created when the first front binds.
    pub fn set_max_clients(&mut self, n: usize) {
        self.max_clients = n.max(1);
    }

    /// Sets the ceiling on the bus indices one `/bus_stream` subscription may
    /// list (`--max-stream-buses`). Takes effect on the next subscription;
    /// what a given client may actually ask for is this clamped by its
    /// carrier, which is what `stream_bus_cap` answers and what
    /// `/server_query.reply` reports.
    pub fn set_max_stream_buses(&mut self, n: usize) {
        self.max_stream_buses = n.max(1);
    }

    /// The most buses one `/bus_stream` subscription may list **for this
    /// client**: the configured ceiling, clamped by what its carrier can
    /// deliver in one packet.
    ///
    /// A snapshot is never split across replies -- it is one message per period
    /// by construction -- so a subscription the carrier cannot carry would have
    /// every one of its replies dropped, silently on the ring. A stream client
    /// (TCP/WebSocket) is bounded by the frame ceiling it negotiated; a
    /// datagram-bounded one (UDP, the shared ring) by the same
    /// [`MAX_STREAM_BYTES`] budget the overview replies keep, and for the same
    /// reason.
    pub(in crate::osc::server) fn stream_bus_cap(&self, to: ClientId) -> usize {
        let carrier = match to {
            ClientId::Tcp(_) | ClientId::Ws(_) | ClientId::Local(_) => {
                self.max_frame.saturating_sub(256)
            }
            ClientId::Udp(_) | ClientId::Ring(_) => MAX_STREAM_BYTES,
        };
        self.max_stream_buses.min(carrier / STREAM_BUS_BYTES).max(1)
    }

    /// **Declares that an offline driver owns the engine**: nothing here
    /// plays against a clock, so the streams wait for their threads
    /// (`BuildCtx::offline`) and each block for its plugins' helpers, as a
    /// render does. See `server::nrtsession`, the one caller.
    pub fn drive_offline(&mut self) {
        self.translator.offline = true;
        #[cfg(all(
            any(feature = "plugin-clap", feature = "plugin-vst3"),
            target_os = "linux"
        ))]
        self.translator.set_offline_plugins(true);
    }

    /// Restarts the stochastic-UGen seed sequence, so a caller that resolved a
    /// seed can hand the server the one it will report. The offline renderer
    /// does this on its own translator (`server::render`); an offline *session*
    /// (`server::nrtsession`) needs the same door on the server, and for the
    /// same reason: an operation is only repeatable if its seed is.
    pub fn set_seed(&mut self, seed: u64) {
        self.translator.set_seed(seed);
    }

    /// The live-client slots both stream fronts share, created on first use.
    fn client_slots(&mut self) -> std::sync::Arc<crate::osc::ClientSlots> {
        let max = self.max_clients;
        self.client_slots
            .get_or_insert_with(|| std::sync::Arc::new(crate::osc::ClientSlots::new(max)))
            .clone()
    }

    fn fail(&self, to: ClientId, cmd: &str, why: impl Into<String>) {
        let why = why.into();
        // The console post is gated by `/server_errorMode`; the OSC `/fail` reply always
        // goes out (clients rely on it).
        if self.post_errors {
            warn!(target: crate::logging::OSC_TARGET, "FAILURE {cmd}: {why}");
        }
        self.reply(
            to,
            "/fail",
            vec![OscType::String(cmd.into()), OscType::String(why)],
        );
    }

    /// Sends `addr` to every `/server_notify` client.
    fn notify(&self, addr: &str, args: Vec<OscType>) {
        for (client, _) in &self.clients {
            self.send_reply(*client, addr, args.clone(), Late::Notice);
        }
    }

    /// Sends `addr` to every `/server_notify` client but `writer`, the one
    /// that caused it and already knows.
    fn notify_but(&self, writer: ClientId, addr: &str, args: Vec<OscType>) {
        for (client, _) in self.clients.iter().filter(|(c, _)| *c != writer) {
            self.send_reply(*client, addr, args.clone(), Late::Notice);
        }
    }

    /// Publishes the complete prepared batch, or refuses it on a full FIFO.
    fn send_all(&mut self, cmds: impl IntoIterator<Item = Cmd>) -> Result<(), String> {
        let mut cmds: Vec<Cmd> = cmds.into_iter().collect();
        self.translator.prepare_compensation(&mut cmds, 0);
        if self.handle.send_batch(cmds).is_err() {
            self.translator.invalidate_compensation();
            return Err("command FIFO full".into());
        }
        Ok(())
    }

    /// `/done <cmd>`: the acknowledgement of a command that finished.
    fn done(&self, to: ClientId, cmd: &str) {
        self.done_with(to, cmd, Vec::new());
    }

    /// `/done <cmd> <tail...>`, for an acknowledgement that also says what the
    /// command made or which one it was.
    fn done_with(&self, to: ClientId, cmd: &str, tail: Vec<OscType>) {
        let mut args = Vec::with_capacity(1 + tail.len());
        args.push(OscType::String(cmd.into()));
        args.extend(tail);
        self.reply(to, "/done", args);
    }

    fn reply(&self, to: ClientId, addr: &str, args: Vec<OscType>) {
        let late = match addr {
            "/bus_stream.reply" | "/bus_levelStream.reply" | "/bus_tapStream.reply" => {
                Late::Dropped
            }
            _ => Late::Waits,
        };
        self.send_reply(to, addr, args, late);
    }

    fn send_reply(&self, to: ClientId, addr: &str, args: Vec<OscType>, late: Late) {
        let packet = OscPacket::Message(OscMessage {
            addr: addr.into(),
            args,
        });
        let bytes = match encoder::encode(&packet) {
            Ok(bytes) => bytes,
            Err(e) => return warn!("failed to encode {addr}: {e}"),
        };
        self.profile.reply(addr, bytes.len());
        // A packet its carrier has no room for is said, where the client can
        // ask for less or by another door, and never dropped in silence.
        let most = match to {
            ClientId::Udp(_) => MAX_DATAGRAM,
            ClientId::Ring(_) => clausters_core::wire::shm::RING_CAPACITY - 64,
            _ => usize::MAX,
        };
        if bytes.len() > most && addr != "/fail" {
            let why = format!(
                "the reply is {} bytes and this transport carries {most}: ask for less at a \
                 time, or over TCP",
                bytes.len()
            );
            return self.fail(to, addr.strip_suffix(".reply").unwrap_or(addr), why);
        }
        match to {
            ClientId::Udp(addr_to) => {
                // A headless server has no UDP clients; dropped if so.
                if let Some(socket) = &self.socket
                    && let Err(e) = socket.send_to(&bytes, addr_to)
                {
                    warn!("failed to send {addr} to {addr_to}: {e}");
                }
            }
            ClientId::Tcp(id) => {
                // Length-prefixed reply on the originating connection; dropped
                // if it has since closed.
                if let Some(hub) = &self.tcp {
                    hub.reply(id, &bytes);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            ClientId::Ws(id) => {
                // Binary-message reply on the originating connection; dropped if
                // it has since closed.
                if let Some(hub) = &self.ws {
                    hub.reply(id, &bytes);
                }
            }
            // No WebSocket hub exists on wasm32; the variant is unreachable.
            #[cfg(target_arch = "wasm32")]
            ClientId::Ws(_) => {}
            // handed to the sink its program set, in this process
            ClientId::Local(tag) => {
                if let Some((_, sink)) = self.local_sinks.iter().find(|(t, _)| *t == tag) {
                    sink(&bytes);
                }
            }
            ClientId::Ring(peer) => {
                // Tagged for the peer that asked, so the embedder's demux hands
                // it to that client and not to whoever else shares the segment.
                if let Some(ipc) = &self.ipc {
                    let mut backlog = self.ring_backlog.borrow_mut();
                    backlog.send(|p, b| ipc.push(p, b), peer, bytes, late);
                }
            }
        }
    }
}

/// What becomes of a reply the ring has no room for.
#[derive(Clone, Copy, PartialEq)]
enum Late {
    /// It waits: an answer somebody asked for, and a piece of a recording's
    /// overview, which no later one repeats.
    Waits,
    /// It waits too, with less room of its own ([`MAX_RING_NOTICES`]): a
    /// notice, which nobody asked for and a client that does nothing for a
    /// while (a script at rest) does not read.
    Notice,
    /// It is dropped: a snapshot of a bus, which the next one replaces.
    Dropped,
}

/// The most the replies waiting for the ring may hold, in bytes: several times
/// the largest answer there is (the catalog of a few hundred plugins), and a
/// bound on what a client that stopped reading makes the server keep.
const MAX_RING_BACKLOG: usize = 64 * 1024 * 1024;

/// The most of them that may be notices, in bytes: tens of thousands of nodes
/// started and ended, and few enough to be read in a moment by a client that
/// comes back to its ring.
const MAX_RING_NOTICES: usize = 1024 * 1024;

/// **The replies a full ring has no room for yet.** The ring holds 64 KiB and
/// an answer of many replies -- a catalog, a tree, a saved state -- may be
/// larger than that, sent whole within one turn while the client cannot read,
/// and so may the notices of a graph made again: they wait here, in order, and
/// go as the client drains.
#[derive(Default)]
struct RingBacklog {
    /// Each with its peer, and whether it is a notice.
    waiting: std::collections::VecDeque<(u32, Vec<u8>, bool)>,
    /// The bytes of the answers waiting, and of the notices.
    answers: usize,
    notices: usize,
    /// How many were lost since the client last had read everything: said
    /// once, as it begins, and once more when the client reads again.
    lost: usize,
}

impl RingBacklog {
    /// Puts one reply in the ring by `push`, or behind the ones already
    /// waiting, as `late` says.
    fn send(&mut self, push: impl Fn(u32, &[u8]) -> bool, peer: u32, bytes: Vec<u8>, late: Late) {
        if self.waiting.is_empty() && push(peer, &bytes) {
            return;
        }
        let (held, most) = match late {
            Late::Waits => (&mut self.answers, MAX_RING_BACKLOG),
            Late::Notice => (&mut self.notices, MAX_RING_NOTICES),
            Late::Dropped => return,
        };
        if *held + bytes.len() > most {
            if self.lost == 0 {
                warn!("a client does not read its ring: what it is sent is lost until it does");
            }
            self.lost += 1;
            return;
        }
        *held += bytes.len();
        self.waiting.push_back((peer, bytes, late == Late::Notice));
    }

    /// How many answers wait: a notice left unread is no work of the server's.
    fn owed(&self) -> usize {
        self.waiting.iter().filter(|(.., notice)| !notice).count()
    }

    /// Puts what fits of the ones waiting.
    fn flush(&mut self, push: impl Fn(u32, &[u8]) -> bool) {
        while let Some((peer, bytes, notice)) = self.waiting.front() {
            if !push(*peer, bytes) {
                return;
            }
            match notice {
                true => self.notices -= bytes.len(),
                false => self.answers -= bytes.len(),
            }
            self.waiting.pop_front();
        }
        if self.lost > 0 {
            warn!(
                "the client reads its ring again: {} replies were lost",
                self.lost
            );
            self.lost = 0;
        }
    }
}

/// The most a UDP datagram carries, over IPv4.
const MAX_DATAGRAM: usize = 65_507;

/// The `/ugen_query.reply` argument vectors for a `/ugen_query`: the whole catalog
/// when `names` is empty, otherwise one per requested kind -- an unknown one
/// coming back with an empty rate set and no inputs, so a batch never fails
/// wholesale (the `/buffer_query` convention).
#[cfg(feature = "synth")]
fn ugen_infos(names: &[String]) -> Vec<Vec<OscType>> {
    if names.is_empty() {
        return crate::dsp::registry::all().map(ugen_info).collect();
    }
    names
        .iter()
        .map(|name| match crate::dsp::registry::lookup(name) {
            Some(d) => ugen_info(d),
            None => vec![
                OscType::String(name.clone()),
                OscType::Int(0),
                OscType::String(String::new()),
                OscType::String(String::new()),
                OscType::String(String::new()),
                OscType::String(String::new()),
                OscType::Int(0),
                OscType::String(String::new()),
                OscType::String(String::new()),
                OscType::Int(0),
            ],
        })
        .collect()
}

/// One `/ugen_query.reply` argument vector from a catalog descriptor.
///
/// Layout: `name, arity, defaultRate, rates, exec, bus, needsPath, opFamily,
/// spectral, numInputs` then per input `name, default`. `arity` is `-1` for a
/// variadic kind, whose named inputs are its fixed head only. The enum-valued
/// fields are lowercase names, `""` for the "not applicable" variant.
#[cfg(feature = "synth")]
fn ugen_info(d: &crate::dsp::registry::UGenDescriptor) -> Vec<OscType> {
    use crate::dsp::registry::{Arity, BusRole, ExecMode, OpFamily, SpectralRole};
    let rates: Vec<&str> = d.rates.iter().map(|r| r.as_str()).collect();
    let mut args = vec![
        OscType::String(d.name.into()),
        OscType::Int(match d.arity {
            Arity::Fixed(n) => n as i32,
            Arity::Variadic => -1,
        }),
        OscType::String(d.default_rate.as_str().into()),
        OscType::String(rates.join(",")),
        OscType::String(
            match d.exec {
                ExecMode::Normal => "normal",
                ExecMode::LocalIn => "local_in",
                ExecMode::LocalOut => "local_out",
                ExecMode::DemandDriver => "demand_driver",
                ExecMode::DoneQuery => "done_query",
                ExecMode::Spectral => "spectral",
            }
            .into(),
        ),
        OscType::String(
            match d.bus {
                BusRole::None => "",
                BusRole::Read | BusRole::ReadFeedback => "read",
                BusRole::Write => "write",
                BusRole::Replace | BusRole::ReadWrite => "read_write",
                BusRole::ReadControl => "read_control",
                BusRole::WriteControl => "write_control",
                BusRole::ReadControls => "read_controls",
            }
            .into(),
        ),
        OscType::Int(d.needs_path as i32),
        OscType::String(
            match d.op_family {
                None => "",
                Some(OpFamily::Unary) => "unary",
                Some(OpFamily::Binary) => "binary",
                Some(OpFamily::Map) => "map",
                Some(OpFamily::Draw) => "draw",
            }
            .into(),
        ),
        OscType::String(
            match d.spectral {
                SpectralRole::None => "",
                SpectralRole::Source => "source",
                SpectralRole::Trigger => "trigger",
                SpectralRole::Copy => "copy",
                SpectralRole::Filter => "filter",
                SpectralRole::Filter2 => "filter2",
                SpectralRole::Sink => "sink",
            }
            .into(),
        ),
        OscType::Int(d.inputs.len() as i32),
    ];
    for i in d.inputs {
        args.push(OscType::String(i.name.into()));
        args.push(OscType::Float(i.default));
    }
    args
}

impl OscServer {
    /// The server's current time as an OSC/NTP timetag, from its
    /// [`TimeSource`] (wall natively, the anchored sample axis headless).
    fn now_ntp(&self) -> OscTime {
        unix_to_ntp(self.unix_secs())
    }

    /// Seconds from now until the timetag fires. `None` is the OSC
    /// "immediately" tag (seconds 0, fractional 1 -- rosc keeps it verbatim).
    fn timetag_delta_secs(&self, t: OscTime) -> Option<f64> {
        timetag_unix(t).map(|target| target - self.unix_secs())
    }

    /// The device sample Unix instant `unix` falls on, through the line a
    /// device callback publishes (`server::device_epoch`) -- `None` when the
    /// server's time is the counter itself, or nothing publishes one.
    ///
    /// This, and not the counter read beside the wall clock, is what places a
    /// wall-clock timetag: the counter moves once per callback, so pairing it
    /// with *now* is off by however far into the callback the packet arrived,
    /// differently for every bundle.
    ///
    /// The time is exact, in samples: a bundle starts at the sample nearest
    /// it, and the fraction is its synths' subsample offset.
    fn device_time_at(&self, unix: f64) -> Option<f64> {
        if !matches!(self.clock, TimeSource::Wall { .. }) {
            return None;
        }
        let epoch = self.handle.device_epoch().get()?;
        let secs = (unix - epoch).max(0.0);
        Some(secs * self.handle.sample_rate as f64)
    }
}

/// How much work one pulled serving turn may do -- the ceiling
/// [`OscServer::step`] applies before handing the thread back to the audio
/// callback.
///
/// **Counted, not timed.** `Instant` panics on `wasm32-unknown-unknown`, the
/// target this exists for, so a turn is bounded in units of work rather than in
/// milliseconds; that is also what makes it assertable in a test rather than
/// dependent on the machine. What it bounds is how much a turn *starts*: one
/// oversized job is still one job, and making that cheap is a different piece
/// of work (a runner in another thread).
#[derive(Clone, Copy, Debug)]
pub struct ServeBudget {
    /// Ring packets decoded and handled per turn. A burst larger than this
    /// stays in the ring and is taken on the following turns, in order.
    pub ring_packets: usize,
    /// Buffer jobs (`/buffer_*`) started per turn when the runner is inline.
    pub nrt_jobs: usize,
    /// Frames a host should copy per staged-load chunk
    /// (`ClaustersHeadless::buffer_load_chunk`). Not enforced here -- the host
    /// owns the loop and this is the number to size it from; it lives with the
    /// others so a caller reads one budget rather than three conventions.
    pub install_frames: usize,
}

impl ServeBudget {
    /// No ceiling: what a turn did before there was a budget. The native
    /// [`OscServer::run`] loop always behaves this way.
    pub const UNLIMITED: Self = Self {
        ring_packets: usize::MAX,
        nrt_jobs: usize::MAX,
        install_frames: usize::MAX,
    };
}

impl Default for ServeBudget {
    /// The pulled server's default. Both numbers are provisional and meant to
    /// be replaced by measurement -- they are deliberately generous, since a
    /// ceiling that never binds costs nothing and one set too low turns a
    /// burst into latency.
    fn default() -> Self {
        Self {
            ring_packets: 256,
            nrt_jobs: 4,
            // A tenth of a second of stereo: measured at well under a tenth of
            // the render quantum, and large enough that a minute-long take is
            // some six hundred chunks rather than a hundred thousand.
            install_frames: 4_800,
        }
    }
}
