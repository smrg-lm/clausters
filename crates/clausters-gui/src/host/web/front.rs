//! **The page under the one front** ([`crate::host::front`]): a window's
//! hand lives in its canvas' [`CanvasSlot`], a message to a client is queued
//! for the page to drain, the clock is the page's, and what the front does
//! is followed by what only a page needs after it: the composition field
//! aimed at the focus, and the tick started or stopped as the work it has
//! changes.

use super::input::{PAGE_POINTER_PX, at_fit};
use super::*;
use crate::host::DockClose;
use crate::host::dock::call::Call;
use crate::host::front::dock::Docked;
use crate::host::front::window::{FrameParts, Framed, WindowRender};
use crate::host::front::{Asked, Front, Hand, Settled, Slots};
use crate::host::gestures::Wheel;
use crate::host::pointer::Pointer;
use crate::host::replies::PictureHold;

impl Front for WebApp {
    type Loop<'a> = &'a dyn ActiveEventLoop;

    const WHEEL: Wheel = Wheel::BROWSER;

    fn host(&self) -> &Host {
        &self.host
    }

    fn host_mut(&mut self) -> &mut Host {
        &mut self.host
    }

    fn window_open(&self, def: i32) -> bool {
        self.canvases.contains_key(&def)
    }

    fn hand_defs(&self) -> Vec<i32> {
        self.canvases.keys().copied().collect()
    }

    fn hand(&self, def: i32) -> Option<&Hand> {
        self.canvases.get(&def).map(|slot| &slot.hand)
    }

    fn hand_mut(&mut self, def: i32) -> Option<&mut Hand> {
        self.canvases.get_mut(&def).map(|slot| &mut slot.hand)
    }

    fn hand_and_host(&mut self, def: i32) -> Option<(&mut Hand, &mut Host)> {
        let slot = self.canvases.get_mut(&def)?;
        Some((&mut slot.hand, &mut self.host))
    }

    fn outside(&mut self) -> &mut crate::host::front::outside::Outside {
        &mut self.outside
    }

    fn fb(&self, def: i32) -> (u32, u32) {
        self.canvases.get(&def).map_or((1, 1), CanvasSlot::fb)
    }

    fn slots(&self, def: i32) -> Option<Slots<'_>> {
        Some(self.canvases.get(&def)?.render.as_ref()?.slots())
    }

    fn sample_rate(&self) -> f64 {
        self.server_rate
    }

    fn clock_source(&self) -> Option<&dyn BusSource> {
        Some(self.buses.as_ref())
    }

    /// The page's clock -- the same seam that made the browser's frame tick
    /// a `setInterval`.
    fn now_ms(&self) -> f64 {
        js_sys::Date::now()
    }

    fn on_mac(&self) -> bool {
        canvas::on_mac()
    }

    fn warn(&self, msg: &str) {
        log(msg);
    }

    /// Schedules a repaint through winit's redraw request (drawing happens in
    /// `RedrawRequested`, the idiomatic path on the browser's animation
    /// frame).
    fn redraw(&self, def: i32) {
        self.request_redraw(def);
    }

    fn redraw_live(&self, def: i32) {
        if let Some(slot) = self.canvases.get(&def) {
            slot.request_redraw_live();
        }
    }

    fn redraw_scroll(&self, def: i32) {
        if let Some(slot) = self.canvases.get(&def) {
            slot.request_redraw_scroll();
        }
    }

    fn redraw_parts(&self, def: i32) {
        if let Some(slot) = self.canvases.get(&def) {
            slot.request_redraw_parts();
        }
    }

    fn send(&self, to: ClientId, msg: OscMessage) {
        self.queue_to(to, msg);
    }

    fn emit(&self, def: i32, msg: OscMessage) {
        self.queue_to(self.origin(def), msg);
    }

    fn set_pointer(&mut self, def: i32, pointer: Pointer) {
        if let Some(slot) = self.canvases.get(&def) {
            slot.window
                .set_cursor(self.cursors.cursor(pointer, PAGE_POINTER_PX));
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

    fn on_open(&mut self, event_loop: &dyn ActiveEventLoop, id: i32, from: ClientId) {
        // the window's events go to the client that defined it
        self.origins.insert(id, from);
        log(&format!("/gui_def {id}: opened from the page"));
        // a pane attached before its def knows its title now
        self.retitle_pane(id);
        // A page that fed a `/gui_def` without attaching a canvas gets one
        // appended, as the single-canvas host always did.
        if !self.canvases.contains_key(&id) {
            self.attach(event_loop, id, None);
        }
        // What a redefine may keep of the pictures: the slots, and what each
        // view read (`frame::carry_slots`).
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
            && let Some(render) = self.canvases.get_mut(&id).and_then(|s| s.render.as_mut())
        {
            let _ = frame::carry_slots(&before, &refs, waveforms, &mut render.waveforms);
            frame::carry_spectrograms(&before, &refs, spectrograms, &mut render.spectrograms);
            for (wid, total) in frame::take_totals(&render.waveforms, &render.spectrograms) {
                self.host.set_take_total(wid, total);
            }
        }
        self.on_tree_changed();
    }

    fn on_close(&mut self, _: &dyn ActiveEventLoop, id: i32) {
        // a pane, or a window taken out of the dock, is the host's: it goes
        // with its window, as a window of the platform does
        if self.shells.is_pane(id) || self.shells.undocked.contains(&id) {
            self.drop_own(id);
            self.shells.undocked.remove(&id);
        } else if let Some(slot) = self.canvases.get_mut(&id) {
            slot.clear_def_state();
            slot.request_redraw();
        }
        self.fetches.drop_def(id);
        self.on_tree_changed();
    }

    /// A page's window is a canvas in it: scrolled into view.
    fn on_raise(&mut self, id: i32) {
        if self.raise_pane(id) {
            return;
        }
        if let Some(canvas) = self
            .canvases
            .get(&id)
            .and_then(|s| s.window.canvas().map(|c| c.clone()))
        {
            canvas.scroll_into_view();
            let _ = canvas.focus();
        }
    }

    /// A page's window has no title bar: its canvas is labelled.
    fn on_retitle(&mut self, id: i32) {
        if let (Some(canvas), Some(title), false) = (
            self.canvases
                .get(&id)
                .and_then(|s| s.window.canvas().map(|c| c.clone())),
            self.host.window_title(id),
            self.shells.is_pane(id),
        ) {
            let _ = canvas.set_attribute("aria-label", &title);
        }
        self.retitle_pane(id);
    }

    fn on_capture(&mut self, id: i32, path: String, from: ClientId) {
        self.capture(id, path, from);
    }

    /// A page reaches a server over a WebSocket, as `GuiBridge.connectServer`
    /// attaches one; a segment is the native host's.
    fn on_server(&mut self, addr: &str, _shm: Option<String>) {
        if addr.starts_with("ws://") || addr.starts_with("wss://") {
            self.connect_server(addr);
        } else {
            log(&format!(
                "/gui_server {addr}: a page reaches its server over ws:// or its own engine"
            ));
        }
    }

    fn on_dock(&mut self, event_loop: &dyn ActiveEventLoop, from: ClientId, seq: i32, call: Call) {
        self.dock_call(event_loop, from, seq, call);
    }

    fn on_dock_close(&mut self, _: &dyn ActiveEventLoop, close: DockClose) {
        self.dock_closed(close);
    }

    /// A canvas asked for before the loop resumed opens with it, and what
    /// is asked of it waits too, as a desktop's window does.
    fn deferred(&self, def: i32) -> bool {
        !self.canvases.contains_key(&def) && self.pending_attach.iter().any(|(id, _)| *id == def)
    }

    fn defer(&mut self, def: i32, asked: Asked) {
        self.pending_asks.push((def, asked));
    }

    /// The subscriptions, the tick and the listings follow the trees.
    fn tree_changed(&mut self) {
        self.on_tree_changed();
    }

    /// The focus stepped past the ring: **the canvas is blurred**, so the
    /// browser's own tab order carries on to whatever the document holds
    /// after this GuiDef. Without it a mounted def is a keyboard trap --
    /// winit prevents the default on every key it sees, so the page around
    /// it would become unreachable, which is a worse regression than having
    /// no keyboard at all.
    fn focus_out(&mut self, def: i32) {
        self.blur(def);
    }

    /// Opening a canvas needs the event loop, which a gesture's handler does
    /// not hold: the loop is handed what the host did on its own.
    fn host_acted(&mut self) {
        self.post_host_effects();
    }

    /// A gesture may have sent a chooser into another directory, or a paste
    /// to wait for the browser's clipboard.
    fn gesture_effects_begin(&mut self) {
        self.start_listings();
        self.read_clipboard_if_asked();
    }

    /// A gesture may have left an element with work for the tick (a code
    /// element's parse behind its text); the tick stops itself once the page
    /// is settled, so this only ever starts it.
    fn gesture_effects_end(&mut self, any: bool) {
        if any && self.tick.is_none() && self.tick_wanted() {
            self.ensure_tick(true);
        }
    }

    fn settled(&mut self, def: i32, what: Settled) {
        match what {
            Settled::Press => {
                // A press is how a field is entered and how one is left, so it
                // is where the keyboard is re-aimed (`compose`).
                self.aim_keyboard(def);
                // A clip drag needs the frame tick even on an otherwise still
                // window: held against a lane's edge it scrolls the view, and
                // a standing cursor sends no events of its own.
                if self.hand(def).is_some_and(|h| h.gestures.dragging()) {
                    self.ensure_tick(true);
                }
                // A finger held still is its context request, which is a
                // timer: the tick has to run to see it expire.
                self.ensure_timers(def);
            }
            Settled::Motion => self.ensure_timers(def),
            // Tab walks the ring and Escape leaves it, so a key moves the
            // focus as readily as a press does (`compose`).
            Settled::Middle | Settled::Key => self.aim_keyboard(def),
            // The drag is over: the tick goes back to what the tree actually
            // asks for (it stays on only if a live widget wants it).
            Settled::Release => self.on_tree_changed(),
        }
    }

    /// The last timer ran out: the tick goes back to what the trees ask for.
    fn timers_ran(&mut self) {
        if !self.timers_pending() {
            self.on_tree_changed();
        }
    }

    fn place(&self, def: i32, x: f64, y: f64) -> (f64, f64) {
        match self.canvases.get(&def) {
            Some(slot) => at_fit(slot.window.as_ref(), self.host.ui_scale(def), x, y),
            None => (x, y),
        }
    }

    /// **A release the page never saw.** The primary button can come up
    /// outside the browser window -- over another application, after an
    /// alt-tab -- and no event reaches the document; winit synthesizes a
    /// button event only from a move that *reports* a change, which that move
    /// does not. So the drag is still held, and the next move looks exactly
    /// like a drag step: whatever is in hand teleports to wherever the
    /// pointer came back in. A desktop window cannot lose a release, so this
    /// is the page's to read, off the browser's own button mask
    /// ([`CanvasSlot::buttons`]).
    fn released_unseen(&self, def: i32) -> bool {
        self.canvases
            .get(&def)
            .is_some_and(|slot| slot.buttons.get() & 1 == 0)
    }
}

/// **A page's canvas under the one frame**: its drawing waits for the
/// canvas' device, it reads the buses the page streams, and what it reads
/// is clocked by the page's monotonic clock. Before a frame the canvas reads
/// again what it was told to, and after one it asks for what it could not
/// draw: a page cannot map the samples, so it reads exactly that span back.
impl Framed for WebApp {
    const NO_DEVICE: &'static str = "the canvas has no GPU yet";

    fn reads_fed(&self, _def: i32) -> bool {
        true
    }

    fn fetching(&self, def: i32) -> bool {
        self.fetches.pending_for(def)
    }

    fn window_render(&self, def: i32) -> Option<&WindowRender> {
        self.canvases.get(&def)?.render.as_ref()
    }

    fn frame_parts(&mut self, def: i32) -> Option<FrameParts<'_>> {
        let WebApp {
            host,
            canvases,
            buses,
            server_rate,
            ..
        } = self;
        let slot = canvases.get_mut(&def)?;
        let bus: &dyn BusSource = &**buses;
        Some(FrameParts {
            host,
            render: slot.render.as_mut(),
            hand: &slot.hand,
            own: None,
            bus: Some(bus),
            clock: Some(bus),
            rate: Some(*server_rate),
        })
    }

    fn picture_hold(&mut self) -> &mut PictureHold {
        &mut self.hold
    }

    fn hold_ms(&self) -> f64 {
        super::canvas::now_ms()
    }

    fn frame_ms() -> f64 {
        super::canvas::now_ms()
    }

    fn still(&self) -> bool {
        self.still
    }

    fn refresh_window(&mut self, def: i32) {
        if let (Some(slot), Some(tree)) =
            (self.canvases.get_mut(&def), self.host.tree_unmarked(def))
            && let Some(render) = slot.render.as_mut()
        {
            let extents = render.fill_slots(tree);
            self.host.apply_extents(extents);
        }
    }

    /// A pane's floor is the dock's to keep, not its canvas'.
    fn keep_min_size(&mut self, def: i32, min: Option<(u32, u32)>) {
        if !self.shells.is_pane(def)
            && let Some(slot) = self.canvases.get_mut(&def)
        {
            let window = slot.window.clone();
            crate::gpu::keep_min_size(window.as_ref(), &mut slot.min_px, min);
        }
    }

    /// **First, whatever was told to read itself again.** A `reload` is the
    /// element forgetting what it resolved, so a fill that ran before the
    /// reload was served would fill from nothing and leave the stale picture
    /// on the canvas.
    fn frame_begins(&mut self, def: i32) {
        self.reload_bulk(def);
    }

    /// What the picture waits on is asked as a drawn frame asks it, and the
    /// canvas is looked at again a frame later.
    fn frame_held(&mut self, def: i32) {
        self.fetch_wanted_spans(def);
        self.request_redraw(def);
    }

    fn frame_ends(&mut self, def: i32, _head: f64) {
        self.fetch_wanted_spans(def);
        // a frame that left a group's sum owed starts the tick that sums it
        if self.tick.is_none() && self.owes_sums() {
            self.ensure_tick(true);
        }
    }
}
