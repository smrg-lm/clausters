//! The host's server front: the transport carrying the `/gui_*` protocol from
//! the script to the host.
//!
//! Three carriers behind the one [`ClientId`] seam, mirroring the audio
//! server's own: **UDP** (a datagram per packet), **TCP** (length-prefixed
//! frames, [`clausters_net::tcp`], on by default -- the command plane for payloads a
//! datagram cannot carry, a whole `/gui_def` tree first among them) and
//! **WebSocket** ([`clausters_net::ws`], opt-in with `--ws` -- one OSC packet per
//! binary message, the browser's carrier into a native host). Every inbound
//! byte string decodes through the single shared
//! [`clausters_core::wire::osc::decode_packet`] door, is handed to [`Host`], and the
//! replies go back to the requester over the transport it came in on. The
//! serve loop blocks on the UDP socket; a TCP/WS reader thread wakes it with a
//! **zero-length datagram** to the host's own address the moment a frame is
//! queued, the audio server's multiplexing pattern.

use crate::host::diag;
use std::io;
use std::net::{SocketAddr, UdpSocket};

use clausters_core::wire::osc::{OscMessage, OscPacket, encode};

use std::sync::Arc;

use clausters_net::tcp::TcpHub;
use clausters_net::ws::WsHub;
use clausters_net::{ClientSlots, Waker};

use super::super::gestures::{GestureCtx, GestureEffect, Gestures};
use super::super::{ClientId, Host, HostEffect};

/// The default port for the GUI host's server front (UDP and TCP alike).
/// Chosen clear of the audio server's family (UDP/TCP 57110, WebSocket 57120)
/// so both can run on one machine without colliding.
pub const DEFAULT_PORT: u16 = 57210;

/// Binds the script front's TCP leg at `bind` for the headless loop: the
/// hub's reader threads wake `socket` (the front's own UDP socket) with a
/// zero-length datagram whenever a frame is queued. `slots` is the client
/// ceiling the TCP and WebSocket legs share.
pub fn bind_tcp(
    socket: &UdpSocket,
    bind: SocketAddr,
    max_frame: usize,
    slots: Arc<ClientSlots>,
) -> io::Result<TcpHub> {
    clausters_net::tcp::hub(bind, waker(socket)?, max_frame, slots)
}

/// Binds the script front's WebSocket leg at `bind` for the headless loop --
/// same wake pattern as TCP. Where it listens is the caller's: like the audio
/// server's `--ws`, the flag defaults to loopback and an interface is named to
/// widen it (a browser on another machine is a decision, not a side effect of
/// asking for the carrier).
pub fn bind_ws(
    socket: &UdpSocket,
    bind: SocketAddr,
    max_frame: usize,
    slots: Arc<ClientSlots>,
) -> io::Result<WsHub> {
    clausters_net::ws::hub(bind, waker(socket)?, max_frame, slots)
}

fn waker(socket: &UdpSocket) -> io::Result<Waker> {
    Waker::to(clausters_net::loopback(socket.local_addr()?))
}

/// The shortest wait for a datagram: a read timeout of zero is refused.
const MIN_WAIT: std::time::Duration = std::time::Duration::from_millis(1);

/// Runs the **protocol-only** server front -- what `--headless` runs on a
/// machine where no adapter answers -- until an unrecoverable socket error:
/// receive a packet (a UDP datagram, or a framed TCP request drained after the
/// wake datagram), decode it, let `host` interpret it, send each reply back
/// to the sender over its own transport. Single-threaded, like the audio
/// server's command loop. Window effects are logged rather than acted on --
/// this front has no display (the windowed front lives in [`super::super::gui`]); it
/// is for tests, automation and no-display environments.
///
/// **The applications the host holds answer here too.** An application runs
/// on a thread of its own and its answers wait on the host
/// ([`Host::take_effects`]); its thread wakes this loop with the same
/// zero-length datagram the TCP/WS readers send, and every turn carries out
/// what the host produced on its own, as the windowed front's loop does.
pub fn serve(
    mut host: Host,
    socket: UdpSocket,
    mut tcp: Option<TcpHub>,
    mut ws: Option<WsHub>,
) -> io::Result<()> {
    let wake = waker(&socket)?;
    host.set_app_wake(Arc::new(move || wake.wake()));
    let mut buf = vec![0u8; 65536];
    loop {
        let effects = host.take_effects();
        perform(&mut host, effects, None, &socket, &tcp, &ws);
        // Framed TCP/WS requests first: the wake datagram only says "look".
        while let Some((id, bytes)) = tcp.as_mut().and_then(|hub| hub.next_frame()) {
            handle(&mut host, &bytes, ClientId::Tcp(id), &socket, &tcp, &ws);
        }
        while let Some((id, bytes)) = ws.as_mut().and_then(|hub| hub.next_frame()) {
            handle(&mut host, &bytes, ClientId::Ws(id), &socket, &tcp, &ws);
        }
        // a client whose connection closed lets go of its applications
        for id in tcp
            .as_mut()
            .map(|hub| hub.take_disconnects())
            .unwrap_or_default()
        {
            host.client_left(ClientId::Tcp(id));
        }
        for id in ws
            .as_mut()
            .map(|hub| hub.take_disconnects())
            .unwrap_or_default()
        {
            host.client_left(ClientId::Ws(id));
        }
        // a client on UDP that stopped renewing lets go of its windows,
        // looked at again when the next hold runs out
        let now = web_time::Instant::now();
        let lapse = host.lapse_holds(now);
        // and what is unsaved is written down a while after it changed
        let next = lapse.into_iter().chain(host.keep_due(now)).min();
        socket.set_read_timeout(next.map(|t| (t - now).max(MIN_WAIT)))?;
        let (len, from) = match socket.recv_from(&mut buf) {
            Ok(ok) => ok,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
            Err(e) if e.kind() == io::ErrorKind::TimedOut => continue,
            // A previous reply to a now-closed client port can surface as
            // ECONNREFUSED on the next recv (Linux); not fatal.
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => continue,
            Err(e) => return Err(e),
        };
        if len == 0 {
            continue; // a zero-length wake datagram: loop back to drain TCP/WS
        }
        let bytes = buf[..len].to_vec();
        handle(&mut host, &bytes, ClientId::Udp(from), &socket, &tcp, &ws);
    }
}

/// Decodes one packet, runs it through the host, and dispatches the effects --
/// replies routed by the requester's `ClientId`.
fn handle(
    host: &mut Host,
    bytes: &[u8],
    from: ClientId,
    socket: &UdpSocket,
    tcp: &Option<TcpHub>,
    ws: &Option<WsHub>,
) {
    let packet = match clausters_core::wire::osc::decode_packet(bytes) {
        Ok(packet) => packet,
        Err(e) => return diag::warn!("malformed OSC packet from {from}: {e}"),
    };
    let effects = host.handle_packet(packet, from);
    perform(host, effects, Some(from), socket, tcp, ws);
}

/// Carries out `effects`: those of a packet from `from`, or, with no
/// requester, those the host produced on its own (an application's answer
/// names its own destination, and a reply with nobody to go to is dropped).
fn perform(
    host: &mut Host,
    effects: Vec<HostEffect>,
    from: Option<ClientId>,
    socket: &UdpSocket,
    tcp: &Option<TcpHub>,
    ws: &Option<WsHub>,
) {
    let reply = |to: Option<ClientId>, msg: OscMessage| match to {
        Some(to) => send_reply(socket, tcp, ws, to, msg),
        None => diag::info!("{}: nobody asked (headless)", msg.addr),
    };
    // what a gesture's effects say, to the owner or the client that asked
    let tell = |host: &mut Host, effects: Vec<GestureEffect>| {
        for effect in effects {
            if let GestureEffect::Emit {
                def_id,
                widget_id,
                seq,
                args,
            } = effect
            {
                let message = host.event_message(widget_id, seq, args);
                if !host.deliver(def_id, &message) {
                    reply(from, message);
                }
            }
        }
    };
    for effect in effects {
        match effect {
            HostEffect::Reply(msg) => reply(from, msg),
            HostEffect::Send { to, msg } => send_reply(socket, tcp, ws, to, msg),
            // a headless window's events go to whoever is talking to it
            HostEffect::Emit { message, .. } => reply(from, message),
            HostEffect::OpenWindow(id) => {
                diag::info!("gui_def {id}: window requested (headless front: not opening a window)")
            }
            HostEffect::CloseWindow(id) => diag::info!("gui_free {id}: window closed (headless)"),
            HostEffect::Raise(id) => diag::info!("window {id}: brought forward (headless)"),
            // no title bar headless
            HostEffect::Retitle(_) => {}
            // the leg opened as `--server` opens it here: what it sends goes
            // out, and nothing draws what would read the segment
            HostEffect::Server { addr, .. } if addr == "engine" => match host.engine_link(None) {
                Ok((link, _)) => {
                    host.set_server_link(link);
                    host.on_link_attached();
                }
                Err(e) => diag::warn!("/gui_server engine: {e}"),
            },
            HostEffect::Server { addr, .. } => {
                use std::net::ToSocketAddrs;
                match addr
                    .to_socket_addrs()
                    .ok()
                    .and_then(|mut a| a.next())
                    .map(super::client::ServerLeg::connect)
                {
                    Some(Ok(leg)) => {
                        host.set_server_link(crate::host::ServerLink::Udp(leg));
                        host.on_link_attached();
                    }
                    Some(Err(e)) => diag::warn!("/gui_server {addr}: client leg: {e}"),
                    None => diag::warn!("/gui_server {addr}: no address resolved"),
                }
            }
            // nothing to repaint headless
            HostEffect::Redraw(_) | HostEffect::RedrawLive(_) | HostEffect::RedrawParts(_) => {}
            HostEffect::Pointer { window, .. } => {
                diag::info!("gui_pointer {window}: no window to play a hand to (headless)");
                host.performed(window);
            }
            HostEffect::Keys { window, .. } => {
                diag::info!("gui_key {window}: no window to type into (headless)");
                host.performed(window);
            }
            HostEffect::Capture { window, path } => reply(
                from,
                super::super::captured(window, &path, Some("this front draws nothing")),
            ),
            // the view is the window's, seen or not
            HostEffect::ShowPlaced { window, id, secs } => {
                let ctx = GestureCtx::new(window, 1, 1);
                let effects = crate::host::gestures::show_placed(host, &ctx, id, secs);
                tell(host, effects);
            }
            HostEffect::DockClose(_) => diag::info!("the dock closes (headless: there is none)"),
            HostEffect::Dock { seq, .. } => reply(
                from,
                super::super::dock::call::reply(
                    seq,
                    Err(("runtime".into(), "this front draws nothing".into())),
                ),
            ),
            // A verb needs no picture: performed with a context of no size,
            // and what it edits told to the client that asked.
            HostEffect::Perform {
                window,
                verb,
                from: asker,
            } => {
                host.hear(window, &verb, asker);
                let ctx = GestureCtx::new(window, 1, 1);
                let effects = Gestures::default().command(host, &ctx, &verb);
                tell(host, effects);
                host.performed(window);
            }
        }
    }
}

fn send_reply(
    socket: &UdpSocket,
    tcp: &Option<TcpHub>,
    ws: &Option<WsHub>,
    to: ClientId,
    msg: OscMessage,
) {
    let addr = msg.addr.clone();
    let bytes = match encode(&OscPacket::Message(msg)) {
        Ok(bytes) => bytes,
        Err(e) => return diag::warn!("failed to encode {addr}: {e}"),
    };
    match to {
        ClientId::Udp(to) => {
            if let Err(e) = socket.send_to(&bytes, to) {
                diag::warn!("failed to send {addr} to {to}: {e}");
            }
        }
        ClientId::Tcp(id) => {
            if let Some(hub) = tcp {
                hub.reply(id, &bytes);
            }
        }
        ClientId::Ws(id) => {
            if let Some(hub) = ws {
                hub.reply(id, &bytes);
            }
        }
        // The wasm front never reaches the native serve loop, and an
        // application in the process is linked only to a front that draws.
        ClientId::Web(_) => diag::warn!("reply {addr} to a web client on the native front"),
        ClientId::Local => diag::warn!("reply {addr} to a local application with none linked"),
    }
}
