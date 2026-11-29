//! **The dock, in a page**: one canvas whose surface shows every window
//! the host opens as a pane of it ([`crate::host::dock`]), once the page
//! handed one over ([`GuiBridge::dock`](super::bridge::GuiBridge)).
//!
//! The routing of an event to a pane or to the dock's chrome, what a pane
//! is told when the layout moves and the dock's door on the wire
//! (`/gui_dock`) are the one front's ([`crate::host::front::dock`]); what
//! this adds is what a page's shell is. A pane is a [`CanvasSlot`] in every
//! way but its canvas -- it draws with the dock's canvas window, into a
//! texture of its own on the dock's device, its hand sharing the modifiers
//! and the buttons the browser reports over that canvas -- and
//! [`WebApp::on_def_event`] is what it hears. The shell's device comes up
//! asynchronously, its size and density are the page's to report, and a
//! finger is routed here, as a pointer is by the front.
//!
//! A window taken out of the dock is a **floating panel**: a canvas of its
//! own appended to the page, drawn as the dock draws a panel -- its pane
//! under its bar ([`Dock::floating`]) -- so it is a shell like the dock's,
//! with one pane and no pages ([`Which::Float`]).

use serde_json::Value;

use super::canvas::{PointerListener, watch_buttons};
use super::capture::CaptureOf;
use super::input::PAGE_POINTER_PX;
use super::*;
use crate::host::dock::{Composer, Dock, Which, divider_color};
use crate::host::front::dock::{Docked, Shells, dialog_views, pane_views, picture};
use crate::host::pointer::Pointer;

/// **A shell's canvas, in a page**: its window, its surface once the GPU
/// is up, and what the browser says over it.
pub(super) struct Own {
    window: Arc<Window>,
    /// The surface's GPU and the copy into it, once the device resolved.
    render: Option<(Gpu, Composer)>,
    /// What the browser says of the buttons over the canvas, shared with
    /// every pane's slot (`CanvasSlot::buttons`), as the modifiers are
    /// shared with every pane's hand.
    buttons: Rc<Cell<u16>>,
    _listener: Option<PointerListener>,
    /// Ctrl+V let through to the browser on the shell's canvas, its paste
    /// the pane the keyboard goes to (`clipboard`).
    _paster: Option<super::clipboard::Paster>,
    /// A size the page reported before the GPU came up.
    pending_size: Option<(u32, u32)>,
}

/// The dock's shell, or a floating panel's.
pub(super) type Shell = crate::host::front::dock::Shell<Own>;

impl Docked for WebApp {
    type Own = Own;

    const NO_DOCK: &'static str = "the dock is not open: the page has not handed it a canvas";

    const EMPTY_DOCK_CLOSES: bool = false;

    fn shells(&self) -> &Shells<Own> {
        &self.shells
    }

    fn shells_mut(&mut self) -> &mut Shells<Own> {
        &mut self.shells
    }

    fn shells_and_host(&mut self) -> (&mut Shells<Own>, &mut Host) {
        (&mut self.shells, &mut self.host)
    }

    fn pane_fit(&mut self, def: i32, w: u32, h: u32) {
        let Some(slot) = self.canvases.get_mut(&def) else {
            return;
        };
        if let Some(render) = slot.render.as_mut()
            && (render.gpu.config.width, render.gpu.config.height) != (w, h)
        {
            render.gpu.resize(w, h);
            slot.request_redraw();
        }
    }

    fn pane_seen(&mut self, def: i32, seen: bool) {
        if let Some(slot) = self.canvases.get_mut(&def) {
            slot.visible = seen;
            if seen {
                slot.request_redraw();
            }
        }
    }

    fn shell_redraw(&self, which: Which) {
        if let Some(shell) = self.shells.get(which) {
            shell.own.window.request_redraw();
        }
    }

    fn shell_pointer(&mut self, which: Which, pointer: Pointer) {
        if let Some(shell) = self.shells.get(which) {
            shell
                .own
                .window
                .set_cursor(self.cursors.cursor(pointer, PAGE_POINTER_PX));
        }
    }

    fn pane_event(&mut self, _: &ActiveEventLoop, def: i32, event: WindowEvent) {
        self.on_def_event(def, event);
    }

    fn move_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        def: i32,
        into: bool,
    ) -> Result<(), String> {
        WebApp::move_window(self, event_loop, def, into)
    }

    fn close_by_hand(&mut self, _: &ActiveEventLoop, def: i32) {
        WebApp::close_by_hand(self, def);
    }

    fn shell_capture(
        &mut self,
        which: Which,
        seq: i32,
        path: String,
        from: ClientId,
    ) -> Result<Option<Value>, String> {
        self.dock_capture(which, seq, path, from).map(|()| None)
    }

    /// A floating panel's canvas leaves the page with it.
    fn shell_dropped(&mut self, shell: Shell) {
        if let Some(element) = shell.own.window.canvas() {
            element.remove();
        }
    }

    /// A tab rested on waits for its tip on the page's tick.
    fn dock_hovered(&mut self) {
        if self.shells.waiting() {
            self.ensure_tick(true);
        }
    }
}

impl WebApp {
    /// Whether `id` is a shell's canvas window: the dock's or a floating
    /// panel's.
    pub(super) fn is_dock_window(&self, id: WindowId) -> bool {
        self.shell_of(id).is_some()
    }

    /// The shell whose canvas window is `id`.
    pub(super) fn shell_of(&self, id: WindowId) -> Option<Which> {
        self.shells.find(|s| s.own.window.id() == id)
    }

    /// **The page hands the dock its canvas**: every window opened from
    /// now on is a pane of it, and so is every window already open.
    pub(super) fn open_dock(
        &mut self,
        event_loop: &ActiveEventLoop,
        canvas: web_sys::HtmlCanvasElement,
    ) {
        if !self.resumed {
            self.pending_dock = Some(canvas);
            return;
        }
        if self.shells.main.is_some() {
            return log("the dock already has its canvas");
        }
        let attrs = Window::default_attributes()
            .with_title("clausters dock")
            .with_active(false)
            .with_canvas(Some(canvas))
            .with_append(false);
        let Some(shell) = self.open_shell(event_loop, attrs, Which::Main) else {
            return;
        };
        self.shells.main = Some(shell);
        self.host.dock = true;
        // the windows already open move into it
        let open: Vec<i32> = self.canvases.keys().copied().collect();
        for def in open {
            self.attach(event_loop, def, None);
        }
    }

    /// **A shell over a canvas**: its window made from `attrs`, the
    /// browser's buttons watched over it, and its device asked for
    /// (`WebEvent::DockGpuReady` answers it).
    fn open_shell(
        &mut self,
        event_loop: &ActiveEventLoop,
        attrs: winit::window::WindowAttributes,
        which: Which,
    ) -> Option<Shell> {
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                log(&format!("dock: cannot open its canvas: {e}"));
                return None;
            }
        };
        let buttons = Rc::new(Cell::new(0));
        let mods = crate::host::front::Mods::default();
        let listener = watch_buttons(&window, &buttons, mods.cell());
        let paster = window.canvas().and_then(|c| {
            let to = super::clipboard::PasteTo::Shell(which);
            super::clipboard::Paster::attach(self.id, to, c.into(), true)
        });
        let scale = window.scale_factor() as f32;
        let metrics = self.host.metrics.resolved(scale);
        let layout = match which {
            Which::Main => Dock::new((1, 1), metrics),
            Which::Float(_) => Dock::floating((1, 1), metrics),
        };
        log("dock: canvas attached; requesting GPU adapter");
        let (proxy, host) = (web_proxy(), self.id);
        let samples = self.host.msaa;
        let gpu_window = window.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match Gpu::new(gpu_window, samples).await {
                Ok(gpu) => {
                    if let Some(proxy) = proxy {
                        let _ = proxy.send_event(HostEvent::To(
                            host,
                            WebEvent::DockGpuReady(which, Box::new(gpu)),
                        ));
                    }
                }
                Err(e) => {
                    log(&e);
                    set_status(&e);
                }
            }
        });
        let mut shell = Shell::new(
            layout,
            scale,
            Own {
                window,
                render: None,
                buttons,
                _listener: listener,
                _paster: paster,
                pending_size: None,
            },
        );
        shell.mods = mods;
        Some(shell)
    }

    /// **Canvas slot `def` as a floating panel**: a canvas of its own
    /// appended to the page, as a window the host opens with no place is,
    /// of the size the window declares with its panel's bar above it.
    pub(super) fn open_float(&mut self, event_loop: &ActiveEventLoop, def: i32) {
        let (w, h) = self.host.window_size(def).unwrap_or(CANVAS_SIZE);
        let bar = Dock::floating((1, 1), self.host.metrics.resolved(1.0)).bar_height();
        let attrs = Window::default_attributes()
            .with_title(format!("clausters-gui {def}"))
            .with_inner_size(LogicalSize::new(f64::from(w), f64::from(h + bar)))
            .with_active(false)
            .with_append(true);
        let Some(shell) = self.open_shell(event_loop, attrs, Which::Float(def)) else {
            return;
        };
        self.host.set_ui_scale(def, shell.scale);
        if let Some((pw, ph)) = self.host.window_size_px(def) {
            let bar = shell.layout.bar_height();
            let _ = shell
                .own
                .window
                .request_inner_size(PhysicalSize::new(pw, ph + bar));
        }
        self.shells.floats.insert(def, shell);
        self.attach_pane(Which::Float(def), def);
    }

    /// **Canvas slot `def` as a pane** of shell `which`: the shell's
    /// canvas window, its buttons and modifiers, a texture of its own once
    /// the device is up. The panes already there make room for it.
    pub(super) fn attach_pane(&mut self, which: Which, def_id: i32) {
        if self.shells.get(which).is_none() {
            return;
        }
        if let Some(old) = self.canvases.remove(&def_id) {
            // a canvas of its own it had goes; the page's element is the page's
            self.by_winit.remove(&old.window.id());
            if old.appended
                && let Some(element) = old.window.canvas()
            {
                element.remove();
            }
        }
        self.place_pane(which, def_id);
        let Some(shell) = self.shells.get(which) else {
            return;
        };
        let mut slot = CanvasSlot::new(shell.own.window.clone());
        slot.buttons = shell.own.buttons.clone();
        slot.hand.mods = shell.mods.clone();
        slot.composer = compose::Composer::attach(self.id, def_id);
        let window = shell.own.window.clone();
        self.canvases.insert(def_id, slot);
        log(&format!("def {def_id}: a pane of the dock"));
        self.pane_render(def_id);
        self.settle_dock();
        window.request_redraw();
    }

    /// **The dock's clock**, on the page's tick: a tab rested on long
    /// enough shows its tip.
    pub(super) fn advance_dock_timers(&mut self) {
        let now = js_sys::Date::now();
        for shell in self.shells.iter_mut() {
            if shell.layout.waiting() && shell.layout.elapsed(now) {
                shell.own.window.request_redraw();
            }
        }
    }

    /// Gives pane `def` its texture on the dock's device, once there is
    /// one, and builds its resources against it.
    fn pane_render(&mut self, def: i32) {
        let WebApp {
            shells, canvases, ..
        } = self;
        let Some(shell) = shells
            .floats
            .get(&def)
            .or_else(|| shells.main.as_ref().filter(|s| s.layout.holds(def)))
        else {
            return;
        };
        let (Some((gpu, _)), Some(rect)) = (shell.own.render.as_ref(), shell.layout.rect(def))
        else {
            return;
        };
        let Some(slot) = canvases.get_mut(&def) else {
            return;
        };
        if slot.render.is_some() {
            return;
        }
        let gpu = Gpu::pane(gpu, rect.w, rect.h);
        slot.render = Some(WindowRender {
            renderers: Renderers::new(&gpu.device, gpu.target()),
            batches: Batches::new(&gpu.device, gpu.target()),
            gpu,
            waveforms: HashMap::new(),
            spectrograms: HashMap::new(),
            canvases: HashMap::new(),
        });
        let pending = std::mem::take(&mut slot.pending_bulk);
        self.build_resources(def);
        for (at, data) in pending {
            self.place_bulk_at(def, at, data);
        }
        self.request_redraw(def);
    }

    /// The dock's device is up: the surface takes the canvas' size, and
    /// every pane waiting for it gets its texture.
    pub(super) fn dock_gpu_ready(&mut self, which: Which, mut gpu: Gpu) {
        let Some(shell) = self.shells.get_mut(which) else {
            return;
        };
        let size = shell.own.window.inner_size();
        let (w, h) = if size.width > 0 && size.height > 0 {
            (size.width, size.height)
        } else {
            shell.own.pending_size.unwrap_or((size.width, size.height))
        };
        gpu.resize(w, h);
        shell.layout.set_size((w.max(1), h.max(1)));
        log(&format!(
            "dock: GPU device ready on {}; surface {}x{}",
            gpu.adapter, gpu.config.width, gpu.config.height
        ));
        let composer = Composer::new(&gpu.device, gpu.config.format);
        shell.own.render = Some((gpu, composer));
        let panes = shell.layout.panes();
        self.settle_dock();
        for def in panes {
            self.pane_render(def);
        }
    }

    /// **The page sized the dock's canvas**, in device pixels at the
    /// density `scale`: the surface follows, and every pane its place.
    pub(super) fn resize_dock(&mut self, width: u32, height: u32, scale: f32) {
        let Some(shell) = self.shells.main.as_mut() else {
            return;
        };
        let _ = shell
            .own
            .window
            .request_inner_size(PhysicalSize::new(width, height));
        match shell.own.render.as_mut() {
            Some((gpu, _)) => gpu.resize(width, height),
            None => shell.own.pending_size = Some((width, height)),
        }
        shell.layout.set_size((width.max(1), height.max(1)));
        if shell.scale != scale {
            self.rescale_shell(Which::Main, scale);
        }
        self.settle_dock();
        self.shell_redraw(Which::Main);
    }

    /// **Window `def` closed by a hand**: its owner, asked first where it
    /// asks (`ask_close`), or told it closed -- and the windows that depend
    /// on it close with it.
    fn close_by_hand(&mut self, def: i32) {
        if let Some(ctx) = self.window_ctx(def)
            && let Some(slot) = self.canvases.get_mut(&def)
            && let Some(effects) = slot.hand.gestures.close(&mut self.host, &ctx)
        {
            self.apply_gesture_effects(effects);
            return;
        }
        // the windows that depend on it close with it -- the applications'
        #[cfg(feature = "apps")]
        for dependent in self.host.take_dependents(def) {
            self.closed_by_hand(dependent);
        }
        self.closed_by_hand(def);
    }

    /// **The dock closes as the host decided** ([`crate::host::DockClose`]),
    /// for a script's `{"verb": "close"}`: a page has no window of its own
    /// for a hand to close.
    pub(super) fn dock_closed(&mut self, close: crate::host::DockClose) {
        use crate::host::DockClose;
        let mut panes: Vec<i32> = self
            .shells
            .main
            .as_ref()
            .map(|s| s.layout.panes().to_vec())
            .unwrap_or_default();
        panes.extend(self.shells.undocked.iter().copied());
        match close {
            DockClose::Asked => {}
            DockClose::Panes => {
                for def in panes {
                    self.close_by_hand(def);
                }
            }
            DockClose::All => {
                for def in panes {
                    self.closed_by_hand(def);
                }
            }
        }
    }

    fn closed_by_hand(&mut self, def: i32) {
        self.queue_to(
            self.origin(def),
            OscMessage {
                addr: crate::host::GUI_CLOSED.into(),
                args: vec![OscType::Int(def)],
            },
        );
        // an application's window is the application's to let go
        #[cfg(feature = "apps")]
        self.host.closed_by_user(def);
        self.drop_own(def);
        self.shells.undocked.remove(&def);
        self.fetches.drop_def(def);
        self.on_tree_changed();
    }

    /// **Window `def` moves into the dock (`into`) or out of it** into a
    /// canvas of its own, appended to the page as a window the host opens
    /// with no place is: its GPU state goes with the surface it drew on, and
    /// it is built again where it goes -- the def and the state the host
    /// holds of it as they were, its gesture machine and its histories
    /// carried, its pictures read again.
    pub(super) fn move_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        def: i32,
        into: bool,
    ) -> Result<(), String> {
        if self.shells.main.is_none() {
            return Err(Self::NO_DOCK.into());
        }
        self.movable(def, into)?;
        let old = self
            .canvases
            .get_mut(&def)
            .ok_or_else(|| format!("no window {def}"))?;
        let gestures = std::mem::take(&mut old.hand.gestures);
        let histories = std::mem::take(&mut old.histories);
        self.drop_own(def);
        if into {
            self.shells.undocked.remove(&def);
        } else {
            self.shells.undocked.insert(def);
        }
        self.attach(event_loop, def, None);
        if let Some(slot) = self.canvases.get_mut(&def) {
            slot.hand.gestures = gestures;
            slot.histories = histories;
        }
        self.start_bulk(def);
        self.on_tree_changed();
        log(&format!(
            "def {def}: {}",
            if into {
                "put back in the dock"
            } else {
                "taken out of the dock"
            }
        ));
        Ok(())
    }

    /// **Window `def` leaves where it is drawn**: out of the dock if it is a
    /// pane, its own canvas off the page if this front appended one.
    pub(super) fn drop_own(&mut self, def: i32) {
        if let Some(slot) = self.canvases.remove(&def)
            && !self.is_dock_window(slot.window.id())
        {
            self.by_winit.remove(&slot.window.id());
            if slot.appended
                && let Some(element) = slot.window.canvas()
            {
                element.remove();
            }
        }
        self.unplace_pane(def);
    }

    /// **What the page said of a shell's canvas**: what a pane hears handed
    /// to it ([`Docked::dock_input`]), a touch to the pane under it, and what
    /// is the whole canvas' -- its frame, its size -- to the dock.
    pub(super) fn dock_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        which: Which,
        event: WindowEvent,
    ) {
        if self.dock_input(event_loop, which, &event) {
            return;
        }
        let Some(shell) = self.shells.get_mut(which) else {
            return;
        };
        match event {
            WindowEvent::RedrawRequested => self.compose_dock(which),
            WindowEvent::Resized(size) => {
                if let Some((gpu, _)) = shell.own.render.as_mut() {
                    gpu.resize(size.width, size.height);
                }
                shell
                    .layout
                    .set_size((size.width.max(1), size.height.max(1)));
                shell.own.window.request_redraw();
                self.settle_dock();
            }
            WindowEvent::Touch(mut touch) => {
                // a finger goes where a pointer would: its pane, its pixels
                let (x, y) = (touch.location.x, touch.location.y);
                let pane = match touch.phase {
                    TouchPhase::Started => {
                        shell.layout.moved(x, y);
                        shell.layout.pressed()
                    }
                    TouchPhase::Ended | TouchPhase::Cancelled => shell.layout.released(),
                    TouchPhase::Moved => shell.layout.moved(x, y).to.map(|(def, _)| def),
                };
                if let Some(def) = pane
                    && let Some((lx, ly)) = shell.layout.local(def, x, y)
                {
                    touch.location = winit::dpi::PhysicalPosition::new(lx, ly);
                    self.on_def_event(def, WindowEvent::Touch(touch));
                }
                let handed = self.settle_dock();
                self.hand_over(event_loop, handed);
            }
            _ => {}
        }
    }

    /// **The dock's frame**: each shown pane that asked for a frame draws
    /// it into its texture, then every shown pane is copied into its place
    /// in the surface with the dock's chrome over them.
    fn compose_dock(&mut self, which: Which) {
        let Some(shown) = self
            .shells
            .get(which)
            .map(|s| s.layout.placed().map(|(def, _)| def).collect::<Vec<_>>())
        else {
            return;
        };
        for def in shown {
            if self.canvases.get(&def).is_some_and(|s| s.owed.take()) {
                self.draw(def);
            }
        }
        let clear = divider_color(&self.host.theme);
        let WebApp {
            shells,
            canvases,
            host,
            ..
        } = self;
        let Some(shell) = shells.get_mut(which) else {
            return;
        };
        let now = js_sys::Date::now();
        let batches = |def: i32| Some(&canvases.get(&def)?.render.as_ref()?.batches);
        let chrome = picture(
            &mut shell.layout,
            batches,
            host,
            host.motion().then_some(now),
        );
        // the dock's menu or a tab's tip coming in asks for the next frame
        if shell.layout.entering(now) {
            shell.own.window.request_redraw();
        }
        let Some((gpu, composer)) = shell.own.render.as_mut() else {
            return;
        };
        let Some(surface) = gpu.surface() else {
            return;
        };
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => {
                surface.configure(&gpu.device, &gpu.config);
                shell.own.window.request_redraw();
                return;
            }
        };
        let target = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let views = pane_views(&shell.layout, |def| pane_view(canvases, def));
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("dock frame"),
            });
        let dialogs = dialog_views(&shell.layout, batches);
        composer.compose(gpu, &mut encoder, &target, clear, &views, &chrome, &dialogs);
        gpu.queue.submit(std::iter::once(encoder.finish()));
        frame.present();
    }

    /// **The dock's picture at `path`**: every shown pane drawn into its
    /// texture, composed with the chrome into a texture of the surface's
    /// size, and written into the page's storage once the card has it --
    /// answered then.
    fn dock_capture(
        &mut self,
        which: Which,
        seq: i32,
        path: String,
        from: ClientId,
    ) -> Result<(), String> {
        let shown: Vec<i32> = self
            .shells
            .get(which)
            .map(|s| s.layout.placed().map(|(def, _)| def).collect())
            .unwrap_or_default();
        // a capture is drawn at rest, the panes in it too
        self.still = true;
        for def in shown {
            if let Some(slot) = self.canvases.get(&def) {
                slot.request_redraw();
                slot.owed.set(false);
            }
            self.draw(def);
        }
        self.still = false;
        let clear = divider_color(&self.host.theme);
        let host_id = self.id;
        let WebApp {
            shells,
            canvases,
            host,
            ..
        } = self;
        let shell = shells.get_mut(which).ok_or("the dock closed")?;
        let batches = |def: i32| Some(&canvases.get(&def)?.render.as_ref()?.batches);
        let chrome = picture(&mut shell.layout, batches, host, None);
        let (gpu, composer) = shell
            .own
            .render
            .as_mut()
            .ok_or("the dock's device is not up yet")?;
        let views = pane_views(&shell.layout, |def| pane_view(canvases, def));
        let dialogs = dialog_views(&shell.layout, batches);
        let readback = composer.capture(gpu, clear, &views, &chrome, &dialogs)?;
        wasm_bindgen_futures::spawn_local(super::capture::finish(
            host_id,
            CaptureOf::Dock(seq, from),
            path,
            readback,
            gpu.device.clone(),
        ));
        Ok(())
    }
}

/// The texture pane `def` draws into, once its device is up.
fn pane_view(canvases: &HashMap<i32, CanvasSlot>, def: i32) -> Option<&wgpu::TextureView> {
    canvases.get(&def)?.render.as_ref()?.gpu.pane_view()
}
