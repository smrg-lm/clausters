//! The phasescope (goniometer): drawing a stereo pair as a Lissajous figure.
//!
//! A phasescope reads two audio buses (left and right) and plots their recent
//! sample pairs in the 45-degree **mid/side** plane -- the audio-engineering
//! goniometer, where a mono signal draws a vertical line, an anti-phase one a
//! horizontal line, and a wide stereo field fills the lozenge. The coordinate
//! transform itself is general audio geometry, so it lives once in
//! `clausters_core::analysis::measure` (the [`lissajous_point`]); this module is only the
//! **display** -- persistence trail, the framed field, and a correlation readout
//! as companion chrome. Pure (no GPU, no shm), so both fronts
//! share it and it is unit-testable.
//!
//! The tick stores the [`Trail`] and the
//! correlation read over a longer stretch under the element itself (its `live`
//! state); the render draws both verbatim, so a `hold` phasescope simply keeps
//! its last ones.

use clausters_core::analysis::measure::lissajous_point;

use crate::host::graphics::controls::body_rect;
use crate::host::graphics::meters;
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font;
use clausters_gui_draw::rect::Rect;

/// The furthest a sample reaches from the origin: a full-scale mono signal sits
/// at mid `(1+1)/sqrt(2) = sqrt(2)`. The field is scaled so that extent just fits, with a
/// little margin.
const MAX_EXTENT: f32 = std::f32::consts::SQRT_2;
/// The width of the figure's line, and of a point of it.
const STROKE: f32 = 1.2;
/// The most pairs a trail's line goes through, and the most points before it, so
/// a long one stays a bounded mesh: every pair of the default trail at 48 kHz.
pub const MAX_PAIRS: usize = 4800;

/// **What a phasescope draws of the last moments of a pair of buses**, each
/// half interleaved `[l0, r0, l1, r1, ...]`, the oldest first.
///
/// The newest pairs are all there and are one line. What is older is one pair
/// in so many and is drawn as points: a line through them would cut across the
/// turns between one and the next, a figure the signal never drew.
#[derive(Clone, Debug, Default)]
pub struct Trail {
    /// The pairs kept of what is older than the line.
    pub older: Vec<f32>,
    /// How many pairs of the stream there are from one of `older` to the next.
    pub every: usize,
    /// The newest pairs, every one.
    pub line: Vec<f32>,
}

impl Trail {
    /// The trail of the pairs `l` and `r`, the first of them at `first` in the
    /// stream. The points kept are chosen by that place, the same ones from one
    /// tick to the next.
    pub fn new(l: &[f32], r: &[f32], first: u64) -> Self {
        let n = l.len().min(r.len());
        let split = n.saturating_sub(MAX_PAIRS);
        let every = split.div_ceil(MAX_PAIRS).max(1);
        let pairs = |from: usize, to: usize| l[from..to].iter().zip(&r[from..to]);
        let mut older = Vec::with_capacity(2 * (split / every + 1));
        for (at, (l, r)) in (first..).zip(pairs(0, split)) {
            if at.is_multiple_of(every as u64) {
                older.extend([*l, *r]);
            }
        }
        let line = pairs(split, n).flat_map(|(l, r)| [*l, *r]).collect();
        Trail { older, every, line }
    }

    /// The pairs drawn, of both halves.
    pub fn pairs(&self) -> usize {
        (self.older.len() + self.line.len()) / 2
    }
}

/// Draws a phasescope from its [`Trail`]: the framed goniometer field with the
/// Lissajous figure fading with age, from nothing at its oldest pair, a faint
/// mid/side center cross, the channel each upper corner is, and a bar of
/// `correlation` beneath. An empty trail draws just the field.
pub fn draw_phasescope(
    d: &mut Draw,
    rect: Rect,
    trail: &Trail,
    correlation: Option<f32>,
    label: Option<&str>,
) {
    meters::label_strip(d, label, rect);
    let (mesh, m, theme) = d.parts();
    let outer = body_rect(rect, label.is_some(), m);
    if outer.w <= 0.0 || outer.h <= 0.0 {
        return;
    }
    // Split off a strip at the bottom for the correlation readout; the square
    // goniometer field takes the rest, centered.
    // The readout is one line of control: the `control_h` role.
    let corr_h = m.control_h.min(outer.h * 0.4);
    let field_area = Rect::new(outer.x, outer.y, outer.w, (outer.h - corr_h).max(0.0));
    let side = field_area.w.min(field_area.h);
    let field = Rect::new(
        field_area.x + (field_area.w - side) * 0.5,
        field_area.y + (field_area.h - side) * 0.5,
        side,
        side,
    );
    mesh.rect(field, theme.field);
    mesh.border(field, m.divider_w, theme.accent);

    let (cx, cy) = (field.x + side * 0.5, field.y + side * 0.5);
    // Mid is vertical, side horizontal: a faint center cross reads the axes.
    mesh.line([cx, field.y], [cx, field.y + side], m.divider_w, theme.grid);
    mesh.line([field.x, cy], [field.x + side, cy], m.divider_w, theme.grid);

    // Which way each channel leans, said in the corner it leans to.
    let pad = m.pad;
    let right = field.x + side - pad - font::width("R", m.caption_scale);
    for (letter, x) in [("L", field.x + pad), ("R", right)] {
        font::text(
            mesh,
            letter,
            x,
            field.y + pad,
            m.caption_scale,
            theme.text_dim,
        );
    }

    let scale = (side * 0.5 / MAX_EXTENT) * 0.95;
    let place = |pair: &[f32; 2]| -> [f32; 2] {
        let [x, y] = lissajous_point(pair[0], pair[1]);
        [cx + x * scale, cy - y * scale] // screen y grows downward
    };
    let points = trail.older.len() / 2;
    let n = points * trail.every + trail.line.len() / 2;
    // it fades to nothing, so a pair leaves the trail unseen
    let ink = |i: usize| {
        let [r, g, b, a] = theme.trace_bright;
        [r, g, b, a * i as f32 / n.saturating_sub(1).max(1) as f32]
    };
    for (i, pair) in trail.older.as_chunks::<2>().0.iter().enumerate() {
        let [x, y] = place(pair);
        let half = STROKE * 0.5;
        let dot = Rect::new(x - half, y - half, STROKE, STROKE);
        mesh.rect(dot, ink(i * trail.every));
    }
    let mut prev = None;
    for (i, pair) in trail.line.as_chunks::<2>().0.iter().enumerate() {
        let p = place(pair);
        if let Some(prev) = prev.replace(p) {
            mesh.line(prev, p, STROKE, ink(points * trail.every + i));
        }
    }

    // Correlation readout under the field.
    let strip = Rect::new(outer.x, field_area.y + field_area.h, outer.w, corr_h);
    draw_correlation(&mut Draw::new(mesh, m, theme), strip, correlation);
}

/// Draws the correlation strip: a `[-1, +1]` bar filled from center toward the
/// measured coefficient (green toward mono/+1, red toward anti-phase/-1), with a
/// numeric readout. A silent pair (undefined correlation) shows a dash.
fn draw_correlation(d: &mut Draw, strip: Rect, r: Option<f32>) {
    let (mesh, m, theme) = d.parts();
    if strip.w <= 0.0 || strip.h <= 0.0 {
        return;
    }

    // The bar track, centered vertically with a small inset.
    let bar_h = (strip.h - 2.0 * m.pad).max(2.0);
    let bar = Rect::new(strip.x, strip.y + (strip.h - bar_h) * 0.5, strip.w, bar_h);
    mesh.rect(bar, theme.field);
    let cx = bar.x + bar.w * 0.5;
    mesh.line([cx, bar.y], [cx, bar.y + bar.h], m.divider_w, theme.grid); // zero tick
    // the coefficient as it is written: one that reads zero has neither a
    // sign nor a side
    let r = r.map(|r| (r.clamp(-1.0, 1.0) * 100.0).round() / 100.0);
    let filled = r.filter(|r| *r != 0.0).map(|r| {
        let fill = bar.w * 0.5 * r.abs();
        let (x, color) = if r > 0.0 {
            (cx, theme.accent)
        } else {
            (cx - fill, theme.warn)
        };
        let filled = Rect::new(x, bar.y, fill, bar.h);
        mesh.rect(filled, color);
        (filled, color)
    });
    mesh.border(bar, m.divider_w, theme.grid);
    let text = correlation_text(r);
    let left = (cx - font::width(&text, m.text_scale) * 0.5).max(bar.x);
    let y = bar.y + (bar.h - font::height(m.text_scale)) * 0.5;
    // each figure in the ink that reads on what is behind it
    for (i, c) in text.char_indices() {
        let x = left + font::width(&text[..i], m.text_scale);
        let middle = x + font::width(&text[i..i + c.len_utf8()], m.text_scale) * 0.5;
        let ink = match filled {
            Some((on, color)) if middle >= on.x && middle < on.x + on.w => theme.text_on(color),
            _ => theme.text,
        };
        font::text(mesh, &text[i..i + c.len_utf8()], x, y, m.text_scale, ink);
    }
}

/// The correlation in figures, `r` already at the hundredths it is written to.
fn correlation_text(r: Option<f32>) -> String {
    match r {
        Some(0.0) => "r 0.00".to_string(),
        Some(r) => format!("r {r:+.2}"),
        None => "r  --".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_gui_draw::metrics::Metrics;
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::theme::Theme;

    /// The trail of `n` pairs from two channel functions.
    fn window(n: usize, l: impl Fn(usize) -> f32, r: impl Fn(usize) -> f32) -> Trail {
        let l: Vec<f32> = (0..n).map(l).collect();
        let r: Vec<f32> = (0..n).map(r).collect();
        Trail::new(&l, &r, 0)
    }

    /// **A correlation that reads zero is on neither side**: no sign, and
    /// nothing of the bar filled.
    #[test]
    fn a_correlation_that_reads_zero_has_no_sign_and_no_side() {
        let m = Metrics::default();
        let theme = Theme::default();
        let drawn = |r: f32| {
            let mut mesh = Mesh::new();
            let mut d = Draw::new(&mut mesh, &m, &theme);
            draw_correlation(&mut d, Rect::new(0.0, 0.0, 200.0, 24.0), Some(r));
            mesh.vertex_count()
        };
        assert_eq!(drawn(-0.004), drawn(0.004));
        assert_eq!(drawn(-0.004), drawn(0.0));
        assert!(drawn(0.02) > drawn(0.0));
        assert_eq!(correlation_text(Some(-0.0)), "r 0.00");
        assert_eq!(correlation_text(Some(-0.25)), "r -0.25");
    }

    /// **A long trail goes through the points of a short one**: the newest
    /// pairs are the same line, and what is older is pairs of the signal, never
    /// joined to one another.
    #[test]
    fn a_long_trail_is_the_short_one_s_figure_and_points_before_it() {
        let l = |i: usize| (i as f32 * 0.044).sin();
        let r = |i: usize| (i as f32 * 0.066).sin();
        let long = window(48_000, l, r);
        assert_eq!(long.line.len(), 2 * MAX_PAIRS);
        assert!(long.older.len() <= 2 * MAX_PAIRS && long.every > 1);
        for (k, pair) in long.older.chunks(2).enumerate() {
            let at = k * long.every;
            assert_eq!(pair, [l(at), r(at)]);
        }
        let from = 48_000 - MAX_PAIRS;
        assert_eq!(
            long.line,
            window(MAX_PAIRS, |i| l(from + i), |i| r(from + i)).line
        );
        let short = window(MAX_PAIRS, l, r);
        assert!(short.older.is_empty(), "the default trail is all line");
        assert_eq!(short.pairs(), MAX_PAIRS);
    }

    #[test]
    fn draws_trail_and_readout_for_a_stereo_window() {
        let w = window(
            256,
            |i| (i as f32 * 0.2).sin(),
            |i| (i as f32 * 0.2 + 1.0).sin(),
        );
        let mut mesh = Mesh::new();
        draw_phasescope(
            &mut Draw::new(&mut mesh, &Metrics::default(), &Theme::default()),
            Rect::new(0.0, 0.0, 200.0, 240.0),
            &w,
            Some(0.5),
            Some("phase"),
        );
        assert!(!mesh.is_empty(), "a stereo window draws geometry");
    }

    #[test]
    fn an_empty_window_draws_only_chrome() {
        let mut mesh = Mesh::new();
        draw_phasescope(
            &mut Draw::new(&mut mesh, &Metrics::default(), &Theme::default()),
            Rect::new(0.0, 0.0, 200.0, 240.0),
            &Trail::default(),
            None,
            None,
        );
        // The field, cross and correlation track still draw; it does not panic
        // and produces some geometry (the frame), just no trail.
        assert!(!mesh.is_empty());
    }

    #[test]
    fn odd_length_window_is_safe() {
        let mut mesh = Mesh::new();
        // Three floats = one full pair plus a stray; must not read out of range.
        draw_phasescope(
            &mut Draw::new(&mut mesh, &Metrics::default(), &Theme::default()),
            Rect::new(0.0, 0.0, 120.0, 160.0),
            &Trail {
                line: vec![0.1, 0.2, 0.3],
                ..Trail::default()
            },
            None,
            None,
        );
    }
}
