//! **The platform's seams**: what the host asks of the outside through a
//! trait, so the agnostic core names no socket, no file system and no shared
//! memory. Each front implements them over what its platform has.

use std::path::Path;

use clausters_core::wire::osc::OscMessage;

/// The host's outbound link to the audio server (the third topology leg): send
/// one OSC message. The native carriers are UDP ([`ServerLeg`](super::ServerLeg)) and the embedded
/// ring ([`ServerLink`](super::ServerLink)); a browser WebSocket carrier plugs in behind this same
/// trait in the web milestones. The protocol logic ([`Host::forward`](super::Host::forward) and the
/// buffer/node-tree queries) sends through this seam, so it never names a
/// concrete transport.
pub trait Transport: Send {
    /// Sends one OSC message to the audio server.
    fn send(&self, msg: OscMessage) -> std::io::Result<()>;
}

/// On-disk (or otherwise persisted) GuiDefs: named-GuiDef auto-save and the
/// `/gui_load` path. The native filesystem store (`native::store::GuiStore`)
/// implements it, and so does the page's (`web::store::PageStore`), held in
/// memory and written through to the page's storage, whose calls answer
/// with promises where this trait answers at once. Behind the trait so the
/// protocol dispatch saves and loads without naming either.
pub trait DefStore: Send {
    /// Persists GuiDef `id` (its verbatim tree JSON) under `name`.
    fn save(&self, name: &str, id: i32, tree_json: &[u8]) -> std::io::Result<()>;
    /// Loads the GuiDef saved under `name`: its id and tree JSON, ready to replay
    /// as a `/gui_def`. `WouldBlock` while the store is still being read, which
    /// whoever reads it tells the host the end of ([`Host::store_read`](super::Host::store_read)).
    fn load(&self, name: &str) -> std::io::Result<(i32, Vec<u8>)>;
}

/// Resolves a waveform/plot widget's **local** bulk resource (its `path` or
/// prebuilt `cache`) to ready data, off the OSC path (the bulk-data rule).
/// The native loader ([`native::bulk::MmapLoader`](super::native::bulk::MmapLoader)) maps the file read-only; a browser
/// fetches the same reference over the network in a later milestone. The seam
/// returns platform-agnostic data ([`WaveformData`]/samples) so the GPU views
/// are built the same way on either platform.
///
/// [`WaveformData`]: crate::waveform::WaveformData
pub trait BulkLoader {
    /// Resolves a waveform's local resource: a prebuilt peak-pyramid `cache`
    /// (used directly, no raw samples), or a raw-`f32` `path` de-interleaved to
    /// channel 0 of `channels` whose pyramid is built at `base_bucket`. `None`
    /// on an unsupported platform or an I/O/format error (already logged).
    fn waveform(
        &self,
        cache: Option<&Path>,
        path: Option<&Path>,
        channels: usize,
        base_bucket: usize,
    ) -> Option<crate::waveform::WaveformData>;

    /// Resolves a plot's local `path` of raw `f32` to its samples, kept
    /// interleaved (`channels` only trims a trailing partial frame -- the plot
    /// draws every channel). `None` on an unsupported platform or an I/O error.
    fn plot_samples(&self, path: &Path, channels: usize) -> Option<std::sync::Arc<[f32]>>;

    /// Reads a local `path` of raw little-endian `f32` into its de-interleaved
    /// channels (all of them) -- the spectrogram's row source; each channel is
    /// analyzed separately. `None` on an unsupported platform or an I/O error.
    fn raw_channels(&self, path: &Path, channels: usize) -> Option<Vec<Vec<f32>>>;

    /// The raw bytes of a local resource (a prebuilt STFT cache the
    /// spectrogram parses with `Stft::from_bytes`). `None` on an unsupported
    /// platform or an I/O error.
    fn file_bytes(&self, path: &Path) -> Option<Vec<u8>>;
}

/// Where the host's **typeface** comes from -- the fifth platform seam, and the
/// one that only exists when the crate was built with a rasterizer (the
/// `font-atlas` feature).
///
/// A face is bytes, and every platform has its own way of reaching them: a
/// native host maps a file the command line names (`native::fontfile::FontFile`), a
/// client hands bytes over (`/gui_font`). Above the seam neither is named:
/// the host asks for bytes ([`Host::load_face`](super::Host::load_face)) and every window draws with
/// them. With none named a shell draws with the face the crate carries
/// ([`Host::load_default_face`](super::Host::load_default_face)).
///
/// Answering `None` is ordinary, not an error: the face in use keeps drawing,
/// and under every face the bitmap is the floor this crate always draws on.
#[cfg(feature = "font-atlas")]
pub trait FontSource {
    /// The bytes of the face to draw with (TrueType/OpenType), or `None` where
    /// this platform has none to offer.
    fn face(&self) -> Option<Vec<u8>>;
}

/// How many samples the engine writes its control buses at a time.
#[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
const BLOCK: f64 = 64.0;

/// **Whether a clock at `clock` is past everything that reached the engine by
/// `mark`**: the block under way then, which may have begun before it, and
/// one whole block more.
#[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
pub(crate) fn block_passed(clock: f64, mark: f64) -> bool {
    clock >= mark + 2.0 * BLOCK
}

/// A source of live control-bus values for the meter/scope views. Implemented by
/// the shared-memory segment ([`native::shm::SharedSegment`](super::native::shm::SharedSegment)) on Unix; the trait lets the
/// windowed front hold the source without platform `cfg`s and read a bus each
/// frame with no OSC traffic.
pub trait BusSource: Send + Sync {
    /// The current value of control bus `index` (`0.0` if out of range).
    fn control(&self, index: usize) -> f32;

    /// Fills `out` with the newest raw samples of **audio bus** `bus` (newest
    /// last), returning `false` when this source has none for it -- the
    /// default. Where those samples physically live is this source's business:
    /// the shared-memory segment looks the bus up in the server's directory
    /// and reads that ring lock-free, the browser reads its `/bus_tapStream.reply` store.
    /// Above here, a bus is the only thing anyone names.
    fn read_bus(&self, _bus: i32, _out: &mut [f32]) -> bool {
        false
    }

    /// [`read_bus`](Self::read_bus), plus **where the window ends in the bus's
    /// own stream** -- the count of samples the engine has ever written to it.
    ///
    /// The newest window alone cannot be retained: two ticks read overlapping
    /// windows, and how much they overlap depends on the frame rate, so
    /// appending them would stretch or compress the history. The position is
    /// what makes the append exact -- a retainer keeps the last one it saw and
    /// takes only the samples past it. `None` where the source has no window
    /// for the bus, or carries no position (nothing is retained then, rather
    /// than something wrong being retained).
    fn read_bus_at(&self, _bus: i32, _out: &mut [f32]) -> Option<u64> {
        None
    }

    /// The largest window this source can serve in **one** read (0 = it does
    /// not say). A reader asking for more than this gets nothing back, which is
    /// silence that looks exactly like a bus nobody is writing -- so a retaining
    /// read sizes itself by this rather than by a duration it picked.
    fn window_limit(&self) -> usize {
        0
    }

    /// Audio bus `bus`'s published level -- the peak of the engine's last
    /// block, held with a decay -- or `0.0` where this source has none. What a
    /// meter draws; it needs no recording, so it costs no tap.
    fn level(&self, _bus: i32) -> f32 {
        0.0
    }

    /// The server's sample rate when this source knows it (`0.0` otherwise);
    /// sizes the oscilloscope windows (`window_ms` -> samples).
    fn sample_rate(&self) -> f64 {
        0.0
    }

    /// The engine's sample clock (samples processed since boot) when this
    /// source carries it (`0.0` otherwise). Drives the timeline playhead with
    /// zero messages natively; the browser polls `/clock_query` instead.
    fn sample_clock(&self) -> f64 {
        0.0
    }

    /// **Where its readings stand now**, for [`Self::passed`]: a number that
    /// only grows as they are made again. `0.0` for a source whose readings
    /// are always of the moment they are asked, the default.
    fn mark(&self) -> f64 {
        0.0
    }

    /// **Whether a reading made now is newer than `mark`**, which
    /// [`Self::mark`] answered: made by the engine after everything that had
    /// reached it then.
    fn passed(&self, _mark: f64) -> bool {
        true
    }

    /// Transport `transport`'s **position**, in samples, when this source
    /// carries it (`0.0` otherwise).
    ///
    /// The other counter a playhead can be drawn from, and the one an editor
    /// wants: it holds while the transport is stopped, jumps wherever a locate
    /// puts it and wraps at a loop's end, all in the engine. Natively it is a
    /// field of the shared segment; the browser polls `/transport_query`.
    /// Which of the two a view draws is [`Host::head_clock_of`](super::Host::head_clock_of), read once a
    /// frame in [`Host::head_clocks`](super::Host::head_clocks).
    fn transport_position(&self, transport: usize) -> f64 {
        let _ = transport;
        0.0
    }

    /// Transport `transport`'s clock, position and pass, read together, when
    /// this source publishes them (`None` otherwise: the default).
    ///
    /// What a play cursor is carried on by between readings
    /// ([`Host::head_clocks`](super::Host::head_clocks)): the clock, which only ever advances, and the
    /// pass, which says where the position wraps and stops. A source that has
    /// only the position carries that, and draws a loop shorter than its
    /// readings running past its end.
    fn transport_reading(
        &self,
        transport: usize,
    ) -> Option<clausters_core::timing::transport_pass::TransportReading> {
        let _ = transport;
        None
    }
}
