//! The static signal `plot`: framed views of a sample array, with rulers and a
//! cursor readout -- still the lightweight counterpart of the heavy navigable
//! `waveform`.
//!
//! Where the waveform owns a GPU pipeline and a peak pyramid for editor-grade
//! zoom/pan, the plot draws a signal once through the flat-geometry painter
//! ([`clausters_gui_draw::paint`]) -- the case the catalog calls "a simple static plot of an
//! NRT-generated signal/file". It does not navigate or edit; what it adds over
//! a bare trace is measurement: adjustable x/y rulers, multichannel rows, an
//! auto-fitted value range for arbitrary numeric sequences, and a hover
//! readout naming the exact sample (or spectral bin) under the cursor.
//!
//! The plot has **views** -- [`PlotView`], an enum on purpose so future forms
//! (a histogram, a phase plot) extend it:
//!
//! - **Signal** -- value against time/index. It honors the project's one
//!   graphics rule (never resolve finer than the screen) by decimating to the
//!   pixel width: a polyline when the data fits the width, a min/max envelope
//!   (one vertical bar per pixel column) when it does not -- the *whole*
//!   sequence always contributes, so there is no visual aliasing.
//! - **Spectrum** -- the averaged magnitude spectrum of the (short) signal:
//!   one [`crate::spectrogram::Stft`] pass per channel (the shared-core FFT
//!   and Hann window, so it agrees with the spectrogram bin for bin), frames
//!   averaged in the power domain (Welch), drawn as a dB curve over the same
//!   four frequency scales the spectrogram displays (linear/log/mel/bark,
//!   through the identical [`crate::host::ruler::display_to_hz`] geometry).
//!
//! Everything here is pure over a [`Draw`], so it is unit-testable without a
//! window. The analysis ([`analyze`]) is computed **once** at the widget's
//! mutation points (parse, bulk load, a live `/gui_set`), never per frame.

use crate::spectrogram::{FreqScale, Stft};

use super::trace::{self, Trace, TraceStyle};
use crate::host::bands::{channel_at, channel_rect};
use crate::host::graphics::controls::body_rect;
use crate::host::graphics::meters::{self, fraction};
use crate::host::ruler::{self, TimeUnit};
use crate::host::values::{Ruler, RulerDir};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::with_alpha;

/// Sample rate assumed for the spectrum axis when the source brings none,
/// matching the live views' fallback.
const FALLBACK_SR: f64 = 48_000.0;
/// The normalized-magnitude floor `Stft` maps from, in dB (its `REF_FLOOR`).
const STFT_FLOOR: f32 = -120.0;
/// Headroom added to an auto-fitted value range, as a fraction of the span.
const AUTO_MARGIN: f32 = 0.04;

/// How a `plot` presents its samples. An enum on purpose: future views extend
/// it without touching the widget's wiring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlotView {
    /// Value against time/index (the classic trace).
    #[default]
    Signal,
    /// The averaged magnitude spectrum of the whole signal, in dB.
    Spectrum,
}

impl PlotView {
    /// Parses the wire form (`"signal"`/`"spectrum"`).
    pub fn parse(s: &str) -> Option<PlotView> {
        Some(match s {
            "signal" => PlotView::Signal,
            "spectrum" => PlotView::Spectrum,
            _ => return None,
        })
    }
}

/// The one-shot analysis behind a plot's spectrum view: per channel, the
/// Welch-averaged magnitude curve in dB (one entry per bin, coherent-gain
/// normalized so a full-scale sine reads ~0 dB at its bin).
#[derive(Debug, Clone, PartialEq)]
pub struct PlotSpectrum {
    /// One dB curve per channel, `fft_size / 2` entries each.
    pub curves: Vec<Vec<f32>>,
    /// The analysis FFT size.
    pub fft_size: usize,
    /// Top of the frequency axis, Hz.
    pub nyquist: f64,
    /// The lowest and the highest level any curve reaches, in dB: what a
    /// decibel axis nobody named fits itself to ([`db_axis`]), read once
    /// with the analysis rather than at every frame.
    pub extent: Option<(f32, f32)>,
}

/// Averages the magnitude spectrum of interleaved `samples` (`channels`-way),
/// one curve per channel: an [`Stft`] per channel (the shared-core FFT -- the
/// same analysis the spectrogram draws), its frames averaged in the **power**
/// domain and expressed in dB. `sample_rate <= 0` assumes 48 kHz, like the
/// live views.
pub fn analyze(
    samples: &[f32],
    channels: usize,
    fft_size: usize,
    sample_rate: f64,
) -> PlotSpectrum {
    let channels = channels.max(1);
    let sr = if sample_rate > 0.0 {
        sample_rate
    } else {
        FALLBACK_SR
    };
    let frames = samples.len() / channels;
    let n_bins = fft_size / 2;
    let mut curves = Vec::with_capacity(channels);
    let mut chan = vec![0.0f32; frames];
    for ch in 0..channels {
        for (f, slot) in chan.iter_mut().enumerate() {
            *slot = samples[f * channels + ch];
        }
        let stft = Stft::compute(&chan, fft_size, fft_size / 2, sr as f32);
        let mags = stft.magnitudes();
        let n_frames = stft.n_frames().max(1);
        let mut curve = vec![0.0f32; n_bins];
        for (b, out) in curve.iter_mut().enumerate() {
            let mut power = 0.0f64;
            for f in 0..n_frames {
                // Invert the Stft's normalized [0, 1] form back to dB, then
                // average in the power domain (Welch).
                let db = mags[f * n_bins + b] * -STFT_FLOOR + STFT_FLOOR;
                power += 10f64.powf(db as f64 / 10.0);
            }
            *out = (10.0 * (power / n_frames as f64).log10()) as f32;
        }
        curves.push(curve);
    }
    let extent = curves
        .iter()
        .flatten()
        .filter(|v| v.is_finite())
        .fold(None, |acc: Option<(f32, f32)>, &v| {
            Some(acc.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))))
        });
    PlotSpectrum {
        curves,
        fft_size,
        nyquist: sr * 0.5,
        extent,
    }
}

/// Everything one plot draw needs, view-independent -- the widget's parsed
/// props plus its (possibly bulk-loaded) samples and cached analysis.
pub struct PlotParams<'a> {
    /// Interleaved samples (`channels`-way frames).
    pub samples: &'a [f32],
    pub channels: usize,
    pub view: PlotView,
    /// Overlaid per-color traces instead of stacked channels.
    pub overlay: bool,
    /// 0 = unknown (the x axis then reads in sample/index counts).
    pub sample_rate: f64,
    /// Explicit value range; `None` auto-fits to the data (per side).
    pub min: Option<f32>,
    pub max: Option<f32>,
    /// The x ruler mode (`Beats` is not meaningful here and reads as samples).
    pub ruler: Ruler,
    /// Whether the y (value) ruler strip is drawn.
    pub ruler_y: bool,
    /// The cached spectral analysis (spectrum view only).
    pub spectrum: Option<&'a PlotSpectrum>,
    /// The decibel axis' sides, where they were named; a side nobody named
    /// fits the analysis ([`db_axis`]).
    pub db_floor: Option<f32>,
    pub db_ceil: Option<f32>,
    pub freq_scale: FreqScale,
    /// The reference tuning a note axis is laid out at.
    pub tuning: f32,
    /// The visible slice of the frequency display axis, normalized (`0, 1` =
    /// the whole axis) -- a navigable stored spectrum's own x window, read the
    /// same way the live one reads it.
    pub x_view: (f64, f64),
    /// The visible slice of the decibel axis ([`db_axis`]), normalized from
    /// its floor: the element's vertical window.
    pub y_view: (f64, f64),
    pub label: Option<&'a str>,
    /// **The layer stack**, back to front: one picture per layer into the one
    /// field.
    pub layers: &'a super::layers::Stack,
    /// Whether the samples are plain values rather than audio
    /// ([`crate::host::widget::EditorProps::measures_values`]): no overs, no
    /// reconstruction.
    pub values: bool,
    /// How much of the samples exists, for a take being written into as it is
    /// drawn; `None` when all of it does.
    pub written: Option<u64>,
}

/// The plot's inner geometry: the traced `body` after the label strip and the
/// ruler strips are carved out of `rect`, plus where those strips sit.
struct Geom {
    body: Rect,
    /// x of the y-ruler strip (the widget edge), when the strip is on.
    strip_x: Option<f32>,
    /// The x-ruler strip under the body, when the ruler is on.
    x_strip: Option<Rect>,
    channels: usize,
}

/// **The rows the plot stacks**: one per channel, or one for overlaid
/// traces -- what a gesture on the value strip finds its row among.
pub(crate) fn rows(p: &PlotParams) -> usize {
    if p.overlay {
        1
    } else {
        p.channels.max(1).min(frames_of(p).max(1))
    }
}

/// **The decibel axis of a stored spectrum**: each side where it was named,
/// and otherwise fitted to the levels the analysis reached, as a value axis
/// nobody named fits its samples ([`fit`]) -- so no bin it measured is drawn
/// pinned at an edge it does not reach.
pub(crate) fn db_axis(p: &PlotParams) -> (f32, f32) {
    match p.spectrum.and_then(|s| s.extent) {
        Some(extent) => fit(Some(extent), p.db_floor, p.db_ceil),
        None => {
            let lo = p.db_floor.unwrap_or(-100.0);
            (lo, p.db_ceil.unwrap_or(0.0).max(lo + 1.0))
        }
    }
}

fn geometry(rect: Rect, p: &PlotParams, m: &Metrics) -> Geom {
    let mut body = body_rect(rect, p.label.is_some(), m);
    let channels = rows(p);
    // The x strip only takes height and the y strip only takes width, so the
    // two reservations are independent; both are the roles' sizes.
    let takes_x = p.ruler != Ruler::Off && body.h > m.ruler_h * 2.0;
    let (lo, hi) = match p.view {
        PlotView::Signal => value_range(p),
        PlotView::Spectrum => db_axis(p),
    };
    let want_w = value_ruler(lo, hi).thickness(m);
    let strip_x = (p.ruler_y && body.w > want_w * 2.0).then(|| {
        let x = body.x;
        body.x += want_w;
        body.w -= want_w;
        x
    });
    let x_strip = takes_x.then(|| {
        body.h -= m.ruler_h;
        Rect::new(body.x, body.y + body.h, body.w, m.ruler_h)
    });
    Geom {
        body,
        strip_x,
        x_strip,
        channels,
    }
}

/// **The plot's value ruler** over `[lo, hi]`, left of its field.
fn value_ruler(lo: f32, hi: f32) -> ruler::Ruler<'static> {
    ruler::Ruler::new(
        ruler::Scale::Value {
            lo: lo as f64,
            hi: hi as f64,
        },
        RulerDir::Right,
    )
}

/// One row's strip of the value ruler: the band from `strip_x` to the body.
fn value_strip(strip_x: f32, body: Rect, row: Rect) -> Rect {
    Rect::new(strip_x, row.y, (body.x - strip_x).max(0.0), row.h)
}

/// Frame count of the interleaved samples (a trailing partial frame ignored).
fn frames_of(p: &PlotParams) -> usize {
    p.samples.len() / p.channels.max(1)
}

/// The signal view's value range: each side explicit when given, auto-fitted
/// to the data otherwise (with a little headroom), and always non-degenerate.
pub(crate) fn value_range(p: &PlotParams) -> (f32, f32) {
    fit(
        trace::extent(&Trace::samples(p.samples, p.channels)),
        p.min,
        p.max,
    )
}

/// **A value range fitted to what the samples reach**: each side `min`/`max`
/// when given, else the `extent` widened by a little headroom; `[-1, 1]` for
/// samples that reach nothing, and never empty. The one fit every trace over
/// values reads, still or navigable.
pub(crate) fn fit(extent: Option<(f32, f32)>, min: Option<f32>, max: Option<f32>) -> (f32, f32) {
    let (dlo, dhi) = extent.unwrap_or((-1.0, 1.0));
    let margin = ((dhi - dlo) * AUTO_MARGIN).max(f32::MIN_POSITIVE);
    let lo = min.unwrap_or(dlo - margin);
    let hi = max.unwrap_or(dhi + margin);
    if hi > lo {
        (lo, hi)
    } else {
        (lo - 1.0, lo + 1.0)
    }
}

/// The x-axis time unit: sample counts unless the ruler asks for clock time
/// and a rate is known (`Beats` has no grid here and reads as samples).
fn x_unit(p: &PlotParams) -> TimeUnit<'static> {
    if p.ruler == Ruler::Time && p.sample_rate > 0.0 {
        TimeUnit::Seconds
    } else {
        TimeUnit::Samples
    }
}

/// Draws a plot into `mesh`: the label strip, the framed field, the rulers and
/// the view's traces (stacked one channel per row, or overlaid when asked).
pub fn draw(d: &mut Draw, rect: Rect, p: &PlotParams) {
    meters::label_strip(d, p.label, rect);
    let (mesh, m, theme) = d.parts();
    let g = geometry(rect, p, m);
    if g.body.w <= 0.0 || g.body.h <= 0.0 {
        return;
    }
    mesh.rect(g.body, theme.track);
    mesh.border(g.body, m.divider_w, theme.frame_plot);
    for row in 1..g.channels {
        let r = channel_rect(g.body, g.channels, row);
        mesh.rect(Rect::new(r.x, r.y, r.w, m.divider_w), theme.channel_divider);
    }
    match p.view {
        PlotView::Signal => draw_signal(&mut Draw::new(mesh, m, theme), &g, p),
        PlotView::Spectrum => draw_spectrum(&mut Draw::new(mesh, m, theme), &g, p),
    }
}

fn draw_signal(d: &mut Draw, g: &Geom, p: &PlotParams) {
    let (mesh, m, theme) = d.parts();
    let channels = p.channels.max(1);
    let n = frames_of(p);
    let (lo, hi) = value_range(p);
    if let Some(strip) = g.x_strip {
        let time = ruler::Scale::Time {
            rate: p.sample_rate,
            unit: x_unit(p),
            empty: false,
        };
        ruler::Ruler::new(time, RulerDir::Up).draw(
            &mut Draw::new(mesh, m, theme),
            strip,
            strip,
            (0.0, n as f64),
            ruler::Shared::default(),
        );
    }
    for ch in 0..channels {
        let row = channel_rect(g.body, g.channels, if p.overlay { 0 } else { ch });
        if ch == 0 || !p.overlay {
            if let Some(strip_x) = g.strip_x {
                // a row of a stack rules the edge it shares once
                let stacked = if p.overlay { 1 } else { g.channels };
                value_ruler(lo, hi).draw(
                    &mut Draw::new(mesh, m, theme),
                    value_strip(strip_x, g.body, row),
                    row,
                    (0.0, 1.0),
                    ruler::Shared::of(if p.overlay { 0 } else { ch }, stacked),
                );
            }
            // A zero baseline, when 0 is within the displayed range -- the same
            // rule the columns are filled to.
            if let Some(b) = crate::waveform::baseline_of(lo, hi) {
                let y = row.y + row.h * (1.0 - fraction(b, lo, hi));
                mesh.line([row.x, y], [row.x + row.w, y], m.divider_w, theme.baseline);
            }
        }
        if n < 2 {
            continue;
        }
        // The whole sequence over the row's width, through the one column
        // source every signal view reads: a polyline while samples are wider
        // than a couple of pixels, the min/max envelope once they are not.
        let span = (n - 1) as f64;
        // One picture per measure, into one field: the envelope first and the
        // level body inside it.
        let layers = super::layers::drawn_over(p.layers, p.values);
        let measures = layers.measures();
        for (measure, alpha) in layers.drawn_measures() {
            let peak = trace::draw_channel(
                mesh,
                row,
                &Trace::samples(p.samples, channels),
                ch,
                |x| (x - row.x) as f64 / row.w.max(1.0) as f64 * span,
                |s| row.x + (s / span) as f32 * row.w,
                |v| row.y + row.h * (1.0 - fraction(v, lo, hi)),
                TraceStyle::new(
                    clausters_gui_draw::theme::with_alpha(
                        trace::measure_color(theme, measure, theme.series(ch)),
                        alpha,
                    ),
                    m.trace_w,
                )
                .with_dots(m.point_radius)
                .with_measure(measure)
                .with_layers(measures)
                .with_overs(trace::over_ink(theme, p.values))
                .with_rate(p.sample_rate)
                .with_written(p.written),
            );
            if let Some(peak) = peak {
                trace::over_caption(
                    mesh,
                    row,
                    peak,
                    theme.meter_clip,
                    m.caption_scale,
                    None,
                    m.trace_w,
                );
            }
        }
    }
}

fn draw_spectrum(d: &mut Draw, g: &Geom, p: &PlotParams) {
    let (mesh, m, theme) = d.parts();
    let Some(spec) = p.spectrum else {
        return;
    };
    // The FFT size and active scale, named over the view (the live views'
    // corner slot); the size pads to 4 digits so the text never moves.
    let tag = format!("{:>4} {}", spec.fft_size, ruler::scale_tag(p.freq_scale));
    crate::host::graphics::corner_text(&mut Draw::new(mesh, m, theme), &tag, g.body);
    let nyquist = spec.nyquist.max(1.0);
    let f_lo = ruler::axis_floor(p.freq_scale, f64::from(p.tuning), nyquist);
    if let Some(strip) = g.x_strip {
        let hertz = ruler::Scale::Hertz {
            nyquist,
            scale: p.freq_scale,
            f_lo,
        };
        ruler::Ruler::new(hertz, RulerDir::Up).draw(
            &mut Draw::new(mesh, m, theme),
            strip,
            strip,
            p.x_view,
            ruler::Shared::default(),
        );
    }
    let (alo, ahi) = db_axis(p);
    let (dlo, dhi) = super::spectrum::db_shown((alo, ahi), p.y_view);
    for (ch, curve) in spec.curves.iter().enumerate() {
        if curve.is_empty() {
            continue;
        }
        let row = channel_rect(
            g.body,
            g.channels,
            if p.overlay { 0 } else { ch % g.channels },
        );
        if (ch == 0 || !p.overlay)
            && let Some(strip_x) = g.strip_x
        {
            // a row of a stack rules the edge it shares once
            let (index, stacked) = if p.overlay {
                (0, 1)
            } else {
                (ch % g.channels, g.channels)
            };
            value_ruler(alo, ahi).draw(
                &mut Draw::new(mesh, m, theme),
                value_strip(strip_x, g.body, row),
                row,
                p.y_view,
                ruler::Shared::of(index, stacked),
            );
        }
        let color = theme.series(ch);
        let columns = row.w.max(1.0) as usize;
        let bin_at = |c: f64| bin_at_column(c, columns, spec, p.freq_scale, f_lo, p.x_view);
        let y_at = |db: f32| row.y + row.h * (1.0 - fraction(db, dlo, dhi));
        super::spectrum::polyline(
            mesh,
            &row,
            columns,
            &bin_at,
            &y_at,
            curve,
            color,
            m.trace_w,
            m.point_radius,
        );
    }
}

/// The (fractional) bin a spectrum-view pixel column maps to, through the
/// display->Hz geometry shared with the spectrogram and its rulers.
fn bin_at_column(
    c: f64,
    columns: usize,
    spec: &PlotSpectrum,
    scale: FreqScale,
    f_lo: f64,
    x_view: (f64, f64),
) -> f32 {
    let frac = if columns <= 1 {
        0.0
    } else {
        c / (columns - 1) as f64
    };
    let hz = ruler::display_to_hz(x_view.0 + frac * x_view.1, spec.nyquist, scale, f_lo);
    let n_bins = spec.fft_size / 2;
    ((hz * spec.fft_size as f64 / (spec.nyquist * 2.0)) as f32).clamp(0.0, (n_bins - 1) as f32)
}

/// **What the pointer reads over a plot**: the x/y values it names -- the
/// exact sample (index/time and value) on the signal view, the bin (frequency
/// per the scale, level in dB) on the spectrum view -- which the status bar
/// says, and where the mark of it stands on the trace ([`draw_marker`]).
/// `None` off the body.
pub struct Readout {
    pub text: String,
    /// The row the mark's hairline runs down.
    pub row: Rect,
    /// The point on the trace the dot is drawn at.
    pub at: (f32, f32),
}

/// The plot's [`Readout`] at `cursor`, or `None` off its body.
pub fn readout(rect: Rect, p: &PlotParams, m: &Metrics, cursor: (f64, f64)) -> Option<Readout> {
    let g = geometry(rect, p, m);
    let (cx, cy) = cursor;
    if g.body.w <= 0.0 || g.body.h <= 0.0 || !g.body.contains(cx, cy) {
        return None;
    }
    let frac = ((cx - g.body.x as f64) / g.body.w.max(1.0) as f64).clamp(0.0, 1.0);
    let channel_i = channel_at(g.body, g.channels, cy);
    let row = channel_rect(g.body, g.channels, channel_i);
    Some(match p.view {
        PlotView::Signal => {
            let channels = p.channels.max(1);
            let n = frames_of(p);
            if n == 0 {
                return None;
            }
            let i = ((frac * (n - 1) as f64).round() as usize).min(n - 1);
            let ch = channel_under_cursor(p, &g, channel_i, i, cy);
            let v = p.samples[i * channels + ch];
            let (lo, hi) = value_range(p);
            let x = row.x + row.w * (i as f64 / (n - 1).max(1) as f64) as f32;
            let y = row.y + row.h * (1.0 - fraction(v, lo, hi));
            let pos = match x_unit(p) {
                TimeUnit::Seconds => {
                    let secs_per_px = (n - 1) as f64 / p.sample_rate / g.body.w.max(1.0) as f64;
                    ruler::readout_time(i as f64, p.sample_rate, secs_per_px)
                }
                _ => ruler::readout_samples(i as f64),
            };
            let value = ruler::readout_value(v as f64, (hi - lo) as f64);
            let text = if channels > 1 {
                format!("{pos}  CH{ch} {value}")
            } else {
                format!("{pos}  {value}")
            };
            Readout {
                text,
                row,
                at: (x, y),
            }
        }
        PlotView::Spectrum => {
            let spec = p.spectrum?;
            let nyquist = spec.nyquist.max(1.0);
            let f_lo = ruler::axis_floor(p.freq_scale, f64::from(p.tuning), nyquist);
            let hz =
                ruler::display_to_hz(p.x_view.0 + frac * p.x_view.1, nyquist, p.freq_scale, f_lo);
            let ch = if p.overlay {
                0
            } else {
                channel_i.min(spec.curves.len().saturating_sub(1))
            };
            let curve = match spec.curves.get(ch) {
                Some(c) if !c.is_empty() => c,
                _ => return None,
            };
            let bin = ((hz * spec.fft_size as f64 / (nyquist * 2.0)).round() as usize)
                .min(curve.len() - 1);
            let db = curve[bin];
            let (dlo, dhi) = super::spectrum::db_shown(db_axis(p), p.y_view);
            let y = row.y + row.h * (1.0 - fraction(db, dlo, dhi));
            // the mark stands on the bin read, at its own frequency
            let bin_hz = bin as f64 * nyquist * 2.0 / spec.fft_size as f64;
            let shown = (ruler::hz_to_display(bin_hz, nyquist, p.freq_scale, f_lo) - p.x_view.0)
                / p.x_view.1.max(f64::MIN_POSITIVE);
            let x = row.x + row.w * shown.clamp(0.0, 1.0) as f32;
            let tag = if spec.curves.len() > 1 {
                format!("CH{ch} ")
            } else {
                String::new()
            };
            Readout {
                text: format!("{} HZ  {tag}{db:.1} DB", bin_hz.round() as i64),
                row,
                at: (x, y),
            }
        }
    })
}

/// Draws the mark of a [`Readout`] into the overlay mesh: a hairline down
/// its row at the pointer and a dot on the trace under it.
pub fn draw_marker(d: &mut Draw, readout: &Readout) {
    hairline_and_dot(d, readout.row, readout.at.0, readout.at.1);
}

/// The channel the readout names: the row's own channel when stacked; with
/// overlaid traces, the channel whose value at sample `i` is nearest the
/// cursor's height.
fn channel_under_cursor(p: &PlotParams, g: &Geom, channel_i: usize, i: usize, cy: f64) -> usize {
    let channels = p.channels.max(1);
    if !p.overlay {
        return channel_i.min(channels - 1);
    }
    let row = channel_rect(g.body, g.channels, 0);
    let (lo, hi) = value_range(p);
    (0..channels)
        .min_by(|&a, &b| {
            let dist = |ch: usize| {
                let v = p.samples[i * channels + ch];
                let y = row.y + row.h * (1.0 - fraction(v, lo, hi));
                (y as f64 - cy).abs()
            };
            dist(a).total_cmp(&dist(b))
        })
        .unwrap_or(0)
}

/// The cursor hairline spanning the row, plus a marker dot on the trace.
fn hairline_and_dot(d: &mut Draw, row: Rect, x: f32, y: f32) {
    let (over, _m, theme) = d.parts();
    over.rect(
        Rect::new(x, row.y, 1.0, row.h),
        with_alpha(theme.text, 0.35),
    );
    over.rect(
        Rect::new(x - 2.0, y - 2.0, 5.0, 5.0),
        with_alpha(theme.text, 0.9),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::theme::Theme;

    /// An auto-fitted plot over a small range writes longer labels than one
    /// over `[-1, 1]`, and its y strip stays the role's width all the same:
    /// the labels shrink to fit it, so the field never moves.
    #[test]
    fn an_auto_fitted_plots_value_strip_keeps_its_width() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 400.0, 300.0);
        let wide: Vec<f32> = vec![-1.0, 1.0, 0.0, -0.5];
        let small: Vec<f32> = wide.iter().map(|v| v * 0.0625).collect();

        let g_wide = geometry(rect, &params(&wide, 1), &m);
        let mut bare = params(&wide, 1);
        bare.ruler_y = false;
        let g_bare = geometry(rect, &bare, &m);
        assert_eq!(
            g_wide.body.x - g_bare.body.x,
            m.ruler_w,
            "an ordinary range reserves the role and nothing more"
        );

        let g_small = geometry(rect, &params(&small, 1), &m);
        assert_eq!(
            g_small.body.x, g_wide.body.x,
            "longer labels shrink into the strip; the field never moves"
        );
    }

    /// The default stack, borrowed for as long as a test needs it.
    fn plain() -> &'static crate::host::graphics::signal::layers::Stack {
        static STACK: std::sync::LazyLock<crate::host::graphics::signal::layers::Stack> =
            std::sync::LazyLock::new(Default::default);
        &STACK
    }

    fn params<'a>(samples: &'a [f32], channels: usize) -> PlotParams<'a> {
        PlotParams {
            samples,
            channels,
            view: PlotView::Signal,
            overlay: false,
            sample_rate: 0.0,
            min: None,
            max: None,
            ruler: Ruler::Samples,
            ruler_y: true,
            spectrum: None,
            db_floor: None,
            db_ceil: None,
            freq_scale: FreqScale::Log,
            tuning: 440.0,
            x_view: (0.0, 1.0),
            y_view: (0.0, 1.0),
            label: None,
            layers: plain(),
            values: false,
            written: None,
        }
    }

    #[test]
    fn a_polyline_is_drawn_for_a_short_signal() {
        let mut m = Mesh::new();
        let samples = [0.0, 0.5, -0.5, 1.0, -1.0];
        let mut p = params(&samples, 1);
        p.min = Some(-1.0);
        p.max = Some(1.0);
        p.label = Some("sig");
        draw(
            &mut Draw::new(&mut m, &Metrics::default(), &Theme::default()),
            Rect::new(0.0, 0.0, 300.0, 150.0),
            &p,
        );
        assert!(!m.is_empty(), "a short signal draws a polyline");
    }

    /// **A layer's alpha is its own, and the order is the one that was
    /// written.** Two layers at two weights: the vertices come out in the
    /// stack's order, each run at the weight its layer states -- which is what
    /// makes reading one picture through another a property of the stack
    /// rather than of the widget's `opacity`.
    #[test]
    fn each_layer_is_drawn_at_its_own_weight_in_the_order_it_was_written() {
        let samples: Vec<f32> = (0..4000).map(|i| (i as f32 * 0.05).sin()).collect();
        let stack = crate::host::graphics::signal::layers::Stack::parse(&serde_json::json!([
            {"draw": "rms", "alpha": 0.25},
            {"draw": "peak", "alpha": 0.75},
        ]))
        .unwrap();
        let mut m = Mesh::new();
        let mut p = params(&samples, 1);
        p.min = Some(-1.0);
        p.max = Some(1.0);
        p.layers = &stack;
        draw(
            &mut Draw::new(&mut m, &Metrics::default(), &Theme::default()),
            Rect::new(0.0, 0.0, 300.0, 150.0),
            &p,
        );
        // Each measure's ink has a weight of its own in the theme, so what a
        // layer's alpha does is *scale* it: the run is found by its role's
        // alpha times the layer's.
        let th = Theme::default();
        let body = th.trace_body[3] * 0.25;
        let envelope = th.series(0)[3] * 0.75;
        let alphas: Vec<f32> = m.alphas().collect();
        let first = alphas
            .iter()
            .position(|a| (*a - body).abs() < 1e-3)
            .expect("the level is drawn at the weight it asked for");
        let second = alphas
            .iter()
            .position(|a| (*a - envelope).abs() < 1e-3)
            .expect("and so is the envelope");
        assert!(
            first < second,
            "the level was written first, so it is drawn under the envelope"
        );
    }

    #[test]
    fn a_long_signal_decimates_to_the_width() {
        // Far more samples than pixels: the envelope path, bounded by the width.
        let big: Vec<f32> = (0..100_000).map(|i| (i as f32 * 0.01).sin()).collect();
        let mut m = Mesh::new();
        let mut p = params(&big, 1);
        p.ruler = Ruler::Off;
        p.ruler_y = false;
        draw(
            &mut Draw::new(&mut m, &Metrics::default(), &Theme::default()),
            Rect::new(0.0, 0.0, 100.0, 80.0),
            &p,
        );
        // One bar per column (<= width) for each layer drawn, each a quad (6
        // verts): far below the 100k-sample count -- proof we never resolve
        // finer than the screen.
        let layers = p.layers.layers().len();
        assert!(m.vertex_count() > 0);
        assert!(
            m.vertex_count() < layers as u32 * 100 * 6 + 64,
            "decimated to the pixel width"
        );
    }

    #[test]
    fn fewer_than_two_samples_draws_only_chrome() {
        let one = [0.5];
        let none: [f32; 0] = [];
        let mut m = Mesh::new();
        let mut p = params(&one, 1);
        p.min = Some(0.0);
        p.max = Some(1.0);
        p.ruler = Ruler::Off;
        p.ruler_y = false;
        draw(
            &mut Draw::new(&mut m, &Metrics::default(), &Theme::default()),
            Rect::new(0.0, 0.0, 100.0, 80.0),
            &p,
        );
        let chrome = m.vertex_count();
        let mut m2 = Mesh::new();
        let mut p2 = params(&none, 1);
        p2.min = Some(0.0);
        p2.max = Some(1.0);
        p2.ruler = Ruler::Off;
        p2.ruler_y = false;
        draw(
            &mut Draw::new(&mut m2, &Metrics::default(), &Theme::default()),
            Rect::new(0.0, 0.0, 100.0, 80.0),
            &p2,
        );
        assert_eq!(chrome, m2.vertex_count(), "one sample adds no trace");
    }

    #[test]
    fn stacked_channels_draw_one_row_each() {
        // Two interleaved channels: the stacked draw has a divider and two
        // traces, so it carries more geometry than the same data as mono --
        // the traces compared, with no ruler whose ladder each row lays out
        // to its own height.
        let two: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.1).sin()).collect();
        let bare = |channels| {
            let mut p = params(&two, channels);
            p.ruler_y = false;
            p
        };
        let mut stacked = Mesh::new();
        draw(
            &mut Draw::new(&mut stacked, &Metrics::default(), &Theme::default()),
            Rect::new(0.0, 0.0, 200.0, 160.0),
            &bare(2),
        );
        let mut mono = Mesh::new();
        draw(
            &mut Draw::new(&mut mono, &Metrics::default(), &Theme::default()),
            Rect::new(0.0, 0.0, 200.0, 160.0),
            &bare(1),
        );
        assert!(stacked.vertex_count() > mono.vertex_count());
        // Overlay folds both traces into one row, still drawing both.
        let mut over = Mesh::new();
        let mut p = params(&two, 2);
        p.overlay = true;
        draw(
            &mut Draw::new(&mut over, &Metrics::default(), &Theme::default()),
            Rect::new(0.0, 0.0, 200.0, 160.0),
            &p,
        );
        assert!(over.vertex_count() > 0);
    }

    #[test]
    fn value_range_auto_fits_and_respects_explicit_sides() {
        // An arbitrary (non-normalized) sequence auto-fits with headroom.
        let seq = [40.0f32, 47.0, 60.0, 100.0];
        let p = params(&seq, 1);
        let (lo, hi) = value_range(&p);
        assert!(lo < 40.0 && lo > 35.0, "{lo}");
        assert!(hi > 100.0 && hi < 105.0, "{hi}");
        // An explicit side overrides only that side.
        let mut p2 = params(&seq, 1);
        p2.min = Some(0.0);
        let (lo2, hi2) = value_range(&p2);
        assert_eq!(lo2, 0.0);
        assert_eq!(hi2, hi);
        // A constant signal still yields a drawable range.
        let flat = [5.0f32; 8];
        let (flo, fhi) = value_range(&params(&flat, 1));
        assert!(fhi > flo);
        // Empty data falls back to the bipolar range.
        let none: [f32; 0] = [];
        let (elo, ehi) = value_range(&params(&none, 1));
        assert!(elo < 0.0 && ehi > 0.0);
    }

    /// **A stored spectrum's decibels fit what it measured**: a side nobody
    /// named reaches the analysis' lowest and highest levels, so nothing is
    /// pinned at an edge; a named side is kept.
    #[test]
    fn a_stored_spectrum_fits_its_decibels_to_the_analysis() {
        let spec = PlotSpectrum {
            curves: vec![vec![-120.0, -40.0, -75.0]],
            fft_size: 6,
            nyquist: 24_000.0,
            extent: Some((-120.0, -40.0)),
        };
        let mut p = params(&[], 1);
        p.view = PlotView::Spectrum;
        p.spectrum = Some(&spec);
        let (lo, hi) = db_axis(&p);
        assert!(lo < -120.0 && hi > -40.0, "({lo}, {hi})");
        p.db_ceil = Some(0.0);
        let (lo2, hi2) = db_axis(&p);
        assert_eq!((lo2, hi2), (lo, 0.0));
    }

    #[test]
    fn analyze_peaks_each_channel_at_its_own_tone() {
        // Channel 0 at 1 kHz, channel 1 at 6 kHz, 48 kHz, FFT 1024.
        let sr = 48_000.0f32;
        let n = 8192;
        let mut interleaved = Vec::with_capacity(n * 2);
        for i in 0..n {
            let t = i as f32 / sr;
            interleaved.push((std::f32::consts::TAU * 1000.0 * t).sin());
            interleaved.push((std::f32::consts::TAU * 6000.0 * t).sin());
        }
        let spec = analyze(&interleaved, 2, 1024, sr as f64);
        assert_eq!(spec.curves.len(), 2);
        assert_eq!(spec.nyquist, 24_000.0);
        for (ch, freq) in [(0usize, 1000.0f32), (1, 6000.0)] {
            let peak = spec.curves[ch]
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(b, _)| b)
                .unwrap();
            let expected = (freq * 1024.0 / sr).round() as i32;
            assert!(
                (peak as i32 - expected).abs() <= 1,
                "ch{ch}: peak at bin {peak}, expected ~{expected}"
            );
            // Full-scale sine ~0 dB at its bin (coherent-gain normalization).
            assert!(spec.curves[ch][expected as usize] > -6.0);
        }
    }

    #[test]
    fn spectrum_view_draws_curves_and_rulers() {
        let sr = 48_000.0;
        let sig: Vec<f32> = (0..4096)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let spec = analyze(&sig, 1, 1024, sr);
        let mut p = params(&sig, 1);
        p.view = PlotView::Spectrum;
        p.spectrum = Some(&spec);
        p.sample_rate = sr;
        let mut m = Mesh::new();
        draw(
            &mut Draw::new(&mut m, &Metrics::default(), &Theme::default()),
            Rect::new(0.0, 0.0, 400.0, 200.0),
            &p,
        );
        assert!(!m.is_empty(), "the spectrum view draws");
        // Without the analysis, only the chrome draws.
        let mut p2 = params(&sig, 1);
        p2.view = PlotView::Spectrum;
        let mut m2 = Mesh::new();
        draw(
            &mut Draw::new(&mut m2, &Metrics::default(), &Theme::default()),
            Rect::new(0.0, 0.0, 400.0, 200.0),
            &p2,
        );
        assert!(m2.vertex_count() < m.vertex_count());
    }

    #[test]
    fn spectrum_geometry_follows_the_freq_scale() {
        // A live freq_scale change must move the drawn curve and ruler: the
        // same analysis drawn under each scale yields different geometry.
        let sr = 48_000.0;
        let sig: Vec<f32> = (0..8192)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let spec = analyze(&sig, 1, 1024, sr);
        let mesh_for = |scale: FreqScale| {
            let mut p = params(&sig, 1);
            p.view = PlotView::Spectrum;
            p.spectrum = Some(&spec);
            p.sample_rate = sr;
            p.freq_scale = scale;
            let mut m = Mesh::new();
            draw(
                &mut Draw::new(&mut m, &Metrics::default(), &Theme::default()),
                Rect::new(0.0, 0.0, 400.0, 200.0),
                &p,
            );
            m.positions().collect::<Vec<_>>()
        };
        let lin = mesh_for(FreqScale::Linear);
        let mel = mesh_for(FreqScale::Mel);
        let log = mesh_for(FreqScale::Log);
        assert_ne!(lin, mel, "linear vs mel must draw differently");
        assert_ne!(mel, log, "mel vs log must draw differently");
        assert_ne!(lin, log, "linear vs log must draw differently");
    }

    #[test]
    fn readout_draws_only_inside_the_body_and_names_the_sample() {
        let samples: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let p = params(&samples, 1);
        let rect = Rect::new(0.0, 0.0, 400.0, 200.0);
        let m = Metrics::default();
        // Outside the widget: nothing.
        assert!(readout(rect, &p, &m, (1000.0, 1000.0)).is_none());
        // Inside the body: the sample named, and its mark drawn.
        let said = readout(rect, &p, &m, (200.0, 100.0)).expect("a reading in the body");
        assert!(!said.text.is_empty());
        let mut over = Mesh::new();
        draw_marker(&mut Draw::new(&mut over, &m, &Theme::default()), &said);
        assert!(!over.is_empty(), "the mark is drawn on the trace");
    }

    #[test]
    fn plot_view_parses_the_wire_names() {
        assert_eq!(PlotView::parse("signal"), Some(PlotView::Signal));
        assert_eq!(PlotView::parse("spectrum"), Some(PlotView::Spectrum));
        assert_eq!(PlotView::parse("histogram"), None);
        assert_eq!(PlotView::default(), PlotView::Signal);
    }
}
