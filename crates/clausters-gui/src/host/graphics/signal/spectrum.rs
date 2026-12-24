//! The live FFT spectrum (spectroscope): per-frame analysis state and drawing.
//!
//! A `spectrum` widget runs one forward FFT per animation tick over the newest
//! window of a server audio tap and draws the magnitude curve. Like the
//! oscilloscope, the *signal* work is pure and shared by both fronts: the tick
//! feeds a [`SpectrumState`] the raw tap window and the render draws the stored
//! curve, so the browser is pixel-faithful. The whole per-frame analysis -- the
//! Hann window, the FFT and the normalized decibel curve -- comes from
//! `clausters_core::analysis::spectrum` (the same code the spectrogram and a client
//! drawing its own curve read), so every spectrum in the system agrees bin for
//! bin; only what plotting needs is computed here.
//!
//! The analysis keeps two per-bin traces across frames -- an exponential average
//! (raw per-frame FFTs flicker) and an optional decaying peak-hold -- because
//! both are stateful and cheap to carry between ticks. The drawing maps them to
//! the screen through a linear/log/mel/bark frequency axis (the [`FreqScale`]
//! geometry the spectrogram and its rulers share) the way a waveform maps its
//! samples ([`polyline`]): every bin is drawn, a column that holds several as
//! the span from the lowest to the highest of them, and bins wider apart than a
//! pixel at their own frequency, dotted once they are far enough apart to be
//! told apart -- never finer than the screen, and nothing measured left out.

use clausters_core::analysis::spectrum as analysis;
use clausters_core::dsp::window::Window;

use crate::spectrogram::FreqScale;

use crate::host::graphics::controls::body_rect;
use crate::host::graphics::meters::{self, fraction};
use crate::host::ruler;
use crate::host::values::RulerDir;
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Color;

/// The dB reference the magnitudes are floored at internally: the core's, so
/// the analysis agrees with the spectrogram before the display dB window is
/// applied.
const REF_FLOOR: f32 = analysis::REF_FLOOR;
/// Sample rate assumed before the server publishes one (the browser has no
/// segment to read it from), matching the oscilloscope's fallback.
const FALLBACK_SR: f64 = 48_000.0;
/// Peak-hold decay per tick (~30 fps), so a peak fades over roughly a second.
const PEAK_DECAY_DB: f32 = 0.6;

/// Persistent per-widget spectrum state, carried across animation ticks. Holds
/// the smoothed and peak-hold dB curves (one entry per bin) the render draws,
/// plus the scratch buffers the FFT reuses so a tick never allocates.
///
/// `Clone` because it lives in the element that reads it and a widget tree is
/// cloned (a def is rebuilt by replacement); the scratch buffers come along,
/// which is a copy of a few kilobytes at a mutation point and never per frame.
#[derive(Clone)]
pub struct SpectrumState {
    fft_size: usize,
    hann: Vec<f32>,
    win_gain: f32,
    windowed: Vec<f32>,
    /// This tick's raw curve in dB per bin, before the smoothing below.
    frame_db: Vec<f32>,
    /// Exponentially-smoothed magnitude in dB per bin (`fft_size / 2` entries).
    pub avg_db: Vec<f32>,
    /// Decaying peak-hold in dB per bin.
    pub peak_db: Vec<f32>,
    initialized: bool,
}

impl SpectrumState {
    /// A fresh state for `fft_size` (a supported power of two), its curves at the
    /// floor so the first frames rise into view.
    pub fn new(fft_size: usize) -> Self {
        let n_bins = fft_size / 2;
        let mut hann = vec![0.0f32; fft_size];
        Window::Hann.fill(&mut hann);
        // Coherent gain (matching the spectrogram) so a full-scale sine reads
        // ~0 dB regardless of window size.
        let win_gain = analysis::coherent_gain(&hann);
        Self {
            fft_size,
            hann,
            win_gain,
            windowed: vec![0.0; fft_size],
            frame_db: vec![0.0; n_bins],
            avg_db: vec![REF_FLOOR; n_bins],
            peak_db: vec![REF_FLOOR; n_bins],
            initialized: false,
        }
    }

    /// Rebuilds for a new `fft_size` if it changed (a live `/gui_set fft_size`).
    pub fn ensure_size(&mut self, fft_size: usize) {
        if fft_size != self.fft_size {
            *self = Self::new(fft_size);
        }
    }

    /// How many raw samples one update needs (a full FFT window).
    pub fn window_len(&self) -> usize {
        self.fft_size
    }

    /// Folds one newest tap window (`raw.len() == fft_size`) into the smoothed
    /// and peak-hold curves. `averaging` in `[0, 1)` weights the previous frame
    /// (0 = instant, ->1 = very smooth); `peak_hold` advances the decaying peak.
    pub fn update(&mut self, raw: &[f32], averaging: f32, peak_hold: bool) {
        if !analysis::magnitudes_db_into(
            raw,
            &self.hann,
            self.win_gain,
            &mut self.windowed,
            &mut self.frame_db,
        ) {
            return;
        }
        let a = averaging.clamp(0.0, 0.99);
        for b in 0..self.frame_db.len() {
            let db = self.frame_db[b];
            self.avg_db[b] = if self.initialized {
                a * self.avg_db[b] + (1.0 - a) * db
            } else {
                db
            };
            if peak_hold {
                self.peak_db[b] = (self.peak_db[b] - PEAK_DECAY_DB).max(self.avg_db[b]);
            } else {
                self.peak_db[b] = self.avg_db[b];
            }
        }
        self.initialized = true;
    }
}

/// The display parameters of one spectrum draw.
pub(crate) struct SpectrumParams<'a> {
    pub sample_rate: f64,
    pub fft_size: usize,
    pub db_floor: f32,
    pub db_ceil: f32,
    pub freq_scale: FreqScale,
    /// The reference tuning a note axis is laid out at.
    pub tuning: f32,
    pub peak_hold: bool,
    pub ruler: bool,
    pub ruler_y: bool,
    /// The visible slice of the frequency display axis, normalized (`0, 1` =
    /// the whole axis): a navigable spectrum's own x window
    /// ([`EditorProps::x_view`](crate::host::widget::EditorProps::x_view)).
    pub x_view: (f64, f64),
    /// The visible slice of the decibel axis `[db_floor, db_ceil]`,
    /// normalized from its floor: the element's vertical window
    /// ([`EditorProps::y_view`](crate::host::widget::EditorProps::y_view)).
    pub y_view: (f64, f64),
    pub label: Option<&'a str>,
    /// **The gain the value strip rules up to**, both ways from zero, for a
    /// spectrum under an equalizer's bands: the axis a hand sets, with the
    /// curve quieter behind it.
    pub gains: Option<f32>,
}

/// **The decibels a spectrum shows**: the vertical window `y_view`, normalized
/// from the floor of the axis `[lo, hi]`, in decibels. One function, because
/// the curve, the ruler and the reading under the pointer must not disagree
/// about where a decibel sits.
pub(crate) fn db_shown((lo, hi): (f32, f32), (start, len): (f64, f64)) -> (f32, f32) {
    let hi = hi.max(lo + 1.0);
    let span = f64::from(hi - lo);
    let from = f64::from(lo) + start * span;
    (from as f32, (from + len * span) as f32)
}

/// The three regions of a spectrum's rectangle: the field the curve is drawn
/// in, the x-position the dB strip starts at (when it has one) and the
/// frequency strip under the body (when it has one).
///
/// Resolved here, once, because the gesture side needs the same body the
/// renderer drew through: a zoom anchored anywhere else than where the reader
/// sees the frequency would be anchored at the wrong hertz.
pub(crate) struct SpectrumRegions {
    pub body: Rect,
    pub strip_y_x: Option<f32>,
    pub strip_x: Option<Rect>,
}

/// **The absolute frequency geometry a spectrum's axis is placed by**: Nyquist,
/// and the normalized floor the log axis starts at. One function, because the
/// curve, the ruler and the gesture must not disagree about where a hertz sits;
/// an unknown rate falls back to 48 kHz so the axis is still drawable.
pub(crate) fn axis_geometry(sample_rate: f64, scale: FreqScale, tuning: f32) -> (f64, f64) {
    let sr = if sample_rate > 0.0 {
        sample_rate
    } else {
        FALLBACK_SR
    };
    let nyquist = sr * 0.5;
    (
        nyquist,
        ruler::axis_floor(scale, f64::from(tuning), nyquist),
    )
}

/// The fewest analysis bins a navigable frequency axis will show across its
/// whole body. Below this the curve stops being a measurement and becomes the
/// interpolation between two neighbouring bins -- a straight line that no longer
/// answers to the signal, which is all a zoom past the analysis gives.
const MIN_VISIBLE_BINS: f64 = 4.0;

/// **The narrowest window a frequency axis may be zoomed to**, in display
/// coordinates, at a window starting at `start`.
///
/// A display axis has no natural floor of its own -- the normalized `Axis` uses
/// a fraction of its extent, which is a number about the *screen* -- but a
/// spectrum's axis is over a measured domain, and that domain has a resolution:
/// one FFT bin, `sample_rate / fft_size` hertz wide. So the floor is the
/// display width of [`MIN_VISIBLE_BINS`] of them, measured through the very
/// mapping the curve and the ruler are drawn with. It is not a constant because
/// a bin is not one on a log (or mel, or bark) axis: at 500 Hz it is a
/// twentieth of the visible axis, near Nyquist a thousandth, so a fixed floor
/// is both far too coarse at the top and far too fine at the bottom.
///
/// `start` is read as the display coordinate it is, **clamped onto the axis**.
/// A pan hands over a window that begins off the axis -- that is what dragging
/// past the edge means, and the write clamps it a step later -- and measuring
/// the bins forward from there would charge the overshoot to the floor: the
/// window would be widened by however far the drag had gone, and the next step
/// of the same drag reads that wider window and goes further still, until the
/// picture has rushed out to the whole axis under a pan that asked to move
/// sideways.
pub(crate) fn min_display_span(
    fft_size: usize,
    sample_rate: f64,
    scale: FreqScale,
    f_lo_norm: f64,
    start: f64,
) -> f64 {
    let nyquist = sample_rate * 0.5;
    if nyquist <= 0.0 || fft_size == 0 {
        return crate::viewport::MIN_SPAN;
    }
    let start = start.clamp(0.0, 1.0);
    let bin_hz = sample_rate / fft_size as f64;
    let lo = ruler::display_to_hz(start, nyquist, scale, f_lo_norm);
    let hi = (lo + MIN_VISIBLE_BINS * bin_hz).min(nyquist);
    let span = ruler::hz_to_display(hi, nyquist, scale, f_lo_norm) - start;
    // A window pressed against the top of the axis has nowhere forward to
    // measure; the smallest span anywhere on the axis is the one at Nyquist,
    // so fall back to measuring the last bins backwards from there.
    if span > 0.0 {
        span.min(1.0)
    } else {
        let back = (nyquist - MIN_VISIBLE_BINS * bin_hz).max(bin_hz);
        (1.0 - ruler::hz_to_display(back, nyquist, scale, f_lo_norm)).clamp(1e-9, 1.0)
    }
}

/// Splits a spectrum's rectangle into [`SpectrumRegions`], reserving a strip
/// per ruler that is on and fits.
pub(crate) fn regions(
    rect: Rect,
    label: bool,
    ruler: bool,
    ruler_y: bool,
    db_window: (f32, f32),
    m: &clausters_gui_draw::metrics::Metrics,
) -> SpectrumRegions {
    let mut body = body_rect(rect, label, m);
    // The x strip takes height and the y strip takes width, so the two are
    // independent; both are the roles' sizes.
    let takes_x = ruler && body.h > m.ruler_h * 2.0;
    let (db_floor, db_ceil) = db_window;
    let want_w = db_ruler(db_floor, db_ceil).thickness(m);
    let strip_y_x = (ruler_y && body.w > want_w * 2.0).then(|| {
        let x = body.x;
        body.x += want_w;
        body.w -= want_w;
        x
    });
    let strip_x = takes_x.then(|| {
        body.h -= m.ruler_h;
        Rect::new(body.x, body.y + body.h, body.w, m.ruler_h)
    });
    SpectrumRegions {
        body,
        strip_y_x,
        strip_x,
    }
}

/// **A spectrum's decibel ruler** over `[db_floor, db_ceil]`, left of its
/// field: a plain value axis, since the spectrum's decibels are linear on it.
fn db_ruler(db_floor: f32, db_ceil: f32) -> ruler::Ruler<'static> {
    ruler::Ruler::new(
        ruler::Scale::Value {
            lo: db_floor as f64,
            hi: db_ceil as f64,
        },
        RulerDir::Right,
    )
}

/// Draws a spectrum: a framed field with one smoothed magnitude polyline per
/// channel state (color-coded when there is more than one; a fainter peak
/// trace over each when `peak_hold`), one point per pixel column mapped
/// through the `freq_scale` frequency axis and the `[db_floor, db_ceil]`
/// vertical window. `ruler` is the x strip in hertz on the active scale
/// (shared with the spectrogram's rulers), `ruler_y` the dB strip.
/// `sample_rate` places the frequency axis (48 kHz assumed when unknown).
pub(crate) fn draw_spectrum(
    d: &mut Draw,
    rect: Rect,
    states: &[SpectrumState],
    p: &SpectrumParams,
) {
    meters::label_strip(d, p.label, rect);
    let (mesh, m, theme) = d.parts();
    let SpectrumRegions {
        body,
        strip_y_x: strip_x,
        strip_x: x_strip,
    } = regions(
        rect,
        p.label.is_some(),
        p.ruler,
        p.ruler_y,
        (p.db_floor, p.db_ceil),
        m,
    );
    if body.w <= 0.0 || body.h <= 0.0 {
        return;
    }
    mesh.rect(body, theme.field);
    mesh.border(body, m.divider_w, theme.accent);
    // The FFT size and active scale, named over the view (the scope's
    // lock/free corner): log/mel/bark are not tellable apart from the tick
    // spacing at a glance. The size pads to 4 digits so the text never moves.
    // Under an equalizer's bands the corner is the curve's, as the dots are its
    // points'.
    if p.gains.is_none() {
        let tag = format!("{:>4} {}", p.fft_size, ruler::scale_tag(p.freq_scale));
        crate::host::graphics::corner_text(&mut Draw::new(mesh, m, theme), &tag, body);
    }

    let (nyquist, f_lo_norm) = axis_geometry(p.sample_rate, p.freq_scale, p.tuning);
    let (nyquist, sr) = (nyquist as f32, nyquist as f32 * 2.0);
    let (x0, x_len) = p.x_view;
    if let Some(strip) = x_strip {
        let hertz = ruler::Scale::Hertz {
            nyquist: nyquist as f64,
            scale: p.freq_scale,
            f_lo: f_lo_norm,
        };
        ruler::Ruler::new(hertz, RulerDir::Up).draw(
            &mut Draw::new(mesh, m, theme),
            strip,
            strip,
            (x0, x_len),
            ruler::Shared::default(),
        );
    }
    if let Some(strip_x) = strip_x {
        let (ruler, window) = match p.gains {
            Some(range) => (db_ruler(-range, range), (0.0, 1.0)),
            None => (
                db_ruler(p.db_floor, p.db_ceil.max(p.db_floor + 1.0)),
                p.y_view,
            ),
        };
        ruler.draw(
            &mut Draw::new(mesh, m, theme),
            Rect::new(strip_x, body.y, body.x - strip_x, body.h),
            body,
            window,
            ruler::Shared::default(),
        );
    }
    let columns = body.w.max(1.0) as usize;
    let (dlo, dhi) = db_shown((p.db_floor, p.db_ceil), p.y_view);
    let y_at = |db: f32| body.y + body.h * (1.0 - fraction(db, dlo, dhi));
    for (ch, state) in states.iter().enumerate() {
        let n_bins = state.avg_db.len();
        if n_bins == 0 {
            continue;
        }
        // The bin (fractional) a screen column maps to, through the display->Hz
        // geometry shared with the spectrogram and its rulers -- the column's
        // position across the *visible window* of the axis, which is the one
        // remapping a navigable frequency axis costs the drawing.
        let bin_at = |c: f64| -> f32 {
            let frac = if columns <= 1 {
                0.0
            } else {
                c / (columns - 1) as f64
            };
            let d = x0 + frac * x_len;
            let hz = ruler::display_to_hz(d, nyquist as f64, p.freq_scale, f_lo_norm) as f32;
            (hz * state.fft_size as f32 / sr).clamp(0.0, (n_bins - 1) as f32)
        };
        let color = if states.len() > 1 {
            theme.series(ch)
        } else {
            theme.trace
        };
        let color = match p.gains {
            Some(_) => [color[0], color[1], color[2], 0.4],
            None => color,
        };
        if p.peak_hold {
            let faint = [color[0], color[1], color[2], 0.55];
            polyline(
                mesh,
                &body,
                columns,
                &bin_at,
                &y_at,
                &state.peak_db,
                faint,
                m.divider_w,
                0.0,
            );
        }
        polyline(
            mesh,
            &body,
            columns,
            &bin_at,
            &y_at,
            &state.avg_db,
            color,
            m.trace_w,
            p.gains.map_or(m.point_radius, |_| 0.0),
        );
    }
}

/// **One curve of a per-bin dB array, drawn the way a waveform draws its
/// samples**: every bin reaches the screen, and none is drawn finer than it.
///
/// `bin_at` maps a column position (fractional, `0` = the body's left edge) to
/// the fractional bin under it, through the axis the caller is drawn on. Each
/// column holds the bins between its two half-column edges, so:
///
/// - a column that holds **several** bins is drawn as the span from the lowest
///   to the highest of them, a waveform's peaks over the samples a pixel
///   holds: a narrow peak between two columns is still drawn, where sampling
///   one value per column steps over it;
/// - a column that holds **one** is a vertex at that bin's own frequency, and
///   the line between two of them is the straight line a reader expects
///   between two measurements;
/// - and where the bins stand far enough apart to be told apart, each is
///   **dotted** (`radius`, 0 for none), by the rule a trace dots its samples
///   with ([`super::trace::dots_fit`]).
///
/// The curve starts and ends at the body's edges, read between the two bins
/// either side of each edge.
#[allow(clippy::too_many_arguments)]
pub(crate) fn polyline(
    mesh: &mut Mesh,
    body: &Rect,
    columns: usize,
    bin_at: &impl Fn(f64) -> f32,
    y_at: &impl Fn(f32) -> f32,
    db: &[f32],
    color: Color,
    width: f32,
    radius: f32,
) {
    let n = db.len();
    if n == 0 || columns == 0 {
        return;
    }
    let last = (columns - 1) as f64;
    let read = |bf: f32| -> f32 {
        let bf = bf.clamp(0.0, (n - 1) as f32);
        let b0 = bf.floor() as usize;
        let b1 = (b0 + 1).min(n - 1);
        let t = bf - b0 as f32;
        db[b0] * (1.0 - t) + db[b1] * t
    };
    let point = |x: f64, v: f32| [body.x + x as f32, y_at(v)];
    let mut prev = point(0.0, read(bin_at(0.0)));
    let to = |mesh: &mut Mesh, prev: &mut [f32; 2], p: [f32; 2]| {
        mesh.line(*prev, p, width, color);
        *prev = p;
    };
    for c in 0..columns {
        // The column's edges, clipped to the body: the first and the last
        // column hold only the half of themselves that is inside it.
        let x_lo = (c as f64 - 0.5).clamp(0.0, last);
        let x_hi = (c as f64 + 0.5).clamp(0.0, last);
        let (lo, hi) = (bin_at(x_lo), bin_at(x_hi));
        let first = lo.ceil().max(0.0) as usize;
        // The last column keeps the bin on its right edge, which no column
        // after it would.
        let end = if c + 1 == columns {
            (hi.floor() as usize + 1).min(n)
        } else {
            (hi.ceil().max(0.0) as usize).min(n)
        };
        match end.saturating_sub(first) {
            0 => {}
            1 => {
                let span = f64::from(hi - lo);
                let x = if span > 0.0 {
                    x_lo + f64::from(first as f32 - lo) / span * (x_hi - x_lo)
                } else {
                    c as f64
                };
                let p = point(x, db[first]);
                to(mesh, &mut prev, p);
                let spacing = if span > 0.0 {
                    ((x_hi - x_lo) / span) as f32
                } else {
                    0.0
                };
                if super::trace::dots_fit(spacing, radius) {
                    mesh.disc(p[0], p[1], radius, color);
                }
            }
            _ => {
                let (low, high) = db[first..end]
                    .iter()
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &v| {
                        (a.min(v), b.max(v))
                    });
                let (p_low, p_high) = (point(c as f64, low), point(c as f64, high));
                // the end nearer to where the line comes from first, so the
                // span is one stroke and not a zigzag
                let (a, b) = if (prev[1] - p_high[1]).abs() <= (prev[1] - p_low[1]).abs() {
                    (p_high, p_low)
                } else {
                    (p_low, p_high)
                };
                to(mesh, &mut prev, a);
                to(mesh, &mut prev, b);
            }
        }
    }
    to(mesh, &mut prev, point(last, read(bin_at(last))));
}

#[cfg(test)]
mod tests {

    /// The dB strip is the role's width whatever its window writes: a window
    /// zoomed onto a fraction of a decibel formats decimals, which shrink into
    /// the strip, and the body stays where it was.
    #[test]
    fn the_db_strip_keeps_its_width_whatever_its_window() {
        let m = clausters_gui_draw::metrics::Metrics::default();
        let rect = Rect::new(0.0, 0.0, 400.0, 300.0);
        let plain = regions(rect, false, true, true, (-90.0, 0.0), &m);
        let bare = regions(rect, false, true, false, (-90.0, 0.0), &m);
        assert_eq!(
            plain.body.x - bare.body.x,
            m.ruler_w,
            "an ordinary dB axis reserves the role and nothing more"
        );

        let zoomed = regions(rect, false, true, true, (-0.0625, 0.0625), &m);
        assert_eq!(
            zoomed.body.x, plain.body.x,
            "longer labels shrink into the strip; the field never moves"
        );
        // The x strip below is unaffected in height and follows the body.
        assert_eq!(zoomed.strip_x.unwrap().h, m.ruler_h);
        assert_eq!(zoomed.strip_x.unwrap().x, zoomed.body.x);
    }
    use super::*;

    /// The curve of `db` over a 100-column body 100 px tall ruled -100..0 dB,
    /// its columns spread evenly over `bins` of it from bin 0.
    fn drawn(db: &[f32], bins: f32, radius: f32) -> Mesh {
        let mut mesh = Mesh::new();
        let body = Rect::new(0.0, 0.0, 100.0, 100.0);
        let bin_at = |c: f64| (c / 99.0 * f64::from(bins)) as f32;
        let y_at = |v: f32| 100.0 * (1.0 - fraction(v, -100.0, 0.0));
        polyline(
            &mut mesh, &body, 100, &bin_at, &y_at, db, [1.0; 4], 1.0, radius,
        );
        mesh
    }

    fn top(mesh: &Mesh) -> f32 {
        mesh.positions()
            .map(|(_, y)| y)
            .fold(f32::INFINITY, f32::min)
    }

    /// **More bins than columns, and none is lost**: a narrow peak falls
    /// between the columns a per-column sample reads, and the span of the
    /// column holding it still reaches it -- a waveform's peaks.
    #[test]
    fn a_peak_between_two_columns_is_drawn() {
        let mut db = vec![-100.0f32; 4096];
        // bin 1003 is no column's sample: 99 columns over 4000 bins land on
        // multiples of 40.4
        db[1003] = -10.0;
        let mesh = drawn(&db, 4000.0, 0.0);
        assert!(
            top(&mesh) < 12.0,
            "the peak's level is drawn: {}",
            top(&mesh)
        );
    }

    /// **Fewer bins than columns**: each bin a vertex at its own frequency,
    /// the line between two of them straight, and a dot on each once they
    /// stand far enough apart -- the rule a trace dots its samples by.
    #[test]
    fn bins_wider_than_a_pixel_are_vertices_and_dots() {
        let db: Vec<f32> = (0..16)
            .map(|b| if b == 5 { -20.0 } else { -80.0 })
            .collect();
        let plain = drawn(&db, 10.0, 0.0);
        assert!(
            (top(&plain) - 20.0).abs() < 0.6,
            "the bin's level, exactly: {}",
            top(&plain)
        );
        let dotted = drawn(&db, 10.0, 2.0);
        assert!(
            dotted.vertex_count() > plain.vertex_count(),
            "ten pixels apart, each bin is dotted"
        );
        let dense = drawn(&vec![-50.0; 4096], 4000.0, 2.0);
        let line = drawn(&vec![-50.0; 4096], 4000.0, 0.0);
        assert_eq!(
            dense.vertex_count(),
            line.vertex_count(),
            "bins closer than a pixel are not dotted"
        );
    }

    /// The decibels shown are the vertical window over the axis.
    #[test]
    fn the_db_window_is_a_slice_of_the_axis() {
        assert_eq!(db_shown((-100.0, 0.0), (0.0, 1.0)), (-100.0, 0.0));
        assert_eq!(db_shown((-100.0, 0.0), (0.5, 0.25)), (-50.0, -25.0));
    }

    /// The bin whose smoothed magnitude is largest -- where a pure tone peaks.
    fn peak_bin(state: &SpectrumState) -> usize {
        state
            .avg_db
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .map(|(i, _)| i)
            .unwrap()
    }

    #[test]
    fn a_sine_peaks_at_its_bin() {
        // A 1 kHz sine at 48 kHz over a 1024 FFT peaks at bin 1000*1024/48000 ~ 21.
        let fft_size = 1024;
        let sr = 48_000.0f32;
        let freq = 1000.0f32;
        let raw: Vec<f32> = (0..fft_size)
            .map(|i| (std::f32::consts::TAU * freq * i as f32 / sr).sin())
            .collect();
        let mut state = SpectrumState::new(fft_size);
        state.update(&raw, 0.0, false);
        let expected = (freq * fft_size as f32 / sr).round() as usize;
        assert!(
            (peak_bin(&state) as i32 - expected as i32).abs() <= 1,
            "peak at bin {}, expected ~{expected}",
            peak_bin(&state)
        );
        // A full-scale sine reads near 0 dB at its bin (the coherent-gain
        // normalization), well above the floor.
        assert!(state.avg_db[expected] > -6.0, "full-scale sine ~0 dB");
    }

    #[test]
    fn averaging_smooths_towards_the_new_frame() {
        let fft_size = 256;
        let mut state = SpectrumState::new(fft_size);
        let loud: Vec<f32> = (0..fft_size)
            .map(|i| (std::f32::consts::TAU * i as f32 / 8.0).sin())
            .collect();
        // First frame initializes exactly; a strong average then lags a step.
        state.update(&loud, 0.0, false);
        let bin = peak_bin(&state);
        let first = state.avg_db[bin];
        state.update(&vec![0.0; fft_size], 0.9, false);
        assert!(
            state.avg_db[bin] < first && state.avg_db[bin] > REF_FLOOR + 1.0,
            "silence pulls the average down but not instantly"
        );
    }

    #[test]
    fn peak_hold_decays_but_lags_the_live_curve() {
        let fft_size = 256;
        let mut state = SpectrumState::new(fft_size);
        let loud: Vec<f32> = (0..fft_size)
            .map(|i| (std::f32::consts::TAU * i as f32 / 8.0).sin())
            .collect();
        state.update(&loud, 0.0, true);
        let bin = peak_bin(&state);
        let held = state.peak_db[bin];
        // Silence: the live average drops, the held peak only decays a little.
        state.update(&vec![0.0; fft_size], 0.0, true);
        assert!(
            state.peak_db[bin] > state.avg_db[bin],
            "peak lags below-peak"
        );
        assert!(state.peak_db[bin] < held, "and decays");
        assert!(
            (held - state.peak_db[bin] - PEAK_DECAY_DB).abs() < 1e-3,
            "by one decay step"
        );
    }

    #[test]
    fn ensure_size_rebuilds_only_on_change() {
        let mut state = SpectrumState::new(1024);
        assert_eq!(state.avg_db.len(), 512);
        state.avg_db[0] = -3.0;
        state.ensure_size(1024);
        assert_eq!(state.avg_db[0], -3.0, "same size keeps the state");
        state.ensure_size(2048);
        assert_eq!(state.avg_db.len(), 1024, "new size rebuilds");
        assert_eq!(state.avg_db[0], REF_FLOOR);
    }
}
