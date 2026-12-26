//! **The sweep**: what a selection looks like, wherever a hand draws one.
//!
//! Four views let a hand sweep one -- a lane of clips, a piano roll, a waveform,
//! a spectrogram -- and a patcher sweeps one over its canvas. They had four
//! spellings of the drawing between them, and the four disagreed: the signal
//! views drew the band with the half-sample rule and the value restriction the
//! sweep had set, the roll drew a full-height band from the raw sample and threw
//! the pitch restriction it had just swept away, the lane drew **nothing at
//! all**, and the patcher drew its own rectangle in its own alpha. A reader who
//! learns what a selection looks like on one of them learns nothing about the
//! next.
//!
//! So the drawing is one function and the *difference* between the views is a
//! value: [`Vertical`] says what the second axis measures, which is the only
//! question a sweep asks that a view answers differently. What it decides is
//! whether the sweep is a **stripe** -- the whole body, because nothing
//! restricts it vertically -- or a **rectangle** the hand cut out of it.
//!
//! The edges follow from the same answer rather than from a flag: a band the
//! full height of the body owns only its two vertical edges (its top and bottom
//! are the body's own), and a restricted one owns all four, because every one
//! of them is a value the hand chose.

use crate::host::bands::Lanes;
use crate::viewport::View;
use clausters_core::dsp::spectral::Mask;
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::with_alpha;

/// The wash a selection is filled with, over whatever it covers.
const FILL: f32 = 0.18;
/// The opacity of an edge the *hand* decided (the body's own edges are the
/// body's, and are not redrawn here).
const EDGE: f32 = 0.75;

/// What a view's **second axis** measures, which is what decides whether a
/// swept selection is a stripe or a rectangle.
///
/// Not "which widget is this": a rule that asked which widget it was would
/// have to be told about the next one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Vertical {
    /// Nothing a selection can be restricted on: a lane of clips (whose second
    /// axis is the stack of lanes itself). The band is the whole height it is
    /// given.
    Whole,
    /// A trace over its value `domain`, seen through the vertical `window`
    /// (`(start, len)` in display units) the picture was drawn with -- the pair
    /// that makes the band's edges land on the values the ruler beside it
    /// labels.
    Value {
        domain: (f32, f32),
        window: (f64, f64),
        /// How the rows are laid out: folded strips, a floor and a scroll.
        lanes: Lanes,
    },
    /// A time-frequency texture, whose selection is restricted to a band in
    /// hertz: its `axis` (the Nyquist, the scale and the normalized floor its
    /// shader maps through), seen through the vertical `window`.
    Frequency {
        axis: (f64, crate::spectrogram::FreqScale, f64),
        window: (f64, f64),
        lanes: Lanes,
    },
    /// A roll's pitch axis: the window its rows -- or its line -- are drawn
    /// over.
    Pitch(crate::host::graphics::pianoroll::Pitches),
}

impl Vertical {
    /// **The height a value has in one channel's `row`**: value to display to
    /// pixels, the inverse of the read a sweep makes. `None` on an axis whose
    /// rows are not channels.
    fn y_in(&self, row: Rect, value: f64) -> Option<f32> {
        let (at, window) = match *self {
            Vertical::Value { domain, window, .. } => (
                crate::waveform::value_to_display(value as f32, domain.0, domain.1),
                window,
            ),
            Vertical::Frequency {
                axis: (nyquist, scale, f_lo),
                window,
                ..
            } => (
                crate::host::ruler::hz_to_display(value, nyquist, scale, f_lo),
                window,
            ),
            Vertical::Whole | Vertical::Pitch(_) => return None,
        };
        let rel = 1.0 - (at - window.0) / window.1.max(f64::MIN_POSITIVE);
        Some(row.y + rel as f32 * row.h)
    }

    /// The rows of `channels` an edit acts on.
    fn rows(&self, body: Rect, channels: usize) -> Vec<Rect> {
        match self {
            Vertical::Value { lanes, .. } | Vertical::Frequency { lanes, .. } => (0..channels)
                .filter(|ch| !lanes.is_aside(*ch))
                .map(|ch| lanes.rect(body, channels, ch))
                .collect(),
            Vertical::Whole | Vertical::Pitch(_) => vec![body],
        }
    }
}

/// The x range a sample span covers in `body`, or `None` when it covers no
/// pixels of it.
///
/// **The band runs from halfway to halfway.** `(start, len)` is a count of
/// samples -- indices `start .. start + len` -- and each of them owns the half
/// sample-width on either side of it, so the edges fall midway between the last
/// selected sample and the first one left out. Drawn edge-to-edge instead, the
/// band would end *on* the last selected sample and read as excluding it, which
/// is exactly the ambiguity a sample-level zoom exposes. Invisible at a musical
/// zoom, which is why the view that had its own arithmetic never showed it.
pub fn span_x(body: Rect, nav: &View, start: f64, len: f64) -> Option<(f32, f32)> {
    let to_x = |s: f64| {
        (body.x as f64 + (s - nav.start) / nav.len.max(f64::MIN_POSITIVE) * body.w as f64) as f32
    };
    let x0 = to_x(start - 0.5).clamp(body.x, body.x + body.w);
    let x1 = to_x(start + len - 0.5).clamp(body.x, body.x + body.w);
    (x1 > x0).then_some((x0, x1))
}

/// The vertical extents a selection covers, as `(y, height)` **per channel
/// row**: the whole of each row for a selection nothing restricts, and the
/// restriction's own slice of it otherwise.
///
/// The range is mapped through the same pair the picture was drawn with, so the
/// band's edges land on the values the picture puts there. A range that
/// survives a zoom out of the visible window is clipped to the row rather than
/// dropped: the selection still holds those values, they are simply off screen.
///
/// The restriction is drawn in *every* row, for the reason a value zoom is
/// centred in every row: one vertical window serves them all and a value says
/// the same thing in each, so a range of values is a range in each of them.
/// A row an edit does not act on has none.
pub fn bands(
    body: Rect,
    channels: usize,
    restriction: Option<(f64, f64)>,
    vertical: Vertical,
) -> Vec<(f32, f32)> {
    let channels = channels.max(1);
    // Nothing restricting it is **one** stripe over the whole height, not one
    // per row: the two look the same and only the first is honest about what
    // the hand did, which is what decides the edges below.
    let whole = vec![(body.y, body.h)];
    let restriction = restriction.filter(|(a, b)| b > a);
    // The slice of each row an edit acts on, from the heights the
    // restriction's two ends have in it.
    let rows = |lanes: Lanes| {
        if restriction.is_none() && !(0..channels).any(|ch| lanes.is_aside(ch)) {
            return whole.clone();
        }
        let mut out = Vec::with_capacity(channels);
        for ch in (0..channels).filter(|ch| !lanes.is_aside(*ch)) {
            let row = lanes.rect(body, channels, ch);
            let Some((min, max)) = restriction else {
                out.extend(clipped(body, row.y, row.y + row.h));
                continue;
            };
            let y_of = |v: f64| vertical.y_in(row, v).unwrap_or(row.y);
            out.extend(clipped(row, y_of(max), y_of(min)));
        }
        out
    };
    match vertical {
        Vertical::Whole => whole,
        Vertical::Pitch(axis) => {
            let Some((min, max)) = restriction else {
                return whole;
            };
            // On the keys the band covers the *rows* it holds, so it runs from
            // the top edge of the highest to the bottom edge of the lowest --
            // half a row past each centre, which is where the row is drawn
            // from. On a line it covers the pitches themselves.
            let half = if axis.is_line() { 0.0 } else { 0.5 };
            let y = |p: f64| axis.y(p as f32, body).clamp(body.y, body.y + body.h);
            clipped(body, y(max + half), y(min - half))
                .map(|band| vec![band])
                .unwrap_or_default()
        }
        Vertical::Value { lanes, .. } | Vertical::Frequency { lanes, .. } => rows(lanes),
    }
}

/// `(y, height)` for `top..bottom` clipped into `r`, or nothing when the two
/// edges close up inside it.
fn clipped(r: Rect, top: f32, bottom: f32) -> Option<(f32, f32)> {
    let (top, bottom) = (top.clamp(r.y, r.y + r.h), bottom.clamp(r.y, r.y + r.h));
    (bottom > top).then_some((top, bottom - top))
}

/// **Draws the sweep**: the wash between `x0` and `x1` over each of `bands`,
/// with the edges the hand decided.
///
/// `full` is the height a band has when nothing restricts it -- the body's own --
/// and it is what tells the two cases apart without a second argument saying so.
pub fn draw(d: &mut Draw, x0: f32, x1: f32, bands: &[(f32, f32)], full: (f32, f32)) {
    let (mesh, m, theme) = d.parts();
    let (fill, edge) = (
        with_alpha(theme.selection, FILL),
        with_alpha(theme.selection, EDGE),
    );
    let w = m.divider_w;
    for &(y, h) in bands {
        mesh.rect(Rect::new(x0, y, x1 - x0, h), fill);
        mesh.rect(Rect::new(x0, y, w, h), edge);
        mesh.rect(Rect::new(x1 - w, y, w, h), edge);
        // The horizontal edges are the hand's only where the band is not the
        // whole body: a stripe's top and bottom are the body's own, and drawing
        // over them would claim the sweep put them there.
        if (y - full.0).abs() > 0.01 || (h - full.1).abs() > 0.01 {
            mesh.rect(Rect::new(x0, y, x1 - x0, w), edge);
            mesh.rect(Rect::new(x0, y + h - w, x1 - x0, w), edge);
        }
    }
}

/// The whole of it for a timeline view: the sample span `sel` mapped into
/// `body` through `nav`, over the extents its second axis leaves it.
///
/// **This is the one call a view makes.** A view that computed its own x range
/// or its own bands would be the fifth spelling, and the four that came before
/// are why this exists.
pub fn draw_span(
    d: &mut Draw,
    body: Rect,
    nav: &View,
    sel: Option<(f64, f64)>,
    channels: usize,
    restriction: Option<(f64, f64)>,
    vertical: Vertical,
) {
    let Some((start, len)) = sel else { return };
    let Some((x0, x1)) = span_x(body, nav, start, len) else {
        return;
    };
    let bands = bands(body, channels, restriction, vertical);
    draw(d, x0, x1, &bands, (body.y, body.h));
}

/// **A shape drawn free-hand**, where a selection has one: the cells of `mask`
/// over the span `sel` and the band `range`, washed as a sweep is and edged
/// where a cell that is in meets one that is not.
#[allow(clippy::too_many_arguments)] // the span's arguments, and its shape
pub fn draw_shape(
    d: &mut Draw,
    body: Rect,
    nav: &View,
    (start, len): (f64, f64),
    channels: usize,
    range: (f64, f64),
    mask: &Mask,
    vertical: Vertical,
) {
    let (mesh, m, theme) = d.parts();
    let (fill, edge) = (
        with_alpha(theme.selection, FILL),
        with_alpha(theme.selection, EDGE),
    );
    let w = m.divider_w;
    let (cols, rows) = (mask.cols, mask.rows);
    let x_of = |col: u32| {
        let at = start - 0.5 + len * f64::from(col) / f64::from(cols.max(1));
        let x = body.x as f64 + (at - nav.start) / nav.len.max(f64::MIN_POSITIVE) * body.w as f64;
        (x as f32).clamp(body.x, body.x + body.w)
    };
    let value_of =
        |row: u32| range.0 + (range.1 - range.0) * f64::from(row) / f64::from(rows.max(1));
    // the stretches of columns a rule holds over
    let runs = |of: &dyn Fn(u32) -> bool| {
        let mut out: Vec<(u32, u32)> = Vec::new();
        for col in (0..cols).filter(|col| of(*col)) {
            match out.last_mut() {
                Some(run) if run.1 == col => run.1 = col + 1,
                _ => out.push((col, col + 1)),
            }
        }
        out
    };
    for row in 0..rows {
        let inside = runs(&|col| mask.get(col, row));
        if inside.is_empty() {
            continue;
        }
        let above = runs(&|col| mask.get(col, row) && !mask.get(col, row + 1));
        let below = runs(&|col| mask.get(col, row) && (row == 0 || !mask.get(col, row - 1)));
        let band = Some((value_of(row), value_of(row + 1)));
        for (y, h) in bands(body, channels, band, vertical) {
            for (x0, x1) in inside.iter().map(|(a, b)| (x_of(*a), x_of(*b))) {
                mesh.rect(Rect::new(x0, y, x1 - x0, h), fill);
                mesh.rect(Rect::new(x0, y, w, h), edge);
                mesh.rect(Rect::new(x1 - w, y, w, h), edge);
            }
            for (x0, x1) in above.iter().map(|(a, b)| (x_of(*a), x_of(*b))) {
                mesh.rect(Rect::new(x0, y, x1 - x0, w), edge);
            }
            for (x0, x1) in below.iter().map(|(a, b)| (x_of(*a), x_of(*b))) {
                mesh.rect(Rect::new(x0, y + h - w, x1 - x0, w), edge);
            }
        }
    }
}

/// **The line a hand is drawing**, over every row an edit acts on: a lasso's
/// as a line closed by a fainter one, a brush's as what the brush covered.
pub fn draw_trail(
    d: &mut Draw,
    body: Rect,
    nav: &View,
    channels: usize,
    trail: &DrawnLine,
    vertical: Vertical,
) {
    let (mesh, m, theme) = d.parts();
    let x_of = |at: f64| {
        (body.x as f64 + (at - nav.start) / nav.len.max(f64::MIN_POSITIVE) * body.w as f64) as f32
    };
    let wash = with_alpha(theme.selection, 2.0 * FILL);
    let line = with_alpha(theme.selection, EDGE);
    for row in vertical.rows(body, channels.max(1)) {
        let at = |(time, value): &(f64, f64)| {
            let y = vertical.y_in(row, *value)?;
            let x = x_of(*time).clamp(body.x, body.x + body.w);
            Some([x, y.clamp(row.y, row.y + row.h)])
        };
        if let Some(radius) = trail.radius {
            let size = (row.w, row.h, m.px(radius as f32).max(0.5));
            let mut kept = trail.kept.0.lock().unwrap_or_else(|e| e.into_inner());
            kept.retain(|covered| (covered.at.0, covered.at.2) == (size.0, size.2));
            let known = kept.iter().position(|covered| covered.at == size);
            let covered = known.unwrap_or_else(|| {
                kept.push(Covered {
                    at: size,
                    ..Default::default()
                });
                kept.len() - 1
            });
            let covered = &mut kept[covered];
            // the rows of one height are one stroke, drawn in each
            covered.follow(&trail.points, |p| {
                at(p).map(|[x, y]| [x - row.x, y - row.y])
            });
            for r in covered.rects(row) {
                mesh.rect(r, wash);
            }
            continue;
        }
        let points: Vec<[f32; 2]> = trail.points.iter().filter_map(at).collect();
        for pair in points.windows(2) {
            mesh.line(pair[0], pair[1], m.trace_w, line);
        }
        if let (Some(a), Some(b)) = (points.first(), points.last()) {
            mesh.line(*a, *b, m.divider_w, wash);
        }
    }
}

/// **What a round brush covered so far** in a row, kept from one frame to the
/// next with the line it is of: a frame adds the steps since the last one, so
/// it costs the same however long the stroke is.
#[derive(Debug, Clone, Default)]
struct Covered {
    /// The row's size and the brush's radius it was measured at.
    at: (f32, f32, f32),
    /// The first point and the last one added, where they were drawn: a view
    /// that moved puts them elsewhere, and all of it is measured again.
    ends: Option<[[f32; 2]; 2]>,
    points: usize,
    /// The heights covered in each column of the row, joined, from the top.
    columns: Vec<Vec<(f32, f32)>>,
}

/// **What a hand is drawing over a picture with two measured axes**: the
/// places the pointer passed, each a time in the view's samples and a value of
/// its second axis, and the brush's radius in logical pixels -- `None` for a
/// lasso, whose line closes on itself.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DrawnLine {
    pub points: Vec<(f64, f64)>,
    pub radius: Option<f64>,
    /// What its drawing keeps from one frame to the next.
    pub(crate) kept: Kept,
}

/// What a line keeps of its drawing ([`Covered`]), one per height of row. It
/// is no part of what the line is.
#[derive(Debug, Clone, Default)]
pub(crate) struct Kept(std::sync::Arc<std::sync::Mutex<Vec<Covered>>>);

impl PartialEq for Kept {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Covered {
    /// Adds what the stroke through `points` covers past what is here, `place`
    /// saying where in the row a point is drawn.
    fn follow(&mut self, points: &[(f64, f64)], place: impl Fn(&(f64, f64)) -> Option<[f32; 2]>) {
        let end = |i: usize| points.get(i).and_then(&place);
        let ends = end(0).zip(end(self.points.saturating_sub(1)));
        if self.ends.is_none() || ends.map(|(a, b)| [a, b]) != self.ends {
            self.points = 0;
            self.ends = None;
            self.columns.clear();
            self.columns
                .resize(self.at.0.ceil().max(0.0) as usize, Vec::new());
        }
        for p in points[self.points.min(points.len())..]
            .iter()
            .filter_map(place)
        {
            let [first, last] = self.ends.unwrap_or([p, p]);
            self.cover(last, p);
            self.ends = Some([first, p]);
        }
        self.points = points.len();
    }

    /// The brush gone from `a` to `b`.
    fn cover(&mut self, a: [f32; 2], b: [f32; 2]) {
        let r = self.at.2;
        let (a, b) = if a[0] <= b[0] { (a, b) } else { (b, a) };
        let first = (a[0] - r).floor().max(0.0) as usize;
        let last = ((b[0] + r).ceil().max(0.0) as usize).min(self.columns.len());
        for (i, runs) in self.columns.iter_mut().enumerate().take(last).skip(first) {
            let Some((mut lo, mut hi)) = across(a, b, r, i as f32 + 0.5) else {
                continue;
            };
            let from = runs.partition_point(|run| run.1 < lo);
            let to = runs.partition_point(|run| run.0 <= hi);
            if from < to {
                lo = lo.min(runs[from].0);
                hi = hi.max(runs[to - 1].1);
            }
            runs.splice(from..to, [(lo, hi)]);
        }
    }

    /// It, in `row`: a rect per run of heights and per stretch of columns that
    /// have the same ones, none over another, so the wash is as even where the
    /// stroke crosses itself as where it does not.
    fn rects(&self, row: Rect) -> Vec<Rect> {
        // to half a pixel, which is what makes two columns the same
        let seen = |run: &(f32, f32)| {
            let to = |y: f32| (y.clamp(0.0, row.h) * 2.0).round() * 0.5;
            (to(run.0), to(run.1))
        };
        let same = |a: &Vec<(f32, f32)>, b: &Vec<(f32, f32)>| {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| seen(a) == seen(b))
        };
        let (mut out, mut x) = (Vec::new(), row.x);
        for stretch in self.columns.chunk_by(same) {
            let wide = stretch.len() as f32;
            let runs = stretch[0].iter().map(seen).filter(|(lo, hi)| hi > lo);
            out.extend(runs.map(|(lo, hi)| Rect::new(x, row.y + lo, wide, hi - lo).intersect(row)));
            x += wide;
        }
        out
    }
}

/// The heights a disc of radius `r` passes over at `x`, going from `a` to `b`
/// (`a` the one on the left): it meets the line at `x` where its middle is
/// within `r` of it, and is highest and lowest there by the slope it goes at.
fn across(a: [f32; 2], b: [f32; 2], r: f32, x: f32) -> Option<(f32, f32)> {
    let (from, to) = ((a[0] - x).max(-r), (b[0] - x).min(r));
    if from > to {
        return None;
    }
    let reach = |off: f32| (r * r - off * off).max(0.0).sqrt();
    let long = b[0] - a[0];
    if long < 1e-3 {
        let up = reach(from);
        return Some((a[1].min(b[1]) - up, a[1].max(b[1]) + up));
    }
    let slope = (b[1] - a[1]) / long;
    let steepest = slope * r / (1.0 + slope * slope).sqrt();
    let middle = |off: f32| a[1] + slope * (x + off - a[0]);
    let (low, high) = ((-steepest).clamp(from, to), steepest.clamp(from, to));
    Some((middle(low) - reach(low), middle(high) + reach(high)))
}

/// **The brush under the pointer**: its circle, over the row the pointer is
/// in, in a light line and a dark one so that it reads on any picture.
pub fn draw_brush(d: &mut Draw, at: (f64, f64), wide: f64, row: Rect) {
    let (mesh, m, theme) = d.parts();
    let r = m.px(wide as f32 / 2.0);
    let (cx, cy) = (at.0 as f32, at.1 as f32);
    let sides = (r * 1.5).clamp(16.0, 96.0) as usize;
    let lines = [
        (r + m.divider_w, with_alpha(theme.background, EDGE)),
        (r, theme.selection),
    ];
    for (r, color) in lines {
        let on = |i: usize| {
            let (sin, cos) = (std::f32::consts::TAU * i as f32 / sides as f32).sin_cos();
            [cx + r * cos, cy + r * sin]
        };
        let inside = |p: [f32; 2]| row.contains(f64::from(p[0]), f64::from(p[1]));
        for i in 0..sides {
            let (a, b) = (on(i), on(i + 1));
            if inside(a) && inside(b) {
                mesh.line(a, b, m.divider_w, color);
            }
        }
    }
}

/// Where [`draw_brush`] draws, with the pointer at `at`.
pub fn brush_box(at: (f64, f64), wide: f64, m: &clausters_gui_draw::metrics::Metrics) -> Rect {
    let r = m.px(wide as f32 / 2.0) + 2.0 * m.divider_w;
    Rect::new(at.0 as f32 - r, at.1 as f32 - r, 2.0 * r, 2.0 * r)
}

/// The sweep over a **plane** -- a patcher's canvas, where the rectangle is the
/// selection itself and both of its axes are the hand's.
///
/// The same wash and the same edges as a timeline's: one hand sweeping one
/// rectangle looks like one thing, whatever it is sweeping over.
pub fn draw_rect(d: &mut Draw, r: Rect) {
    // Restricted on both axes by construction, which is what `full` says here:
    // no band of this rectangle is the whole of anything, so all four edges are
    // drawn.
    draw(d, r.x, r.x + r.w, &[(r.y, r.h)], (f32::NAN, f32::NAN));
}

/// **Where a time axis' marks are drawn differently**, `was` against `now`:
/// the columns of `body` in which a selection drawn through `nav` by
/// [`draw_span`] and a position cursor drawn as a line `line_w` wide at its
/// time differ, each `(selection, cursor)` as the axis holds them. A
/// selection that moved draws again what lies between its edges before
/// and now, never the wash between them that stays; one that came or went
/// draws all of its span. What a view that draws the two this way answers
/// for them ([`Element::reached`](crate::host::widget::Element::reached)).
pub fn moved_columns(
    body: Rect,
    nav: &View,
    was: (Option<(f64, f64)>, Option<f64>),
    now: (Option<(f64, f64)>, Option<f64>),
    line_w: f32,
) -> Vec<Rect> {
    // what an edge is, and a fringe each side for its antialiasing
    let pad = line_w + 1.0;
    let column =
        |x0: f32, x1: f32| Rect::new(x0 - pad, body.y, (x1 - x0).max(0.0) + 2.0 * pad, body.h);
    let mut out = Vec::new();
    if was.0 != now.0 {
        let span = |sel: Option<(f64, f64)>| sel.and_then(|(s, l)| span_x(body, nav, s, l));
        match (span(was.0), span(now.0)) {
            (Some(a), Some(b)) => {
                if a.0 != b.0 {
                    out.push(column(a.0.min(b.0), a.0.max(b.0)));
                }
                if a.1 != b.1 {
                    out.push(column(a.1.min(b.1), a.1.max(b.1)));
                }
            }
            (Some(a), None) | (None, Some(a)) => out.push(column(a.0, a.1)),
            (None, None) => {}
        }
    }
    if was.1 != now.1 {
        let x = |at: f64| {
            (at >= nav.start && at <= nav.start + nav.len).then(|| {
                (body.x as f64 + (at - nav.start) / nav.len.max(f64::MIN_POSITIVE) * body.w as f64)
                    as f32
            })
        };
        for at in [was.1, now.1].into_iter().flatten().filter_map(x) {
            out.push(column(at, at + line_w));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_gui_draw::rect::Rect;

    const BODY: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 200.0,
        h: 100.0,
    };

    /// **A stroke covers each pixel once**, however many times it goes over
    /// itself, and as far as the brush reaches from where it went.
    #[test]
    fn a_stroke_is_one_wash_as_round_as_its_brush() {
        let zigzag: Vec<[f32; 2]> = (0..400)
            .map(|i| {
                let t = i as f32 / 40.0;
                [100.0 + 60.0 * t.sin(), 50.0 + 25.0 * (2.3 * t).cos()]
            })
            .collect();
        let near = |p: [f32; 2]| {
            let far = |q: &[f32; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
            zigzag.iter().map(far).fold(f32::MAX, f32::min)
        };
        let stroke = |points: &[[f32; 2]]| {
            let mut covered = Covered {
                at: (BODY.w, BODY.h, 12.0),
                ..Default::default()
            };
            let points: Vec<(f64, f64)> = points
                .iter()
                .map(|p| (f64::from(p[0]), f64::from(p[1])))
                .collect();
            // a frame every few points, as a hand draws one
            for upto in (1..=points.len()).filter(|n| n % 7 == 0 || *n == points.len()) {
                covered.follow(&points[..upto], |p| Some([p.0 as f32, p.1 as f32]));
            }
            assert_eq!(covered.points, points.len());
            covered.rects(BODY)
        };
        let rects = stroke(&zigzag);
        for (x, y) in (0..200).flat_map(|x| (0..100).map(move |y| (x, y))) {
            let p = [x as f32 + 0.5, y as f32 + 0.5];
            let over = rects
                .iter()
                .filter(|r| r.contains(f64::from(p[0]), f64::from(p[1])))
                .count();
            assert!(over <= 1, "{p:?} washed {over} times");
            if near(p) < 11.0 {
                assert_eq!(over, 1, "{p:?} is under the brush");
            } else if near(p) > 13.5 {
                assert_eq!(over, 0, "{p:?} is not");
            }
        }
        // as many rects as the columns and their runs, not as the points
        assert!(rects.len() < 200 * 4, "{}", rects.len());
        let dot = stroke(&[[100.0, 50.0]]);
        let area: f32 = dot.iter().map(|r| r.w * r.h).sum();
        assert!((area - std::f32::consts::PI * 144.0).abs() < 10.0, "{area}");
    }

    /// The half-sample rule, which one of the four call sites did not have: the
    /// band's edges fall midway between the last selected sample and the first
    /// one left out, so a one-sample selection is one sample wide and not zero.
    #[test]
    fn a_span_runs_from_halfway_to_halfway() {
        let nav = View {
            start: 0.0,
            len: 200.0,
        };
        let (x0, x1) = span_x(BODY, &nav, 10.0, 1.0).expect("a sample is a width");
        assert!((x1 - x0 - 1.0).abs() < 0.01, "one sample, one pixel here");
        assert!((x0 - 9.5).abs() < 0.01, "half a sample before it");
        // A span the window has scrolled past covers no pixels at all.
        let past = View {
            start: 1000.0,
            len: 200.0,
        };
        assert_eq!(span_x(BODY, &past, 10.0, 1.0), None);
    }

    /// Nothing to restrict on -- a lane of clips, a spectrogram -- is the whole
    /// body, however many channel rows there are and whatever a stale range
    /// says.
    #[test]
    fn an_unrestricted_sweep_is_the_whole_body() {
        assert_eq!(bands(BODY, 1, None, Vertical::Whole), vec![(0.0, 100.0)]);
        assert_eq!(
            bands(BODY, 1, Some((0.0, 1.0)), Vertical::Whole),
            vec![(0.0, 100.0)],
            "a value range restricts nothing where nothing measures a value",
        );
        assert_eq!(
            bands(BODY, 2, None, Vertical::Whole).len(),
            1,
            "one stripe over the stack, not one per row",
        );
    }

    /// A selection covers the rows an edit acts on, whole or restricted, and a
    /// band in hertz lands where the texture's axis puts it.
    #[test]
    fn a_band_is_on_the_rows_an_edit_acts_on() {
        let lanes = Lanes {
            aside: 0b01,
            ..Default::default()
        };
        let window = (0.0, 1.0);
        let value = Vertical::Value {
            domain: (-1.0, 1.0),
            window,
            lanes,
        };
        assert_eq!(bands(BODY, 2, None, value), vec![(50.0, 50.0)]);
        assert_eq!(bands(BODY, 2, Some((0.0, 1.0)), value), vec![(52.0, 23.0)]);
        let linear = crate::spectrogram::FreqScale::Linear;
        let hertz = |lanes| Vertical::Frequency {
            axis: (20_000.0, linear, 1e-3),
            window,
            lanes,
        };
        let band = Some((5_000.0, 10_000.0));
        assert_eq!(bands(BODY, 2, band, hertz(lanes)), vec![(75.0, 12.5)]);
        let all = bands(BODY, 2, band, hertz(Lanes::default()));
        assert_eq!(all, vec![(25.0, 12.5), (75.0, 12.5)]);
        let none = bands(BODY, 2, None, hertz(Lanes::default()));
        assert_eq!(none, vec![(0.0, 100.0)]);
    }

    /// A pitch axis is discrete, so the band covers the rows it holds -- from the
    /// top of the highest to the bottom of the lowest, not their centres.
    #[test]
    fn a_pitch_restriction_covers_the_rows_it_holds() {
        let vertical = Vertical::Pitch(crate::host::graphics::pianoroll::Pitches::rows(60.0, 71.0));
        let whole = bands(BODY, 1, None, vertical);
        let band = bands(BODY, 1, Some((62.0, 63.0)), vertical);
        assert_eq!(whole, vec![(0.0, 100.0)]);
        assert_eq!(band.len(), 1);
        let (y, h) = band[0];
        let row = 100.0 / 12.0;
        assert!(
            (h - 2.0 * row).abs() < 0.5,
            "two semitones, two rows: {h} against {row}",
        );
        assert!(
            y > 0.0 && y + h < 100.0,
            "inside the grid, not the whole of it"
        );
    }

    /// The stripe owns its two vertical edges; a restricted band owns all four,
    /// because every one of them is a value the hand chose.
    #[test]
    fn a_stripe_draws_two_edges_and_a_rectangle_draws_four() {
        // A rectangle is two triangles, so the count is in vertices: what the
        // test is after is how many boxes went down, and six of them are one.
        let boxes = |bands: &[(f32, f32)], full: (f32, f32)| {
            let m = clausters_gui_draw::metrics::Metrics::default();
            let theme = clausters_gui_draw::theme::Theme::default();
            let mut mesh = clausters_gui_draw::paint::Mesh::new();
            draw(
                &mut Draw::new(&mut mesh, &m, &theme),
                10.0,
                90.0,
                bands,
                full,
            );
            mesh.vertex_count() / 6
        };
        // fill + two edges
        assert_eq!(boxes(&[(0.0, 100.0)], (0.0, 100.0)), 3);
        // fill + four edges
        assert_eq!(boxes(&[(20.0, 40.0)], (0.0, 100.0)), 5);
    }

    /// A selection's edge that moved draws again between where it was and
    /// is, and nothing of the wash between the edges; a cursor draws again
    /// where it was and is.
    #[test]
    fn marks_moved_draw_again_where_they_differ() {
        let nav = View {
            start: 0.0,
            len: 200.0,
        };
        let line = 1.0;
        // the end moved from 100.5 to 140.5: one column there
        let end = moved_columns(
            BODY,
            &nav,
            (Some((50.0, 50.0)), None),
            (Some((50.0, 90.0)), None),
            line,
        );
        assert_eq!(end.len(), 1, "{end:?}");
        assert!(end[0].x <= 99.5 && end[0].x + end[0].w >= 139.5, "{end:?}");
        assert!(end[0].x > 60.0, "not the wash that stays");
        // a selection that came is its whole span
        let came = moved_columns(BODY, &nav, (None, None), (Some((50.0, 50.0)), None), line);
        assert!(came[0].x <= 49.5 && came[0].x + came[0].w >= 99.5);
        // nothing changed, nothing drawn again
        let same = (Some((50.0, 50.0)), Some(10.0));
        assert!(moved_columns(BODY, &nav, same, same, line).is_empty());
        // a cursor that moved: both lines
        let cursor = moved_columns(BODY, &nav, (None, Some(10.0)), (None, Some(150.0)), line);
        assert_eq!(cursor.len(), 2);
        assert!(
            cursor.iter().all(|c| c.h == BODY.h && c.w < 6.0),
            "{cursor:?}"
        );
    }
}
