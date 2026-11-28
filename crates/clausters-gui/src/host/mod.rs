//! The GUI host: an OSC front with a widget command interpreter.
//!
//! `clausters-gui` is **two roles in one process**: a *GUI host* for the
//! language clients -- it owns the windows, the widgets and the GPU, and speaks
//! the `/gui_*` widget protocol -- and a *client of the audio server* -- it reads
//! buffers/buses/the node tree and sends control, exactly as the Python client
//! does. This module is the host proper: the widget [`Registry`], the typed tree
//! it holds, and the transport-agnostic command loop that interprets
//! `/gui_def`/`/gui_set`/`/gui_free`/`/gui_query`/`/gui_bind`/`/gui_load` and
//! answers with `/gui_info`/`/gui_event`/`/gui_closed`. Everything under it is
//! split along the platform seam (see the module groups below): a web-portable
//! core, and an I/O shell reached only through small traits.
//!
//! ## Why the host owns its transport
//!
//! The host does **not** extract or link the audio server's transport layer
//! (`crates/clausters-server/src/osc/{server,tcp,ws}.rs`): that code is tangled with the audio
//! `ServerState`, the engine wake and the IPC ring, so lifting it would drag
//! server concerns into this crate for no gain. Instead the host **links
//! `clausters-core`** -- a path dependency that pulls only `rosc` -- for the shared
//! OSC seam (the single [`clausters_core::osc::decode_packet`] door, plus
//! encode/bundle/message), and owns a **thin transport front** of its own
//! ([`transport`](native::transport)). The default build links no server code; only the optional
//! `standalone` feature pulls the full `clausters` crate, for the in-process
//! embedded server (`embed`).
//!
//! That front now carries UDP and TCP (`clausters_net::tcp`) together on one
//! port, plus an opt-in WebSocket leg (`clausters_net::ws`) -- all behind one
//! [`ClientId`] and reply seam, which is the seam's whole point: each carrier
//! was added without touching the protocol or this command loop, and the next
//! one should be too. The two stream carriers are the audio server's own crate,
//! which the browser build does not link.
//! The client leg ([`native::client::ServerLeg`]) reuses that same encode door, so the
//! gui talks to the audio server with one encoder, not a parallel one.

// The platform-agnostic core: the widget/protocol logic, web-portable (it
// compiles for `wasm32` unchanged). No sockets, no filesystem, no GPU bring-up --
// every such coupling lives behind a trait whose impl is in the native shell
// below.
//
// It is four families, and the grouping below is the second thing this file
// says after the platform seam: what the wire means, what draws, what a pass
// does, and the vocabulary all three read. A module stays flat here when the
// *whole host* reads it, and goes in a directory when only its own consumers
// do -- which is why `paint` and `metrics` are files while the models are a
// tree.

// The protocol and the tree it holds: the generic document, the ids, the typed
// schema the renderer reads, the leaves behind the trait, and the two places a
// widget's value can go instead of the script -- plus the voices the host plays
// on an element's behalf, which are its own and not the element's.
pub mod ack;
mod actions;
pub mod activity;
pub mod bind;
pub mod blink;
pub mod motion;
// The other way of a binding: what a bound widget writes, asked for and read
// back onto it.
pub(crate) mod panel;
pub mod readback;
// A `nodetree`'s tree, asked for and read back the same way in both fronts.
pub mod node_trees;
// What the host says to itself: one door for the platform log, in both builds,
// and the debug channel that also lands on a window's status bar. The status
// bar beside it is what the host says to the person at the window; this is the
// other half, and it compiles out of a release below the warning level.
pub mod diag;
pub mod disk;
// The host-wide clipboard: one typed document plus the bulk it names. Here
// rather than with the elements because it is nobody's -- one clipboard serves
// every field, roll and view of every window.
pub mod clipboard;
pub mod document;
pub mod elements;
pub mod guidef;
pub mod guistore;
// Which of a container's layered contents a hand is editing -- the one rule
// that decides between claimants over the same pixels, read by the drawing,
// the press and the wire alike.
// The vertical axis: the stack of bands a timeline view places its boxes on --
// a roll's semitone rows and a multitrack's lanes, which differ only in whether
// they are all the same height.
pub mod bands;
pub mod layers;
// One geometry for every box that lives on a time axis: a note in a roll and a
// clip on a lane are the same object with respect to editing and positioning,
// and the arithmetic is written here once.
pub mod play;
// What the multitrack is playing through: the instance, the handle tables and the
// allocators. Beside `play` and not under `document`, because what it holds is
// the server's -- nodes, buses, buffers -- and nodes are not the document.
pub mod instance;
// The node ids, buses and buffers this host allocates on its server, by the
// one policy every client allocates by, and the replies that give them back.
pub mod ids;
pub mod registry;
pub mod voices;
pub mod widget;

// The models: what a visual thing is shaped like, how it is drawn and where a
// click on that drawing lands. Read by the elements, never the reverse.
pub mod graphics;
// The structures a hand edits and the verbs over them, apart from what draws
// them: a box on a time axis, a note, a clip and a break-point. `graphics`
// beside it holds only what puts pixels down, and the three applications over
// the document share the structures rather than the pictures.
pub mod structures;

// The drawing vocabulary every widget and every pass names things in: one mesh
// primitive, one face, and the two role tables (no paint site names an RGBA, no
// layout site names a number).
pub mod keymap;

// Geometry and navigation: where a widget lands, and the axes several of them
// share.
pub mod layout;
pub mod ruler;
pub mod scroll;
pub mod timeline;

// The passes over that tree, and the read-only facts a frame hands them.
pub mod frame;
pub mod interact;
// Several windows in one surface: the panes of a dock.
pub mod dock;
pub mod status;
pub mod world;
// What opens over a window's tree, and the tree of entries a menu is.
pub mod chrome;
pub mod dates;
pub mod file_dialog;
pub mod files;
pub mod header;
pub mod menu;
pub mod menubar;
pub mod popup;
pub mod recent;
pub mod type_ahead;
// A window's picture as a file, for `/gui_capture`.
pub mod png;

// Where values and samples come from, on the agnostic side of the seam: the
// per-frame bus reads and the buffer-fetch conversation. Their I/O ends are in
// the shells below.
pub(crate) mod columns;
pub mod fetch;
pub mod live;
// The server's replies about buffers, read once for both fronts.
pub mod replies;
// The winit key both shells read, mapped once.
pub mod winit_keys;
// The pointer's shape both shells set, named once.
pub mod pointer;

// The host's own concerns, one module each: the counters a playhead reads, the
// protocol as it arrives, a definition and a free, a set, the answer to a
// gesture, and the takes the pictures draw.
mod answer;
mod apps;
mod picture;
mod quit;
pub use quit::DockClose;
#[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
mod audio_app;
#[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
mod audio_editor;
#[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
pub use audio_editor::EngineSaid;
/// **Where this process's applications' engine is served**, and the share of
/// its ids a client takes: what a program that runs a session beside its
/// host (clausters-editor) names to it, so the session plays on the engine
/// ([`GUI_ENGINE`]).
#[cfg(not(target_arch = "wasm32"))]
pub fn engine_for_clients() -> Option<(std::path::PathBuf, (u32, u32))> {
    let share = clausters_app_engine::CLIENT_SHARE;
    audio_editor::engine_segment_path().map(|path| (path, (share.index, share.of)))
}
mod clocks;
mod define;
mod dialogs;
#[cfg(test)]
mod monitor_tests;
mod scripted;
mod set;
pub mod sizes;
mod takes;
#[cfg(test)]
mod tests;
mod wire;

// Booting a persisted bundle over the wire -- the ordering/encoding half of the
// browser standalone path, platform-agnostic and natively unit-tested (the
// fetching half is page JS).
pub mod bundle;

// The native I/O shell, excluded from `wasm32`: the client leg, on-disk
// GuiDef persistence, the server fronts, the shared-memory segment and the
// samples behind it, the embedded server, the mapped files, the bulk loader
// and the typeface file. Each sits behind a trait the agnostic core names, and
// the browser fills the same seams over WebSocket and fetch.
#[cfg(not(target_arch = "wasm32"))]
pub mod native;

// The shared pointer-gesture state machine (no winit, no web-sys): both the
// native windowed front and the browser front drive it, so every editing
// gesture behaves identically on either platform by construction.
pub mod gestures;

// Live MIDI input, from the bytes of a message to the elements that read
// them. The device is each front's -- a virtual port on the desktop, Web MIDI
// in a page -- and everything after it is here, once.
#[cfg(feature = "midi")]
pub mod midi;

// The windowed host (winit + wgpu) is native-only; the wasm build swaps it for
// the `<canvas>` surface in [`web`]. Both drive the shared [`frame`] render.
#[cfg(not(target_arch = "wasm32"))]
pub mod gui;

// The browser entry point: a `<canvas>` WebGPU surface with async GPU bring-up,
// rendering through the same `frame` path the native front uses, driven over a
// WebSocket or the in-page binding surface. wasm-only.
#[cfg(target_arch = "wasm32")]
pub mod web;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use clausters_core::osc::{OscMessage, OscPacket, OscType};

use crate::host::world::HeadClocks;
use serde_json::Value;

pub use activity::{GUI_ACTIVITY, GUI_ACTIVITY_REPLY};
pub use bind::Binding;
pub use clocks::HeadClock;
pub use guidef::GuiNode;
#[cfg(not(target_arch = "wasm32"))]
pub use native::client::ServerLeg;
pub use registry::Registry;
pub(crate) use takes::{buffer_views, span_to_read_back, stream_report};
pub use widget::{Widget, WidgetKind};
pub use wire::captured;

/// Where a request reached the host and where its replies go. The `/gui_*`
/// *encoding* is transport-independent, so client identity is too: every
/// carrier is a variant here, and a new one is added without the protocol
/// dispatch changing. It lives in the agnostic core, not in any one front, so
/// that dispatch names it on every platform.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ClientId {
    /// A UDP datagram source (the native server front).
    Udp(SocketAddr),
    /// A TCP connection on the native server front, by connection id --
    /// length-prefixed frames, replies routed back on the same connection.
    Tcp(u64),
    /// A WebSocket connection on the native server front (`--ws`), by
    /// connection id -- one OSC packet per binary message, replies routed back
    /// on the same connection. The browser's carrier into a native host.
    Ws(u64),
    /// The browser's in-page binding surface (the wasm front feeds OSC packets
    /// in and drains events out through it; there is no socket address), by
    /// the page's number for the client: `0` the page's own script, any other
    /// a client the page linked to the host from another realm or module (a
    /// session's worker, an application of the page's), so a reply reaches
    /// the client that asked and an event the client whose window it is.
    Web(u32),
    /// **An application in the host's own process**, linked to it natively
    /// (`gui::run_local`): the editor's application, which speaks the protocol
    /// a script speaks, with no socket between the two.
    Local,
}

impl std::fmt::Display for ClientId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientId::Udp(addr) => write!(f, "{addr}"),
            ClientId::Tcp(id) => write!(f, "tcp client {id}"),
            ClientId::Ws(id) => write!(f, "ws client {id}"),
            ClientId::Web(0) => write!(f, "web"),
            ClientId::Web(peer) => write!(f, "web client {peer}"),
            ClientId::Local => write!(f, "local application"),
        }
    }
}

/// A source of live control-bus values for the meter/scope views (see
/// [`BusSource`] below) -- kept near the other platform seams.
///
/// Where the host's client leg points: a UDP audio server (the normal case), an
/// in-process embedded server (standalone, the `standalone` feature), or a
/// browser WebSocket to a `--ws` server (wasm). All speak the same OSC through
/// the one encode door, so the host forwards bound-widget values and queries the
/// same way regardless of which is behind the link. The link is a concrete enum
/// (its reply path differs per carrier); the protocol logic reaches it only
/// through [`Transport::send`]/[`ServerLink::send`], so a new carrier plugs in
/// behind the same seam as one more cfg-gated variant.
pub enum ServerLink {
    /// A UDP audio server (the `--server host:port` leg).
    #[cfg(not(target_arch = "wasm32"))]
    Udp(ServerLeg),
    /// An in-process server linked directly from the `clausters` crate
    /// (standalone boot; the `standalone` feature).
    #[cfg(feature = "standalone")]
    Embed(native::embed::EmbedServer),
    /// An in-process **on-demand session**: the same server with no audio
    /// device, which performs the editing verbs and owns the samples. What an
    /// editor sends its allocations, its edits and its renders to, while the
    /// sound goes to a player that is another process entirely.
    #[cfg(feature = "standalone")]
    Session(native::embed::EmbedSession),
    /// **The applications' engine, in this process** (`/gui_server engine`):
    /// what a script on the engine plays is what the host's bound widgets
    /// and queries reach, handed to the engine's server by call
    /// ([`clausters_app_engine::AppEngine::serve_local`]), its replies given
    /// back through the sink the link was made with.
    #[cfg(not(target_arch = "wasm32"))]
    Engine(EngineLink),
    /// A browser WebSocket to a `--ws` audio server (the only carrier a browser
    /// can open to a separate process). Bound widgets forward through it.
    #[cfg(target_arch = "wasm32")]
    Ws(web::WsServerLink),
    /// The in-page engine (the AudioWorklet backend): outbound OSC handed to a
    /// page-registered callback, which forwards it to the worklet; replies come
    /// back through `GuiBridge::server_reply`. No process, no socket.
    #[cfg(target_arch = "wasm32")]
    Page(web::PageServerLink),
}

/// The tag the host is the applications' engine's client in the process by
/// ([`ServerLink::Engine`]), beside a script on the engine's ring.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const ENGINE_TAG: u32 = 1;

/// **The host's link to the applications' engine** in its own process
/// ([`ServerLink::Engine`]).
#[cfg(not(target_arch = "wasm32"))]
pub struct EngineLink {
    engine: std::sync::Arc<std::sync::Mutex<clausters_app_engine::AppEngine>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl EngineLink {
    /// Hands one message to the engine's server, as its client tagged
    /// [`ENGINE_TAG`].
    fn send(&self, msg: OscMessage) -> std::io::Result<()> {
        let bytes = clausters_core::osc::encode(&OscPacket::Message(msg))
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
        let mut engine = self
            .engine
            .lock()
            .map_err(|_| std::io::Error::other("the engine's lock is poisoned"))?;
        engine.serve_local(&bytes, ENGINE_TAG);
        Ok(())
    }
}

impl ServerLink {
    /// Sends one OSC message to the server (a UDP datagram, the embed ring, or a
    /// browser WebSocket binary frame).
    pub fn send(&self, msg: OscMessage) -> std::io::Result<()> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            ServerLink::Udp(leg) => leg.send(msg),
            #[cfg(feature = "standalone")]
            ServerLink::Embed(srv) => {
                let bytes = clausters_core::osc::encode(&OscPacket::Message(msg)).map_err(|e| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string())
                })?;
                if srv.send(&bytes) {
                    Ok(())
                } else {
                    Err(std::io::Error::other("embed command ring full"))
                }
            }
            #[cfg(feature = "standalone")]
            ServerLink::Session(session) => {
                let bytes = clausters_core::osc::encode(&OscPacket::Message(msg)).map_err(|e| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string())
                })?;
                if session.send(&bytes) {
                    Ok(())
                } else {
                    Err(std::io::Error::other("session command ring full"))
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            ServerLink::Engine(link) => link.send(msg),
            #[cfg(target_arch = "wasm32")]
            ServerLink::Ws(link) => link.send(msg),
            #[cfg(target_arch = "wasm32")]
            ServerLink::Page(link) => link.send(msg),
        }
    }

    /// The UDP socket of a `Udp` link, for the background reply thread; `None`
    /// for the embed link, whose replies are polled in the event loop instead.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn udp_socket(&self) -> Option<std::sync::Arc<std::net::UdpSocket>> {
        match self {
            ServerLink::Udp(leg) => Some(leg.socket()),
            #[cfg(feature = "standalone")]
            ServerLink::Embed(_) | ServerLink::Session(_) => None,
            ServerLink::Engine(_) => None,
        }
    }

    /// The embedded server behind this link, if any (the front polls its replies).
    #[cfg(feature = "standalone")]
    pub fn embed(&self) -> Option<&native::embed::EmbedServer> {
        match self {
            ServerLink::Embed(srv) => Some(srv),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    /// The in-process session behind this link, if any -- polled for replies
    /// exactly as the embedded server is.
    #[cfg(feature = "standalone")]
    pub fn session(&self) -> Option<&native::embed::EmbedSession> {
        match self {
            ServerLink::Session(session) => Some(session),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }
}

/// The host's outbound link to the audio server (the third topology leg): send
/// one OSC message. The native carriers are UDP ([`ServerLeg`]) and the embedded
/// ring ([`ServerLink`]); a browser WebSocket carrier plugs in behind this same
/// trait in the web milestones. The protocol logic ([`Host::forward`] and the
/// buffer/node-tree queries) sends through this seam, so it never names a
/// concrete transport.
pub trait Transport: Send {
    /// Sends one OSC message to the audio server.
    fn send(&self, msg: OscMessage) -> std::io::Result<()>;
}

// The native carriers are `Send`; the browser `Ws` link wraps a non-`Send`
// `web_sys::WebSocket`, but it never crosses a thread (the browser is
// single-threaded) and the host reaches it through the inherent
// [`ServerLink::send`], so the `Transport` seam is only needed/implemented
// natively.
#[cfg(not(target_arch = "wasm32"))]
impl Transport for ServerLink {
    fn send(&self, msg: OscMessage) -> std::io::Result<()> {
        ServerLink::send(self, msg)
    }
}

/// On-disk (or otherwise persisted) GuiDefs: named-GuiDef auto-save and the
/// `/gui_load` path. The native filesystem store (`native::store::GuiStore`)
/// implements it, and so does the page's (`web::store::PageStore`), held in
/// memory and written through to the page's storage, whose calls answer
/// with promises where this trait answers at once. Behind the trait so the
/// protocol dispatch saves and loads without naming either.
pub trait DefStore: Send {
    /// Persists GuiDef `id` (its verbatim tree JSON) under `name`.
    fn save(&self, name: &str, id: i32, tree_json: &[u8]) -> std::io::Result<()>;
    /// Loads the GuiDef saved under `name`: its id and tree JSON, ready to replay
    /// as a `/gui_def`.
    fn load(&self, name: &str) -> std::io::Result<(i32, Vec<u8>)>;
}

/// Resolves a waveform/plot widget's **local** bulk resource (its `path` or
/// prebuilt `cache`) to ready data, off the OSC path (the bulk-data rule).
/// The native loader ([`native::bulk::MmapLoader`]) maps the file read-only; a browser
/// fetches the same reference over the network in a later milestone. The seam
/// returns platform-agnostic data ([`WaveformData`]/samples) so the GPU views
/// are built the same way on either platform.
///
/// [`WaveformData`]: crate::waveform::WaveformData
pub trait BulkLoader {
    /// Resolves a waveform's local resource: a prebuilt peak-pyramid `cache`
    /// (used directly, no raw samples), or a raw-`f32` `path` de-interleaved to
    /// channel 0 of `channels` whose pyramid is built at `base_bucket`. `None`
    /// on an unsupported platform or an I/O/format error (already logged).
    fn waveform(
        &self,
        cache: Option<&Path>,
        path: Option<&Path>,
        channels: usize,
        base_bucket: usize,
    ) -> Option<crate::waveform::WaveformData>;

    /// Resolves a plot's local `path` of raw `f32` to its samples, kept
    /// interleaved (`channels` only trims a trailing partial frame -- the plot
    /// draws every channel). `None` on an unsupported platform or an I/O error.
    fn plot_samples(&self, path: &Path, channels: usize) -> Option<std::sync::Arc<[f32]>>;

    /// Reads a local `path` of raw little-endian `f32` into its de-interleaved
    /// channels (all of them) -- the spectrogram's row source; each channel is
    /// analyzed separately. `None` on an unsupported platform or an I/O error.
    fn raw_channels(&self, path: &Path, channels: usize) -> Option<Vec<Vec<f32>>>;

    /// The raw bytes of a local resource (a prebuilt STFT cache the
    /// spectrogram parses with `Stft::from_bytes`). `None` on an unsupported
    /// platform or an I/O error.
    fn file_bytes(&self, path: &Path) -> Option<Vec<u8>>;
}

/// **The antialiasing a host draws with when nobody says**: four samples to
/// the pixel, the usual smoothing. The chrome is hairlines on the pixel grid,
/// which a sample count leaves as they are; what it smooths is everything
/// that is not -- a curve of an engraved page, a symbol's outline, a trace, a
/// cord -- and those were stepped. A GPU that does not offer the count for
/// the surface's format draws with one, and says so.
pub const DEFAULT_MSAA: u32 = 4;

/// Where the host's **typeface** comes from -- the fifth platform seam, and the
/// one that only exists when the crate was built with a rasterizer (the
/// `font-atlas` feature).
///
/// A face is bytes, and every platform has its own way of reaching them: a
/// native host maps a file the command line names (`native::fontfile::FontFile`), a
/// client hands bytes over (`/gui_font`). Above the seam neither is named:
/// the host asks for bytes ([`Host::load_face`]) and every window draws with
/// them. With none named a shell draws with the face the crate carries
/// ([`Host::load_default_face`]).
///
/// Answering `None` is ordinary, not an error: the face in use keeps drawing,
/// and under every face the bitmap is the floor this crate always draws on.
#[cfg(feature = "font-atlas")]
pub trait FontSource {
    /// The bytes of the face to draw with (TrueType/OpenType), or `None` where
    /// this platform has none to offer.
    fn face(&self) -> Option<Vec<u8>>;
}

/// A source of live control-bus values for the meter/scope views. Implemented by
/// the shared-memory segment ([`native::shm::SharedSegment`]) on Unix; the trait lets the
/// windowed front hold the source without platform `cfg`s and read a bus each
/// frame with no OSC traffic.
pub trait BusSource: Send + Sync {
    /// The current value of control bus `index` (`0.0` if out of range).
    fn control(&self, index: usize) -> f32;

    /// Fills `out` with the newest raw samples of **audio bus** `bus` (newest
    /// last), returning `false` when this source has none for it -- the
    /// default. Where those samples physically live is this source's business:
    /// the shared-memory segment looks the bus up in the server's directory
    /// and reads that ring lock-free, the browser reads its `/bus_tapStream.reply` store.
    /// Above here, a bus is the only thing anyone names.
    fn read_bus(&self, _bus: i32, _out: &mut [f32]) -> bool {
        false
    }

    /// [`read_bus`](Self::read_bus), plus **where the window ends in the bus's
    /// own stream** -- the count of samples the engine has ever written to it.
    ///
    /// The newest window alone cannot be retained: two ticks read overlapping
    /// windows, and how much they overlap depends on the frame rate, so
    /// appending them would stretch or compress the history. The position is
    /// what makes the append exact -- a retainer keeps the last one it saw and
    /// takes only the samples past it. `None` where the source has no window
    /// for the bus, or carries no position (nothing is retained then, rather
    /// than something wrong being retained).
    fn read_bus_at(&self, _bus: i32, _out: &mut [f32]) -> Option<u64> {
        None
    }

    /// The largest window this source can serve in **one** read (0 = it does
    /// not say). A reader asking for more than this gets nothing back, which is
    /// silence that looks exactly like a bus nobody is writing -- so a retaining
    /// read sizes itself by this rather than by a duration it picked.
    fn window_limit(&self) -> usize {
        0
    }

    /// Audio bus `bus`'s published level -- the peak of the engine's last
    /// block, held with a decay -- or `0.0` where this source has none. What a
    /// meter draws; it needs no recording, so it costs no tap.
    fn level(&self, _bus: i32) -> f32 {
        0.0
    }

    /// The server's sample rate when this source knows it (`0.0` otherwise);
    /// sizes the oscilloscope windows (`window_ms` -> samples).
    fn sample_rate(&self) -> f64 {
        0.0
    }

    /// The engine's sample clock (samples processed since boot) when this
    /// source carries it (`0.0` otherwise). Drives the timeline playhead with
    /// zero messages natively; the browser polls `/clock_query` instead.
    fn sample_clock(&self) -> f64 {
        0.0
    }

    /// Transport `transport`'s **position**, in samples, when this source
    /// carries it (`0.0` otherwise).
    ///
    /// The other counter a playhead can be drawn from, and the one an editor
    /// wants: it holds while the transport is stopped, jumps wherever a locate
    /// puts it and wraps at a loop's end, all in the engine. Natively it is a
    /// field of the shared segment; the browser polls `/transport_query`.
    /// Which of the two a view draws is [`Host::head_clock_of`], read once a
    /// frame in [`Host::head_clocks`].
    fn transport_position(&self, transport: usize) -> f64 {
        let _ = transport;
        0.0
    }

    /// Transport `transport`'s clock, position and pass, read together, when
    /// this source publishes them (`None` otherwise: the default).
    ///
    /// What a play cursor is carried on by between readings
    /// ([`Host::head_clocks`]): the clock, which only ever advances, and the
    /// pass, which says where the position wraps and stops. A source that has
    /// only the position carries that, and draws a loop shorter than its
    /// readings running past its end.
    fn transport_reading(
        &self,
        transport: usize,
    ) -> Option<clausters_core::transport_pass::TransportReading> {
        let _ = transport;
        None
    }
}

// The `/gui_*` vocabulary (canonical tables in crates/clausters-gui/PLAN.md).
pub const GUI_DEF: &str = "/gui_def";
pub const GUI_SET: &str = "/gui_set";
pub const GUI_FREE: &str = "/gui_free";
pub const GUI_QUERY: &str = "/gui_query";
/// `/gui_ack <seq> <docVersion> [<source> <generation>...] [<reason>]` -- the
/// owner's answer to the edits this host emitted.
///
/// The reply `/gui_event` never had. Everything else the host asks has one
/// (`/gui_query` -> `/gui_info`), and without this an edit the owner refused or
/// transformed was indistinguishable from one it took: the host went on drawing
/// what the hand did, forever.
///
/// It is a verb rather than a property because it is scoped to the
/// **conversation** and not to the tree -- `seq` is per client, so two clients
/// driving one window would collide on a single prop -- and because it does not
/// round-trip, which is what a property has to do here. It rides in the same
/// bundle as the value pushes it accompanies, after them, and it is sent
/// **always**, including when nothing changed: that is exactly what a refusal
/// is.
pub const GUI_ACK: &str = "/gui_ack";
pub const GUI_BIND: &str = "/gui_bind";
pub const GUI_LOAD: &str = "/gui_load";
/// `/gui_font <blob>` -- the typeface every window draws text with, handed over
/// after launch.
///
/// A face is bytes on both fronts -- a native host maps a file, a page fetches a
/// URL -- so *reaching* them is the platform's and *when they may be handed
/// over* is not. Without this verb the browser could change its face at runtime
/// through the raw binding and a window could only take one at launch
/// (`--font`), which is a wasm export growing surface the protocol never had.
///
/// It carries no id: a face is a property of the **host**, not of a window (the
/// size table never followed the typeface), which is also what makes a late
/// hand-over safe -- nothing relayouts, every open window simply redraws.
pub const GUI_FONT: &str = "/gui_font";
/// `/gui_theme <json>` -- the colors this **host** draws its chrome from, handed
/// over after launch.
///
/// The same partial `{"role": "#rrggbb[aa]"}` table a container's `theme` prop
/// takes, scoped to the host instead of to a subtree: the base every theme
/// group is resolved over. It carries no id for that reason -- a look is a
/// property of the host, exactly as a typeface is.
///
/// Without it the browser front could re-theme at runtime through the raw
/// binding while a native one could only take a table at launch (`--theme
/// file.toml`, `[gui.theme]`), which is a wasm export growing surface the
/// protocol never had -- the case `/gui_font` already answered once.
pub const GUI_THEME: &str = "/gui_theme";
/// `/gui_metrics <json>` -- the sizes this **host** lays out with, handed over
/// after launch.
///
/// The theme's counterpart for lengths: a partial `{"role": number}` table over
/// the metrics every widget reads its paddings, strips and hit slop from, with
/// the reserved `scale` key regenerating the whole set at a density. Same
/// reasoning, same shape, same absence before this verb.
pub const GUI_METRICS: &str = "/gui_metrics";
/// `/gui_keys <json>` -- which chord performs which verb in this **host**,
/// handed over after launch.
///
/// The key table's third level, after the config's `[gui.keys]` and a
/// `--keys <file>`: a partial `{"verb": "chord" | ["chord", ...]}` object
/// overlaying the table, `[]` unbinding a verb. A page has no file, so this is
/// how a tab sets its keys -- and how a script gives its application's verbs
/// a key without the user editing anything.
pub const GUI_KEYS: &str = "/gui_keys";
/// `/gui_motion <0|1>` -- whether what opens over a window in this **host**
/// comes in ([`motion`]): a list, a tip, a hover card and a dialog fading
/// in and growing over a tenth of a second, or appearing at once.
///
/// A host-wide verb for the reason the others are: a native host says it at
/// launch (`--no-motion`, `[gui] motion`) and a page could not say it at
/// all. On by default.
pub const GUI_MOTION: &str = "/gui_motion";
/// `/gui_headClock <"device"|"transport">` -- which of the engine's counters every
/// playhead in this **host** is drawn from.
///
/// The third of the host-wide verbs, and here for the reason the other two
/// are: a native host could say it at launch (`--clock`) and a page could not
/// say it at all, so a script driving a multitrack had no way to ask for the
/// only counter that means anything to an editor.
///
/// `device` is the sample clock, which never stops -- what a host watching a
/// live server wants, since its meters, scopes and taps are all on that axis.
/// `transport` is the transport's **position**: it holds while it is
/// stopped, jumps wherever `/transport_locate` puts it and wraps at a loop's
/// end, all in the engine. A window drawing it needs no anchor of its own
/// (`playhead_at` of `0`) and no message per frame, which is what lets a client
/// hand playback to the transport and stop computing time.
pub const GUI_CLOCK: &str = "/gui_headClock";
/// `/gui_verb <window> <verb>` -- perform a verb on a window, as its key, its
/// menu entry or its tool would.
///
/// **The window's verbs are an API, and this is its door.** A key, a menu
/// entry and a tool all end in the one dispatch the gesture machine has --
/// offered to the focused element, the window's `main` view, the window, and
/// the window's owner -- and this reaches the same dispatch with no pointer,
/// the hand being nowhere on the window: what a tool does. So a verb a script
/// asks for does exactly what the same verb from the window does, and a verb
/// added to the table is reachable from here without touching the protocol.
/// What the verb edits reaches the owner as the same `/gui_event` the window
/// would send, so the answer arrives the way a gesture's does.
pub const GUI_VERB: &str = "/gui_verb";
/// `/gui_capture <window> <path>` -- write the window's picture to `path` as
/// a PNG, and answer [`GUI_CAPTURED`] once the file is whole.
///
/// **The picture is the screen's, by construction**: the frame is drawn with
/// the one `frame::render` the window is drawn with, into a texture of the
/// window's size rather than into its surface, and read back. A capture path
/// of its own would be a second picture to keep in agreement with the first.
/// The frame is a whole one whatever the window last drew, and the live
/// layers in it -- a meter, a playhead -- are where they are at the moment
/// the capture is handled.
///
/// It is drawn after everything the host has received before it, so a
/// script that asked for a verb and then for a picture gets the picture of
/// the verb done -- as far as the host is concerned. An edit that goes to the
/// window's owner comes back as corrections, and waiting for those is the
/// client's: its `capture` waits until the turns it has outstanding are
/// answered before it asks.
///
/// A **path** means what it means to every verb that takes one: a path on the
/// disk natively, relative to the host's working directory unless absolute,
/// and a path in the page's own storage in a tab.
pub const GUI_CAPTURE: &str = "/gui_capture";
/// `/gui_pointer <window> <kind> <x> <y> [mods]` -- a hand played to a
/// window: a press, a move or a release of the primary button at `(x, y)`,
/// handed to the window's gesture machine as the front's own pointer input
/// is -- the same press, drag and release a mouse reaches, so a scripted drag
/// *is* the drag.
///
/// `kind` is `"press"`, `"move"` or `"release"`; a move with the button
/// pressed drags and one without hovers, exactly as the pointer's do. The
/// point is in the window's **device pixels** -- the pixels of its
/// framebuffer, which are a capture's ([`GUI_CAPTURE`]) -- so a script finds
/// what to point at in the picture and points there. `mods` names the
/// modifiers held for that one event, `+`-separated (`"shift"`,
/// `"ctrl+alt"`); none are held otherwise, whatever the keyboard holds.
pub const GUI_POINTER: &str = "/gui_pointer";
/// `/gui_keypress <window> <key> [mods]`: a key pressed on a window, handed to
/// its one keyboard dispatch as the front's own keyboard hands it: the
/// popup layer, the focus ring, the focused element, then the key table and
/// the verb it names.
///
/// `key` is spelled as a key table spells it: one character (`"a"`,
/// `"?"`), or a named key (`"space"`, `"Enter"`, `"Backspace"`, `"Delete"`,
/// `"Left"`, `"Home"`, `"Escape"`, `"Tab"`, `"F5"`). `mods` names the
/// modifiers held for that one press, as [`GUI_POINTER`]'s do. A letter is
/// what the keyboard would give: upper case under Shift alone, lower case
/// under Ctrl or Alt, as written otherwise.
pub const GUI_KEYPRESS: &str = "/gui_keypress";
/// `/gui_text <window> <text>`: text typed into a window, each character
/// pressed in turn with no modifier held, as the front types what an input
/// method or a compose sequence committed. A newline is Enter and a tab is
/// Tab; any other control character makes the whole text refused.
pub const GUI_TEXT: &str = "/gui_text";
/// `/gui_clipboard <json> [blob...]` -- an owner puts a document on the
/// host-wide clipboard: what a copy over a view it copies for left there (a
/// span of a take copied on the server, named by the buffer it is in).
/// `json` is the typed clipboard document and the blobs are the payloads it
/// names, as a paste carries them.
pub const GUI_CLIPBOARD: &str = "/gui_clipboard";
/// `/gui_captured <window> <path> [reason]` -- the answer to a
/// [`GUI_CAPTURE`]: the file is whole, or, with a reason, it was not written.
pub const GUI_CAPTURED: &str = "/gui_captured";
pub const GUI_INFO: &str = "/gui_info";
pub const GUI_EVENT: &str = "/gui_event";
pub const GUI_CLOSED: &str = "/gui_closed";
/// `/gui_app_open <seq> <app> <json>`: **open an application this host
/// owns**. `app` names which (`"audio"`, the audio editor) and `json` its
/// options (`{"path", "title"}`). Answered by [`GUI_APP_REPLY`] with the
/// window it opened in, `{"ok": {"window": id}}`, which is the handle every
/// later call names. The window is the host's: its gestures are answered
/// here and reach no client, and the client that opened it is told
/// [`GUI_CLOSED`] when it goes.
pub const GUI_APP_OPEN: &str = "/gui_app_open";
/// `/gui_engine <seq>`: **the applications' engine, as a client reaches it**.
/// Answered by [`GUI_APP_REPLY`] with the file of the segment the engine is
/// served at and the share of its ids a client allocates from,
/// `{"ok": {"shm": path, "share": [index, of]}}`, or why there is none. A
/// host on a display opens the engine as it starts; a headless one opens it
/// here, and answers once it is open.
pub const GUI_ENGINE: &str = "/gui_engine";
/// `/gui_app_call <seq> <window> <json>`: **one call to the application
/// open in `window`**, the door a client is the application's handler
/// through: `{"member": {"verb", ...}}` asks its editor something or sets
/// something on it and is answered at once; `{"do": {"verb", ...}}` is one
/// of its actions (a save, a reverse), carried to its end and answered
/// when it ends, renders and all; `{"query": name}` reads its state
/// (`transport`, `actions`, and `history`: the undo order of the file in
/// focus).
/// Answered by [`GUI_APP_REPLY`].
pub const GUI_APP_CALL: &str = "/gui_app_call";
/// `/gui_app_changed <window> <version>`: **what a multitrack window holds
/// moved by a hand**, told the client that opened it: a gesture, a verb or
/// a step in the window, or in a roll opened from it, moved the editing
/// context to `version`. A client that keeps a copy of the multitrack
/// brings it to the window's; one that reads the window at every read has
/// nothing to do. Its own calls are not told: it already knows them.
pub const GUI_APP_CHANGED: &str = "/gui_app_changed";
/// `/gui_app_released <window> <json>`: **a multitrack window let go of
/// the session it was opened over**, told the client that opened it: the
/// hand opened another, made a new one or closed it, and `json` is what the
/// window left it as, in the shape a [`GUI_APP_OPEN`] `snapshot` takes. The
/// client's handler holds that from then on and is done with the window,
/// which goes on as the host's own: its [`GUI_CLOSED`] carries nothing.
pub const GUI_APP_RELEASED: &str = "/gui_app_released";
/// `/gui_app_reply <seq> <json>`: the answer to a [`GUI_APP_OPEN`] or a
/// [`GUI_APP_CALL`] with the same `seq`: `{"ok": value}`, or
/// `{"error": {"type", "message"}}` with the kind the application raised
/// (`value`, `command`, `runtime`).
pub const GUI_APP_REPLY: &str = "/gui_app_reply";
/// `/gui_dock <seq> <json>`: **one call to the dock** ([`dock::call`]):
/// its layout read (`{"verb": "layout"}`) or put back (`restore`), a pane
/// shown, moved among another's tabs or beside it (`select`, `join`,
/// `split`), a hand on its surface (`pointer`) or its picture (`capture`).
/// Answered by [`GUI_DOCK_REPLY`]; a host with no dock answers an error.
pub const GUI_DOCK: &str = "/gui_dock";
/// `/gui_dock_reply <seq> <json>`: the answer to a [`GUI_DOCK`] with the
/// same `seq`: `{"ok": state}`, the dock as it stands after the call, or
/// `{"error": {"type", "message"}}`.
pub const GUI_DOCK_REPLY: &str = "/gui_dock_reply";
/// `/gui_dock_quit <json>`: **what the client that quits the application
/// does of the quit** (`{"verb": "own_quit"}` on [`GUI_DOCK`]), once the
/// host's question is answered: `{"do": "save"}` saves its own documents
/// and answers `{"verb": "saved", "saved": bool}`; `{"do": "quit"}` ends
/// the application, as its own end needs ([`quit`]).
pub const GUI_DOCK_QUIT: &str = "/gui_dock_quit";
/// `/gui_dock_unsaved <json>`: **what the applications this host holds
/// would lose**, told to the client that quits the application when it says
/// so and whenever it changes: `{"unsaved": [{"window", "title"}...]}`, the
/// documents whose window is their only holder and holds unsaved work.
pub const GUI_DOCK_UNSAVED: &str = "/gui_dock_unsaved";
/// `/gui_server <host:port> [shm] [i/of]`: **points a running host at an
/// audio server** -- its client leg, the shared segment it maps (an empty
/// string for none) and its share of the server's ids -- what `--server`,
/// `--shm` and `--id-share` give a host at boot. How a session attaches to a
/// host it did not boot (an editor's) and wires it to its own server. The
/// address `engine` names the applications' engine in the host's own
/// process ([`GUI_ENGINE`]): a session playing on it points the host there,
/// and the host is then the engine's client in its process, its segment
/// mapped for the buses.
pub const GUI_SERVER: &str = "/gui_server";

/// What handling a packet asks the host's *front* to do, beyond mutating the
/// host's own state. The protocol logic stays transport- and GPU-agnostic and
/// *returns* these, so the caller decides how to act: the windowed front opens
/// and closes OS windows and sends replies; the headless front opens the same
/// windows offscreen and never shows them, or -- with no adapter at all --
/// sends replies and logs the window effects. That keeps the logic
/// unit-testable without a socket or a GPU.
#[derive(Debug)]
pub enum HostEffect {
    /// Send this message back to the requesting client.
    Reply(OscMessage),
    /// Send this message to client `to`: an answer that comes later than the
    /// packet that asked for it (an application's call answered when its
    /// render lands), or a word to whoever opened a window the host owns.
    Send { to: ClientId, msg: OscMessage },
    /// **An event the host made itself for window `def_id`**, sent as a
    /// gesture's is: to whoever the window's events go to. A file dialog's
    /// report is one.
    Emit { def_id: i32, message: OscMessage },
    /// Open the window for the GuiDef rooted at this id -- **or bring the one it
    /// already has up to this tree**, which is what most of these are: a
    /// redefine is how a structural edit reaches a window, and destroying the
    /// window to answer one is not a redraw. A front rebuilds the def's own
    /// state and keeps the shell.
    OpenWindow(i32),
    /// Close the window for the GuiDef rooted at this id, if any.
    CloseWindow(i32),
    /// **Bring the window rooted at this id to the front**: a document
    /// asked to be opened again is the window that already holds it.
    Raise(i32),
    /// **The title of the window rooted at this id was set** (its `title`
    /// prop, or what a dock shows of it on its tab: `modified`, `closable`,
    /// `dock_tip`): the front writes it where the window shows one -- a
    /// desktop window's title bar, a page's canvas label, a dock's tab.
    Retitle(i32),
    /// A live `/gui_set` changed a widget in the window rooted at this id; the
    /// front should repaint it (the typed tree is already updated in place).
    Redraw(i32),
    /// A set wrote only what a widget draws on its **live layer**
    /// ([`Element::live_prop`](widget::Element::live_prop)) in the window
    /// rooted at this id: the front may keep the window's picture and draw
    /// its live layers again. A reading written many times a second -- a
    /// clock's text -- costs its own triangles and not the window's.
    RedrawLive(i32),
    /// `/gui_verb` asked for `verb` on the window rooted at `window`: the
    /// front performs it through the gesture machine with that window's
    /// context, as a tool would, and carries out what it does.
    Perform { window: i32, verb: String },
    /// `/gui_server` named the audio server the host is a client of, at
    /// `addr`, with the segment `shm` to map: the front opens the leg and
    /// reads its replies, and maps the segment where it can.
    Server { addr: String, shm: Option<String> },
    /// `/gui_pointer` played a hand to the window rooted at `window`: the
    /// front puts its pointer at `(x, y)` with `mods` held and hands the
    /// window's gesture machine the `kind` of event its own input would.
    Pointer {
        window: i32,
        kind: PointerKind,
        x: f64,
        y: f64,
        mods: PointerMods,
    },
    /// `/gui_keypress` or `/gui_text` pressed keys on the window rooted at
    /// `window`: the front holds `mods` for them and hands each, in turn, to
    /// the window's one keyboard dispatch, as its own keyboard would.
    Keys {
        window: i32,
        keys: Vec<widget::element::Key>,
        mods: PointerMods,
    },
    /// `/gui_capture` asked for the picture of the window rooted at `window`
    /// at `path`: the front draws a whole frame of it offscreen, writes the
    /// PNG and answers [`GUI_CAPTURED`] to the client that asked.
    Capture { window: i32, path: String },
    /// `/gui_dock` called the dock: the front, which holds it, carries the
    /// call out and answers [`GUI_DOCK_REPLY`] to the client that asked.
    Dock { seq: i32, call: dock::call::Call },
    /// **The dock's window closes as [`Host::dock_close`] decided**: each
    /// pane as its own close, or every window at once, the application
    /// quitting.
    DockClose(DockClose),
}

/// What a scripted pointer event is ([`GUI_POINTER`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKind {
    /// The primary button goes down.
    Press,
    /// The pointer moves: a drag step with the button down, a hover without.
    Move,
    /// The primary button comes up.
    Release,
}

impl PointerKind {
    /// The kind a [`GUI_POINTER`] names, or `None` for a word it does not.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "press" => Some(Self::Press),
            "move" => Some(Self::Move),
            "release" => Some(Self::Release),
            _ => None,
        }
    }
}

/// The modifiers held for one scripted pointer event ([`GUI_POINTER`]) or
/// key ([`GUI_KEYPRESS`]):
/// the three the gesture machine reads. `ctrl` is the host's command key,
/// as a key table's `Ctrl` is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerMods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl PointerMods {
    /// Reads `"shift+ctrl"`-style names; an empty string holds none, and a
    /// name it does not know is `Err` with that name.
    pub fn parse(names: &str) -> Result<Self, String> {
        let mut mods = Self::default();
        for name in names.split('+').map(str::trim).filter(|n| !n.is_empty()) {
            match name.to_ascii_lowercase().as_str() {
                "shift" => mods.shift = true,
                "ctrl" | "cmd" | "command" => mods.ctrl = true,
                "alt" | "option" => mods.alt = true,
                _ => return Err(name.to_string()),
            }
        }
        Ok(mods)
    }
}

/// The widget-protocol interpreter (transport- and GPU-agnostic). See
/// [`handle_packet`](Self::handle_packet) and [`HostEffect`].
pub struct Host {
    registry: Registry,
    /// Typed widget trees for window-rooted defs, by def id -- the renderable
    /// documents the windowed front builds windows from. Non-window roots live
    /// only in the generic registry.
    window_defs: HashMap<i32, Widget>,
    /// The application whose menu the dock's bar showed last
    /// ([`Host::show_menus`]): kept while the keyboard is elsewhere.
    menu_chosen: Option<i32>,
    /// The audio buses the host has asked the audio server to record, so the
    /// sample views can read them. Kept as a set and re-diffed whenever the
    /// documents change: the host is the one that turns "this scope watches
    /// bus 4" into the server's `/bus_tap`, which is why no client -- and no
    /// widget -- ever names a recording ring.
    watched_buses: Vec<i32>,
    /// The `/buffer_stream` subscription this host currently holds, as
    /// `(buffers, bucket)` -- empty for none.
    ///
    /// One subscription covers every view of every window (the server keeps one
    /// per client and replaces it on each call), so what is kept here is the
    /// last thing asked for, and a resync that would ask for the same thing
    /// sends nothing.
    buffer_stream: (Vec<i32>, usize),
    /// The audio-server client leg (the third topology leg). Present when the
    /// host was started with a `--server` target or, in standalone mode, an
    /// embedded server; [`forward`](Self::forward) sends bound-widget values
    /// through it.
    server: Option<ServerLink>,
    /// The server that **makes sound**, when it is not the one that holds the
    /// samples.
    ///
    /// In an editor's arrangement they are two processes on purpose: the
    /// on-demand session owns the document's takes and computes, the RT server
    /// holds the machine's input and output and can be killed and restarted
    /// without the samples moving. Playing, sounding a key, the transport and
    /// the bus taps go here; allocation, the editing verbs and the renders go
    /// to [`Self::server`]. With nothing attached here the two are one server
    /// and everything takes the leg it always took.
    player: Option<ServerLink>,
    /// The **samples** the host can reach without asking for it: the takes of
    /// a shared segment, mapped read/write.
    ///
    /// Present when the host was pointed at a segment whose samples it may
    /// touch -- its own session's, or an external server's `--shm` path. With
    /// it a take is drawn from memory rather than fetched, and a stroke is a
    /// store rather than a `/buffer_setRangeChannel`; without it both go over
    /// the wire exactly as they always have, which is what every remote client
    /// and every page keeps doing.
    #[cfg(unix)]
    shared_buffers: Option<native::mapped::SharedBuffers>,
    /// **The lists of segments over files the windows draw**, by take key:
    /// what the disk link was last told each key names (`disk`).
    lists: HashMap<i32, Arc<disk::List>>,
    /// The next take key to give a list, counting down.
    next_list_key: i32,
    /// **Take keys whose list changed** since a front last asked: what is on
    /// its way about them was asked of the list before, and goes
    /// ([`Host::take_relisted`]).
    relisted: Vec<i32>,
    /// Where a list's questions go: the host's own answerer, behind the
    /// front's carrier. `None` until a front gives one.
    disk: Option<Box<dyn disk::DiskLink>>,
    /// Widget id -> the audio-server destination its value forwards to
    /// (`/gui_bind`). A bound widget bypasses the script: its value goes
    /// straight to the audio server instead of emitting a `/gui_event`.
    bindings: HashMap<i32, Binding>,
    /// The nodes a read-back binding reads that the server has said are there
    /// ([`readback`]).
    read_live: std::collections::HashSet<i32>,
    /// The undo orders of the windows whose `history` prop asks for one,
    /// by window id ([`panel`]).
    panels: HashMap<i32, panel::Panel>,
    /// The verbatim `/gui_def` JSON per def id -- the source of truth for
    /// persistence (a GuiDef with a `name` is saved as-is) and for replaying a
    /// `/gui_load`.
    def_json: HashMap<i32, Vec<u8>>,
    /// The GuiDef store, when persistence is configured (the native filesystem
    /// store). Enables auto-persist of named GuiDefs and `/gui_load`. Held behind
    /// [`DefStore`] so the dispatch never names the filesystem store.
    store: Option<Box<dyn DefStore>>,
    /// The shared timeline navigation groups of the linked editor views: one
    /// horizontal view + selection + playhead per group, referenced by member
    /// widgets (see [`timeline`]).
    timelines: timeline::TimelineGroups,
    /// The live host-managed piano voices, per widget id: one `(pitch, node)`
    /// entry per held key of a `piano` in voice mode. The press sends the
    /// `/synth_new`, the release the `gate 0`; the def frees the node itself,
    /// and its id comes back on the `/node_end` that says so.
    voices: HashMap<i32, Vec<(i32, i32)>>,
    /// **The ids this host allocates on the server it plays through** -- every
    /// node, control bus, buffer and transport it takes, by the one policy
    /// every client allocates by ([`ids`]).
    ids: clausters_core::ids::IdSpaces,
    /// **The ids of the widgets this host opens for itself** -- a roll over a
    /// sequence of the session it owns, a bundle it mounts -- in a window of
    /// their own past the one its clients allocate from
    /// (`clausters_core::widgetids::HOST_BASE`), so they never answer to a
    /// number a client attached to this host defines.
    widget_ids: clausters_core::widgetids::WidgetIds,
    /// The drawer this host names its own widgets as, in that table.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    drawer: i64,
    /// **The take monitor's nodes** -- the audio editor's playback, the one
    /// every endpoint holds ([`clausters_editing::audio_playback`]), on the
    /// monitor's own transport, allocated from [`Host::ids`] when it first
    /// plays.
    monitor: clausters_editing::audio_playback::AudioEditorPlayback,
    /// The engine's sample rate, from `/server_query.reply`; `0.0` until it
    /// answers.
    server_rate: f64,
    /// The take the **monitor** plays, while it plays (see [`play`]). One take
    /// at a time, so this is one entry and not a list.
    playing: Option<play::Monitor>,
    /// Whether the monitor **loops** (`L`), and what it has heard of the
    /// transport's rolling state -- how an end the engine reached on its own is
    /// told from a stop this host sent ([`play::Follow`]).
    follow: play::Follow,
    /// **What the multitrack is playing through** -- the instance, the handle tables
    /// and the allocators a standalone host keeps as any other endpoint does
    /// ([`instance`]).
    instance: instance::Playing,
    /// Whether this host **drives the server's transport** -- whether it is the
    /// one that gave the session its server.
    ///
    /// It is what separates a host that owns its playback from one that is a
    /// guest on somebody else's server: a script owns its own transport, and a
    /// sweep in a window it happens to be drawing is not a request to seek it.
    /// Set by whoever gives this host a server to govern; false everywhere
    /// else, and every `/transport_*` this host would send is read off it.
    owns_transport: bool,
    /// **What the host has emitted and not heard back about**, plus the stamps
    /// it issues (see [`ack`]). Behind a `RefCell` because stamping happens
    /// where an edit is *produced* -- deep inside the gesture machine, which
    /// holds the tree immutably at that point -- and a second implementation at
    /// the two fronts is exactly what the one-gesture-machine rule forbids.
    pub outbox: std::cell::RefCell<ack::Outbox>,
    /// **What each window has said**: the status bar's lines, per def id (see
    /// [`status`]). Behind a `RefCell` for the reason
    /// [`outbox`](Self::outbox) is -- a line is written where an edit is
    /// *produced*, with the tree borrowed immutably -- and beside it because
    /// they are fed by the same two events: an edit going out, and the
    /// acknowledgement coming back.
    status: std::cell::RefCell<HashMap<i32, status::Status>>,
    /// **What is open over each window**: the lists and the tip of the popup
    /// layer, per def id (see [`popup`]). The host's and not an element's,
    /// because a menu bar and a context menu have no element to live in.
    popups: HashMap<i32, popup::Popups>,
    /// **Where each pane's popups may go**, in its own pixels, set by the
    /// front that docks it ([`Dock::popup_area`](dock::Dock::popup_area)): the
    /// whole dock. A window with none places them in its own content area,
    /// and draws them into its own picture.
    popup_areas: HashMap<i32, clausters_gui_draw::rect::Rect>,
    /// **The dialog up in each window** and what had the keyboard before it
    /// came up, so it is given back as the dialog goes ([`dialogs`]).
    dialogs_up: HashMap<i32, dialogs::Up>,
    /// **Each pane's header band**, as the front that docks it measures it
    /// ([`Dock::band`](dock::Dock::band)): under its panel's bar, with the
    /// room the bar keeps at each end. A window with none and a header has
    /// a band of its own ([`header::place`]).
    header_bands: HashMap<i32, dock::Band>,
    /// **The windows whose owner was asked to close them and has not answered
    /// since** ([`close_request`](Self::close_request)): a second request
    /// while one is unanswered closes the window, so an owner that stopped
    /// answering cannot keep it open. Anything an owner sends answers.
    close_asked: std::collections::HashSet<i32>,
    /// **The windows that depend on another**, by the window they depend on:
    /// an application opened from inside another -- a roll from the
    /// multitrack -- is the outer one's, and closes when it closes
    /// ([`depend`](Self::depend)).
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    dependents: HashMap<i32, Vec<i32>>,
    /// **The server's node trees a `nodetree` draws**, by group, as last
    /// read ([`node_trees`]).
    node_trees: HashMap<i32, graphics::nodetree::NodeTree>,
    /// **The audio editor this host owns**, with the engine it plays on:
    /// opened by [`Host::open_audio`], its windows answered here.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    audio: Option<audio_editor::AudioHost>,
    /// **What the applications' engine said to the host's program's
    /// clients**, until it takes it ([`Host::take_engine_said`]).
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    engine_said: Vec<audio_editor::EngineSaid>,
    /// What wakes the front's loop when an application's thread has said
    /// something ([`Host::set_app_wake`]).
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    app_wake: audio_app::WakeSlot,
    /// **What a window's meters and play cursors read** where it is not the
    /// segment of the server this host is attached to: an application's
    /// window reads the engine the application holds.
    window_sources: HashMap<i32, Arc<dyn BusSource>>,
    /// The host's color roles -- one look per host, every paint site reads it
    /// (see [`theme`](clausters_gui_draw::theme)).
    pub theme: clausters_gui_draw::theme::Theme,
    /// The host's size roles in **logical** pixels -- one density per host, the
    /// table the config declares (see [`metrics`](clausters_gui_draw::metrics)). A window paints with its
    /// own resolution of it, from [`metrics_for`](Self::metrics_for), so
    /// changing this table once windows exist means calling
    /// [`refresh_metrics`](Self::refresh_metrics) after it.
    pub metrics: clausters_gui_draw::metrics::Metrics,
    /// The host's key table -- which chord performs which verb, one per host
    /// like the theme (see [`keymap`]). Read by the one key dispatch both
    /// fronts call, and by a menu showing an entry's chord.
    pub keys: keymap::Keymap,
    /// The host-wide clipboard: one per host, shared by every window, typed
    /// (text, notes, clips, samples) and reaching the platform's own where a
    /// front attaches one ([`clipboard`]). On the host rather than in a front
    /// so every gesture reaches it -- a key, a menu's pick, the middle button.
    pub clipboard: clipboard::Clip,
    /// The antialiasing every window this host opens is drawn with: the MSAA
    /// sample count of its render pass ([`DEFAULT_MSAA`] unless told
    /// otherwise; `1` = none). Like
    /// [`theme`](Self::theme) and [`metrics`](Self::metrics) it is one setting
    /// per host that the *shell* consumes -- a window reads it when its GPU
    /// comes up, and a window already open keeps the pass it was built with,
    /// since every pipeline in a pass agrees on the count.
    pub msaa: u32,
    /// **The device pixels to a logical one of a window drawn and never
    /// shown** (a headless host): `1` unless told otherwise, since there is
    /// no display to measure, and `2` to check what a display at twice the
    /// density draws.
    pub headless_scale: f32,
    /// **Whether the windows open as panes of one dock** (`--dock`):
    /// one window of the platform, or one canvas, holding every window the
    /// host opens side by side ([`dock`]), instead of a window of the
    /// platform each. One setting per host that the shell consumes, as
    /// [`msaa`](Self::msaa) is.
    pub dock: bool,
    /// **The client that quits the application**, told [`GUI_DOCK_QUIT`]
    /// when the dock's window is closed ([`quit`]).
    quitter: Option<ClientId>,
    /// A quit under way ([`Host::dock_close`]).
    quit: Option<quit::Quitting>,
    /// **What the applications would lose**, as they last said it: each
    /// document's window and title.
    at_risk: Vec<(i32, String)>,
    /// **What the client that quits the application would lose**, as it
    /// declared it: its documents' titles.
    declared: Vec<String>,
    /// The host's own question before a quit, while it is up: the window
    /// it stands in, and its widgets.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    question: Option<(i32, clausters_apps::closing::Ids)>,
    /// **What the dock's window opens as**: its title and its size in
    /// logical pixels -- an application's name and the size it was left at,
    /// where an application set them, and the host's own otherwise.
    pub dock_opens: Option<(String, (u32, u32))>,
    /// **The sizes windows were last left at**, by their `remember` key
    /// ([`sizes`]). The native shell points it at its file; elsewhere it
    /// remembers for as long as the host runs.
    pub sizes: sizes::Sizes,
    /// **Where the dock's window opens on the screen**: its outer corner,
    /// in the screen's pixels, as a dock's state answered it (`position`)
    /// -- the place an application left it at. A desktop that does not let
    /// a window place itself puts it where it puts any.
    pub dock_at: Option<(i32, i32)>,
    /// **How much recorded audio a picture waits for** before it re-reads
    /// its summary, in seconds (`--follow-block`, default `0` -- every frame).
    ///
    /// A recording announces nothing: the host reads the buffer's write
    /// frontier and re-summarizes what appeared. That work is the **block's**,
    /// not the take's -- the summary of a span touches the buckets over it and
    /// their parents -- so following at the frame is what the picture should
    /// do, and does. The number is here for the case where it should not: a
    /// bigger block is cheaper and choppier, and neither the sound nor a
    /// playhead over it reads this.
    ///
    /// It was one second, and the second was paying for a **copy**. A slot
    /// holds the pyramid it draws, so a refresh could not write in place and
    /// copied the whole take first -- a cost that does not shrink with the
    /// block, which is why the block had to grow instead. The slot gives the
    /// samples back before the write now
    /// ([`crate::waveform::WaveformView::release_data`]), so what a step costs
    /// is the step.
    pub follow_block: f64,
    /// The resolved (physical) metrics of each window, by def id -- this table
    /// at that window's `ui_scale`. Written when a shell reports a scale
    /// ([`set_ui_scale`](Self::set_ui_scale)), which is the only side that may
    /// know one: the core never reads a platform API. Absent = scale 1.
    resolved_metrics: HashMap<i32, clausters_gui_draw::metrics::Metrics>,
    /// The widget currently receiving keystrokes, as `(def_id, widget_id)` --
    /// **one focus per host**, not one per window, because there is one
    /// keyboard.
    ///
    /// A press on a widget that accepts focus moves it there; a press elsewhere
    /// (or freeing the widget) clears it, and Tab walks the window's ring. While
    /// set, a key goes to that widget's
    /// [`Element::key`](widget::Element::key) and only falls through to the
    /// key table when the element does not answer it.
    focused: Option<(i32, i32)>,
    /// The caret's pace and when the hand last moved it ([`blink`]).
    blink: blink::Blink,
    /// **Whether what opens over a window comes in** ([`motion`]): the
    /// host's, on by default.
    motion: bool,
    /// Where each window's parts came in ([`motion::Entrance`]).
    entrances: HashMap<i32, motion::Entrance>,
    /// **Whether the focus is shown with its ring** (focus-visible): only
    /// after the keyboard moved it (Tab), never after a press -- a press
    /// says where the hand is already looking, so a ring there is noise
    /// around whatever was clicked, a code editor's whole panel included.
    focus_visible: bool,
    /// The counter a playhead is drawn from where nothing names one: the
    /// launch-time `--clock`. See [`HeadClock`].
    head_clock: HeadClock,
    /// The counters named on the wire ([`GUI_CLOCK`]), by window or widget id.
    /// A widget draws from its own entry or its nearest ancestor's
    /// ([`Host::head_clocks`]); an entry goes when its widget is freed.
    head_clocks: HashMap<i32, HeadClock>,
    /// What each window's playheads read on the last frame tick that found
    /// them moved ([`Host::playheads_moved`]).
    drawn_clocks: HashMap<i32, world::HeadClocks>,
    /// **Each counter's last block, and the line drawn from it**, so a
    /// rolling one is carried between the blocks that publish it
    /// ([`clocks::Glide`]). Interior, because a reading is taken through
    /// `&self` by every front and by the tick alike.
    /// Keyed by the source read and the counter, since two engines number
    /// their transports each from its own.
    glides: std::cell::RefCell<HashMap<(usize, HeadClock), clocks::Glide>>,
    /// **What this host did on its own and a front still has to carry out**:
    /// a window it opened in answer to a gesture -- the roll a double click on
    /// a box of notes asks for. Drained by the front ([`Host::take_effects`]),
    /// which is the side that can make a window.
    pending_effects: Vec<HostEffect>,
    /// **The file dialogs this host presents**, by their element's id
    /// ([`file_dialog`]).
    file_dialogs: std::collections::BTreeMap<i32, file_dialog::Presented>,
    /// **What was used recently**: the files opened and saved and the
    /// folders chosen, which every application's Open Recent and every file
    /// dialog's places offer ([`recent`]).
    recent: recent::Shared,
    /// **A script's steps on each window an application holds**, released
    /// one at a time as the application answers ([`scripted`]).
    // never read in a build with no applications, which queues nothing
    #[cfg_attr(
        not(any(not(target_arch = "wasm32"), feature = "apps")),
        allow(dead_code)
    )]
    scripted: scripted::Scripted,
    /// What each window costs and why, and the transports as the server
    /// last pushed them ([`activity`]).
    activity: activity::Activities,
}

impl Default for Host {
    fn default() -> Self {
        Self::new()
    }
}

impl Host {
    pub fn new() -> Self {
        let mut widget_ids = clausters_core::widgetids::WidgetIds::new(
            clausters_core::widgetids::HOST_BASE,
            clausters_core::widgetids::HOST_CAPACITY,
        );
        // Reserve the same owner in every build, including a renderer that
        // cannot open application windows of its own.
        let drawer = widget_ids.owner();
        #[cfg(all(target_arch = "wasm32", not(feature = "apps")))]
        let _ = drawer;
        Self {
            registry: Registry::new(),
            head_clock: HeadClock::default(),
            head_clocks: HashMap::new(),
            drawn_clocks: HashMap::new(),
            glides: std::cell::RefCell::new(HashMap::new()),
            window_defs: HashMap::new(),
            menu_chosen: None,
            watched_buses: Vec::new(),
            buffer_stream: (Vec::new(), 0),
            server: None,
            player: None,
            #[cfg(unix)]
            shared_buffers: None,
            lists: HashMap::new(),
            next_list_key: disk::FIRST_LIST_KEY,
            relisted: Vec::new(),
            disk: None,
            bindings: HashMap::new(),
            read_live: Default::default(),
            panels: HashMap::new(),
            def_json: HashMap::new(),
            store: None,
            timelines: timeline::TimelineGroups::default(),
            voices: HashMap::new(),
            ids: clausters_core::ids::IdSpaces::new(
                clausters_core::ids::ServerShape::DEFAULT,
                clausters_core::ids::IdShare::WHOLE,
            ),
            widget_ids,
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            drawer,
            monitor: clausters_editing::audio_playback::AudioEditorPlayback::new(
                clausters_editing::apply::Endpoint::default(),
            ),
            server_rate: 0.0,
            playing: None,
            follow: play::Follow::default(),
            instance: instance::Playing::default(),
            owns_transport: false,
            outbox: Default::default(),
            status: Default::default(),
            popups: HashMap::new(),
            popup_areas: HashMap::new(),
            dialogs_up: HashMap::new(),
            header_bands: HashMap::new(),
            close_asked: Default::default(),
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            dependents: HashMap::new(),
            node_trees: HashMap::new(),
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            audio: None,
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            engine_said: Vec::new(),
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            app_wake: Default::default(),
            window_sources: HashMap::new(),
            theme: clausters_gui_draw::theme::Theme::default(),
            metrics: clausters_gui_draw::metrics::Metrics::default(),
            keys: keymap::Keymap::default(),
            clipboard: clipboard::Clip::default(),
            msaa: DEFAULT_MSAA,
            headless_scale: 1.0,
            dock: false,
            quitter: None,
            quit: None,
            at_risk: Vec::new(),
            declared: Vec::new(),
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            question: None,
            dock_opens: None,
            sizes: sizes::Sizes::default(),
            dock_at: None,
            follow_block: 0.0,
            resolved_metrics: HashMap::new(),
            focused: None,
            blink: blink::Blink::default(),
            motion: true,
            entrances: HashMap::new(),
            focus_visible: false,
            pending_effects: Vec::new(),
            file_dialogs: Default::default(),
            recent: Default::default(),
            scripted: Default::default(),
            activity: Default::default(),
        }
    }

    /// **The effects this host produced on its own** since the last call -- a
    /// window opened in answer to a gesture -- for the front to carry out as
    /// it carries out those of a packet. The applications this host owns take
    /// their turn first ([`Host::tick_audio`]): a run whose render landed is
    /// carried on, and what it left the window is among the effects.
    pub fn take_effects(&mut self) -> Vec<HostEffect> {
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        self.tick_audio();
        std::mem::take(&mut self.pending_effects)
    }

    /// **The bus source window `def_id` reads**, where it is not the
    /// segment of the server this host is attached to: an application's
    /// window reads the engine the application holds.
    pub fn source_of(&self, def_id: i32) -> Option<Arc<dyn BusSource>> {
        self.window_sources.get(&def_id).cloned()
    }

    /// Whether [`Self::take_effects`] has anything to hand over.
    pub fn has_effects(&self) -> bool {
        !self.pending_effects.is_empty()
    }

    /// The widget currently holding the keyboard focus, as `(def_id,
    /// widget_id)`.
    pub fn focused(&self) -> Option<(i32, i32)> {
        self.focused
    }

    /// The widget whose focus ring window `def_id` draws: the focused one,
    /// when the keyboard moved the focus there (see `focus_visible`).
    pub fn focus_ring(&self, def_id: i32) -> Option<i32> {
        self.focused
            .filter(|(d, _)| self.focus_visible && *d == def_id)
            .map(|(_, id)| id)
    }

    /// Says how the focus last moved: by the keyboard (`true`, the ring
    /// shows) or by a press (`false`).
    pub(crate) fn set_focus_visible(&mut self, visible: bool) {
        self.focus_visible = visible;
    }

    /// Whether a ring shows now: something is focused, by the keyboard.
    pub(crate) fn focus_ring_shown(&self) -> bool {
        self.focus_visible && self.focused.is_some()
    }

    /// Whether the focus in `def_id` is on a widget that **takes typed text**
    /// ([`WidgetKind::takes_text`]).
    ///
    /// One question, asked by one caller: the browser shell, which must move
    /// the keyboard to a hidden editable element while a field is being typed
    /// into and give it back to the canvas otherwise. The native front needs
    /// none of this -- winit composes for it -- so the answer lives here rather
    /// than in either shell.
    pub fn focus_takes_text(&self, def_id: i32) -> bool {
        self.focused
            .filter(|(def, _)| *def == def_id)
            .and_then(|(_, id)| self.window_def(def_id)?.find(id))
            .is_some_and(|w| w.kind.takes_text())
    }

    /// Moves the focus to `widget_id` in window `def_id`, replacing whatever
    /// held it. Returns the def id that lost it, when another window did (so the
    /// front repaints that one too).
    pub fn focus(&mut self, def_id: i32, widget_id: i32) -> Option<i32> {
        let previous = self.focused.replace((def_id, widget_id));
        if let Some((def, _)) = previous.filter(|p| *p != (def_id, widget_id)) {
            // A run of keys, or a field's typing, is over as the keys leave.
            self.panel_close(def);
        }
        previous.map(|(d, _)| d).filter(|d| *d != def_id)
    }

    /// Clears the focus, returning the def id that held it (so the front can
    /// repaint it without its ring) when there was one.
    pub fn clear_focus(&mut self) -> Option<i32> {
        let def = self.focused.take().map(|(def_id, _)| def_id);
        if let Some(def) = def {
            self.panel_close(def);
        }
        def
    }

    /// Attaches the audio-server client leg (host -> audio server) over UDP.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_server(mut self, server: ServerLeg) -> Self {
        self.server = Some(ServerLink::Udp(server));
        self
    }

    /// Attaches an arbitrary server link (UDP or, for standalone, an embedded
    /// server).
    pub fn with_server_link(mut self, link: ServerLink) -> Self {
        self.server = Some(link);
        self
    }

    /// Attaches (or replaces) the server link in place -- for a front that learns
    /// its audio server after construction (the browser connecting a WebSocket
    /// leg on demand).
    pub fn set_server_link(&mut self, link: ServerLink) {
        self.server = Some(link);
    }

    /// Points the host at the **samples** of a shared segment: from here a
    /// take is drawn from the mapped region and a stroke is stored into it,
    /// with nothing sent either way.
    ///
    /// The host must be entitled to write it, which in this design means it is
    /// the owner of the document those takes belong to (its own session's
    /// samples, or a server it was explicitly pointed at). A host that is a
    /// guest on somebody else's document keeps sending intents and waiting for
    /// the acknowledgement -- that machinery answers *may I*, and this changes
    /// only how the samples get there.
    #[cfg(unix)]
    pub fn set_shared_buffers(&mut self, samples: native::mapped::SharedBuffers) {
        self.shared_buffers = Some(samples);
    }

    /// The mapped samples, when the host has any.
    #[cfg(unix)]
    pub fn shared_buffers(&self) -> Option<&native::mapped::SharedBuffers> {
        self.shared_buffers.as_ref()
    }

    /// Attaches the server that makes sound, when it is a different one from
    /// the server that holds the samples (see the `player` field).
    pub fn set_player_link(&mut self, link: ServerLink) {
        self.player = Some(link);
    }

    /// The player, only when one was attached apart from the server leg -- the
    /// link whose replies a front reads on its own.
    pub fn player_link(&self) -> Option<&ServerLink> {
        self.player.as_ref()
    }

    /// The link everything audible goes out of: the player when one was
    /// attached, otherwise the ordinary server leg.
    pub fn player(&self) -> Option<&ServerLink> {
        self.player.as_ref().or(self.server.as_ref())
    }

    /// Attaches the GuiDef store (named GuiDefs auto-persist; `/gui_load` reads
    /// from it).
    pub fn with_store<S: DefStore + 'static>(mut self, store: S) -> Self {
        self.store_defs(store);
        self
    }

    /// [`with_store`](Self::with_store), on a host already made.
    pub fn store_defs<S: DefStore + 'static>(&mut self, store: S) {
        self.store = Some(Box::new(store));
    }

    /// **Keeps what was used recently in `keep`** -- the data directory's
    /// file natively, the page's storage in a tab -- read from it now and
    /// written to it on every change ([`recent`]). A host made without it
    /// keeps the list for as long as it runs.
    pub fn keep_recent(&mut self, keep: Box<dyn recent::Keep>) {
        if let Ok(mut held) = self.recent.lock() {
            *held = recent::Recent::kept(keep);
        }
    }

    /// **`path` used**: first among the files used recently, or with
    /// `folder` among the folders.
    pub fn used(&self, path: &str, folder: bool) {
        if let Ok(mut held) = self.recent.lock() {
            held.used(path, folder);
        }
    }

    /// Loads the typeface `source` offers, if it offers one and the rasterizer
    /// reads it -- returning whether text now draws through the glyph atlas.
    ///
    /// It is the host that asks, and it asks **once**: a face is a property of
    /// the build (one `--font`, one fetched URL), not of a window, so every
    /// window that opens afterwards draws with it and no size table changes.
    /// A refusal is silent to the drawing code -- the bitmap face keeps
    /// drawing -- and the caller logs it.
    #[cfg(feature = "font-atlas")]
    pub fn load_face(&mut self, source: &dyn FontSource) -> bool {
        source
            .face()
            .is_some_and(|bytes| clausters_gui_draw::font::atlas::set_face(&bytes))
    }

    /// **Draws text with the face the crate carries**
    /// ([`clausters_gui_draw::font::atlas::EMBEDDED`]): what a shell does as it starts, before a
    /// command line, a config or a client names another. The core does not do
    /// it for itself -- a host is made in a hundred tests that measure the
    /// bitmap's grid -- so it is one call of each front.
    #[cfg(feature = "font-atlas")]
    pub fn load_default_face(&mut self) -> bool {
        clausters_gui_draw::font::atlas::set_embedded()
    }

    /// The GuiDef store, if persistence was configured.
    pub fn store(&self) -> Option<&dyn DefStore> {
        self.store.as_deref()
    }

    /// The ids of the currently-defined window GuiDefs -- for the standalone
    /// front to open a pre-loaded def on resume, and for a pass that has to
    /// visit every tree (a broadcast the host is a consumer of rather than the
    /// addressee of).
    pub fn window_def_ids(&self) -> Vec<i32> {
        self.window_defs.keys().copied().collect()
    }

    /// The size table window `def_id` lays out and paints with: this host's
    /// logical [`metrics`](Self::metrics) resolved to that window's physical
    /// pixels. Every layout, paint and hit-test site of a window reads *this*
    /// one, never the logical table -- a document can sit on a HiDPI screen
    /// while another sits on an ordinary one.
    pub fn metrics_for(&self, def_id: i32) -> &clausters_gui_draw::metrics::Metrics {
        self.resolved_metrics.get(&def_id).unwrap_or(&self.metrics)
    }

    /// Records window `def_id`'s **UI scale** and resolves its size table once,
    /// returning whether anything changed (so a shell can relayout and repaint
    /// only when it did).
    ///
    /// The scale is the shell's to write and the core's to obey: natively it is
    /// winit's `scale_factor` (re-armed on `ScaleFactorChanged`), in the browser
    /// the page's `devicePixelRatio` -- a platform reading this core may not
    /// make, which is exactly why it arrives through this door.
    pub fn set_ui_scale(&mut self, def_id: i32, ui_scale: f32) -> bool {
        let next = self.metrics.resolved(ui_scale);
        if self.metrics_for(def_id) == &next {
            return false;
        }
        self.resolved_metrics.insert(def_id, next);
        true
    }

    /// Window `def_id`'s UI scale (1.0 until a shell reports one).
    pub fn ui_scale(&self, def_id: i32) -> f32 {
        self.metrics_for(def_id).ui_scale
    }

    /// Re-resolves every window's size table after the logical one changed (a
    /// `[gui.metrics]` overlay, the browser's `metrics(json)`): each window
    /// keeps its own scale and gets the new roles.
    pub fn refresh_metrics(&mut self) {
        let scales: Vec<(i32, f32)> = self
            .resolved_metrics
            .iter()
            .map(|(id, m)| (*id, m.ui_scale))
            .collect();
        for (id, scale) in scales {
            self.resolved_metrics
                .insert(id, self.metrics.resolved(scale));
        }
    }

    /// The audio-server client link, if one was attached (`--server` or the
    /// standalone embed). The windowed front uses it to query and fetch buffers,
    /// and to forward bound-widget values.
    pub fn server(&self) -> Option<&ServerLink> {
        self.server.as_ref()
    }

    /// Read access to the widget tree (for tests and introspection).
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// The typed window document for def `id`, if it is a window-rooted def the
    /// front should render. The single source of truth: the windowed front
    /// renders and hit-tests from it, and live `/gui_set`s mutate it in place
    /// (see [`window_def_mut`](Self::window_def_mut)).
    pub fn window_def(&self, id: i32) -> Option<&Widget> {
        self.window_defs.get(&id)
    }

    /// **The title window `id` shows**: its `title` prop, which its owner
    /// sets as the work it holds moves, or the host's name for it.
    /// **The dock page window `id` asks to open on** (its `dock_page`).
    pub fn window_dock_page(&self, id: i32) -> Option<String> {
        match &self.window_def(id)?.kind {
            WidgetKind::Window { dock_page, .. } => dock_page.clone(),
            _ => None,
        }
    }

    /// **The dock edge window `id` stands along** (its `dock_edge`), with
    /// the height it declares, in logical pixels.
    pub fn window_dock_edge(&self, id: i32) -> Option<(dock::Edge, u32)> {
        match &self.window_def(id)?.kind {
            WidgetKind::Window {
                dock_edge: Some(edge),
                height,
                ..
            } => Some((*edge, *height)),
            _ => None,
        }
    }

    /// Whether window `id` is a document its panel shows as a tab even
    /// alone (its `dock_tab`).
    pub fn window_dock_tab(&self, id: i32) -> bool {
        self.window_def(id)
            .is_some_and(|tree| matches!(tree.kind, WidgetKind::Window { dock_tab: true, .. }))
    }

    pub fn window_title(&self, id: i32) -> Option<String> {
        match &self.window_def(id)?.kind {
            WidgetKind::Window { title, .. } => Some(
                title
                    .clone()
                    .unwrap_or_else(|| format!("clausters-gui {id}")),
            ),
            _ => None,
        }
    }

    /// **The key table's scopes in force in window `id`** -- its `keys` prop
    /// ([`keymap`]).
    pub fn window_keys(&self, id: i32) -> Vec<String> {
        match self.window_def(id).map(|w| &w.kind) {
            Some(WidgetKind::Window { keys, .. }) => keys.clone(),
            _ => Vec::new(),
        }
    }

    /// The element window `id`'s commands address when nothing holds the
    /// focus: its `main` prop.
    pub fn window_main(&self, id: i32) -> Option<i32> {
        match self.window_def(id).map(|w| &w.kind) {
            Some(WidgetKind::Window { main, .. }) => *main,
            _ => None,
        }
    }

    /// Whether window `id`'s owner is told when it is activated (the
    /// `activation` prop).
    pub fn window_activation(&self, id: i32) -> bool {
        matches!(
            self.window_def(id).map(|w| &w.kind),
            Some(WidgetKind::Window {
                activation: true,
                ..
            })
        )
    }

    /// Whether window `id`'s owner plays it (the `plays` prop): the space bar
    /// is then the window's own verb, and the monitor stays out.
    pub fn window_plays(&self, id: i32) -> bool {
        matches!(
            self.window_def(id).map(|w| &w.kind),
            Some(WidgetKind::Window { plays: true, .. })
        )
    }

    /// **Window `id` was asked to close** -- the close mark on its frame, or a
    /// desktop window's Escape with nothing open. `true` when it closes now,
    /// which the front does; `false` when its owner is asked first (the
    /// `ask_close` prop) and is the one to free it, once nothing is left to
    /// lose. A request made while the last one is still unanswered closes
    /// the window: an owner that has stopped answering does not keep it open.
    pub fn close_request(&mut self, id: i32) -> bool {
        let asks = matches!(
            self.window_def(id).map(|w| &w.kind),
            Some(WidgetKind::Window {
                ask_close: true,
                ..
            })
        );
        if !asks || self.close_asked.remove(&id) {
            return true;
        }
        self.close_asked.insert(id);
        false
    }

    /// **Window `child` depends on window `parent`**: it is closed when
    /// `parent` is, whichever way `parent` closes.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(crate) fn depend(&mut self, child: i32, parent: i32) {
        let children = self.dependents.entry(parent).or_default();
        if !children.contains(&child) {
            children.push(child);
        }
    }

    /// **The windows that depend on `parent`**, still open, taken off the
    /// table: what closes with it. Each one's own dependents go with it when
    /// it is closed in turn.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(crate) fn take_dependents(&mut self, parent: i32) -> Vec<i32> {
        let children = self.dependents.remove(&parent).unwrap_or_default();
        children
            .into_iter()
            .filter(|child| self.window_defs.contains_key(child))
            .collect()
    }

    /// The window's owner said something: whatever it asked of a close is
    /// answered.
    pub(super) fn owner_answered(&mut self) {
        self.close_asked.clear();
    }

    /// **The window's `play` verb**, as it goes out: the verb and the loop
    /// switch (`L`) beside it, `1` or `0` -- an owner that plays its own take
    /// reads how the pass ends from it, and one that does not ignores it.
    pub fn play_verb(&self, def: i32) -> Vec<OscType> {
        vec![
            OscType::String(clausters_apps::multitrack::editor::PLAY_KEY.into()),
            OscType::Int(i32::from(self.window_loops(def))),
        ]
    }

    /// **Whether window `def`'s loop switch is on**: its owner's `loop`
    /// reading, where it publishes one -- the switch is each window's, and
    /// one window's must not move another's -- else the host's own.
    pub fn window_loops(&self, def: i32) -> bool {
        self.action_state(def, "loop", &self.clipboard)
            .and_then(|state| state.checked)
            .unwrap_or_else(|| self.monitor_loops())
    }

    /// **The window's `loop` verb**, as it goes out when `L` switches the loop:
    /// the verb and the switch's new state, `1` or `0` -- an owner that plays
    /// the window changes the pass in progress, and one that does not ignores
    /// it.
    pub fn loop_verb(&self) -> Vec<OscType> {
        vec![
            OscType::String(clausters_apps::multitrack::editor::LOOP_KEY.into()),
            OscType::Int(i32::from(self.monitor_loops())),
        ]
    }

    /// The inner size window `id` asks its shell for, in **logical** pixels:
    /// what its `w`/`h` declared, or -- when it carries `hug` -- what its content
    /// wants ([`Widget::hug_size`]) on the axes where that composition is
    /// defined, keeping the declared number on the others.
    ///
    /// Measured against the host's logical table at scale 1, because that is
    /// the space a window's size is declared in and resolving at scale 1 is the
    /// identity; the window's own `ui_scale` is the shell's business and only
    /// exists once the window does. Which is exactly why a hugging window is
    /// asked **twice** -- see [`window_size_px`](Self::window_size_px), the
    /// exact answer once there is a scale to resolve against.
    ///
    /// A shell with a window of its own reads this when it creates one. In a
    /// page there is none -- the element owns its box and reports its pixels --
    /// so the browser front lays the same tree out inside whatever box it is
    /// given, and only the *containers* inside it hug. That is a platform
    /// truth, not a fork: the composition is identical in both builds.
    pub fn window_size(&self, id: i32) -> Option<(u32, u32)> {
        self.sized_window(id, &self.metrics, 1.0)
    }

    /// The inner size a **hugging** window wants in **physical** pixels -- or one
    /// whose floor is larger than the size it declared -- at its
    /// own resolved size table -- `None` for a window that declares its size
    /// and fits in it, so a shell only resizes what asked to be fitted or what
    /// declared less than its floor.
    ///
    /// The second half of one question. A window is created before anything
    /// knows what display it landed on, so the first answer is measured in the
    /// logical table; the resolved table then **snaps every role to a whole
    /// pixel**, and on a fractional scale the two disagree by a pixel or two --
    /// enough for a label measured one way and drawn the other to ellipsize
    /// inside the box that was supposed to fit it (found by eye at 1.25). So
    /// the shell asks again as soon as it has written the scale, and this
    /// answer is exact by construction: it is measured with the very table the
    /// layout will use.
    pub fn window_size_px(&self, id: i32) -> Option<(u32, u32)> {
        let tree = self.window_def(id)?;
        let metrics = self.metrics_for(id);
        let sized = self.sized_window(id, metrics, metrics.ui_scale)?;
        if let Some((w, h)) = self.remembered_size(id) {
            let declared = |v: u32| ((v as f32) * metrics.ui_scale).ceil().max(1.0) as u32;
            return (sized.0 > declared(w) || sized.1 > declared(h)).then_some(sized);
        }
        match &tree.kind {
            WidgetKind::Window { hug: true, .. } => Some(sized),
            // **a declared size is kept unless the window's floor is larger**:
            // then the window is opened at its floor, as the platform would
            // make it once told its minimum
            WidgetKind::Window { width, height, .. } => {
                let declared = |v: u32| ((v as f32) * metrics.ui_scale).ceil().max(1.0) as u32;
                (sized.0 > declared(*width) || sized.1 > declared(*height)).then_some(sized)
            }
            _ => None,
        }
    }

    /// **The key window `id` keeps its size under** (its `remember`).
    pub fn window_remember_key(&self, id: i32) -> Option<&str> {
        match &self.window_def(id)?.kind {
            WidgetKind::Window { remember, .. } => remember.as_deref(),
            _ => None,
        }
    }

    /// The size window `id` was last left at, logical, where it names a key
    /// and the host has one under it.
    fn remembered_size(&self, id: i32) -> Option<(u32, u32)> {
        self.sizes.get(self.window_remember_key(id)?)
    }

    /// **Window `id` was made `(w, h)` physical pixels** by a person: kept
    /// under its `remember` key, in logical pixels at its own scale. A
    /// window that names no key keeps nothing.
    pub fn window_resized(&mut self, id: i32, (w, h): (u32, u32)) {
        let scale = self.ui_scale(id).max(0.1);
        let Some(key) = self.window_remember_key(id).map(str::to_string) else {
            return;
        };
        let logical = |v: u32| ((v as f32) / scale).round().max(1.0) as u32;
        self.sizes.set(&key, (logical(w), logical(h)));
    }

    /// **The smallest window `id` may be made**, in physical pixels: its
    /// root's floor ([`Widget::min_size`](widget::Widget::min_size)) and the
    /// bars around it, at the window's own scale. The fronts hand it to the
    /// platform as the window's minimum, so a window is never resized under
    /// what its controls read at -- nor made a pixel wide.
    pub fn window_min_px(&self, id: i32) -> Option<(u32, u32)> {
        let tree = self.window_def(id)?;
        let metrics = self.metrics_for(id);
        let (w, h) = tree.min_size(metrics, metrics.ui_scale);
        let h = h + status::bar_h(tree, metrics) + menubar::bar_h(tree, metrics);
        Some((w.ceil().max(1.0) as u32, h.ceil().max(1.0) as u32))
    }

    /// One window's requested size, measured with `metrics` at `scale`: its
    /// content where it hugs and the composition settles, its declared `w`/`h`
    /// everywhere else (scaled to the same space, so the two mix cleanly).
    fn sized_window(
        &self,
        id: i32,
        metrics: &clausters_gui_draw::metrics::Metrics,
        scale: f32,
    ) -> Option<(u32, u32)> {
        let tree = self.window_def(id)?;
        let WidgetKind::Window {
            width, height, hug, ..
        } = &tree.kind
        else {
            return None;
        };
        let declared = |v: u32| ((v as f32) * scale).ceil().max(1.0) as u32;
        // never opened smaller than the window may be made
        let (min_w, min_h) = {
            let (w, h) = tree.min_size(metrics, scale);
            let h = h + status::bar_h(tree, metrics) + menubar::bar_h(tree, metrics);
            (w.ceil() as u32, h.ceil() as u32)
        };
        // **the size it was last left at** wins over what it declares and
        // over its content's: a person chose it
        if let Some((w, h)) = self.remembered_size(id) {
            return Some((declared(w).max(min_w), declared(h).max(min_h)));
        }
        if !*hug {
            return Some((declared(*width).max(min_w), declared(*height).max(min_h)));
        }
        let round = |want: Option<f32>, fallback: u32| {
            want.map_or_else(|| declared(fallback), |v| (v.ceil().max(1.0) as u32).max(1))
        };
        let (w, h) = tree.hug_size(metrics, scale);
        // A window fitted to its content is fitted to the bar as well, or the
        // bar would be taken out of the content it was measured to hold and a
        // hugging window would open one line short of what it asked for.
        let h = h.map(|h| h + status::bar_h(tree, metrics) + menubar::bar_h(tree, metrics));
        Some((round(w, *width).max(min_w), round(h, *height).max(min_h)))
    }

    /// Mutable access to a window document, for the front to write back a value
    /// a user interaction produced (a turned knob, a moved slider).
    pub fn window_def_mut(&mut self, id: i32) -> Option<&mut Widget> {
        self.window_defs.get_mut(&id)
    }

    /// The typed kind of widget `widget_id` inside window `def_id` -- the whole
    /// of what an interaction addresses, since a gesture reaches a widget by
    /// the pair of ids the wire gave it and then matches on what it is.
    ///
    /// Spelling the walk out (`window_def(def_id)?.find(widget_id)?.kind`) is
    /// what the interaction layer did at every one of its doors; this is that
    /// walk, named once.
    pub fn widget_kind(&self, def_id: i32, widget_id: i32) -> Option<&WidgetKind> {
        Some(&self.window_def(def_id)?.find(widget_id)?.kind)
    }

    /// [`widget_kind`](Self::widget_kind), mutably -- the write half of an edit.
    pub fn widget_kind_mut(&mut self, def_id: i32, widget_id: i32) -> Option<&mut WidgetKind> {
        Some(&mut self.window_def_mut(def_id)?.find_mut(widget_id)?.kind)
    }

    /// Window `def_id`'s tree laid out over a `fb_w` x `fb_h` framebuffer, on
    /// the **same** time axes the renderer drew it on -- every timeline widget
    /// resolved against its navigation group.
    ///
    /// That agreement is the point: a clip is hit on the pixels it was drawn
    /// on, so hit-testing must not re-derive an axis the frame already chose.
    /// The renderer runs the same call with its own metrics and groups
    /// (`frame::render`), which is why this takes neither from a caller.
    pub(crate) fn layout_window(
        &self,
        def_id: i32,
        fb_w: u32,
        fb_h: u32,
    ) -> Option<Vec<layout::Placed<'_>>> {
        let tree = self.window_def(def_id)?;
        let metrics = self.metrics_for(def_id);
        let area = self.content_area(def_id, fb_w, fb_h);
        Some(layout::layout_over(
            area,
            self.floating_area(def_id),
            tree,
            metrics,
        ))
    }

    /// The framebuffer of window `def_id` **minus the host's bands** -- its
    /// status bar and its menu bar -- which is the area its tree is laid out in
    /// and the area a popup may cover.
    ///
    /// One function because two passes read it: the renderer draws the tree in
    /// it ([`frame::render`]) and the hit test places the tree in it
    /// ([`layout_window`](Self::layout_window)). A bar drawn over pixels the
    /// layout also handed out would swallow presses meant for the widget under
    /// it; a bar the layout avoided and the frame did not draw would be a strip
    /// of dead window.
    pub(crate) fn content_area(
        &self,
        def_id: i32,
        fb_w: u32,
        fb_h: u32,
    ) -> clausters_gui_draw::rect::Rect {
        let area = clausters_gui_draw::rect::Rect::new(0.0, 0.0, fb_w as f32, fb_h as f32);
        let Some(tree) = self.window_def(def_id) else {
            return area;
        };
        let m = self.metrics_for(def_id);
        // The host's bands come off: the header along the top, the status bar
        // along the bottom and the menu bar under the header.
        let header = header::place(tree, self.header_bands.get(&def_id).copied(), area, m);
        let area = header::content(header.as_ref(), area);
        let area = status::content(tree, self.status.borrow().get(&def_id), area, m);
        menubar::content(tree, area, m)
    }

    /// **Where window `def_id`'s header is** ([`header`]), when it names an
    /// element whose strip is its header.
    pub(crate) fn header_place(&self, def_id: i32, fb_w: u32, fb_h: u32) -> Option<header::Place> {
        let area = clausters_gui_draw::rect::Rect::new(0.0, 0.0, fb_w as f32, fb_h as f32);
        header::place(
            self.window_def(def_id)?,
            self.header_bands.get(&def_id).copied(),
            area,
            self.metrics_for(def_id),
        )
    }

    /// **What a dock shows of window `def_id`** on its panel
    /// ([`dock::PaneLook`]): read of its props.
    pub fn pane_look(&self, def_id: i32) -> dock::PaneLook {
        let mut look = dock::PaneLook {
            title: self.window_title(def_id),
            header: self.window_header(def_id),
            closable: true,
            ..Default::default()
        };
        if let Some(WidgetKind::Window {
            dock_tab,
            dock_fold,
            closable,
            modified,
            dock_tip,
            ..
        }) = self.window_def(def_id).map(|tree| &tree.kind)
        {
            look.tab = *dock_tab;
            look.fold = *dock_fold;
            look.closable = *closable;
            look.modified = *modified;
            look.tip = dock_tip.clone();
        }
        look
    }

    /// Whether window `def_id` names a header ([`header::element`]): what a
    /// dock fills its panel's bar with.
    pub fn window_header(&self, def_id: i32) -> bool {
        self.window_def(def_id).and_then(header::element).is_some()
    }

    /// Pane `def_id`'s header band as its dock measures it (`None`: a band
    /// of its own, if it names a header). Answers whether it changed.
    pub(crate) fn set_header_band(&mut self, def_id: i32, band: Option<dock::Band>) -> bool {
        let was = match band {
            Some(b) => self.header_bands.insert(def_id, b),
            None => self.header_bands.remove(&def_id),
        };
        was != band
    }

    /// **Where window `def_id`'s popups may go**: the area its front gave
    /// it as a pane of a dock, else its content area.
    pub(crate) fn popup_area(
        &self,
        def_id: i32,
        fb_w: u32,
        fb_h: u32,
    ) -> clausters_gui_draw::rect::Rect {
        self.popup_areas
            .get(&def_id)
            .copied()
            .unwrap_or_else(|| self.content_area(def_id, fb_w, fb_h))
    }

    /// The area pane `def_id`'s popups may go (`None`: its own content
    /// area), as a front that docks it measures it.
    pub(crate) fn set_popup_area(
        &mut self,
        def_id: i32,
        area: Option<clausters_gui_draw::rect::Rect>,
    ) -> bool {
        let was = match area {
            Some(a) => self.popup_areas.insert(def_id, a),
            None => self.popup_areas.remove(&def_id),
        };
        was != area
    }

    /// The area pane `def_id`'s popups float in, for its frame: set only
    /// for a pane of a dock.
    pub(crate) fn floating_area(&self, def_id: i32) -> Option<clausters_gui_draw::rect::Rect> {
        self.popup_areas.get(&def_id).copied()
    }

    /// The status bar's band in window `def_id`'s framebuffer, when it has one
    /// -- what a press is tested against before the tree is.
    pub(crate) fn status_bar_rect(
        &self,
        def_id: i32,
        fb_w: u32,
        fb_h: u32,
    ) -> Option<clausters_gui_draw::rect::Rect> {
        let area = clausters_gui_draw::rect::Rect::new(0.0, 0.0, fb_w as f32, fb_h as f32);
        let tree = self.window_def(def_id)?;
        status::bar(
            tree,
            self.status.borrow().get(&def_id),
            area,
            self.metrics_for(def_id),
        )
    }

    /// **Where window `def_id`'s work-in-progress panel has its button**, while
    /// the owner says work runs (`progress`): the rect a press calls the work
    /// off by, the one the frame drew it at.
    pub(crate) fn progress_cancel_rect(
        &self,
        def_id: i32,
        fb_w: u32,
        fb_h: u32,
    ) -> Option<clausters_gui_draw::rect::Rect> {
        let tree = self.window_def(def_id)?;
        let WidgetKind::Window {
            progress: Some(_), ..
        } = &tree.kind
        else {
            return None;
        };
        let m = self.metrics_for(def_id);
        let window = clausters_gui_draw::rect::Rect::new(0.0, 0.0, fb_w as f32, fb_h as f32);
        let area = status::content(tree, self.status.borrow().get(&def_id), window, m);
        let area = menubar::content(tree, area, m);
        Some(frame::draw::progress_panel(area, m).cancel)
    }

    /// **What the server records and streams for the open trees**, re-diffed:
    /// the bus taps the views read and the recordings they follow. Run
    /// wherever what is drawn can have changed.
    fn sync_subscriptions(&mut self) {
        self.sync_bus_watches();
        self.sync_buffer_streams();
    }

    /// Re-diffs the audio buses the open documents read against the ones the
    /// server is recording, and asks it to start or stop the difference
    /// (`/bus_tap bus 1` / `/bus_tap bus 0`). Watches are counted server-side, so two
    /// views of one bus cost one recording and the last to go frees it.
    ///
    /// Called after anything that can change what is drawn: a def, a free, a
    /// `/gui_set` of a view's bus, rate or channel count.
    fn sync_bus_watches(&mut self) {
        let mut wanted: Vec<i32> = Vec::new();
        for tree in self.window_defs.values() {
            collect_audio_buses(tree, &mut wanted);
        }
        for bus in &wanted {
            if !self.watched_buses.contains(bus) {
                self.send_to_player(watch_msg(*bus, true));
            }
        }
        for bus in &self.watched_buses {
            if !wanted.contains(bus) {
                self.send_to_player(watch_msg(*bus, false));
            }
        }
        self.watched_buses = wanted;
    }

    /// Sends one message to the server that **makes sound**: the player.
    ///
    /// Playing a take, sounding a key, rolling the transport and recording a
    /// bus are all addressed to whoever holds the audio device, which is not
    /// always the server that holds the samples. With no separate player
    /// attached the two are the same server and this is the leg it always was.
    fn send_to_player(&self, msg: OscMessage) {
        let Some(link) = self.player.as_ref().or(self.server.as_ref()) else {
            return;
        };
        if let Err(e) = link.send(msg) {
            diag::warn!("cannot send to the audio server: {e}");
        }
    }
}

/// `/bus_tap bus watch`: what the host sends the audio server to start or stop
/// recording an audio bus. The bus is the whole address -- the server picks and
/// publishes where the samples land.
fn watch_msg(bus: i32, watch: bool) -> OscMessage {
    OscMessage {
        addr: "/bus_tap".into(),
        args: vec![OscType::Int(bus), OscType::Int(if watch { 1 } else { 0 })],
    }
}

/// Appends every audio bus whose samples a tree's views read, deduplicated.
fn collect_audio_buses(tree: &Widget, out: &mut Vec<i32>) {
    let mut mine = Vec::new();
    for widget in tree.descendants() {
        mine.extend(widget.kind.needs().taps);
    }
    for bus in mine {
        if bus >= 0 && !out.contains(&bus) {
            out.push(bus);
        }
    }
}
