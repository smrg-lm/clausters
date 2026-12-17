//! One host instance's **canvases**: the per-`window`-def surface, its GPU
//! resources and the draw.
//!
//! The browser counterpart of the native front's window lifecycle
//! (`gui::windows`, which this build does not compile): a page hands a `<canvas>` per
//! `window`-rooted def to [`GuiBridge::attach`](super::bridge::GuiBridge), and
//! everything a def needs to be painted -- the wgpu surface, the heavy views'
//! slots, the two painters, the gesture state -- hangs off the [`CanvasSlot`]
//! it opens. The draw itself is [`super::super::frame::render`], the same one
//! the desktop calls, which is what makes the two pixel-faithful.

use super::*;
use crate::host::front::dock::Docked;
use crate::host::front::window::{Framed, WindowRender};
use crate::host::front::{Hand, Mods};

/// One canvas: a `window`-rooted GuiDef's drawing surface and everything that
/// follows it: what the native front's `WindowState` is to a desktop window
/// -- a desktop keeps one per window-rooted def, and a document holds N
/// canvases for the same reason a desktop holds N windows -- around the same
/// [`WindowRender`], once the canvas' device resolved.
///
/// The host learns nothing about HTML from it: the page says *this def draws
/// into this canvas, at this size, and right now it is (not) visible*.
pub(super) struct CanvasSlot {
    pub(super) window: Arc<dyn Window>,
    /// This front appended the canvas, so nobody else reports its density:
    /// a change of the display's scale is read off winit's event.
    pub(super) appended: bool,
    /// The server buffer each view reads, by widget: what a redefine keeps
    /// the pictures of (`frame::carry_slots`).
    pub(super) reads: HashMap<i32, i32>,
    /// The GPU resources, once the async device resolved.
    pub(super) render: Option<WindowRender>,
    /// The smallest size the canvas was last told it may be made
    /// ([`crate::gpu::keep_min_size`]).
    pub(super) min_px: Option<(u32, u32)>,
    /// A size that arrived before the GPU was ready (so `render` was `None` and
    /// it could not be applied yet); replayed on `GpuReady` so the surface is
    /// configured to the real size for the first frame, not a stale 1x1.
    pub(super) pending_size: Option<(u32, u32)>,
    /// Whether the canvas is in the viewport. A hidden one is skipped on the
    /// tick and its buses leave the subscription: a document can hold fifty
    /// canvases with three in view, and the browser's own compositing skip does
    /// not stop *us* from computing a frame or the server from streaming for it.
    pub(super) visible: bool,
    /// Whether a frame was asked for since the last one: what a pane of the
    /// dock is drawn for, since the dock's frame is asked by all of them.
    pub(super) owed: Cell<bool>,
    /// What the canvas' input keeps between events: its gesture machine, the
    /// pointer, the modifiers held, the finger driving it.
    ///
    /// **The modifiers are read off the pointer events**, as the browser
    /// reported them on the last pointer or wheel event over this canvas,
    /// rather than tracked from winit's `ModifiersChanged`, which a page gets
    /// only while the canvas has DOM focus (`window_target.rs`:
    /// `has_focus.get() && ...`). A reader who has not clicked the canvas yet
    /// holds Shift and pans nothing; one who releases it after clicking away
    /// leaves the front believing it is still down, and a plain drag pans.
    /// Every pointer event carries `shiftKey`/`ctrlKey`/`altKey` whatever has
    /// focus, which is the same fact without the gap -- the reason
    /// [`CanvasSlot::buttons`] is read the same way.
    pub(super) hand: Hand,
    /// **Which mouse buttons the browser says are down**, as of the last
    /// pointer event on this canvas -- the bitmask of `PointerEvent.buttons`.
    ///
    /// A desktop window cannot lose a release: the OS delivers the button-up to
    /// whoever captured the pointer. A page can -- the button comes up outside
    /// the browser window, over another application, after an alt-tab -- and
    /// winit synthesizes a button event only from a move that *reports* a
    /// change (`PointerEvent.button != -1`), which such a move does not. So the
    /// gesture machine would still be holding whatever was in hand, and the
    /// next move back over the canvas would look exactly like a drag step: the
    /// thing in hand teleports to wherever the pointer came back in, and the
    /// edit it amounts to is never sent because no release ever happens.
    ///
    /// The shell reads the browser's own answer and ends the drag itself. This
    /// is the browser front's job and not the host's: the host is one
    /// implementation and must be handed the same press -> drag -> release either
    /// side, which is what this restores.
    pub(super) buttons: Rc<Cell<u16>>,
    /// Kept alive for as long as the canvas is: dropping it removes the
    /// listener that fills it.
    pub(super) pointer_listener: Option<PointerListener>,
    /// The retained history per watched **bus** -- the browser half of
    /// `retention`, filled from the `/bus_tapStream.reply` store exactly as the
    /// native tick fills it from the segment. What each *view* makes of a
    /// history is the view's own, and lives in the element.
    pub(super) histories: HashMap<i32, live::BusHistory>,
    /// Fetched waveforms/spectrograms that arrived before the GPU was ready,
    /// placed on `GpuReady` (plots need no GPU and are placed immediately).
    pub(super) pending_bulk: Vec<((i32, crate::host::widget::element::SlotKey), Loaded)>,
    /// The hidden editable element that owns the keyboard while a text widget
    /// is focused, so the browser composes for it (`compose`). `None` on a
    /// document that would not have one, which costs only composition.
    pub(super) composer: Option<compose::Composer>,
    /// The listeners that let Ctrl+V through to the browser, whose `paste`
    /// hands its text over (`clipboard`).
    pub(super) paster: Option<super::clipboard::Paster>,
    /// The listeners of a drag of files over the canvas (`dropped`).
    pub(super) dropper: Option<super::dropped::Dropper>,
}

/// The window-level pointer listener a [`CanvasSlot`] keeps, removed when the
/// canvas goes: a detached canvas whose listener stayed would keep reading a
/// rectangle nothing draws into.
pub(super) struct PointerListener {
    window: web_sys::Window,
    closure: Closure<dyn FnMut(web_sys::MouseEvent)>,
}

/// The events a gesture is made of, watched together -- the three pointer ones
/// and the wheel, which carries the modifiers a zoom is qualified by.
const POINTER_EVENTS: [&str; 4] = ["pointerdown", "pointermove", "pointerup", "wheel"];

impl Drop for PointerListener {
    fn drop(&mut self) {
        for name in POINTER_EVENTS {
            let _ = self.window.remove_event_listener_with_callback_and_bool(
                name,
                self.closure.as_ref().unchecked_ref(),
                true,
            );
        }
    }
}

/// Whether the page runs on a Mac (an iPad or an iPhone with a keyboard reads
/// Command the same way), asked of the browser once.
pub(super) fn on_mac() -> bool {
    thread_local! {
        static MAC: bool = web_sys::window()
            .and_then(|w| w.navigator().platform().ok())
            .is_some_and(|p| p.starts_with("Mac") || p.starts_with("iP"));
    }
    MAC.with(|m| *m)
}

impl CanvasSlot {
    pub(super) fn new(window: Arc<dyn Window>) -> Self {
        Self {
            window,
            appended: false,
            reads: HashMap::new(),
            render: None,
            min_px: None,
            pending_size: None,
            visible: true,
            owed: Cell::new(true),
            hand: Hand::default(),
            buttons: Rc::new(Cell::new(0)),
            pointer_listener: None,
            histories: HashMap::new(),
            pending_bulk: Vec::new(),
            composer: None,
            paster: None,
            dropper: None,
        }
    }

    /// Follows the browser's own **button state** and **modifier keys** on this
    /// canvas, so a release the page never saw is caught on the next move (see
    /// [`CanvasSlot::buttons`]) and a Shift-drag means Shift whether or not the
    /// canvas has been clicked yet (see [`CanvasSlot::mods`]).
    ///
    /// On `window` in the capture phase, so the mask is already stored by the
    /// time winit's own handler turns the event into a `PointerMoved`. Anything
    /// whose target is not this canvas is another canvas' (or the page's) and
    /// is left alone.
    fn watch_buttons(&mut self) {
        self.pointer_listener =
            watch_buttons(self.window.as_ref(), &self.buttons, self.hand.mods.cell());
    }

    /// Forgets everything derived from a def's tree, keeping the canvas itself
    /// -- the rebuild semantics of a re-`/gui_def` and of a `/gui_free`.
    pub(super) fn clear_def_state(&mut self) {
        self.pending_bulk.clear();
        self.reads.clear();
        if let Some(render) = self.render.as_mut() {
            render.waveforms.clear();
            render.spectrograms.clear();
        }
    }

    pub(super) fn fb(&self) -> (u32, u32) {
        self.render.as_ref().map_or((1, 1), WindowRender::fb)
    }

    /// **The canvas' picture changed**: asks for a whole frame. What every
    /// redraw of this front is, but a tick's that found only a line moved.
    pub(super) fn request_redraw(&self) {
        if let Some(render) = &self.render {
            render.batches.want_whole();
        }
        self.owed.set(true);
        ask(&*self.window);
    }

    /// **Only what moves moved** -- a playhead's counter, a fed value, a
    /// reading written as a live prop: asks for a frame that may keep the
    /// canvas' picture and draw its live layers again.
    pub(super) fn request_redraw_live(&self) {
        if let Some(render) = &self.render {
            render.batches.want_live();
        }
        self.owed.set(true);
        ask(&*self.window);
    }

    /// **A view the host moved, and what moves**: asks for a frame that may
    /// move the canvas' picture with the view and draw the strips it
    /// uncovered.
    pub(super) fn request_redraw_scroll(&self) {
        if let Some(render) = &self.render {
            render.batches.want_scroll();
        }
        self.owed.set(true);
        ask(&*self.window);
    }
}

thread_local! {
    /// The canvases a frame is asked of and not drawn yet.
    static ASKED: std::cell::RefCell<std::collections::HashSet<winit::window::WindowId>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

/// **Asks `window` for a frame, once until it is drawn.** Each ask of
/// winit's cancels the animation frame the canvas was waiting for and
/// requests another, and a dock's panes share its canvas: playing with
/// the mixer open, a page asked for about 80 animation frames a second to
/// draw 47. Asked again before the frame came, it is the same frame.
pub(super) fn ask(window: &dyn Window) {
    if ASKED.with(|asked| asked.borrow_mut().insert(window.id())) {
        window.request_redraw();
    }
}

/// **Canvas `id` is drawing the frame it was asked**: the next ask asks
/// again. Read where every event of the page's canvases comes in, before
/// the frame is drawn, so a frame that asks for the next one is heard.
pub(super) fn answered(id: winit::window::WindowId) {
    ASKED.with(|asked| asked.borrow_mut().remove(&id));
}

/// **Follows the browser's button state and modifier keys on `window`'s
/// canvas** into `buttons` and `mods` ([`CanvasSlot::buttons`],
/// [`CanvasSlot::mods`]): what a canvas slot keeps, and a dock's canvas
/// for all its panes. Answers the listener, which stops when dropped.
pub(super) fn watch_buttons(
    window: &dyn Window,
    buttons: &Rc<Cell<u16>>,
    mods: &Rc<Cell<u8>>,
) -> Option<PointerListener> {
    let canvas = window.canvas().map(|c| c.clone())?;
    let window = web_sys::window()?;
    let buttons = buttons.clone();
    let mods = mods.clone();
    let target = canvas.clone();
    let closure =
        Closure::<dyn FnMut(web_sys::MouseEvent)>::new(move |event: web_sys::MouseEvent| {
            // **A canvas inside a component is in a shadow root**, and an
            // event seen on `window` has already been *retargeted* to the
            // host element -- `target` is the `<clausters-...>` tag, never
            // the canvas, so the mask would stay 0 for every component on
            // the page and the first move of any drag would look like a
            // release the page never saw (see `CanvasSlot::buttons`): a
            // held key let go the moment the pointer moved, a ruler that
            // could not be dragged at all. The composed path is the one
            // view that still names the canvas itself.
            let canvas: &JsValue = target.as_ref();
            let mine = event.target().as_ref() == Some(target.as_ref())
                || event.composed_path().iter().any(|node| &node == canvas);
            if mine {
                // A wheel event is a `MouseEvent` too but carries no button
                // mask worth reading, so only the pointer ones set it.
                if let Some(pointer) = event.dyn_ref::<web_sys::PointerEvent>() {
                    buttons.set(pointer.buttons());
                }
                mods.set(Mods::bits(
                    event.shift_key(),
                    event.ctrl_key(),
                    event.alt_key(),
                    event.meta_key(),
                    on_mac(),
                ));
            }
        });
    let mut attached = false;
    for name in POINTER_EVENTS {
        attached |= window
            .add_event_listener_with_callback_and_bool(name, closure.as_ref().unchecked_ref(), true)
            .is_ok();
    }
    attached.then_some(PointerListener { window, closure })
}

impl WebApp {
    /// Gives `def_id` a canvas and starts its GPU bring-up.
    ///
    /// `canvas` is the element the component created -- the correct ownership,
    /// and the only way N of them can exist. `None` keeps the older posture, a
    /// canvas winit appends to `<body>`, which is what a page that feeds a
    /// `/gui_def` without attaching anything gets.
    pub(super) fn attach(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        def_id: i32,
        canvas: Option<web_sys::HtmlCanvasElement>,
    ) {
        if !self.resumed {
            // A window cannot be created before the loop resumes; `resumed`
            // drains this.
            self.pending_attach.push((def_id, canvas));
            return;
        }
        // **With a dock, a window is a pane of it**, whatever canvas
        // the page offered for it -- or, taken out of it, a floating panel's.
        if self.shells.main.is_some() {
            if canvas.is_some() {
                log(&format!(
                    "def {def_id}: a pane of the dock; the canvas offered for it is left empty"
                ));
            }
            if self.shells.undocked.contains(&def_id) {
                self.open_float(event_loop, def_id);
            } else {
                self.attach_pane(crate::host::dock::Which::Main, def_id);
            }
            return;
        }
        if let Some(old) = self.canvases.remove(&def_id) {
            self.by_winit.remove(&old.window.id());
            // a canvas this front appended goes with the slot; one the page
            // handed over is the page's
            if old.appended
                && let Some(element) = old.window.canvas().map(|c| c.clone())
            {
                element.remove();
            }
        }
        let appending = canvas.is_none();
        // **A canvas this front appends is the window's own**, as an OS
        // window is natively: created at the size the window declares. One the
        // page supplied is sized by the page (`WebEvent::Resize`).
        let (width, height) = appending
            .then(|| self.host.window_size(def_id))
            .flatten()
            .unwrap_or(CANVAS_SIZE);
        let attrs = WindowAttributes::default()
            .with_title(format!("clausters-gui {def_id}"))
            .with_surface_size(LogicalSize::new(width as f64, height as f64))
            // Not focused on creation: winit focuses a new canvas, and a
            // browser scrolls a freshly focused element into view -- so in a
            // document with several components the last one mounted would yank
            // the reader down to it. A click focuses it, which is when keyboard
            // input is wanted anyway.
            .with_active(false)
            .with_platform_attributes(Box::new(
                WindowAttributesWeb::default()
                    .with_canvas(canvas)
                    .with_append(appending),
            ));
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::<dyn Window>::from(w),
            Err(e) => return log(&format!("def {def_id}: cannot open a canvas: {e}")),
        };
        self.by_winit.insert(window.id(), def_id);
        if appending {
            // Nobody reports this canvas' density, so it is read here, as a
            // native window reads its display's: without it the surface was
            // laid out at a scale of 1 over the page's device pixels while a
            // pointer was read at the page's density, and on a display scaled
            // 1.25 every press landed a fifth short of its mark.
            self.host.set_ui_scale(def_id, window.scale_factor() as f32);
            if let Some((w, h)) = self.host.window_size_px(def_id) {
                let _ = window.request_surface_size(PhysicalSize::new(w, h).into());
            }
        }
        let mut slot = CanvasSlot::new(window.clone());
        slot.appended = appending;
        slot.watch_buttons();
        slot.composer = compose::Composer::attach(self.id, def_id);
        slot.paster = window.canvas().map(|c| c.clone()).and_then(|c| {
            let to = super::CanvasOf::Window(def_id);
            super::clipboard::Paster::attach(self.id, to, c.into(), true)
        });
        slot.dropper = window.canvas().map(|c| c.clone()).and_then(|c| {
            let to = super::CanvasOf::Window(def_id);
            super::dropped::Dropper::attach(self.id, to, c.into(), self.drag_taken.clone())
        });
        self.canvases.insert(def_id, slot);
        log(&format!(
            "def {def_id}: canvas attached; requesting GPU adapter"
        ));
        let (proxy, host) = (web_proxy(), self.id);
        let samples = self.host.msaa;
        wasm_bindgen_futures::spawn_local(async move {
            match Gpu::new(window, samples).await {
                Ok(gpu) => {
                    if let Some(proxy) = proxy {
                        let _ = proxy.send_event(HostEvent::To(
                            host,
                            WebEvent::GpuReady {
                                def_id,
                                gpu: Box::new(gpu),
                            },
                        ));
                    }
                }
                Err(e) => {
                    // No GPU adapter at all (neither WebGPU nor WebGL2): surface
                    // a clear, actionable message instead of aborting; the canvas
                    // stays blank but the page survives.
                    log(&e);
                    set_status(&e);
                }
            }
        });
    }

    /// Drops a def's canvas: the wgpu surface and every derived resource go.
    /// The `<canvas>` element itself belongs to the page, which removes it.
    pub(super) fn detach(&mut self, def_id: i32) {
        if let Some(slot) = self.canvases.remove(&def_id)
            && !self.is_dock_window(slot.window.id())
        {
            self.by_winit.remove(&slot.window.id());
        }
        self.unplace_pane(def_id);
        self.pending_attach.retain(|(id, _)| *id != def_id);
        self.fetches.drop_def(def_id);
        self.on_tree_changed();
    }

    /// (Re)builds one canvas' GPU resources from what the tree already holds:
    /// every element that claimed a slot fills it here (`path`/`cache`/`buffer`
    /// references load async through
    /// [`fetch_bulk`](super::bulk::fetch_bulk) and the fetch machine).
    ///
    /// Called with a **fresh device** -- a canvas attached, a GPU that just came
    /// up -- so the slots start empty and the tree is told that whatever it had
    /// handed over is gone.
    pub(super) fn build_resources(&mut self, def: i32) {
        let Some(slot) = self.canvases.get_mut(&def) else {
            return;
        };
        let Some(render) = slot.render.as_mut() else {
            return;
        };
        let Some(tree) = self.host.window_def_mut(def) else {
            return;
        };
        render.waveforms.clear();
        render.spectrograms.clear();
        frame::slots_dropped(tree);
        let extents = render.fill_slots(tree);
        self.host.apply_extents(extents);
    }

    /// Renders one canvas' def through the shared frame path. The live inputs
    /// come from the streamed buses (meters/canvases read them in `render`, the
    /// scopes their tick-fed histories); the node tree stays empty until a
    /// browser node-tree path exists.
    pub(super) fn draw(&mut self, def: i32) {
        self.draw_frame(def, false);
    }

    /// **The picture of canvas `def`, drawn offscreen** (`/gui_capture`): a
    /// whole frame through the same path the screen's takes, copied into a
    /// buffer on its way back.
    pub(super) fn capture_frame(&mut self, def: i32) -> Result<frame::Readback, String> {
        self.draw_frame(def, true)
            .unwrap_or_else(|| Err("no canvas holds that window".into()))
    }

    /// Schedules a repaint of one canvas through winit's redraw request
    /// (drawing happens in `RedrawRequested`, the idiomatic path on the
    /// browser's animation frame).
    pub(super) fn request_redraw(&self, def: i32) {
        if let Some(slot) = self.canvases.get(&def) {
            slot.request_redraw();
        }
    }

    /// **Hands the keyboard back to the document**: blurs this def's canvas, so
    /// the browser's own sequential navigation carries on past the mounted
    /// GuiDef instead of the canvas holding every key forever.
    ///
    /// It is the browser half of [`GestureEffect::FocusOut`] and the reason
    /// that effect exists. A canvas is focusable (winit gives it a `tabindex`)
    /// and winit prevents the default on the keys it sees, so Tab inside a
    /// mounted def would otherwise never reach the page: blurring is what makes
    /// the ring an *entrance and an exit* rather than a trap. The page decides
    /// nothing here -- it is the host that knows the ring ran out.
    pub(super) fn blur(&self, def: i32) {
        let Some(canvas) = self
            .canvases
            .get(&def)
            .and_then(|s| s.window.canvas().map(|c| c.clone()))
        else {
            return;
        };
        if let Err(e) = canvas.blur() {
            log(&format!("def {def}: cannot release the keyboard: {e:?}"));
        }
    }
}

/// The page's monotonic clock, in milliseconds (`performance.now()`): what a
/// frame is timed by for `/gui_activity`.
pub(super) fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map_or(0.0, |p| p.now())
}
