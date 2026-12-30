//! **The device of a page's canvas**: asked for, watched, and asked for again
//! when it is lost.
//!
//! A browser takes a device back (the driver restarted, the card ran out of
//! memory) and from then on every frame drawn with it is black, while the
//! host, its windows and its documents are all still in the page's memory. So
//! a canvas whose device goes is given another and draws what it had: a shell
//! with every pane of it, a window's canvas alone. What was on the card is
//! built from the tree again, as it is when a device first comes up.
//!
//! **A device with no memory left is let go as a lost one is**: what it could
//! not make is missing from every frame after, and one that starts over holds
//! only what is on screen. Where that keeps happening, asking again is no
//! help, and the reader is told while what is open can still be saved.

//!
//! **A WebGL context is the browser's to give back**: a canvas has one for
//! its life, so nothing is asked for while it is lost, and the canvas draws
//! again once the browser says it is restored ([`ContextWatch`]). It gives
//! back only one whose loss the page said it would handle.

use super::*;

/// What a reader is told once no other device is asked for.
const GIVEN_UP: &str = "The graphics card stopped drawing this page, and starting it again did \
                        not help. What is open is still in memory: save it with the keyboard \
                        (Ctrl+S) before you reload the page.";

impl WebApp {
    /// **Asks for the device that draws `window`**, the canvas of `of`:
    /// `WebEvent::GpuReady` or `WebEvent::DockGpuReady` answers it.
    pub(super) fn ask_gpu(&self, of: SurfaceOf, window: Arc<dyn Window>) {
        let (host, samples) = (self.id, self.host.msaa);
        wasm_bindgen_futures::spawn_local(async move {
            match Gpu::new(window, samples).await {
                Ok(mut gpu) => {
                    gpu.watch(Arc::new(move |why| send(host, WebEvent::GpuLost(of, why))));
                    let gpu = Box::new(gpu);
                    send(
                        host,
                        match of {
                            SurfaceOf::Window(def_id) => WebEvent::GpuReady { def_id, gpu },
                            SurfaceOf::Shell(which) => WebEvent::DockGpuReady(which, gpu),
                        },
                    );
                }
                // No GPU adapter at all (neither WebGPU nor WebGL2): surface a
                // clear, actionable message instead of aborting; the canvas
                // stays blank but the page survives.
                Err(e) => {
                    log(&e);
                    set_status(&e);
                }
            }
        });
    }

    /// **The device drawing `of` is gone**: what was built on it goes, and
    /// another is asked for. One said of a canvas that is waiting for its
    /// device already is the same loss, said twice.
    pub(super) fn gpu_lost(&mut self, of: SurfaceOf, why: &str) {
        let (lost, webgl, window) = match of {
            SurfaceOf::Window(def) => {
                let Some(slot) = self.canvases.get_mut(&def) else {
                    return;
                };
                let Some(render) = slot.render.take() else {
                    return;
                };
                slot.lost = true;
                (
                    render.gpu.device.clone(),
                    render.gpu.webgl,
                    slot.window.clone(),
                )
            }
            SurfaceOf::Shell(which) => {
                let Some(shell) = self.shells.get_mut(which) else {
                    return;
                };
                let Some((gpu, _)) = shell.own.render.take() else {
                    return;
                };
                for def in shell.layout.panes() {
                    if let Some(slot) = self.canvases.get_mut(&def) {
                        slot.render = None;
                        slot.lost = true;
                    }
                }
                (gpu.device.clone(), gpu.webgl, shell.own.window.clone())
            }
        };
        // all it still holds, now rather than when the page collects it
        lost.destroy();
        self.gpu_losses.lost(canvas::now_ms());
        if !self.gpu_losses.another() {
            log(&format!("{of:?}: the GPU device was lost again: {why}"));
            return set_status(GIVEN_UP);
        }
        if webgl && context_lost(window.as_ref()) {
            return log(&format!(
                "{of:?}: the WebGL context was lost ({why}); waiting for the browser to restore it"
            ));
        }
        log(&format!(
            "{of:?}: the GPU device was lost ({why}); requesting another"
        ));
        self.ask_gpu(of, window);
    }

    /// The browser gave the canvas of `of` its WebGL context back: a canvas
    /// with no device asks for one on it.
    pub(super) fn context_restored(&mut self, of: SurfaceOf) {
        let waiting = match of {
            SurfaceOf::Window(def) => self
                .canvases
                .get(&def)
                .filter(|slot| slot.render.is_none())
                .map(|slot| slot.window.clone()),
            SurfaceOf::Shell(which) => self
                .shells
                .get(which)
                .filter(|shell| shell.own.render.is_none())
                .map(|shell| shell.own.window.clone()),
        };
        if let Some(window) = waiting
            && self.gpu_losses.another()
        {
            log(&format!("{of:?}: the WebGL context is back"));
            self.ask_gpu(of, window);
        }
    }
}

/// Whether the WebGL context `window`'s canvas draws with is lost now.
fn context_lost(window: &dyn Window) -> bool {
    window
        .canvas()
        .and_then(|canvas| canvas.get_context("webgl2").ok().flatten())
        .and_then(|context| {
            let f = files::field(&context, "isContextLost");
            f.dyn_into::<js_sys::Function>().ok()?.call0(&context).ok()
        })
        .is_some_and(|lost| lost.is_truthy())
}

/// **Hears a canvas lose its WebGL context, and get it back.** Over WebGPU
/// neither is ever said.
pub(super) struct ContextWatch {
    canvas: web_sys::EventTarget,
    lost: Closure<dyn FnMut(web_sys::Event)>,
    restored: Closure<dyn FnMut(web_sys::Event)>,
}

const LOST: &str = "webglcontextlost";
const RESTORED: &str = "webglcontextrestored";

impl ContextWatch {
    /// Over `window`'s canvas, the one `of` is drawn in.
    pub(super) fn attach(host: HostId, of: SurfaceOf, window: &dyn Window) -> Option<Self> {
        let canvas: web_sys::EventTarget = window.canvas()?.clone().into();
        let lost = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            // what asks the browser for it back
            event.prevent_default();
            send(
                host,
                WebEvent::GpuLost(of, "the browser took the WebGL context".into()),
            );
        });
        let restored = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
            send(host, WebEvent::ContextRestored(of));
        });
        let watch = Self {
            canvas,
            lost,
            restored,
        };
        for (name, heard) in [(LOST, &watch.lost), (RESTORED, &watch.restored)] {
            watch
                .canvas
                .add_event_listener_with_callback(name, heard.as_ref().unchecked_ref())
                .ok()?;
        }
        Some(watch)
    }
}

impl Drop for ContextWatch {
    fn drop(&mut self) {
        for (name, heard) in [(LOST, &self.lost), (RESTORED, &self.restored)] {
            let _ = self
                .canvas
                .remove_event_listener_with_callback(name, heard.as_ref().unchecked_ref());
        }
    }
}

fn send(host: HostId, event: WebEvent) {
    if let Some(proxy) = web_proxy() {
        let _ = proxy.send_event(HostEvent::To(host, event));
    }
}
