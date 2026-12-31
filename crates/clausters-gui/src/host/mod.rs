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
//! OSC seam (the single [`clausters_core::wire::osc::decode_packet`] door, plus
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
// The value of every control, and who is heard on it.
pub mod parameters;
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
pub mod look;
pub mod style;
pub mod themes;

// Geometry and navigation: where a widget lands, and the axes several of them
// share.
pub mod changes;
pub(crate) mod grid;
pub mod layout;
pub mod markers;
pub mod ruler;
pub mod scroll;
pub mod timeline;
pub mod values;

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
// An application's working folder: held on disk natively, by a Web Lock
// in a page.
pub mod header;
pub mod held;
pub mod holder;
pub mod menu;
pub mod menubar;
pub mod popup;
pub mod recent;
pub mod strip;
// The record of what is unsaved in a working folder.
#[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
pub mod kept;
// What a program that ended without its end left unsaved, kept and opened again.
#[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
pub mod recovery;
// What a reader deletes on the disk, moved to the desktop's trash.
#[cfg(not(target_arch = "wasm32"))]
pub mod trash;
pub mod type_ahead;
#[cfg(not(target_arch = "wasm32"))]
pub mod workspace;
// What a page's working folders are named by, whichever thread makes them.
#[cfg(target_arch = "wasm32")]
pub mod page_folders;
#[cfg(all(target_arch = "wasm32", feature = "apps"))]
#[path = "workspace_page.rs"]
pub mod workspace;
// A window's picture as a file, for `/gui_capture`.
pub mod png;
pub mod protocol;
pub mod seams;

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
// What the two windowed shells do with a window, written once over the
// platform under each.
pub(crate) mod front;
// The pointer's shape both shells set, named once.
pub mod pointer;

// The host's own concerns, one module each: the counters a playhead reads, the
// protocol as it arrives, a definition and a free, a set, the answer to a
// gesture, and the takes the pictures draw -- and its methods over each model
// the layers below hold (`concerns`).
mod answer;
mod apps;
mod concerns;
mod damage;
mod picture;
mod project;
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
pub mod preferences;
pub mod remember;
mod ruler_card;
mod scripted;
mod set;
mod takes;
#[cfg(test)]
mod tests;
mod trees;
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
pub mod midi_ports;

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
use std::sync::Arc;

use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

use crate::host::world::HeadClocks;
use serde_json::Value;

pub use activity::{GUI_ACTIVITY, GUI_ACTIVITY_REPLY};
pub use bind::Binding;
pub use guidef::GuiNode;
#[cfg(not(target_arch = "wasm32"))]
pub use native::client::ServerLeg;
pub use protocol::*;
pub use registry::Registry;
pub use seams::*;
pub(crate) use takes::{buffer_views, span_to_read_back, stream_report};
pub use widget::{Widget, WidgetKind};
pub use wire::captured;
pub use world::HeadClock;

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
    Embed(Box<native::embed::EmbedServer>),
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
        let bytes = clausters_core::wire::osc::encode(&OscPacket::Message(msg))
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
                let bytes =
                    clausters_core::wire::osc::encode(&OscPacket::Message(msg)).map_err(|e| {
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
                let bytes =
                    clausters_core::wire::osc::encode(&OscPacket::Message(msg)).map_err(|e| {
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

/// **The antialiasing a host draws with when nobody says**: four samples to
/// the pixel, the usual smoothing. The chrome is hairlines on the pixel grid,
/// which a sample count leaves as they are; what it smooths is everything
/// that is not -- a curve of an engraved page, a symbol's outline, a trace, a
/// cord -- and those were stepped. A GPU that does not offer the count for
/// the surface's format draws with one, and says so.
pub const DEFAULT_MSAA: u32 = 4;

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
    /// **Bring the window rooted at this id to the front** -- a pane of the
    /// dock, its page and its tab shown: a document asked to be opened again
    /// is the window that already holds it, and a quit shows each document
    /// it saves.
    Raise(i32),
    /// **The title of the window rooted at this id was set** (its `title`
    /// prop, or what a dock shows of it on its tab: `modified`, `closable`,
    /// `dock_tip`, `dock_icon`): the front writes it where the window shows one -- a
    /// desktop window's title bar, a page's canvas label, a dock's tab.
    Retitle(i32),
    /// A live `/gui_set` changed a widget in the window rooted at this id; the
    /// front should repaint it (the typed tree is already updated in place).
    Redraw(i32),
    /// A set changed widgets of the window rooted at this id and nothing
    /// else of it, and marked them ([`damage`]): the front may draw again
    /// the parts of the picture they cover.
    RedrawParts(i32),
    /// A set wrote only what a widget draws on its **live layer**
    /// ([`Element::live_prop`](widget::Element::live_prop)) in the window
    /// rooted at this id: the front may keep the window's picture and draw
    /// its live layers again. A reading written many times a second -- a
    /// clock's text -- costs its own triangles and not the window's.
    RedrawLive(i32),
    /// `/gui_verb` asked for `verb` on the window rooted at `window`: the
    /// front performs it through the gesture machine with that window's
    /// context, as a tool would, and carries out what it does; `from` is
    /// answered [`GUI_PERFORMED`] once it is done.
    Perform {
        window: i32,
        verb: String,
        from: ClientId,
    },
    /// **The position cursor of window `window` was put at `secs`** by its
    /// owner, a script's locate, on widget `id`: the front brings it into
    /// view, since how much of a drawing is seen is its framebuffer's.
    ShowPlaced { window: i32, id: i32, secs: f64 },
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

/// The widget-protocol interpreter (transport- and GPU-agnostic). See
/// [`handle_packet`](Self::handle_packet) and [`HostEffect`].
pub struct Host {
    registry: Registry,
    /// Typed widget trees for window-rooted defs, by def id -- the renderable
    /// documents the windowed front builds windows from. Non-window roots live
    /// only in the generic registry.
    window_defs: trees::Trees,
    /// **What changed in each window since its picture was drawn**
    /// ([`damage`]), by def id: marked by the doors that change it.
    damage: HashMap<i32, damage::Damage>,
    /// The application whose menu the dock's bar showed last
    /// ([`Host::show_menus`]): kept while the keyboard is elsewhere.
    menu_chosen: Option<i32>,
    /// The audio buses the host has asked the audio server to record, so the
    /// sample views can read them. Kept as a set and re-diffed whenever the
    /// documents change: the host is the one that turns "this scope watches
    /// bus 4" into the server's `/bus_tap`, which is why no client -- and no
    /// widget -- ever names a recording ring.
    watched_buses: Vec<i32>,
    /// The same of the applications' engine, whose buses are its own.
    app_watched_buses: Vec<i32>,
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
    /// The lists made over long samples ([`disk::long`]), while a view or an
    /// answer holds them: two views of one file are one list.
    long: Vec<std::sync::Weak<disk::List>>,
    /// A span of a list on its way to the clipboard.
    copying: Option<concerns::disk::SpanCopy>,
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
    /// **The elements that show a mark of an axis** (`concerns::times`),
    /// listed as windows are defined, so a frame walks no tree for them.
    shown_times: Vec<concerns::ShownTime>,
    /// The live host-managed piano voices, per widget id: one `(pitch, node)`
    /// entry per held key of a `piano` in voice mode. The press sends the
    /// `/synth_new`, the release the `gate 0`; the def frees the node itself,
    /// and its id comes back on the `/node_end` that says so.
    voices: HashMap<i32, Vec<(i32, i32)>>,
    /// **The ids this host allocates on the server it plays through** -- every
    /// node, control bus, buffer and transport it takes, by the one policy
    /// every client allocates by ([`ids`]).
    ids: clausters_core::wire::ids::IdSpaces,
    /// **The ids of the widgets this host opens for itself** -- a roll over a
    /// sequence of the multitrack it owns, a bundle it mounts -- in a window of
    /// their own past the one its clients allocate from
    /// (`clausters_core::wire::widgetids::HOST_BASE`), so they never answer to a
    /// number a client attached to this host defines.
    widget_ids: clausters_core::wire::widgetids::WidgetIds,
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
    /// **The value of every control the host draws, and who writes it**
    /// ([`parameters`]).
    pub(crate) parameters: parameters::Parameters,
    /// The client that defined each window, whose edits it answers.
    pub(crate) definers: HashMap<i32, ClientId>,
    /// The questions of the read-back that are out ([`readback`]).
    pub(crate) questions: readback::Questions,
    /// **What each window last told its owner it keeps with the document**
    /// (`"kept"`), or was handed (its `kept` prop): told again only once it
    /// moved (`concerns::kept`).
    pub(crate) told_kept: HashMap<i32, serde_json::Map<String, Value>>,
    /// What the widgets each window no longer holds were left as (a panel
    /// closed), which they are again when the window holds them.
    pub(crate) away: HashMap<i32, widget::reconcile::Away>,
    /// **What each window's owner last handed it of what its document kept**
    /// (its `kept` prop): laid once, not again with every tree it draws.
    pub(crate) handed_kept: HashMap<i32, serde_json::Map<String, Value>>,
    /// **What each window has said**: the status bar's lines, per def id (see
    /// [`status`]). Behind a `RefCell` for the reason
    /// [`outbox`](Self::outbox) is -- a line is written where an edit is
    /// *produced*, with the tree borrowed immutably -- and beside it because
    /// they are fed by the same two events: an edit going out, and the
    /// acknowledgement coming back.
    status: std::cell::RefCell<HashMap<i32, status::Status>>,
    /// **The verb being performed**, while it is: what an edit it makes is
    /// called on the status bar ([`status::Line::of_edit`]).
    performing: std::cell::RefCell<Option<status::Performing>>,
    /// **The verb a script asked of each window, while it is out**: who
    /// asked, and the first refusal the window said meanwhile, which is the
    /// verb's answer ([`protocol::GUI_PERFORMED`]). Behind a `RefCell`
    /// beside [`status`](Self::status), since a line said is what fills it.
    hearing: std::cell::RefCell<HashMap<i32, wire::Hearing>>,
    /// **The sections of a status bar the reader hid**, read from what the
    /// host remembers the first time a bar asks and kept here after
    /// ([`status::Hidden`]).
    status_hidden: std::cell::OnceCell<status::Hidden>,
    /// **The look the reader chose**, and what the platform prefers
    /// ([`look`]): read from what the host remembers as it is handed its
    /// memory ([`Host::keep_memory`]).
    look: look::Look,
    /// **The themes the reader keeps**, and the ones in force
    /// ([`themes`]).
    themes: themes::Themes,
    /// **What the reader chose for each application**, and the windows it is
    /// being chosen in ([`preferences`]).
    preferences: preferences::Held,
    /// **How the server is**, from its last `/server_status` reply
    /// ([`status::ServerStatus`]): what the bars say of it and the figures
    /// a press on that opens. None before one came.
    server_said: Option<status::ServerStatus>,
    /// **How the applications' engine is**, the same of it: what the bar of
    /// an application's window says, which plays there.
    apps_said: Option<status::ServerStatus>,
    /// **The panes whose bar is their dock's footer's** ([`status`]): they
    /// carve no band, and the footer says what they would have. Set by the
    /// front that docks them.
    status_away: std::collections::HashSet<i32>,
    /// **Whom each dock's footer speaks for**: the pane with the keyboard,
    /// by the footer's id. Set by the front that docks them.
    status_voice: HashMap<i32, i32>,
    /// **What the element under the pointer said** in each window's last
    /// whole frame (`Element::reading`), for the footer that speaks for it.
    readings: std::cell::RefCell<HashMap<i32, String>>,
    /// **What each window's bar said when it was last drawn**, as a stamp
    /// (`Host::status_stamp`): a dock's footer is drawn again when what it
    /// would say moved.
    status_drawn: std::cell::RefCell<HashMap<i32, u64>>,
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
    /// **Where the last press in each window was**, in its pixels: where a
    /// popover that comes up in it stands ([`dialogs`]).
    pressed_at: HashMap<i32, (f32, f32)>,
    /// **The markers' and sections' cards up**, each over its ruler's window
    /// ([`ruler_card`]).
    ruler_cards: Vec<ruler_card::Up>,
    /// Where the dock of each pane that names a header has it, as the dock
    /// says ([`dock::Dock::docked`]): in its panel's bar or under its tabs.
    /// A window with none here is in no dock, and its band is its own.
    headers_docked: HashMap<i32, dock::Docked>,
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
    /// something ([`Host::set_app_wake`]), and what sends its MIDI out.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    app_front: audio_app::FrontSlot,
    /// **What a window's meters and play cursors read** where it is not the
    /// segment of the server this host is attached to: an application's
    /// window reads the engine the application holds.
    window_sources: HashMap<i32, Arc<dyn BusSource>>,
    /// **The layers the look is made of** ([`style`]), which the two tables
    /// below are read from: laid through [`lay_theme`](Self::lay_theme) and
    /// [`lay_metrics`](Self::lay_metrics).
    styles: style::Styles,
    /// The host's color roles (see [`theme`](clausters_gui_draw::theme)): what
    /// its own chrome and every window in no scope are drawn in. A window's
    /// are its tree's, resolved from its scopes' ([`style`]).
    pub(crate) theme: clausters_gui_draw::theme::Theme,
    /// The host's size roles in **logical** pixels (see
    /// [`metrics`](clausters_gui_draw::metrics)), of its own chrome and of
    /// every window in no scope. A window paints with its own table, from
    /// [`metrics_for`](Self::metrics_for).
    pub(crate) metrics: clausters_gui_draw::metrics::Metrics,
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
    /// **The project this host is in** ([`project`]).
    project: Option<clausters_core::formats::project::Project>,
    /// **Where its defs are kept** ([`Host::keep_defs`]); none keeps no defs.
    kept: Option<project::Kept>,
    /// The `/gui_load`s that came while the store was being read
    /// ([`Host::store_read`]).
    loads: Vec<(ClientId, Vec<OscType>)>,
    /// A change of project whose question is up ([`project`]).
    turning: Option<project::Turning>,
    /// **Where this host holds the project it is in** ([`holder`]): none
    /// holds nothing and refuses nothing.
    holders: Option<Box<dyn holder::Holders>>,
    /// A change of project waiting for its hold to be answered.
    holding: Option<project::Turning>,
    /// What is unsaved, kept against an end nobody asked for ([`recovery`]).
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    keeping: recovery::Keeping,
    /// The window that came to the front last, which comes forward when
    /// another program asks this one to.
    last_active: Option<i32>,
    /// A quit under way ([`Host::dock_close`]).
    quit: Option<quit::Quitting>,
    /// **What the applications would lose**, as they last said it.
    at_risk: Vec<quit::Unsaved>,
    /// **What the client that quits the application would lose**, as it
    /// declared it.
    declared: Vec<quit::Unsaved>,
    /// **The dock's tabs in the order a quit goes over them**
    /// ([`Host::note_dock`]), and the pane that had the keyboard when it was
    /// read.
    dock_tour: (Option<i32>, Vec<i32>),
    /// The host's own question before a quit, while it is up.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    question: Option<quit::Question>,
    /// **What the dock's window opens as**: its title and its size in
    /// logical pixels -- an application's name and the size it was left at,
    /// where an application set them, and the host's own otherwise.
    pub dock_opens: Option<(String, (u32, u32))>,
    /// **The sizes windows were last left at**, by their `remember` key
    /// ([`remember`]). The native shell points it at its file; elsewhere it
    /// remembers for as long as the host runs.
    pub remembered: remember::Remembered,
    /// **What each project was left as**, by its folder: the owners'
    /// entries (`/gui_keep`) and the host's own ([`project`]).
    pub projects: remember::Projects,
    /// **The applications' windows closing as the host leaves a project**:
    /// none of them is the project's next entry ([`project`]).
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    leaving: std::collections::HashSet<i32>,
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
    /// **How many DSP workers the applications' engine runs its parallel
    /// groups on** (`--workers`), read when the engine is opened; `None` is
    /// the engine's default (`clausters_app_engine::workers`).
    pub engine_workers: Option<usize>,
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
    /// Whether each transport a window reads rolled at the window's last tick
    /// ([`Host::passes_begun`]).
    rolled: HashMap<(i32, usize), bool>,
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
    /// The file dialog whose selected sound file the engine was asked about
    /// last, while it is up.
    listening: Option<i32>,
    /// **What was used recently**: the files opened and saved and the
    /// folders chosen, which every application's Open Recent and every file
    /// dialog's places offer ([`recent`]).
    recent: recent::Shared,
    /// The MIDI ports there are and those the preferences ask for.
    midi: midi_ports::MidiPorts,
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
        let mut widget_ids = clausters_core::wire::widgetids::WidgetIds::new(
            clausters_core::wire::widgetids::HOST_BASE,
            clausters_core::wire::widgetids::HOST_CAPACITY,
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
            rolled: HashMap::new(),
            glides: std::cell::RefCell::new(HashMap::new()),
            window_defs: Default::default(),
            damage: HashMap::new(),
            menu_chosen: None,
            watched_buses: Vec::new(),
            app_watched_buses: Vec::new(),
            buffer_stream: (Vec::new(), 0),
            server: None,
            player: None,
            #[cfg(unix)]
            shared_buffers: None,
            lists: HashMap::new(),
            next_list_key: disk::FIRST_LIST_KEY,
            relisted: Vec::new(),
            long: Vec::new(),
            copying: None,
            disk: None,
            bindings: HashMap::new(),
            read_live: Default::default(),
            panels: HashMap::new(),
            def_json: HashMap::new(),
            store: None,
            timelines: timeline::TimelineGroups::default(),
            shown_times: Vec::new(),
            voices: HashMap::new(),
            ids: clausters_core::wire::ids::IdSpaces::new(
                clausters_core::wire::ids::ServerShape::DEFAULT,
                clausters_core::wire::ids::IdShare::WHOLE,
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
            performing: Default::default(),
            parameters: Default::default(),
            definers: HashMap::new(),
            questions: Default::default(),
            told_kept: HashMap::new(),
            away: HashMap::new(),
            handed_kept: HashMap::new(),
            status: Default::default(),
            hearing: Default::default(),
            status_hidden: Default::default(),
            look: Default::default(),
            themes: Default::default(),
            preferences: Default::default(),
            server_said: None,
            apps_said: None,
            status_away: Default::default(),
            status_voice: HashMap::new(),
            readings: Default::default(),
            status_drawn: Default::default(),
            popups: HashMap::new(),
            popup_areas: HashMap::new(),
            dialogs_up: HashMap::new(),
            pressed_at: HashMap::new(),
            ruler_cards: Vec::new(),
            headers_docked: HashMap::new(),
            close_asked: Default::default(),
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            dependents: HashMap::new(),
            node_trees: HashMap::new(),
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            audio: None,
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            engine_said: Vec::new(),
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            app_front: Default::default(),
            window_sources: HashMap::new(),
            styles: style::Styles::default(),
            theme: clausters_gui_draw::theme::Theme::default(),
            metrics: clausters_gui_draw::metrics::Metrics::default(),
            keys: keymap::Keymap::default(),
            clipboard: clipboard::Clip::default(),
            msaa: DEFAULT_MSAA,
            headless_scale: 1.0,
            dock: false,
            quitter: None,
            project: None,
            kept: None,
            loads: Vec::new(),
            turning: None,
            holders: None,
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            keeping: Default::default(),
            holding: None,
            last_active: None,
            quit: None,
            at_risk: Vec::new(),
            dock_tour: (None, Vec::new()),
            declared: Vec::new(),
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            question: None,
            dock_opens: None,
            remembered: remember::Remembered::default(),
            projects: Default::default(),
            #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
            leaving: Default::default(),
            dock_at: None,
            follow_block: 0.0,
            engine_workers: None,
            resolved_metrics: HashMap::new(),
            focused: None,
            blink: blink::Blink::default(),
            motion: true,
            entrances: HashMap::new(),
            focus_visible: false,
            pending_effects: Vec::new(),
            file_dialogs: Default::default(),
            listening: None,
            recent: Default::default(),
            midi: Default::default(),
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
        {
            self.open_left();
            self.tick_audio();
        }
        self.poll_holders();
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
        // a name typed in place takes the keys wherever the focus is
        self.window_def(def_id).and_then(|t| t.in_place()).is_some()
            || self
                .focused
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
            self.typing_over();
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
            self.typing_over();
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
    /// the owner of the document those takes belong to (its own multitrack's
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
        self.store = Some(Box::new(store));
        self
    }

    /// **Keeps what was used recently in `keep`** -- the data directory's
    /// file natively, the page's storage in a tab -- read from it now and
    /// written to it on every change ([`recent`]). A host made without it
    /// keeps the list for as long as it runs.
    pub fn keep_recent(&mut self, keep: Box<dyn recent::Keep>) {
        if let Ok(mut held) = self.recent.lock() {
            *held = recent::Recent::kept(keep);
        }
        self.place_project();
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

    /// The size table window `def_id` lays out and paints with: the logical
    /// one of its scopes ([`style`]) resolved to that window's physical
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
        let next = self.sizes_of(def_id).resolved(ui_scale);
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
    ///
    /// **A footer that holds nothing is its bar**, as tall as one line of it
    /// whatever it declares: what it says is its `status_items`, and the
    /// bar is the dock's ([`status`]).
    pub fn window_dock_edge(&self, id: i32) -> Option<(dock::Edge, u32)> {
        let tree = self.window_def(id)?;
        match &tree.kind {
            WidgetKind::Window {
                dock_edge: Some(edge),
                height,
                ..
            } => {
                let sizes = self.sizes_of(id);
                let bar = status::bar_h(tree, &sizes);
                if tree.children.is_empty() && bar > 0.0 {
                    return Some((*edge, bar.ceil() as u32));
                }
                // a height named by its role is the table's
                let said = tree.place.h.map(|h| h.logical(&sizes).round() as u32);
                Some((*edge, said.unwrap_or(*height)))
            }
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
        self.sized_window(id, &self.sizes_of(id), 1.0)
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
        self.remembered.size(self.window_remember_key(id)?)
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
        self.remembered.set_size(&key, (logical(w), logical(h)));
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
    /// a user interaction produced (a turned knob, a moved slider). Marks all
    /// of the window changed ([`damage`]): a door that changes one widget is
    /// [`widget_kind_mut`](Self::widget_kind_mut).
    pub fn window_def_mut(&mut self, id: i32) -> Option<&mut Widget> {
        let tree = self.window_defs.get_mut(&id)?;
        self.damage.entry(id).or_default().all();
        Some(tree)
    }

    /// **Widget `id` of window `def` changed**, and nothing else of it.
    pub(crate) fn damage_widget(&mut self, def: i32, id: i32) {
        self.damage.entry(def).or_default().widget(id);
    }

    /// **All of window `def` changed**.
    pub(crate) fn damage_whole(&mut self, def: i32) {
        self.damage.entry(def).or_default().all();
    }

    /// **All of every window changed**: what the host's look, sizes or
    /// clipboard reach.
    pub(crate) fn damage_all(&mut self) {
        let defs: Vec<i32> = self.window_defs.keys().copied().collect();
        for def in defs {
            self.damage_whole(def);
        }
    }

    /// What changed in window `def` since its picture was drawn: nothing,
    /// where nothing was marked.
    pub(crate) fn damage(&self, def: i32) -> Option<&damage::Damage> {
        self.damage.get(&def)
    }

    /// **Window `def`'s picture is drawn as it stands**: a whole frame, or one
    /// that drew the parts its marks named.
    pub(crate) fn damage_drawn(&mut self, def: i32) {
        let Some(drawn) = self.damage.remove(&def) else {
            return;
        };
        for &id in drawn.grown() {
            if let Some(tree) = self.window_defs.unmarked(def)
                && let Some(widget) = tree.find_mut(id)
                && let Some(el) = widget.kind.as_element_mut()
            {
                el.grown_drawn();
            }
        }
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

    /// [`widget_kind`](Self::widget_kind), mutably -- the write half of an
    /// edit. Marks that widget changed and nothing else of the window
    /// ([`damage`]).
    pub fn widget_kind_mut(&mut self, def_id: i32, widget_id: i32) -> Option<&mut WidgetKind> {
        Some(&mut self.widget_mut(def_id, widget_id)?.kind)
    }

    /// **Window `id`'s tree, for what changes nothing it draws or says
    /// itself what it moved**: a tick (what moves in it on its own or as it
    /// is fed, and the GPU slots it fills, answered as [`live::Moved`] for
    /// the front to ask the frame that draws it), and the reports a
    /// gesture's end takes out of its elements. Marks nothing.
    pub(crate) fn tree_unmarked(&mut self, id: i32) -> Option<&mut Widget> {
        self.window_defs.unmarked(id)
    }

    /// Widget `widget_id` of window `def_id`, mutably: what a gesture on it
    /// reaches, its layers included. Marks that widget changed and nothing
    /// else of the window ([`damage`]).
    pub(crate) fn widget_mut(&mut self, def_id: i32, widget_id: i32) -> Option<&mut Widget> {
        let widget = self.window_defs.get_mut(&def_id)?.find_mut(widget_id)?;
        self.damage.entry(def_id).or_default().widget(widget_id);
        Some(widget)
    }

    /// Widget `widget_id` of window `def_id`, mutably, for **a hand's step
    /// on what it holds**: marks it held, which the frame draws where the
    /// element says what it holds was and is (`Element::in_hand`), and as a
    /// whole widget where it says nothing ([`damage`]).
    pub(crate) fn widget_held_mut(&mut self, def_id: i32, widget_id: i32) -> Option<&mut Widget> {
        let widget = self.window_defs.get_mut(&def_id)?.find_mut(widget_id)?;
        self.damage.entry(def_id).or_default().held_step(widget_id);
        Some(widget)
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
        let header = header::place(tree, self.headers_docked.get(&def_id).copied(), area, m);
        let area = header::content(header.as_ref(), area);
        let area = status::content(tree, self.status_away.contains(&def_id), area, m);
        menubar::content(tree, area, m)
    }

    /// **Where window `def_id`'s header is** ([`header`]), when it names an
    /// element whose strip is its header.
    pub(crate) fn header_place(&self, def_id: i32, fb_w: u32, fb_h: u32) -> Option<header::Place> {
        let area = clausters_gui_draw::rect::Rect::new(0.0, 0.0, fb_w as f32, fb_h as f32);
        header::place(
            self.window_def(def_id)?,
            self.headers_docked.get(&def_id).copied(),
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
            dock_stay,
            closable,
            modified,
            dock_tip,
            dock_icon,
            ..
        }) = self.window_def(def_id).map(|tree| &tree.kind)
        {
            look.tab = *dock_tab;
            look.fold = *dock_fold;
            look.stay = *dock_stay;
            look.closable = *closable;
            look.modified = *modified;
            look.tip = dock_tip.clone();
            look.icon = dock_icon.clone();
        }
        fn holds_dock(widget: &Widget) -> bool {
            matches!(widget.kind, WidgetKind::Dock { .. }) || widget.children.iter().any(holds_dock)
        }
        look.docked = self.window_def(def_id).is_some_and(holds_dock);
        look
    }

    /// Whether window `def_id` names a header ([`header::element`]): what a
    /// dock fills its panel's bar with.
    pub fn window_header(&self, def_id: i32) -> bool {
        self.window_def(def_id).and_then(header::element).is_some()
    }

    /// **What the header of window `def_id` does, as the entries of a menu**
    /// ([`header::entries`]): what a dock's menu about that window leads
    /// with. A pick is performed by [`gestures::header_command`].
    pub fn header_entries(&self, def_id: i32) -> Vec<menu::Entry> {
        let tree = self.window_def(def_id);
        tree.and_then(header::entries)
            .map(|(_, entries)| entries)
            .unwrap_or_default()
    }

    /// Where the dock of pane `def_id` has its header (`None`: a band of its
    /// own, if it names one). Answers whether it changed.
    pub(crate) fn set_header_docked(&mut self, def_id: i32, at: Option<dock::Docked>) -> bool {
        let was = match at {
            Some(at) => self.headers_docked.insert(def_id, at),
            None => self.headers_docked.remove(&def_id),
        };
        was != at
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
            self.status_away.contains(&def_id),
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
        let area = status::content(tree, self.status_away.contains(&def_id), window, m);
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
        let (mut wanted, mut of_apps): (Vec<i32>, Vec<i32>) = Default::default();
        for (def, tree) in self.window_defs.iter() {
            let own = self.window_sources.contains_key(def);
            collect_audio_buses(tree, if own { &mut of_apps } else { &mut wanted });
        }
        for (bus, on) in turned(&self.watched_buses, &wanted) {
            self.send_to_player(watch_msg(bus, on));
        }
        self.watched_buses = wanted;
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        if let Some(audio) = &mut self.audio {
            for (bus, on) in turned(&self.app_watched_buses, &of_apps) {
                let _ = audio.ask(audio_app::ToApp::Watch { bus, on });
            }
        }
        self.app_watched_buses = of_apps;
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

/// What has to be asked to go from the buses recorded `was` to `now`: each to
/// start, then each to stop.
fn turned(was: &[i32], now: &[i32]) -> Vec<(i32, bool)> {
    let new = now.iter().filter(|bus| !was.contains(bus));
    let gone = was.iter().filter(|bus| !now.contains(bus));
    new.map(|bus| (*bus, true))
        .chain(gone.map(|bus| (*bus, false)))
        .collect()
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
