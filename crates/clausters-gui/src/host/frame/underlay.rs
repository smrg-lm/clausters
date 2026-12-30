//! **A window's picture, kept on the card**: everything a whole frame drew
//! but the live layers, in a texture of the window's own, so that a frame
//! drawn because a playhead or a meter moved copies it and draws those
//! layers over it, rather than drawing every heavy view and every panel
//! again.
//!
//! A frame of a window with live layers is a few passes
//! ([`super::encode_pass`]):
//!
//! 1. **The picture**, into this texture, when a whole frame changed it:
//!    multisampled like any frame and resolved here.
//! 2. **The live layers' boxes**, when the window is multisampled: each box
//!    the live layers cover is drawn into a small atlas, the picture under
//!    it copied first and the live layers over it, multisampled and
//!    resolved, which is the antialiasing a single pass would have given
//!    them. The boxes are packed ([`pack`]) and the atlas is about the size
//!    they need, so what is cleared and resolved follows what they cover.
//! 3. **The frame**, into its target, single-sampled: the picture copied,
//!    and each box copied over it (or, in a window that is not
//!    multisampled, the live layers drawn straight over it). A target that
//!    keeps its pixels between frames, a pane's texture, is copied only
//!    where the frame changed it: the boxes of the last frame and of this
//!    one ([`Underlay::changed`]). A surface keeps nothing past a present,
//!    so it is copied whole.
//!
//! So a frame of what moves costs the few pixels the live layers cover (and
//! a copy of the window's, into a surface), however much the picture under
//! them costs to draw: a spectrogram, a stack of waveforms and the panels
//! around them are drawn once per change, not once per tick of the clock.
//!
//! **It is the single pass's picture.** The live layers sat over the window's
//! overlays and under a dialog's heavy views, the host's bands and the open
//! menus. A window with a dialog keeps nothing (every frame is whole), and
//! the bands and menus are in the kept picture: where a live layer would lie
//! under one of them, the frame is drawn the single pass's way, so the order
//! the eye sees never changes ([`plan`]).
//!
//! It is passes, textures and texel loads, which every backend the host runs
//! on has (Vulkan, Metal, DirectX, WebGPU and WebGL2), so the native window
//! and the page draw it the same way.

use super::standing::Live;
use crate::card::OnCard;
use crate::painter::{Painter, Viewport};
use crate::view::Target;
use clausters_gui_draw::paint::Mesh;

/// The most boxes a frame draws, a pass each; more, and they are joined a
/// pair at a time until this many are left ([`fewest`]).
const MAX_BOXES: usize = 8;

/// Device pixels a box reaches past its triangles, for the antialiased edge.
const PAD: f32 = 2.0;

/// How close two boxes are drawn as one, in device pixels: a pass a box
/// costs more than the pixels between two near ones.
const JOIN: f32 = 16.0;

/// A box in device pixels: `[x, y, w, h]`.
pub(super) type PxBox = [u32; 4];

/// **Which boxes of a window the live layers are drawn in**, or `None` when
/// the frame is to be drawn in one pass.
///
/// `live` is the live layers and what stands over them, `over` where what was drawn over them
/// lies (the host's bands and the open menus), `fb` the window. One pass is
/// the answer where a live layer meets what is over it, since the kept
/// picture holds that over everything, and where the boxes would cover half
/// the window or more, which a copy and a pass of their own would not save.
pub(super) fn plan(live: &Live, over: &[[f32; 4]], fb: (u32, u32)) -> Option<Vec<PxBox>> {
    let tris = live.triangle_bounds();
    let joined = join(&tris, 0.0);
    let meets = joined.iter().any(|a| {
        over.iter()
            .any(|b| a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3])
    });
    if meets {
        return None;
    }
    let boxes = fewest(join(&tris, PAD), MAX_BOXES);
    let (w, h) = (fb.0 as f32, fb.1 as f32);
    let boxes: Vec<PxBox> = boxes
        .iter()
        .filter_map(|b| {
            let x0 = b[0].floor().clamp(0.0, w);
            let y0 = b[1].floor().clamp(0.0, h);
            let x1 = b[2].ceil().clamp(0.0, w);
            let y1 = b[3].ceil().clamp(0.0, h);
            (x1 > x0 && y1 > y0).then_some([
                x0 as u32,
                y0 as u32,
                (x1 - x0) as u32,
                (y1 - y0) as u32,
            ])
        })
        .collect();
    let area: u64 = boxes
        .iter()
        .map(|b| u64::from(b[2]) * u64::from(b[3]))
        .sum();
    (area * 2 < u64::from(fb.0) * u64::from(fb.1)).then_some(boxes)
}

/// The triangles' bounds grown by `pad`, and those that meet or lie within
/// [`JOIN`] of each other joined.
pub(super) fn join(tris: &[[f32; 4]], pad: f32) -> Vec<[f32; 4]> {
    let mut boxes: Vec<[f32; 4]> = Vec::new();
    for t in tris {
        let mut b = [t[0] - pad, t[1] - pad, t[2] + pad, t[3] + pad];
        // a box joined may now reach others: take them in until none is near
        while let Some(i) = boxes.iter().position(|o| near(o, &b)) {
            b = union(&boxes.swap_remove(i), &b);
        }
        boxes.push(b);
    }
    boxes
}

/// **`boxes` joined down to `most`**, a pair at a time: each time the two
/// whose union adds the least area to what is drawn, so boxes that lie in
/// a row become that row and a lone line stays a line.
///
/// Joined all into one, the boxes of a window with many live elements
/// apart from each other -- a mixer's meters along its bottom, a playhead
/// across the lanes above -- were one box over most of the window, which
/// is past half, so every tick drew the whole window in one pass.
fn fewest(mut boxes: Vec<[f32; 4]>, most: usize) -> Vec<[f32; 4]> {
    let area = |b: &[f32; 4]| (b[2] - b[0]) * (b[3] - b[1]);
    while boxes.len() > most.max(1) {
        let mut best = (0, 1, f32::INFINITY);
        for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                let added = area(&union(&boxes[i], &boxes[j])) - area(&boxes[i]) - area(&boxes[j]);
                if added < best.2 {
                    best = (i, j, added);
                }
            }
        }
        let (i, j, _) = best;
        // `j` is past `i`, so taking it out leaves `i` where it was
        let taken = boxes.swap_remove(j);
        boxes[i] = union(&boxes[i], &taken);
    }
    boxes
}

fn near(a: &[f32; 4], b: &[f32; 4]) -> bool {
    a[0] - JOIN <= b[2] && b[0] - JOIN <= a[2] && a[1] - JOIN <= b[3] && b[1] - JOIN <= a[3]
}

fn union(a: &[f32; 4], b: &[f32; 4]) -> [f32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// **What copies a texture into a pass**, each pixel the texel its shift
/// away (`SHADER`): the binding layout and the pipeline, into a
/// multisampled attachment and into a single-sampled one. A window's kept
/// picture is copied by it, and a dock's panes into its surface.
pub(crate) struct Copier {
    /// The copy, into an attachment of the target's samples.
    pub(crate) multi: wgpu::RenderPipeline,
    /// The copy, into a single-sampled one (a surface, a pane's texture).
    pub(crate) single: wgpu::RenderPipeline,
    pub(crate) layout: wgpu::BindGroupLayout,
}

impl Copier {
    pub(crate) fn new(device: &wgpu::Device, target: Target) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kept picture bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kept picture shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kept picture pl"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        // Replaced, not blended: a copy is what it copies.
        let pipeline = |samples: u32| {
            let at = crate::view::Target {
                format: target.format,
                samples,
            };
            at.pipeline(
                device,
                "kept picture pipeline",
                &pipeline_layout,
                &shader,
                &[],
                None,
            )
        };
        Self {
            multi: pipeline(target.samples.max(1)),
            single: pipeline(1),
            layout,
        }
    }

    /// **A binding of `view`, read `shift` texels away** through `shift`, 16
    /// bytes of a uniform buffer the caller writes the offset into.
    pub(crate) fn bind(
        &self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
        shift: wgpu::BufferBinding<'_>,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("copy bg"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(shift),
                },
            ],
        })
    }
}

/// The texture a window's picture is kept in, the textures its live boxes
/// are drawn in, and what copies either into a pass.
pub(crate) struct Underlay {
    /// The copy, into a box and into the frame.
    copier: Copier,
    target: Target,
    held: Option<Held>,
    /// The atlas the frame's boxes are packed into ([`pack`]), about the
    /// size they need ([`atlas_size`], [`serves`]).
    atlas: Option<Atlas>,
    /// What draws the live layers into the boxes, and what stands over
    /// them, each box its own range of one upload
    /// ([`Painter::upload_parts`]).
    painters: Vec<Painter>,
    /// Where each box of the frame lies in the atlas.
    at: Vec<(u32, u32)>,
    /// The offsets each copy reads at and the binding of each, a slot each
    /// of one buffer written once a pass ([`Shifts`]).
    shifts: Shifts,
    /// The boxes of the frame being encoded, in the window's pixels.
    boxes: Vec<PxBox>,
    /// The boxes are drawn through the atlas, the multisampled way.
    placed: bool,
    /// The texture holds the picture of the batches as they stand.
    pub(super) fresh: bool,
    /// Counts the pictures drawn into the texture.
    pictures: u64,
    /// **What a target that keeps its pixels holds**: the frame drawn into
    /// it last, so the next one brings only what changed up to date
    /// ([`Self::changed`]).
    shown: Option<Shown>,
    /// **The second texture of the picture**, which a scroll moves the
    /// picture into (a copy cannot read and write one texture), the two
    /// swapped once it has ([`Self::end_scroll`]).
    spare: Option<Held>,
    /// The atlas the rects a frame draws again are drawn in, multisampled
    /// and resolved ([`super::rects`]), and what draws their two batches
    /// into it, a range a rect.
    rects: Option<Atlas>,
    rects_painters: Vec<Painter>,
}

/// The picture's texture at one size; the binding in slot 0 copies it whole.
struct Held {
    size: (u32, u32),
    view: OnCard<wgpu::TextureView>,
}

/// The atlas the boxes are drawn into, multisampled and resolved.
struct Atlas {
    size: (u32, u32),
    samples: OnCard<wgpu::TextureView>,
    /// The same texture as `samples` where that is resolved into nothing.
    resolved: OnCard<wgpu::TextureView>,
}

/// The frame a kept target holds: which target, over which picture, with
/// the live layers in which boxes.
struct Shown {
    target: wgpu::TextureView,
    picture: u64,
    boxes: Vec<PxBox>,
}

/// The binding that copies the picture under box `i` into the atlas.
fn under(i: usize) -> usize {
    1 + 2 * i
}

/// The binding that copies box `i` out of the atlas into the frame.
fn out(i: usize) -> usize {
    2 + 2 * i
}

/// The first binding that copies a rect drawn again into its place in the
/// picture, one a rect.
const RECTS: usize = 1 + 2 * MAX_BOXES;

/// The binding that copies rect `i` of the atlas into the picture.
fn rect_slot(i: usize) -> usize {
    RECTS + i
}

/// The binding that copies the picture into the moved rect `j` of a scroll.
fn shifted(j: usize) -> usize {
    RECTS + super::rects::MAX_RECTS + j
}

/// Device pixels the atlas grows by, so boxes that change their size by a
/// little keep it.
const ATLAS_STEP: u32 = 64;

/// **The size the atlas is made at** for boxes packed into `need`: rounded
/// up to [`ATLAS_STEP`] and held under the card's `limit`.
fn atlas_size(need: (u32, u32), limit: u32) -> (u32, u32) {
    let up = |n: u32| n.max(1).next_multiple_of(ATLAS_STEP).min(limit);
    (up(need.0), up(need.1))
}

/// **Whether an atlas of `have` serves boxes packed into `need`**: it holds
/// them, and it is not more than twice what it would be made at. A meter's
/// box grows and shrinks with its level, and an atlas made again on every
/// tick would cost more than the pixels it saves; one kept at the largest
/// the boxes ever needed was cleared and resolved whole on every frame.
fn serves(have: (u32, u32), need: (u32, u32), limit: u32) -> bool {
    let made = atlas_size(need, limit);
    have.0 >= need.0
        && have.1 >= need.1
        && u64::from(have.0) * u64::from(have.1) <= 2 * u64::from(made.0) * u64::from(made.1)
}

/// Boxes packed into an atlas: the corner of each, and the extent they
/// cover.
pub(super) type Packed = (Vec<(u32, u32)>, (u32, u32));

/// **Where boxes of `sizes` lie in an atlas**, packed bottom-left on a
/// skyline, the tallest first: the corner of each, in the order given, and
/// the extent they cover. `None` when they would not fit under the card's
/// `limit`.
///
/// The row they are packed in is tried at a few widths (the widest box
/// alone and beside each of the others, the square their area makes and a
/// few past it, all of them side by side) and the one whose extent is the
/// least area kept: a handful of boxes, so trying is cheap, and no one
/// width serves both a mixer's row of meters and a playhead's tall line.
/// Packed in a single row, that line set every box beside it to its
/// height, and the atlas was several times the pixels the boxes cover.
pub(super) fn pack(sizes: &[(u32, u32)], limit: u32) -> Option<Packed> {
    let area: u64 = sizes
        .iter()
        .map(|&(w, h)| u64::from(w) * u64::from(h))
        .sum();
    let widest = sizes.iter().map(|s| s.0).max().unwrap_or(1);
    if widest > limit {
        return None;
    }
    let square = (area as f64).sqrt().ceil() as u32;
    let mut widths: Vec<u32> = sizes.iter().map(|s| widest + s.0).collect();
    widths.push(widest);
    widths.extend([4, 5, 6, 8, 12].map(|quarters| square * quarters / 4));
    widths.push(sizes.iter().map(|s| s.0).sum());
    widths
        .iter_mut()
        .for_each(|w| *w = (*w).clamp(widest, limit));
    widths.sort_unstable();
    widths.dedup();
    widths
        .into_iter()
        .filter_map(|width| skyline(sizes, width).filter(|(_, e)| e.1 <= limit))
        .min_by_key(|(_, e)| u64::from(e.0) * u64::from(e.1))
}

/// Boxes of `sizes` packed bottom-left in a row `width` wide, the tallest
/// first: the corner of each, in the order given, and their extent; `None`
/// when one is wider than the row.
fn skyline(sizes: &[(u32, u32)], width: u32) -> Option<Packed> {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sizes[i].1));
    // the top of what is packed, as runs of columns: (x, width, top)
    let mut sky: Vec<(u32, u32, u32)> = vec![(0, width, 0)];
    let mut at = vec![(0, 0); sizes.len()];
    let mut extent = (0, 0);
    for i in order {
        let (w, h) = sizes[i];
        let (top, x, y) = sky
            .iter()
            .map(|&(x, _, _)| x)
            .filter(|&x| x + w <= width)
            .map(|x| {
                let y = sky
                    .iter()
                    .filter(|&&(sx, sw, _)| sx < x + w && x < sx + sw)
                    .map(|&(_, _, top)| top)
                    .max()
                    .unwrap_or(0);
                (y + h, x, y)
            })
            .min()?;
        at[i] = (x, y);
        extent = (extent.0.max(x + w), extent.1.max(top));
        // the runs under the box give way to one at its top
        let mut next = Vec::with_capacity(sky.len() + 2);
        for &(sx, sw, st) in &sky {
            let end = sx + sw;
            if end <= x || sx >= x + w {
                next.push((sx, sw, st));
                continue;
            }
            if sx < x {
                next.push((sx, x - sx, st));
            }
            if end > x + w {
                next.push((x + w, end - (x + w), st));
            }
        }
        next.push((x, w, top));
        next.sort_by_key(|r| r.0);
        sky = next;
    }
    Some((at, extent))
}

impl Underlay {
    pub(crate) fn new(device: &wgpu::Device, target: Target) -> Self {
        Self {
            copier: Copier::new(device, target),
            target,
            held: None,
            atlas: None,
            painters: Vec::new(),
            at: Vec::new(),
            shifts: Shifts::default(),
            boxes: Vec::new(),
            placed: false,
            fresh: false,
            pictures: 0,
            shown: None,
            spare: None,
            rects: None,
            rects_painters: Vec::new(),
        }
    }

    /// The texture to draw the picture into at `size`, made again when the
    /// window's size changed (and the picture with it, so it is not fresh).
    pub(super) fn target(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: (u32, u32),
    ) -> wgpu::TextureView {
        if self.held.as_ref().is_none_or(|h| h.size != size) {
            self.fresh = false;
            let view = self.texture(device, "kept picture", size, 1);
            self.held = Some(Held { size, view });
        }
        let view = self.held.as_ref().expect("made above").view.clone();
        self.binding(device, queue, 0, &view, (0, 0));
        self.shifts.flush(queue);
        view
    }

    /// **The picture was drawn into the texture**: it holds the batches as
    /// they stand, and a target that showed an older picture is out of date
    /// everywhere.
    pub(super) fn drew_picture(&mut self) {
        self.fresh = true;
        self.pictures += 1;
    }

    /// Whether it holds the picture for a target of `size`.
    pub(crate) fn holds(&self, size: (u32, u32)) -> bool {
        self.fresh && self.held.as_ref().is_some_and(|h| h.size == size)
    }

    /// Lets the textures go: a window with nothing live keeps no copy, and a
    /// frame drawn in one pass leaves its target holding nothing this knows.
    pub(super) fn release(&mut self) {
        self.held = None;
        self.atlas = None;
        self.boxes.clear();
        self.placed = false;
        self.fresh = false;
        self.shown = None;
        self.spare = None;
        self.rects = None;
    }

    /// **A scroll begins**: the picture copied into the second texture,
    /// each rect of `shifts` from where it was before the move. The strips
    /// are drawn over it next ([`super::rects`]).
    pub(super) fn begin_scroll(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        shifts: &[super::scroll::Shift],
    ) {
        let Some(held) = &self.held else {
            return;
        };
        let (size, picture) = (held.size, held.view.clone());
        if self.spare.as_ref().is_none_or(|s| s.size != size) {
            let view = self.texture(device, "kept picture spare", size, 1);
            self.spare = Some(Held { size, view });
        }
        let spare = self.spare.as_ref().expect("made above").view.clone();
        self.binding(device, queue, 0, &picture, (0, 0));
        for (j, shift) in shifts.iter().enumerate() {
            self.binding(device, queue, shifted(j), &picture, (-shift.dx, 0));
        }
        self.shifts.flush(queue);
        let mut pass = super::begin_into(encoder, &spare, None, Some(wgpu::Color::TRANSPARENT));
        pass.set_pipeline(&self.copier.single);
        pass.set_bind_group(0, self.bound(0), &[]);
        pass.draw(0..3, 0..1);
        for (j, shift) in shifts.iter().enumerate() {
            let [x, y, w, h] = shift.to;
            pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, w, h);
            pass.set_bind_group(0, self.bound(shifted(j)), &[]);
            pass.draw(0..3, 0..1);
        }
        whole(&mut pass, size);
    }

    /// **Uploads the batches of the rects a frame draws again**, `meshes`
    /// under and over their heavy views, a range a rect of `views` (its
    /// corner in the window and its size). Answers the bytes written.
    pub(super) fn upload_rects(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        base: &Painter,
        meshes: [&Mesh; 2],
        views: &[Viewport],
    ) -> usize {
        let painters = &mut self.rects_painters;
        upload_batches(painters, device, queue, (self.target, base), meshes, views)
    }

    /// What draws batch `k` of the rects uploaded last.
    pub(super) fn rects_painter(&self, k: usize) -> &Painter {
        &self.rects_painters[k]
    }

    /// **The atlas the rects are drawn in**, at least `need`, made again
    /// about it when it does not serve it ([`serves`]). Answers its size.
    pub(super) fn rects_atlas(&mut self, device: &wgpu::Device, need: (u32, u32)) -> (u32, u32) {
        let limit = device.limits().max_texture_dimension_2d;
        if self
            .rects
            .as_ref()
            .is_none_or(|a| !serves(a.size, need, limit))
        {
            let made = atlas_size(need, limit);
            let samples = self.target.samples.max(1);
            let drawn = self.texture(device, "rects drawn again", made, samples);
            let resolved = if samples > 1 {
                self.texture(device, "rects drawn again resolved", made, 1)
            } else {
                OnCard::new((*drawn).clone())
            };
            self.rects = Some(Atlas {
                size: made,
                samples: drawn,
                resolved,
            });
        }
        self.rects.as_ref().expect("made above").size
    }

    /// The rects' atlas to draw into: its samples, and what they are
    /// resolved into when they are many.
    pub(super) fn rects_views(&self) -> (wgpu::TextureView, Option<wgpu::TextureView>) {
        let rects = self.rects.as_ref().expect("made by rects_atlas");
        let resolved = (self.target.samples > 1).then(|| rects.resolved.clone());
        (rects.samples.clone(), resolved)
    }

    /// **Rects of the atlas copied into their places** in the picture held
    /// or in the second texture a scroll moved it into: each `(where it
    /// goes, where the atlas holds it)`.
    pub(super) fn copy_rects(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        boxes: &[(PxBox, (u32, u32))],
        into: super::rects::Into,
    ) {
        let into = match into {
            super::rects::Into::Held => &self.held,
            super::rects::Into::Spare => &self.spare,
        };
        let (Some(rects), Some(into)) = (&self.rects, into) else {
            return;
        };
        let (from, into, size) = (rects.resolved.clone(), into.view.clone(), into.size);
        for (i, (b, (ax, ay))) in boxes.iter().enumerate() {
            let shift = (*ax as i32 - b[0] as i32, *ay as i32 - b[1] as i32);
            self.binding(device, queue, rect_slot(i), &from, shift);
        }
        self.shifts.flush(queue);
        let mut pass = super::begin_into(encoder, &into, None, None);
        pass.set_pipeline(&self.copier.single);
        for (i, (b, _)) in boxes.iter().enumerate() {
            let [x, y, w, h] = *b;
            pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, w, h);
            pass.set_bind_group(0, self.bound(rect_slot(i)), &[]);
            pass.draw(0..3, 0..1);
        }
        whole(&mut pass, size);
    }

    /// **The scroll is done**: the second texture holds the picture, and
    /// the first is the one the next scroll moves it into. A target that
    /// showed the picture before is out of date everywhere.
    pub(super) fn end_scroll(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if self.spare.is_none() {
            return;
        }
        std::mem::swap(&mut self.held, &mut self.spare);
        let view = self.held.as_ref().expect("swapped in").view.clone();
        self.binding(device, queue, 0, &view, (0, 0));
        self.shifts.flush(queue);
        self.drew_picture();
    }

    /// **The frame's boxes, drawn the single-sampled way**: the live layers
    /// straight over the copy, the boxes kept only to say what changed.
    pub(super) fn unplace(&mut self, boxes: &[PxBox]) {
        self.boxes = boxes.to_vec();
        self.placed = false;
    }

    /// **Packs `boxes` into the atlas** ([`pack`]) and uploads what draws
    /// `live` into each (the triangles that reach it), its glyphs from
    /// `base`'s sheet. The atlas is kept while it serves them ([`serves`])
    /// and made again about their size when it does not. Answers whether
    /// they fit on the card, or the frame is to be drawn in one pass.
    pub(super) fn place(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        base: &Painter,
        live: &Live,
        boxes: &[PxBox],
    ) -> bool {
        self.boxes = boxes.to_vec();
        self.placed = false;
        let limit = device.limits().max_texture_dimension_2d;
        let Some(picture) = self.held.as_ref().map(|h| h.view.clone()) else {
            return false;
        };
        let sizes: Vec<(u32, u32)> = boxes.iter().map(|b| (b[2], b[3])).collect();
        let Some((at, need)) = pack(&sizes, limit) else {
            return false;
        };
        if self
            .atlas
            .as_ref()
            .is_none_or(|a| !serves(a.size, need, limit))
        {
            let size = atlas_size(need, limit);
            self.atlas = Some(Atlas {
                size,
                samples: self.texture(device, "live boxes", size, self.target.samples.max(1)),
                resolved: self.texture(device, "live boxes resolved", size, 1),
            });
        }
        let resolved = self.atlas.as_ref().expect("made above").resolved.clone();
        for (i, (b, &(ax, ay))) in boxes.iter().zip(&at).enumerate() {
            let shift = (b[0] as i32 - ax as i32, b[1] as i32 - ay as i32);
            self.binding(device, queue, under(i), &picture, shift);
            self.binding(device, queue, out(i), &resolved, (-shift.0, -shift.1));
        }
        self.shifts.flush(queue);
        let views: Vec<_> = boxes
            .iter()
            .map(|b| ((b[0] as f32, b[1] as f32), (b[2], b[3])))
            .collect();
        let meshes = [&live.moving, &live.standing];
        let painters = &mut self.painters;
        upload_batches(painters, device, queue, (self.target, base), meshes, &views);
        self.at = at;
        self.placed = true;
        true
    }

    /// The atlas' textures, to draw the boxes into: multisampled, and
    /// resolved; `None` when the boxes are not drawn through it.
    pub(super) fn atlas_views(&self) -> Option<(wgpu::TextureView, wgpu::TextureView)> {
        let atlas = self.atlas.as_ref().filter(|_| self.placed)?;
        Some((atlas.samples.clone(), atlas.resolved.clone()))
    }

    /// **The boxes into the atlas**: each the picture under it, then the
    /// live layers.
    pub(super) fn draw_boxes(&self, pass: &mut wgpu::RenderPass<'_>) {
        for (i, (b, &(ax, ay))) in self.boxes.iter().zip(&self.at).enumerate() {
            let [_, _, w, h] = *b;
            pass.set_viewport(ax as f32, ay as f32, w as f32, h as f32, 0.0, 1.0);
            pass.set_scissor_rect(ax, ay, w, h);
            pass.set_pipeline(&self.copier.multi);
            pass.set_bind_group(0, self.bound(under(i)), &[]);
            pass.draw(0..3, 0..1);
            for painter in &self.painters {
                painter.draw_part(pass, i);
            }
        }
        if let Some(atlas) = &self.atlas {
            whole(pass, atlas.size);
        }
    }

    /// **What of `target` this frame has to bring up to date**, or `None`
    /// for all of it. A target that keeps its pixels between frames (a
    /// pane's texture, `kept`) and holds the last frame over this same
    /// picture needs only the boxes the live layers were in and are in now.
    /// Any other needs everything: a surface, which keeps nothing past a
    /// present, a capture's texture, a target under a picture drawn again.
    ///
    /// One list of rects, so that what else a frame may change in its
    /// target (a region the scroll moved, the strip it uncovered) is added
    /// to it rather than drawn by a path of its own.
    pub(super) fn changed(&self, kept: Option<&wgpu::TextureView>) -> Option<Vec<PxBox>> {
        let shown = self.shown.as_ref()?;
        let kept = kept?;
        (shown.target == *kept && shown.picture == self.pictures).then(|| {
            let mut rects = shown.boxes.clone();
            rects.extend_from_slice(&self.boxes);
            rects
        })
    }

    /// **The frame, single-sampled**, into the rects of `changed` (all of
    /// the target when `None`): the picture copied into each, then each box
    /// over it from its textures. Every box is in `changed`, so a live layer
    /// is never drawn over itself.
    pub(super) fn draw_frame(&self, pass: &mut wgpu::RenderPass<'_>, changed: Option<&[PxBox]>) {
        let Some(held) = &self.held else {
            return;
        };
        pass.set_pipeline(&self.copier.single);
        pass.set_bind_group(0, self.bound(0), &[]);
        match changed {
            None => pass.draw(0..3, 0..1),
            Some(rects) => {
                for &[x, y, w, h] in rects {
                    pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
                    pass.set_scissor_rect(x, y, w, h);
                    pass.draw(0..3, 0..1);
                }
            }
        }
        if self.placed {
            for (i, &[x, y, w, h]) in self.boxes.iter().enumerate() {
                pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
                pass.set_scissor_rect(x, y, w, h);
                pass.set_bind_group(0, self.bound(out(i)), &[]);
                pass.draw(0..3, 0..1);
            }
        }
        whole(pass, held.size);
    }

    /// **What `kept` holds now**: this frame, over this picture; for a
    /// target that keeps nothing, nothing.
    pub(super) fn shown_in(&mut self, kept: Option<&wgpu::TextureView>) {
        self.shown = kept.map(|target| Shown {
            target: target.clone(),
            picture: self.pictures,
            boxes: self.boxes.clone(),
        });
    }

    fn bound(&self, slot: usize) -> &wgpu::BindGroup {
        self.shifts.group(slot)
    }

    fn texture(
        &mut self,
        device: &wgpu::Device,
        label: &str,
        size: (u32, u32),
        samples: u32,
    ) -> OnCard<wgpu::TextureView> {
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        if samples == 1 {
            usage |= wgpu::TextureUsages::TEXTURE_BINDING;
        }
        let view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size.0.max(1),
                    height: size.1.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format: self.target.format,
                usage,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        OnCard::new(view)
    }

    /// **Binds a copy of `view` in `slot`**, each pixel reading the texel
    /// `shift` from it: the offset is written into the slot's buffer, and
    /// the binding made again only when the textures were.
    fn binding(
        &mut self,
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        slot: usize,
        view: &wgpu::TextureView,
        shift: (i32, i32),
    ) {
        let shift = (shift.0 as f32, shift.1 as f32);
        self.shifts.bind(device, &self.copier, slot, view, shift);
    }
}

/// **Uploads `meshes`, a batch each of `painters`**, made as they are first
/// needed for `target` with the glyphs of `base`'s sheet: a range a viewport
/// of `views`. Answers the bytes written.
fn upload_batches(
    painters: &mut Vec<Painter>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    (target, base): (Target, &Painter),
    meshes: [&Mesh; 2],
    views: &[Viewport],
) -> usize {
    while painters.len() < meshes.len() {
        painters.push(Painter::sharing(device, target, base));
    }
    meshes
        .iter()
        .zip(painters)
        .map(|(mesh, painter)| painter.upload_parts(device, queue, mesh, views))
        .sum()
}

/// **The offsets the copies read at**: one uniform buffer, a slot of it
/// each copy, written to the card once a pass ([`Self::flush`]) rather than
/// once a copy; a frame of what moves copies two a box, and each write is a
/// staging allocation of its own. A window's kept picture and a dock's
/// panes are copied through it.
#[derive(Default)]
pub(crate) struct Shifts {
    buffer: Option<OnCard<wgpu::Buffer>>,
    /// The binding of each slot, with the texture it copies: kept while the
    /// slot copies that texture, made again with the buffer.
    bound: Vec<Option<(wgpu::TextureView, wgpu::BindGroup)>>,
    /// Bytes from one slot to the next: the card's alignment of a uniform
    /// binding's offset.
    stride: u64,
    /// What each slot holds, and the slots written since the last flush.
    staged: Vec<[f32; 4]>,
    dirty: Option<(usize, usize)>,
}

impl Shifts {
    /// **Slot `slot` copies `view` through `copier`, each pixel reading the
    /// texel `shift` away**: the shift staged for the next [`Self::flush`],
    /// and the binding made again only for another texture. A slot past the
    /// buffer's end makes it again, and every binding with it, so a slot
    /// bound earlier in the same pass stays bound.
    pub(crate) fn bind(
        &mut self,
        device: &wgpu::Device,
        copier: &Copier,
        slot: usize,
        view: &wgpu::TextureView,
        shift: (f32, f32),
    ) {
        if self.set(device, slot, shift) {
            for (k, kept) in self.bound.iter_mut().enumerate() {
                if let Some((view, group)) = kept {
                    let buffer = self.buffer.as_ref().expect("made by set");
                    *group = copier.bind(device, view, slot_binding(buffer, self.stride, k));
                }
            }
        }
        if self.bound.len() <= slot {
            self.bound.resize_with(slot + 1, || None);
        }
        if self.bound[slot]
            .as_ref()
            .is_some_and(|(kept, _)| kept == view)
        {
            return;
        }
        let group = copier.bind(device, view, self.binding(slot));
        self.bound[slot] = Some((view.clone(), group));
    }

    /// The binding of `slot` ([`Self::bind`]).
    pub(crate) fn group(&self, slot: usize) -> &wgpu::BindGroup {
        &self.bound[slot]
            .as_ref()
            .expect("bound before it is drawn")
            .1
    }

    /// Stages `shift` in `slot`. Answers whether the buffer was made again
    /// (a slot past its end).
    fn set(&mut self, device: &wgpu::Device, slot: usize, shift: (f32, f32)) -> bool {
        let made = self.buffer.is_none() || slot >= self.staged.len();
        if made {
            let slots = (slot + 1).next_power_of_two().max(32);
            self.stride = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(16);
            self.buffer = Some(OnCard::new(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("kept picture shifts"),
                size: self.stride * slots as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })));
            self.staged.resize(slots, [0.0; 4]);
            // the new buffer holds nothing: every slot is written again
            self.dirty = Some((0, slots));
        }
        let value = [shift.0, shift.1, 0.0, 0.0];
        if made || self.staged[slot] != value {
            self.staged[slot] = value;
            self.dirty = Some(match self.dirty {
                Some((from, to)) => (from.min(slot), to.max(slot + 1)),
                None => (slot, slot + 1),
            });
        }
        made
    }

    /// The 16 bytes of `slot`, to bind.
    fn binding(&self, slot: usize) -> wgpu::BufferBinding<'_> {
        slot_binding(
            self.buffer.as_ref().expect("set before bound"),
            self.stride,
            slot,
        )
    }

    /// **Writes the slots staged since the last flush**, in one write.
    pub(crate) fn flush(&mut self, queue: &wgpu::Queue) {
        let (Some((from, to)), Some(buffer)) = (self.dirty.take(), &self.buffer) else {
            return;
        };
        let stride = self.stride as usize;
        let mut bytes = vec![0u8; (to - from) * stride];
        for (k, slot) in self.staged[from..to].iter().enumerate() {
            bytes[k * stride..k * stride + 16].copy_from_slice(bytemuck::cast_slice(slot));
        }
        queue.write_buffer(buffer, (from * stride) as u64, &bytes);
    }
}

/// The 16 bytes of slot `slot` of `buffer`, slots `stride` apart.
fn slot_binding(buffer: &wgpu::Buffer, stride: u64, slot: usize) -> wgpu::BufferBinding<'_> {
    wgpu::BufferBinding {
        buffer,
        offset: stride * slot as u64,
        size: wgpu::BufferSize::new(16),
    }
}

/// **A pass left over all of its target.** WebGL resolves a multisampled
/// attachment and presents a surface by blitting it, and a blit is clipped by
/// the scissor still set: a pass that ended on a box's scissor left the page
/// with the box transparent wherever a live layer was drawn.
pub(super) fn whole(pass: &mut wgpu::RenderPass<'_>, (w, h): (u32, u32)) {
    pass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
    pass.set_scissor_rect(0, 0, w, h);
}

/// One triangle over the viewport, each pixel the texel its shift away.
const SHADER: &str = r"
struct Shift {
    offset: vec4<f32>,
};

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<uniform> shift: Shift;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(picture, vec2<i32>(floor(at.xy + shift.offset.xy)), 0);
}
";

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_gui_draw::rect::Rect;

    /// **Near triangles are one box, far ones two**, each grown by its pad.
    #[test]
    fn near_triangles_join_and_far_ones_stay_apart() {
        let tris = [
            [10.0, 10.0, 11.0, 200.0],
            [12.0, 5.0, 20.0, 12.0],
            [500.0, 10.0, 520.0, 30.0],
        ];
        let boxes = join(&tris, 2.0);
        assert_eq!(boxes.len(), 2, "{boxes:?}");
        assert!(boxes.contains(&[8.0, 3.0, 22.0, 202.0]), "{boxes:?}");
        assert!(boxes.contains(&[498.0, 8.0, 522.0, 32.0]), "{boxes:?}");
    }

    /// **Many live elements apart from each other keep to their boxes.** A
    /// mixer's row of meters and a playhead across the lanes above it were
    /// more boxes than a frame draws, and joined all into one they covered
    /// most of the window, so every tick drew all of it in one pass. Joined
    /// a pair at a time, the row becomes a band and the playhead stays a
    /// line.
    #[test]
    fn a_row_of_meters_and_a_playhead_keep_to_their_boxes() {
        let fb = (1600, 1000);
        // a playhead from the ruler down to the mixer
        let mut tris = vec![[600.0, 100.0, 602.0, 360.0]];
        // twelve strips' meters, along the mixer's bottom
        for i in 0..12 {
            let x = 20.0 + 130.0 * i as f32;
            tris.push([x, 640.0, x + 30.0, 760.0]);
        }
        let mut live = Mesh::new();
        for t in &tris {
            live.rect(Rect::new(t[0], t[1], t[2] - t[0], t[3] - t[1]), [1.0; 4]);
        }
        let live = Live {
            moving: live,
            ..Live::default()
        };
        let boxes = plan(&live, &[], fb).expect("drawn in boxes, not in one pass");
        assert!(boxes.len() <= MAX_BOXES, "{boxes:?}");
        let area: u32 = boxes.iter().map(|b| b[2] * b[3]).sum();
        assert!(
            area * 4 < fb.0 * fb.1,
            "the boxes cover {area} pixels: {boxes:?}"
        );
        assert!(
            boxes.iter().any(|b| b[1] < 360 && b[3] < 300),
            "the playhead keeps a box of its own: {boxes:?}"
        );
    }

    /// **The atlas follows what its boxes need, by steps.** It is made a
    /// step past their extent, boxes that move or change by a little keep
    /// it, and boxes that need far less let it go, so what a frame clears
    /// and resolves stays near what its boxes cover.
    #[test]
    fn the_atlas_follows_what_its_boxes_need_by_steps() {
        let limit = 8192;
        assert_eq!(atlas_size((6, 600), limit), (64, 640));
        assert_eq!(atlas_size((1, 1), limit), (64, 64));
        assert_eq!(atlas_size((9000, 10), limit), (8192, 64));
        let made = atlas_size((1800, 150), limit);
        assert!(serves(made, (1800, 150), limit));
        assert!(serves(made, (1790, 170), limit), "a meter's level moved");
        assert!(!serves(made, (1800, 200), limit), "they outgrew it");
        assert!(!serves(made, (900, 100), limit), "it is far past them");
    }

    /// **Tall boxes and wide ones pack into little more than they cover.**
    /// The boxes of the multitrack with its mixer playing: two playheads
    /// the height of the lanes, the strips' meters and the status bar's
    /// reading. In a row they took an atlas several times their pixels; on
    /// a skyline, none overlaps another and the extent stays under twice
    /// their area.
    #[test]
    fn tall_boxes_and_wide_ones_pack_into_little_more_than_they_cover() {
        let sizes = [
            (12, 519),
            (7, 525),
            (512, 153),
            (180, 153),
            (93, 153),
            (291, 153),
            (224, 24),
            (92, 153),
        ];
        let (at, extent) = pack(&sizes, 8192).expect("they fit");
        let area: u32 = sizes.iter().map(|s| s.0 * s.1).sum();
        assert!(
            extent.0 * extent.1 < 2 * area,
            "{extent:?} for {area} pixels: {at:?}"
        );
        for i in 0..sizes.len() {
            let a = (at[i].0, at[i].1, at[i].0 + sizes[i].0, at[i].1 + sizes[i].1);
            assert!(a.2 <= extent.0 && a.3 <= extent.1, "{i} lies outside");
            for j in i + 1..sizes.len() {
                let b = (at[j].0, at[j].1, at[j].0 + sizes[j].0, at[j].1 + sizes[j].1);
                let overlap = a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3;
                assert!(!overlap, "{i} and {j} overlap: {at:?}");
            }
        }
        assert!(pack(&[(9000, 10)], 8192).is_none(), "wider than the card");
    }

    /// **A box that joins two others takes both in**, whichever came first.
    #[test]
    fn a_box_between_two_joins_them_all() {
        let tris = [
            [0.0, 0.0, 10.0, 10.0],
            [100.0, 0.0, 110.0, 10.0],
            [20.0, 0.0, 90.0, 10.0],
        ];
        assert_eq!(join(&tris, 0.0), vec![[0.0, 0.0, 110.0, 10.0]]);
    }
}
