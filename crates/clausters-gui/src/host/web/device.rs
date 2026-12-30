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

use super::*;

/// How many devices may be lost within [`WITHIN_MS`] before no other is
/// asked for.
const LOSSES: usize = 3;
const WITHIN_MS: f64 = 60_000.0;

/// What a reader is told once no other device is asked for.
const GIVEN_UP: &str = "The graphics card stopped drawing this page, and starting it again did \
                        not help. What is open is still in memory: save it with the keyboard \
                        (Ctrl+S) before you reload the page.";

impl WebApp {
    /// **Asks for the device that draws `window`**, the canvas of `of`:
    /// `WebEvent::GpuReady` or `WebEvent::DockGpuReady` answers it.
    pub(super) fn ask_gpu(&self, of: CanvasOf, window: Arc<dyn Window>) {
        let (host, samples) = (self.id, self.host.msaa);
        wasm_bindgen_futures::spawn_local(async move {
            match Gpu::new(window, samples).await {
                Ok(gpu) => {
                    watch(&gpu, host, of);
                    let gpu = Box::new(gpu);
                    send(
                        host,
                        match of {
                            CanvasOf::Window(def_id) => WebEvent::GpuReady { def_id, gpu },
                            CanvasOf::Shell(which) => WebEvent::DockGpuReady(which, gpu),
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
    pub(super) fn gpu_lost(&mut self, of: CanvasOf, why: &str) {
        let (lost, window) = match of {
            CanvasOf::Window(def) => {
                let Some(slot) = self.canvases.get_mut(&def) else {
                    return;
                };
                let Some(render) = slot.render.take() else {
                    return;
                };
                (render.gpu.device.clone(), slot.window.clone())
            }
            CanvasOf::Shell(which) => {
                let Some(shell) = self.shells.get_mut(which) else {
                    return;
                };
                let Some((gpu, _)) = shell.own.render.take() else {
                    return;
                };
                for def in shell.layout.panes() {
                    if let Some(slot) = self.canvases.get_mut(&def) {
                        slot.render = None;
                    }
                }
                (gpu.device.clone(), shell.own.window.clone())
            }
        };
        // all it still holds, now rather than when the page collects it
        lost.destroy();
        let now = canvas::now_ms();
        self.gpu_losses.retain(|at| now - at < WITHIN_MS);
        self.gpu_losses.push(now);
        if self.gpu_losses.len() > LOSSES {
            log(&format!("{of:?}: the GPU device was lost again: {why}"));
            return set_status(GIVEN_UP);
        }
        log(&format!(
            "{of:?}: the GPU device was lost ({why}); requesting another"
        ));
        self.ask_gpu(of, window);
    }
}

/// **Says when `gpu`'s device is lost or out of memory.** One this front let
/// go itself is neither. An error of another kind is a frame that did not
/// draw, and is logged.
fn watch(gpu: &Gpu, host: HostId, of: CanvasOf) {
    gpu.device.set_device_lost_callback(move |reason, why| {
        if reason != wgpu::DeviceLostReason::Destroyed {
            send(host, WebEvent::GpuLost(of, why));
        }
    });
    gpu.device
        .on_uncaptured_error(Arc::new(move |error: wgpu::Error| match error {
            wgpu::Error::Validation { .. } => log(&format!("{of:?}: {error}")),
            wgpu::Error::OutOfMemory { .. } | wgpu::Error::Internal { .. } => {
                send(host, WebEvent::GpuLost(of, error.to_string()));
            }
        }));
}

fn send(host: HostId, event: WebEvent) {
    if let Some(proxy) = web_proxy() {
        let _ = proxy.send_event(HostEvent::To(host, event));
    }
}
