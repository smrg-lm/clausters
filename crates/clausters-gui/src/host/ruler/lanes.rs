//! **The lanes of a time ruler**: the rows a strip stacks beside its ticks,
//! one for each kind of thing the axis states along it (its markers, its
//! spans), written once for every time ruler, a free-standing one or one a
//! view reserves at its own edge.
//!
//! A strip is the row of its ticks, [`Metrics::ruler_h`] thick, and a lane
//! for each [`Lane`] its axis states, stacked away from the ticks in the
//! order [`Lane::ALL`] gives: the first stands against the ticks, so what it
//! points at (a marker's moment) touches the row it points into, and the
//! last is along the strip's far edge. **A lane is there because the axis
//! states the kind, never because of what it holds**: a ruler given an empty
//! list keeps its lane, so the first item added moves nothing else on the
//! strip, and one given none has no lane at all.
//!
//! A kind of its own is added here (a lane for a meter's changes, say): a
//! variant of [`Lane`], what states it on an axis (`EditorProps::lanes`), and
//! its drawing beside the others'. Everything that sizes a strip or finds a
//! lane in it (the layout, the drawing, the hit test, the gestures) asks
//! [`thickness`] and [`split`], so it follows without being told.

use clausters_gui_draw::font;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

use crate::host::values::RulerDir;

/// **A kind of thing a time ruler carries in a lane of its own.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lane {
    /// The labelled points on the axis, each an arrow pointing at its moment
    /// in the row of the ticks.
    Markers,
    /// The labelled stretches of the axis, each a box over what it covers.
    Spans,
}

impl Lane {
    /// Every kind, in the order the lanes stack away from the ticks.
    pub(crate) const ALL: [Lane; 2] = [Lane::Markers, Lane::Spans];
}

/// **How tall a lane is**: a caption tall with a divider above and below
/// it, the size a span's name is drawn at and a marker's arrow fills.
pub(crate) fn lane_h(m: &Metrics) -> f32 {
    (font::height(m.caption_scale) + 2.0 * m.divider_w).round()
}

/// **The lanes kept for the kinds `stated` says an axis states**, in the
/// order they stack away from the ticks.
pub(crate) fn of(stated: impl Fn(Lane) -> bool) -> Vec<Lane> {
    Lane::ALL.into_iter().filter(|lane| stated(*lane)).collect()
}

/// **How thick a time ruler's strip is** across its axis: the row of its
/// ticks and one of `lanes` each.
pub(crate) fn thickness(lanes: &[Lane], m: &Metrics) -> f32 {
    m.ruler_h + lanes.len() as f32 * lane_h(m)
}

/// **A strip, laid out**: the row of its ticks and each lane's rectangle.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Split {
    /// Where the ticks and their numbers are drawn.
    pub ticks: Rect,
    /// Each lane the axis keeps, from the ticks outward.
    pub lanes: Vec<(Lane, Rect)>,
}

impl Split {
    /// The rectangle of `lane`, where the axis keeps one.
    pub(crate) fn lane(&self, lane: Lane) -> Option<Rect> {
        self.lanes.iter().find(|(l, _)| *l == lane).map(|(_, r)| *r)
    }
}

/// **Lays `strip` out**: the ticks against the edge `dir` names, and each
/// of `lanes` stacked away from them in its order. A strip shorter than it
/// wants keeps its ticks readable: they keep their row, or half the strip
/// where it is shorter than twice that, and the lanes draw thinner.
pub(crate) fn split(strip: Rect, dir: RulerDir, lanes: &[Lane], m: &Metrics) -> Split {
    let kinds = lanes;
    if kinds.is_empty() {
        return Split {
            ticks: strip,
            lanes: Vec::new(),
        };
    }
    let n = kinds.len() as f32;
    let ticks_least = m.ruler_h.min(strip.h * 0.5);
    let each = lane_h(m).min((strip.h - ticks_least) / n).max(0.0);
    let down = dir != RulerDir::Up;
    let ticks_h = (strip.h - n * each).max(0.0);
    // the ticks hug the edge facing what the strip measures: the bottom of a
    // strip over its content (`down`), the top of one under it
    let ticks = if down {
        Rect::new(strip.x, strip.y + strip.h - ticks_h, strip.w, ticks_h)
    } else {
        Rect::new(strip.x, strip.y, strip.w, ticks_h)
    };
    let lanes = kinds
        .iter()
        .copied()
        .enumerate()
        .map(|(i, lane)| {
            let away = ticks_h + i as f32 * each;
            let y = if down {
                strip.y + strip.h - away - each
            } else {
                strip.y + away
            };
            (lane, Rect::new(strip.x, y, strip.w, each))
        })
        .collect();
    Split { ticks, lanes }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: [Lane; 2] = Lane::ALL;

    /// **Each lane adds its height to the strip**; an axis that states none
    /// is the row of its ticks alone.
    #[test]
    fn a_lane_is_kept_for_each_kind_stated() {
        let m = Metrics::default();
        assert_eq!(thickness(&[], &m), m.ruler_h);
        assert_eq!(thickness(&[Lane::Markers], &m), m.ruler_h + lane_h(&m));
        assert_eq!(thickness(&BOTH, &m), m.ruler_h + 2.0 * lane_h(&m));
        assert_eq!(of(|l| l == Lane::Spans), vec![Lane::Spans]);
        assert_eq!(of(|_| true), BOTH.to_vec(), "markers first, by the ticks");
    }

    /// **The markers stand against the ticks and the spans along the far
    /// edge**, on either side a strip faces, and the ticks keep the row they
    /// have with no lane at all.
    #[test]
    fn the_lanes_stack_away_from_the_ticks() {
        let m = Metrics::default();
        for dir in [RulerDir::Down, RulerDir::Up] {
            let strip = Rect::new(0.0, 100.0, 500.0, thickness(&BOTH, &m));
            let s = split(strip, dir, &BOTH, &m);
            let (marks, spans) = (s.lane(Lane::Markers).unwrap(), s.lane(Lane::Spans).unwrap());
            assert_eq!(s.ticks.h, m.ruler_h, "{dir:?}");
            if dir == RulerDir::Down {
                assert_eq!(s.ticks.y + s.ticks.h, strip.y + strip.h);
                assert_eq!(marks.y + marks.h, s.ticks.y);
                assert_eq!(spans.y, strip.y);
            } else {
                assert_eq!(s.ticks.y, strip.y);
                assert_eq!(marks.y, s.ticks.y + s.ticks.h);
                assert_eq!(spans.y + spans.h, strip.y + strip.h);
            }
        }
    }

    /// **A squeezed strip keeps its ticks readable**: at least half of it.
    #[test]
    fn a_squeezed_strip_keeps_half_for_its_ticks() {
        let m = Metrics::default();
        let s = split(
            Rect::new(0.0, 0.0, 500.0, m.ruler_h),
            RulerDir::Down,
            &BOTH,
            &m,
        );
        assert!(s.ticks.h >= m.ruler_h * 0.5 - 1e-3);
    }
}
