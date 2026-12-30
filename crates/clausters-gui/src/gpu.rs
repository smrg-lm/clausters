//! The wgpu device/surface bring-up, shared by the native window harness
//! ([`crate::native`]), the GUI host's windowed front ([`crate::host::gui`]) and
//! the browser entry point (`crate::host::web`).
//!
//! It is **platform-agnostic**: `wgpu` and `winit` both compile for `wasm32`
//! (the WebGPU backend over an HTML `<canvas>`), so the device/surface setup
//! lives once. The only platform difference is *when* it is awaited -- natively
//! `pollster::block_on(Gpu::new(window))` in `resumed`, on the web an async task
//! that resolves the adapter/device without blocking the browser's main thread.

use std::cell::Cell;
use std::sync::Arc;

use crate::card::{self, OnCard};
use winit::window::Window;

/// The window plus its wgpu surface, device, queue and current configuration
/// -- or, **offscreen**, the device and the configuration alone: a window a
/// headless host draws and never shows ([`Gpu::offscreen`]).
pub(crate) struct Gpu {
    /// The OS window and the surface its frames are presented to; `None`
    /// offscreen, where a frame is drawn into a texture and read back.
    shown: Option<(Arc<dyn Window>, wgpu::Surface<'static>)>,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) config: wgpu::SurfaceConfiguration,
    /// The MSAA sample count this window's pass runs at: `1` unless the front
    /// asked for antialiasing **and** the adapter reports the count for this
    /// surface format (it is clamped down at bring-up, so a machine that cannot
    /// multisample draws the aliased picture rather than failing to open).
    samples: u32,
    /// The multisampled color attachment, when `samples > 1`: the pass draws
    /// into this and resolves into the surface texture. Sized with the surface,
    /// and made by the first frame at a size ([`fit`](Self::fit)).
    msaa: Option<OnCard<wgpu::TextureView>>,
    /// **The surface is not configured at the size asked for yet**: a window
    /// dragged by its edge says several sizes between two frames, and a
    /// surface configured waits for the card and makes its images again, so
    /// it is done once, by the frame that needs it.
    unfit: Cell<bool>,
    /// Which adapter this draws on, as a person reads it: its name, its kind
    /// and its backend.
    pub(crate) adapter: String,
    /// **A pane of a dock**: the texture this window's frames are drawn
    /// into, which the dock composes into its own surface, and what
    /// asks that surface for a frame. `None` for a window of its own.
    pane: Option<Pane>,
    /// Whether this draws over WebGL, whose context the browser takes back
    /// and gives back by itself.
    #[cfg(target_arch = "wasm32")]
    pub(crate) webgl: bool,
    /// The surface was lost the last time it was asked for a drawable, and
    /// who is told if it still is once configured again ([`Self::watch`]).
    surface_lost: Cell<bool>,
    lost: Option<Lost>,
}

/// Who is told that a device is gone, with the reason as the platform says
/// it: from whatever thread the driver says it on.
pub(crate) type Lost = Arc<dyn Fn(String) + Send + Sync>;

/// What a pane draws into and how it asks for a frame ([`Gpu::pane`]).
struct Pane {
    /// `None` until a frame is drawn at the size it has ([`Gpu::fit`]).
    view: Option<OnCard<wgpu::TextureView>>,
    /// The dock's window, asked for a frame when the pane wants one;
    /// `None` when the dock is drawn offscreen.
    redraws: Option<Arc<dyn Window>>,
}

/// An adapter as a person reads it: its name, its kind (a card, a software
/// one) and its backend.
fn describe(info: &wgpu::AdapterInfo) -> String {
    format!("{} ({:?}, {:?})", info.name, info.device_type, info.backend)
}

/// **The size a surface is configured at first**: the window's own. A window
/// over a canvas knows none until the browser's first report of its box, and
/// the canvas then has the one its page gave it, which a surface configured at
/// anything else would write over until its next frame.
fn opening_size(window: &dyn Window) -> (u32, u32) {
    let size = window.surface_size();
    #[cfg(target_arch = "wasm32")]
    if size.width == 0 || size.height == 0 {
        use winit::platform::web::WindowExtWeb;
        if let Some(canvas) = window.canvas() {
            return (canvas.width(), canvas.height());
        }
    }
    (size.width, size.height)
}

impl Gpu {
    /// Requests an adapter/device for `window`'s surface and configures it to the
    /// window's current size. `async` so the web path can await it (the native
    /// path blocks on it); the adapter/device requests are the only await points.
    ///
    /// `samples` is the antialiasing the front asked for (`1` = none), clamped
    /// to what the adapter reports for the surface format -- the whole of MSAA's
    /// cost model: one multisampled attachment per window, nothing per widget.
    ///
    /// Returns an error rather than panicking when no GPU is available, so the
    /// front can surface a clear message instead of aborting. On the web this is
    /// rare: [`new_instance`] prefers WebGPU where the browser truly supports it
    /// and otherwise falls back to **WebGL2**, which nearly every browser has --
    /// so a Linux/older-Android browser whose WebGPU is disabled still renders.
    pub(crate) async fn new(window: Arc<dyn Window>, samples: u32) -> Result<Self, String> {
        Self::new_on(window, samples, false).await
    }

    /// [`new`](Self::new), on a **software** adapter when `software` is set:
    /// what a window falls back to when its card keeps being lost.
    pub(crate) async fn new_on(
        window: Arc<dyn Window>,
        samples: u32,
        software: bool,
    ) -> Result<Self, String> {
        let instance = new_instance().await;
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| format!("cannot create the GPU surface: {e}"))?;
        // No power preference (the default): more permissive than insisting on a
        // discrete GPU, which matters on integrated-only and browser adapters.
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                compatible_surface: Some(&surface),
                force_fallback_adapter: software,
            })
            .await
            .map_err(|e| format!("no suitable GPU adapter ({e}); {NO_ADAPTER_HINT}"))?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("clausters-gui device"),
                // Native keeps wgpu's full defaults; the web caps to the WebGL2
                // downlevel set so the device also comes up on a WebGL2 adapter.
                required_limits: device_limits(&adapter),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("cannot create the GPU device: {e}"))?;
        // read here and not before the waits: configuring the surface writes a
        // canvas' size, and the page may have sized it meanwhile
        let (width, height) = opening_size(window.as_ref());
        let (width, height) = fitting(&device, width, height);
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or_else(|| "the surface is unsupported by this GPU adapter".to_string())?;
        let offered = surface.get_capabilities(&adapter).formats;
        match plain_format(config.format, &offered) {
            Some(format) => config.format = format,
            None => crate::host::diag::warn!(
                "the window surface offers only sRGB formats ({offered:?}); \
                 colours will draw lighter than the theme says"
            ),
        }
        surface.configure(&device, &config);
        // What the adapter actually offers for this format: an unsupported
        // count is a warning and a single-sampled pass, never a failure to
        // open -- the picture is the same picture, with harder edges.
        let asked = samples.max(1);
        let samples = if adapter
            .get_texture_format_features(config.format)
            .flags
            .sample_count_supported(asked)
        {
            asked
        } else {
            if asked > 1 {
                tracing::warn!(
                    "this GPU does not support {asked}x multisampling for the window surface; \
                     drawing without antialiasing"
                );
            }
            1
        };
        card::drawn_on(adapter.get_info().backend);
        Ok(Self {
            shown: Some((window, surface)),
            device,
            queue,
            config,
            samples,
            msaa: None,
            unfit: Cell::new(false),
            adapter: describe(&adapter.get_info()),
            pane: None,
            #[cfg(target_arch = "wasm32")]
            webgl: adapter.get_info().backend == wgpu::Backend::Gl,
            surface_lost: Cell::new(false),
            lost: None,
        })
    }

    /// **A window that is drawn and never shown**: a device asked for with no
    /// surface to be compatible with, and a configuration of the window's
    /// size that nothing presents -- what a headless host draws a window's
    /// frame with, for a capture.
    ///
    /// Any adapter will do, a software one included: one with no card at all
    /// is what a machine with no display usually has, and it is asked for
    /// only when no other answers. What was found is logged, since a picture
    /// drawn in software may differ from a card's in its last bits (text, the
    /// edges a multisample smooths).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) async fn offscreen(width: u32, height: u32, samples: u32) -> Result<Self, String> {
        Self::offscreen_on(width, height, samples, false).await
    }

    /// [`offscreen`](Self::offscreen), on a **software** adapter when
    /// `software` is set: the one a machine with no card has, asked for on a
    /// machine that has one -- what compares the two pictures.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) async fn offscreen_on(
        width: u32,
        height: u32,
        samples: u32,
        software: bool,
    ) -> Result<Self, String> {
        let instance = new_instance().await;
        let mut options = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            compatible_surface: None,
            force_fallback_adapter: software,
        };
        let adapter = match instance.request_adapter(&options).await {
            Ok(adapter) => adapter,
            Err(_) if !software => {
                options.force_fallback_adapter = true;
                instance
                    .request_adapter(&options)
                    .await
                    .map_err(|e| format!("no GPU adapter, not even a software one ({e})"))?
            }
            Err(e) => return Err(format!("no software adapter ({e})")),
        };
        let described = describe(&adapter.get_info());
        tracing::info!("offscreen GPU: {described}");
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("clausters-gui offscreen device"),
                required_limits: device_limits(&adapter),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("cannot create the GPU device: {e}"))?;
        // The format a page's surface and most windows' take: a plain one, so
        // the theme's numbers reach the picture as they are.
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let (width, height) = fitting(&device, width, height);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            view_formats: vec![],
        };
        let asked = samples.max(1);
        let samples = if adapter
            .get_texture_format_features(format)
            .flags
            .sample_count_supported(asked)
        {
            asked
        } else {
            1
        };
        Ok(Self {
            shown: None,
            device,
            queue,
            config,
            samples,
            msaa: None,
            unfit: Cell::new(false),
            adapter: described,
            pane: None,
            surface_lost: Cell::new(false),
            lost: None,
        })
    }

    /// The OS window this draws into, `None` offscreen.
    pub(crate) fn window(&self) -> Option<&Arc<dyn Window>> {
        self.shown.as_ref().map(|(window, _)| window)
    }

    /// The surface a frame is presented to, `None` offscreen.
    pub(crate) fn surface(&self) -> Option<&wgpu::Surface<'static>> {
        self.shown.as_ref().map(|(_, surface)| surface)
    }

    /// **The surface's next drawable**, or `None` when it has none this turn
    /// -- outdated or timed out, as when the compositor stopped consuming a
    /// covered window's frames -- and then the surface is configured again,
    /// so the next ask finds one. `None` offscreen, where nothing is
    /// presented.
    pub(crate) fn next_frame(&self) -> Option<wgpu::SurfaceTexture> {
        let surface = self.surface()?;
        if self.unfit.replace(false) {
            surface.configure(&self.device, &self.config);
        }
        match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => {
                self.surface_lost.set(false);
                Some(f)
            }
            // lost and still lost once configured again: it is made anew,
            // with all that draws into it
            wgpu::CurrentSurfaceTexture::Lost if self.surface_lost.replace(true) => {
                if let Some(lost) = &self.lost {
                    lost("the window's surface was lost".into());
                }
                None
            }
            _ => {
                surface.configure(&self.device, &self.config);
                None
            }
        }
    }

    /// **Says when this device is lost or out of memory**, or its surface is
    /// gone for good, to `lost`. A device let go on purpose is neither. An
    /// error of another kind is a frame that did not draw whole, and is
    /// logged: unwatched, wgpu ends the program with it.
    pub(crate) fn watch(&mut self, lost: Lost) {
        let told = lost.clone();
        self.device.set_device_lost_callback(move |reason, why| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                told(why);
            }
        });
        let told = lost.clone();
        self.device
            .on_uncaptured_error(Arc::new(move |error: wgpu::Error| match error {
                wgpu::Error::Validation { .. } => {
                    crate::host::diag::warn!("the GPU refused a frame: {error}");
                }
                wgpu::Error::OutOfMemory { .. } | wgpu::Error::Internal { .. } => {
                    told(error.to_string());
                }
            }));
        self.lost = Some(lost);
    }

    /// **Presents `frame`, under the window system's contract**: winit is
    /// told first, so it attaches the compositor's frame callback to this
    /// commit and later `request_redraw`s are delivered (and throttled)
    /// correctly -- without it, Wayland redraw delivery can stall on an
    /// unfocused or covered window until the compositor repaints it anyway.
    pub(crate) fn present(&self, frame: wgpu::SurfaceTexture) {
        if let Some(window) = self.window() {
            window.pre_present_notify();
        }
        frame.present();
        card::free_dropped();
    }

    /// Asks the window for a frame ([`ask_redraw`]); offscreen there is no
    /// window to ask, and a frame is drawn when a capture wants one. A pane
    /// asks its dock's window.
    pub(crate) fn request_redraw(&self) {
        if let Some(window) = self.answerer() {
            ask_redraw(&**window);
        }
    }

    /// **The OS window whose frames answer what this one asks for**: its
    /// own, or its dock's for a pane. `None` where both are offscreen.
    pub(crate) fn answerer(&self) -> Option<&Arc<dyn Window>> {
        self.window()
            .or_else(|| self.pane.as_ref().and_then(|p| p.redraws.as_ref()))
    }

    /// **A pane of the dock drawn by `dock`**: a window with no
    /// surface of its own, on the dock's device, whose frames are drawn
    /// into a texture of `width` x `height` the dock composes into its
    /// surface. Its format and its antialiasing are the dock's, so what
    /// it draws is what a window of its own would draw.
    pub(crate) fn pane(dock: &Gpu, width: u32, height: u32) -> Self {
        let mut config = dock.config.clone();
        (config.width, config.height) = fitting(&dock.device, width, height);
        Self {
            shown: None,
            device: dock.device.clone(),
            queue: dock.queue.clone(),
            config,
            samples: dock.samples,
            msaa: None,
            unfit: Cell::new(false),
            adapter: dock.adapter.clone(),
            pane: Some(Pane {
                view: None,
                redraws: dock.window().cloned(),
            }),
            #[cfg(target_arch = "wasm32")]
            webgl: dock.webgl,
            surface_lost: Cell::new(false),
            lost: None,
        }
    }

    /// Whether this draws a pane of a dock.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn is_pane(&self) -> bool {
        self.pane.is_some()
    }

    /// The texture a pane's frames are drawn into; `None` for a window of its
    /// own, and for a pane with no frame drawn at its size yet.
    pub(crate) fn pane_view(&self) -> Option<&wgpu::TextureView> {
        self.pane.as_ref()?.view.as_deref()
    }

    /// **The textures of its size made, where it has none**: what a frame
    /// asks for before it draws, so several sizes said between two frames
    /// make one set, and a pane behind another's tab, which draws none, holds
    /// none. Answers whether any was made: it holds no picture then, and the
    /// frame is a whole one.
    pub(crate) fn fit(&mut self) -> bool {
        let mut made = false;
        if self.pane.as_ref().is_some_and(|p| p.view.is_none()) {
            let view = OnCard::new(self.pane_texture());
            if let Some(pane) = &mut self.pane {
                pane.view = Some(view);
            }
            made = true;
        }
        if self.samples > 1 && self.msaa.is_none() {
            self.msaa = Some(OnCard::new(self.msaa_texture()));
        }
        made
    }

    /// **Lets the textures of its size go**, until its next frame
    /// ([`fit`](Self::fit)): what a pane out of sight does.
    pub(crate) fn rest(&mut self) {
        self.msaa = None;
        if let Some(pane) = &mut self.pane {
            pane.view = None;
        }
    }

    /// A pane's texture at the configuration's size: drawn into, and read by
    /// the dock's copy.
    fn pane_texture(&self) -> wgpu::TextureView {
        self.device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("pane picture"),
                size: wgpu::Extent3d {
                    width: self.config.width.max(1),
                    height: self.config.height.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.config.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// What every pipeline drawing into this window declares: its format and
    /// its sample count.
    pub(crate) fn target(&self) -> crate::view::Target {
        crate::view::Target {
            format: self.config.format,
            samples: self.samples,
        }
    }

    /// The multisampled attachment the pass draws into, `None` when this window
    /// draws straight into the surface.
    pub(crate) fn msaa_view(&self) -> Option<&wgpu::TextureView> {
        self.msaa.as_deref()
    }

    /// **What this draws is `width` by `height` from its next frame on**,
    /// which configures the surface ([`Self::next_frame`]) and makes the
    /// textures ([`Self::fit`]).
    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        let (width, height) = fitting(&self.device, width, height);
        if (self.config.width, self.config.height) != (width, height) {
            self.config.width = width;
            self.config.height = height;
            self.unfit.set(true);
            self.rest();
            card::free_dropped();
        }
    }

    /// The multisampled color attachment at the surface's current size, which
    /// a single-sampled window has none of.
    fn msaa_texture(&self) -> wgpu::TextureView {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("msaa color"),
            size: wgpu::Extent3d {
                width: self.config.width.max(1),
                height: self.config.height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: self.samples,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        texture.create_view(&wgpu::TextureViewDescriptor::default())
    }
}

/// Builds the wgpu instance for the platform.
///
/// On the web it enables **both** the WebGPU and the WebGL2 backends and decides
/// at instance creation through `new_instance_with_webgpu_detection`: it keeps
/// WebGPU only when the browser can actually create a WebGPU adapter (the helper
/// probes for one, not just for `navigator.gpu` -- Linux Chrome exposes that
/// property yet cannot create an adapter), and otherwise drops to WebGL2. That
/// runtime fall-through is what gives the web host reach on browsers where
/// WebGPU is disabled. Native uses the default backends unchanged.
#[cfg(target_arch = "wasm32")]
async fn new_instance() -> wgpu::Instance {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL;
    wgpu::util::new_instance_with_webgpu_detection(desc).await
}

///
/// **Natively a first instance is kept for the life of the process.** The
/// Vulkan loader unloads its drivers when the last instance that loaded them
/// goes, and an instance dropped on one thread while another thread was
/// creating a device on an instance of its own unloaded the driver under that
/// call: a SIGSEGV in `libvulkan` under `set_debug_utils_object_name`, with
/// another thread in `dlclose`. The host's tests open and drop devices on
/// several threads at once, and about one run in three crashed so. With one
/// instance that never goes the drivers are never unloaded, and a window
/// opened after another does not load them again. Each caller still gets an
/// instance of its own: the GL backend's context is made current by whoever
/// asks it for an adapter, and one shared between threads refuses the second.
#[cfg(not(target_arch = "wasm32"))]
async fn new_instance() -> wgpu::Instance {
    static KEPT: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
    KEPT.get_or_init(wgpu::Instance::default);
    wgpu::Instance::default()
}

/// `width` by `height` as `device` can draw it: a side is never more than its
/// largest texture, past which wgpu ends the program. A window asked to be
/// wider -- a def's `w`, a floor its content raised -- is drawn that far.
fn fitting(device: &wgpu::Device, width: u32, height: u32) -> (u32, u32) {
    let most = device.limits().max_texture_dimension_2d;
    (width.clamp(1, most), height.clamp(1, most))
}

/// The device limits to request. The web caps to the WebGL2 downlevel set so
/// `request_device` also succeeds on a WebGL2 adapter, while `using_resolution`
/// lifts the texture-size limits back to whatever the adapter actually reports
/// (a long spectrogram texture needs the real maximum, not the 2048 floor). On a
/// WebGPU adapter this stays well within support. Native keeps wgpu's defaults.
#[cfg(target_arch = "wasm32")]
fn device_limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits())
}

#[cfg(not(target_arch = "wasm32"))]
fn device_limits(_adapter: &wgpu::Adapter) -> wgpu::Limits {
    wgpu::Limits::default()
}

/// The hint appended to the "no GPU adapter" error, tailored per platform.
#[cfg(target_arch = "wasm32")]
const NO_ADAPTER_HINT: &str = "on the web this means neither WebGPU nor WebGL2 is available; \
     almost every browser supports WebGL2, so check that hardware acceleration / WebGL is enabled, \
     or try another browser";
#[cfg(not(target_arch = "wasm32"))]
const NO_ADAPTER_HINT: &str = "no Vulkan/Metal/DX12 device was found; check the GPU drivers";

/// **The surface format the theme's numbers reach the screen through as they
/// are**: `default` without its sRGB suffix if the surface offers that, else
/// the first plain format it offers, else `None`.
///
/// No shader here corrects gamma, so an sRGB surface reads every colour as
/// linear and brightens it on write -- and which one a platform hands back
/// first is its own choice: Vulkan's is sRGB, a page's WebGPU canvas is not,
/// and the WebGL2 contexts of two browsers offer sRGB first and then resolve
/// it differently. One host is one picture, so the plain format is asked for
/// wherever the surface offers one, which is every surface measured.
fn plain_format(
    default: wgpu::TextureFormat,
    offered: &[wgpu::TextureFormat],
) -> Option<wgpu::TextureFormat> {
    let plain = default.remove_srgb_suffix();
    offered
        .iter()
        .copied()
        .find(|f| *f == plain)
        .or_else(|| offered.iter().copied().find(|f| !f.is_srgb()))
}

#[cfg(test)]
mod tests {
    use super::plain_format;
    use wgpu::TextureFormat as F;

    /// What the three surfaces measured offer: a Vulkan window, and a WebGL2
    /// canvas in both browsers. Each takes the plain twin of its default.
    #[test]
    fn a_surface_takes_the_plain_twin_of_its_default() {
        let vulkan = [
            F::Bgra8UnormSrgb,
            F::Rgba8UnormSrgb,
            F::Rgba16Unorm,
            F::Rgb10a2Unorm,
            F::Bgra8Unorm,
            F::Rgba8Unorm,
        ];
        assert_eq!(
            plain_format(F::Bgra8UnormSrgb, &vulkan),
            Some(F::Bgra8Unorm)
        );
        let webgl = [F::Rgba8UnormSrgb, F::Rgba8Unorm, F::Rgba16Float];
        assert_eq!(plain_format(F::Rgba8UnormSrgb, &webgl), Some(F::Rgba8Unorm));
        let webgpu = [F::Rgba8Unorm, F::Bgra8Unorm, F::Rgba16Float];
        assert_eq!(plain_format(F::Rgba8Unorm, &webgpu), Some(F::Rgba8Unorm));
    }

    /// A surface with no plain twin of its default falls back to any plain
    /// format, and one with none at all says so.
    #[test]
    fn a_surface_with_no_twin_takes_any_plain_format_or_none() {
        assert_eq!(
            plain_format(F::Bgra8UnormSrgb, &[F::Bgra8UnormSrgb, F::Rgba16Float]),
            Some(F::Rgba16Float)
        );
        assert_eq!(plain_format(F::Bgra8UnormSrgb, &[F::Bgra8UnormSrgb]), None);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod threads {
    /// **A size no texture has is drawn as far as one goes**, asked for at
    /// the start or later. With no adapter there is nothing to check.
    #[test]
    fn a_size_past_the_largest_texture_is_held_to_it() {
        let Ok(mut gpu) = pollster::block_on(super::Gpu::offscreen(1_000_000_000, 8, 4)) else {
            return;
        };
        let most = gpu.device.limits().max_texture_dimension_2d;
        assert_eq!((gpu.config.width, gpu.config.height), (most, 8));
        gpu.resize(8, u32::MAX);
        assert_eq!((gpu.config.width, gpu.config.height), (8, most));
    }

    /// **Devices opened and dropped on several threads at once do not
    /// crash.** Each drop of the last instance unloaded the Vulkan drivers,
    /// under a device another thread was creating; the host's own tests
    /// crashed so about one run in three ([`super::new_instance`]). With a
    /// machine that has no adapter there is nothing to open, and nothing
    /// to check.
    #[test]
    fn devices_opened_and_dropped_on_threads_at_once_do_not_crash() {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    for _ in 0..6 {
                        let _ = pollster::block_on(super::Gpu::offscreen(8, 8, 1));
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().expect("a thread that opened devices");
        }
    }
}

/// **Tells the platform the smallest `window` may be made**, when `min` (in
/// physical pixels) is not what it was told last (`told`): the root's floor
/// ([`crate::host::Host::window_min_px`]), so neither a hand nor the window
/// manager resizes it under what its controls read at. One call for both
/// fronts -- on a page it is the canvas' `min-width`/`min-height`.
pub(crate) fn keep_min_size(
    window: &dyn Window,
    told: &mut Option<(u32, u32)>,
    min: Option<(u32, u32)>,
) {
    if min.is_none() || *told == min {
        return;
    }
    *told = min;
    if let Some((w, h)) = min {
        window.set_min_surface_size(Some(winit::dpi::PhysicalSize::new(w, h).into()));
    }
}

/// The windows a frame is asked of and not drawn yet.
static ASKED: std::sync::Mutex<Option<std::collections::HashSet<winit::window::WindowId>>> =
    std::sync::Mutex::new(None);

/// **Asks `window` for a frame, once until it is drawn**: the one door
/// both fronts ask through. A window's frame is asked by every pane of a
/// dock, every tick, every gesture; however often it is asked before it is
/// drawn, it is one frame, asked of the window system once. winit does not
/// promise that its asks come together: its desktop backends happen to join
/// them, and in a page each ask cancelled the animation frame the canvas
/// waited for and requested another (a page asked for 80 frames a second to
/// draw 47). Answered by [`redraw_answered`].
pub(crate) fn ask_redraw(window: &dyn winit::window::Window) {
    let first = ASKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_or_insert_with(Default::default)
        .insert(window.id());
    if first {
        window.request_redraw();
    }
}

/// **Window `id` is drawing the frame it was asked**: the next ask asks
/// again. Only [`Answering`] calls it, on every `RedrawRequested`.
fn redraw_answered(id: winit::window::WindowId) {
    if let Some(asked) = ASKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_mut()
    {
        asked.remove(&id);
    }
}

/// **An application whose windows' asks are answered**: every event loop
/// of the crate runs its handler inside this, which hands each event on and
/// answers [`ask_redraw`] on a `RedrawRequested` before the handler draws,
/// so a frame that asks for the next is heard. A handler run without it
/// would draw one frame and never be asked again, which is why the answer
/// is here and not in each handler (`clausters-checks`, `redraws.rs`, reads
/// that every loop is run so).
pub(crate) struct Answering<H>(pub(crate) H);

use winit::application::ApplicationHandler;
use winit::event_loop::ActiveEventLoop;

// every method handed on, so one winit adds with a default is not
// silently answered by the default instead of the handler
#[deny(clippy::missing_trait_methods)]
impl<H: ApplicationHandler> ApplicationHandler for Answering<H> {
    fn new_events(&mut self, event_loop: &dyn ActiveEventLoop, cause: winit::event::StartCause) {
        self.0.new_events(event_loop, cause);
    }

    fn resumed(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.0.resumed(event_loop);
    }

    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.0.can_create_surfaces(event_loop);
    }

    fn proxy_wake_up(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.0.proxy_wake_up(event_loop);
    }

    fn window_event(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        window_id: winit::window::WindowId,
        event: winit::event::WindowEvent,
    ) {
        if matches!(event, winit::event::WindowEvent::RedrawRequested) {
            redraw_answered(window_id);
        }
        self.0.window_event(event_loop, window_id, event);
    }

    fn device_event(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        device_id: Option<winit::event::DeviceId>,
        event: winit::event::DeviceEvent,
    ) {
        self.0.device_event(event_loop, device_id, event);
    }

    fn about_to_wait(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.0.about_to_wait(event_loop);
    }

    fn suspended(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.0.suspended(event_loop);
    }

    fn destroy_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.0.destroy_surfaces(event_loop);
    }

    fn memory_warning(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.0.memory_warning(event_loop);
    }

    fn macos_handler(
        &mut self,
    ) -> Option<&mut dyn winit::application::macos::ApplicationHandlerExtMacOS> {
        self.0.macos_handler()
    }
}
