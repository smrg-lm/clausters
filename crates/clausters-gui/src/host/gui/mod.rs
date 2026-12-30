//! The windowed GUI host: winit + wgpu driven by the `/gui_*` protocol.
//!
//! This is the GPU front of the host, with windows on the screen ([`run`]) or
//! drawn offscreen and never shown ([`run_headless`]); the front with no GPU
//! at all is [`super::native::transport`].
//! The OSC transport runs on a **background thread** and forwards every datagram
//! to the winit **main thread** through an [`EventLoopProxy`] (winit owns the
//! main thread; window creation must happen there). The main thread holds the
//! [`Host`] -- the single source of truth for the typed widget trees -- opens an OS
//! window per window-rooted GuiDef, lays each tree into rectangles
//! ([`super::layout`]) and renders it: the heavy `waveform` view into its
//! viewport (the existing [`WaveformView`](crate::waveform::WaveformView)), and
//! the control widgets and chrome through the flat-geometry painter
//! ([`clausters_gui_draw::paint`]) with bitmap text ([`clausters_gui_draw::font`]).
//!
//! Interaction closes the loop: dragging a slider/knob, clicking a button/toggle/
//! menu writes the new value back into the host's tree and emits `/gui_event` to
//! the script that built the window; closing a window emits `/gui_closed`; a live
//! `/gui_set` repaints. Only this module touches winit; a wasm build swaps it for
//! a `<canvas>` surface and the rest is unchanged.
//!
//! The module is split by role, all methods on the one [`app::App`]:
//! [`app`] owns the state and the winit handler, [`front`] is the desktop
//! under the one front ([`crate::host::front`], which reads the host's
//! effects and hands the input to the gesture machine), [`windows`] the
//! window lifecycle, [`capture`] a window's picture written to a file,
//! [`clipboard`] the desktop's clipboard, [`device`] a window's device and
//! what becomes of it when it is lost, [`serverleg`] the audio-server
//! client leg, and `midi` the MIDI input port -- in backticks because that
//! one is behind a feature, and a link into a module a configuration
//! compiles out resolves in one build and not the next.

mod app;
mod capture;
mod clipboard;
mod device;
mod dock;
mod dropped;
mod front;
#[cfg(feature = "midi")]
mod midi;
mod serverleg;
mod windows;

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};

use clausters_net::tcp::TcpConn;
use clausters_net::ws::WsConn;
use clausters_net::{ClientSlots, Event, Inflight};
#[cfg(unix)]
use tracing::info;
use tracing::warn;
use winit::event_loop::{ControlFlow, EventLoop, EventLoopProxy};

use super::{BusSource, ClientId, Host};
use app::App;

/// Repaint period for windows with live (shared-memory-backed) widgets -- ~30 fps,
/// enough for smooth meters/scopes without spinning the CPU.
const FRAME: Duration = Duration::from_millis(33);
/// How often a window with a `nodetree` re-queries the server's tree. Node
/// creation/removal is caught immediately through `/node_start`/`/node_end`; this low-rate
/// poll picks up `/node_set` control changes (which raise no notification).
const NODETREE_POLL: Duration = Duration::from_millis(200);

/// The origin of a window with no script behind it (a standalone's pre-loaded
/// GuiDef): a UDP port-0 placeholder no reply is ever sent to.
const PLACEHOLDER_ORIGIN: ClientId = ClientId::Udp(SocketAddr::new(
    std::net::IpAddr::V4(Ipv4Addr::LOCALHOST),
    0,
));

/// What the background transport threads hand the main (winit) thread.
#[derive(Debug)]
pub enum UserEvent {
    /// One OSC datagram from a script and where it came from (decoded on the main
    /// thread, through the single shared door, to keep all logic on one thread).
    /// This and the two stream frames below each hold a place in the front's
    /// `Inflight` until the loop handles them.
    Osc { from: SocketAddr, bytes: Vec<u8> },
    /// A new TCP connection on the script front: its id and the handle its
    /// replies go out through. The reader threads feed the event loop
    /// directly (no wake datagram needed -- the proxy *is* the wake).
    TcpConnected { id: u64, conn: TcpConn },
    /// One framed OSC packet from TCP connection `id`.
    TcpOsc { id: u64, bytes: Vec<u8> },
    /// TCP connection `id` closed; its write half is dropped.
    TcpDisconnected { id: u64 },
    /// A new WebSocket connection on the script front (`--ws`): its id and
    /// the handle its replies are queued through (the connection thread
    /// writes them -- a WebSocket owns both halves of its socket).
    WsConnected { id: u64, conn: WsConn },
    /// One OSC packet (a binary message) from WebSocket connection `id`.
    WsOsc { id: u64, bytes: Vec<u8> },
    /// WebSocket connection `id` closed; its reply channel is dropped.
    WsDisconnected { id: u64 },
    /// One OSC reply from the audio server (the client leg): `/buffer_query.reply`, `/buffer_getRange.reply`.
    ServerOsc {
        leg: crate::host::instance::Leg,
        bytes: Vec<u8>,
    },
    /// An application's thread has said something: the loop's next turn
    /// takes the host's effects (`Host::take_effects`).
    AppSaid,
    /// **A packet from the application in the process** ([`LocalLink`]),
    /// as it was built: there are no bytes to decode.
    Local(clausters_core::wire::osc::OscPacket),
    /// **The application in the process is done**: the loop ends, and
    /// [`run_local`] returns on the thread that called it.
    LocalQuit,
    /// The device drawing this window or shell is gone, or has no memory
    /// left, and why ([`device`]).
    GpuLost(crate::host::front::device::SurfaceOf, String),
    /// **The desktop prefers dark** (or light, `false`): the look the
    /// reader left to the system follows it ([`crate::host::look`]).
    SystemDark(bool),
}

/// **Follows the desktop's light or dark preference**: what it is now, then
/// every change, as [`UserEvent::SystemDark`], asked of the settings portal on
/// a thread of its own. A desktop that states no preference is light, as a
/// page reads it, and one with no settings portal says nothing, which leaves
/// the look as it is. Only a host on a display asks: a headless one draws the
/// look it was given, every run.
///
/// Linux's alone: Windows and macOS say it through the window library, at the
/// start and as it changes (`app.rs`, `system_theme` and `ThemeChanged`).
#[cfg(target_os = "linux")]
fn follow_color_scheme(proxy: &Proxy) {
    let proxy = proxy.clone();
    let spawned = std::thread::Builder::new()
        .name("color-scheme".into())
        .spawn(move || {
            use ashpd::desktop::settings::{ColorScheme, Settings};
            use futures_util::StreamExt;
            let dark = |scheme: ColorScheme| scheme == ColorScheme::PreferDark;
            pollster::block_on(async {
                let Ok(settings) = Settings::new().await else {
                    return;
                };
                if let Ok(scheme) = settings.color_scheme().await
                    && proxy
                        .send_event(UserEvent::SystemDark(dark(scheme)))
                        .is_err()
                {
                    return;
                }
                let Ok(mut changes) = settings.receive_color_scheme_changed().await else {
                    return;
                };
                while let Some(scheme) = changes.next().await {
                    if proxy
                        .send_event(UserEvent::SystemDark(dark(scheme)))
                        .is_err()
                    {
                        return;
                    }
                }
            });
        });
    if let Err(e) = spawned {
        warn!("the desktop's light or dark preference is not followed: {e}");
    }
}

/// **What the host says to the application in its process**: called on the
/// loop's thread with each message the host sends it, so it hands the
/// message on (to a channel) and returns.
pub type LocalReplies = Box<dyn Fn(clausters_core::wire::osc::OscPacket)>;

/// **The application's end of the link** ([`run_local`]): what it asks the
/// host, from any thread, as a script asks it -- `/gui_def`, `/gui_set`,
/// `/gui_dock` -- with no socket between the two.
#[derive(Clone)]
pub struct LocalLink {
    proxy: Proxy,
}

impl LocalLink {
    /// **Ends the host's loop**: its windows go with it and [`run_local`]
    /// returns, so the program ends on the thread that runs the windows --
    /// never from another thread while they are still up.
    pub fn quit(&self) -> bool {
        self.proxy.send_event(UserEvent::LocalQuit).is_ok()
    }

    /// Hands `msg` to the host's loop; `false` once the loop has gone.
    pub fn send(&self, msg: clausters_core::wire::osc::OscMessage) -> bool {
        self.proxy
            .send_event(UserEvent::Local(
                clausters_core::wire::osc::OscPacket::Message(msg),
            ))
            .is_ok()
    }
}

/// **Where the windows live**: winit's loop, which opens them on the screen,
/// or none -- the headless front, which draws them offscreen and never shows
/// them. Everything the host does with a window is the same either way; what
/// differs is how one is opened and how the host ends.
#[derive(Clone, Copy)]
pub(super) enum Loop<'a> {
    Shown(&'a dyn winit::event_loop::ActiveEventLoop),
    Headless(&'a std::cell::Cell<bool>),
}

impl Loop<'_> {
    /// Ends the host: winit's loop exits, or the headless one is told to.
    pub(super) fn exit(self) {
        match self {
            Loop::Shown(event_loop) => event_loop.exit(),
            Loop::Headless(exit) => exit.set(true),
        }
    }
}

/// **How the fronts' threads reach the main one**: a channel, which the
/// headless loop waits on and winit's loop is woken to read through its
/// proxy. Both answer `Err` once the loop has gone, which is what ends a
/// thread.
#[derive(Clone)]
pub(super) enum Proxy {
    Winit(std::sync::mpsc::Sender<UserEvent>, EventLoopProxy),
    Channel(std::sync::mpsc::Sender<UserEvent>),
}

impl Proxy {
    fn send_event(&self, event: UserEvent) -> Result<(), ()> {
        match self {
            Proxy::Winit(sender, proxy) => {
                sender.send(event).map_err(|_| ())?;
                proxy.wake_up();
                Ok(())
            }
            Proxy::Channel(sender) => sender.send(event).map_err(|_| ()),
        }
    }

    /// **winit's loop and the fronts' end of it**: what its threads send,
    /// and the channel it reads when woken.
    fn shown(event_loop: &EventLoop) -> (Self, std::sync::mpsc::Receiver<UserEvent>) {
        let (sender, events) = std::sync::mpsc::channel();
        (Proxy::Winit(sender, event_loop.create_proxy()), events)
    }
}

/// Runs the windowed host: spawn the transport thread(s), then own the winit
/// event loop on this (main) thread until the process is stopped.
///
/// `bus` is the shared-memory data plane read each frame for meters, scopes and
/// the playhead; `None` leaves those views reading zero. It arrives **already
/// built** rather than as a path because there is more than one way to get one
/// -- [`open_shm`] maps a separate server's `--shm` file, and an embedded server
/// hands over its own in-memory segment -- and because *which counter a playhead
/// reads* is settled where the source is made, not here.
///
/// `tcp` is the script front's TCP carrier -- `(bind, max_frame)` -- bound here
/// because its reader threads feed the event loop through its proxy (no wake
/// datagram: the proxy is the wake); `None` leaves the front UDP-only. Where
/// each leg listens is the caller's, loopback unless a flag named otherwise.
pub fn run(
    host: Host,
    socket: Arc<UdpSocket>,
    bus: Option<Arc<dyn BusSource>>,
    tcp: Option<(SocketAddr, usize)>,
    ws: Option<(SocketAddr, usize)>,
) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| {
        format!(
            "cannot create the window event loop ({e}); use --headless on a machine with no display"
        )
    })?;
    event_loop.set_control_flow(ControlFlow::Wait);

    let (proxy, events) = Proxy::shown(&event_loop);
    let mut host = host;
    #[cfg(target_os = "linux")]
    follow_color_scheme(&proxy);
    spawn_disk(&mut host, &proxy)?;
    set_app_wake(&mut host, &proxy);
    // a host on a display opens the applications' engine as it starts, so a
    // client finds it served
    host.boot_engine();
    let inflight = spawn_fronts(&host, &socket, &proxy, tcp, ws)?;
    let mut app = App::new(host, socket, bus, inflight, false);
    app.proxy = Some(proxy.clone());
    event_loop
        .run_app(crate::gpu::Answering(app::Shown {
            app,
            moves: Default::default(),
            events,
        }))
        .map_err(|e| e.to_string())
}

/// **Runs the host with no display**, drawing its windows offscreen: the
/// same host as [`run`] -- every window has its GPU, its gesture machine and
/// its owner, so a verb, a hand played to it and a capture do what they do
/// on the screen -- driven by a loop of its own instead of winit's, which
/// needs a display to start.
///
/// The caller has made sure an adapter answers ([`can_draw_offscreen`]);
/// without one the host runs the protocol alone (`transport::serve`).
pub fn run_headless(
    host: Host,
    socket: Arc<UdpSocket>,
    bus: Option<Arc<dyn BusSource>>,
    tcp: Option<(SocketAddr, usize)>,
    ws: Option<(SocketAddr, usize)>,
) -> Result<(), String> {
    let (sender, events) = std::sync::mpsc::channel();
    let proxy = Proxy::Channel(sender);
    let mut host = host;
    spawn_disk(&mut host, &proxy)?;
    set_app_wake(&mut host, &proxy);
    let inflight = spawn_fronts(&host, &socket, &proxy, tcp, ws)?;
    // The threads hold the senders, and the host one more for its
    // applications' wake; this one would keep the channel open after the
    // threads are gone.
    let mut app = App::new(host, socket, bus, inflight, true);
    app.proxy = Some(proxy);
    headless_loop(app, events)
}

/// **The headless front's loop**: the host's turns, driven by the events the
/// threads send, until the host ends or every sender has gone.
fn headless_loop(mut app: App, events: std::sync::mpsc::Receiver<UserEvent>) -> Result<(), String> {
    let exit = std::cell::Cell::new(false);
    app.start(Loop::Headless(&exit));
    loop {
        let wake = app.tick(Loop::Headless(&exit));
        if exit.get() {
            return Ok(());
        }
        let event = match wake {
            Some(at) => match events.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(event) => event,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            },
            None => match events.recv() {
                Ok(event) => event,
                Err(_) => return Ok(()),
            },
        };
        app.on_event(Loop::Headless(&exit), event);
        // Whatever else arrived meanwhile, before the next tick.
        while let Ok(event) = events.try_recv() {
            app.on_event(Loop::Headless(&exit), event);
        }
    }
}

/// **Runs the host with an application in its process**, linked to it
/// natively: `link` is handed the application's end ([`LocalLink`]) before
/// the loop starts and gives back where the host's answers go
/// ([`LocalReplies`]), and the application is then a client of the host as a
/// script is, by the same protocol, with no socket between the two
/// ([`ClientId::Local`]). The script front still listens on `socket`, so a
/// script may drive the same host beside it, over `tcp` and `ws` too when
/// they are given (an address and the largest frame each takes), as a host
/// started alone listens. `headless` draws the windows offscreen, as
/// [`run_headless`] does, which is how the application is checked by
/// script.
pub fn run_local(
    host: Host,
    socket: Arc<UdpSocket>,
    headless: bool,
    tcp: Option<(SocketAddr, usize)>,
    ws: Option<(SocketAddr, usize)>,
    link: impl FnOnce(LocalLink) -> LocalReplies,
) -> Result<(), String> {
    let mut host = host;
    if headless {
        let (sender, events) = std::sync::mpsc::channel();
        let proxy = Proxy::Channel(sender);
        spawn_disk(&mut host, &proxy)?;
        set_app_wake(&mut host, &proxy);
        let inflight = spawn_fronts(&host, &socket, &proxy, tcp, ws)?;
        let replies = link(LocalLink {
            proxy: proxy.clone(),
        });
        let mut app = App::new(host, socket, None, inflight, true);
        app.proxy = Some(proxy);
        app.local = Some(replies);
        return headless_loop(app, events);
    }
    let event_loop =
        EventLoop::new().map_err(|e| format!("cannot create the window event loop ({e})"))?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let (proxy, events) = Proxy::shown(&event_loop);
    #[cfg(target_os = "linux")]
    follow_color_scheme(&proxy);
    spawn_disk(&mut host, &proxy)?;
    set_app_wake(&mut host, &proxy);
    host.boot_engine();
    let inflight = spawn_fronts(&host, &socket, &proxy, tcp, ws)?;
    let replies = link(LocalLink {
        proxy: proxy.clone(),
    });
    let mut app = App::new(host, socket, None, inflight, false);
    app.proxy = Some(proxy);
    app.local = Some(replies);
    event_loop
        .run_app(crate::gpu::Answering(app::Shown {
            app,
            moves: Default::default(),
            events,
        }))
        .map_err(|e| e.to_string())
}

/// **An application's thread wakes the loop** when it has said something,
/// so an answer is read on the next turn rather than at the next input.
/// The same wake is what a program that asks this one to the front, or a
/// hold answered, wakes it with.
fn set_app_wake(host: &mut Host, proxy: &Proxy) {
    let proxy = std::sync::Mutex::new(proxy.clone());
    let wake: crate::host::holder::Wake = Arc::new(move || {
        if let Ok(proxy) = proxy.lock() {
            let _ = proxy.send_event(UserEvent::AppSaid);
        }
    });
    host.wake_holders(wake.clone());
    host.set_app_wake(wake);
}

/// Whether this machine can draw a window offscreen: an adapter answers, a
/// software one included. What the headless front asks before it decides to
/// draw, and the reason when it cannot.
pub fn can_draw_offscreen() -> Result<(), String> {
    pollster::block_on(crate::gpu::Gpu::offscreen(1, 1, 1)).map(|_| ())
}

/// **Starts the host's own answerer for lists of segments over files** on a
/// thread of its own, which reads the disk and answers through `proxy` as a
/// server's reply comes in, so a list is drawn by the same code a buffer is.
fn spawn_disk(host: &mut Host, proxy: &Proxy) -> Result<(), String> {
    let proxy = proxy.clone();
    let disk = crate::host::disk::native::NativeDisk::spawn(move |reply| {
        match clausters_core::wire::osc::encode(&clausters_core::wire::osc::OscPacket::Message(
            reply,
        )) {
            Ok(bytes) => {
                let _ = proxy.send_event(UserEvent::ServerOsc {
                    leg: crate::host::instance::Leg::Server,
                    bytes,
                });
            }
            Err(e) => tracing::warn!("cannot encode a list's answer: {e}"),
        }
    })?;
    host.set_disk_link(Box::new(disk));
    Ok(())
}

/// **Starts the fronts' threads**: the script front's UDP reader, its TCP and
/// WebSocket legs when asked for, and a reader per audio-server leg, each
/// handing what it reads to the main thread through `proxy`. Answers the
/// count the script front's frames are admitted through.
fn spawn_fronts(
    host: &Host,
    socket: &Arc<UdpSocket>,
    proxy: &Proxy,
    tcp: Option<(SocketAddr, usize)>,
    ws: Option<(SocketAddr, usize)>,
) -> Result<Arc<Inflight>, String> {
    // The proxy's queue has no ceiling, so the script front bounds what it
    // hands the loop itself: every carrier admits a frame through this one
    // count, and the loop releases it when it handles the frame.
    let inflight = Arc::new(Inflight::new(clausters_net::INBOUND_QUEUE));
    // The script -> host front.
    let recv_socket = Arc::clone(socket);
    let script_proxy = proxy.clone();
    let udp_inflight = Arc::clone(&inflight);
    std::thread::Builder::new()
        .name("clausters-gui-osc".into())
        .spawn(move || transport_loop(recv_socket, script_proxy, &udp_inflight))
        .map_err(|e| e.to_string())?;
    // The stream legs share one client ceiling, like the audio server's.
    let slots = Arc::new(ClientSlots::new(clausters_net::DEFAULT_MAX_CLIENTS));
    // The framed TCP leg of the same front, straight into the event loop.
    if let Some((bind, max_frame)) = tcp {
        let tcp_proxy = proxy.clone();
        let tcp_inflight = Arc::clone(&inflight);
        let bound = clausters_net::tcp::bind(bind, max_frame, Arc::clone(&slots), move |event| {
            let user_event = match event {
                Event::Connected(id, conn) => UserEvent::TcpConnected { id, conn },
                Event::Frame(id, bytes) => {
                    tcp_inflight.admit();
                    UserEvent::TcpOsc { id, bytes }
                }
                Event::Disconnected(id) => UserEvent::TcpDisconnected { id },
            };
            tcp_proxy.send_event(user_event).is_ok()
        })
        .map_err(|e| format!("failed to bind TCP {bind}: {e}"))?;
        tracing::info!("clausters-gui host listening on tcp://{bound} (script -> host)");
    }
    // The WebSocket leg (`--ws`), the browser's carrier -- same shape as TCP:
    // the connection threads feed the event loop through its proxy.
    if let Some((bind, max_frame)) = ws {
        let ws_proxy = proxy.clone();
        let ws_inflight = Arc::clone(&inflight);
        let bound = clausters_net::ws::bind(bind, max_frame, Arc::clone(&slots), move |event| {
            let user_event = match event {
                Event::Connected(id, conn) => UserEvent::WsConnected { id, conn },
                Event::Frame(id, bytes) => {
                    ws_inflight.admit();
                    UserEvent::WsOsc { id, bytes }
                }
                Event::Disconnected(id) => UserEvent::WsDisconnected { id },
            };
            ws_proxy.send_event(user_event).is_ok()
        })
        .map_err(|e| format!("failed to bind WebSocket {bind}: {e}"))?;
        tracing::info!(
            "clausters-gui host listening on ws://{bound} (script -> host, browser-reachable)"
        );
    }
    // The host <- audio-server reply path: a background thread only for the UDP
    // leg (the embed link is polled in the event loop, no socket to drain).
    // A player apart from the server leg answers on a socket of its own, and
    // the multitrack's steps wait on what it says.
    let legs = [
        (
            crate::host::instance::Leg::Server,
            host.server().and_then(|s| s.udp_socket()),
        ),
        (
            crate::host::instance::Leg::Player,
            host.player_link().and_then(|s| s.udp_socket()),
        ),
    ];
    for (leg, socket) in legs {
        let Some(socket) = socket else {
            continue;
        };
        let proxy = proxy.clone();
        std::thread::Builder::new()
            .name("clausters-gui-server".into())
            .spawn(move || server_reply_loop(socket, leg, proxy))
            .map_err(|e| e.to_string())?;
    }

    Ok(inflight)
}

fn transport_loop(socket: Arc<UdpSocket>, proxy: Proxy, inflight: &Inflight) {
    let mut buf = vec![0u8; 65536];
    loop {
        match socket.recv_from(&mut buf) {
            Ok((0, _)) => {}
            Ok((len, from)) => {
                // At the ceiling this thread stops reading, and the kernel's
                // socket buffer drops what arrives meanwhile, as UDP does.
                inflight.admit();
                let event = UserEvent::Osc {
                    from,
                    bytes: buf[..len].to_vec(),
                };
                if proxy.send_event(event).is_err() {
                    return; // the event loop has exited
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {}
            Err(_) => return,
        }
    }
}

/// Drains the client leg's socket, forwarding the audio server's replies to the
/// main thread (which routes `/buffer_query.reply`/`/buffer_getRange.reply` into the buffer-fetch path).
pub(super) fn server_reply_loop(
    socket: Arc<UdpSocket>,
    leg: crate::host::instance::Leg,
    proxy: Proxy,
) {
    let mut buf = vec![0u8; 65536];
    loop {
        match socket.recv_from(&mut buf) {
            Ok((0, _)) => {}
            Ok((len, _)) => {
                let event = UserEvent::ServerOsc {
                    leg,
                    bytes: buf[..len].to_vec(),
                };
                if proxy.send_event(event).is_err() {
                    return;
                }
            }
            // A read timeout is not the leg going away: whoever set one on this
            // socket (a probe waiting for a player to boot) shares it with this
            // loop, and returning here left every later reply unheard -- a multitrack
            // whose steps waited on a `/done` forever and never sounded.
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionRefused
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) => {}
            Err(_) => return,
        }
    }
}

/// Maps the audio server's shared segment read-only (Unix only), for the
/// zero-message meters/scopes. A failure is logged and treated as "no segment".
#[cfg(unix)]
pub fn open_shm(path: Option<String>) -> Option<Arc<dyn BusSource>> {
    let path = path?;
    match super::native::shm::SharedSegment::open(std::path::Path::new(&path)) {
        Ok(seg) => {
            info!(
                "shared segment mapped at {path} ({} control buses, zero-message meters)",
                seg.control_buses()
            );
            Some(Arc::new(seg))
        }
        Err(e) => {
            warn!("cannot map shared segment {path}: {e}; meters will read zero");
            None
        }
    }
}

/// Maps a segment **and its samples**: the buses a meter reads, and the takes
/// a peer draws and edits without asking for them.
///
/// The two travel together because they come from one path -- the server's own
/// `--shm` -- and separating them at the call site would mean opening the file
/// twice to answer two halves of the same question.
#[cfg(unix)]
pub fn open_shm_buffers(
    path: Option<String>,
) -> (
    Option<Arc<dyn BusSource>>,
    Option<super::native::mapped::SharedBuffers>,
) {
    let Some(path) = path else {
        return (None, None);
    };
    match super::native::shm::SharedSegment::open(std::path::Path::new(&path)) {
        Ok(seg) => {
            let seg = Arc::new(seg);
            info!(
                "shared segment mapped at {path} ({} control buses, {} buffer row(s)): \
                 zero-message meters, and samples read and written in place",
                seg.control_buses(),
                seg.buffer_rows(),
            );
            let samples =
                super::native::mapped::SharedBuffers::new(Arc::clone(&seg), path.clone().into());
            (Some(seg as Arc<dyn BusSource>), Some(samples))
        }
        Err(e) => {
            warn!("cannot map shared segment {path}: {e}; meters will read zero");
            (None, None)
        }
    }
}

#[cfg(not(unix))]
pub fn open_shm(path: Option<String>) -> Option<Arc<dyn BusSource>> {
    if path.is_some() {
        warn!("--shm (shared-memory meters) is only supported on Unix");
    }
    None
}
