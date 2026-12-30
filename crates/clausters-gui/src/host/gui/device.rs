//! **The device of a window on the desktop**: asked for, watched, and asked
//! for again when it is lost.
//!
//! A driver restarted or updated, a card taken out, a machine woken on
//! another one, or a card with no memory left end a device, on every platform
//! and behind every backend (Vulkan, Metal, DirectX), and wgpu says so the
//! same way for all of them ([`Gpu::watch`]). A window whose device goes is
//! **dark** ([`Dark`]): it stays open on the desktop, its last picture on it,
//! while what it was drawn with is let go. It is given another device at once
//! and, while there is none (a driver being replaced), asked for again a
//! second later, for as long as it takes; then it opens in the same window
//! with everything it carried, as a window moving out of the dock does.
//!
//! **A card lost again and again is given up for a software adapter**, where
//! the machine has one: what is open is drawn slowly, and can be saved.
//! Windows always has one; a Linux desktop usually does; macOS has none, and
//! there the card is asked for again.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tracing::{info, warn};
use winit::window::Window;

use super::app::App;
use super::windows::Carried;
use super::{Loop, UserEvent};
use crate::gpu::Gpu;
use crate::host::dock::Composer;
use crate::host::front::Front;
use crate::host::front::device::SurfaceOf;
use crate::host::front::dock::Docked;

/// How long a window waits before it asks again for a device there was none
/// of.
const AGAIN: Duration = Duration::from_secs(1);

/// **A window with no device**: what it opens again with.
pub(super) struct Dark {
    /// Its window on the desktop; `None` for a pane and for one drawn
    /// offscreen.
    window: Option<Arc<dyn Window>>,
    /// The size it was drawn at, which one offscreen keeps.
    size: (u32, u32),
    carried: Carried,
    occluded: bool,
}

/// The windows waiting for a device, by def, and when it is next asked for.
#[derive(Default)]
pub(super) struct Darks {
    windows: std::collections::HashMap<i32, Dark>,
    at: Option<Instant>,
}

impl Darks {
    pub(super) fn holds(&self, def: i32) -> bool {
        self.windows.contains_key(&def)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    pub(super) fn defs(&self) -> Vec<i32> {
        self.windows.keys().copied().collect()
    }

    /// Whose window `def` is.
    pub(super) fn origin(&self, def: i32) -> Option<crate::host::ClientId> {
        self.windows.get(&def).map(|dark| dark.carried.0)
    }

    /// Window `def` is closed while it waits: its window on the desktop goes.
    pub(super) fn close(&mut self, def: i32) -> Option<winit::window::WindowId> {
        self.windows.remove(&def)?.window.map(|w| w.id())
    }
}

impl App {
    /// **A device for `of`**: over `window`, or offscreen at `size` where
    /// there is none, and watched ([`Gpu::watch`]).
    pub(super) fn device_for(
        &self,
        of: SurfaceOf,
        window: Option<Arc<dyn Window>>,
        size: (u32, u32),
    ) -> Result<Gpu, String> {
        let samples = self.host.msaa;
        let mut gpu = match window {
            None => pollster::block_on(Gpu::offscreen(size.0, size.1, samples))?,
            Some(window) if self.losses.another() => pollster::block_on(Gpu::new(window, samples))?,
            Some(window) => match pollster::block_on(Gpu::new_on(window.clone(), samples, true)) {
                Ok(gpu) => gpu,
                Err(_) => pollster::block_on(Gpu::new(window, samples))?,
            },
        };
        if let Some(proxy) = self.proxy.clone() {
            let proxy = std::sync::Mutex::new(proxy);
            gpu.watch(Arc::new(move |why| {
                if let Ok(proxy) = proxy.lock() {
                    let _ = proxy.send_event(UserEvent::GpuLost(of, why));
                }
            }));
        }
        Ok(gpu)
    }

    /// **The device drawing `of` is gone**, or has no memory left: what was
    /// built on it goes, and another is asked for. One said of a window that
    /// is waiting already is the same loss, said twice.
    pub(super) fn gpu_lost(&mut self, lp: Loop, of: SurfaceOf, why: &str) {
        match of {
            SurfaceOf::Window(def) => {
                if !self.windows.contains_key(&def) {
                    return;
                }
                self.darken(def);
            }
            SurfaceOf::Shell(which) => {
                let Some(shell) = self.shells.get_mut(which) else {
                    return;
                };
                if shell.own.render.take().is_none() {
                    return;
                }
                for def in shell.layout.panes() {
                    self.darken(def);
                }
            }
        }
        self.losses.lost(self.now_ms());
        if self.losses.another() {
            warn!("{of:?}: the GPU device was lost ({why}); asking for another");
        } else {
            warn!("{of:?}: the GPU device was lost again ({why}); asking for a software one");
        }
        self.relight(lp);
    }

    /// Lets go of what window `def` is drawn with, keeping what it carries.
    fn darken(&mut self, def: i32) {
        let Some(ws) = self.windows.remove(&def) else {
            return;
        };
        self.fetches.drop_def(def);
        self.dark.windows.insert(
            def,
            Dark {
                window: ws.render.gpu.window().cloned(),
                size: ws.render.fb(),
                carried: (ws.origin, ws.hand, ws.histories),
                occluded: ws.occluded,
            },
        );
    }

    /// **Asks for the devices the dark windows wait for**, the shells' first,
    /// whose panes are drawn on theirs. Those there is none for are asked
    /// again in a while.
    pub(super) fn relight(&mut self, lp: Loop) {
        let mut waiting = false;
        for which in self.shells.which() {
            let Some(own) = self.shells.get(which).map(|s| &s.own) else {
                continue;
            };
            if own.render.is_some() {
                continue;
            }
            let (window, size) = (own.window.clone(), own.size);
            match self.device_for(SurfaceOf::Shell(which), window, size) {
                Ok(gpu) => {
                    info!("{which:?}: drawn on {}", gpu.adapter);
                    let composer = Composer::new(&gpu.device, gpu.config.format);
                    if let Some(shell) = self.shells.get_mut(which) {
                        shell.own.render = Some((gpu, composer));
                        shell.own.request_redraw();
                    }
                }
                Err(e) => {
                    warn!("{which:?}: no GPU device yet: {e}");
                    waiting = true;
                }
            }
        }
        for def in self.dark.defs() {
            let of = SurfaceOf::Window(def);
            let gpu = match self.shell_holding(def) {
                Some(which) => match self.pane_gpu(which, def) {
                    Some(gpu) => gpu,
                    None => continue,
                },
                None => {
                    let Some(dark) = self.dark.windows.get(&def) else {
                        continue;
                    };
                    let (window, size) = (dark.window.clone(), dark.size);
                    match self.device_for(of, window, size) {
                        Ok(gpu) => gpu,
                        Err(e) => {
                            warn!("gui_def {def}: no GPU device yet: {e}");
                            waiting = true;
                            continue;
                        }
                    }
                }
            };
            let Some(dark) = self.dark.windows.remove(&def) else {
                continue;
            };
            let origin = dark.carried.0;
            self.carried.insert(def, dark.carried);
            self.open_on(lp, def, origin, Some(gpu));
            self.carried.remove(&def);
            if let Some(ws) = self.windows.get_mut(&def) {
                info!("gui_def {def}: drawn on {}", ws.render.gpu.adapter);
                ws.occluded = dark.occluded;
            }
        }
        self.dark.at = waiting.then(|| Instant::now() + AGAIN);
        self.settle_dock();
    }

    /// The devices asked for again where their time has come, answering when
    /// the next time is.
    pub(super) fn relight_due(&mut self, lp: Loop, now: Instant) -> Option<Instant> {
        if self.dark.at.is_some_and(|at| now >= at) {
            self.relight(lp);
        }
        self.dark.at
    }
}

#[cfg(test)]
mod tests {
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

    use super::*;
    use crate::host::dock::Which;
    use crate::host::{ClientId, GUI_DEF, Host};

    fn app(dock: bool) -> App {
        let mut host = Host::new();
        host.dock = dock;
        host.dock_opens = Some(("dock".into(), (400, 200)));
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").expect("a socket");
        App::new(
            host,
            Arc::new(socket),
            None,
            Arc::new(clausters_net::Inflight::new(1)),
            true,
        )
    }

    fn define(app: &mut App, lp: Loop, id: i32, json: &str) {
        let from = ClientId::own();
        let packet = OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![OscType::Int(id), OscType::String(json.into())],
        });
        let effects = app.host.handle_packet(packet, from);
        app.apply(lp, from, effects);
    }

    fn drawn(app: &mut App, id: i32) -> Vec<u8> {
        let readback = app.capture_frame(id).expect("drawn");
        readback
            .wait(&app.windows[&id].render.gpu.device)
            .expect("mapped");
        readback.pixels().2
    }

    /// The panel every window here is: a control, a plot of a file, whose
    /// samples no tree holds, and a spectrogram, whose picture is a texture.
    fn panel(file: &std::path::Path) -> String {
        let path = serde_json::to_string(file).expect("a path");
        format!(
            r#"{{"type":"window","w":200,"h":180,"children":[
                {{"id":2,"type":"slider","value":0.2}},
                {{"id":3,"type":"plot","path":{path},"navigable":true}},
                {{"id":4,"type":"spectrogram","path":{path},"fft_size":64}}]}}"#
        )
    }

    fn samples(name: &str) -> std::path::PathBuf {
        let file =
            std::env::temp_dir().join(format!("clausters-{name}-{}.f32", std::process::id()));
        let bytes: Vec<u8> = (0..4096)
            .flat_map(|i| (((i * i) % 977) as f32 / 977.0 - 0.5).to_le_bytes())
            .collect();
        std::fs::write(&file, bytes).expect("written");
        file
    }

    /// **A window whose device is lost draws the same on another**: what it
    /// read from a file and what was a texture with the rest, in a window of
    /// its own and as a pane of a dock.
    #[test]
    fn a_window_draws_the_same_on_another_device() {
        if let Err(e) = crate::host::gui::can_draw_offscreen() {
            eprintln!("nothing to draw offscreen with: {e}");
            return;
        }
        let file = samples("lost-device");
        for dock in [false, true] {
            let mut app = app(dock);
            let exit = std::cell::Cell::new(false);
            let lp = Loop::Headless(&exit);
            app.start(lp);
            define(&mut app, lp, 1, &panel(&file));
            let before = drawn(&mut app, 1);
            let of = if dock {
                SurfaceOf::Shell(Which::Main)
            } else {
                SurfaceOf::Window(1)
            };
            // gone for good: a frame still drawn with it would be refused
            app.windows[&1].render.gpu.device.destroy();
            app.gpu_lost(lp, of, "said by the test");
            assert!(app.dark.is_empty() && app.dark.at.is_none());
            let after = drawn(&mut app, 1);
            assert_eq!(before.len(), after.len());
            assert!(
                before.iter().zip(&after).all(|(a, b)| a.abs_diff(*b) <= 2),
                "dock {dock}: another picture"
            );
        }
        std::fs::remove_file(&file).expect("removed");
    }

    /// **A window waiting for a device stays open**: its close by hand waits,
    /// a new tree is kept for when it opens, and its owner's close closes it.
    #[test]
    fn a_window_waiting_for_a_device_stays_open() {
        if crate::host::gui::can_draw_offscreen().is_err() {
            return;
        }
        let mut app = app(false);
        let exit = std::cell::Cell::new(false);
        let lp = Loop::Headless(&exit);
        app.start(lp);
        let slider = |v: f32| {
            format!(r#"{{"type":"window","children":[{{"id":2,"type":"slider","value":{v}}}]}}"#)
        };
        define(&mut app, lp, 1, &slider(0.9));
        let wanted = drawn(&mut app, 1);
        define(&mut app, lp, 1, &slider(0.1));
        app.darken(1);
        app.user_close(1, lp);
        assert!(app.dark.holds(1) && !app.none_open());
        define(&mut app, lp, 1, &slider(0.9));
        assert!(app.windows.is_empty(), "nothing to draw it with yet");
        app.relight(lp);
        assert!(app.dark.is_empty());
        assert_eq!(
            drawn(&mut app, 1),
            wanted,
            "the tree it was given meanwhile"
        );
        app.darken(1);
        app.drop_window(1);
        assert!(app.none_open());
    }

    /// **An error of the device's does not end the program** once it is
    /// watched, and one that is only a frame refused loses no window.
    #[test]
    fn a_refused_frame_is_not_a_lost_device() {
        let Ok(mut gpu) = pollster::block_on(Gpu::offscreen(8, 8, 1)) else {
            return;
        };
        let told = Arc::new(std::sync::Mutex::new(Vec::new()));
        let said = told.clone();
        gpu.watch(Arc::new(move |why| said.lock().unwrap().push(why)));
        let _ = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 4,
            usage: wgpu::BufferUsages::empty(),
            mapped_at_creation: false,
        });
        gpu.device.destroy();
        assert!(told.lock().unwrap().is_empty());
    }
}
