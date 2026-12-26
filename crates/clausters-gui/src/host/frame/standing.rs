//! **What stands over a window's widgets**: the scroll bars, over what they
//! scroll, and what the hand is doing over a dock. It is over what moves too
//! (a meter, a playhead), and what moves is drawn after the picture, again
//! on every tick, so this is drawn in two halves cut along whole pixels:
//!
//! - where a live layer may draw, over the live layers, in a batch of its own
//!   ([`Live::standing`]);
//! - everywhere else, in the picture, kept with it.
//!
//! Each pixel of it is drawn once, in one of the two: it is translucent, and
//! drawn in both it would be there twice. The half over the live layers lies
//! inside the elements that have one, so the boxes a tick draws
//! ([`super::underlay::plan`]) do not grow to a whole bar beside a meter that
//! meets a corner of it.

use super::draw::{draw_bars, draw_docks};
use super::items::Collected;
use super::{FrameInputs, LivePlace, scroll, underlay};
use crate::host::layout;
use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Theme;

/// **What a tick draws over the kept picture**: the live layers, and over
/// them what stands over the widgets.
#[derive(Default)]
pub(super) struct Live {
    pub(super) moving: Mesh,
    pub(super) standing: Mesh,
}

impl Live {
    /// Whether both draw what `other`'s do ([`Mesh::near`]).
    pub(super) fn near(&self, other: &Self, slack: f32) -> bool {
        self.moving.near(&other.moving, slack) && self.standing.near(&other.standing, slack)
    }

    /// Where the triangles of both lie ([`Mesh::triangle_bounds`]).
    pub(super) fn triangle_bounds(&self) -> Vec<[f32; 4]> {
        let mut out = self.moving.triangle_bounds();
        out.extend(self.standing.triangle_bounds());
        out
    }
}

/// **Where the live layers of `places` may draw**, in whole pixels.
pub(super) fn regions(places: &[LivePlace]) -> Vec<[f32; 4]> {
    places
        .iter()
        .filter_map(|p| region(p.rect, p.clip))
        .collect()
}

/// `rect` cut by `clip` and rounded out to whole pixels, which is where the
/// two halves are cut: an edge between pixels would show as a seam.
fn region(rect: Rect, clip: Option<Rect>) -> Option<[f32; 4]> {
    let r = clip.map_or(rect, |c| c.intersect(rect));
    (r.w > 0.0 && r.h > 0.0).then(|| {
        [
            r.x.floor(),
            r.y.floor(),
            (r.x + r.w).ceil(),
            (r.y + r.h).ceil(),
        ]
    })
}

/// **What stands over the widgets of `placed`, drawn whole** into `into`:
/// for a batch that already holds what moves.
pub(super) fn whole(
    into: &mut Mesh,
    placed: &[layout::Placed],
    inputs: &FrameInputs,
    theme: &Theme,
) {
    draw_bars(into, placed, inputs, theme);
    draw_docks(into, placed, theme);
}

/// **What stands over the widgets of `placed`, in its two halves**: what the
/// picture holds, into `still`, and what is drawn over the live layers,
/// answered. `lives` is where the elements' live layers draw ([`regions`]);
/// the playheads of the timelines in `collected` are added to it.
pub(super) fn halves(
    still: &mut Mesh,
    placed: &[layout::Placed],
    lives: &[[f32; 4]],
    collected: Option<&Collected>,
    inputs: &FrameInputs,
    theme: &Theme,
) -> Mesh {
    let mut all = Mesh::new();
    whole(&mut all, placed, inputs, theme);
    let mut over = Mesh::new();
    if all.is_empty() {
        return over;
    }
    let bounds = underlay::join(&all.triangle_bounds(), 0.0);
    let heads = collected.map(Collected::head_regions).unwrap_or_default();
    let heads = heads.into_iter().filter_map(|(r, clip)| region(r, clip));
    let met: Vec<[f32; 4]> = lives
        .iter()
        .copied()
        .chain(heads)
        .filter(|r| {
            bounds
                .iter()
                .any(|b| r[0] < b[2] && b[0] < r[2] && r[1] < b[3] && b[1] < r[3])
        })
        .collect();
    if met.is_empty() {
        still.append(&all);
        return over;
    }
    let met = scroll::disjoint(met);
    let rest = met.iter().fold(vec![around(&bounds)], |left, r| {
        left.into_iter().flat_map(|p| scroll::cut(p, r)).collect()
    });
    for (into, boxes) in [(&mut over, &met), (still, &rest)] {
        for b in boxes {
            into.set_clip(Some(Rect::new(b[0], b[1], b[2] - b[0], b[3] - b[1])));
            into.append_cut(&all);
        }
        into.set_clip(None);
    }
    over
}

/// The one box around `bounds`, in whole pixels.
fn around(bounds: &[[f32; 4]]) -> [f32; 4] {
    let b = bounds.iter().fold(
        [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        |a: [f32; 4], b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        },
    );
    [b[0].floor(), b[1].floor(), b[2].ceil(), b[3].ceil()]
}
