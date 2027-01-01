//! The host's leg to the **audio server**, in the browser: the two carriers and
//! what comes back over them.
//!
//! A bound widget bypasses the script here exactly as it does natively -- its
//! value goes straight to the audio server -- and the two carriers are the
//! deployment's, not the protocol's: [`WsServerLink`] to a separate `--ws`
//! server, [`PageServerLink`] to an in-page worklet engine. Both encode through
//! the one door.
//!
//! What the browser does *not* have is the shared-memory segment, and that is
//! the whole difference from the native leg: a live bus arrives as a
//! `/bus_stream` subscription and a tap window as `/bus_tapStream`, both
//! re-diffed whenever the trees change, so the page asks for exactly what it
//! draws -- once per turn rather than once per change, since a document builds
//! its canvases in one synchronous pass (`WebApp::schedule_stream_sync`).

use super::*;

use crate::host::front::SlotsMut;
use crate::host::front::leg::ServerLeg;
use crate::host::replies::Front;
use crate::host::widget::element::SlotKey;

/// The host's audio-server leg over a browser `WebSocket` to a `--ws` server.
/// Bidirectional: outbound frames carry bound-widget values and the host's own
/// requests (`/bus_stream`, `/buffer_query`, `/buffer_getRange`); inbound frames (the server's
/// replies and streamed `/bus_stream.reply` snapshots) are forwarded into the event loop
/// as [`WebEvent::ServerInbound`] and decode through the one `decode_packet`
/// door. Frames sent before the socket opens are buffered and flushed on open,
/// so a `connect` immediately followed by interaction does not drop values.
pub struct WsServerLink {
    socket: web_sys::WebSocket,
    open: Rc<Cell<bool>>,
    pending: Rc<RefCell<Vec<Vec<u8>>>>,
}

impl WsServerLink {
    /// Opens a WebSocket to `url` (e.g. `ws://127.0.0.1:57120`) for `host` --
    /// the instance whose leg this is, since a page may hold several and each
    /// reaches its own server.
    pub(crate) fn connect(url: &str, host: HostId) -> Result<Self, String> {
        let socket = web_sys::WebSocket::new(url).map_err(|e| format!("{e:?}"))?;
        socket.set_binary_type(web_sys::BinaryType::Arraybuffer);
        let open = Rc::new(Cell::new(false));
        let pending: Rc<RefCell<Vec<Vec<u8>>>> = Rc::new(RefCell::new(Vec::new()));
        // On open: mark open and flush whatever was buffered before the handshake.
        let socket2 = socket.clone();
        let open2 = open.clone();
        let pending2 = pending.clone();
        let on_open = Closure::<dyn FnMut()>::new(move || {
            open2.set(true);
            for frame in pending2.borrow_mut().drain(..) {
                let _ = socket2.send_with_u8_array(&frame);
            }
            log("audio-server WebSocket open");
        });
        socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        on_open.forget();
        // Inbound: each binary frame is one OSC packet from the audio server
        // (a streamed `/bus_stream.reply`, a `/buffer_query.reply`/`/buffer_getRange.reply` reply, a `/fail`),
        // forwarded to the app through the event-loop proxy.
        let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(
            move |event: web_sys::MessageEvent| {
                let Ok(buffer) = event.data().dyn_into::<js_sys::ArrayBuffer>() else {
                    return; // non-binary frames carry nothing of ours
                };
                let bytes = match super::files::bytes_of(&js_sys::Uint8Array::new(&buffer)) {
                    Ok(bytes) => bytes,
                    Err(why) => {
                        return log(&format!("a reply of the server's was not read: {why}"));
                    }
                };
                if let Some(proxy) = web_proxy() {
                    let _ = proxy.send_event(HostEvent::To(host, WebEvent::ServerInbound(bytes)));
                }
            },
        );
        socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        on_message.forget();
        Ok(Self {
            socket,
            open,
            pending,
        })
    }

    /// Sends one OSC message as a binary frame (one packet per frame, the
    /// WebSocket wire format the audio server speaks), buffering until the
    /// socket is open.
    pub fn send(&self, msg: OscMessage) -> std::io::Result<()> {
        let bytes = encode(&OscPacket::Message(msg))
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
        if self.open.get() {
            self.socket
                .send_with_u8_array(&bytes)
                .map_err(|e| std::io::Error::other(format!("{e:?}")))?;
        } else {
            self.pending.borrow_mut().push(bytes);
        }
        Ok(())
    }
}

/// The host's audio-server leg to the **in-page engine** (the AudioWorklet
/// backend): outbound OSC packets are handed to a page-registered JS callback
/// (which forwards them to the worklet's MessagePort); inbound replies arrive
/// through [`GuiBridge::server_reply`]. The whole audio server lives in the
/// same tab -- no process, no socket, no headers.
pub struct PageServerLink {
    pub(super) callback: js_sys::Function,
}

impl PageServerLink {
    /// Sends one OSC message by invoking the page's callback with the encoded
    /// bytes (a fresh `Uint8Array` per call; the page may transfer it onward).
    pub fn send(&self, msg: OscMessage) -> std::io::Result<()> {
        let bytes = encode(&OscPacket::Message(msg))
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
        let array = js_sys::Uint8Array::from(bytes.as_slice());
        self.callback
            .call1(&JsValue::NULL, &array)
            .map_err(|e| std::io::Error::other(format!("{e:?}")))?;
        Ok(())
    }
}

/// What one subscription to a set of buses holds.
#[derive(Default)]
pub(super) struct Subscribed {
    /// The buses, sorted, so a tree change only subscribes again when the set
    /// actually changed.
    pub(super) buses: Vec<i32>,
    /// How many were left out, so the log says so when it *changes* rather
    /// than once per canvas: a document's opening pass re-derives the
    /// subscription per canvas, and a line each would bury the one thing worth
    /// reading.
    dropped: usize,
}

impl WebApp {
    /// What the page holds of the subscription `command` names.
    fn subscribed(&mut self, command: &str) -> &mut Subscribed {
        match command {
            "/bus_levelStream" => &mut self.levels_streamed,
            _ => &mut self.streamed,
        }
    }

    /// Subscribes the audio server to exactly the buses the drawing canvases
    /// read live, replacing this client's previous subscription, or cancels
    /// when none are left: the control buses with `/bus_stream` and the levels
    /// of audio buses with `/bus_levelStream`, one rule for both. Skipped
    /// without a server leg; `ConnectServer` re-runs it once the leg exists.
    pub(super) fn sync_bus_stream(&mut self, command: &'static str, mut wanted: Vec<i32>) {
        // The subscription is the union over every visible canvas, so what is
        // asked for grows with the document. Past the server's ceiling the
        // whole request is refused and the previous subscription kept, which
        // would leave the page streaming a set nobody can name: better to ask
        // for as much as the carrier takes, in the order the canvases opened
        // (the demand walk is sorted by def id), and say what was left out.
        let dropped = live::clamp_stream_set(&mut wanted, self.stream_bus_cap);
        if dropped != self.subscribed(command).dropped {
            self.subscribed(command).dropped = dropped;
            if dropped == 0 {
                log(&format!(
                    "{command}: every bus the canvases read is subscribed again"
                ));
            } else {
                log(&format!(
                    "{command}: {dropped} of {} buses left unsubscribed -- this \
                 server carries {} per subscription to this client, and the \
                 widgets reading the rest will hold their last value \
                 (raise it with --max-stream-buses, or the page engine's \
                 maxStreamBuses)",
                    wanted.len() + dropped,
                    self.stream_bus_cap,
                ));
            }
        }
        if wanted == self.subscribed(command).buses {
            return;
        }
        let Some(server) = self.host.server() else {
            return;
        };
        let mut args = Vec::with_capacity(wanted.len() + 1);
        if wanted.is_empty() {
            args.push(OscType::Int(0)); // periodMs 0: cancel
        } else {
            args.push(OscType::Int(live::STREAM_PERIOD_MS));
            args.extend(wanted.iter().map(|&bus| OscType::Int(bus)));
        }
        match server.send(OscMessage {
            addr: command.into(),
            args,
        }) {
            Ok(()) => {
                log(&format!("{command} subscription: {wanted:?}"));
                self.subscribed(command).buses = wanted;
            }
            Err(e) => log(&format!("failed to (re)subscribe {command}: {e}")),
        }
    }

    /// Subscribes the audio server to exactly the audio taps the drawing
    /// canvases' oscilloscopes read (`/bus_tapStream`, replacing this client's
    /// previous subscription), sized to the largest raw window any of them
    /// needs; cancels when none are left. Skipped without a server leg.
    pub(super) fn sync_tap_stream(&mut self, wanted: Vec<i32>, frames: usize) {
        if (wanted.clone(), frames) == self.tap_streamed {
            return;
        }
        let Some(server) = self.host.server() else {
            return;
        };
        let mut args = Vec::with_capacity(wanted.len() + 2);
        if wanted.is_empty() {
            args.push(OscType::Int(0)); // periodMs 0: cancel
            args.push(OscType::Int(0));
        } else {
            args.push(OscType::Int(live::STREAM_PERIOD_MS));
            args.push(OscType::Int(frames as i32));
            args.extend(wanted.iter().map(|&tap| OscType::Int(tap)));
        }
        match server.send(OscMessage {
            addr: "/bus_tapStream".into(),
            args,
        }) {
            Ok(()) => {
                log(&format!(
                    "/bus_tapStream subscription: {wanted:?} x{frames}"
                ));
                self.tap_streamed = (wanted, frames);
            }
            Err(e) => log(&format!("failed to (re)subscribe /bus_tapStream: {e}")),
        }
    }

    /// Routes one decoded OSC packet from the audio server (the WS leg): the
    /// streamed `/bus_stream.reply` snapshots into [`StreamedBuses`], the buffer replies
    /// into the shared fetch machine, as the native `handle_server_packet`
    /// routes what its carriers bring.
    pub(super) fn on_server_inbound(&mut self, bytes: &[u8]) {
        let packet = match decode_packet(bytes) {
            Ok(p) => p,
            Err(e) => return log(&format!("malformed OSC packet from the server: {e}")),
        };
        let OscPacket::Message(msg) = packet else {
            return; // bundles are not used on the reply path
        };
        // The ids, the multitrack's waiting steps and the buffer replies are
        // read once for both fronts ([`Front::on_server_reply`]); a page has
        // one server leg and no player apart from it. What is left is this
        // front's own.
        if self.on_server_reply(crate::host::instance::Leg::Server, &msg) {
            return;
        }
        match msg.addr.as_str() {
            // A node was made or freed (on any client): the trees are asked
            // for now rather than on the next beat, as a window does.
            "/node_start" | "/node_end" => {
                let open = self.visible_defs();
                self.query_trees(&open);
            }
            "/bus_stream.reply" => {
                if !self.stream_seen {
                    self.stream_seen = true;
                    log(&format!("bus stream flowing: {:?}", msg.args));
                }
                for pair in msg.args.chunks(2) {
                    if let [OscType::Int(index), OscType::Float(value)] = pair
                        && *index >= 0
                    {
                        self.buses.set(*index as usize, *value);
                    }
                }
                self.buses.snapshot();
            }
            "/bus_levelStream.reply" => {
                for pair in msg.args.chunks(2) {
                    if let [OscType::Int(bus), OscType::Float(level)] = pair {
                        self.buses.set_level(*bus, *level);
                    }
                }
            }
            "/bus_tapStream.reply" => {
                // (tap, stream position, raw LE f32 blob): the newest window
                // of one tap; store it for the tick to align and draw.
                if let (Some(OscType::Int(tap)), Some(OscType::Blob(bytes))) =
                    (msg.args.first(), msg.args.get(2))
                {
                    let samples: Vec<f32> =
                        clausters_core::wire::osc::blob_samples(bytes).collect();
                    // The position the window ends at: what retention appends
                    // by, so a slow tick never stretches the history.
                    let at = match msg.args.get(1) {
                        Some(OscType::Long(p)) => *p as u64,
                        Some(OscType::Int(p)) => *p as u64,
                        _ => 0,
                    };
                    self.taps.set(*tap, samples, at);
                }
            }
            "/clock_query.reply" => {
                // (samples, rate, ...): keep the rate for window sizing and
                // the sample counter for the timeline playhead.
                if let Some(OscType::Long(samples)) = msg.args.first() {
                    self.buses.set_clock(*samples as f64);
                }
                if let Some(OscType::Double(rate)) = msg.args.get(1) {
                    self.server_rate = *rate;
                    // Window sizes may change with the real rate known, so the
                    // tap windows are re-derived -- through the same queue the
                    // trees use, which is the only door that talks to the
                    // server about subscriptions.
                    self.schedule_stream_sync();
                }
            }
            "/transport_query.reply" => {
                // Field 7 is `positionSample`: where the transport is **in the
                // multitrack**, which is what a playhead draws when the host was
                // told to read the multitrack. The browser's stand-in for the
                // segment's own field, polled on the same tick the device
                // clock is.
                if let (Some(OscType::Long(samples)), Some(OscType::Int(transport))) =
                    (msg.args.get(7), msg.args.get(12))
                {
                    let transport = (*transport).max(0) as usize;
                    match crate::host::live::transport_reading(&msg.args) {
                        // the clock and the pass the position is carried on by
                        Some(reading) => self.buses.set_reading(transport, reading),
                        None => self.buses.set_position(transport, *samples as f64),
                    }
                }
                // A push may be a transport starting to roll, or one that
                // stands moved: the tick comes back for it
                // ([`Host::transport_ticks`]), and one that stands lets it go
                self.retick();
            }
            "/server_query.reply" => {
                // The last field (appended, so a shorter reply is an older
                // server and not an error) is what this client may list in one
                // `/bus_stream` -- the server's ceiling already clamped to the
                // carrier this leg reads over.
                if let Some(OscType::Int(cap)) = msg.args.get(14)
                    && *cap > 0
                {
                    self.stream_bus_cap = *cap as usize;
                    // Re-derive: the set already asked for may have been
                    // truncated against the floor, or may now fit.
                    self.streamed.buses.clear();
                    self.levels_streamed.buses.clear();
                    self.schedule_stream_sync();
                }
            }
            "/fail" => {
                log(&format!("audio server replied /fail: {:?}", msg.args));
                // A refused subscription is not a subscription, and the host
                // re-sends only when its own set changes -- so believing the
                // send is what would freeze every meter on the page until a
                // widget happened to come or go. Forget it, take the ceiling
                // the refusal names, and ask again for what fits.
                if let Some(OscType::String(addr)) = msg.args.first()
                    && (addr == "/bus_stream" || addr == "/bus_levelStream")
                {
                    if let Some(OscType::String(why)) = msg.args.get(1)
                        && let Some(cap) = live::refused_stream_cap(why)
                    {
                        self.stream_bus_cap = cap;
                        self.subscribed(addr).buses.clear();
                        self.schedule_stream_sync();
                    } else if addr == "/bus_stream" {
                        self.streamed.buses.clear();
                        self.schedule_stream_sync();
                    }
                }
            }
            _ => {}
        }
    }

    /// **Asks for the spans the last frame could not draw** on this canvas: a
    /// view zoomed finer than its summary left the span it was asked for on
    /// its slot, and this turns that note into a `/buffer_getRange`.
    ///
    /// One download per buffer is in flight at a time (the fetch machine's own
    /// bound), and nothing is asked while the zoom stays above the bucket --
    /// where the summary is the right answer and already on screen.
    ///
    /// The summary walks are ticked here too, for the same reason and against
    /// the same clock: a multitrack of a summary that never came back is asked for
    /// again rather than leaving a hole in the picture.
    pub(super) fn fetch_wanted_spans(&mut self, def_id: i32) {
        self.ask_owed_spans(&[def_id]);
        // **A conversation with the server keeps the canvas drawing.** The tick
        // above is this canvas' frame, so a page that has asked for a take and
        // then stands still would never notice a lost reply or take the slot a
        // finished download freed: the picture would fill in when the pointer
        // happened to move.
        if self.fetches.clocked() {
            self.request_redraw(def_id);
        }
    }

    /// Encodes `msg` and pushes it to the outbox for client `to` to drain
    /// ([`ClientId::Web`]): the page's own script's goes to every client of
    /// the page, as a page with one client had it. Also logs a short summary
    /// so events are visible without a JS OSC decoder.
    pub(super) fn queue_to(&self, to: ClientId, msg: OscMessage) {
        log(&format!("-> {} {:?}", msg.addr, msg.args));
        let peer = match to {
            ClientId::Web(peer) => peer,
            _ => 0,
        };
        match encode(&OscPacket::Message(msg)) {
            Ok(bytes) => self.outbox.borrow_mut().push_back((peer, bytes)),
            Err(e) => log(&format!("failed to encode an outbound packet: {e}")),
        }
    }
}

/// The browser front's part of the server leg: a canvas's slots live in
/// its render state, and a resource that lands before its GPU is up waits
/// for it.
impl ServerLeg for WebApp {
    const NO_SERVER: &'static str =
        "waveform references a server buffer but no --ws server is connected";

    fn fetches(&mut self) -> &mut BufferFetches {
        &mut self.fetches
    }

    fn place_slot(&mut self, def_id: i32, at: (i32, SlotKey), data: Loaded) -> Option<usize> {
        self.place_bulk_at(def_id, at, data);
        None
    }

    fn slots_mut(&mut self, def_id: i32) -> Option<SlotsMut<'_>> {
        Some(self.canvases.get_mut(&def_id)?.render.as_mut()?.slots_mut())
    }
}
