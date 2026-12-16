//! **A frame that moves the picture**: what a window draws when the host
//! moved a navigation group's view (the follow of the playing cursor) and
//! nothing else changed.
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
//!    ([`super::picture_in`]): laid out whole, every widget's clip narrowed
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
    out.strips = joined(strips)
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
        .collect();
    // the bands and the menus are in the picture, over what moves
    let meets = |b: &PxBox| {
        let (x0, y0) = (b[0] as f32, b[1] as f32);
        let (x1, y1) = (x0 + b[2] as f32, y0 + b[3] as f32);
        kept.over
            .iter()
            .any(|o| x0 < o[2] && o[0] < x1 && y0 < o[3] && o[1] < y1)
    };
    if out.shifts.iter().any(|s| meets(&s.to)) || out.strips.iter().any(meets) {
        return None;
    }
    Some(out)
}

/// **`strips` joined where a picture drawn over both costs about what two
/// would**: two that meet or touch, whose union adds little to what they
/// cover -- the ends of bodies stacked one over another become one column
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
                if touch(&a, &b) && area(&u) - area(&a) - area(&b) <= JOIN_AREA {
                    strips[i] = u;
                    strips.swap_remove(j);
                    continue 'join;
                }
            }
        }
        return strips;
    }
}

/// The pixels a join of two strips may add to what they cover.
const JOIN_AREA: f32 = 1024.0;

/// **A scroll frame's picture**: the plan made, the strips drawn and the
/// kept picture moved on the card, what is kept brought up to the views as
/// they stand. Answers the live layers to draw over the new picture, or
/// `None`, having changed nothing, where the frame has to be a whole one.
#[allow(clippy::too_many_arguments)] // the per-window resource set, both fronts
pub(super) fn scroll(
    gpu: &mut Gpu,
    renderers: &mut Renderers,
    batches: &mut Batches,
    waveforms: &mut HashMap<SlotAt, WaveformSlot>,
    spectrograms: &mut HashMap<SlotAt, SpectrogramSlot>,
    canvases: &mut HashMap<i32, CanvasView>,
    tree: &Widget,
    inputs: &FrameInputs,
    theme: &Theme,
) -> Option<Mesh> {
    let fb = (gpu.config.width.max(1), gpu.config.height.max(1));
    let plan = plan(&batches.kept, inputs, fb);
    let plan = plan?;
    let epoch = atlas_epoch();
    let started = web_time::Instant::now();
    // laid out once: every strip is drawn from the same placements
    let mut laid = lay_out(tree, inputs, fb);
    let layout = laid.layout;
    // a picture is moved over the layout it was drawn in, and no other: a
    // widget placed elsewhere since (a gutter that grew, a panel shown) is
    // a whole frame's
    if laid.placements() != batches.kept.layout {
        return None;
    }
    let places = Some(laid.places.take()?);
    let pictures: Vec<Picture> = plan
        .strips
        .iter()
        .map(|b| {
            let within = Rect::new(b[0] as f32, b[1] as f32, b[2] as f32, b[3] as f32);
            picture_of(
                &laid,
                Some(Vec::new()),
                tree,
                inputs,
                theme,
                waveforms,
                spectrograms,
                Some(within),
            )
        })
        .collect();
    // a glyph a strip needs packed the sheet again: what the picture's text
    // points at is not there any more
    if atlas_epoch() != epoch {
        return None;
    }
    let mut live = Mesh::new();
    if let Some(collected) = &batches.kept.collected {
        draw_timeline_heads(&mut live, collected, waveforms, spectrograms, inputs, theme);
    }
    let kept_places = places.as_deref().unwrap_or(&batches.kept.places);
    draw_live_places(&mut live, tree, kept_places, inputs, theme);
    if let Some(kept) = &batches.kept.status {
        let row = status_row(inputs, batches.reading.as_deref());
        if !draw_status_live(&mut live, &row, kept, inputs.metrics, theme) {
            return None;
        }
    }
    // the frame after this one draws the live layers in boxes over the
    // picture, never the batches, which are behind it
    underlay::plan(&live, &batches.kept.over, fb)?;
    batches.cost.layout = layout;
    batches.cost.build = started.elapsed().saturating_sub(layout);
    let uploading = web_time::Instant::now();
    let clear = batches.kept.clear.unwrap_or_else(|| clear_color(theme));
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("gui scroll"),
        });
    batches
        .underlay
        .begin_scroll(&gpu.device, &gpu.queue, &mut encoder, &plan.shifts);
    gpu.queue.submit(std::iter::once(encoder.finish()));
    let mut uploaded = 0;
    for (b, picture) in plan.strips.iter().zip(&pictures) {
        // a strip at a time, each its own submission: a heavy view's framing
        // is one uniform, written for the strip it is drawn in
        let space = Space {
            origin: (b[0] as f32, b[1] as f32),
            fb: (b[2], b[3]),
        };
        uploaded += batches.underlay.upload_strip(
            &gpu.device,
            &gpu.queue,
            &batches.base,
            [&picture.base, &picture.over],
            *b,
        );
        upload_heavy(
            gpu,
            renderers,
            spectrograms,
            canvases,
            &picture.collected,
            inputs,
            space,
        );
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gui scroll strip"),
            });
        let (samples, resolved, size) = batches.underlay.strip_views(&gpu.device, (b[2], b[3]));
        {
            let mut pass = begin_into(&mut encoder, &samples, resolved.as_ref(), Some(clear));
            pass.set_viewport(0.0, 0.0, b[2] as f32, b[3] as f32, 0.0, 1.0);
            pass.set_scissor_rect(0, 0, b[2], b[3]);
            batches.underlay.strip_painter(0).draw(&mut pass);
            draw_heavy(
                &mut pass,
                renderers,
                spectrograms,
                canvases,
                &picture.collected,
                space,
            );
            batches.underlay.strip_painter(1).draw(&mut pass);
            pass.set_viewport(0.0, 0.0, size.0 as f32, size.1 as f32, 0.0, 1.0);
            pass.set_scissor_rect(0, 0, size.0, size.1);
        }
        batches
            .underlay
            .copy_strip(&gpu.device, &gpu.queue, &mut encoder, *b);
        gpu.queue.submit(std::iter::once(encoder.finish()));
    }
    batches.underlay.end_scroll(&gpu.device, &gpu.queue);
    batches.cost.upload = uploading.elapsed();
    batches.cost.uploaded = uploaded as u64;
    for (i, now) in plan.moved {
        batches.kept.moving[i].nav = now;
    }
    if let Some(places) = places {
        batches.kept.places = places;
    }
    batches.kept.behind = true;
    Some(live)
}

#[cfg(test)]
mod tests {
    use super::*;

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
