//! **A frame that moves the picture**: what a window draws when the host
//! moved a navigation group's view (the follow of the playing cursor, an
//! edge a drag is held against), with what else changed beside the move
//! drawn as a frame of parts draws it ([`super::parts::changed`]).
//!
//! Drawn whole, a view that follows continuously would lay the window out
//! and draw every element again on every tick. Each member of a group says
//! which part of its rect moves with the axis ([`Element::scrolls`]), so the
//! kept picture ([`super::underlay`]) is moved instead:
//!
//! 1. **The plan** ([`plan`]): for each member's body, the pixels the view
//!    moved by, which are whole ones (a continuous follow is held to whole
//!    pixels of the axis, `Follow::start_for`), the rect of the picture that
//!    lands moved, and the strips it uncovered, with what is pinned near
//!    either end of the body (a margin the element names) drawn again too.
//!    A view that moved by part of a pixel or changed its zoom, a member
//!    that cannot say, a dialog, or a band or a menu over what moves, and
//!    the frame is a whole one.
//! 2. **The strips**, each a picture of the window drawn within it
//!    ([`super::picture_of`]): laid out whole, every widget's clip narrowed
//!    to the strip, so what does not reach it draws nothing and what culls
//!    by its clip draws only what lies there.
//! 3. **On the card** ([`super::underlay::Underlay::begin_scroll`] and the
//!    rest): the picture copied into the second texture, the moved rects at
//!    their shift; each strip drawn multisampled and resolved in a small
//!    texture of its own and copied into its place; the two textures
//!    swapped. Then the frame is a frame of what moves over the new
//!    picture.
//!
//! **It is the whole frame's picture**: every widget that reaches a strip
//! is drawn there in the order a whole frame draws it, over the same
//! clear, and the rest of a moved body is what a whole frame draws at the
//! new view moved by whole pixels. A test draws one of each and compares
//! them (`a_scrolled_frame_is_the_whole_frame`).
//!
//! [`Element::scrolls`]: crate::host::widget::Element::scrolls

use super::underlay::{self, PxBox};
use super::*;

/// Device pixels a strip reaches past the body it is of, for what is drawn
/// across the body's edge.
const PAD: f32 = 2.0;

/// **One rect of the picture a scroll moves**: where it lands, and by how
/// many pixels across.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shift {
    pub(super) to: PxBox,
    pub(super) dx: i32,
}

impl Shift {
    /// Where `r`, in the picture before the move, lands when it lies in
    /// what this moves: `None` when it does not.
    pub(super) fn carries(&self, r: Rect) -> Option<Rect> {
        let [x, y, w, h] = self.to.map(|v| v as f32);
        let from = Rect::new(x - self.dx as f32, y, w, h);
        let overlap = from.intersect(r);
        (overlap.w > 0.0 && overlap.h > 0.0).then(|| Rect::new(r.x + self.dx as f32, r.y, r.w, r.h))
    }
}

/// **What a scroll frame does**: the rects it moves, the strips it draws,
/// and the view each group's members stand at after it.
#[derive(Debug, Default)]
pub(super) struct Plan {
    pub(super) shifts: Vec<Shift>,
    pub(super) strips: Vec<PxBox>,
    /// Which of the kept [`Moving`] rects moved, and the view they show now.
    moved: Vec<(usize, View)>,
}

/// **What a scroll of the window kept in `kept` does**, with the groups'
/// views as `inputs` holds them now, in a framebuffer of `fb`; `None` where
/// the frame has to be a whole one.
pub(super) fn plan(kept: &Kept, inputs: &FrameInputs, fb: (u32, u32)) -> Option<Plan> {
    if kept.inside.is_some() || kept.dialog.is_some() {
        return None;
    }
    let (fw, fh) = (fb.0 as f32, fb.1 as f32);
    let mut out = Plan::default();
    let mut strips: Vec<[f32; 4]> = Vec::new();
    for (i, m) in kept.moving.iter().enumerate() {
        let now = inputs.world.timelines.state(m.key)?.nav;
        if now.start == m.nav.start && now.len == m.nav.len {
            continue;
        }
        if kept.fixed.contains(&m.key) || (now.len - m.nav.len).abs() > m.nav.len * 1e-9 {
            return None;
        }
        let body = m.scrolls.body;
        let moved = (m.nav.start - now.start) / m.nav.len * f64::from(body.w);
        // what of the body is in the picture: a window narrower than what it
        // lays out holds none of it past its edge, so nothing there moves
        let body = body.intersect(Rect::new(0.0, 0.0, fw, fh));
        let dx = moved.round();
        out.moved.push((i, now));
        // a body of another width than the one the view is held to moves
        // by part of a pixel: drawn again, all of it
        let whole = (moved - dx).abs() <= 0.01;
        if whole && dx == 0.0 {
            continue;
        }
        let dx = if whole { dx as f32 } else { f32::INFINITY };
        // whole pixels: what a body's edge cuts through is drawn again, and
        // what is drawn across an end of it (an outline at the end of the
        // lanes, its antialiased fringe) with it
        let (x0, x1) = (
            (body.x.floor() - PAD).max(0.0),
            ((body.x + body.w).ceil() + PAD).min(fw),
        );
        // the rows a body's edge cuts through move with it: what else is in
        // them is its containers' ground, the same all along the axis, or a
        // widget the frame found over the body ([`super::items`]), whose rows
        // are drawn again
        let (y0, y1) = (body.y.floor().max(0.0), (body.y + body.h).ceil().min(fh));
        let (in_y0, in_y1) = (y0, y1);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        // what lands moved: the body less what is pinned near its ends, where
        // what it was moved from was in it too
        let margin = m.scrolls.margin.max(0.0);
        let to0 = ((body.x + margin).ceil() + dx.max(0.0)).max(x0);
        let to1 = ((body.x + body.w - margin).floor() + dx.min(0.0)).min(x1);
        if !dx.is_finite() || to1 - to0 < 1.0 || in_y1 - in_y0 < 1.0 {
            strips.push([x0, y0, x1, y1]);
            continue;
        }
        out.shifts.push(Shift {
            to: [
                to0 as u32,
                in_y0 as u32,
                (to1 - to0) as u32,
                (in_y1 - in_y0) as u32,
            ],
            dx: dx as i32,
        });
        strips.extend(
            [[x0, y0, to0, y1], [to1, y0, x1, y1]]
                .into_iter()
                .filter(|s| s[2] > s[0] && s[3] > s[1]),
        );
    }
    out.strips = pixel_boxes(strips, fb);
    // the bands and the menus are in the picture, over what moves
    let meets = |b: &PxBox| meets_over(b, &kept.over);
    if out.shifts.iter().any(|s| meets(&s.to)) || out.strips.iter().any(meets) {
        return None;
    }
    Some(out)
}

/// Whether `b` meets one of the rects (`[x0, y0, x1, y1]`) drawn `over`
/// the picture: a band or a menu, which a frame that draws part of the
/// picture again would draw under.
pub(super) fn meets_over(b: &PxBox, over: &[[f32; 4]]) -> bool {
    let (x0, y0) = (b[0] as f32, b[1] as f32);
    let (x1, y1) = (x0 + b[2] as f32, y0 + b[3] as f32);
    over.iter()
        .any(|o| x0 < o[2] && o[0] < x1 && y0 < o[3] && o[1] < y1)
}

/// **`rects` (`[x0, y0, x1, y1]`) joined ([`joined`]), rounded out to the
/// whole pixels of a framebuffer of `fb` and cut apart where they still
/// meet ([`disjoint`])**:
/// what a frame draws again.
pub(super) fn pixel_boxes(rects: Vec<[f32; 4]>, (fw, fh): (u32, u32)) -> Vec<PxBox> {
    let (fw, fh) = (fw as f32, fh as f32);
    let rounded = joined(rects)
        .iter()
        .map(|b| [b[0].floor(), b[1].floor(), b[2].ceil(), b[3].ceil()])
        .collect();
    disjoint(rounded)
        .iter()
        .filter_map(|b| {
            let (x0, y0) = (b[0].floor().max(0.0), b[1].floor().max(0.0));
            let (x1, y1) = (b[2].ceil().min(fw), b[3].ceil().min(fh));
            (x1 > x0 && y1 > y0).then_some([
                x0 as u32,
                y0 as u32,
                (x1 - x0) as u32,
                (y1 - y0) as u32,
            ])
        })
        .collect()
}

/// **`strips` joined where a picture drawn over both costs about what two
/// would**: two that meet or touch, whose union adds little to what they
/// cover ([`JOIN_AREA`], [`JOIN_SHARE`]) -- the ends of bodies stacked one over another become one column
/// each, and a row a fractional edge leaves across a body stays a row
/// rather than taking the whole body in with the ends it touches.
fn joined(mut strips: Vec<[f32; 4]>) -> Vec<[f32; 4]> {
    let area = |b: &[f32; 4]| (b[2] - b[0]) * (b[3] - b[1]);
    let union = |a: &[f32; 4], b: &[f32; 4]| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    };
    let touch = |a: &[f32; 4], b: &[f32; 4]| {
        a[0] <= b[2] + 1.0 && b[0] <= a[2] + 1.0 && a[1] <= b[3] + 1.0 && b[1] <= a[3] + 1.0
    };
    'join: loop {
        for i in 0..strips.len() {
            for j in i + 1..strips.len() {
                let (a, b) = (strips[i], strips[j]);
                let u = union(&a, &b);
                let added = area(&u) - area(&a) - area(&b);
                if touch(&a, &b) && added <= JOIN_AREA.max(JOIN_SHARE * (area(&a) + area(&b))) {
                    strips[i] = u;
                    strips.swap_remove(j);
                    continue 'join;
                }
            }
        }
        return strips;
    }
}

/// **`boxes` cut so that no two meet**, each later one less what the ones
/// before it cover. The rects of a frame are drawn from one picture each
/// and uploaded as one mesh that each rect's viewport cuts, so where two
/// met, what is translucent there would be drawn once by each. What two
/// that meet would cost joined was joined before ([`joined`]), so what
/// meets here is mostly an edge a rounding out overlapped: of the two, the
/// one cut in fewer pieces gives way (a box the other crosses whole is
/// trimmed by it, in one piece), and a box is cut in up to four only where
/// the other bites into it, since each piece is a walk over the window.
fn disjoint(boxes: Vec<[f32; 4]>) -> Vec<[f32; 4]> {
    let mut out: Vec<[f32; 4]> = Vec::new();
    for b in boxes {
        let mut pieces = vec![b];
        let mut at = 0;
        while at < out.len() {
            let o = out[at];
            // whichever of the two is cut in fewer pieces gives way
            let ours: Vec<[f32; 4]> = pieces.iter().flat_map(|p| cut(*p, &o)).collect();
            let theirs = pieces.iter().fold(vec![o], |left, p| {
                left.into_iter().flat_map(|q| cut(q, p)).collect()
            });
            if theirs.len() < ours.len() {
                out.splice(at..=at, theirs.iter().copied());
                at += theirs.len();
            } else {
                pieces = ours;
                at += 1;
            }
        }
        out.extend(pieces);
    }
    out
}

/// `p` less what `o` covers of it, in as few boxes as that takes.
fn cut(p: [f32; 4], o: &[f32; 4]) -> Vec<[f32; 4]> {
    if p[0] >= o[2] || o[0] >= p[2] || p[1] >= o[3] || o[1] >= p[3] {
        return vec![p];
    }
    let (across_x, across_y) = (o[0] <= p[0] && o[2] >= p[2], o[1] <= p[1] && o[3] >= p[3]);
    // crossed whole one way: what is left is one box, or two either side
    let kept: Vec<[f32; 4]> = if across_x {
        vec![[p[0], p[1], p[2], o[1]], [p[0], o[3], p[2], p[3]]]
    } else if across_y {
        vec![[p[0], p[1], o[0], p[3]], [o[2], p[1], p[2], p[3]]]
    } else {
        // above, below, then left and right in the rows between
        let (y0, y1) = (p[1].max(o[1]), p[3].min(o[3]));
        vec![
            [p[0], p[1], p[2], y0],
            [p[0], y1, p[2], p[3]],
            [p[0], y0, o[0].max(p[0]), y1],
            [o[2].min(p[2]), y0, p[2], y1],
        ]
    };
    kept.into_iter()
        .filter(|q| q[2] > q[0] && q[3] > q[1])
        .collect()
}

/// The pixels a join of two strips may add to what they cover, at least.
const JOIN_AREA: f32 = 1024.0;

/// What a join may add, as a share of what the two cover: every strip is
/// a walk of the placed tree, which costs more than the pixels drawn over
/// (the ends of a ruler over the ends of lanes, of different margins, are
/// one column).
const JOIN_SHARE: f32 = 0.5;

/// **A scroll frame's picture**: the plan made, the strips drawn and the
/// kept picture moved on the card, what is kept brought up to the views as
/// they stand. Answers the live layers to draw over the new picture, or
/// `None`, having changed nothing, where the frame has to be a whole one.
pub(super) fn scroll(
    over: OverKept<'_>,
    tree: &Widget,
    inputs: &FrameInputs,
    theme: &Theme,
) -> Option<Mesh> {
    let fb = (over.gpu.config.width.max(1), over.gpu.config.height.max(1));
    let plan = plan(&over.batches.kept, inputs, fb);
    let plan = plan?;
    let started = web_time::Instant::now();
    // laid out once: every strip is drawn from the same placements
    let mut laid = lay_out(tree, inputs, fb);
    let layout = laid.layout;
    // a picture is moved over the layout it was drawn in, and no other: a
    // widget placed elsewhere since (a gutter that grew, a panel shown) is
    // a whole frame's
    if laid.placements() != over.batches.kept.layout {
        return None;
    }
    // **what changed beside the move**, drawn with the strips: what the
    // doors marked, what reads what changed, what a hand holds
    let moved: Vec<_> = plan
        .moved
        .iter()
        .map(|(i, _)| over.batches.kept.moving[*i].key)
        .collect();
    let super::parts::Changed {
        rects: changes,
        seen,
        held,
    } = super::parts::changed(
        &over.batches.kept,
        &laid,
        inputs,
        theme,
        &moved,
        &plan.shifts,
    )?;
    if changes.len() + plan.strips.len() > 2 * rects::MAX_RECTS
        || changes
            .iter()
            .any(|b| meets_over(b, &over.batches.kept.over))
    {
        return None;
    }
    // one set of rects, apart: a strip and a change may meet
    let strips = pixel_boxes(
        plan.strips
            .iter()
            .chain(&changes)
            .map(|b| {
                let (x, y) = (b[0] as f32, b[1] as f32);
                [x, y, x + b[2] as f32, y + b[3] as f32]
            })
            .collect(),
        fb,
    );
    let places = Some(laid.places.take()?);
    let limit = over.gpu.device.limits().max_texture_dimension_2d;
    let prepared = rects::prepare(
        &laid,
        tree,
        inputs,
        theme,
        over.waveforms,
        over.spectrograms,
        &strips,
        limit,
    )?;
    let kept_places = places.as_deref().unwrap_or(&over.batches.kept.places);
    let live = live_over_kept(
        over.batches,
        kept_places,
        over.waveforms,
        over.spectrograms,
        tree,
        inputs,
        theme,
    )?;
    // the frame after this one draws the live layers in boxes over the
    // picture, never the over.batches, which are behind it
    underlay::plan(&live, &over.batches.kept.over, fb)?;
    over.batches.cost.layout = layout;
    over.batches.cost.build = started.elapsed().saturating_sub(layout);
    let uploading = web_time::Instant::now();
    let clear = over
        .batches
        .kept
        .clear
        .unwrap_or_else(|| clear_color(theme));
    let mut encoder = over
        .gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("gui scroll"),
        });
    over.batches.underlay.begin_scroll(
        &over.gpu.device,
        &over.gpu.queue,
        &mut encoder,
        &plan.shifts,
    );
    // submitted here: the scroll's end binds the picture's copy anew, which
    // the move it recorded reads
    let (uploaded, _) = rects::draw(
        over.gpu,
        over.renderers,
        &mut over.batches.underlay,
        &over.batches.base,
        over.spectrograms,
        over.canvases,
        inputs,
        &prepared,
        clear,
        rects::Into::Spare,
        encoder,
        false,
    );
    over.batches
        .underlay
        .end_scroll(&over.gpu.device, &over.gpu.queue);
    over.batches.cost.upload = uploading.elapsed();
    over.batches.cost.uploaded = uploaded as u64;
    for (i, now) in plan.moved {
        over.batches.kept.moving[i].nav = now;
    }
    if let Some(places) = places {
        over.batches.kept.places = places;
    }
    over.batches.kept.behind = true;
    over.batches.kept.seen = Some(seen);
    over.batches.kept.held = held;
    #[cfg(test)]
    {
        over.batches.kept.drew = strips
            .iter()
            .map(|b| u64::from(b[2]) * u64::from(b[3]))
            .sum();
    }
    Some(live)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **No two rects of a frame meet**: one that meets another is cut to
    /// what the other leaves, in one piece where the other crosses it, and
    /// the two cover what they covered.
    #[test]
    fn the_rects_of_a_frame_never_meet() {
        // two that a join would cost too much for, meeting in a corner; a
        // row a column overlaps by a pixel; and one apart
        let boxes = pixel_boxes(
            vec![
                [0.0, 0.0, 100.0, 100.0],
                [90.0, 90.0, 300.0, 300.0],
                [500.0, 0.0, 540.0, 301.0],
                [400.0, 300.0, 800.0, 330.0],
                [900.0, 0.0, 910.0, 10.0],
            ],
            (1000, 400),
        );
        let area: u32 = boxes.iter().map(|b| b[2] * b[3]).sum();
        let covered = 100 * 100 + 210 * 210 - 10 * 10 + 40 * 301 + 400 * 30 - 40 + 100;
        assert_eq!(area, covered, "{boxes:?}");
        // the column and the row are two boxes, not four
        assert_eq!(boxes.len(), 3 + 2 + 1, "{boxes:?}");
        for (i, a) in boxes.iter().enumerate() {
            for b in &boxes[i + 1..] {
                let apart = a[0] + a[2] <= b[0]
                    || b[0] + b[2] <= a[0]
                    || a[1] + a[3] <= b[1]
                    || b[1] + b[3] <= a[1];
                assert!(apart, "{a:?} meets {b:?}");
            }
        }
    }

    fn kept(moving: Vec<Moving>) -> Kept {
        Kept {
            valid: true,
            moving,
            ..Kept::default()
        }
    }

    /// **A body moved by whole pixels lands moved, and the strips it
    /// uncovered are drawn**: the moved rect is the body less its pinned
    /// ends, shifted, and the strips are what is left of the body.
    #[test]
    fn a_body_moved_by_whole_pixels_lands_moved_and_its_strips_are_drawn() {
        use crate::host::timeline::GroupKey;
        let key = GroupKey::Solo(7);
        let mut groups = crate::host::timeline::TimelineGroups::default();
        let state = GroupState {
            nav: View {
                start: 1_000.0,
                len: 10_000.0,
            },
            sel_start: 0.0,
            sel_len: 0.0,
            playhead_at: -1.0,
            playhead: -1.0,
            cursor: -1.0,
            playhead_loop_start: 0.0,
            playhead_loop_len: 0.0,
            total: 1_000_000,
        };
        groups
            .states
            .insert(key, crate::host::timeline::GroupTime::of(&state, 48_000.0));
        let inputs = FrameInputs {
            world: World {
                timelines: &groups,
                ..World::default()
            },
            ..FrameInputs::default()
        };
        // drawn at 800 samples earlier, on a body 1000 px wide: 80 px
        let at = |start: f64| Moving {
            key,
            scrolls: Scrolls {
                body: Rect::new(100.0, 50.0, 1000.0, 200.0),
                margin: 40.0,
            },
            nav: View {
                start,
                len: 10_000.0,
            },
        };
        let moved = plan(&kept(vec![at(200.0)]), &inputs, (1200, 400)).expect("it moves");
        assert_eq!(
            moved.shifts,
            [Shift {
                to: [140, 50, 840, 200],
                dx: -80
            }]
        );
        assert_eq!(moved.strips, [[98, 50, 42, 200], [980, 50, 122, 200]]);
        // part of a pixel: the body is drawn again, all of it
        let part = plan(&kept(vec![at(195.0)]), &inputs, (1200, 400)).expect("a frame");
        assert!(part.shifts.is_empty(), "{part:?}");
        assert_eq!(part.strips, [[98, 50, 1004, 200]]);
        // another zoom: a whole frame
        let zoomed = Moving {
            nav: View {
                start: 200.0,
                len: 9_000.0,
            },
            ..at(200.0)
        };
        assert!(plan(&kept(vec![zoomed]), &inputs, (1200, 400)).is_none());
        // a view that stayed moves nothing
        let still = plan(&kept(vec![at(1_000.0)]), &inputs, (1200, 400)).expect("a frame");
        assert!(still.shifts.is_empty() && still.strips.is_empty());
    }
}
