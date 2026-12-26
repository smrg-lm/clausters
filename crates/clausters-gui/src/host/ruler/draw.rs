//! **How a ruler is drawn**: one strip of ticks against the edge that faces
//! what it measures, on either axis and on either side.
//!
//! A ruler is drawn the same way whatever it counts: a mark at each tick,
//! grown from the strip's edge that touches the content ([`RulerDir`]), and
//! the tick's label beyond the mark. Over or under a view that is a row of
//! marks along the strip's bottom or top edge with the labels centred on them;
//! beside a view it is the same thing turned on its side, the labels stacked
//! against the marks. The strip on a view's right is the mirror of the one on
//! its left, as the one under a view is the mirror of the one over it, so
//! which side a ruler stands on is a choice of the layout and never a second
//! drawing.

use super::{Ruler, Tick};
use crate::host::values::RulerDir;
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font::{self, Family};
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Color;

/// **The ink a ruler is drawn in**: the theme's ruler roles by default. A
/// ruler that stands over a picture instead of in a strip of its own -- a
/// layer's scale written inside the body it measures -- draws its labels on
/// the text plate and in the layer's own colour, so they read over whatever
/// is under them and say whose scale they are.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Look {
    /// The colour of its marks and labels, `None` for the theme's ruler ink.
    pub ink: Option<Color>,
    /// Whether each label stands on the text plate.
    pub plated: bool,
}

/// **Which edges of a row it shares with a row ruled beside it**: the rows
/// of a stack of channels, each ruled on its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Shared {
    /// The row above meets this one's top.
    pub top: bool,
    /// The row below meets this one's bottom.
    pub bottom: bool,
}

impl Shared {
    /// Row `index` of `rows` stacked edge to edge: every edge but the
    /// stack's own two is shared.
    pub(crate) fn of(index: usize, rows: usize) -> Shared {
        Shared {
            top: index > 0,
            bottom: index + 1 < rows,
        }
    }
}

/// **Draws `ticks` into `strip`**, measuring `ruled`: the content rectangle
/// whose axis the ticks are fractions of -- its width when the strip faces up
/// or down, its height (`frac` 0 at the bottom) when it faces left or right.
/// `ruler` says the scale, the way the strip faces and its ink, and
/// `shared` names the edges of a stacked row a label must keep clear of, so
/// two rows ruled one under the other rule the edge they share once.
///
/// The one drawing of every ruler: a view's own strips, a free-standing
/// ruler, a plot's, a scope's and a meter's ladder all come here.
pub(crate) fn ticks(
    d: &mut Draw,
    ruler: &Ruler<'_>,
    strip: Rect,
    ruled: Rect,
    ticks: &[Tick],
    shared: Shared,
) {
    match ruler.dir {
        RulerDir::Up | RulerDir::Down => {
            let held = (strip.x, strip.x + strip.w);
            horizontal(d, strip, ruled, ticks, ruler.dir, ruler.look, held);
        }
        RulerDir::Left | RulerDir::Right => vertical(d, ruler, strip, ruled, ticks, shared),
    }
}

/// Writes a label at `(x, y)` at `scale`, as `look` says: plain, or on the
/// text plate.
fn label(d: &mut Draw, text: &str, (x, y): (f32, f32), scale: f32, color: Color, look: Look) {
    if look.plated {
        let w = font::width_in(Family::Figures, text, scale);
        crate::host::graphics::plate_text(d, text, x, y, w, scale, color);
    } else {
        font::text_in(d.mesh, Family::Figures, text, x, y, scale, color);
    }
}

/// **How far past an end of a strip a tick may stand and still matter to what
/// the strip shows**, in device pixels: half the widest label, whose tick is
/// outside while the label reaches in, and the whole of two of them, where an
/// end of the axis holds a label that another in sight may have to yield to.
pub(super) fn label_reach(m: &Metrics) -> (f64, f64) {
    let line = f64::from(font::height(m.caption_scale));
    (5.0 * line, 16.0 * line)
}

/// A strip over or under its content: a mark against the edge `dir` names
/// (taller when labelled), the label centred on it and held between the two
/// x of `held` -- the strip's own ends, or those of the axis it moves along,
/// where a label the strip's end crosses is cut.
pub(super) fn horizontal(
    d: &mut Draw,
    strip: Rect,
    ruled: Rect,
    ticks: &[Tick],
    dir: RulerDir,
    look: Look,
    held: (f32, f32),
) {
    let scale = d.m.caption_scale;
    let text_h = font::height(scale);
    let (line, text) = (
        look.ink.unwrap_or(d.theme.ruler_line),
        look.ink.unwrap_or(d.theme.ruler_text),
    );
    // where the last label drawn ends: one an end of the strip presses onto
    // its neighbour is dropped, its tick kept, as a vertical strip drops one
    let mut drawn_to = f32::NEG_INFINITY;
    for tick in ticks {
        let x = ruled.x + ruled.w * tick.frac as f32;
        let h = if tick.label.is_some() {
            d.m.tick_h
        } else {
            d.m.tick_h * 0.5
        };
        // The tick grows from the strip's near edge inward, and the label
        // stands on the far side of it -- mirrored, so the row reads the same
        // either way up.
        let (ty, ly) = if dir == RulerDir::Up {
            (strip.y, strip.y + d.m.tick_label_top)
        } else {
            (
                strip.y + strip.h - h,
                strip.y + strip.h - d.m.tick_label_top - text_h,
            )
        };
        if (-1e-9..=1.0 + 1e-9).contains(&tick.frac) {
            d.mesh.rect(Rect::new(x, ty, d.m.divider_w, h), line);
        }
        if let Some(text_of) = &tick.label {
            let w = font::width_in(Family::Figures, text_of, scale);
            let lx = (x - w * 0.5).clamp(held.0, (held.1 - w).max(held.0));
            if lx < drawn_to + d.m.gap {
                continue;
            }
            drawn_to = lx + w;
            let (left, right) = (strip.x, strip.x + strip.w);
            if drawn_to <= left || lx >= right {
                continue;
            }
            if lx >= left && drawn_to <= right {
                label(d, text_of, (lx, ly), scale, text, look);
                continue;
            }
            // cut at the strip's end, across it only
            let kept = d.mesh.clip();
            let (top, tall) = kept.map_or((strip.y, strip.h), |c| (c.y, c.h));
            let cut = Rect::new(left, top, strip.w, tall);
            d.mesh
                .set_clip(Some(kept.map_or(cut, |c| c.intersect(cut))));
            label(d, text_of, (lx, ly), scale, text, look);
            d.mesh.set_clip(kept);
        }
    }
}

/// A strip beside its content: a mark against the edge facing it (longer
/// when labelled), the label beyond the mark and kept inside the strip.
///
/// **The labels are one column of numbers**, whichever side the strip is on:
/// as wide as the widest of them, with a sign's room where the scale has
/// negative numbers ([`Scale::signed`](super::Scale::signed)), each written
/// against its right edge, so units stand under units and a sign is to the
/// left of the digits instead of moving them.
fn vertical(
    d: &mut Draw,
    ruler: &Ruler<'_>,
    strip: Rect,
    row: Rect,
    ticks: &[Tick],
    shared: Shared,
) {
    let Ruler {
        scale, dir, look, ..
    } = *ruler;
    let signed = scale.signed();
    if row.h <= 4.0 {
        return;
    }
    // **The strip is as wide as it is, and its labels fit it**: where a
    // window's numbers need more digits than the strip holds at the caption's
    // size, they are written smaller, together, rather than the strip
    // growing and moving the picture beside it.
    let widest = |scale: f32| {
        ticks
            .iter()
            .filter_map(|t| t.label.as_deref())
            .map(|text| {
                let sign = font::sign_w(if signed { "-0" } else { text }, scale);
                font::width_in(Family::Figures, text, scale) - font::sign_w(text, scale) + sign
            })
            .fold(0.0, f32::max)
    };
    let room = (strip.w - d.m.tick_label_gap).max(0.0);
    let full = widest(d.m.caption_scale);
    let scale = d.m.caption_scale * (room / full.max(room)).min(1.0);
    let column = widest(scale).min(room);
    let line = font::height(scale);
    let tops = label_tops(
        row,
        (strip.y, strip.y + strip.h),
        ticks,
        line,
        d.m.gap,
        shared,
    );
    let (ink, text) = (
        look.ink.unwrap_or(d.theme.ruler_line),
        look.ink.unwrap_or(d.theme.ruler_text),
    );
    // The edge that faces the content: the strip's right one when the content
    // is on its right, its left one when the strip stands on the content's
    // right.
    let edge = if dir == RulerDir::Right {
        strip.x + strip.w
    } else {
        strip.x
    };
    for (tick, top) in ticks.iter().zip(tops) {
        let y = row.y + row.h * (1.0 - tick.frac as f32);
        let w = if tick.label.is_some() {
            d.m.tick_v
        } else {
            d.m.tick_v * 0.5
        };
        let tick_x = if dir == RulerDir::Right {
            edge - w
        } else {
            edge
        };
        d.mesh.rect(Rect::new(tick_x, y, w, d.m.divider_w), ink);
        if let (Some(text_of), Some(ty)) = (tick.label.as_ref(), top) {
            let lw = font::width_in(Family::Figures, text_of, scale);
            let lx = if dir == RulerDir::Right {
                (edge - d.m.tick_label_gap - lw).max(strip.x)
            } else {
                edge + d.m.tick_label_gap + column - lw
            };
            label(d, text_of, (lx, ty), scale, text, look);
        }
    }
}

/// **The top of each label `ticks` draws beside `row`**, in order, `None`
/// for a tick drawn bare. A label is placed where its tick puts it and kept
/// inside the row, or inside `room` (the strip's top and bottom) where the
/// strip reaches past the row; one a **shared** edge would have to push, or that comes
/// closer to it than half the clear space between two labels, is dropped
/// and its tick stays -- so the labels of two stacked rows keep the space
/// the labels of one row keep, and the edge they share is ruled once, by
/// the row whose label clears it. One an end of the row pushes onto the label
/// beside it is dropped too, as a strip under its content drops it.
pub(super) fn label_tops(
    row: Rect,
    room: (f32, f32),
    ticks: &[Tick],
    line: f32,
    gap: f32,
    shared: Shared,
) -> Vec<Option<f32>> {
    // **A row shorter than one caption keeps its ticks and drops their
    // labels** -- the rule a squeezed control already follows
    // ([`crate::host::graphics::controls::label_height`]): a line that does not
    // fit is a drawing that lies, while a tick with no number is merely terser.
    // It is also what keeps the placement below well-formed: the label's band
    // is `row.y ..= row.y + row.h - line`, which inverts exactly here.
    let labelled = row.h >= line;
    let clear = gap * 0.5;
    // where each label is, and whether its tick put it there
    let placed: Vec<Option<(f32, bool)>> = ticks
        .iter()
        .map(|tick| {
            tick.label.as_ref().filter(|_| labelled)?;
            let y = row.y + row.h * (1.0 - tick.frac as f32);
            // centred on its tick
            let top = y - line * 0.5;
            if (shared.top && top < row.y + clear)
                || (shared.bottom && top + line > row.y + row.h - clear)
            {
                return None;
            }
            let (over, under) = (room.0.min(row.y), room.1.max(row.y + row.h));
            let kept = top.clamp(over, under - line);
            Some((kept, kept == top))
        })
        .collect();
    let mut tops: Vec<Option<f32>> = placed
        .iter()
        .map(|at| at.filter(|&(_, own)| own).map(|(top, _)| top))
        .collect();
    for (i, at) in placed.into_iter().enumerate() {
        if let Some((top, false)) = at
            && !tops
                .iter()
                .flatten()
                .any(|other| (other - top).abs() < line)
        {
            tops[i] = Some(top);
        }
    }
    tops
}
