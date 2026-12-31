//! The **signal element**: one element for every view of a signal, whatever
//! shape the signal arrives in and whatever the view lets you do with it.
//!
//! The catalog grew these one at a time -- `waveform`, `plot`, `scope`,
//! `spectrum`, `spectrogram`, `phasescope` -- and ended up spelling one idea six
//! ways. They differ along exactly three axes, and nothing else:
//!
//! - **Presentation** ([`Presentation`]) -- what is drawn: the signal against
//!   time, its magnitude spectrum against frequency, its time-frequency
//!   distribution, or the phase relationship of a stereo pair.
//! - **Source** ([`Source`]) -- where the samples come from, and in which of its
//!   two states: **random-access** (a buffer, a file, an
//!   inline array -- addressable, so it can be navigated and sliced) or
//!   **forward-only** (a bus at a rate -- the newest window, and no addressable
//!   past).
//! - **Capabilities** ([`Caps`]) -- what the view lets you do with it: navigate
//!   it, select in it, edit it.
//!
//! Each of the six is a point in that product, and the points nobody built are
//! reachable without new machinery: a navigable live spectrum is a forward-only
//! source whose *frequency* axis is addressable already, and a retained
//! waterfall is a forward-only source with a retention policy on its time axis.
//!
//! **Presentation picks the renderer, and a renderer belongs to the window, not
//! to the element.** The columns and the time-frequency texture go on the
//! window's GPU pipelines; the curves go into its triangle mesh
//! ([`trace`]).
//! Which one draws a signal is therefore invisible to composition -- an element
//! costs a GPU slot only when it is a *navigable* heavy view
//! ([`SignalElement::is_gpu_view`]), so a multitrack of clip bodies costs none.
//!
//! The wire says the **point** of the product -- `view` (the presentation),
//! the source props (a `bus` is forward-only, anything else addressable) and
//! `navigable` -- and [`point`] is where each combination's defaults live. The
//! six names the catalog grew (`waveform`, `scope`, `spectrum`, ...) were six
//! points of it, and they are the two clients' builder names now, nothing the
//! host knows about.

use std::path::PathBuf;
use std::sync::Arc;

use crate::host::graphics::signal::{layers, plot, trace};
use crate::spectrogram::FreqScale;
use crate::waveform::WaveformData;

use crate::host::widget::element::{Hertz, SampleBlock, ValueAxis};
use crate::host::widget::{EditorProps, Rate, Ruler, RulerY};
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

mod apply;
mod bands;
mod body;
mod bulk;
mod chrome;
mod element;
mod freq;
mod live;
mod slot;
pub use crate::host::graphics::signal::layers::Presentation;
pub use crate::host::graphics::signal::loudness::{LoudnessFrame, LoudnessLayer, LoudnessSummary};
pub use crate::host::graphics::signal::{Caps, DEFAULT_BASE_BUCKET};
pub(crate) use element::build;
pub use layers::{Domain, Layer, Paint, Stack, Vertical};
pub use live::LiveState;
pub use trace::{Measure, Measures};

impl LoudnessLayer {
    /// What the frame draws this layer from.
    pub fn frame(&self) -> LoudnessFrame {
        LoudnessFrame {
            profile: self.profile.clone(),
            domain: self.domain(),
            target: self.target,
            ruler: self.ruler,
            stats: self.stats,
            summary: self.summary,
        }
    }

    /// The scale's bounds in LUFS, bottom first: the target, 2* the scale under
    /// it and 1* over.
    pub fn domain(&self) -> (f32, f32) {
        (
            (self.target - 2.0 * self.scale) as f32,
            (self.target + self.scale) as f32,
        )
    }
}

impl Presentation {
    /// The `view` prop as a presentation; `None` when the wire names one this
    /// host does not have.
    pub fn parse(name: &str) -> Option<Presentation> {
        Some(match name {
            "trace" => Presentation::Signal,
            "spectrum" => Presentation::Spectrum,
            "spectrogram" => Presentation::TimeFrequency,
            "phase" => Presentation::Phase,
            _ => return None,
        })
    }

    /// The `view` word this presentation is named by -- [`parse`](Self::parse)
    /// the other way, so a caller that builds an element from props writes the
    /// same word the wire does.
    pub fn name(self) -> &'static str {
        match self {
            Presentation::Signal => "trace",
            Presentation::Spectrum => "spectrum",
            Presentation::TimeFrequency => "spectrogram",
            Presentation::Phase => "phase",
        }
    }

    /// Whether this presentation has a GPU renderer at all -- the two that
    /// resolve a whole buffer against a navigable time axis. Whether a given
    /// element *takes* it is [`SignalElement::is_gpu_view`].
    pub fn is_heavy(self) -> bool {
        matches!(self, Presentation::Signal | Presentation::TimeFrequency)
    }
}

/// A **random-access** source: samples the host can address, so an element over
/// it can navigate, slice and (later) edit. The four ways they arrive are tried
/// in precedence order -- `cache`, `path`, `buffer`, then whatever came inline --
/// and the first three fill `samples` (or a pyramid) when the resource is
/// mapped or fetched.
#[derive(Debug, Clone)]
pub struct Data {
    pub samples: Arc<[f32]>,
    pub channels: usize,
    pub buffer: Option<i32>,
    pub path: Option<PathBuf>,
    pub cache: Option<PathBuf>,
    /// The peak pyramid's level-0 bucket, in samples.
    pub base_bucket: usize,
    /// **Bulk**: resolve this source as a peak pyramid rather than as an array
    /// of samples. It is a property of the source's *size*, not of the drawing
    /// -- a take is minutes of audio and reaches the host as a pyramid (a
    /// mapped file, a peaks cache, a fetched buffer), a plotted sequence is a
    /// few thousand values and reaches it whole. Both draw through the same
    /// [`trace::Trace`], which is why this is one flag and not two code paths.
    pub bulk: bool,
    /// The resolved pyramid of a [`bulk`](Self::bulk) source, once a loader has
    /// mapped or fetched it. `None` until then -- and always, for a source that
    /// is not bulk, which keeps its samples inline instead.
    pub body: Option<Arc<WaveformData>>,
    /// **A take that is a list of segments over files** (the `segments`
    /// prop), drawn by the host with no server. Its [`buffer`](Self::buffer)
    /// is the take key the host gave it (`host::disk`), so every question
    /// a view asks of a buffer it asks of the list, and the host answers.
    pub segments: Option<Arc<crate::host::disk::List>>,
    /// **Which take the list is of**, where its application says so: a list
    /// of another is another file shown, and one of the same an edit.
    pub take: Option<i64>,
    /// The picture held is of another take than the list
    /// ([`Samples::another_take`](crate::host::widget::element::Samples)).
    pub another_take: bool,
    /// An overview draws this view's whole take, whatever the view draws.
    pub overviewed: bool,
    /// The file a client named, while a list over it is drawn
    /// ([`path`](Self::path) names it while it is still to be looked at).
    pub named: Option<PathBuf>,
    /// The folder of the samples when the host wrote them, which stay as
    /// long as this view may read them.
    pub written_in: Option<Arc<crate::host::disk::long::Folder>>,
    /// How its samples are read was settled
    /// ([`Samples::settle_long`](crate::host::widget::element::Samples::settle_long)).
    pub settled: bool,
}

/// The take a `segments` prop says it is of, given as JSON or as its text.
pub(super) fn take_of(segments: &serde_json::Value) -> Option<i64> {
    if let Some(text) = segments.as_str() {
        return take_of(&serde_json::from_str(text).ok()?);
    }
    segments.get("take")?.as_i64()
}

impl Data {
    /// The one column source this data draws through: its resolved pyramid
    /// when it has one, else its inline samples. Every signal drawing -- the
    /// GPU waveform, a plot, a clip's take -- reads its columns from here.
    pub fn trace(&self) -> trace::Trace<'_> {
        match &self.body {
            Some(d) => trace::Trace::Data(d),
            None => trace::Trace::samples(&self.samples, self.channels),
        }
    }

    /// Whether the source has nothing to draw yet -- no pyramid and no samples.
    pub fn is_empty(&self) -> bool {
        self.body.is_none() && self.samples.is_empty()
    }
}

/// A **forward-only** source: `channels` adjacent buses read live at `rate`.
/// There is no addressable past -- the ring holds the newest window -- so what
/// the element sees is a policy: how long a window (`window_ms`), where it is
/// aligned (`trigger`, a rising crossing in the first channel), and whether it
/// is frozen (`hold`).
#[derive(Debug, Clone)]
pub struct Bus {
    pub bus: i32,
    pub rate: Rate,
    pub channels: usize,
    pub window_ms: f32,
    pub trigger: f32,
    pub hold: bool,
    /// **The retention policy on this source's time axis**, in seconds of
    /// history (0 = none, the default).
    ///
    /// A forward-only source has no addressable past, which is what stops it
    /// being navigable: there is nothing behind the newest window to zoom out
    /// to. Retention is what supplies one -- the host keeps this many seconds of
    /// the bus and the view reads *that*, so a span the axis declares is a span
    /// the axis can be navigated over. It is a policy of the **axis**, not of
    /// the drawing: the same seconds mean the same seconds whatever the frame
    /// rate, the FFT size or the hop, and a `/gui_set` of it resizes the
    /// history live.
    pub retention: f32,
}

/// Where a signal element's samples come from -- the document's own
/// generated/generator split seen from the view: a rendered thing that can be
/// read backwards and sliced, or a running one that can only be watched.
#[derive(Debug, Clone)]
pub enum Source {
    Data(Data),
    Bus(Bus),
}

impl Source {
    /// The channel count the source presents, whichever kind it is.
    pub fn channels(&self) -> usize {
        match self {
            Source::Data(d) => d.channels.max(1),
            Source::Bus(b) => b.channels.max(1),
        }
    }

    /// The random-access half, if this is one.
    pub fn data(&self) -> Option<&Data> {
        match self {
            Source::Data(d) => Some(d),
            Source::Bus(_) => None,
        }
    }

    /// The random-access half, mutably -- a bulk load lands its samples here.
    pub fn data_mut(&mut self) -> Option<&mut Data> {
        match self {
            Source::Data(d) => Some(d),
            Source::Bus(_) => None,
        }
    }

    /// The forward-only half, if this is one.
    pub fn bus(&self) -> Option<&Bus> {
        match self {
            Source::Bus(b) => Some(b),
            Source::Data(_) => None,
        }
    }

    /// The forward-only half, mutably (a `/gui_set bus` writes through here).
    pub fn bus_mut(&mut self) -> Option<&mut Bus> {
        match self {
            Source::Bus(b) => Some(b),
            Source::Data(_) => None,
        }
    }
}

/// The value axis of the presentations that measure one. Either side omitted
/// auto-fits to the data -- the arbitrary-range sequence case; the live views
/// name both, so nothing moves under them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueRange {
    pub min: Option<f32>,
    pub max: Option<f32>,
}

impl ValueRange {
    /// The range with both sides given.
    pub fn new(min: f32, max: f32) -> Self {
        ValueRange {
            min: Some(min),
            max: Some(max),
        }
    }

    /// Both sides auto-fitted to the data.
    pub fn auto() -> Self {
        ValueRange {
            min: None,
            max: None,
        }
    }

    /// The range with each auto side filled in from `(lo, hi)` -- for a drawing
    /// that has no data pass of its own to auto-fit against.
    pub fn resolved(&self, lo: f32, hi: f32) -> (f32, f32) {
        (self.min.unwrap_or(lo), self.max.unwrap_or(hi))
    }
}

/// The spectral parameters, shared by every presentation that runs an FFT -- the
/// live curve, the stored one and the time-frequency texture. Only `fft_size`
/// and `hop` are analysis inputs; the rest are display controls, which is why
/// the texture can change all of them for the cost of a uniform write.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spectral {
    /// The analysis window, in samples (a supported power of two). The
    /// time-frequency presentation names it `window_size` on the wire.
    pub fft_size: usize,
    /// The time-frequency hop, in samples.
    pub hop: usize,
    pub db_floor: f32,
    pub db_ceil: f32,
    /// **Which of the two decibel sides were named** (`db_floor`, `db_ceil`):
    /// a stored curve fits a side nobody named to the levels it reached, as a
    /// value axis fits its samples, and `"auto"` releases one again. A live
    /// curve and a texture read the two numbers as they stand.
    pub db_named: (bool, bool),
    pub freq_scale: FreqScale,
    /// Exponential per-bin smoothing of a live curve, in `[0, 0.99]`.
    pub averaging: f32,
    /// A slowly decaying peak trace per channel, over a live curve.
    pub peak_hold: bool,
    /// The time-frequency colormap index.
    pub colormap: i32,
    /// The analysis window's shape, as an `FFT`'s `wintype` (`0` Hann).
    pub wintype: i32,
    /// **Each frequency band at its own scale**: a band's loudest drawn at
    /// the top of the colours, so a band with little energy is not left
    /// dim beside a loud one.
    pub normalize: bool,
    /// **Drawn smooth**: each pixel a curve through the magnitudes of the
    /// bins around it and a line between the columns, rather than the block
    /// of the one it falls in. A look, which shows between two bins values
    /// nothing measured; off, every pixel is a measured magnitude.
    pub interpolate: bool,
    /// The reference A4, in hertz, of a note axis.
    pub tuning: f32,
    /// **The analysis kept beside the take's peaks**: a view of a list asks
    /// for its files' summary of this analysis to be made where it is not
    /// there, and draws from it once it is. Off, a view analyzes what it
    /// shows; whoever turns it on deletes what it names
    /// (`clausters_core::analysis::spectra::beside_peaks_of`).
    pub keep: bool,
}

/// **A reference tuning as a note axis takes it**: between 200 and 1000 Hz,
/// and 440 for anything else, a choice of a note's frequency rather than a
/// way to move the axis anywhere.
pub fn tuning_of(a4: f32) -> f32 {
    if (200.0..=1000.0).contains(&a4) {
        a4
    } else {
        440.0
    }
}

impl Default for Spectral {
    fn default() -> Self {
        Spectral {
            fft_size: 2048,
            hop: 1024,
            db_floor: -100.0,
            db_ceil: 0.0,
            db_named: (false, false),
            freq_scale: FreqScale::Log,
            averaging: 0.5,
            peak_hold: false,
            colormap: 0,
            wintype: 0,
            normalize: false,
            interpolate: false,
            tuning: 440.0,
            keep: false,
        }
    }
}

/// How many control heights an open channel row is given at least before a
/// stacked view scrolls instead of thinning its rows further: room for a
/// waveform and its amplitude labels.
pub const MIN_OPEN_ROWS: f32 = 3.0;

/// **A list of channels as a mask** (the `folded` and `edited` props): their
/// indices, or the same list as the JSON string a `/gui_set` scalar carries.
/// Anything else names none.
pub fn channel_mask(v: &serde_json::Value) -> u64 {
    let parsed;
    let list = match v {
        serde_json::Value::String(text) => {
            parsed = serde_json::from_str::<serde_json::Value>(text).unwrap_or_default();
            &parsed
        }
        other => other,
    };
    crate::host::bands::Lanes::mask(
        list.as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_u64)
            .map(|c| c as usize),
    )
}

/// The chrome that no presentation owns: how the channels are laid out, and the
/// element's name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Display {
    /// Channels share one field as color-coded traces instead of stacking into
    /// lanes.
    pub overlay: bool,
    pub label: Option<String>,
    /// The channels drawn folded, as a mask ([`crate::host::bands::Lanes`]).
    pub folded: u64,
    /// The channels an edit acts on, as a mask; none is all of them.
    pub edited: u64,
}

/// One view of one signal: a presentation of a source, what the user may do
/// with it, and the parameters that presentation reads.
///
/// The axis chrome -- both ruler strips, the sample rate, the selection and the
/// playhead -- lives in [`EditorProps`] for *every* presentation, not only the
/// navigable ones: the strips a live scope shows are the same two strips, and
/// keeping one place for them is what lets one element be swapped for another
/// without the chrome moving.
#[derive(Debug, Clone)]
pub struct SignalElement {
    pub presentation: Presentation,
    pub source: Source,
    /// **The layer stack this picture is**: what is drawn on the one body, in
    /// what order, at what weight, and which of them the vertical belongs to.
    ///
    /// A factor of the element rather than a composition of widgets: two
    /// elements measuring differently on one rectangle are not layers, because
    /// each paints its own field before it draws and the second one hides the
    /// first. So the layering is here -- one body, one axis, one ruler, one
    /// upload, and a [`Stack`] of pictures over them.
    pub layers: Stack,
    /// **Whether these samples are being written right now** -- the `fills` prop.
    ///
    /// The host cannot infer it and must not try. A buffer publishes a write
    /// frontier, but a frontier is not the question: a `BufWr` dropping one
    /// sample into the middle of a take read from a file raises one too, and a
    /// view that stopped drawing past it would erase the rest of the file.
    /// What separates the two cases is *intent* -- the client allocated an empty
    /// buffer to record into -- so the client is what says so.
    ///
    /// Set, the view draws its samples up to [`Self::written`] and nothing
    /// past it: a recording is samples up to its frontier and **nothing**
    /// beyond, where the buffer's own zeros are silence the picture would
    /// otherwise draw a flat line across.
    pub fills: bool,
    /// **Whether its owner copies a span** (`copies: "owner"`) rather than
    /// the host: a take of minutes is the server's, and an owner that copies
    /// it there sends no samples across the wire. Off, the host copies what
    /// it holds and refuses what it does not.
    pub owner_copies: bool,
    /// **How far the samples have been written**, in frames -- the buffer's
    /// write frontier, read by the host from the shared segment and pushed in
    /// through [`Samples::set_written`](crate::host::widget::element::Samples::set_written).
    ///
    /// Only consulted while [`Self::fills`] is set, and `0` until the first
    /// frontier arrives, so a take that has not been written into yet draws
    /// nothing rather than drawing its own emptiness.
    pub written: u64,
    pub caps: Caps,
    pub value: ValueRange,
    /// **The lowest and highest value its samples reach**, over every
    /// channel: what a vertical ruled in values fits its range to
    /// ([`Self::domain`]). Measured at the element's mutation points with
    /// the spectral analysis ([`Self::refresh_analysis`]), never per frame;
    /// `None` while there are no samples.
    pub extent: Option<(f32, f32)>,
    pub spectral: Spectral,
    /// **An equalizer's bands**, over the spectrum of what it is given (the
    /// `bands` prop); `None` for a spectrum of nothing but its signal.
    pub bands: Option<bands::Bands>,
    /// The gain at the top of the bands' axis, in dB (the `band_range` prop).
    pub band_range: f32,
    /// The rate the bands' axis was last drawn at, which a hand on it reads.
    pub band_rate: std::cell::Cell<f64>,
    pub display: Display,
    /// How far down its channel stack the view is scrolled, in pixels -- the
    /// reader's, kept by the element, and clamped wherever it is read.
    pub lane_scroll: f32,
    pub editor: EditorProps,
    /// The cached spectral analysis of a **stored** [`Presentation::Spectrum`]
    /// -- recomputed at the element's mutation points (parse, a bulk load
    /// landing samples, a `/gui_set` touching what it reads), never per frame.
    pub analysis: Option<Arc<crate::host::graphics::signal::plot::PlotSpectrum>>,
    /// **The loudness layer**: its scale, its guides and what it has measured.
    /// Inert until a measure asks for it.
    pub loudness: LoudnessLayer,
    /// What a **live** presentation has accumulated from its forward-only
    /// source: the rolling history, the triggered window, the analysis states,
    /// the rolling transform. Advanced once per tick ([`Self::tick`]) and only
    /// drawn afterwards, so a repaint never advances anything.
    pub live: LiveState,
    /// Whether the element's **claimed GPU slot** has content it has not handed
    /// the frame yet ([`Self::fill`]). True on a fresh element and at every
    /// mutation point that changes what the slot would be built from; cleared
    /// when the fill is taken, which is what keeps a still picture at zero
    /// uploads.
    pub slot_dirty: bool,
    /// **This element was told its resource moved and has not been served
    /// since** -- the `reload` prop, waiting for a loader.
    ///
    /// Re-reading is the element *forgetting* what it resolved, so the ask is
    /// not "have I got a body" (which is also true while a fetch is in flight,
    /// and would re-ask every frame): it is this one-shot flag, raised by
    /// [`SignalElement::reread`] and taken by
    /// [`Samples::wants_reload`](crate::host::widget::element::Samples::wants_reload).
    pub reload_asked: bool,
    /// The summary this view is waiting for, while the picture it holds stays
    /// drawn ([`Samples::owed_summary`](crate::host::widget::element::Samples::owed_summary)).
    pub owed_summary: Option<crate::host::widget::element::OwedSummary>,
    /// How wide its picture was last drawn, in physical pixels
    /// ([`Element::drawn_width`](crate::host::widget::element::Element::drawn_width)).
    pub drawn_px: std::cell::Cell<f32>,
    /// The edit the hand is making **right now**, before anyone has applied it.
    ///
    /// The host owns no data, so a dragged sample is not a change to the
    /// samples: it is a value drawn over the picture until the owner answers.
    /// It is kept here rather than in the gesture machine because state lives
    /// in the element (and because the drawing has to find it), and it is
    /// dropped when the acknowledgement arrives.
    ///
    /// **A pending value never enters the summary.** The peaks the picture is
    /// drawn from are the samples', and re-summarizing on every motion event
    /// would both cost the span per frame and make the overview disagree with
    /// the samples until the edit lands. So this draws *over* the trace and
    /// changes nothing under it.
    pub pending: Option<crate::host::widget::element::PendingEdit>,
    /// **The owner's menu over the samples** (the `item_menu` prop): its
    /// verbs over the selection, which the secondary button opens with the
    /// selection as it is -- an audio editor's Edit and Process menus.
    pub item_menu: Vec<crate::host::menu::Entry>,
}

impl SignalElement {
    /// A bare element at the preset's configuration -- the base the wire's props
    /// are then read over.
    pub fn from_preset(p: &Preset) -> SignalElement {
        let mut editor = EditorProps::parse(&serde_json::Map::new(), p.ruler_y);
        editor.ruler = p.ruler;
        SignalElement {
            presentation: p.presentation,
            layers: crate::host::graphics::signal::layers::of_presentation(p.presentation),
            fills: false,
            owner_copies: false,
            written: 0,
            pending: None,
            item_menu: Vec::new(),
            source: if p.live {
                Source::Bus(Bus {
                    bus: 0,
                    rate: Rate::Audio,
                    channels: 1,
                    window_ms: p.window_ms,
                    trigger: 0.0,
                    hold: false,
                    retention: 0.0,
                })
            } else {
                Source::Data(Data {
                    samples: Arc::from([] as [f32; 0]),
                    channels: 1,
                    buffer: None,
                    path: None,
                    cache: None,
                    base_bucket: DEFAULT_BASE_BUCKET,
                    bulk: p.bulk,
                    body: None,
                    segments: None,
                    take: None,
                    another_take: false,
                    overviewed: false,
                    named: None,
                    written_in: None,
                    settled: false,
                })
            },
            caps: p.caps,
            value: p.value,
            extent: None,
            spectral: p.spectral,
            bands: None,
            band_range: bands::RANGE,
            band_rate: std::cell::Cell::new(0.0),
            display: Display::default(),
            lane_scroll: 0.0,
            editor,
            analysis: None,
            loudness: LoudnessLayer::default(),
            live: LiveState::default(),
            slot_dirty: true,
            reload_asked: false,
            owed_summary: None,
            drawn_px: std::cell::Cell::new(0.0),
        }
    }

    /// Whether any measure this element draws is read in LU -- the test for
    /// whether a profile is worth measuring at all.
    pub fn wants_loudness(&self) -> bool {
        self.layers.has_loudness()
    }

    /// **The span the read-out names**: the selection where there is one, the
    /// whole take where there is not -- which is what every editor does with a
    /// statistics window, RX's included.
    pub fn loudness_span(&self) -> (u64, u64) {
        let frames = self.loudness.profile.as_ref().map_or(0, |p| p.frames());
        let (start, len) = (self.editor.sel_start, self.editor.sel_len);
        if len > 0.0 {
            let start = start.max(0.0) as u64;
            (start, (len as u64).min(frames.saturating_sub(start)))
        } else {
            (0, frames)
        }
    }

    /// **Measures the take's loudness, at the element's mutation points** --
    /// never in a frame: a profile is a pass over the samples, and a curve
    /// re-measured per repaint would cost the take a frame.
    ///
    /// It is a no-op wherever there is nothing to do: no loudness measure
    /// asked for (the profile is dropped, since a layer nobody draws should not
    /// hold a take's worth of blocks), no samples to read, no rate stated, or a
    /// profile that already describes exactly these samples.
    pub fn refresh_loudness(&mut self) {
        if !self.wants_loudness() {
            self.loudness.profile = None;
            self.loudness.summary = None;
            return;
        }
        let rate = self.editor.sample_rate;
        let channels = self.channels().max(1);
        let data = self.source.data();
        let frames = data.map_or(0, |d| match &d.body {
            Some(body) => body.total_samples() as u64,
            None => (d.samples.len() / channels) as u64,
        });
        let described = self
            .loudness
            .profile
            .as_ref()
            .is_some_and(|p| p.describes(channels, frames) && p.rate() == rate);
        if !described {
            self.loudness.profile = None;
            self.loudness.summary = None;
            if rate > 0.0 && frames > 0 {
                let measured = match data.and_then(|d| d.body.as_ref()) {
                    Some(body) => body.loudness_profile(rate),
                    None => data.and_then(|d| {
                        clausters_core::analysis::loudness::Profile::from_interleaved(
                            &d.samples, channels, rate,
                        )
                    }),
                };
                self.loudness.profile = measured.map(Arc::new);
            }
        }
        self.refresh_loudness_summary();
    }

    /// The aggregates over the span the read-out names, measured when the span
    /// has moved and not otherwise.
    pub fn refresh_loudness_summary(&mut self) {
        let Some(profile) = self.loudness.profile.clone() else {
            self.loudness.summary = None;
            return;
        };
        let span = self.loudness_span();
        if self.loudness.summary.is_some_and(|s| s.span == span) {
            return;
        }
        if span.1 == 0 {
            self.loudness.summary = None;
            return;
        }
        let measured = profile.measure(span.0, span.1);
        // The true peak is the samples' and not the profile's: a peak between
        // two samples is a property of the waveform, where loudness is a
        // property of its energy.
        let peak = match self.source.data().and_then(|d| d.body.as_ref()) {
            Some(body) => body.true_peak(span.0, span.1),
            None => self.source.data().map(|d| {
                let channels = self.channels().max(1);
                let (a, b) = (
                    (span.0 as usize * channels).min(d.samples.len()),
                    ((span.0 + span.1) as usize * channels).min(d.samples.len()),
                );
                (0..channels)
                    .map(|c| {
                        clausters_core::dsp::resample::true_peak(&d.samples[a..b], channels, c)
                    })
                    .fold(0.0f32, f32::max)
            }),
        };
        self.loudness.summary = Some(LoudnessSummary {
            span,
            loudness: measured,
            true_peak_db: peak.map_or(f32::NEG_INFINITY, |p| {
                if p > 0.0 {
                    20.0 * p.log10()
                } else {
                    f32::NEG_INFINITY
                }
            }),
        });
    }

    /// **Re-measures the span an edit touched**, which is what keeps a drawn
    /// curve following a stroke: the blocks the stroke covers, widened by the
    /// filters' memory, and the aggregates that read them.
    pub fn edit_loudness(&mut self, start: u64, len: u64) {
        let Some(profile) = self.loudness.profile.as_mut() else {
            return;
        };
        let updated = match self.source.data().and_then(|d| d.body.as_ref()) {
            Some(body) => body.update_loudness(Arc::make_mut(profile), start, len),
            None => false,
        };
        if !updated {
            // An inline source is re-measured whole: it is the page's own copy
            // and is small by construction (a take too long to hold is a
            // mapped one).
            self.loudness.profile = None;
        }
        self.loudness.summary = None;
        self.refresh_loudness();
    }

    /// How many channels the element draws.
    pub fn channels(&self) -> usize {
        self.source.channels()
    }

    /// The element's name, when it carries one.
    pub fn label(&self) -> Option<&str> {
        self.display.label.as_deref()
    }

    /// The **value domain** the element's picture is drawn over: its declared
    /// `min`/`max`, and for a side it does not declare, full-scale amplitude
    /// ([`crate::waveform::DEFAULT_DOMAIN`]), or, on a vertical ruled in
    /// values, the samples' own [`extent`](Self::extent), with the margin a
    /// still plot fits with ([`plot::fit`]).
    ///
    /// Every presentation reads it -- the take in a clip, the plot, the live
    /// scope and, since the divergence closed, the navigable GPU trace, which
    /// used to be pinned to +/-1 and drop a declared range on the floor.
    pub fn domain(&self) -> (f32, f32) {
        if self.editor.measures_values() {
            return plot::fit(self.extent, self.value.min, self.value.max);
        }
        let (lo, hi) = crate::waveform::DEFAULT_DOMAIN;
        self.value.resolved(lo, hi)
    }

    /// **The stack it draws**: the declared one, less the reconstruction on a
    /// vertical ruled in values, whose samples have no band-limited signal
    /// between them to reconstruct.
    pub fn drawn_layers(&self) -> std::borrow::Cow<'_, layers::Stack> {
        layers::drawn_over(&self.layers, self.editor.measures_values())
    }

    /// The frequency axis its picture stands on, `None` where its vertical is
    /// a value.
    fn hertz(&self) -> Option<Hertz> {
        (self.axis_domain() == layers::Domain::Frequency).then(|| {
            let (nyquist, f_lo) = crate::host::graphics::signal::spectrum::axis_geometry(
                self.editor.sample_rate,
                self.spectral.freq_scale,
                self.spectral.tuning,
            );
            Hertz {
                nyquist,
                scale: self.spectral.freq_scale,
                f_lo,
                window: self.spectral.fft_size,
                hop: self.spectral.hop,
            }
        })
    }

    /// **What a step of its vertical zoom is about**, up the picture as it is
    /// seen: over frequencies the middle of the band selected, where it is in
    /// view; else the low end of a linear axis while that is in view, where
    /// nearly all that sounds is and whose middle is ten octaves up. The
    /// middle of any other view, which is an amplitude's zero.
    fn zoom_about(&self) -> f64 {
        let (middle, low_end) = (0.5, 0.0);
        let Some(hz) = self.hertz() else {
            return middle;
        };
        let (start, len) = self.editor.y_view();
        let band = self.editor.value_range().and_then(|(low, high)| {
            let hertz = (low + high) * 0.5;
            let at = crate::host::ruler::hz_to_display(hertz, hz.nyquist, hz.scale, hz.f_lo);
            Some((at - start) / len).filter(|at| (0.0..=1.0).contains(at))
        });
        band.unwrap_or(if hz.scale == FreqScale::Linear && start <= 0.0 {
            low_end
        } else {
            middle
        })
    }

    /// The element's **value axis** inside the rect it was placed in -- the
    /// second measuring axis a marquee restricts a selection on -- or `None`
    /// where its vertical is not a value.
    ///
    /// Only a **navigable** view answers: a trace in its values, and a
    /// time-frequency picture in hertz, in the bins of the analysis it draws.
    /// A live view has no selection to restrict, since there is nothing behind
    /// it to hand a range of. The body
    /// is `timeline_body`, the same rectangle `slot` states and the renderer
    /// draws through, so the value a sweep reads is the value the cursor
    /// readout named at that height.
    pub fn value_axis(
        &self,
        rect: Rect,
        indent: f32,
        m: &Metrics,
        uploaded: usize,
    ) -> Option<ValueAxis> {
        let hertz = self.hertz();
        let measured = hertz.is_some() || self.presentation == Presentation::Signal;
        if !self.caps.navigable || !measured || self.is_live() {
            return None;
        }
        let body = crate::host::layout::timeline_body(
            rect,
            &self.editor,
            self.label().is_some(),
            indent,
            m,
        );
        if body.w <= 0.0 || body.h <= 0.0 {
            return None;
        }
        Some(ValueAxis {
            body,
            domain: self.domain(),
            y: self.editor.y_view(),
            rows: self.rows(uploaded),
            lanes: self.lanes(m),
            hertz,
        })
    }

    /// The element's samples over a span of its own frames, interleaved with
    /// the rate it was taken at -- the copy a clipboard gets.
    ///
    /// Only a **random-access** source answers: a live bus has no addressable
    /// past to hand over, and a bulk source that resolved to a pyramid with no
    /// samples has an overview and nothing else. Both decline rather than
    /// inventing a block, which is what lets a copy say *this source cannot be
    /// read* instead of putting silence on the clipboard.
    pub fn sample_block(&self, start: u64, frames: u64, server_rate: f64) -> Option<SampleBlock> {
        let data = self.source.data()?;
        let (start, frames) = (start as usize, frames as usize);
        let samples = match &data.body {
            Some(body) => body.block(start, frames)?,
            None => {
                let channels = data.channels.max(1);
                let total = data.samples.len() / channels;
                let end = start.saturating_add(frames).min(total);
                data.samples
                    .get(start.min(end) * channels..end * channels)?
                    .to_vec()
            }
        };
        if samples.is_empty() {
            return None;
        }
        Some(SampleBlock {
            samples,
            channels: self.channels().max(1) as u32,
            sample_rate: self.freq_rate(server_rate),
        })
    }

    /// Whether the element owns a GPU slot: a navigable heavy presentation.
    /// Everything else -- a plot, a live curve, a clip's take -- draws into the
    /// window's shared mesh.
    pub fn is_gpu_view(&self) -> bool {
        self.caps.navigable && self.presentation.is_heavy()
    }

    /// Whether the element draws a **texture** -- a time-frequency layer,
    /// sampled a texel per pixel off an uploaded STFT. The trace has two
    /// drawings of one signal (the decimated columns of a navigable view, the
    /// mesh when it is a clip's take); this one has a single drawing, so a clip
    /// carrying it needs the slot a navigable view would have.
    ///
    /// It is the **stack** that answers, not the presentation: a trace view
    /// with a spectrogram layer under it draws one, and a spectrogram view
    /// whose stack was replaced by measures does not.
    pub fn is_texture_view(&self) -> bool {
        self.layers
            .has(crate::host::graphics::signal::layers::Paint::Spectrogram)
    }

    /// Whether the element draws any **trace** -- a measure of the signal
    /// against time, which is every layer that is not the texture.
    pub fn draws_traces(&self) -> bool {
        self.layers.drawn_measures().next().is_some()
    }

    /// **The two forms the element draws, as a pair**: whether it draws the
    /// texture and whether it draws any trace -- what decides the resource a
    /// bulk load asks for ([`Self::want`]).
    pub fn draws_form(&self) -> (bool, bool) {
        (self.is_texture_view(), self.draws_traces())
    }

    /// Whether the source is a list of segments over files, read through the
    /// take key the host gave it.
    pub fn reads_list(&self) -> bool {
        self.source.data().is_some_and(|d| d.segments.is_some())
    }

    /// **What this element's vertical axis measures**, resolved: what the stack
    /// put on the axis, and -- where every layer sits in a box of its own -- the
    /// presentation's own quantity, since the axis is still drawn and still has
    /// to be in some unit.
    pub fn axis_domain(&self) -> layers::Domain {
        if let Ok(Some(domain)) = self.layers.axis_domain() {
            return domain;
        }
        match self.presentation {
            Presentation::TimeFrequency => layers::Domain::Frequency,
            _ => layers::Domain::Amplitude,
        }
    }

    /// **What the vertical measures, and how far past its domain it opens**:
    /// a frequency stops at Nyquist, so its window is the axis and no more; a
    /// value -- an amplitude a floating-point signal can leave -- opens past
    /// it ([`crate::viewport::AMP_HEADROOM`]). It follows the **stack's axis**,
    /// not the presentation: a body ruled in hertz is a body with a texture
    /// on its axis, whatever else is drawn over it.
    pub fn vertical_measure(&self) -> (crate::host::widget::YMeasure, f64) {
        match self.axis_domain() {
            layers::Domain::Frequency => (crate::host::widget::YMeasure::Frequency, 1.0),
            _ => (
                crate::host::widget::YMeasure::Value,
                crate::viewport::AMP_HEADROOM,
            ),
        }
    }

    /// Whether the element needs a GPU slot of its own, under whatever id
    /// addresses it (a clip's body is addressed by the clip).
    pub fn needs_gpu_slot(&self) -> bool {
        self.is_gpu_view() || (self.is_texture_view() && !self.is_live())
    }

    /// Whether the element reads its samples live (a forward-only source).
    pub fn is_live(&self) -> bool {
        matches!(self.source, Source::Bus(_))
    }

    /// **How its stacked rows are laid out**: the folded channels as strips a
    /// control tall, an open row never shorter than [`MIN_OPEN_ROWS`] of them,
    /// and the reader's scroll. Overlaid traces share one row, which folds
    /// nothing.
    pub fn lanes(&self, m: &Metrics) -> crate::host::bands::Lanes {
        if self.display.overlay {
            return crate::host::bands::Lanes::default();
        }
        crate::host::bands::Lanes {
            folded: self.display.folded,
            strip: m.control_h,
            min: m.control_h * MIN_OPEN_ROWS,
            scroll: self.lane_scroll,
            aside: match self.display.edited {
                0 => 0,
                edited => !edited,
            },
        }
    }

    /// How many lanes this element stacks out of the `uploaded` channels the
    /// front found in its slot: one when the channels are **overlaid**, however
    /// many there are, else one per channel.
    pub fn rows(&self, uploaded: usize) -> usize {
        if self.display.overlay {
            1
        } else {
            uploaded.max(1)
        }
    }

    /// Whether a y zoom over this element anchors at the centre of a lane: a
    /// trace's axis measures **amplitude**, which is centred on zero in every
    /// lane. A spectrogram's measures frequency, which is a value under the
    /// pointer.
    pub fn centres_y_zoom(&self) -> bool {
        self.axis_domain() == layers::Domain::Amplitude
    }

    /// Whether the element navigates a **frequency** x axis of its own: a
    /// navigable spectrum, the one presentation whose horizontal domain is not
    /// the window's time.
    ///
    /// Such an axis is addressable with no retention at all -- every bin is
    /// there every frame -- so navigating it needs no history and no navigation
    /// group: it is one normalized window the element carries alone
    /// ([`EditorProps::x_view`]), exactly as the vertical window of a
    /// spectrogram's frequency axis already is. Nothing else in a window
    /// measures in hertz along x, so there is no axis to share.
    pub fn navigates_freq(&self) -> bool {
        self.caps.navigable && self.presentation == Presentation::Spectrum
    }

    /// Whether the element navigates the window's shared **time** axis -- the
    /// capability that joins a navigation group, which is every navigable
    /// presentation but the spectrum.
    pub fn navigates_time(&self) -> bool {
        self.caps.navigable && !self.navigates_freq()
    }

    /// The rate this element's frequency axis is placed by: its own when it
    /// names one -- a stored analysis carries the rate of what it analyzed --
    /// else the server's, which is what a live tap is running at.
    pub fn freq_rate(&self, server_rate: f64) -> f64 {
        if self.editor.sample_rate > 0.0 {
            self.editor.sample_rate
        } else {
            server_rate
        }
    }

    /// **The frequency window this element can actually show**: the window that
    /// was asked for ([`EditorProps::x_view`]), opened up wherever it is finer
    /// than the analysis behind it resolves.
    ///
    /// The two are deliberately kept apart. What is *stored* is the request --
    /// the reader's last zoom, or a script's `/gui_set` -- and the floor is a
    /// function of where the window sits: on a log axis a window narrow enough
    /// at 12 kHz cannot exist at 100 Hz, where four bins already span a quarter
    /// of the axis. Were the opening written back, a pan down the axis would
    /// spend the zoom on its way and the pan back up would arrive somewhere the
    /// reader never asked to be. Kept apart, the axis opens where it must and
    /// closes again as soon as there is room, so a gesture undoes itself.
    ///
    /// This is the window the frame draws, the gesture anchors in, and the
    /// `"view_x"` event reports -- everything but what is written down.
    pub fn freq_window(&self, server_rate: f64) -> (f64, f64) {
        let (start, len) = self.editor.x_view();
        self.freq_window_of(server_rate, start, len)
    }

    /// [`Self::freq_window`] of a request that has not been written yet: what
    /// the element would be showing had it been. A gesture asks this before
    /// writing, so a request that changes nothing on the screen can be left
    /// unwritten rather than overwriting the one the reader is still using.
    pub fn freq_window_of(&self, server_rate: f64, start: f64, len: f64) -> (f64, f64) {
        // Only over a frequency axis: the same pair on a stored waveform is a
        // window over time, which no FFT bin has anything to say about.
        if self.presentation != Presentation::Spectrum {
            return (start, len);
        }
        let (nyquist, f_lo_norm) = crate::host::graphics::signal::spectrum::axis_geometry(
            self.freq_rate(server_rate),
            self.spectral.freq_scale,
            self.spectral.tuning,
        );
        let floor = crate::host::graphics::signal::spectrum::min_display_span(
            self.spectral.fft_size,
            nyquist * 2.0,
            self.spectral.freq_scale,
            f_lo_norm,
            start,
        );
        // Opened at the left edge, which is where the floor was measured from;
        // only a window that then runs off the top is pulled back onto the axis.
        let len = len.max(floor).min(1.0);
        (start.min(1.0 - len).max(0.0), len)
    }

    /// Recomputes what the element measures of its samples: the value
    /// [`extent`](Self::extent), and [`Self::analysis`] for a stored-signal
    /// spectrum with samples to analyze.
    pub fn refresh_analysis(&mut self) {
        let stored_spectrum = self.presentation == Presentation::Spectrum;
        let Some(data) = self.source.data() else {
            self.analysis = None;
            self.extent = None;
            return;
        };
        self.extent = trace::extent(&data.trace());
        self.analysis = (stored_spectrum && !data.samples.is_empty()).then(|| {
            Arc::new(crate::host::graphics::signal::plot::analyze(
                &data.samples,
                data.channels,
                self.spectral.fft_size,
                self.editor.sample_rate,
            ))
        });
    }
}

/// One point of the element's product -- a presentation over a source kind,
/// with the capabilities and the defaults that combination carries.
///
/// The wire names the point directly (`view`, the source props, `navigable`),
/// so this is the table of what each point *defaults* to, not a table of
/// names: it is where a triggered live trace gets its 20 ms window and a
/// spectrogram its 1024-sample analysis.
#[derive(Debug, Clone, Copy)]
pub struct Preset {
    pub presentation: Presentation,
    /// Whether the source is forward-only (a bus) rather than random-access.
    pub live: bool,
    pub caps: Caps,
    /// The value axis when the props name neither side.
    pub value: ValueRange,
    pub spectral: Spectral,
    /// The default x strip.
    pub ruler: Ruler,
    /// The default y strip -- the unit this presentation measures in.
    pub ruler_y: RulerY,
    /// The default live window, in milliseconds (forward-only sources only).
    pub window_ms: f32,
    /// The wire name of the analysis size: the spectral views say `fft_size`,
    /// the time-frequency one says `window_size`.
    pub size_prop: &'static str,
    /// Whether a random-access source of this preset is [`Data::bulk`] -- the
    /// navigable heavy views, whose sources are takes rather than sequences.
    pub bulk: bool,
}
/// Navigable and selectable: the editor-grade views over addressable data.
const NAV: Caps = Caps {
    navigable: true,
    selectable: true,
    editable: false,
};
/// A view that only shows: a plot, and every live one.
const WATCH: Caps = Caps {
    navigable: false,
    selectable: false,
    editable: false,
};

/// A spectrum's capabilities: navigating its frequency axis, and nothing else.
/// Selecting on it would be a span of hertz with no source to slice, and
/// editing a magnitude is not a thing this model expresses.
fn freq_nav(navigable: bool) -> Caps {
    Caps { navigable, ..WATCH }
}

/// The point of the product a wire node describes: its `view` (the
/// presentation), whether its source is forward-only, and whether it
/// navigates.
///
/// `navigable` separates the two addressable traces, and it separates more
/// than a capability: a navigating view resolves its source as a **take** --
/// through the peak pyramid, never as an array of samples -- and pins its
/// value axis, while a still one holds the sequence itself and auto-fits an
/// axis nobody named. That is why it is an argument here rather than a flag
/// applied afterwards.
pub fn point(view: Presentation, live: bool, navigable: bool) -> Preset {
    let base = Preset {
        presentation: view,
        live,
        caps: WATCH,
        value: ValueRange::new(-1.0, 1.0),
        spectral: Spectral::default(),
        ruler: Ruler::Time,
        ruler_y: RulerY::Norm,
        window_ms: 20.0,
        size_prop: "fft_size",
        bulk: false,
    };
    match (view, live) {
        // The time-frequency texture and the goniometer read the same over
        // either source kind: neither has a still variant to tell apart.
        (Presentation::TimeFrequency, _) => Preset {
            caps: if navigable { NAV } else { WATCH },
            bulk: !live,
            ruler_y: RulerY::Hz,
            size_prop: "window_size",
            spectral: Spectral {
                fft_size: 1024,
                hop: 512,
                db_floor: -90.0,
                ..Spectral::default()
            },
            ..base
        },
        (Presentation::Phase, _) => Preset {
            ruler: Ruler::Off,
            ruler_y: RulerY::Off,
            window_ms: 100.0,
            ..base
        },
        // The spectrum navigates **frequency**, so `navigable` costs it no
        // history and no group -- but not a selection either: a span of hertz is
        // not something the model can hand back to a source that has no such
        // axis to slice.
        (Presentation::Spectrum, true) => Preset {
            caps: freq_nav(navigable),
            ruler_y: RulerY::Db,
            ..base
        },
        // A stored spectrum measures an arbitrary sequence, so its value axis
        // auto-fits like any still view's.
        (Presentation::Spectrum, false) => Preset {
            caps: freq_nav(navigable),
            value: ValueRange::auto(),
            ..base
        },
        // A live trace is the triggered window; a still one is the whole
        // sequence over an auto-fitted axis; a navigating one is the take.
        (Presentation::Signal, true) => base,
        // Its sides are left to [`SignalElement::domain`], which fills them
        // with full scale over audio and with the samples' extent over values.
        (Presentation::Signal, false) if navigable => Preset {
            caps: NAV,
            bulk: true,
            value: ValueRange::auto(),
            ..base
        },
        (Presentation::Signal, false) => Preset {
            value: ValueRange::auto(),
            ..base
        },
    }
}

/// **The tree's questions about a signal element**: written beside it, so
/// the tree names no element.
impl crate::host::widget::Widget {
    /// The signal element this widget is, if it is one -- through the trait's
    /// downcast door ([`Element::as_any`](crate::host::widget::Element::as_any)).
    ///
    /// **Nothing in the passes calls this.** Every question a pass asks has a
    /// door of its own, which is the whole point of the seam; what is left is
    /// the element's own tests, which own the model they assert on.
    pub fn signal(&self) -> Option<&SignalElement> {
        self.kind.signal()
    }

    /// Whether this is a navigable signal element **on the time axis** -- the
    /// view that zooms, pans, selects and shows a playhead over its own
    /// samples. A navigable *spectrum* is not one: it navigates frequency, on
    /// a window of its own ([`WidgetKind::navigates_freq`](crate::host::widget::WidgetKind::navigates_freq)).
    pub fn is_nav_signal(&self) -> bool {
        self.signal().is_some_and(SignalElement::navigates_time)
    }

    /// The signal element this widget draws with.
    ///
    /// A test accessor like [`Widget::signal`](crate::host::widget::Widget::signal): what a *pass* wants of a
    /// widget's samples it asks through a door ([`Widget::bulk_target`](crate::host::widget::Widget::bulk_target)).
    pub fn signal_target(&self) -> Option<&SignalElement> {
        self.kind
            .signal()
            .or_else(|| self.children.iter().find_map(|c| c.kind.signal()))
    }
}

impl crate::host::widget::WidgetKind {
    /// The signal element this kind is, if it is one -- see
    /// [`Widget::signal`](crate::host::widget::Widget::signal) for why this is a downcast and not a match.
    pub fn signal(&self) -> Option<&SignalElement> {
        self.as_element()?.as_any()?.downcast_ref::<SignalElement>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The amplitude unit labels the axis; it never maps it.** Editing is in
    /// linear amplitude and only there -- the decision at "A take is drawn in
    /// amplitude and heard in decibels" -- and there is no runtime guard to
    /// write for it, because [`ValueAxis`] carries no unit at all: it holds the
    /// body, the visible window, the domain and the lane count, and the
    /// inversion is `waveform::display_to_value`, which takes the domain and
    /// nothing else.
    ///
    /// So the safeguard is this assertion rather than a check. `ruler_y` is
    /// free to move the body **horizontally** (the strip it reserves is as wide
    /// as its own labels), and the claim is that it moves nothing vertically:
    /// the value a stroke writes at a height is the value the read-out names at
    /// that height, whatever unit is printed beside it. It fails the day the
    /// body's geometry becomes logarithmic, which is exactly when somebody
    /// should come back and read the decision.
    #[test]
    fn the_amplitude_unit_labels_the_axis_and_never_maps_it() {
        let m = clausters_gui_draw::metrics::Metrics::default();
        let rect = Rect::new(0.0, 0.0, 400.0, 200.0);
        let axis_for = |unit| {
            let mut el = SignalElement::from_preset(&point(Presentation::Signal, false, true));
            el.editor.ruler_y = unit;
            el.value_axis(rect, 0.0, &m, 1)
                .expect("a navigable trace answers with a value axis")
        };
        let linear = axis_for(RulerY::Norm);
        let decibels = axis_for(RulerY::Db);

        // The strip `ruler_y` reserves is the role's width, so the unit moves
        // neither body. Vertically they are the same rectangle, which is what makes
        // comparing at one height mean anything.
        assert_eq!(
            (linear.body.y, linear.body.h),
            (decibels.body.y, decibels.body.h),
            "the unit moved the body vertically"
        );

        let top = linear.body.y as f64;
        let bottom = (linear.body.y + linear.body.h) as f64;
        for step in 0..=20 {
            let cy = top + (bottom - top) * f64::from(step) / 20.0;
            let (a, b) = (linear.value_in(0, cy), decibels.value_in(0, cy));
            assert!(
                (a - b).abs() < 1e-12,
                "the unit moved the value: {a} in amplitude, {b} in decibels, at y {cy}"
            );
        }

        // And the mapping is linear, which is the other half of the claim: a
        // decibel axis would put the midpoint of the domain nowhere near the
        // middle of the lane.
        let mid = linear.value_in(0, (top + bottom) * 0.5);
        let ends = (linear.value_in(0, top) + linear.value_in(0, bottom)) * 0.5;
        assert!(
            (mid - ends).abs() < 1e-9,
            "mid-height read {mid}, halfway between the ends is {ends}"
        );
    }

    /// The six views the catalog named separately are six **distinct** points
    /// of one product -- which is why the wire says the point and no table of
    /// names is left to keep in step with it.
    #[test]
    fn the_six_views_are_distinct_points_of_the_product() {
        let points = [
            point(Presentation::Signal, false, true), // the heavy waveform
            point(Presentation::Signal, false, false), // the static plot
            point(Presentation::Signal, true, false), // the oscilloscope
            point(Presentation::Spectrum, true, false), // the spectroscope
            point(Presentation::TimeFrequency, false, true), // the spectrogram
            point(Presentation::Phase, true, false),  // the goniometer
        ];
        let shape = |p: &Preset| (p.presentation, p.live, p.caps, p.bulk, p.value);
        for (i, a) in points.iter().enumerate() {
            for b in &points[i + 1..] {
                assert_ne!(shape(a), shape(b), "two points configure one element");
            }
        }
    }

    /// Only a navigable heavy view costs a GPU slot: a plot, a live curve and
    /// a clip body all draw into the window's mesh.
    #[test]
    fn only_a_navigable_heavy_view_owns_a_slot() {
        let el = |v, live, nav| SignalElement::from_preset(&point(v, live, nav));
        assert!(el(Presentation::Signal, false, true).is_gpu_view());
        assert!(el(Presentation::TimeFrequency, false, true).is_gpu_view());
        assert!(!el(Presentation::Signal, false, false).is_gpu_view());
        assert!(!el(Presentation::Signal, true, false).is_gpu_view());
        assert!(!el(Presentation::Spectrum, true, false).is_gpu_view());
        assert!(!el(Presentation::Phase, true, false).is_gpu_view());
    }

    /// The two source kinds are its two states, and the
    /// wire's `bus` is what puts an element on one of them.
    #[test]
    fn a_live_point_reads_a_bus_and_a_stored_one_reads_samples() {
        for view in [
            Presentation::Signal,
            Presentation::Spectrum,
            Presentation::Phase,
        ] {
            let el = SignalElement::from_preset(&point(view, true, false));
            assert!(el.is_live(), "{view:?} over a bus reads forward-only");
            assert!(el.source.data().is_none());
            assert!(el.source.bus().is_some());
        }
        for view in [Presentation::Signal, Presentation::TimeFrequency] {
            let el = SignalElement::from_preset(&point(view, false, true));
            assert!(!el.is_live(), "{view:?} over samples is addressable");
            assert!(el.source.data().is_some());
        }
    }

    /// A still trace is not a navigable one with a flag off: it holds the
    /// sequence itself rather than a take. Neither names its sides: the still
    /// one fits them to the data, the navigable one leaves them to `domain`.
    #[test]
    fn a_still_trace_is_a_construction_of_its_own() {
        let moving = point(Presentation::Signal, false, true);
        let still = point(Presentation::Signal, false, false);
        assert!(moving.bulk && !still.bulk);
        assert_eq!(still.value, ValueRange::auto());
        assert_eq!(moving.value, ValueRange::auto());
    }

    /// **A navigable trace is full scale over audio and fits its values.**
    /// Ruled in amplitude its sides are +/-1 whatever the samples reach (what
    /// leaves them is an over); ruled in values they are the samples' extent,
    /// and a side the wire names is kept either way.
    #[test]
    fn a_trace_ruled_in_values_fits_its_samples() {
        let mut el = SignalElement::from_preset(&point(Presentation::Signal, false, true));
        if let Some(data) = el.source.data_mut() {
            data.samples = Arc::from([200.0f32, 4000.0, 1000.0].as_slice());
        }
        el.refresh_analysis();
        assert_eq!(el.domain(), (-1.0, 1.0), "amplitude is full scale");
        el.editor.ruler_y = RulerY::Value;
        let (lo, hi) = el.domain();
        assert!(
            lo < 200.0 && lo > 0.0 && hi > 4000.0 && hi < 4400.0,
            "{lo} {hi}"
        );
        el.value.min = Some(0.0);
        assert_eq!(el.domain().0, 0.0, "a named side is kept");
    }
}

#[cfg(test)]
mod loudness_tests;
