//! **The dock, natively**: one window of the platform whose surface
//! shows every window the host opens as a pane of it
//! ([`crate::host::dock`]), when the host was asked for one
//! (`Host::dock`).
//!
//! The routing of an event to a pane or to the dock's chrome, what a pane
//! is told when the layout moves and the dock's door on the wire
//! (`/gui_dock`) are the one front's ([`crate::host::front::dock`]); what
//! this adds is what a desktop's shell is. A pane is a window in every way
//! but its surface: it has its `WindowState`, its gesture machine and its
//! replies, and [`App::def_event`] is what it hears. The shell is a window
//! of the platform (or an offscreen surface, headless) whose frame copies
//! every shown pane into the surface with the chrome over it; it closes
//! with its last pane, and its close quits the application.
//!
//! A window taken out of the dock is a **floating panel**: a window of the
//! platform of its own, drawn as the dock draws a panel -- its pane under
//! its bar ([`Dock::floating`]) -- so it is a shell like the dock's, with
//! one pane and no pages ([`Which::Float`]).

use std::sync::Arc;

use serde_json::{Value, json};
use tracing::{info, warn};
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId};

use crate::gpu::Gpu;
use crate::host::dock::{Composer, Dock, Which, divider_color};
use crate::host::front::Front;
use crate::host::front::dock::{Docked, Shells, dialog_views, pane_views, picture};
use crate::host::pointer::Pointer;
use crate::host::{ClientId, png};

use super::Loop;
use super::app::App;

/// The size a dock's window opens at, in logical pixels.
const OPENS_AT: (u32, u32) = (1280, 800);

/// **A shell's window, natively**: the platform's window and the device
/// drawing into it, and the copy of every pane into its surface.
pub(in crate::host::gui) struct Own {
    gpu: Gpu,
    composer: Composer,
}

/// The dock's shell, or a floating panel's.
pub(in crate::host::gui) type Shell = crate::host::front::dock::Shell<Own>;

impl Docked for App {
    type Own = Own;

    const NO_DOCK: &'static str = "the dock is not open: it opens with its first pane";

    const EMPTY_DOCK_CLOSES: bool = true;

    fn shells(&self) -> &Shells<Own> {
        &self.shells
    }

    fn shells_mut(&mut self) -> &mut Shells<Own> {
        &mut self.shells
    }

    fn shells_and_host(&mut self) -> (&mut Shells<Own>, &mut crate::host::Host) {
        (&mut self.shells, &mut self.host)
    }

    fn pane_fit(&mut self, def: i32, w: u32, h: u32) {
        if let Some(ws) = self.windows.get_mut(&def)
            && (ws.render.gpu.config.width, ws.render.gpu.config.height) != (w, h)
        {
            ws.render.gpu.resize(w, h);
            ws.repaint();
        }
    }

    fn pane_seen(&mut self, def: i32, seen: bool) {
        if let Some(ws) = self.windows.get_mut(&def) {
            ws.occluded = !seen;
            if seen {
                ws.repaint();
            }
        }
    }

    fn shell_redraw(&self, which: Which) {
        if let Some(shell) = self.shells.get(which) {
            shell.own.gpu.request_redraw();
        }
    }

    fn shell_pointer(&mut self, which: Which, pointer: Pointer) {
        if let Some(shell) = self.shells.get(which)
            && let Some(window) = shell.own.gpu.window()
        {
            let px = crate::host::pointer::pointer_px(shell.scale);
            window.set_cursor(self.cursors.cursor(pointer, px));
        }
    }

    fn pane_event(&mut self, lp: Loop<'_>, def: i32, event: WindowEvent) {
        self.def_event(lp, def, event);
    }

    fn move_window(&mut self, lp: Loop<'_>, def: i32, into: bool) -> Result<(), String> {
        App::move_window(self, lp, def, into)
    }

    fn close_by_hand(&mut self, lp: Loop<'_>, def: i32) {
        self.user_close(def, lp);
    }

    fn shell_capture(
        &mut self,
        which: Which,
        _seq: i32,
        path: String,
        _from: ClientId,
    ) -> Result<Option<Value>, String> {
        self.dock_capture(which, &path)?;
        Ok(Some(json!({ "path": path })))
    }

    fn float_titled(&self, def: i32, title: &str) {
        if let Some(window) = self
            .shells
            .floats
            .get(&def)
            .and_then(|s| s.own.gpu.window())
        {
            window.set_title(title);
        }
    }

    fn dock_position(&self) -> Option<(i32, i32)> {
        let window = self.shells.main.as_ref()?.own.gpu.window()?;
        let at = window.outer_position().ok()?;
        Some((at.x, at.y))
    }
}

impl App {
    /// The shell whose window is `id`: the dock's, or a floating panel's.
    pub(super) fn shell_of(&self, id: WindowId) -> Option<Which> {
        self.shells
            .find(|s| s.own.gpu.window().is_some_and(|w| w.id() == id))
    }

    /// **The GPU of window `id` as a pane of the dock**, the dock's
    /// window opened first if it is not open yet. The panes already there
    /// make room for it.
    pub(super) fn open_pane(&mut self, lp: Loop, id: i32) -> Option<Gpu> {
        if self.shells.main.is_none() {
            let (title, size) = self
                .host
                .dock_opens
                .clone()
                .unwrap_or_else(|| ("clausters".into(), OPENS_AT));
            self.shells.main = Some(self.open_shell(lp, &title, size, false)?);
        }
        self.place_pane(Which::Main, id);
        let shell = self.shells.main.as_ref()?;
        let rect = shell.layout.rect(id)?;
        let gpu = Gpu::pane(&shell.own.gpu, rect.w, rect.h);
        shell.own.gpu.request_redraw();
        self.settle_dock();
        Some(gpu)
    }

    /// **The GPU of window `id` as a floating panel**: a window of the
    /// platform of its own, of the size the window declares with its
    /// panel's bar above it, which draws the pane under the bar.
    pub(super) fn open_float(&mut self, lp: Loop, id: i32, (w, h): (u32, u32)) -> Option<Gpu> {
        let title = self.host.window_title(id).unwrap_or_default();
        let bar = Dock::floating((1, 1), self.host.metrics.resolved(1.0)).bar_height();
        let shell = self.open_shell(lp, &title, (w, h + bar), true)?;
        self.host.set_ui_scale(id, shell.scale);
        // the window's own size at its scale, under the bar at that scale
        if let (Some(window), Some((pw, ph))) =
            (shell.own.gpu.window(), self.host.window_size_px(id))
        {
            let bar = shell.layout.bar_height();
            let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(pw, ph + bar));
        }
        self.shells.floats.insert(id, shell);
        self.place_pane(Which::Float(id), id);
        let shell = self.shells.floats.get(&id)?;
        let rect = shell.layout.rect(id)?;
        let gpu = Gpu::pane(&shell.own.gpu, rect.w, rect.h);
        shell.own.gpu.request_redraw();
        self.settle_dock();
        Some(gpu)
    }

    /// **The dock's clock**: a tab rested on long enough shows its tip.
    /// Answers whether one is still waiting, which keeps the loop coming
    /// back.
    pub(super) fn advance_dock_timers(&mut self) -> bool {
        let now = self.started.elapsed().as_secs_f64() * 1000.0;
        let mut waiting = false;
        for shell in self.shells.iter_mut() {
            // the dock's menu or a tab's tip coming in, a frame at a time
            if shell.layout.entering(now) {
                shell.own.gpu.request_redraw();
                waiting = true;
            }
            if shell.layout.waiting() {
                // a tip that came due is drawn
                if shell.layout.elapsed(now) {
                    shell.own.gpu.request_redraw();
                }
                waiting |= shell.layout.waiting();
            }
        }
        waiting
    }

    /// A shell's window and its GPU, `size` logical pixels: on the screen,
    /// or offscreen for a headless host. The dock's, or a floating panel's
    /// (`floating`).
    fn open_shell(
        &mut self,
        lp: Loop,
        title: &str,
        size: (u32, u32),
        floating: bool,
    ) -> Option<Shell> {
        let (gpu, scale) = match lp {
            Loop::Shown(event_loop) => {
                let mut attrs = Window::default_attributes()
                    .with_title(title)
                    .with_inner_size(LogicalSize::new(f64::from(size.0), f64::from(size.1)));
                // the place the dock was left at, where the desktop lets a
                // window be placed
                if let (false, Some((x, y))) = (floating, self.host.dock_at) {
                    attrs = attrs.with_position(winit::dpi::PhysicalPosition::new(x, y));
                }
                let window = match event_loop.create_window(attrs) {
                    Ok(w) => Arc::new(w),
                    Err(e) => {
                        warn!("dock: cannot create its window: {e}");
                        return None;
                    }
                };
                let scale = window.scale_factor() as f32;
                match pollster::block_on(Gpu::new(window, self.host.msaa)) {
                    Ok(gpu) => (gpu, scale),
                    Err(e) => {
                        warn!("dock: cannot start the GPU: {e}");
                        return None;
                    }
                }
            }
            Loop::Headless(_) => {
                let scale = self.host.headless_scale.max(0.5);
                let (w, h) = (
                    (size.0 as f32 * scale).round() as u32,
                    (size.1 as f32 * scale).round() as u32,
                );
                match pollster::block_on(Gpu::offscreen(w, h, self.host.msaa)) {
                    Ok(gpu) => (gpu, scale),
                    Err(e) => {
                        warn!("dock: cannot start the GPU: {e}");
                        return None;
                    }
                }
            }
        };
        let size = (gpu.config.width.max(1), gpu.config.height.max(1));
        let metrics = self.host.metrics.resolved(scale);
        info!(
            "dock: opened {} at {}x{} on {}",
            if floating {
                "a floating panel"
            } else {
                "the dock"
            },
            size.0,
            size.1,
            gpu.adapter
        );
        let layout = if floating {
            Dock::floating(size, metrics)
        } else {
            Dock::new(size, metrics)
        };
        let composer = Composer::new(&gpu.device, gpu.config.format);
        Some(Shell::new(layout, scale, Own { gpu, composer }))
    }

    /// **The dock's window closes as the host decided** ([`DockClose`](crate::host::DockClose)):
    /// each pane and floating panel as its own close, or every window at
    /// once, nothing asked, the application quitting.
    pub(super) fn dock_closed(&mut self, close: crate::host::DockClose, lp: Loop) {
        use crate::host::DockClose;
        match close {
            DockClose::Asked => {}
            DockClose::Panes => {
                let panes = self
                    .shells
                    .main
                    .as_ref()
                    .map(|s| s.layout.panes().to_vec())
                    .unwrap_or_default();
                let floats: Vec<i32> = self.shells.floats.keys().copied().collect();
                for id in panes.into_iter().chain(floats) {
                    self.user_close(id, lp);
                }
            }
            DockClose::All => {
                let mut all: Vec<i32> = self.windows.keys().copied().collect();
                all.sort_unstable();
                for id in all {
                    self.close_all_by_user(id);
                }
                if self.standalone {
                    lp.exit();
                }
            }
        }
    }

    /// **What the platform said of the dock's window**: what a pane hears
    /// handed to it ([`Docked::dock_input`]), and what is the whole
    /// window's -- its frame, its close, its size, its scale, being seen --
    /// to the dock or to every pane.
    pub(super) fn dock_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        which: Which,
        event: WindowEvent,
    ) {
        let lp = Loop::Shown(event_loop);
        if self.dock_input(lp, which, &event) {
            return;
        }
        let Some(shell) = self.shells.get_mut(which) else {
            return;
        };
        let panes = shell.layout.panes();
        match event {
            WindowEvent::RedrawRequested => self.compose_dock(which),
            // **the dock's window is the application's**: its close is one
            // request, answered by whoever quits the application; a floating
            // panel's closes the windows in it
            WindowEvent::CloseRequested => match which {
                Which::Main => {
                    let mut effects = Vec::new();
                    let close = self.host.dock_close(&mut effects);
                    self.apply(lp, own_origin(), effects);
                    self.dock_closed(close, lp);
                }
                Which::Float(_) => {
                    for id in panes {
                        self.user_close(id, lp);
                    }
                }
            },
            WindowEvent::Resized(size) => {
                shell.own.gpu.resize(size.width, size.height);
                shell
                    .layout
                    .set_size((size.width.max(1), size.height.max(1)));
                shell.own.gpu.request_redraw();
                // a floating panel is its window's size under its bar
                if let Which::Float(def) = which {
                    let bar = shell.layout.bar_height();
                    let pane = (size.width, size.height.saturating_sub(bar));
                    self.host.window_resized(def, pane);
                }
                self.settle_dock();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.rescale_shell(which, scale_factor as f32);
                for id in panes {
                    if let Some(ws) = self.windows.get(&id) {
                        ws.repaint();
                    }
                }
                self.settle_dock();
            }
            WindowEvent::Occluded(_) | WindowEvent::Focused(_) => {
                for id in panes {
                    self.def_event(lp, id, event.clone());
                }
            }
            _ => {}
        }
    }

    /// **A shell's frame**: each shown pane that asked for a frame draws
    /// it into its texture, then every shown pane is copied into its place
    /// in the surface with the shell's chrome over them.
    fn compose_dock(&mut self, which: Which) {
        let Some(shown) = self
            .shells
            .get(which)
            .map(|s| s.layout.placed().map(|(id, _)| id).collect::<Vec<_>>())
        else {
            return;
        };
        for id in shown {
            if self
                .windows
                .get(&id)
                .is_some_and(|ws| ws.asked.get().is_some())
            {
                self.render(id);
            }
        }
        let clear = divider_color(&self.host.theme);
        let App {
            shells,
            windows,
            host,
            started,
            ..
        } = self;
        let Some(shell) = shells.get_mut(which) else {
            return;
        };
        let Own { gpu, composer } = &mut shell.own;
        let Some(surface) = gpu.surface() else {
            return;
        };
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => {
                // no drawable this turn: configured again and asked again,
                // as a window of its own does
                surface.configure(&gpu.device, &gpu.config);
                gpu.request_redraw();
                return;
            }
        };
        let target = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let clock = host
            .motion()
            .then(|| started.elapsed().as_secs_f64() * 1000.0);
        let batches = |id: i32| windows.get(&id).map(|ws| &ws.render.batches);
        let chrome = picture(&mut shell.layout, batches, host, clock);
        let views = pane_views(&shell.layout, |id| {
            windows.get(&id).and_then(|ws| ws.render.gpu.pane_view())
        });
        let dialogs = dialog_views(&shell.layout, batches);
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("dock frame"),
            });
        composer.compose(gpu, &mut encoder, &target, clear, &views, &chrome, &dialogs);
        gpu.queue.submit(std::iter::once(encoder.finish()));
        if let Some(window) = gpu.window() {
            window.pre_present_notify();
        }
        frame.present();
    }

    /// **A shell's picture at `path`**: every shown pane drawn into its
    /// texture, then composed with the chrome into a texture of the
    /// surface's size, read back and written as a PNG.
    fn dock_capture(&mut self, which: Which, path: &str) -> Result<(), String> {
        let shown: Vec<i32> = self
            .shells
            .get(which)
            .map(|s| s.layout.placed().map(|(id, _)| id).collect())
            .unwrap_or_default();
        // a capture is drawn at rest, the panes in it too
        self.still = true;
        for &id in &shown {
            if let Some(ws) = self.windows.get(&id) {
                ws.render.batches.want_whole();
            }
            self.render(id);
        }
        self.still = false;
        let clear = divider_color(&self.host.theme);
        let App {
            shells,
            windows,
            host,
            ..
        } = self;
        let shell = shells.get_mut(which).ok_or("the dock closed")?;
        let batches = |id: i32| windows.get(&id).map(|ws| &ws.render.batches);
        let chrome = picture(&mut shell.layout, batches, host, None);
        let views = pane_views(&shell.layout, |id| {
            windows.get(&id).and_then(|ws| ws.render.gpu.pane_view())
        });
        let dialogs = dialog_views(&shell.layout, batches);
        let Own { gpu, composer } = &mut shell.own;
        let readback = composer.capture(gpu, clear, &views, &chrome, &dialogs)?;
        readback.wait(&gpu.device)?;
        let (width, height, rgba) = readback.pixels();
        std::fs::write(path, png::encode_rgba(width, height, &rgba)).map_err(|e| e.to_string())
    }
}

/// The origin of what the host's own front hands the host.
fn own_origin() -> crate::host::ClientId {
    use std::net::{Ipv4Addr, SocketAddr};
    crate::host::ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
}
