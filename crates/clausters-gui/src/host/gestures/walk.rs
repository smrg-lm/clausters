//! **The position cursor walked with the arrows**, and a selection made or
//! changed with Shift held: Home and End's neighbours ([`super::keys`]), over
//! the same view.
//!
//! A press is a step of one pixel, or of one sample where a sample is wider
//! than that, so what is placed is what can be seen moving. A key held goes
//! faster the longer it is held, up to a part of the view a second
//! ([`stride`]): the speed is of time and of the view, and not of how often a
//! platform repeats a key.

use crate::host::Host;
use crate::host::keymap::Verb;

use super::nav::{go_to, let_go_range, let_go_selection, locate_at, set_selection, show_place};
use super::{GestureCtx, GestureEffect, Gestures};

/// Two presses of one arrow this close are one held down, in milliseconds:
/// longer than the gap between two repeats, shorter than a finger's own.
const REPEAT_MS: f64 = 120.0;

/// How long a key is held until it goes as fast as it gets, in milliseconds.
const RAMP_MS: f64 = 3000.0;

/// How much of the view it then crosses a second.
const FASTEST: f64 = 0.5;

/// **How many pixels a press moves** in a view `wide` pixels across, the key
/// having been held `held` milliseconds and `since` the last one: one, and more
/// as the square of the time held, so the first moments are slow enough to
/// stop at a place.
fn stride(wide: f64, held: f64, since: f64) -> f64 {
    let ramp = (held / RAMP_MS).clamp(0.0, 1.0);
    (wide * FASTEST * ramp * ramp * since / 1000.0).max(1.0)
}

/// **A walk under way**: what the last press of an arrow left, read by the
/// next.
#[derive(Debug, Clone, Copy)]
pub(super) struct Walk {
    /// The view it is over.
    id: i32,
    verb: Verb,
    /// When its last press was, and how long the key was held by then.
    at: f64,
    held: f64,
    /// **Where the selection it makes is fixed, and the edge it moves**, for
    /// one that selects.
    span: Option<(f64, f64)>,
    /// Whether the selection is still to be let go of: the owner heard it as a
    /// sweep under way.
    open: bool,
}

impl Gestures {
    /// **An arrow over what is under the pointer** (as Home and End are, by
    /// [`Self::addressed`]): the cursor a step to its side, and the view with
    /// it where it goes out of sight. A selection is let go, the cursor left at
    /// its edge on that side.
    ///
    /// With Shift the selection moves its edge instead: from the cursor where
    /// there is none, and one a hand swept grows on the side of the arrow. The
    /// edge taken stays the one that moves, so the other arrow takes back what
    /// this one added, and past the fixed edge selects to its other side.
    pub(super) fn walk(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        verb: Verb,
        cx: f64,
        cy: f64,
    ) -> Option<Vec<GestureEffect>> {
        let forward = matches!(verb, Verb::CursorForward | Verb::SelectForward);
        let selects = matches!(verb, Verb::SelectBack | Verb::SelectForward);
        let (id, _) = Self::addressed(host, ctx, cx, cy)?;
        let key = host.timeline_key(id)?;
        // a multitrack's axis goes on past its last box, as a click there does
        let end = host.timeline_far(key);
        let state = host.timelines().state(key)?;
        let (span, cursor) = (state.nav.len, state.cursor().unwrap_or(0.0));
        let swept = state.selection().map(|(start, len)| (start, start + len));
        let wide = view_width(host, ctx, id)?;

        let last = self.walk.take().filter(|w| w.id == id);
        let since = last
            .filter(|w| w.verb == verb)
            .map(|w| (w, ctx.now_ms - w.at))
            .filter(|(_, gap)| (0.0..=REPEAT_MS).contains(gap));
        let held = since.map_or(0.0, |(w, gap)| w.held + gap);
        let pixels = stride(wide, held, since.map_or(0.0, |(_, gap)| gap));
        let step = (pixels * span / wide).round().max(1.0);
        let step = if forward { step } else { -step };

        let mut out = Vec::new();
        let mut walk = Walk {
            id,
            verb,
            at: ctx.now_ms,
            held,
            span: None,
            open: false,
        };
        if !selects {
            // the other arrows' selection is over
            if last.is_some_and(|w| w.open) {
                let_go_selection(host, &mut out, ctx.def_id, id);
            }
            let to = match swept {
                Some((from, to)) => {
                    if forward {
                        to
                    } else {
                        from
                    }
                }
                None => (cursor + step).clamp(0.0, end),
            };
            go_to(host, &mut out, ctx, id, to);
            self.walk = Some(walk);
            return Some(out);
        }
        let (fixed, edge) = last
            .and_then(|w| w.span)
            .filter(|(a, b)| swept == Some((a.min(*b), a.max(*b))))
            .or_else(|| swept.map(|(from, to)| if forward { (from, to) } else { (to, from) }))
            .unwrap_or((cursor, cursor));
        let to = (edge + step).clamp(0.0, end);
        walk.span = Some((fixed, to));
        if to == fixed {
            let_go_range(host, &mut out, ctx.def_id, id);
            locate_at(host, &mut out, ctx, id, to);
        } else {
            // a sweep is told by the samples it passed over, the last one in
            let (from, until) = (fixed.min(to), fixed.max(to));
            set_selection(host, &mut out, ctx.def_id, id, from, until - 0.5, None);
            walk.open = since.is_some();
            if !walk.open {
                let_go_selection(host, &mut out, ctx.def_id, id);
            }
        }
        show_place(host, &mut out, ctx.def_id, id, to);
        self.walk = Some(walk);
        Some(out)
    }

    /// **The selection of a key held is let go of**, as a sweep's is, once the
    /// key is up: what the owner hears of it until then is a sweep under way.
    /// The walk goes on from there if the arrow is pressed again.
    pub(super) fn end_walk(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        out: &mut Vec<GestureEffect>,
    ) {
        if let Some(walk) = self.walk.as_mut().filter(|w| w.open) {
            walk.open = false;
            let_go_selection(host, out, ctx.def_id, walk.id);
        }
    }

    /// Whether a selection waits to be let go of, so the front keeps ticking.
    pub(super) fn walking(&self) -> bool {
        self.walk.is_some_and(|w| w.open)
    }

    /// One tick of the front's clock: a key not repeated any more is up.
    pub(super) fn walk_elapsed(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        out: &mut Vec<GestureEffect>,
    ) {
        if self.walk.is_some_and(|w| ctx.now_ms - w.at > REPEAT_MS) {
            self.end_walk(host, ctx, out);
        }
    }
}

/// How many pixels across the axis of view `id` is drawn, its gutter out.
fn view_width(host: &Host, ctx: &GestureCtx, id: i32) -> Option<f64> {
    let placed = host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h)?;
    let view = placed.iter().find(|p| p.widget.id == Some(id))?;
    Some(f64::from((view.rect.w - view.indent).max(1.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A key held crosses a view in a few seconds and starts a pixel at a
    /// time**, at the same speed whatever the platform's rate of repeats.
    #[test]
    fn a_key_held_goes_faster_up_to_a_limit() {
        let crossed = |every: f64, secs: f64| {
            let (mut at, mut held) = (0.0, 0.0);
            while held < secs * 1000.0 {
                held += every;
                at += stride(1500.0, held, every);
            }
            at
        };
        assert_eq!(stride(1500.0, 0.0, 0.0), 1.0, "a press alone");
        assert!(crossed(33.0, 0.5) < 25.0, "slow enough to stop at a place");
        let (slow, fast) = (crossed(40.0, 5.0), crossed(16.0, 5.0));
        assert!((slow - fast).abs() < 0.1 * slow, "{slow} {fast}");
        assert!((1500.0..3500.0).contains(&slow), "{slow} in five seconds");
        let limit = stride(1500.0, 60_000.0, 33.0);
        assert_eq!(limit, stride(1500.0, RAMP_MS, 33.0));
    }
}
