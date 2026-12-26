//! **Rects of the kept picture drawn again**: what a frame does with the
//! parts of the window that changed while the rest of the picture stands.
//!
//! A rect is drawn again by drawing **every** widget that reaches it, in the
//! order a whole frame draws them, each clipped to the rect
//! ([`super::picture_of`] with the clips narrowed): a pixel belongs to the
//! frame's composition, never to one element, so what comes out is the whole
//! frame's picture there (`docs/decisions/gui.md`, "A moved picture moves
//! what changes with the view alone, decided by the frame"). A scroll draws
//! the strips its move uncovered this way ([`super::scroll`]).
//!
//! In two halves, so a frame that cannot be drawn so is a whole one with
//! nothing changed on the card:
//!
//! 1. **[`prepare`]**, on the CPU: a picture of each rect, all of their
//!    batches joined into one mesh under the heavy views and one over them,
//!    and where each rect lies in one texture ([`super::underlay`]'s atlas
//!    packing).
//! 2. **[`draw`]**, on the card: the batches uploaded once, a range a rect;
//!    every rect with no heavy view drawn in one pass, multisampled and
//!    resolved, and copied into its place in the picture; a rect with a heavy
//!    view in a pass of its own, since a heavy view's framing is one uniform.
//!
//! **A rect costs what reaches it.** A widget that draws nothing in the rect
//! (`parts::draws_in`) is cut away whole and asked nothing; one that does
//! is asked what the rect draws and no more, since what a scroll of its
//! axis moves and where what a hand holds is drawn are a whole frame's to
//! ask (`items::Portion`); and what a widget asks of more than the rect is asked
//! once for all of them: the sizes its layout measured (the picture enters
//! the layout's pass again, `size::Again`), what a trace decides over its
//! whole visible span and the boxes a multitrack has on screen
//! ([`crate::host::graphics::once`]). A part an element keeps is copied cut
//! into the rect (`paint::KeptParts`), and what a drawing does with the rect
//! is its own to bound by its clip (a trace's columns, a curve's, a track's
//! header, a multitrack's rows).

use std::collections::HashMap;

use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Theme;

use super::items::Collected;
use super::underlay::{self, PxBox};
use super::{
    FrameInputs, Laid, Paint, Renderers, SlotAt, Space, SpectrogramSlot, WaveformSlot, Within,
    begin_into, draw_heavy, picture_of, upload_heavy,
};
use crate::canvas::CanvasView;
use crate::gpu::Gpu;
use crate::host::widget::Widget;

/// The most rects one frame draws again; past it the frame is a whole one.
pub(super) const MAX_RECTS: usize = 16;

/// **The rects of a frame, ready for the card**: what [`prepare`] made.
pub(super) struct Prepared {
    rects: Vec<PxBox>,
    /// Where each rect lies in the atlas, and the atlas' least size.
    at: Vec<(u32, u32)>,
    need: (u32, u32),
    /// Every rect's batches joined: under the heavy views, and over them.
    base: Mesh,
    over: Mesh,
    /// Each rect's heavy views, and whether it has any.
    collected: Vec<Collected>,
    heavy: Vec<bool>,
}

/// **The pictures of `rects`**, every widget of `laid` that reaches one
/// drawn there and the rest skipped; `None` where the frame cannot be drawn
/// so (too many rects, an atlas the card cannot hold, a glyph that packed
/// the sheet again while drawing).
#[allow(clippy::too_many_arguments)] // a frame's inputs, and the rects
pub(super) fn prepare(
    laid: &Laid<'_>,
    tree: &Widget,
    inputs: &FrameInputs,
    theme: &Theme,
    waveforms: &HashMap<SlotAt, WaveformSlot>,
    spectrograms: &HashMap<SlotAt, SpectrogramSlot>,
    rects: &[PxBox],
    limit: u32,
) -> Option<Prepared> {
    if rects.len() > MAX_RECTS {
        return None;
    }
    let sizes: Vec<(u32, u32)> = rects.iter().map(|b| (b[2], b[3])).collect();
    let (at, need) = underlay::pack(&sizes, limit)?;
    let epoch = super::atlas_epoch();
    let (mut base, mut over) = (Mesh::new(), Mesh::new());
    let mut collected = Vec::with_capacity(rects.len());
    let mut heavy = Vec::with_capacity(rects.len());
    let rect_of = |b: &PxBox| Rect::new(b[0] as f32, b[1] as f32, b[2] as f32, b[3] as f32);
    let picture = |rect: Rect, said: Option<&str>| {
        picture_of(
            laid,
            Some(Vec::new()),
            tree,
            inputs,
            theme,
            waveforms,
            spectrograms,
            Some(Within { rect, said }),
        )
    };
    // what a trace asks of its whole span is asked once for all the rects
    let pictures = crate::host::graphics::once::answering_once(|| {
        // **what the bar says is the window's under the pointer**, asked
        // once where a rect meets the bar: of a picture of the pixel under
        // it, since a rect's picture holds only what reaches the rect
        let said = laid
            .bar
            .filter(|bar| {
                rects.iter().any(|b| {
                    let met = bar.intersect(rect_of(b));
                    met.w > 0.0 && met.h > 0.0
                })
            })
            .and(inputs.world.cursor)
            .and_then(|(x, y)| {
                // in the rects' own precision, or a point a hair short of a
                // whole pixel lies in none
                let (x, y) = ((x as f32).floor(), (y as f32).floor());
                let pixel = Rect::new(x, y, 1.0, 1.0);
                picture(pixel, None).reading
            });
        rects
            .iter()
            .map(|b| picture(rect_of(b), said.as_deref()))
            .collect::<Vec<_>>()
    });
    for picture in pictures {
        base.append(&picture.base);
        over.append(&picture.over);
        heavy.push(has_heavy(&picture.collected));
        collected.push(picture.collected);
    }
    // a glyph a rect needs packed the sheet again: what the pictures' text
    // points at is not there any more
    if super::atlas_epoch() != epoch {
        return None;
    }
    Some(Prepared {
        rects: rects.to_vec(),
        at,
        need,
        base,
        over,
        collected,
        heavy,
    })
}

/// **The rects of a window drawn again, as one mesh**: `tree` laid out in
/// a framebuffer of `fb`, the pictures of `rects` prepared as a frame of
/// rects draws them, and their batches under the heavy views joined: what
/// a test outside the frame reads of one.
#[cfg(test)]
pub(crate) fn drawn(
    tree: &Widget,
    inputs: &FrameInputs,
    theme: &Theme,
    fb: (u32, u32),
    rects: &[PxBox],
) -> Option<Mesh> {
    let laid = super::lay_out(tree, inputs, fb);
    let none = (HashMap::new(), HashMap::new());
    prepare(&laid, tree, inputs, theme, &none.0, &none.1, rects, 16_384).map(|p| p.base)
}

/// **What the element under the pointer says** in a whole picture of `tree`
/// laid out in a framebuffer of `fb`: what a test outside the frame reads of
/// the status bar's reading.
#[cfg(test)]
pub(crate) fn reading(
    tree: &Widget,
    inputs: &FrameInputs,
    theme: &Theme,
    fb: (u32, u32),
) -> Option<String> {
    let laid = super::lay_out(tree, inputs, fb);
    let none = (HashMap::new(), HashMap::new());
    picture_of(&laid, None, tree, inputs, theme, &none.0, &none.1, None).reading
}

/// Whether `collected` draws a view on the card: a spectrogram's texture or
/// a canvas' shader, each framed by a uniform of its own.
fn has_heavy(collected: &Collected) -> bool {
    !collected.canvas_frames.is_empty()
        || collected
            .timeline_items
            .iter()
            .any(|item| item.look.layers.has(Paint::Spectrogram))
}

/// Into which of the picture's textures the rects are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Into {
    /// The picture held: the rects changed in place ([`super::parts`]).
    Held,
    /// The second texture, which a scroll moved the picture into.
    Spare,
}

/// **The rects [`prepare`] made, drawn on the card into the picture**
/// ([`underlay::Underlay::copy_rects`]),
/// cleared to `clear` under each, the first of its submissions carrying
/// what `encoder` holds already (a scroll's move). Answers the bytes
/// uploaded, and, where `open` asks and no rect holds a heavy view, the
/// encoder holding all of it, not submitted: the frame records its own
/// pass after it and submits the two at once, since a submission costs
/// the card's driver more than drawing a few rects does. A heavy view's
/// framing is a uniform the frame's own pass may write again, so a rect
/// that holds one is submitted before the frame's pass is recorded.
#[allow(clippy::too_many_arguments)] // the per-window resource set, both fronts
pub(super) fn draw(
    gpu: &Gpu,
    renderers: &mut Renderers,
    underlay: &mut underlay::Underlay,
    base: &crate::painter::Painter,
    spectrograms: &mut HashMap<SlotAt, SpectrogramSlot>,
    canvases: &mut HashMap<i32, CanvasView>,
    inputs: &FrameInputs,
    prepared: &Prepared,
    clear: wgpu::Color,
    into: Into,
    encoder: wgpu::CommandEncoder,
    open: bool,
) -> (usize, Option<wgpu::CommandEncoder>) {
    let (device, queue) = (&gpu.device, &gpu.queue);
    let size = underlay.rects_atlas(device, prepared.need);
    let views: Vec<_> = prepared
        .rects
        .iter()
        .map(|b| ((b[0] as f32, b[1] as f32), (b[2], b[3])))
        .collect();
    let uploaded = underlay.upload_rects(
        device,
        queue,
        base,
        [&prepared.base, &prepared.over],
        &views,
    );
    // a heavy view's space: the rect's pixels where the atlas holds it
    let space = |i: usize| {
        let (b, (ax, ay)) = (prepared.rects[i], prepared.at[i]);
        Space {
            origin: (b[0] as f32 - ax as f32, b[1] as f32 - ay as f32),
            fb: size,
        }
    };
    let plain: Vec<usize> = (0..prepared.rects.len())
        .filter(|&i| !prepared.heavy[i])
        .collect();
    let heavy = (0..prepared.rects.len()).filter(|&i| prepared.heavy[i]);
    // the plain rects in one pass, then a pass for each heavy one; each
    // submission copies the rects it drew out of the atlas before the next
    // clears it
    let open = open && !prepared.heavy.contains(&true);
    let groups = std::iter::once(plain)
        .filter(|g| !g.is_empty())
        .chain(heavy.map(|i| vec![i]));
    let mut first = Some(encoder);
    for group in groups {
        if let [i] = group[..]
            && prepared.heavy[i]
        {
            #[cfg(test)]
            HEAVY.with(|n| n.set(n.get() + 1));
            upload_heavy(
                gpu,
                renderers,
                spectrograms,
                canvases,
                &prepared.collected[i],
                inputs,
                space(i),
            );
        }
        let mut encoder = first.take().unwrap_or_else(|| {
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gui rects"),
            })
        });
        let (samples, resolved) = underlay.rects_views();
        {
            let mut pass = begin_into(&mut encoder, &samples, resolved.as_ref(), Some(clear));
            for &i in &group {
                let ([_, _, w, h], (ax, ay)) = (prepared.rects[i], prepared.at[i]);
                let in_box = |pass: &mut wgpu::RenderPass<'_>| {
                    pass.set_viewport(ax as f32, ay as f32, w as f32, h as f32, 0.0, 1.0);
                    pass.set_scissor_rect(ax, ay, w, h);
                };
                in_box(&mut pass);
                underlay.rects_painter(0).draw_part(&mut pass, i);
                if prepared.heavy[i] {
                    draw_heavy(
                        &mut pass,
                        renderers,
                        spectrograms,
                        canvases,
                        &prepared.collected[i],
                        space(i),
                    );
                    in_box(&mut pass);
                }
                underlay.rects_painter(1).draw_part(&mut pass, i);
            }
            underlay::whole(&mut pass, size);
        }
        let boxes: Vec<(PxBox, (u32, u32))> = group
            .iter()
            .map(|&i| (prepared.rects[i], prepared.at[i]))
            .collect();
        underlay.copy_rects(device, queue, &mut encoder, &boxes, into);
        if open {
            return (uploaded, Some(encoder));
        }
        queue.submit(std::iter::once(encoder.finish()));
    }
    // no rect to draw: what the encoder holds is still to be done
    if let Some(encoder) = first {
        if open {
            return (uploaded, Some(encoder));
        }
        queue.submit(std::iter::once(encoder.finish()));
    }
    (uploaded, None)
}

#[cfg(test)]
thread_local! {
    static HEAVY: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many rects with a heavy view this thread drew in a pass of their own.
#[cfg(test)]
pub(crate) fn heavy_rects_drawn() -> usize {
    HEAVY.with(std::cell::Cell::get)
}
