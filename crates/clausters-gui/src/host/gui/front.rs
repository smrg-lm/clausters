//! **The desktop under the one front** ([`crate::host::front`]): a window's
//! hand lives in its [`WindowState`](super::app::WindowState), a message to
//! a client leaves over the transport it came in by, the clock is this
//! process's, and an effect that opens or ends a window is carried out on
//! winit's loop (or the headless one).

use clausters_core::wire::osc::{OscMessage, OscPacket, encode};
use clausters_net::Conn;
use tracing::warn;

use crate::host::activity::Reason;
use crate::host::dock::call::Call;
use crate::host::frame::Drawn;
use crate::host::front::dock::Docked;
use crate::host::front::window::{FrameParts, Framed, WindowRender};
use crate::host::front::{Asked, Front, Hand, Slots};
use crate::host::gestures::Wheel;
use crate::host::pointer::{Pointer, pointer_px};
use crate::host::replies::PictureHold;
use crate::host::{BusSource, ClientId, DockClose, Host};

use super::Loop;
use super::app::App;

impl Front for App {
    type Loop<'a> = Loop<'a>;

    const WHEEL: Wheel = Wheel::NATIVE;

    fn host(&self) -> &Host {
        &self.host
    }

    fn host_mut(&mut self) -> &mut Host {
        &mut self.host
    }

    fn window_open(&self, def: i32) -> bool {
        self.windows.contains_key(&def)
    }

    fn hand_defs(&self) -> Vec<i32> {
        self.windows.keys().copied().collect()
    }

    fn hand(&self, def: i32) -> Option<&Hand> {
        self.windows.get(&def).map(|ws| &ws.hand)
    }

    fn hand_mut(&mut self, def: i32) -> Option<&mut Hand> {
        self.windows.get_mut(&def).map(|ws| &mut ws.hand)
    }

    fn hand_and_host(&mut self, def: i32) -> Option<(&mut Hand, &mut Host)> {
        let ws = self.windows.get_mut(&def)?;
        Some((&mut ws.hand, &mut self.host))
    }

    fn outside(&mut self) -> &mut crate::host::front::outside::Outside {
        &mut self.outside
    }

    fn fb(&self, def: i32) -> (u32, u32) {
        self.windows.get(&def).map_or((1, 1), |ws| ws.render.fb())
    }

    fn slots(&self, def: i32) -> Option<Slots<'_>> {
        Some(self.windows.get(&def)?.render.slots())
    }

    fn sample_rate(&self) -> f64 {
        self.shm.as_ref().map_or(0.0, |s| s.sample_rate())
    }

    fn clock_source(&self) -> Option<&dyn BusSource> {
        self.shm.as_deref()
    }

    /// Measured from when this front started, since the gesture machine
    /// wants elapsed time and not a date.
    fn now_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    fn on_mac(&self) -> bool {
        cfg!(target_os = "macos")
    }

    fn warn(&self, msg: &str) {
        warn!("{msg}");
    }

    fn redraw(&self, def: i32) {
        if let Some(ws) = self.windows.get(&def) {
            ws.repaint();
        }
    }

    fn redraw_live(&self, def: i32) {
        if let Some(ws) = self.windows.get(&def) {
            ws.repaint_live();
        }
    }

    fn redraw_scroll(&self, def: i32) {
        if let Some(ws) = self.windows.get(&def) {
            ws.repaint_scroll();
        }
    }

    fn redraw_parts(&self, def: i32) {
        if let Some(ws) = self.windows.get(&def) {
            ws.repaint_parts();
        }
    }

    /// Encodes and sends one message to `to`, over the transport it belongs to.
    fn send(&self, to: ClientId, msg: OscMessage) {
        // An application in the process is handed the message as it was
        // built: no bytes cross between the two.
        if to == ClientId::Local {
            return match &self.local {
                Some(local) => local(OscPacket::Message(msg)),
                None => warn!("reply {} to a local application with none linked", msg.addr),
            };
        }
        let addr = msg.addr.clone();
        let bytes = match encode(&OscPacket::Message(msg)) {
            Ok(bytes) => bytes,
            Err(e) => return warn!("failed to encode {addr}: {e}"),
        };
        match to {
            ClientId::Udp(to) => {
                // Port 0 is **nobody**: what a def opened by this binary itself
                // carries (a session, a standalone bundle), where there is no
                // script to answer. Sending there fails on every event, which
                // is a warning a second rather than a fact worth reporting.
                if to.port() == 0 {
                    return;
                }
                if let Err(e) = self.socket.send_to(&bytes, to) {
                    warn!("failed to send {addr} to {to}: {e}");
                }
            }
            // Back on the originating connection, or nowhere if it has since
            // closed (its Disconnected event prunes it); a client that stopped
            // reading is dropped rather than waited for.
            ClientId::Tcp(id) => {
                if let Some(conn) = self.tcp_conns.get(&id) {
                    conn.reply(id, &bytes);
                }
            }
            ClientId::Ws(id) => {
                if let Some(conn) = self.ws_conns.get(&id) {
                    conn.reply(id, &bytes);
                }
            }
            // The wasm front never reaches the native event loop.
            ClientId::Web(_) => warn!("reply {addr} to a web client on the native front"),
            // taken before the encoding, above
            ClientId::Local => {}
        }
    }

    /// Sends `/gui_event widget_id seq version <args...>` to the window's
    /// script.
    ///
    /// The stamp and the version are the **second and third** arguments, before
    /// any tag, so one rule reads every event whatever its payload: a control's
    /// bare value and a roll's variable-length note list are both
    /// `<id> <seq> <version> ...`. A `seq` of zero means the event is not an edit
    /// anyone will acknowledge; a `version` of zero means the host cannot say
    /// what state it drew, which is what an owner that never speaks of versions
    /// leaves it with.
    ///
    /// The message is built by [`Host::event_message`], the one place an
    /// event is built, and a host that owns the window was offered it first
    /// ([`Host::deliver`]).
    fn emit(&self, def: i32, msg: OscMessage) {
        let Some(ws) = self.windows.get(&def) else {
            return;
        };
        self.send(ws.origin, msg);
    }

    fn set_pointer(&mut self, def: i32, pointer: Pointer) {
        if let Some(window) = self.windows.get(&def).and_then(|ws| ws.render.gpu.window()) {
            let px = pointer_px(window.scale_factor() as f32);
            window.set_cursor(self.cursors.cursor(pointer, px));
        }
    }

    fn shell_shows_pointer(&mut self, def: i32) -> bool {
        self.show_shell_pointer(def)
    }

    fn carried_to(&self, def: i32, at: (f64, f64)) -> Option<(i32, (f64, f64), Option<usize>)> {
        self.pane_under(def, at)
    }

    fn carry_gap(&mut self, gap: Option<(i32, usize)>) {
        self.show_carry_gap(gap);
    }

    fn on_open(&mut self, lp: Loop<'_>, def: i32, from: ClientId) {
        if self.resumed {
            self.open_window(lp, def, from);
        } else {
            self.pending.push((def, from));
        }
    }

    fn on_close(&mut self, lp: Loop<'_>, def: i32) {
        self.drop_window(def);
        // An owner that frees the last window of a standalone host -- a close
        // it was asked for -- ends it, as the close mark does.
        if self.standalone && self.windows.is_empty() {
            lp.exit();
        }
    }

    fn on_raise(&mut self, def: i32) {
        if self.raise_pane(def) {
            return;
        }
        if let Some(window) = self.windows.get(&def).and_then(|ws| ws.render.gpu.window()) {
            window.set_minimized(false);
            window.focus_window();
        }
    }

    fn on_retitle(&mut self, def: i32) {
        if let (Some(window), Some(title)) = (
            self.windows.get(&def).and_then(|ws| ws.render.gpu.window()),
            self.host.window_title(def),
        ) {
            window.set_title(&title);
        }
        self.retitle_pane(def);
    }

    fn on_capture(&mut self, def: i32, path: String, from: ClientId) {
        self.capture(def, path, from);
    }

    fn on_server(&mut self, addr: &str, shm: Option<String>) {
        self.attach_server(addr, shm);
    }

    fn on_dock(&mut self, lp: Loop<'_>, from: ClientId, seq: i32, call: Call) {
        self.dock_call(lp, from, seq, call);
    }

    fn on_dock_close(&mut self, lp: Loop<'_>, close: DockClose) {
        self.dock_closed(close, lp);
    }

    /// A window asked for before the loop started opens with it, and what
    /// is asked of it waits too: a script that opens a window and asks it
    /// for a verb and a picture at once must not lose either to the event
    /// loop's start.
    fn deferred(&self, def: i32) -> bool {
        !self.windows.contains_key(&def) && self.pending.iter().any(|(id, _)| *id == def)
    }

    fn defer(&mut self, def: i32, asked: Asked) {
        self.pending_asks.push((def, asked));
    }
}

/// **A desktop's window under the one frame**: its drawing is in its
/// `WindowState` from the moment it opens, it reads its own source or the
/// server's segment, and a held picture is timed by the wall clock.
impl Framed for App {
    const NO_DEVICE: &'static str = "no window is open for it";

    fn reads_fed(&self, def: i32) -> bool {
        self.shm.is_some() || self.host.source_of(def).is_some()
    }

    fn fetching(&self, def: i32) -> bool {
        self.fetches.pending_for(def)
    }

    fn loop_reasons(&self, def: i32, visible: bool) -> Vec<Reason> {
        let mut out = Vec::new();
        if visible && self.window_follows_a_recording(def) {
            out.push(Reason::Recording);
        }
        #[cfg(feature = "midi")]
        if !self.host.midi_readers([def]).is_empty() {
            out.push(Reason::Midi);
        }
        out
    }

    fn window_render(&self, def: i32) -> Option<&WindowRender> {
        self.windows.get(&def).map(|ws| &ws.render)
    }

    fn frame_parts(&mut self, def: i32) -> Option<FrameParts<'_>> {
        let App {
            host, windows, shm, ..
        } = self;
        let ws = windows.get_mut(&def)?;
        // A window reads its own source where it has one (an application's
        // engine), the segment otherwise; its playheads are clocked by the
        // segment.
        Some(FrameParts {
            own: host.source_of(def),
            host,
            render: Some(&mut ws.render),
            hand: &ws.hand,
            bus: shm.as_deref(),
            clock: shm.as_deref(),
            rate: None,
        })
    }

    fn picture_hold(&mut self) -> &mut PictureHold {
        &mut self.hold
    }

    fn hold_ms(&self) -> f64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
    }

    fn frame_ms() -> f64 {
        static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        ORIGIN
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_secs_f64()
            * 1000.0
    }

    fn still(&self) -> bool {
        self.still
    }

    fn refresh_window(&mut self, def: i32) {
        self.refresh_slots_for(def);
    }

    /// A pane's floor is the dock's to keep: it has no window of its own.
    fn keep_min_size(&mut self, def: i32, min: Option<(u32, u32)>) {
        if let Some(ws) = self.windows.get_mut(&def)
            && let Some(window) = ws.render.gpu.window().cloned()
        {
            crate::gpu::keep_min_size(window.as_ref(), &mut ws.min_px, min);
        }
    }

    fn frame_begins(&mut self, def: i32) {
        tracing::trace!("rendering window {def}");
    }

    /// What a window's frames come to is said once a second under `debug`.
    fn frame_counted(&mut self, def: i32, drawn: Drawn, took: std::time::Duration) {
        if tracing::enabled!(tracing::Level::DEBUG)
            && let Some(ws) = self.windows.get_mut(&def)
        {
            ws.frames.count(def, drawn, took);
        }
    }

    /// Once a second, and only under `debug`: what the head is being drawn
    /// from. A line that does not move is either a transport that is not
    /// rolling or a segment nobody is publishing into, and from the outside
    /// those look the same.
    fn frame_ends(&mut self, _def: i32, head: f64) {
        if tracing::enabled!(tracing::Level::DEBUG) {
            let whole = head as u64 / 48_000;
            if self.head_said != whole {
                self.head_said = whole;
                tracing::debug!("playhead clock: {head}");
            }
        }
    }
}
