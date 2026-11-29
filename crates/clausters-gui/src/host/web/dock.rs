//! **The dock, in a page**: one canvas whose surface shows every window
//! the host opens as a pane of it ([`crate::host::dock`]), once the page
//! handed one over ([`GuiBridge::dock`](super::bridge::GuiBridge)).
//!
//! The browser twin of the native front's `gui::dock`, which this build
//! does not compile: a pane is a [`CanvasSlot`] in every way but its canvas --
//! it draws with the dock's canvas window, into a texture of its own on
//! the dock's device -- and [`WebApp::on_def_event`] is what it hears.
//! What this adds is the canvas, its routing (to a pane, or to the dock's
//! own chrome), the frame that copies every shown pane into its surface with
//! the chrome over it, and the dock's door on the wire (`/gui_dock`).
//!
//! A window taken out of the dock is a **floating panel**: a canvas of its
//! own appended to the page, drawn as the dock draws a panel -- its pane
//! under its bar ([`Dock::floating`]) -- so it is a shell like the dock's,
//! with one pane and no pages ([`Which::Float`]).

use std::collections::HashSet;

use serde_json::Value;

use super::canvas::{PointerListener, watch_buttons};
use super::capture::CaptureOf;
use super::*;
use crate::host::dock::call::{self, Call};
use crate::host::dock::{Composer, Dock, Handed, Which, divider_color};
use crate::host::pointer::Pointer;
use crate::host::{PointerKind, PointerMods};

/// The dock's canvas, its surface once the GPU is up, and its panes.
pub(super) struct WebShell {
    window: Arc<Window>,
    /// The surface's GPU and the copy into it, once the device resolved.
    render: Option<(Gpu, Composer)>,
    layout: Dock,
    /// The page's density, which every pane is laid out at.
    scale: f32,
    /// What the browser says of the buttons and the modifiers over the
    /// canvas, shared with every pane's slot (`CanvasSlot::buttons`).
    buttons: Rc<Cell<u16>>,
    mods: crate::host::front::Mods,
    _listener: Option<PointerListener>,
    /// Ctrl+V let through to the browser on the shell's canvas, its paste
    /// the pane the keyboard goes to (`clipboard`).
    _paster: Option<super::clipboard::Paster>,
    /// A size the page reported before the GPU came up.
    pending_size: Option<(u32, u32)>,
    /// The panes behind another's tab, told they are not seen.
    hidden: HashSet<i32>,
    /// The pointer's shape the canvas shows ([`Dock::pointer_shape`]).
    cursor: Pointer,
}

/// The shell `which` names, borrowing only the field it lives in.
macro_rules! shell_mut {
    ($app:expr, $which:expr) => {
        match $which {
            Which::Main => $app.dock.as_mut(),
            Which::Float(def) => $app.floats.get_mut(&def),
        }
    };
}

impl WebApp {
    /// Whether `id` is a shell's canvas window: the dock's or a floating
    /// panel's.
    pub(super) fn is_dock_window(&self, id: WindowId) -> bool {
        self.shell_of(id).is_some()
    }

    /// The pane shell `which` has the keyboard going to.
    pub(super) fn shell_focus(&self, which: Which) -> Option<i32> {
        match which {
            Which::Main => self.dock.as_ref(),
            Which::Float(def) => self.floats.get(&def),
        }
        .and_then(|shell| shell.layout.focus())
    }

    /// The shell whose canvas window is `id`.
    pub(super) fn shell_of(&self, id: WindowId) -> Option<Which> {
        if self.dock.as_ref().is_some_and(|s| s.window.id() == id) {
            return Some(Which::Main);
        }
        self.floats
            .iter()
            .find(|(_, s)| s.window.id() == id)
            .map(|(&def, _)| Which::Float(def))
    }

    /// Whether canvas slot `def` is a pane of the dock.
    pub(super) fn is_pane(&self, def: i32) -> bool {
        self.dock.as_ref().is_some_and(|s| s.layout.holds(def))
    }

    /// Whether canvas slot `def` is a pane of a shell -- the dock or a
    /// floating panel -- whose canvas shows the shell's pointer.
    pub(super) fn in_shell(&self, def: i32) -> bool {
        self.is_pane(def) || self.floats.values().any(|s| s.layout.holds(def))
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
        if self.dock.is_some() {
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
        self.dock = Some(shell);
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
    ) -> Option<WebShell> {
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
        Some(WebShell {
            window,
            render: None,
            layout,
            scale,
            buttons,
            mods,
            _listener: listener,
            _paster: paster,
            pending_size: None,
            hidden: HashSet::new(),
            cursor: Pointer::Default,
        })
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
                .window
                .request_inner_size(PhysicalSize::new(pw, ph + bar));
        }
        self.floats.insert(def, shell);
        self.attach_pane(Which::Float(def), def);
    }

    /// **Canvas slot `def` as a pane** of shell `which`: the shell's
    /// canvas window, its buttons and modifiers, a texture of its own once
    /// the device is up. The panes already there make room for it.
    pub(super) fn attach_pane(&mut self, which: Which, def_id: i32) {
        let page = match which {
            Which::Main => self.host.window_dock_page(def_id),
            Which::Float(_) => None,
        };
        let edge = match which {
            Which::Main => self.host.window_dock_edge(def_id),
            Which::Float(_) => None,
        };
        let Some(shell) = shell_mut!(self, which) else {
            return;
        };
        if let Some(old) = self.canvases.remove(&def_id) {
            // a canvas of its own it had goes; the page's element is the page's
            self.by_winit.remove(&old.window.id());
            if old.appended
                && let Some(element) = old.window.canvas()
            {
                element.remove();
            }
        }
        match edge {
            // the application's bar or footer, along an edge
            Some((edge, h)) => {
                shell.layout.add_edge(def_id, edge, px(h, shell.scale));
            }
            None => {
                shell.layout.add_on(def_id, page.as_deref());
            }
        }
        shell.layout.describe(def_id, self.host.pane_look(def_id));
        self.host.set_ui_scale(def_id, shell.scale);
        let mut slot = CanvasSlot::new(shell.window.clone());
        slot.buttons = shell.buttons.clone();
        slot.hand.mods = shell.mods.clone();
        slot.composer = compose::Composer::attach(self.id, def_id);
        self.canvases.insert(def_id, slot);
        log(&format!("def {def_id}: a pane of the dock"));
        let window = shell.window.clone();
        self.pane_render(def_id);
        self.settle_dock();
        window.request_redraw();
    }

    /// Whether a tab's tip is waiting for its time in a shell of this page.
    pub(super) fn dock_waiting(&self) -> bool {
        self.dock
            .iter()
            .chain(self.floats.values())
            .any(|shell| shell.layout.waiting())
    }

    /// **The dock's clock**, on the page's tick: a tab rested on long
    /// enough shows its tip.
    pub(super) fn advance_dock_timers(&mut self) {
        let now = js_sys::Date::now();
        for shell in self.dock.iter_mut().chain(self.floats.values_mut()) {
            if shell.layout.waiting() && shell.layout.elapsed(now) {
                shell.window.request_redraw();
            }
        }
    }

    /// **What the dock shows of pane `def` changed** (its title, whether it
    /// may be closed, its changes not kept, its tab's tip -- or anything a
    /// redefinition moved): its panel says it.
    pub(super) fn retitle_pane(&mut self, def: i32) {
        let look = self.host.pane_look(def);
        if let Some(shell) = self.floats.get_mut(&def) {
            shell.layout.describe(def, look);
        } else if let Some(shell) = self.dock.as_mut()
            && shell.layout.holds(def)
        {
            shell.layout.describe(def, look);
        }
        self.settle_dock();
    }

    /// Gives pane `def` its texture on the dock's device, once there is
    /// one, and builds its resources against it.
    fn pane_render(&mut self, def: i32) {
        let WebApp {
            dock,
            floats,
            canvases,
            ..
        } = self;
        let Some(shell) = floats
            .get(&def)
            .or_else(|| dock.as_ref().filter(|s| s.layout.holds(def)))
        else {
            return;
        };
        let (Some((gpu, _)), Some(rect)) = (shell.render.as_ref(), shell.layout.rect(def)) else {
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

    /// **Canvas slot `def` is no longer a pane**: the others share its
    /// room; a floating panel's canvas leaves the page with it.
    pub(super) fn detach_pane(&mut self, def: i32) {
        if let Some(float) = self.floats.remove(&def) {
            if let Some(element) = float.window.canvas() {
                element.remove();
            }
            return;
        }
        let Some(shell) = self.dock.as_mut() else {
            return;
        };
        if shell.layout.remove(def) {
            shell.hidden.remove(&def);
            self.host.set_popup_area(def, None);
            self.host.set_header_band(def, None);
            shell.window.request_redraw();
            self.settle_dock();
        }
    }

    /// The dock's device is up: the surface takes the canvas' size, and
    /// every pane waiting for it gets its texture.
    pub(super) fn dock_gpu_ready(&mut self, which: Which, mut gpu: Gpu) {
        let Some(shell) = shell_mut!(self, which) else {
            return;
        };
        let size = shell.window.inner_size();
        let (w, h) = if size.width > 0 && size.height > 0 {
            (size.width, size.height)
        } else {
            shell.pending_size.unwrap_or((size.width, size.height))
        };
        gpu.resize(w, h);
        shell.layout.set_size((w.max(1), h.max(1)));
        log(&format!(
            "dock: GPU device ready on {}; surface {}x{}",
            gpu.adapter, gpu.config.width, gpu.config.height
        ));
        let composer = Composer::new(&gpu.device, gpu.config.format);
        shell.render = Some((gpu, composer));
        let panes = shell.layout.panes();
        self.settle_dock();
        for def in panes {
            self.pane_render(def);
        }
    }

    /// **The page sized the dock's canvas**, in device pixels at the
    /// density `scale`: the surface follows, and every pane its place.
    pub(super) fn resize_dock(&mut self, width: u32, height: u32, scale: f32) {
        let Some(shell) = self.dock.as_mut() else {
            return;
        };
        let _ = shell
            .window
            .request_inner_size(PhysicalSize::new(width, height));
        match shell.render.as_mut() {
            Some((gpu, _)) => gpu.resize(width, height),
            None => shell.pending_size = Some((width, height)),
        }
        shell.layout.set_size((width.max(1), height.max(1)));
        if shell.scale != scale {
            shell.scale = scale;
            shell.layout.set_metrics(self.host.metrics.resolved(scale));
            for def in shell.layout.panes() {
                if let Some((edge, h)) = self.host.window_dock_edge(def) {
                    shell.layout.add_edge(def, edge, px(h, scale));
                }
                self.host.set_ui_scale(def, scale);
            }
        }
        self.settle_dock();
        if let Some(shell) = &self.dock {
            shell.window.request_redraw();
        }
    }

    /// **Every shell brought up to what changed in it**: every pane at the
    /// size of its place (a pane whose rectangle changed is resized and
    /// draws again whole), a pane behind another's tab not seen and one
    /// shown again seen, and a shell drawn if anything of it moved.
    ///
    /// Answers what a hand asked of the windows themselves -- the panes
    /// taken out of the dock, those closed, those put back -- for the caller
    /// to carry out ([`WebApp::hand_over`]).
    fn settle_dock(&mut self) -> Handed {
        let WebApp {
            dock,
            floats,
            canvases,
            host,
            cursors,
            ..
        } = self;
        let mut handed = Handed::default();
        // what the bars show, carried out once the shells are let go
        let mut told = Vec::new();
        let mut moved = false;
        for shell in dock.iter_mut().chain(floats.values_mut()) {
            let dirty = shell.layout.take_dirty();
            if dirty.layout {
                moved = true;
                for def in shell.layout.panes() {
                    // its popups go anywhere over the shell
                    host.set_popup_area(def, shell.layout.popup_area(def));
                    let shown = shell.layout.shown(def);
                    let rect = shell.layout.rect(def);
                    let Some(slot) = canvases.get_mut(&def) else {
                        continue;
                    };
                    if let (Some(render), Some(rect)) = (slot.render.as_mut(), rect)
                        && (render.gpu.config.width, render.gpu.config.height) != (rect.w, rect.h)
                    {
                        render.gpu.resize(rect.w, rect.h);
                        slot.request_redraw();
                    }
                    // a hidden tab is a canvas out of view: no tick, no frame
                    if shown == shell.hidden.contains(&def) {
                        slot.visible = shown;
                        if shown {
                            shell.hidden.remove(&def);
                            slot.request_redraw();
                        } else {
                            shell.hidden.insert(def);
                        }
                    }
                }
            }
            if dirty.layout || dirty.chrome {
                // a pane filling its panel's header is told where the bar
                // leaves it room, which its tabs and its title move
                for def in shell.layout.panes() {
                    if host.set_header_band(def, shell.layout.band(def))
                        && let Some(slot) = canvases.get_mut(&def)
                    {
                        slot.request_redraw();
                    }
                }
                shell.window.request_redraw();
            }
            // the bar shows the menu of the application on the page shown
            told.extend(host.show_menus(&shell.layout));
            // the chrome under the pointer, or the pane, says what a press does
            let cursor = shell.layout.pointer_shape(|def| {
                canvases
                    .get(&def)
                    .map_or(Pointer::Default, |slot| slot.hand.gestures.pointer())
            });
            if cursor != shell.cursor {
                shell.cursor = cursor;
                shell
                    .window
                    .set_cursor(cursors.cursor(cursor, super::input::PAGE_POINTER_PX));
            }
            handed.take(dirty);
        }
        self.apply_gesture_effects(told);
        if moved {
            self.on_tree_changed();
        }
        handed
    }

    /// **What a hand asked of the windows of a shell**: each pane taken out
    /// gets a floating panel of its own, each one put back is a pane again,
    /// and each one closed closes as a window's own close mark would close
    /// it (its owner asked first where it asks).
    fn hand_over(&mut self, event_loop: &ActiveEventLoop, handed: Handed) {
        for def in handed.dismiss {
            if self.host.close_popup(def)
                && let Some(slot) = self.canvases.get(&def)
            {
                slot.request_redraw();
            }
        }
        for (defs, into) in [(handed.out, false), (handed.back, true)] {
            for def in defs {
                if let Err(e) = self.move_window(event_loop, def, into) {
                    log(&format!("dock: {e}"));
                }
            }
        }
        for def in handed.close {
            self.close_by_hand(def);
        }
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
            .dock
            .as_ref()
            .map(|s| s.layout.panes().to_vec())
            .unwrap_or_default();
        panes.extend(self.undocked.iter().copied());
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
        self.undocked.remove(&def);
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
        if self.dock.is_none() {
            return Err("the dock is not open: the page has not handed it a canvas".into());
        }
        if self.is_pane(def) == into {
            return Err(if into {
                format!("window {def} is a pane already")
            } else {
                format!("window {def} is not a pane")
            });
        }
        let old = self
            .canvases
            .get_mut(&def)
            .ok_or_else(|| format!("no window {def}"))?;
        let gestures = std::mem::take(&mut old.hand.gestures);
        let histories = std::mem::take(&mut old.histories);
        self.drop_own(def);
        if into {
            self.undocked.remove(&def);
        } else {
            self.undocked.insert(def);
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
        self.detach_pane(def);
    }

    /// **What the page said of the dock's canvas**, handed to the pane
    /// it is about: the motion, the buttons and a touch to the pane under it
    /// (or the one a press holds), the keys to the pane last pressed in, what
    /// is the whole canvas' to the dock or to every pane.
    pub(super) fn dock_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        which: Which,
        event: WindowEvent,
    ) {
        let Some(shell) = shell_mut!(self, which) else {
            return;
        };
        let panes = shell.layout.panes();
        match event {
            WindowEvent::RedrawRequested => self.compose_dock(which),
            WindowEvent::Resized(size) => {
                if let Some((gpu, _)) = shell.render.as_mut() {
                    gpu.resize(size.width, size.height);
                }
                shell
                    .layout
                    .set_size((size.width.max(1), size.height.max(1)));
                shell.window.request_redraw();
                self.settle_dock();
            }
            WindowEvent::ModifiersChanged(_) => {
                for def in panes {
                    self.on_def_event(def, event.clone());
                }
            }
            WindowEvent::CursorMoved {
                device_id,
                position,
            } => {
                let motion = shell.layout.moved(position.x, position.y);
                if let Some(left) = motion.left {
                    self.on_def_event(left, WindowEvent::CursorLeft { device_id });
                }
                if let Some((def, (x, y))) = motion.to {
                    let position = winit::dpi::PhysicalPosition::new(x, y);
                    self.on_def_event(
                        def,
                        WindowEvent::CursorMoved {
                            device_id,
                            position,
                        },
                    );
                }
                self.settle_dock();
                // a tab rested on waits for its tip on the page's tick
                if self.dock_waiting() {
                    self.ensure_tick(true);
                }
            }
            WindowEvent::CursorLeft { device_id } => {
                if let Some(def) = shell.layout.left() {
                    self.on_def_event(def, WindowEvent::CursorLeft { device_id });
                }
                self.settle_dock();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pane = match (state, button) {
                    (ElementState::Pressed, MouseButton::Left) => shell.layout.pressed(),
                    (ElementState::Released, MouseButton::Left) => shell.layout.released(),
                    // a panel's bar or a page's tab opens its menu
                    (ElementState::Pressed, MouseButton::Right)
                        if shell.layout.context_pressed() =>
                    {
                        None
                    }
                    // the middle button on a tab closes its window
                    (ElementState::Pressed, MouseButton::Middle)
                        if shell.layout.middle_pressed() =>
                    {
                        None
                    }
                    _ => shell.layout.pointer(),
                };
                if let Some(def) = pane {
                    self.on_def_event(def, event);
                }
                let handed = self.settle_dock();
                self.hand_over(event_loop, handed);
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
            WindowEvent::MouseWheel { .. } => {
                if let Some(def) = shell.layout.pointer() {
                    self.on_def_event(def, event);
                }
            }
            // Escape takes down the dock's open menu before any pane hears it
            WindowEvent::KeyboardInput {
                event:
                    winit::event::KeyEvent {
                        logical_key: winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } if shell.layout.menu().is_some() => {
                shell.layout.escape();
                self.settle_dock();
            }
            WindowEvent::KeyboardInput { .. } => {
                if let Some(def) = shell.layout.focus() {
                    self.on_def_event(def, event);
                }
            }
            _ => {}
        }
    }

    /// **The dock's frame**: each shown pane that asked for a frame draws
    /// it into its texture, then every shown pane is copied into its place
    /// in the surface with the dock's chrome over them.
    fn compose_dock(&mut self, which: Which) {
        let Some(shown) = shell_mut!(self, which)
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
            dock,
            floats,
            canvases,
            host,
            ..
        } = self;
        let shell = match which {
            Which::Main => dock.as_mut(),
            Which::Float(def) => floats.get_mut(&def),
        };
        let Some(shell) = shell else {
            return;
        };
        let now = js_sys::Date::now();
        let chrome = picture(
            &mut shell.layout,
            canvases,
            host,
            host.motion().then_some(now),
        );
        // the dock's menu or a tab's tip coming in asks for the next frame
        if shell.layout.entering(now) {
            shell.window.request_redraw();
        }
        let Some((gpu, composer)) = shell.render.as_mut() else {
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
                shell.window.request_redraw();
                return;
            }
        };
        let target = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let views = pane_views(&shell.layout, canvases);
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("dock frame"),
            });
        let dialogs = dialog_views(&shell.layout, canvases);
        composer.compose(gpu, &mut encoder, &target, clear, &views, &chrome, &dialogs);
        gpu.queue.submit(std::iter::once(encoder.finish()));
        frame.present();
    }

    /// **A call to the dock** (`/gui_dock`), carried out and answered: a
    /// move of the layout, a hand on the surface, the picture (answered
    /// once it is written).
    pub(super) fn dock_call(
        &mut self,
        event_loop: &ActiveEventLoop,
        from: ClientId,
        seq: i32,
        call: Call,
    ) {
        let refused = |e: String| ("command".to_string(), e);
        let answer = match (self.dock.is_some(), call) {
            (_, Call::Undock(def)) => self
                .move_window(event_loop, def, false)
                .map(|()| self.dock_state())
                .map_err(refused),
            (_, Call::Dock(def)) => self
                .move_window(event_loop, def, true)
                .map(|()| self.dock_state())
                .map_err(refused),
            (
                _,
                Call::Pointer {
                    panel: Some(def), ..
                }
                | Call::Capture {
                    panel: Some(def), ..
                },
            ) if !self.floats.contains_key(&def) => {
                Err(refused(format!("window {def} is not a floating panel")))
            }
            (
                _,
                Call::Pointer {
                    kind,
                    x,
                    y,
                    panel: Some(def),
                },
            ) => {
                let handed = self.dock_pointer(Which::Float(def), kind, x, y);
                self.hand_over(event_loop, handed);
                Ok(self.dock_state())
            }
            (
                _,
                Call::Capture {
                    path,
                    panel: Some(def),
                },
            ) => match self.dock_capture(Which::Float(def), seq, path, from) {
                Ok(()) => return,
                Err(e) => Err(("runtime".to_string(), e)),
            },
            (false, _) => Err((
                "runtime".to_string(),
                "the dock is not open: the page has not handed it a canvas".to_string(),
            )),
            (true, Call::Pointer { kind, x, y, .. }) => {
                let handed = self.dock_pointer(Which::Main, kind, x, y);
                self.hand_over(event_loop, handed);
                Ok(self.dock_state())
            }
            (true, Call::Capture { path, .. }) => {
                match self.dock_capture(Which::Main, seq, path, from) {
                    Ok(()) => return,
                    Err(e) => Err(("runtime".to_string(), e)),
                }
            }
            (true, call) => {
                let answer = match self.dock.as_mut() {
                    Some(shell) => shell.layout.apply(&call),
                    None => Ok(Value::Null),
                };
                self.settle_dock();
                answer.map(|_| self.dock_state())
            }
        };
        self.queue_to(from, call::reply(seq, answer));
    }

    /// The dock as it stands, with the windows taken out of it.
    fn dock_state(&self) -> Value {
        let state = self
            .dock
            .as_ref()
            .map_or_else(call::closed_state, |s| s.layout.state());
        let out: Vec<i32> = self.undocked.iter().copied().collect();
        call::with_out(state, &out)
    }

    /// **A scripted hand on the dock's surface**, at `(x, y)` of it: the
    /// chrome takes what lands on it, and a pane what lands in it, at its own
    /// pixels, through the canvas' scripted pointer.
    ///
    /// Answers what the hand asked of the windows ([`WebApp::hand_over`]).
    fn dock_pointer(&mut self, which: Which, kind: PointerKind, x: f64, y: f64) -> Handed {
        let Some(shell) = shell_mut!(self, which) else {
            return Default::default();
        };
        let layout = &mut shell.layout;
        let motion = layout.moved(x, y);
        let to = match kind {
            PointerKind::Move => motion.to.map(|(def, _)| def),
            PointerKind::Press => layout.pressed(),
            PointerKind::Release => layout.released(),
        };
        let local = to.and_then(|def| layout.local(def, x, y).map(|p| (def, p)));
        if let Some((def, (lx, ly))) = local {
            self.pointer(def, kind, lx, ly, PointerMods::default());
        }
        self.settle_dock()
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
        let shown: Vec<i32> = shell_mut!(self, which)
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
            dock,
            floats,
            canvases,
            host,
            ..
        } = self;
        let shell = match which {
            Which::Main => dock.as_mut(),
            Which::Float(def) => floats.get_mut(&def),
        };
        let shell = shell.ok_or("the dock closed")?;
        let chrome = picture(&mut shell.layout, canvases, host, None);
        let (gpu, composer) = shell
            .render
            .as_mut()
            .ok_or("the dock's device is not up yet")?;
        let views = pane_views(&shell.layout, canvases);
        let dialogs = dialog_views(&shell.layout, canvases);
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

/// Every shown pane's texture with its place.
fn pane_views<'a>(
    layout: &Dock,
    canvases: &'a HashMap<i32, CanvasSlot>,
) -> Vec<(crate::host::dock::PaneRect, &'a wgpu::TextureView)> {
    layout
        .placed()
        .filter_map(|(def, rect)| {
            canvases
                .get(&def)
                .and_then(|slot| slot.render.as_ref())
                .and_then(|render| render.gpu.pane_view())
                .map(|view| (rect, view))
        })
        .collect()
}

/// The dialog layer of every shown pane whose dialog holds heavy views, by
/// pane ([`crate::host::frame::Batches::dialog_copy`]).
fn dialog_views<'a>(
    layout: &Dock,
    canvases: &'a HashMap<i32, CanvasSlot>,
) -> Vec<(i32, &'a wgpu::TextureView)> {
    layout
        .placed()
        .filter_map(|(def, _)| {
            let render = canvases.get(&def)?.render.as_ref()?;
            Some((def, render.batches.dialog_copy()?.view))
        })
        .collect()
}

/// **What a shell draws over its panes**: its chrome, then the popups of
/// each shown pane, which float over the whole shell.
fn picture(
    layout: &mut Dock,
    canvases: &HashMap<i32, CanvasSlot>,
    host: &Host,
    clock: Option<f64>,
) -> crate::host::dock::Overlay {
    let shown: Vec<i32> = layout.placed().map(|(def, _)| def).collect();
    let floats: Vec<crate::host::dock::PaneFloat<'_>> = shown
        .into_iter()
        .filter_map(|def| {
            let render = canvases.get(&def)?.render.as_ref()?;
            Some(crate::host::dock::PaneFloat {
                pane: def,
                layers: &render.batches.float,
                keys: host.popup(def).is_some(),
                dialog: host.dialog(def).is_some(),
                views: render.batches.dialog_copy().map(|c| (c.card, c.rects)),
            })
        })
        .collect();
    layout.picture(&host.theme, &floats, clock)
}

/// A window's declared height, in logical pixels, at the shell's scale.
fn px(logical: u32, scale: f32) -> u32 {
    (logical as f32 * scale).round().max(1.0) as u32
}
