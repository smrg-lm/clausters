//! **The loudness layer**: the curve of what a meter would have read along the
//! take, on a scale of its own.
//!
//! Every other measure of a signal is an amplitude and shares the picture's
//! vertical -- a level body sits inside the envelope it is a reading of, the
//! reconstruction passes through the samples it is drawn over. A loudness
//! reading is in LUFS, so this layer measures **a different quantity on the
//! same time axis**, and the three things that follow are the whole of this
//! module: it brings its own scale, it brings its own ruler, and it is read
//! against a target rather than against the samples it crosses.
//!
//! The scale is EBU Tech 3341's, named by its top: `+9` runs from 18 LU under
//! the target to 9 over it, `+18` from 36 under to 18 over, and the document
//! makes `+9` the default. The target is EBU R 128's -23 LUFS unless a script
//! says otherwise, drawn as a line the way a loudness track draws it.
//!
//! **The curve is not measured here.** It is read off the
//! [`Profile`](clausters_core::analysis::loudness::Profile) the element measured at its
//! mutation points, through the one renderer every signal against time is drawn
//! by ([`trace::draw_channel`]) -- with a vertical map in LU instead of the
//! picture's own, which is the only difference between drawing this and drawing
//! a waveform.

use std::sync::Arc;

use crate::host::graphics::signal::trace::{self, Trace, TraceStyle};
use crate::host::ruler;
use crate::viewport::View;
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::rect::Rect;

/// **A live loudness curve**: the readings a streaming meter has taken, with
/// the scale they are read on.
///
/// The stored layer reads its curve out of a profile, which can answer for any
/// point of a take; a live one has no past but the readings it kept, so what it
/// draws is the run of them -- the same drawing over a different memory, which
/// is the whole difference between a view of a file and a view of a bus.
pub(crate) struct LiveCurve {
    /// One run per loudness layer, oldest reading first, with the weight its
    /// layer is drawn at.
    pub readings: Vec<(trace::Measure, f32, Vec<f32>)>,
    /// The view's vertical window, as a normalized `(start, len)` -- see
    /// [`LoudnessParams::y`].
    pub y: (f64, f64),
    /// The scale's bounds in LUFS, bottom first.
    pub domain: (f32, f32),
    /// The target line, in LUFS.
    pub target: f64,
    /// Whether the layer draws its own LU ruler.
    pub ruler: bool,
}

/// Draws a live curve over `body`: the readings end to end, the way every live
/// view draws its window.
pub(crate) fn draw_live(d: &mut Draw, body: Rect, curve: &LiveCurve) {
    let (lo, hi) = curve.domain;
    if hi <= lo || body.w <= 0.0 || body.h <= 0.0 {
        return;
    }
    let y_at = window_map(body, (lo, hi), curve.y);
    let target_y = y_at(curve.target as f32);
    if target_y >= body.y && target_y <= body.y + body.h {
        let (mesh, m, theme) = d.parts();
        mesh.rect(
            Rect::new(body.x, target_y, body.w, m.divider_w),
            theme.trace_guide,
        );
    }
    for (measure, alpha, readings) in &curve.readings {
        if readings.len() < 2 {
            continue;
        }
        let span = (readings.len() - 1) as f64;
        let (mesh, m, theme) = d.parts();
        trace::draw_channel(
            mesh,
            body,
            &Trace::samples(readings, 1),
            0,
            |x| (x - body.x) as f64 / body.w.max(1.0) as f64 * span,
            |s| body.x + (s / span) as f32 * body.w,
            y_at,
            TraceStyle::new(
                clausters_gui_draw::theme::with_alpha(
                    trace::measure_color(theme, *measure, theme.trace),
                    *alpha,
                ),
                m.trace_w,
            )
            // A reading is not a sample and is not marked as one: what is
            // drawn is the meter's own line.
            .with_measure(trace::Measure::Peak),
        );
    }
    if curve.ruler {
        lu_ruler(d, body, (lo, hi), curve.target, curve.y);
    }
}

/// What one loudness layer is drawn from.
pub(crate) struct LoudnessParams<'a> {
    /// The curve and the scale, as the element stated them.
    pub layer: &'a LoudnessFrame,
    /// **The view's whole stack** -- the loudness layers in it are what this
    /// draws, one curve each, at the weight each of them states.
    pub layers: &'a super::layers::Stack,
    /// Whether the read-out's span is a selection, which is the one thing the
    /// numbers have to say about themselves.
    pub selection: bool,
    /// **The view's vertical window**, as a normalized `(start, len)` -- the
    /// same one the picture under this layer is drawn through.
    ///
    /// The layer measures its own quantity, but it is drawn in the *box* the
    /// view gives it, and the box is what the vertical gesture zooms. So the
    /// scale normalizes into that box and the window slices it, exactly as the
    /// amplitude domain does: zooming the axis magnifies the LU scale with
    /// everything else, and the ruler's numbers follow. A layer pinned while
    /// the picture under it moved would read as a drawing that came loose.
    pub y: (f64, f64),
}

/// Draws the layer's picture over `body`, on the time window `nav`: the
/// target line and the curves. Its ruler and its numbers are text standing
/// over the picture and are [`annotate`]'s, so a box that reads its take
/// backwards turns the curve with the samples and leaves them reading
/// forwards where they stand.
pub(crate) fn draw(d: &mut Draw, body: Rect, nav: &View, p: &LoudnessParams) {
    let drawn: Vec<(trace::Measure, f32)> = p
        .layers
        .drawn_measures()
        .filter(|(m, _)| m.is_loudness())
        .collect();
    if drawn.is_empty() || body.w <= 0.0 || body.h <= 0.0 {
        return;
    }
    let (lo, hi) = p.layer.domain;
    if hi <= lo {
        return;
    }
    let y_at = window_map(body, (lo, hi), p.y);
    // The guides first, under the curve: a reference is read *behind* what it
    // is a reference for.
    guides(d, body, p, &y_at);
    let Some(profile) = p.layer.profile.as_deref() else {
        return;
    };
    let src = |x: f32| nav.start + nav.len * ((x - body.x) as f64 / body.w.max(1.0) as f64);
    let x_of = |s: f64| body.x + ((s - nav.start) / nav.len.max(f64::MIN_POSITIVE)) as f32 * body.w;
    let measures = p.layers.measures();
    for (measure, alpha) in drawn {
        let Some(window) = measure.loudness_window() else {
            continue;
        };
        let (mesh, m, theme) = d.parts();
        trace::draw_channel(
            mesh,
            body,
            &Trace::Loudness {
                profile,
                window,
                floor: lo,
            },
            0,
            src,
            x_of,
            y_at,
            TraceStyle::new(
                clausters_gui_draw::theme::with_alpha(
                    trace::measure_color(theme, measure, theme.trace),
                    alpha,
                ),
                m.trace_w,
            )
            .with_measure(measure)
            .with_layers(measures),
        );
    }
}

/// **What is written over the layer**: its LU ruler along the inside of the
/// body's right edge, and the numbers in its top left. Annotations of the
/// picture rather than part of it: placed on the body, never mirrored.
pub(crate) fn annotate(d: &mut Draw, body: Rect, p: &LoudnessParams) {
    let has_curve = p.layers.drawn_measures().any(|(m, _)| m.is_loudness());
    let (lo, hi) = p.layer.domain;
    if !has_curve || body.w <= 0.0 || body.h <= 0.0 || hi <= lo {
        return;
    }
    if p.layer.profile.is_none() {
        return;
    }
    if p.layer.ruler {
        lu_ruler(d, body, (lo, hi), p.layer.target, p.y);
    }
    if p.layer.stats {
        numbers(d, body, p);
    }
}

/// The target line and the edges of the scale.
fn guides(d: &mut Draw, body: Rect, p: &LoudnessParams, y_at: &impl Fn(f32) -> f32) {
    let y = y_at(p.layer.target as f32);
    // Zoomed in past it, the target is off the box: a line drawn at the edge
    // would say the target is *there*, which is the one thing a reference line
    // must never say.
    if y < body.y || y > body.y + body.h {
        return;
    }
    let (mesh, m, theme) = d.parts();
    mesh.rect(Rect::new(body.x, y, body.w, m.divider_w), theme.trace_guide);
}

/// The vertical map a loudness layer is drawn through: its own domain
/// normalized into the box, then sliced by the view's vertical window.
fn window_map(body: Rect, domain: (f32, f32), y: (f64, f64)) -> impl Fn(f32) -> f32 + Copy {
    let (lo, hi) = domain;
    let (y0, y_len) = y;
    move |v: f32| {
        let frac = ((v - lo) / (hi - lo)) as f64;
        let rel = (frac - y0) / y_len.max(f64::MIN_POSITIVE);
        body.y + body.h * (1.0 - rel as f32)
    }
}

/// The part of the layer's scale the window shows, in LUFS.
fn visible(domain: (f32, f32), y: (f64, f64)) -> (f32, f32) {
    let (lo, hi) = domain;
    let (y0, y_len) = y;
    let span = (hi - lo) as f64;
    (
        (lo as f64 + span * y0) as f32,
        (lo as f64 + span * (y0 + y_len)) as f32,
    )
}

/// **The layer's own ruler**, along the **inside** of the body's right edge.
///
/// Two calls, and they are the axis-claim question in miniature. It is on the
/// *right* because the left strip is the picture's own axis, and two axes on
/// one strip are two numbers where a reader expects one. It is **inside** the
/// body because a strip beside it would have to be reserved by the container,
/// for a layer that is optional and live -- turning the measure on would then
/// relayout the view, and a picture that jumps when a reading is asked for is
/// worse than one whose numbers sit over it. Text over a picture is what the
/// text plate is for, and this uses it.
///
/// It reads the **visible** part of the scale, so it says what the window is
/// showing rather than what the layer measures.
///
/// It is labelled in **LU relative to the target**, which is the unit R 128
/// states a scale in: 0 is the target itself, so a curve is read as "three over"
/// rather than as an absolute figure the reader has to subtract. It is the one
/// ruler every axis is drawn with, in the layer's ink and on the plate.
fn lu_ruler(d: &mut Draw, body: Rect, domain: (f32, f32), target: f64, y: (f64, f64)) {
    let (lo, hi) = visible(domain, y);
    let target = target as f32;
    let ruler = ruler::Ruler::new(
        ruler::Scale::Value {
            lo: (lo - target) as f64,
            hi: (hi - target) as f64,
        },
        crate::host::values::RulerDir::Right,
    )
    .with_look(ruler::Look {
        ink: Some(d.theme.trace_loudness),
        plated: true,
    });
    // a strip inside the body's right edge, its marks along that edge
    let w = ruler.thickness(d.m).min(body.w);
    let strip = Rect::new(body.x + body.w - w, body.y, w, body.h);
    ruler.draw(d, strip, body, (0.0, 1.0), ruler::Shared::default());
}

/// **The numbers**, over the span the read-out names: the selection where there
/// is one, the whole take where there is not.
///
/// The four a delivery specification asks for, in the order it asks for them:
/// the programme loudness, its range, the true peak, and the distance between
/// the last two -- the peak-to-loudness ratio, which is the number a reader
/// means by "how compressed is this".
fn numbers(d: &mut Draw, body: Rect, p: &LoudnessParams) {
    let Some(summary) = p.layer.summary else {
        return;
    };
    let db = |v: f64| {
        if v.is_finite() {
            format!("{v:.1}")
        } else {
            "-inf".to_string()
        }
    };
    let plr = if summary.loudness.integrated.is_finite() && summary.true_peak_db.is_finite() {
        format!(
            "  PLR {}",
            db(summary.true_peak_db as f64 - summary.loudness.integrated)
        )
    } else {
        String::new()
    };
    let text = format!(
        "{}I {} LUFS  LRA {} LU  TP {} dBTP{}",
        if p.selection { "SEL  " } else { "" },
        db(summary.loudness.integrated),
        db(summary.loudness.range),
        db(summary.true_peak_db as f64),
        plr,
    );
    let m = d.m;
    let scale = m.caption_scale;
    let x = body.x + m.pad;
    let y = body.y + m.pad;
    crate::host::graphics::plate_text(
        d,
        &text,
        x,
        y,
        (body.w - 2.0 * m.pad).max(0.0),
        scale,
        d.theme.trace_loudness,
    );
}

/// **What a loudness layer is drawn against**, and what it has measured.
///
/// The curve is the one layer whose vertical is not the picture's: peak, level
/// and reconstruction are amplitudes and share the view's axis, while a
/// loudness reading is in LUFS and needs a scale of its own. So the scale
/// travels with the measure, on the element, beside `fft_size` and the rest --
/// the same rule the track states for a measure's own parameters.
///
/// The scale is EBU Tech 3341's, named by its top: the **`+9`** scale runs from
/// 18 LU under the target to 9 over it (-41 to -14 LUFS at R 128's -23), the
/// **`+18`** one from 36 under to 18 over. The document makes `+9` the default
/// and this does too.
#[derive(Debug, Clone)]
pub struct LoudnessLayer {
    /// The target loudness, in LUFS: the line the curve is read against, and
    /// the zero of the LU scale. EBU R 128's -23 by default.
    pub target: f64,
    /// How far over the target the scale reaches, in LU -- 9 or 18, the two
    /// scales Tech 3341 specifies. The bottom is twice that under it.
    pub scale: f64,
    /// Whether the layer draws its own LU ruler, on the right of the body --
    /// the left strip being the picture's own axis.
    pub ruler: bool,
    /// Whether the numbers are written beside the curve: the integrated
    /// loudness, the range, the true peak and the ratio between the last two.
    pub stats: bool,
    /// The measured curve, or `None` until there is something to measure it
    /// from -- no loudness measure asked for, no samples, or no sample rate
    /// stated (a 400 ms window means nothing without one).
    pub profile: Option<Arc<clausters_core::analysis::loudness::Profile>>,
    /// The aggregates over the span the read-out names, kept with the span
    /// they were measured over so a selection that has not moved is not
    /// measured again.
    pub summary: Option<LoudnessSummary>,
}

impl Default for LoudnessLayer {
    fn default() -> Self {
        LoudnessLayer {
            target: -23.0,
            scale: 9.0,
            ruler: true,
            stats: true,
            profile: None,
            summary: None,
        }
    }
}

/// **What the frame needs to draw a loudness layer**, copied out of the element
/// with the rest of the picture it states.
///
/// It rides the slot frame for the reason the measures and the domain do: the
/// frame draws what the element *stated*, so the curve, the picture under it
/// and the chrome around them agree -- and the profile is an `Arc`, so stating
/// it costs a pointer rather than the take.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LoudnessFrame {
    /// The measured curve, when the element has one.
    pub profile: Option<Arc<clausters_core::analysis::loudness::Profile>>,
    /// The scale's bounds in LUFS, bottom first.
    pub domain: (f32, f32),
    /// The target line, in LUFS.
    pub target: f64,
    /// Whether the layer draws its own LU ruler.
    pub ruler: bool,
    /// Whether the numbers are written beside the curve.
    pub stats: bool,
    /// The aggregates over the span the read-out names.
    pub summary: Option<LoudnessSummary>,
}

/// **What a span of a take measures**, as the read-out names it: the numbers a
/// delivery specification asks for, over the selection or over the whole take.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoudnessSummary {
    /// The span measured, in frames -- kept so the same one is not measured
    /// twice, and so a stale figure can never be drawn as a current one.
    pub span: (u64, u64),
    /// The gated integrated loudness, the range and the two maxima.
    pub loudness: clausters_core::analysis::loudness::Loudness,
    /// The true peak of the span, in dBTP -- the other half of R 128, and what
    /// makes the peak-to-loudness ratio beside it.
    pub true_peak_db: f32,
}
