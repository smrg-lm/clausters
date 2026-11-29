//! The page's input, adapted onto the one front ([`crate::host::front`]).
//!
//! winit's web events in, handed to the front, which drives the one
//! [`Gestures`] machine and carries out its effects. Every editing behaviour
//! lives in that machine and none of it here -- what is left is what only a
//! page has: a finger, the keys its composition field did not take, a canvas
//! whose density the page reports, and which instance an event is for.

use super::*;
use crate::host::front::Front;
use crate::host::winit_keys::to_key;

/// How large a pointer's picture is in a page: CSS pixels, which the
/// browser draws at the screen's density itself.
pub(super) const PAGE_POINTER_PX: u32 = crate::host::pointer::POINTER_PX as u32;

impl WebApp {
    /// **Hands the loop what the host did on its own** -- a window it opened
    /// in answer to a gesture -- since opening a canvas needs the event loop,
    /// which a gesture's handler does not hold.
    pub(super) fn post_host_effects(&self) {
        if !self.host.has_effects() {
            return;
        }
        if let Some(proxy) = super::web_proxy() {
            let _ = proxy.send_event(super::HostEvent::To(self.id, super::WebEvent::HostEffects));
        }
    }

    /// **The page came back, or went**: every canvas whose window asked
    /// (`activation`) tells its owner.
    pub(super) fn activated(&mut self, active: bool) {
        for def in self.hand_defs() {
            self.activate(def, active);
        }
    }

    /// Keeps the tick running while this canvas' gesture machine has a timer
    /// armed -- a tip waiting, a finger held. The tick itself turns back off
    /// when the timers have run out ([`Self::advance_timers`]).
    pub(super) fn ensure_timers(&mut self, def: i32) {
        if self.hand(def).is_some_and(|h| h.gestures.pending()) {
            self.ensure_tick(true);
        }
    }

    /// Whether a timer of some canvas' machine is waiting.
    pub(super) fn timers_pending(&self) -> bool {
        self.canvases.values().any(|s| s.hand.gestures.pending())
    }

    /// Keyboard: the **one dispatch** every front calls
    /// ([`Front::key_typed`]) -- the focus, the key table and the verb it
    /// names. Escape with nothing open is the one key that does less here: it
    /// closes an OS window on a desktop and has no window to close in a page.
    pub(super) fn on_key(&mut self, def: i32, key: &Key) {
        let Some(k) = to_key(key) else {
            return;
        };
        self.key_typed(def, vec![k]);
    }

    /// Whether this instance is the one holding `id`'s canvas -- how
    /// [`WebHosts`] finds an event's owner without a second index to keep in
    /// step with every attach and detach.
    pub(super) fn owns(&self, id: WindowId) -> bool {
        self.by_winit.contains_key(&id) || self.is_dock_window(id)
    }

    /// Every per-canvas event routes by winit's window id: a document's
    /// canvases each get their own pointer, modifiers and repaints.
    pub(super) fn on_window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        id: WindowId,
        event: WindowEvent,
    ) {
        // the pointer's pictures, before a gesture asks for one
        self.cursors.make(event_loop, PAGE_POINTER_PX);
        // the dock's canvas holds panes, each a canvas slot with no
        // canvas of its own
        if let Some(which) = self.shell_of(id) {
            self.dock_event(event_loop, which, event);
            return;
        }
        let Some(def) = self.by_winit.get(&id).copied() else {
            return;
        };
        self.on_def_event(def, event);
    }

    /// **What the page said of canvas `def`**: its own canvas' event, or one
    /// the dock handed the pane it reached, in the pane's pixels.
    pub(super) fn on_def_event(&mut self, def: i32, event: WindowEvent) {
        // The keyboard's own path writes the modifiers too, for one held with
        // no pointer event to carry it -- a Ctrl+Z over a focused canvas. The
        // pointer events are the other writer of the same flags, and the
        // authoritative one for a gesture (see `CanvasSlot::hand`).
        if self.on_input(def, &event) {
            return;
        }
        match event {
            WindowEvent::Resized(size) => {
                let Some(slot) = self.canvases.get_mut(&def) else {
                    return;
                };
                match slot.render.as_mut() {
                    Some(render) => render.gpu.resize(size.width, size.height),
                    // The GPU is still coming up; remember the size so `GpuReady`
                    // can configure the surface to it instead of a stale 1x1.
                    None => slot.pending_size = Some((size.width, size.height)),
                }
                slot.request_redraw();
            }
            // A canvas this front appended follows the display's scale as a
            // native window does; a page's own is told by the page.
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if self.canvases.get(&def).is_some_and(|slot| slot.appended) {
                    self.host.set_ui_scale(def, scale_factor as f32);
                    self.request_redraw(def);
                }
            }
            // A finger drives the same machine a pointer does: the desktop's
            // press -> drag -> release, with the touch's own position. winit
            // reports touch separately from the pointer events, so without this
            // arm a phone reaches every DOM control on the page and nothing at
            // all inside a canvas.
            WindowEvent::Touch(touch) => {
                let fitted = self.host.ui_scale(def);
                let Some(slot) = self.canvases.get_mut(&def) else {
                    return;
                };
                let owned = slot.hand.touch == Some(touch.id);
                let at = at_fit(&slot.window, fitted, touch.location.x, touch.location.y);
                match touch.phase {
                    TouchPhase::Started if slot.hand.touch.is_none() => {
                        slot.hand.touch = Some(touch.id);
                        slot.hand.cursor = Some(at);
                        self.on_press(def);
                        // A finger held still is its context request, which is
                        // a timer: the tick has to run to see it expire.
                        self.ensure_timers(def);
                    }
                    TouchPhase::Moved if owned => {
                        slot.hand.cursor = Some(at);
                        if slot.hand.gestures.dragging() {
                            self.on_drag(def);
                        }
                    }
                    TouchPhase::Ended | TouchPhase::Cancelled if owned => {
                        slot.hand.touch = None;
                        slot.hand.cursor = Some(at);
                        self.on_release(def);
                    }
                    // Another finger while one is already down, or a stray
                    // phase for a finger this canvas never claimed.
                    _ => {}
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let key = event.logical_key.clone();
                self.on_key(def, &key);
            }
            // A canvas out of the viewport is skipped: the browser would not
            // composite it anyway, and *we* would still have computed the frame.
            WindowEvent::RedrawRequested if self.canvases.get(&def).is_some_and(|s| s.visible) => {
                self.draw(def)
            }
            _ => {}
        }
    }
}

/// **A pointer's place in the pixels the surface was fitted at.** The shell
/// hands a position in the page's density *of the moment*, read at each
/// event, and the surface is as dense as its last fit made it
/// (`WebEvent::Resize`). The two agree but for the time between a change of
/// density and the fit that follows it -- and for good where the page is
/// never told of the change, as under a browser's own emulation of another
/// screen: every press then landed off its mark by the ratio of the two. So
/// a position is read back into CSS pixels by the density it came in, and
/// out by the surface's own.
pub(super) fn at_fit(window: &winit::window::Window, fitted: f32, x: f64, y: f64) -> (f64, f64) {
    let live = window.scale_factor();
    if live > 0.0 && fitted > 0.0 {
        let to_fit = f64::from(fitted) / live;
        (x * to_fit, y * to_fit)
    } else {
        (x, y)
    }
}
