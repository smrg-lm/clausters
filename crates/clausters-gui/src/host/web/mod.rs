//! The browser entry point: a live GUI host driven over the binding surface and
//! WebSocket.
//!
//! This is the wasm twin of the native windowed front (`gui`, which this build
//! does not compile). It runs
//! the **real** [`Host`] (the same protocol dispatch, tree, bindings and
//! `forward`), renders through the shared [`super::frame::render`], and handles
//! pointer interaction through the shared [`super::interact`] primitives -- so a
//! browser window opens, updates and emits events exactly as the desktop does.
//! Only the carrier and the page glue are new:
//!
//! - a **binding surface** ([`GuiBridge`]) the in-page JS feeds OSC packets into
//!   (a `/gui_def`, `/gui_set`, `/gui_bind`, ...) and drains `/gui_event`/
//!   `/gui_closed`/`/gui_info` out of, all as raw OSC bytes through the one
//!   [`decode_packet`]/encode door;
//! - a [`WsServerLink`]: the host's audio-server leg over the browser-native
//!   `WebSocket` to a `--ws` server, so a bound widget bypasses the script in the
//!   browser too.
//!
//! There is no in-process engine in the browser (that is native-only); the
//! browser always drives a *separate* `--ws` audio server.

#![cfg(target_arch = "wasm32")]

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use clausters_core::osc::{OscMessage, OscPacket, OscType, decode_packet, encode};
use wasm_bindgen::prelude::*;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::Key;
use winit::platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys, WindowExtWebSys};
use winit::window::{Window, WindowId};

use crate::canvas::CanvasView;
use crate::gpu::Gpu;
use crate::peaks::MultiPyramid;
use crate::spectrogram::Stft;
use crate::view::Renderers;
use crate::waveform::WaveformData;

use super::activity::{Count, Reason};
use super::fetch::BufferFetches;
use super::frame::{self, Batches, SlotAt, SpectrogramSlot, WaveformSlot};
use super::gestures::{GestureCtx, GestureEffect, Gestures};
use super::live::{self, StreamedBuses, StreamedTaps};

use super::widget::Widget;
use super::widget::element::{Live, Loaded, SlotKind};
use super::{BusSource, ClientId, Host, HostEffect, ServerLink};

#[cfg(feature = "apps")]
pub(crate) mod apps_engine;
mod bridge;
mod bulk;
mod canvas;
mod capture;
mod clipboard;
mod compose;
mod disk;
mod dock;
#[cfg(feature = "apps")]
#[cfg(all(feature = "apps", feature = "notation"))]
pub(crate) mod engraver;
mod files;
mod input;
#[cfg(feature = "midi")]
mod midi;
mod recent;
mod serverleg;
mod store;
mod threads;

pub use bridge::{GuiBridge, bundle_boot_packets, start};
use canvas::{CanvasSlot, WindowRender};
pub use serverleg::{PageServerLink, WsServerLink};

/// The default canvas size; a fed GuiDef lays out into it (the layout uses the
/// framebuffer size, not the def's declared `w`/`h`).
const CANVAS_SIZE: (u32, u32) = (480, 420);

/// Logs a line to the browser console (a full `tracing` wasm shim is out of scope).
fn log(msg: &str) {
    web_sys::console::log_1(&msg.into());
}

/// Writes a status line into the page's `#note` element (if present), so a
/// failure the user must act on (no GPU adapter at all) is visible without the
/// console.
fn set_status(msg: &str) {
    if let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("note"))
    {
        el.set_text_content(Some(msg));
    }
}

/// Which host instance on this page an event is for.
///
/// A page holds one host by default and one is what a served page ever asks
/// for, but the count is not a property of the page: it is one per caller of
/// [`start`]. See [`WebHosts`] for why the instance -- and not the page -- is the
/// unit that owns a widget-id space and an audio-server leg.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct HostId(u32);

impl std::fmt::Display for HostId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "host {}", self.0)
    }
}

/// **What an instance sends the page**, each packet with the client of
/// the page it is for: the event loop writes it, its bridge drains it.
type Outbox = Rc<RefCell<VecDeque<(u32, Vec<u8>)>>>;

/// One [`WebEvent`] addressed to its instance, plus the two that manage the set
/// itself.
///
/// The event loop owns the instances, so a new one cannot be inserted by a
/// call: it arrives as `Add`, like everything else. That costs nothing
/// observable -- every [`GuiBridge`] method already goes through the proxy, so a
/// packet sent immediately after [`start`] queues behind the `Add` in order.
enum HostEvent {
    /// Take a new instance into the set, with the outbox its bridge drains.
    Add { id: HostId, outbox: Outbox },
    /// Drop an instance: its canvases, its GPU slots, its tick and its
    /// audio-server leg go with it.
    Remove(HostId),
    /// One event for one instance.
    To(HostId, WebEvent),
}

/// What the binding surface and the async GPU hand the running app, through the
/// winit web event loop's proxy (single-threaded, so the non-`Send` `Gpu` and
/// the byte buffers move freely).
enum WebEvent {
    /// Give this def a canvas of its own. `canvas` is the element the page
    /// created for it; `None` asks winit to append one to `<body>`, which is
    /// what a page that never attaches anything gets.
    Attach {
        def_id: i32,
        canvas: Option<web_sys::HtmlCanvasElement>,
    },
    /// Drop this def's canvas: its surface, its GPU slots and its live state go.
    Detach(i32),
    /// The element's box changed size, in device pixels, with the ratio that
    /// produced them (an `ResizeObserver` box and `devicePixelRatio`): the page
    /// reports both, because the product alone cannot be undone and the host
    /// needs the ratio to resolve its logical sizes.
    Resize {
        def_id: i32,
        width: u32,
        height: u32,
        scale: f32,
    },
    /// The element entered or left the viewport (`IntersectionObserver`).
    SetVisible { def_id: i32, visible: bool },
    /// The tab was put in the background or brought back
    /// (`visibilitychange`).
    PageShown,
    /// The page's window gained the platform's focus, or lost it.
    Activated(bool),
    /// The page hands the dock its canvas: every window becomes a pane
    /// of it.
    Dock(web_sys::HtmlCanvasElement),
    /// The dock's canvas changed size, as [`WebEvent::Resize`] says of
    /// a def's.
    DockResize { width: u32, height: u32, scale: f32 },
    /// The async device for a shell's canvas -- the dock's or a floating
    /// panel's -- is ready.
    DockGpuReady(crate::host::dock::Which, Box<Gpu>),
    /// The async WebGPU device for one canvas is ready.
    /// Boxed: a `Gpu` is ~276 bytes and every other variant is a handful, so
    /// carrying it inline would size the whole event queue to it.
    GpuReady { def_id: i32, gpu: Box<Gpu> },
    /// Re-derive the server subscriptions from the current trees and send
    /// whatever changed -- queued by [`WebApp::schedule_stream_sync`] and
    /// coalesced, so a document that opens forty canvases in one pass asks
    /// once rather than forty times.
    SyncStreams,
    /// The caret's blink came to its next phase ([`WebApp::ensure_blink`]).
    Blink,
    /// Ask the server for what the bound widgets write
    /// ([`crate::host::readback`]): the read-back interval's beat.
    ReadBack,
    /// One inbound OSC packet from the in-page binding surface (a `/gui_*`),
    /// and the page's number for the client that sent it
    /// ([`ClientId::Web`]).
    Inbound(u32, Vec<u8>),
    /// Attach the audio-server leg to this `--ws` URL (for bound widgets).
    ConnectServer(String),
    /// Attach the audio-server leg to the in-page engine: outbound packets go
    /// to this page-registered callback (replies via `server_reply`).
    ConnectPage(js_sys::Function),
    /// A packet of the page's client `0` for the applications' engine
    /// ([`GuiBridge::engine_send`]).
    #[cfg(feature = "apps")]
    EngineSend(u32, Vec<u8>),
    /// Samples a page decoded for the applications' engine
    /// ([`GuiBridge::engine_samples`]).
    #[cfg(feature = "apps")]
    EngineSamples {
        token: u32,
        index: u32,
        channels: u32,
        rate: f64,
        samples: Vec<f32>,
    },
    /// Who hears the applications' engine ([`GuiBridge::on_engine`]).
    #[cfg(feature = "apps")]
    OnEngine(js_sys::Function),
    /// One inbound OSC packet from the audio server over the WS leg (a streamed
    /// `/bus_stream.reply`, a `/buffer_query.reply`/`/buffer_getRange.reply` reply, a `/fail`).
    ServerInbound(Vec<u8>),
    /// The animation tick (a `setInterval` at ~30 fps while the window has live
    /// widgets): advance the scope histories and repaint.
    Tick,
    /// The host did something on its own -- opened a window in answer to a
    /// gesture -- and its effects wait to be carried out ([`Host::take_effects`]).
    HostEffects,
    /// A `fetch` of a waveform/plot URL completed and decoded (the browser's
    /// bulk path: `path`/`cache` resolve against the page origin).
    BulkReady {
        def_id: i32,
        widget_id: i32,
        data: Loaded,
    },
    /// The page's answerer answered a list's question (`disk`), in the
    /// server's reply format: read as a server's reply is.
    DiskReply(Vec<u8>),
    /// A change of the storage an element asked for came to its end
    /// (`files`).
    Changed {
        def_id: i32,
        widget_id: i32,
        ask: crate::host::files::ChangeAsk,
        result: Result<(), String>,
    },
    /// A directory an element asked for has been listed (`files`).
    Listed {
        def_id: i32,
        widget_id: i32,
        ticket: u64,
        result: Result<crate::host::files::Listing, String>,
    },
    /// **The browser's `paste` landed for `to`**, with the text it carried
    /// (`clipboard`).
    Pasted {
        to: clipboard::PasteTo,
        text: Option<String>,
    },
    /// The paste key was pressed for `to` and let through to the browser
    /// (`clipboard`).
    PasteKey { to: clipboard::PasteTo },
    /// A moment after it, for a browser that fired no `paste`.
    PasteKeyLate { def_id: i32 },
    /// The browser's clipboard was read for a paste that waited on it:
    /// the text, or `None` where the read was refused.
    ClipboardRead {
        def_id: i32,
        verb: String,
        text: Option<String>,
    },
    /// A file an element asked for has been read (`files`).
    Read {
        def_id: i32,
        widget_id: i32,
        ticket: u64,
        result: Result<Vec<u8>, String>,
    },
    /// A window's capture, or the dock's, was written into the page's
    /// storage, or was not (`capture`): what is left is to say so.
    Captured {
        of: capture::CaptureOf,
        path: String,
        result: Result<(), String>,
    },
    /// The MSAA sample count canvases attached from here on are drawn with
    /// (the browser form of the native `[gui] msaa`).
    Msaa(u32),
    /// The share of the audio server's ids this host allocates from (the
    /// browser form of the native `--id-share`).
    IdShare(u32, u32),
    /// The bytes of one MIDI message, from one of the browser's inputs or from
    /// the page (`midi`).
    #[cfg(feature = "midi")]
    Midi(Vec<u8>),
    /// The browser answered the request for its MIDI inputs: the access, or
    /// why there is none.
    #[cfg(feature = "midi")]
    MidiAccess(Result<web_sys::MidiAccess, String>),
    /// Text the hidden composition field produced -- a typed letter, an
    /// accented one a dead key finished, an IME's output, a paste (`compose`).
    Typed { def_id: i32, text: String },
    /// A key that field saw which was **not** text: an editing key, Tab,
    /// Escape, or the letter of a chord, with the modifiers the browser
    /// reported on it.
    ComposedKey { def_id: i32, key: String, mods: u8 },
}

/// The browser host application: the live [`Host`], one [`CanvasSlot`] per
/// `window`-rooted def, and the shared outbox the binding surface drains.
struct WebApp {
    /// Which instance this is, for the events its own closures send back
    /// (`Gpu::new`'s hand-off, the tick, a bulk fetch, the WS leg's
    /// `onmessage`) -- all four are built inside this struct's methods, so the
    /// id is always at hand where a proxy is taken.
    id: HostId,
    host: Host,
    /// The text the browser's clipboard last handed over (`clipboard`).
    clipboard_text: clipboard::Text,
    /// The windows whose paste key waits for the browser's `paste`.
    paste_keys: std::collections::HashSet<i32>,
    outbox: Outbox,
    /// **Who hears what the applications' engine says to the page's
    /// clients** ([`GuiBridge::on_engine`]): its replies and its installs.
    #[cfg(feature = "apps")]
    engine_listener: Option<js_sys::Function>,
    /// The client whose packet is being answered: where a reply goes
    /// ([`HostEffect::Reply`]), the page's own script between packets.
    asker: ClientId,
    /// **The client each window was defined by**, where its events go
    /// ([`WebApp::origin`]).
    origins: HashMap<i32, ClientId>,
    /// One canvas per `window`-rooted def, keyed by its def id.
    canvases: HashMap<i32, CanvasSlot>,
    /// The reverse index winit's per-window events route through.
    by_winit: HashMap<WindowId, i32>,
    /// **Captures waiting for their picture to be read**: the canvas, the
    /// path and when to give up waiting, on the page's clock.
    capturing: Vec<(i32, String, f64, ClientId)>,
    /// Whether the event loop resumed -- a window can only be created after it,
    /// so an `attach` that arrives first waits here.
    resumed: bool,
    pending_attach: Vec<(i32, Option<web_sys::HtmlCanvasElement>)>,
    /// **The dock**, once the page handed it a canvas
    /// ([`GuiBridge::dock`](bridge::GuiBridge)): every window a pane of
    /// it.
    dock: Option<dock::WebShell>,
    /// The dock's canvas, handed over before the loop resumed.
    pending_dock: Option<web_sys::HtmlCanvasElement>,
    /// The windows taken out of the dock into canvases of their own, which
    /// stay out until they are put back.
    undocked: std::collections::HashSet<i32>,
    /// **The floating panels**: each window taken out of the dock, drawn
    /// under its panel's bar in a canvas of its own.
    floats: HashMap<i32, dock::WebShell>,
    /// The pointer's shapes drawn from an icon, made once: a page's cursor
    /// picture is in CSS pixels, one size at every density.
    cursors: crate::host::pointer::Cursors,
    /// Live control-bus values streamed from the audio server (`/bus_stream` ->
    /// `/bus_stream.reply`), the browser's [`BusSource`] for meters/scopes/canvases.
    buses: Arc<StreamedBuses>,
    /// The bus set currently subscribed with `/bus_stream` (sorted), so a tree
    /// change only resubscribes when the set actually changed.
    streamed: Vec<i32>,
    /// The newest `/bus_tapStream.reply` window per tap -- the browser's source for
    /// audio-rate scopes, read on the tick exactly as the native front reads
    /// the segment's tap rings.
    taps: Arc<StreamedTaps>,
    /// The `(taps, window frames)` currently subscribed with `/bus_tapStream`,
    /// so a tree change only resubscribes when they actually changed.
    tap_streamed: (Vec<i32>, usize),
    /// Whether this page has registered for the server's notifications
    /// (`/server_notify 1`). It is what `/buffer_touched` rides on -- an edit
    /// another peer made to a buffer this page draws -- and it is sent once,
    /// the first time a tree names a server buffer, exactly as the native
    /// front sends it when a window draws one.
    notified: bool,
    /// How many buses one `/bus_stream` subscription may list on this leg --
    /// the server's own ceiling as it applies to *this* client's carrier, read
    /// from `/server_query.reply` when the leg connects.
    ///
    /// It matters because the subscription is the union over every visible
    /// canvas: a document grows the set, so a page can walk into the ceiling
    /// by opening widgets rather than by asking for anything unusual. Until
    /// the reply lands the historical floor stands
    /// ([`live::INITIAL_STREAM_BUS_CAP`]), and a refusal lowers it -- the
    /// host's belief about what it subscribed is what decides whether it ever
    /// asks again.
    stream_bus_cap: usize,
    /// Whether a subscription re-derivation is already queued for the end of
    /// this turn, so a burst of tree changes schedules one.
    stream_sync_pending: bool,
    /// The caret's phase last drawn, and in which canvas, and when the
    /// timer set for its next change runs out ([`Host::caret_due`]).
    caret_drawn: Option<(i32, bool)>,
    blink_at: Option<f64>,
    /// **Frames are being drawn at rest**: a dock's capture draws its panes
    /// with what opens over them standing ([`crate::host::motion`]).
    still: bool,
    /// How many buses the last subscription had to leave out, so the log says
    /// so when it *changes* rather than once per canvas: a document's opening
    /// pass re-derives the subscription per canvas, and a line each would bury
    /// the one thing worth reading.
    stream_dropped: usize,
    /// The server's sample rate (from `/clock_query.reply`, requested when the leg
    /// connects); `0.0` until known -- window sizing then assumes 48 kHz.
    server_rate: f64,
    /// The animation tick, running while the current def has live widgets
    /// (meter/scope/canvas).
    tick: Option<Interval>,
    /// The read-back interval, running while a server is attached and a
    /// canvas is open ([`crate::host::readback`]).
    read_back: Option<Interval>,
    /// The document's `visibilitychange` listener: a tab put in the
    /// background hides every canvas in it, as scrolling one away does.
    _visibility: Option<Listener>,
    /// The page's window gaining and losing the platform's focus: what tells
    /// a window that asked for it (`activation`) that it came back.
    _focus: Option<Listener>,
    _blur: Option<Listener>,
    /// How long the last tick was, for whatever advances in time.
    tick_clock: live::TickClock,
    /// Whether the first streamed `/bus_stream.reply` snapshot was logged (one line as
    /// evidence the bus stream is flowing; logging every frame would spam).
    stream_seen: bool,
    /// The server-buffer fetch machine (`/buffer_query` -> chunked `/buffer_getRange`),
    /// shared with the native front; requests ride the WS leg.
    fetches: BufferFetches,
    /// The canvases keeping their last frame while a picture is stale.
    hold: crate::host::replies::PictureHold,
    /// What a MIDI message's bytes go through to become notes.
    #[cfg(feature = "midi")]
    midi: crate::host::midi::Reader,
    /// The browser's MIDI inputs, listened to while some canvas holds an
    /// element that reads live MIDI.
    #[cfg(feature = "midi")]
    midi_device: midi::MidiDevice,
    /// Whether a refused access was already reported (a tree change may ask
    /// again, and saying so every time is noise).
    #[cfg(feature = "midi")]
    midi_warned: bool,
}

impl WebApp {
    fn new(id: HostId, outbox: Outbox) -> Self {
        let mut host = Host::new();
        // The same wasm runs everywhere, so the platform is the browser's to
        // say: on a Mac the menus show Cmd where the table says Ctrl.
        host.keys.on_mac(canvas::on_mac());
        // Text is drawn with the face the host carries, as a native window's
        // is, until a page hands another over (`/gui_font`).
        #[cfg(feature = "font-atlas")]
        host.load_default_face();
        // A list of segments over files is read from the page's storage.
        host.set_disk_link(Box::new(disk::WebDisk::new(id)));
        // Its named GuiDefs are kept in the page's storage, as a native
        // host keeps them in its data directory.
        host.store_defs(store::PageStore::open());
        // What a hand used is kept there too, as a native host keeps it in
        // its data directory.
        host.keep_recent(Box::new(recent::PageKeep::open()));
        // Text crosses to the browser's clipboard and back (`clipboard`).
        let clipboard_text = clipboard::Text::default();
        host.clipboard
            .attach(Box::new(clipboard::PageClipboard(clipboard_text.clone())));
        // An application's thread wakes the loop when it has said something.
        #[cfg(feature = "apps")]
        host.set_app_wake(threads::wake(id.0));
        Self {
            id,
            host,
            clipboard_text,
            paste_keys: Default::default(),
            outbox,
            #[cfg(feature = "apps")]
            engine_listener: None,
            asker: ClientId::Web(0),
            origins: HashMap::new(),
            canvases: HashMap::new(),
            by_winit: HashMap::new(),
            capturing: Vec::new(),
            resumed: false,
            pending_attach: Vec::new(),
            dock: None,
            pending_dock: None,
            undocked: Default::default(),
            floats: HashMap::new(),
            cursors: Default::default(),
            buses: Arc::new(StreamedBuses::default()),
            streamed: Vec::new(),
            taps: Arc::new(StreamedTaps::default()),
            tap_streamed: (Vec::new(), 0),
            notified: false,
            stream_bus_cap: live::INITIAL_STREAM_BUS_CAP,
            stream_dropped: 0,
            stream_sync_pending: false,
            caret_drawn: None,
            blink_at: None,
            still: false,
            server_rate: 0.0,
            tick: None,
            read_back: None,
            _visibility: Listener::on_document("visibilitychange", move || {
                if let Some(proxy) = web_proxy() {
                    let _ = proxy.send_event(HostEvent::To(id, WebEvent::PageShown));
                }
            }),
            _focus: Listener::on_window("focus", move || {
                if let Some(proxy) = web_proxy() {
                    let _ = proxy.send_event(HostEvent::To(id, WebEvent::Activated(true)));
                }
            }),
            _blur: Listener::on_window("blur", move || {
                if let Some(proxy) = web_proxy() {
                    let _ = proxy.send_event(HostEvent::To(id, WebEvent::Activated(false)));
                }
            }),
            tick_clock: Default::default(),
            stream_seen: false,
            fetches: BufferFetches::default(),
            hold: Default::default(),
            #[cfg(feature = "midi")]
            midi: Default::default(),
            #[cfg(feature = "midi")]
            midi_device: Default::default(),
            #[cfg(feature = "midi")]
            midi_warned: false,
        }
    }

    /// Handles one inbound OSC packet (from the binding surface) through the real
    /// protocol dispatch, then carries out the effects: open/redraw the window,
    /// queue replies for the page to drain.
    fn on_inbound(&mut self, event_loop: &ActiveEventLoop, from: u32, bytes: &[u8]) {
        let packet = match decode_packet(bytes) {
            Ok(p) => p,
            Err(e) => return log(&format!("malformed OSC packet from the page: {e}")),
        };
        let from = ClientId::Web(from);
        let effects = self.host.handle_packet(packet, from);
        // what answers the packet goes to who sent it
        self.asker = from;
        self.apply_effects(event_loop, effects);
        self.asker = ClientId::Web(0);
    }

    /// **The client whose window `def` is**: the one that defined it, as a
    /// native window keeps its origin; the page's own script for a window
    /// nobody linked defined.
    pub(super) fn origin(&self, def: i32) -> ClientId {
        self.origins.get(&def).copied().unwrap_or(ClientId::Web(0))
    }

    /// Carries out what the host asks of this front: open or redraw a window,
    /// queue a reply for the page to drain.
    /// **What the applications' engine said to the page's clients**, handed
    /// to the page's listener ([`GuiBridge::on_engine`]): a reply as
    /// `("reply", peer, bytes)`, an install as `("samples", token, null or
    /// why not)`.
    #[cfg(feature = "apps")]
    fn tell_engine_clients(&mut self) {
        for said in self.host.take_engine_said() {
            match said {
                crate::host::EngineSaid::Reply { peer, bytes } => {
                    let bytes = js_sys::Uint8Array::from(&bytes[..]);
                    self.tell_engine("reply", peer, &bytes.into());
                }
                crate::host::EngineSaid::Samples { token, result } => {
                    let why = match result {
                        Ok(()) => JsValue::NULL,
                        Err(e) => JsValue::from_str(&e),
                    };
                    self.tell_engine("samples", token as u32, &why);
                }
            }
        }
    }

    /// One thing the applications' engine said, to the page's listener.
    #[cfg(feature = "apps")]
    fn tell_engine(&self, kind: &str, id: u32, value: &JsValue) {
        if let Some(listener) = &self.engine_listener
            && let Err(e) =
                listener.call3(&JsValue::NULL, &JsValue::from_str(kind), &id.into(), value)
        {
            log(&format!("the engine's listener threw: {e:?}"));
        }
    }

    fn apply_effects(&mut self, event_loop: &ActiveEventLoop, effects: Vec<HostEffect>) {
        for effect in effects {
            match effect {
                HostEffect::Reply(msg) => self.queue_to(self.asker, msg),
                HostEffect::Send { to, msg } => self.queue_to(to, msg),
                HostEffect::Emit { def_id, message } => self.queue_to(self.origin(def_id), message),
                HostEffect::OpenWindow(id) => {
                    // the window's events go to the client that defined it
                    self.origins.insert(id, self.asker);
                    log(&format!("/gui_def {id}: opened from the page"));
                    // a pane attached before its def knows its title now
                    self.retitle_pane(id);
                    // A page that fed a `/gui_def` without attaching a canvas
                    // gets one appended, as the single-canvas host always did.
                    if !self.canvases.contains_key(&id) {
                        self.attach(event_loop, id, None);
                    }
                    // What a redefine may keep of the pictures: the slots,
                    // and what each view read (`frame::carry_slots`).
                    let pictures = self.canvases.get_mut(&id).map(|slot| {
                        let reads = std::mem::take(&mut slot.reads);
                        let slots = slot.render.as_mut().map(|render| {
                            (
                                std::mem::take(&mut render.waveforms),
                                std::mem::take(&mut render.spectrograms),
                            )
                        });
                        slot.clear_def_state();
                        (reads, slots)
                    });
                    self.fetches.drop_def(id); // rebuild semantics on a re-/gui_def
                    self.build_resources(id);
                    self.request_redraw(id);
                    let refs = self.start_bulk(id);
                    if let Some((before, Some((waveforms, spectrograms)))) = pictures
                        && let Some(render) =
                            self.canvases.get_mut(&id).and_then(|s| s.render.as_mut())
                    {
                        let _ =
                            frame::carry_slots(&before, &refs, waveforms, &mut render.waveforms);
                        frame::carry_spectrograms(
                            &before,
                            &refs,
                            spectrograms,
                            &mut render.spectrograms,
                        );
                        for (wid, total) in
                            frame::take_totals(&render.waveforms, &render.spectrograms)
                        {
                            self.host.set_take_total(wid, total);
                        }
                    }
                    self.on_tree_changed();
                }
                // a pane, or a window taken out of the dock, is the host's:
                // it goes with its window, as a window of the platform does
                HostEffect::CloseWindow(id) if self.is_pane(id) || self.undocked.contains(&id) => {
                    self.drop_own(id);
                    self.undocked.remove(&id);
                    self.fetches.drop_def(id);
                    self.on_tree_changed();
                }
                HostEffect::CloseWindow(id) => {
                    if let Some(slot) = self.canvases.get_mut(&id) {
                        slot.clear_def_state();
                        slot.request_redraw();
                    }
                    self.fetches.drop_def(id);
                    self.on_tree_changed();
                }
                // a page's window is a canvas in it: scrolled into view
                HostEffect::Raise(id) => {
                    if let Some(canvas) = self.canvases.get(&id).and_then(|s| s.window.canvas()) {
                        canvas.scroll_into_view();
                        let _ = canvas.focus();
                    }
                }
                // a page's window has no title bar: its canvas is labelled
                HostEffect::Retitle(id) => {
                    if let (Some(canvas), Some(title), false) = (
                        self.canvases.get(&id).and_then(|s| s.window.canvas()),
                        self.host.window_title(id),
                        self.is_pane(id),
                    ) {
                        let _ = canvas.set_attribute("aria-label", &title);
                    }
                    self.retitle_pane(id);
                }
                HostEffect::Redraw(id) => {
                    if self.canvases.contains_key(&id) {
                        // A `/gui_set` may have retargeted a meter/scope `bus`:
                        // re-derive the subscription (a no-op when unchanged).
                        self.on_tree_changed();
                        self.request_redraw(id);
                    }
                }
                // A live prop is a reading: nothing it writes retargets a
                // source, and the canvas' picture stands.
                HostEffect::RedrawLive(id) => {
                    if let Some(slot) = self.canvases.get(&id) {
                        slot.request_redraw_live();
                    }
                }
                // a script's step, said done once it is performed, so the
                // next waits for what it asked of an application
                HostEffect::Perform { window, verb } => {
                    self.perform_verb(window, &verb);
                    self.host.performed(window);
                }
                HostEffect::Pointer {
                    window,
                    kind,
                    x,
                    y,
                    mods,
                } => {
                    self.pointer(window, kind, x, y, mods);
                    self.host.performed(window);
                }
                HostEffect::Keys { window, keys, mods } => {
                    self.keys(window, keys, mods);
                    self.host.performed(window);
                }
                HostEffect::Capture { window, path } => self.capture(window, path),
                // a page reaches a server over a WebSocket, as
                // `GuiBridge.connectServer` attaches one; a segment is the
                // native host's
                HostEffect::Server { addr, .. } => {
                    if addr.starts_with("ws://") || addr.starts_with("wss://") {
                        self.connect_server(&addr);
                    } else {
                        log(&format!(
                            "/gui_server {addr}: a page reaches its server over ws:// or its own engine"
                        ));
                    }
                }
                HostEffect::Dock { seq, call } => self.dock_call(event_loop, seq, call),
                HostEffect::DockClose(close) => self.dock_closed(close),
            }
        }
    }

    /// The defs currently drawing: one canvas each, and in the viewport.
    ///
    /// Everything that costs something per frame or per packet -- the tick, the
    /// `/bus_stream` and `/bus_tapStream` subscriptions -- is derived from exactly
    /// this set, which is what makes a scrolled-away component free.
    ///
    /// A tab in the background shows nothing, so it has no visible canvas.
    pub(super) fn visible_defs(&self) -> Vec<i32> {
        if page_hidden() {
            return Vec::new();
        }
        let mut ids: Vec<i32> = self
            .canvases
            .iter()
            .filter(|(_, slot)| slot.visible)
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// A freshly attached server leg (WS or in-page) holds no subscription:
    /// forget the old ones and subscribe the current tree's buses and taps
    /// (WS frames queue until the socket opens, so sending now is safe).
    /// `/clock_query` fetches the rate the oscilloscope windows are sized with;
    /// the host's own attach (`Host::on_link_attached`) registers for node
    /// ends and sends `/server_query`, whose reply also carries the ceiling on
    /// how many buses one subscription may list -- this leg's own, since the
    /// answer depends on the carrier.
    /// The audio-server leg over a WebSocket to `url`.
    fn connect_server(&mut self, url: &str) {
        match WsServerLink::connect(url, self.id) {
            Ok(link) => {
                self.host.set_server_link(ServerLink::Ws(link));
                log(&format!("audio-server leg connecting to {url}"));
                self.on_server_attached();
            }
            Err(e) => log(&format!("cannot open audio-server WebSocket {url}: {e}")),
        }
    }

    fn on_server_attached(&mut self) {
        self.streamed.clear();
        self.tap_streamed = (Vec::new(), 0);
        if let Some(server) = self.host.server() {
            let _ = server.send(OscMessage {
                addr: "/clock_query".into(),
                args: vec![],
            });
        }
        self.host.on_link_attached();
        self.on_tree_changed();
    }

    /// Re-derives everything that follows from the current tree's live widgets:
    /// the `/bus_stream` and `/bus_tapStream` subscriptions on the WS leg and the
    /// animation tick. Called on open/close/redraw and after the server leg
    /// attaches; cheap (a tree walk) and idempotent, so calling it eagerly is
    /// fine.
    fn on_tree_changed(&mut self) {
        // The tick is local and settles now; the subscriptions are messages,
        // and they wait for the end of the turn (see `schedule_stream_sync`).
        self.ensure_tick(self.tick_wanted());
        self.ensure_read_back();
        self.schedule_stream_sync();
        self.ensure_notify_for_transports();
        self.note_demand();
        // ...and a directory a newly defined chooser shows.
        self.start_listings();
        // ...and the MIDI inputs an element that listens is waiting on.
        #[cfg(feature = "midi")]
        self.sync_midi();
    }

    /// Queues one subscription re-derivation for the end of this JavaScript
    /// turn, if none is queued already.
    ///
    /// A page builds its document in **one synchronous pass** -- forty canvases
    /// opened in a loop, each a tree change -- while the engine cannot answer
    /// anything until its next serving turn. Sending per change made that
    /// forty subscriptions, each replacing the one before it, none of them yet
    /// acknowledged: correct, and forty round trips to reach the set the last
    /// one already carried. A zero-delay timeout is exactly the coalescing
    /// window that pass needs -- everything synchronous lands in one request,
    /// and a change that arrives in its own turn still goes out immediately.
    fn schedule_stream_sync(&mut self) {
        if self.stream_sync_pending {
            return;
        }
        let Some(window) = web_sys::window() else {
            return;
        };
        let host = self.id;
        let callback = Closure::once_into_js(move || {
            if let Some(proxy) = web_proxy() {
                let _ = proxy.send_event(HostEvent::To(host, WebEvent::SyncStreams));
            }
        });
        match window
            .set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0)
        {
            Ok(_) => self.stream_sync_pending = true,
            // No timer: ask now rather than never.
            Err(e) => {
                log(&format!("cannot queue the subscription sync: {e:?}"));
                self.sync_streams();
            }
        }
    }

    /// **The caret's blink**: the canvas holding one is drawn when it
    /// changes phase, and one timer of no repeat wakes the page for the next
    /// change -- nothing ticks for it.
    fn ensure_blink(&mut self) {
        let now = js_sys::Date::now();
        let Some((def, due)) = self.host.caret_due(now) else {
            if let Some((def, false)) = self.caret_drawn.take() {
                // the caret left while hidden: drawn as it stands
                self.request_redraw(def);
            }
            return;
        };
        let phase = (def, self.host.caret_shown(def, now));
        if self.caret_drawn != Some(phase) {
            self.caret_drawn = Some(phase);
            self.request_redraw(def);
        }
        if self.blink_at.is_some_and(|at| at > now && at <= due) {
            return;
        }
        let Some(window) = web_sys::window() else {
            return;
        };
        let host = self.id;
        let callback = Closure::once_into_js(move || {
            if let Some(proxy) = web_proxy() {
                let _ = proxy.send_event(HostEvent::To(host, WebEvent::Blink));
            }
        });
        let wait = (due - now).ceil().max(1.0) as i32;
        if window
            .set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), wait)
            .is_ok()
        {
            self.blink_at = Some(due);
        }
    }

    /// Sends whatever the current trees ask of the server that is not already
    /// subscribed -- the queued half of [`Self::on_tree_changed`], and the one
    /// place the subscriptions are derived from.
    fn sync_streams(&mut self) {
        self.stream_sync_pending = false;
        let demand = self.demand();
        self.sync_bus_stream(demand.buses);
        self.sync_tap_stream(demand.taps, demand.tap_frames);
    }

    /// What the drawing canvases ask of the server and of the frame clock --
    /// the union over the **visible** set, so a scrolled-away component drops
    /// out of it. The derivation itself is platform-agnostic
    /// ([`live::demand`]), natively tested.
    ///
    /// Whether the tick runs and whether a playhead is polled are the host's
    /// reading of each window ([`Host::tree_demand`]), the one the desktop
    /// ticks by: a meter that reads nothing and a playhead over a transport
    /// that stands ask for neither.
    fn demand(&self) -> live::LiveDemand {
        let visible = self.visible_defs();
        let trees: Vec<&Widget> = visible
            .iter()
            .filter_map(|def| self.host.window_def(*def))
            .collect();
        let mut demand = live::demand(trees, self.host.timelines(), self.server_rate);
        let reasons: Vec<Reason> = visible
            .iter()
            .flat_map(|def| self.host.tree_demand(*def, true))
            .collect();
        demand.animated = !reasons.is_empty();
        demand.playhead = reasons.contains(&Reason::Playhead);
        demand
    }

    /// **A page drawing a transport registers for notifications**: the
    /// server pushes every change of a transport to the clients that asked,
    /// and that push is what lets a playhead over a stopped one stop polling.
    fn ensure_notify_for_transports(&mut self) {
        if self.notified || self.host.server().is_none() {
            return;
        }
        if self
            .visible_defs()
            .iter()
            .any(|def| !self.host.transports_drawn(*def).is_empty())
        {
            self.notified = true;
            self.send_to_server(OscMessage {
                addr: "/server_notify".into(),
                args: vec![OscType::Int(1)],
            });
        }
    }

    /// Starts or stops the ~30 fps animation tick to match the drawing
    /// canvases: running while any has live widgets (meter/scope/canvas),
    /// stopped otherwise. The tick advances the scope histories and repaints --
    /// the browser twin of the native `about_to_wait` frame timer, driven by
    /// `setInterval` because `std::time::Instant` does not exist on wasm.
    fn ensure_tick(&mut self, animated: bool) {
        let Some(window) = web_sys::window() else {
            return;
        };
        match (animated, self.tick.is_some()) {
            (true, false) => {
                let host = self.id;
                let closure = Closure::<dyn FnMut()>::new(move || {
                    if let Some(proxy) = web_proxy() {
                        let _ = proxy.send_event(HostEvent::To(host, WebEvent::Tick));
                    }
                });
                match window.set_interval_with_callback_and_timeout_and_arguments_0(
                    closure.as_ref().unchecked_ref(),
                    live::STREAM_PERIOD_MS,
                ) {
                    Ok(id) => {
                        self.tick = Some(Interval {
                            window,
                            id,
                            _closure: closure,
                        })
                    }
                    Err(e) => log(&format!("cannot start the animation tick: {e:?}")),
                }
            }
            (false, true) => self.tick = None,
            _ => {}
        }
    }

    /// Starts or stops the read-back interval: running while a server is
    /// attached and a canvas is open, at the period the native front asks at.
    /// Each beat asks only when some bound widget is read back, so a binding
    /// made after the tree changed is read back too.
    fn ensure_read_back(&mut self) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let wanted = self.host.server().is_some() && !self.canvases.is_empty();
        match (wanted, self.read_back.is_some()) {
            (true, false) => {
                let host = self.id;
                let closure = Closure::<dyn FnMut()>::new(move || {
                    if let Some(proxy) = web_proxy() {
                        let _ = proxy.send_event(HostEvent::To(host, WebEvent::ReadBack));
                    }
                });
                match window.set_interval_with_callback_and_timeout_and_arguments_0(
                    closure.as_ref().unchecked_ref(),
                    crate::host::readback::READ_BACK_MS as i32,
                ) {
                    Ok(id) => {
                        self.read_back = Some(Interval {
                            window,
                            id,
                            _closure: closure,
                        })
                    }
                    Err(e) => log(&format!("cannot start reading bound widgets back: {e:?}")),
                }
            }
            (false, true) => self.read_back = None,
            _ => {}
        }
    }

    /// One beat of the read-back: what every bound widget writes, and the
    /// tree every `nodetree` shows, asked for.
    ///
    /// Of the visible canvases: one scrolled away or in a hidden tab is read
    /// back by nobody until it is seen again.
    fn read_back_now(&mut self) {
        let Some(server) = self.host.server() else {
            return;
        };
        let open = self.visible_defs();
        for msg in self.host.read_back_asks(&open) {
            let _ = server.send(msg);
        }
        for def in &open {
            if self.host.reads_back(&[*def]) {
                self.host.count(*def, Count::ReadBack);
            }
        }
        self.query_trees(&open);
    }

    /// **The trees the `nodetree`s of `open` show, asked for**
    /// ([`node_trees`](crate::host::node_trees)): on the read-back's beat,
    /// and at once when a node starts or ends.
    pub(super) fn query_trees(&mut self, open: &[i32]) {
        let Some(server) = self.host.server() else {
            return;
        };
        for msg in self.host.tree_asks(open) {
            let _ = server.send(msg);
        }
        for def in open {
            if !self.host.tree_groups(&[*def]).is_empty() {
                self.host.count(*def, Count::TreeQuery);
            }
        }
    }

    /// One animation tick: push a fresh streamed-bus sample into every scope's
    /// rolling history and refresh the audio-rate scopes' triggered windows
    /// from the `/bus_tapStream.reply` store (time-based, exactly like the native tick),
    /// then repaint.
    fn on_tick(&mut self) {
        // The counters some visible playhead is drawn from: the device clock,
        // and each transport whose position one reads -- only while it can
        // move ([`Host::transport_ticks`]).
        let mut wants_device: Vec<i32> = Vec::new();
        let mut wants_transports: Vec<(usize, Vec<i32>)> = Vec::new();
        let dt = self.tick_clock.delta();
        // Applied after the loop: registering an axis' length borrows the
        // host, which the loop holds a tree of.
        let mut extents: Vec<(i32, frame::Extent)> = Vec::new();
        let mut ticked: Vec<(i32, bool)> = Vec::new();
        for def in self.visible_defs() {
            // **Only a canvas that asks is ticked**: one whose tree has
            // nothing that can move costs the tick nothing.
            if self.host.tree_demand(def, true).is_empty() {
                continue;
            }
            let Some(slot) = self.canvases.get_mut(&def) else {
                continue;
            };
            let Some(tree) = self.host.window_def_mut(def) else {
                continue;
            };
            let source = live::StreamedSource {
                buses: self.buses.clone(),
                taps: self.taps.clone(),
            };
            live::update_retention(
                tree,
                self.server_rate,
                live::retention_window(self.server_rate, 0),
                |tap, out| source.read_bus_at(tap, out),
                &mut slot.histories,
            );
            let moved = live::tick_tree(
                tree,
                &Live {
                    bus: Some(&source),
                    sample_rate: self.server_rate,
                    dt,
                    histories: &slot.histories,
                },
            );
            extents.extend(refresh_slots(slot, tree));
            ticked.push((def, moved));
        }
        self.host.apply_extents(extents);
        self.host.settle_transports();
        for (def, moved) in ticked {
            self.host.count(def, Count::Tick);
            // A frame is drawn for what moved ([`live::tick_frame`]): the
            // same rule the desktop draws by.
            let clocks = self.host.head_clocks(def, Some(self.buses.as_ref()));
            let heads = self.host.playheads_moved(def, clocks);
            let frame = self
                .host
                .window_def(def)
                .map_or(live::TickFrame::None, |tree| {
                    live::tick_frame(tree, moved, heads)
                });
            if let Some(slot) = self.canvases.get(&def) {
                match frame {
                    live::TickFrame::Whole => slot.request_redraw(),
                    live::TickFrame::Live => slot.request_redraw_live(),
                    live::TickFrame::None => {}
                }
            }
            // Asked after the tick, so the mutable walk above is over: whether
            // this tree draws a moving playhead is what makes the page poll the
            // engine clock at all.
            if self.host.playhead_ticks(def) {
                if self.host.device_drawn(def) {
                    wants_device.push(def);
                }
                for t in self.host.transports_drawn(def) {
                    if !self.host.transport_ticks(t) {
                        continue;
                    }
                    match wants_transports.iter_mut().find(|(have, _)| *have == t) {
                        Some((_, defs)) => defs.push(def),
                        None => wants_transports.push((t, vec![def])),
                    }
                }
            }
        }
        // A visible playhead needs the engine clock: poll it once per tick (the
        // browser's stand-in for the shm header's sample clock) -- once for the
        // page, however many canvases show one.
        if let Some(server) = self.host.server() {
            // Which counters the lines are drawn from decides which are worth a
            // message: a position is its transport's own to report.
            if !wants_device.is_empty() {
                let _ = server.send(OscMessage {
                    addr: "/clock_query".into(),
                    args: vec![],
                });
            }
            for (transport, _) in &wants_transports {
                let _ = server.send(OscMessage {
                    addr: "/transport_query".into(),
                    args: vec![OscType::Int(*transport as i32)],
                });
            }
            for def in wants_device {
                self.host.count(def, Count::ClockQuery);
            }
            for (_, defs) in wants_transports {
                for def in defs {
                    self.host.count(def, Count::TransportQuery);
                }
            }
        }
        self.advance_edge_scroll();
        self.advance_timers();
        self.advance_dock_timers();
        // **A tick that found the page settled stops itself**: a meter that
        // fell, a transport that stood still after its push.
        self.retick();
    }

    /// **The tick started or stopped as the page needs it, and each
    /// canvas's demand noted with it.** The two are decided together:
    /// a window paced by the display asks for its next frame while its
    /// noted demand holds a moving playhead, so a tick stopped with the
    /// demand left as it was kept a window that stood drawing at the
    /// display's rate (found 2026-11-26: after a paste, a transport's
    /// answer stopped the tick and the window drew whole frames for as
    /// long as the take had left to play).
    fn retick(&mut self) {
        self.ensure_tick(self.tick_wanted());
        self.note_demand();
    }

    /// Whether the page needs its tick: a visible canvas asks for it
    /// ([`Self::demand`]), a gesture timer runs or a clip is held against an
    /// edge.
    fn tick_wanted(&self) -> bool {
        self.demand().animated
            || self.dock_waiting()
            || self.canvases.values().any(|slot| {
                slot.gestures.pending()
                    || slot
                        .cursor
                        .is_some_and(|(cx, _)| slot.gestures.edge_scrolling(cx))
            })
    }

    /// What each canvas ticks for and streams, kept for `/gui_activity`.
    fn note_demand(&mut self) {
        let shown = self.visible_defs();
        for def in self.canvases.keys().copied().collect::<Vec<_>>() {
            let visible = shown.contains(&def);
            let (mut reasons, streamed) = match self.host.window_def(def) {
                Some(tree) if visible => {
                    let mut buses = Vec::new();
                    let mut taps = Vec::new();
                    live::collect_live_buses(tree, &mut buses);
                    live::collect_live_taps(tree, &mut taps);
                    (self.host.tree_demand(def, true), buses.len() + taps.len())
                }
                _ => (Vec::new(), 0),
            };
            if let Some(slot) = self.canvases.get(&def) {
                if slot.gestures.pending() {
                    reasons.push(Reason::Timer);
                }
                if slot
                    .cursor
                    .is_some_and(|(cx, _)| slot.gestures.edge_scrolling(cx))
                {
                    reasons.push(Reason::EdgeScroll);
                }
            }
            if self.fetches.pending_for(def) {
                reasons.push(Reason::Fetching);
            }
            if visible && self.host.server().is_some() && self.host.reads_back(&[def]) {
                reasons.push(Reason::ReadBack);
            }
            self.host.set_demand(def, reasons, visible, streamed);
        }
    }

    /// The frame step of a clip drag held against a lane's edge: pans the view
    /// and carries the clip with it. The tick's own period is the `dt`, so the
    /// scroll runs at the same speed whatever else the frame is doing.
    fn advance_edge_scroll(&mut self) {
        let dt = f64::from(live::STREAM_PERIOD_MS) / 1000.0;
        let dragging: Vec<i32> = self
            .canvases
            .iter()
            .filter(|(_, slot)| {
                // No cursor is not a cursor at the far left: a canvas the
                // pointer is not over edge-scrolls nothing.
                slot.cursor
                    .is_some_and(|(cx, _)| slot.gestures.edge_scrolling(cx))
            })
            .map(|(def, _)| *def)
            .collect();
        for def in dragging {
            let Some((ctx, (cx, cy))) = self.gesture_ctx(def) else {
                continue;
            };
            let Some(slot) = self.canvases.get_mut(&def) else {
                continue;
            };
            let effects = slot.gestures.tick(&mut self.host, &ctx, cx, cy, dt);
            self.apply_gesture_effects(effects);
        }
    }
}

/// The instance's own half of the loop's callbacks. [`WebHosts`] is the
/// [`ApplicationHandler`]: winit takes one, and a page holds several of these.
impl WebApp {
    /// Nothing opens on its own: a canvas exists because the page attached one
    /// (or because a `/gui_def` arrived without one). This only unblocks the
    /// attaches that raced ahead of the loop.
    fn on_resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.resumed = true;
        if let Some(canvas) = self.pending_dock.take() {
            self.open_dock(event_loop, canvas);
        }
        for (def_id, canvas) in std::mem::take(&mut self.pending_attach) {
            self.attach(event_loop, def_id, canvas);
        }
    }

    fn on_user_event(&mut self, event_loop: &ActiveEventLoop, event: WebEvent) {
        match event {
            WebEvent::Attach { def_id, canvas } => self.attach(event_loop, def_id, canvas),
            WebEvent::Detach(def_id) => self.detach(def_id),
            WebEvent::Dock(canvas) => self.open_dock(event_loop, canvas),
            WebEvent::DockResize {
                width,
                height,
                scale,
            } => self.resize_dock(width, height, scale),
            WebEvent::DockGpuReady(which, gpu) => self.dock_gpu_ready(which, *gpu),
            WebEvent::Resize {
                def_id,
                width,
                height,
                scale,
            } => {
                // The page's device-pixel ratio is this canvas' UI scale: the
                // wire's logical sizes resolve against it, once per change.
                self.host.set_ui_scale(def_id, scale);
                let Some(slot) = self.canvases.get_mut(&def_id) else {
                    return;
                };
                // The element owns the box; the host is only told the pixels.
                // winit writes the canvas' backing size, and the surface follows
                // right here rather than waiting for the `Resized` echo.
                let _ = slot
                    .window
                    .request_inner_size(PhysicalSize::new(width, height));
                match slot.render.as_mut() {
                    Some(render) => render.gpu.resize(width, height),
                    None => slot.pending_size = Some((width, height)),
                }
                slot.request_redraw();
            }
            WebEvent::SetVisible { def_id, visible } => {
                let Some(slot) = self.canvases.get_mut(&def_id) else {
                    return;
                };
                if slot.visible == visible {
                    return;
                }
                slot.visible = visible;
                if visible {
                    slot.request_redraw();
                }
                // The subscriptions and the tick follow the visible set: a
                // canvas out of the viewport stops costing server CPU and wire.
                self.on_tree_changed();
            }
            WebEvent::GpuReady { def_id, mut gpu } => {
                // On the web the `<canvas>` is often not laid out yet when
                // `Gpu::new` reads its size (the size is captured before the async
                // adapter/device awaits), so the surface can come up configured to
                // a stale 1x1. Re-read the now-laid-out size and reconfigure before
                // the first frame -- otherwise the clear fills the canvas (a gray
                // backdrop) but every widget lays out into a ~0 px area and nothing
                // visible is drawn. A `Resized` that arrived while the GPU was
                // pending was stashed in `pending_size`; prefer the live size and
                // fall back to it.
                let Some(slot) = self.canvases.get_mut(&def_id) else {
                    return; // detached while the device was coming up
                };
                let size = gpu.window().map(|w| w.inner_size()).unwrap_or_default();
                let (w, h) = if size.width > 0 && size.height > 0 {
                    (size.width, size.height)
                } else {
                    slot.pending_size.unwrap_or((size.width, size.height))
                };
                gpu.resize(w, h);
                let renderers = Renderers::new(&gpu.device, gpu.target());
                let batches = Batches::new(&gpu.device, gpu.target());
                log(&format!(
                    "def {def_id}: GPU device ready on {}; surface {}x{}",
                    gpu.adapter, gpu.config.width, gpu.config.height
                ));
                slot.render = Some(WindowRender {
                    gpu: *gpu,
                    renderers,
                    batches,
                    waveforms: HashMap::new(),
                    spectrograms: HashMap::new(),
                    canvases: HashMap::new(),
                });
                let pending = std::mem::take(&mut slot.pending_bulk);
                self.build_resources(def_id);
                // Bulk data that finished downloading while the device was
                // still coming up gets its GPU slots now.
                for (at, data) in pending {
                    self.place_bulk_at(def_id, at, data);
                }
                self.request_redraw(def_id);
            }
            WebEvent::Inbound(from, bytes) => self.on_inbound(event_loop, from, &bytes),
            WebEvent::ConnectServer(url) => self.connect_server(&url),
            WebEvent::ConnectPage(callback) => {
                self.host
                    .set_server_link(ServerLink::Page(PageServerLink { callback }));
                log("audio-server leg attached to the in-page engine");
                self.on_server_attached();
            }
            WebEvent::ServerInbound(bytes) => self.on_server_inbound(&bytes),
            WebEvent::SyncStreams => self.sync_streams(),
            WebEvent::Blink => self.blink_at = None,
            WebEvent::Tick => self.on_tick(),
            // The subscriptions and the tick follow the page as they follow
            // the viewport, and a tab brought back draws what it shows again.
            WebEvent::PageShown => {
                for def in self.visible_defs() {
                    self.request_redraw(def);
                }
                self.on_tree_changed();
                self.activated(!page_hidden());
            }
            WebEvent::Activated(active) => self.activated(active),
            WebEvent::ReadBack => self.read_back_now(),
            WebEvent::HostEffects => {
                let effects = self.host.take_effects();
                self.apply_effects(event_loop, effects);
                #[cfg(feature = "apps")]
                self.tell_engine_clients();
            }
            #[cfg(feature = "apps")]
            WebEvent::EngineSend(peer, packet) => {
                if let Err(e) = self.host.engine_send(packet, peer) {
                    log(&format!("the applications' engine took no packet: {e}"));
                }
            }
            #[cfg(feature = "apps")]
            WebEvent::EngineSamples {
                token,
                index,
                channels,
                rate,
                samples,
            } => {
                if let Err(e) = self.host.engine_samples(
                    u64::from(token),
                    index as usize,
                    channels as usize,
                    rate,
                    samples,
                ) {
                    self.tell_engine("samples", token, &JsValue::from_str(&e));
                }
            }
            #[cfg(feature = "apps")]
            WebEvent::OnEngine(listener) => self.engine_listener = Some(listener),
            WebEvent::BulkReady {
                def_id,
                widget_id,
                data,
            } => self.on_bulk_ready(def_id, widget_id, data),
            WebEvent::DiskReply(bytes) => self.on_server_inbound(&bytes),
            WebEvent::Listed {
                def_id,
                widget_id,
                ticket,
                result,
            } => self.on_listed(def_id, widget_id, ticket, result),
            WebEvent::Changed {
                def_id,
                widget_id,
                ask,
                result,
            } => self.on_changed(def_id, widget_id, &ask, result),
            WebEvent::Read {
                def_id,
                widget_id,
                ticket,
                result,
            } => self.on_read(def_id, widget_id, ticket, result),
            WebEvent::Pasted { to, text } => {
                if let Some(def) = self.paste_window(to) {
                    self.on_pasted(def, "paste", text);
                }
            }
            WebEvent::PasteKey { to } => {
                if let Some(def) = self.paste_window(to) {
                    self.on_paste_key(def);
                }
            }
            WebEvent::PasteKeyLate { def_id } => self.on_paste_key_late(def_id),
            WebEvent::ClipboardRead { def_id, verb, text } => self.on_pasted(def_id, &verb, text),
            WebEvent::Captured { of, path, result } => match of {
                capture::CaptureOf::Window(def_id, to) => {
                    self.queue_to(to, super::captured(def_id, &path, result.err().as_deref()))
                }
                capture::CaptureOf::Dock(seq, to) => self.queue_to(
                    to,
                    super::dock::call::reply(
                        seq,
                        result
                            .map(|()| serde_json::json!({ "path": path }))
                            .map_err(|e| ("runtime".to_string(), e)),
                    ),
                ),
            },
            #[cfg(feature = "midi")]
            WebEvent::Midi(bytes) => self.on_midi(&bytes),
            #[cfg(feature = "midi")]
            WebEvent::MidiAccess(result) => self.on_midi_access(result),
            WebEvent::Typed { def_id, text } => self.on_typed(def_id, &text),
            WebEvent::ComposedKey { def_id, key, mods } => self.on_composed_key(def_id, &key, mods),
            WebEvent::Msaa(samples) => {
                // A canvas already showing keeps the pass its pipelines were
                // built against, exactly as a native window does: the count is
                // read when a device comes up, and re-attaching applies it.
                self.host.msaa = samples.max(1);
            }
            WebEvent::IdShare(index, of) => {
                let narrowed = clausters_core::ids::IdShare::new(index, of)
                    .and_then(|share| self.host.set_id_share(share));
                if let Err(e) = narrowed {
                    log(&format!("the host cannot take id share {index}/{of}: {e}"));
                }
            }
        }
    }
}

/// The page's host instances behind winit's one [`ApplicationHandler`].
///
/// **The event loop is the only thing a page can hold just one of.** winit
/// refuses a second `EventLoop` -- `RecreationAttempt`, a panic inside the wasm
/// rather than an error a caller could catch -- but it drives any number of
/// windows, which is already how one instance serves a document's canvases. So
/// the loop is built once and memoized in [`WEB_PROXY`], and [`start`] adds an
/// instance to this set rather than starting anything.
///
/// Everything a host *is* lives in [`WebApp`]: its `Host` (and therefore its
/// widget-id space), its audio-server leg, its canvases, buses, taps, tick and
/// fetches. Nothing here is shared, which is the point -- two instances are as
/// independent as two pages, and neither has to partition an id range against
/// the other. The GPU was already per canvas (`Gpu::new` builds one per
/// `CanvasSlot`), so instances add no devices.
/// A running `setInterval` and the closure it calls. Dropping it clears the
/// interval before the closure goes: an instance closed with its tick running
/// would otherwise leave the browser calling a freed closure every period,
/// each call a thrown error, until the page stops answering.
/// Whether the page's tab is in the background (`document.hidden`).
fn page_hidden() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .is_some_and(|d| d.hidden())
}

/// A listener on the document or the window, removed when it is dropped.
struct Listener {
    target: web_sys::EventTarget,
    event: &'static str,
    closure: Closure<dyn FnMut()>,
}

impl Listener {
    fn on_document(event: &'static str, f: impl FnMut() + 'static) -> Option<Self> {
        let document = web_sys::window()?.document()?;
        Self::on(document.into(), event, f)
    }

    fn on_window(event: &'static str, f: impl FnMut() + 'static) -> Option<Self> {
        Self::on(web_sys::window()?.into(), event, f)
    }

    fn on(
        target: web_sys::EventTarget,
        event: &'static str,
        f: impl FnMut() + 'static,
    ) -> Option<Self> {
        let closure = Closure::<dyn FnMut()>::new(f);
        target
            .add_event_listener_with_callback(event, closure.as_ref().unchecked_ref())
            .ok()?;
        Some(Self {
            target,
            event,
            closure,
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self
            .target
            .remove_event_listener_with_callback(self.event, self.closure.as_ref().unchecked_ref());
    }
}

struct Interval {
    window: web_sys::Window,
    id: i32,
    /// Held, never read: what the interval calls until it is cleared.
    _closure: Closure<dyn FnMut()>,
}

impl Drop for Interval {
    fn drop(&mut self) {
        self.window.clear_interval_with_handle(self.id);
    }
}

struct WebHosts {
    apps: HashMap<HostId, WebApp>,
    /// Whether the loop resumed. A window can only be created after it, and an
    /// instance added later has missed the callback -- so it is remembered here
    /// and handed on, or its first canvas would wait for a `resumed` that
    /// already happened.
    resumed: bool,
}

impl WebHosts {
    fn new(id: HostId, outbox: Outbox) -> Self {
        let mut apps = HashMap::new();
        apps.insert(id, WebApp::new(id, outbox));
        Self {
            apps,
            resumed: false,
        }
    }
}

impl ApplicationHandler<HostEvent> for WebHosts {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.resumed = true;
        for app in self.apps.values_mut() {
            app.on_resumed(event_loop);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: HostEvent) {
        match event {
            HostEvent::Add { id, outbox } => {
                let mut app = WebApp::new(id, outbox);
                if self.resumed {
                    app.on_resumed(event_loop);
                }
                self.apps.insert(id, app);
                log(&format!("{id} added ({} on this page)", self.apps.len()));
            }
            HostEvent::Remove(id) => {
                if self.apps.remove(&id).is_some() {
                    log(&format!("{id} closed ({} left)", self.apps.len()));
                }
            }
            HostEvent::To(id, event) => match self.apps.get_mut(&id) {
                Some(app) => {
                    app.on_user_event(event_loop, event);
                    app.finish_captures();
                    app.ensure_blink();
                }
                // A packet for an instance that was closed while it was in
                // flight. Dropping it is the whole handling: the canvases it
                // would have drawn into are gone with it.
                None => log(&format!("event for {id}, which is closed")),
            },
        }
    }

    /// winit addresses a window, not an instance, so the owner is whoever
    /// claims the id. The set is a page's worth of hosts -- units, not
    /// thousands -- and asking them is what keeps the routing correct across
    /// every attach and detach without a second index to maintain.
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let owner = self
            .apps
            .iter()
            .find(|(_, app)| app.owns(id))
            .map(|(host, _)| *host);
        if let Some(app) = owner.and_then(|host| self.apps.get_mut(&host)) {
            app.on_window_event(event_loop, id, event);
            app.ensure_blink();
        }
    }
}

/// One turn of the browser's loop: a timer of no delay, awaited.
pub(super) async fn next_turn() -> Result<(), ()> {
    let window = web_sys::window().ok_or(())?;
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(resolve.unchecked_ref(), 0);
    });
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(|_| ())
}

thread_local! {
    /// The page's one event-loop proxy, so an instance's own closures can reach
    /// the loop for the async GPU hand-off, the tick and the bulk fetches
    /// (winit's web loop is single-threaded). Shared by every instance --
    /// each of its events carries the [`HostId`] it is for.
    ///
    /// It doubles as the record that the loop exists: `Some` means [`start`]
    /// already built it, and the next call adds an instance instead.
    static WEB_PROXY: RefCell<Option<EventLoopProxy<HostEvent>>> = const { RefCell::new(None) };
    /// The source of instance ids, page-wide.
    static NEXT_HOST: Cell<u32> = const { Cell::new(0) };
}

/// **An application of host `host` has said something**: the page's call,
/// from the message the application's thread posted it
/// (`threads::wake`), and the host's effects taken on the loop.
#[cfg(feature = "apps")]
#[wasm_bindgen]
pub fn apps_said(host: u32) {
    if let Some(proxy) = web_proxy() {
        let _ = proxy.send_event(HostEvent::To(HostId(host), WebEvent::HostEffects));
    }
}

/// The proxy every instance-side closure reaches the loop through.
fn web_proxy() -> Option<EventLoopProxy<HostEvent>> {
    WEB_PROXY.with(|p| p.borrow().clone())
}

/// Uploads whatever this canvas' tree has for its GPU slots this tick -- the
/// columns a waterfall just analyzed, the picture an element that got its data
/// rebuilt -- and only what moved, so a still page costs no upload.
///
/// The browser twin of the desktop front's own pass, kept beside the tick that
/// advances the elements rather than inside the render, since an upload is not
/// a drawing decision.
fn refresh_slots(slot: &mut CanvasSlot, tree: &mut Widget) -> Vec<(i32, frame::Extent)> {
    let mut extents = Vec::new();
    let Some(render) = slot.render.as_mut() else {
        return extents;
    };
    frame::fill_slots(
        tree,
        None,
        &render.gpu,
        &render.renderers,
        &mut render.waveforms,
        &mut render.spectrograms,
        &mut extents,
    );
    extents
}
