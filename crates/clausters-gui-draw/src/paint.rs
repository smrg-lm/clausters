//! 2D colored geometry: the host's one drawing primitive for chrome, controls
//! and text.
//!
//! Everything the GUI host paints that is not the heavy `waveform` view -- panel
//! backgrounds, sliders, knobs, buttons, toggles and the bitmap glyphs of labels
//! and values -- is a batch of flat-colored triangles. [`Mesh`] accumulates them
//! in **device pixels** (top-left origin) with convenience builders (rect, quad,
//! line, disc), and the host's `Painter` uploads the batch once and draws it in a single
//! call, converting pixel space to clip space in the shader feed. It is the same
//! shape the waveform's column pipeline draws, so it stands on verified ground;
//! one pipeline, no textures.
//!
//! The batch never travels alone: it travels with the two role tables every
//! paint site reads, and that triple is [`Draw`](crate::draw::Draw), what a
//! draw function takes.

use crate::rect::Rect;
use crate::theme::Color;

/// `[x, y, r, g, b, a]` per vertex, position in device pixels.
pub const FLOATS_PER_VERTEX: usize = 6;

/// `[x, y, u, v, r, g, b, a]` per glyph vertex -- the same, plus where in the
/// atlas texture it samples. A picture's vertices are laid out the same.
pub const FLOATS_PER_GLYPH_VERTEX: usize = 8;

/// **How a widget's own triangles are emitted** -- the two paint capabilities
/// that are a property of the *widget* rather than of a drawing site: its
/// resolved opacity and the corner radius of the boxes it lays down.
///
/// Both ride the [`Mesh`] beside its clip rectangle, for the same reason the
/// clip does: they apply to a *run* of triangles (everything one widget
/// contributes) rather than to one call, so no draw function grows a parameter
/// and no element has to be told it is being faded. The frame sets one of these
/// per placement, and every primitive emitted until the next one carries it.
///
/// The bound is deliberate and is the milestone's own: this is **per-primitive
/// alpha**, not layer compositing. Two overlapping shapes inside a faded widget
/// show through each other, because there is no second target to compose -- and
/// a second target is exactly the batch the crate does not split.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ink {
    /// The multiplier applied to every emitted vertex's alpha. `1.0` is opaque,
    /// which is what everything that says nothing draws at.
    pub alpha: f32,
    /// The corner radius of the axis-aligned boxes emitted while it is set, in
    /// **physical** pixels (the wire's logical number, through the placement's
    /// scale). `0.0` is a square corner. Clamped per box to half its shorter
    /// side, so a hairline keeps its shape and only a real box rounds.
    pub radius: f32,
}

impl Default for Ink {
    /// Opaque and square: what every widget draws at unless it asked otherwise.
    fn default() -> Self {
        Self {
            alpha: 1.0,
            radius: 0.0,
        }
    }
}

/// The rectangle four corners describe when **every edge is axis-parallel**,
/// or `None` for anything rotated. Winding- and origin-agnostic: it checks the
/// edges rather than a corner order, so it recognizes the quad whichever corner
/// it starts from and whichever way it goes round -- [`Mesh::rect`] builds one
/// order, an axis-parallel [`Mesh::line`] another.
///
/// The rect is the corners' bounding box, which for such a quad *is* the quad.
fn axis_aligned(p: &[[f32; 2]; 4]) -> Option<Rect> {
    for i in 0..4 {
        let (a, b) = (p[i], p[(i + 1) % 4]);
        // One edge with neither endpoint shared is a diagonal: not our case.
        if a[0] != b[0] && a[1] != b[1] {
            return None;
        }
    }
    let (mut x0, mut y0) = (f32::INFINITY, f32::INFINITY);
    let (mut x1, mut y1) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for q in p {
        x0 = x0.min(q[0]);
        y0 = y0.min(q[1]);
        x1 = x1.max(q[0]);
        y1 = y1.max(q[1]);
    }
    Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// **A textured quad from `(x0, y0)` to `(x1, y1)` showing `uv`** (`[u0,
/// v0, u1, v1]`), into `out` as [`Mesh::textured`] lays one down, its
/// alpha already inked: cut to `clip` with its texture coordinates cut in
/// the same proportion, so half a letter at an edge shows its half.
fn textured_quad(out: &mut Vec<f32>, at: [f32; 4], uv: [f32; 4], color: Color, clip: Option<Rect>) {
    let [mut x0, mut y0, mut x1, mut y1] = at;
    let [mut u0, mut v0, mut u1, mut v1] = uv;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    if let Some(clip) = clip {
        let (cx0, cy0) = (clip.x, clip.y);
        let (cx1, cy1) = (clip.x + clip.w, clip.y + clip.h);
        if x1 <= cx0 || x0 >= cx1 || y1 <= cy0 || y0 >= cy1 {
            return; // fully outside
        }
        let (du, dv) = ((u1 - u0) / (x1 - x0), (v1 - v0) / (y1 - y0));
        if x0 < cx0 {
            u0 += (cx0 - x0) * du;
            x0 = cx0;
        }
        if x1 > cx1 {
            u1 -= (x1 - cx1) * du;
            x1 = cx1;
        }
        if y0 < cy0 {
            v0 += (cy0 - y0) * dv;
            y0 = cy0;
        }
        if y1 > cy1 {
            v1 -= (y1 - cy1) * dv;
            y1 = cy1;
        }
    }
    let mut vertex = |x: f32, y: f32, u: f32, v: f32| {
        out.extend_from_slice(&[x, y, u, v, color[0], color[1], color[2], color[3]]);
    };
    vertex(x0, y1, u0, v1);
    vertex(x1, y1, u1, v1);
    vertex(x1, y0, u1, v0);
    vertex(x0, y1, u0, v1);
    vertex(x1, y0, u1, v0);
    vertex(x0, y0, u0, v0);
}

/// **Textured quads laid down before, cut to `clip`** into `out`: each
/// read back from two of its opposite corners (a mirrored one as well, its
/// corners swapped), copied as it is when it lies inside and dropped when
/// it lies outside.
fn cut_textured(out: &mut Vec<f32>, quads: &[f32], clip: Rect) {
    const QUAD: usize = 6 * FLOATS_PER_GLYPH_VERTEX;
    let (cx1, cy1) = (clip.x + clip.w, clip.y + clip.h);
    for q in quads.as_chunks::<QUAD>().0 {
        // the first corner, then its opposite: (x0, y1) and (x1, y0)
        let (a, b) = (&q[..8], &q[16..24]);
        let ((x0, u0), (x1, u1)) = if a[0] <= b[0] {
            ((a[0], a[2]), (b[0], b[2]))
        } else {
            ((b[0], b[2]), (a[0], a[2]))
        };
        let ((y0, v0), (y1, v1)) = if b[1] <= a[1] {
            ((b[1], b[3]), (a[1], a[3]))
        } else {
            ((a[1], a[3]), (b[1], b[3]))
        };
        if x0 >= clip.x && y0 >= clip.y && x1 <= cx1 && y1 <= cy1 {
            out.extend_from_slice(q);
            continue;
        }
        let color = [a[4], a[5], a[6], a[7]];
        textured_quad(out, [x0, y0, x1, y1], [u0, v0, u1, v1], color, Some(clip));
    }
}

/// The part of the convex `poly` where `inside` is not negative, its colors
/// taken where the cut falls.
fn cut_poly(
    poly: &[[f32; FLOATS_PER_VERTEX]],
    inside: impl Fn(&[f32; FLOATS_PER_VERTEX]) -> f32,
) -> Vec<[f32; FLOATS_PER_VERTEX]> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    for (i, p) in poly.iter().enumerate() {
        let q = &poly[(i + 1) % poly.len()];
        let (a, b) = (inside(p), inside(q));
        if a >= 0.0 {
            out.push(*p);
        }
        if (a > 0.0 && b < 0.0) || (a < 0.0 && b > 0.0) {
            let t = a / (a - b);
            out.push(std::array::from_fn(|k| p[k] + (q[k] - p[k]) * t));
        }
    }
    out
}

/// The convex `poly` as a fan of triangles, into `out`; nothing for one with
/// no area.
fn fan(out: &mut Vec<f32>, poly: &[[f32; FLOATS_PER_VERTEX]]) {
    for pair in poly.windows(2).skip(1) {
        let [a, b, c] = [&poly[0], &pair[0], &pair[1]];
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        if area != 0.0 {
            out.extend([a, b, c].into_iter().flatten());
        }
    }
}

/// The four corner arcs of a rounded `r`, as `(centre x, centre y, the angle
/// the quarter starts at)` -- top-left, top-right, bottom-right, bottom-left,
/// in a y-downwards space. One table, so a filled box and the frame around it
/// turn about the same centres.
fn corners(r: Rect, radius: f32) -> [(f32, f32, f32); 4] {
    let (x0, y0) = (r.x + radius, r.y + radius);
    let (x1, y1) = (r.x + r.w - radius, r.y + r.h - radius);
    [
        (x0, y0, std::f32::consts::PI),
        (x1, y0, 1.5 * std::f32::consts::PI),
        (x1, y1, 0.0),
        (x0, y1, 0.5 * std::f32::consts::PI),
    ]
}

/// **The outline of `r` with `radius` corners, grown by `d`** (shrunk when
/// it is negative, never past its middle), clockwise from the top-left
/// corner's start: the same number of points whatever the radius, so two
/// contours of one shape pair point by point. Shrunk past its radius, a
/// corner is a point that keeps moving in.
fn contour(r: Rect, radius: f32, d: f32) -> Vec<[f32; 2]> {
    const SEGMENTS: usize = 6;
    let radius = radius.min(r.w * 0.5).min(r.h * 0.5).max(0.0);
    let d = d.max(-0.5 * r.w.min(r.h));
    // the contour's corner radius, or how far past its corner it has moved
    let e = radius + d;
    let mut points = Vec::with_capacity(4 * (SEGMENTS + 1));
    for (cx, cy, from) in corners(r, radius) {
        let to = from + std::f32::consts::FRAC_PI_2;
        // the corner's outward diagonal, one unit along each axis
        let (ox, oy) = (from.cos() + to.cos(), from.sin() + to.sin());
        let (cx, cy) = if e < 0.0 {
            (cx + e * ox, cy + e * oy)
        } else {
            (cx, cy)
        };
        let rad = e.max(0.0);
        for i in 0..=SEGMENTS {
            let a = from + std::f32::consts::FRAC_PI_2 * i as f32 / SEGMENTS as f32;
            points.push([cx + rad * a.cos(), cy + rad * a.sin()]);
        }
    }
    points
}

/// A batch of flat-colored triangles in device-pixel space.
#[derive(Clone, Default)]
pub struct Mesh {
    verts: Vec<f32>,
    /// The **glyph** vertices of the `font-atlas` feature, when a face is
    /// loaded: `[x, y, u, v, r, g, b, a]` each, sampling the window's atlas
    /// texture. A second list rather than a second `Mesh` because the two are
    /// one picture: they share this batch's clip rectangle, they are uploaded
    /// together, and they are drawn back to back -- the glyphs over the flat
    /// geometry of *their own* batch, which is where text always sat (the
    /// overlay batch still paints over both).
    #[cfg(feature = "font-atlas")]
    glyphs: Vec<f32>,
    /// The **picture** vertices, laid out as the glyphs' (`[x, y, u, v, r, g,
    /// b, a]`), sampling the window's copy of the sheet of pictures
    /// ([`crate::image`]): drawn over the flat geometry and under the
    /// glyphs of their batch.
    images: Vec<f32>,
    /// The active clip rectangle, if any: every triangle emitted while it is
    /// set is clipped to it geometrically (so a scrolled widget's chrome never
    /// bleeds outside its `scroll` container). Geometry, not a GPU scissor --
    /// the batch stays **one** upload and one draw on every front.
    clip: Option<Rect>,
    /// The active [`Ink`]: the opacity every emitted vertex is multiplied by
    /// and the corner radius [`rect`](Self::rect) lays its boxes down with. Set
    /// per widget by the frame, exactly where the clip is.
    ink: Ink,
}

impl Mesh {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.verts.clear();
        self.images.clear();
        #[cfg(feature = "font-atlas")]
        self.glyphs.clear();
    }

    /// Everything `other` holds, after what this batch already has -- so it
    /// draws over it. The vertices are finished geometry (clipped and inked
    /// where they were emitted), so a batch built on the side joins this one
    /// with nothing to resolve.
    pub fn append(&mut self, other: &Mesh) {
        self.verts.extend_from_slice(&other.verts);
        self.images.extend_from_slice(&other.images);
        #[cfg(feature = "font-atlas")]
        self.glyphs.extend_from_slice(&other.glyphs);
    }

    /// **What [`append`](Self::append) adds, cut to this batch's clip**:
    /// `other` drawn under a wider clip (or none) joins this one as if it
    /// had been drawn here. A triangle inside the clip is copied as it is,
    /// one outside is dropped, and one across an edge is cut as
    /// [`tri`](Self::tri) cuts it, its colors taken where the cut falls; a
    /// picture's quad or a glyph's is cut with its texture coordinates.
    pub fn append_cut(&mut self, other: &Mesh) {
        let Some(clip) = self.clip else {
            self.append(other);
            return;
        };
        // the alphas are inked already: what cuts them adds no ink
        let ink = std::mem::take(&mut self.ink);
        let (x1, y1) = (clip.x + clip.w, clip.y + clip.h);
        let out = |x: f32, y: f32| {
            u8::from(x < clip.x)
                | u8::from(x > x1) << 1
                | u8::from(y < clip.y) << 2
                | u8::from(y > y1) << 3
        };
        for t in other.verts.as_chunks::<{ 3 * FLOATS_PER_VERTEX }>().0 {
            let (a, b, c) = (&t[..6], &t[6..12], &t[12..]);
            let (oa, ob, oc) = (out(a[0], a[1]), out(b[0], b[1]), out(c[0], c[1]));
            if oa | ob | oc == 0 {
                self.verts.extend_from_slice(t);
                continue;
            }
            if oa & ob & oc != 0 {
                continue;
            }
            let corner = |v: &[f32]| ([v[0], v[1]], [v[2], v[3], v[4], v[5]]);
            let (a, b, c) = (corner(a), corner(b), corner(c));
            if a.1 == b.1 && b.1 == c.1 {
                self.tri(a.0, b.0, c.0, a.1);
            } else {
                self.tri_shaded([a.0, b.0, c.0], [a.1, b.1, c.1]);
            }
        }
        self.ink = ink;
        cut_textured(&mut self.images, &other.images, clip);
        #[cfg(feature = "font-atlas")]
        cut_textured(&mut self.glyphs, &other.glyphs, clip);
    }

    /// **What the batch holds, veiled above `line`**: every part of it over
    /// the polyline (whose `x` never goes back) takes the color it would show
    /// under a translucent `veil`, and the rest stays as it is, a triangle
    /// across the line cut along it. The ground between is not touched, which
    /// is what tells it from a veil drawn over the batch: one picture is
    /// greyed and not what lies behind it.
    pub fn veil_above(&mut self, line: &[[f32; 2]], veil: Color) {
        let (Some(first), Some(last)) = (line.first(), line.last()) else {
            return;
        };
        // over a color of any alpha: the ground it lets through is veiled on
        // its own
        let under = |c: &mut [f32]| {
            for (c, v) in c.iter_mut().zip(&veil[..3]) {
                *c = v * veil[3] + *c * (1.0 - veil[3]);
            }
        };
        let verts = std::mem::take(&mut self.verts);
        for t in verts.as_chunks::<{ 3 * FLOATS_PER_VERTEX }>().0 {
            let xs = [t[0], t[6], t[12]];
            let lo = xs.iter().copied().fold(f32::INFINITY, f32::min);
            let hi = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            if hi <= first[0] || lo >= last[0] {
                self.verts.extend_from_slice(t);
                continue;
            }
            let whole: Vec<[f32; FLOATS_PER_VERTEX]> = t.as_chunks().0.to_vec();
            fan(&mut self.verts, &cut_poly(&whole, |v| first[0] - v[0]));
            fan(&mut self.verts, &cut_poly(&whole, |v| v[0] - last[0]));
            let from = line.partition_point(|p| p[0] <= lo).saturating_sub(1);
            for step in line[from..].windows(2) {
                let ([x0, y0], [x1, y1]) = (step[0], step[1]);
                if x0 >= hi {
                    break;
                }
                if x1 <= x0 {
                    continue;
                }
                let column = cut_poly(&whole, |v| v[0] - x0);
                let column = cut_poly(&column, |v| x1 - v[0]);
                let below = |v: &[f32; FLOATS_PER_VERTEX]| {
                    v[1] - (y0 + (v[0] - x0) / (x1 - x0) * (y1 - y0))
                };
                fan(&mut self.verts, &cut_poly(&column, below));
                let mut above = cut_poly(&column, |v| -below(v));
                for v in &mut above {
                    under(&mut v[2..5]);
                }
                fan(&mut self.verts, &above);
            }
        }
        // a letter is greyed whole, by where its middle is
        #[cfg(feature = "font-atlas")]
        for quad in self
            .glyphs
            .as_chunks_mut::<{ 6 * FLOATS_PER_GLYPH_VERTEX }>()
            .0
        {
            let corner = 2 * FLOATS_PER_GLYPH_VERTEX;
            let x = (quad[0] + quad[corner]) * 0.5;
            let y = (quad[1] + quad[corner + 1]) * 0.5;
            let veiled = line.windows(2).any(|step| {
                let ([x0, y0], [x1, y1]) = (step[0], step[1]);
                x >= x0 && x < x1 && y < y0 + (x - x0) / (x1 - x0) * (y1 - y0)
            });
            if veiled {
                for v in quad.as_chunks_mut::<FLOATS_PER_GLYPH_VERTEX>().0 {
                    under(&mut v[4..7]);
                }
            }
        }
    }

    /// What [`append`](Self::append) adds, moved by `(dx, dy)` device pixels:
    /// a batch drawn in one surface's pixels joining another's, as the
    /// popups of a pane join the dock's picture.
    pub fn append_shifted(&mut self, other: &Mesh, dx: f32, dy: f32) {
        fn shifted(into: &mut Vec<f32>, verts: &[f32], stride: usize, dx: f32, dy: f32) {
            into.reserve(verts.len());
            for v in verts.chunks_exact(stride) {
                into.push(v[0] + dx);
                into.push(v[1] + dy);
                into.extend_from_slice(&v[2..]);
            }
        }
        shifted(&mut self.verts, &other.verts, FLOATS_PER_VERTEX, dx, dy);
        shifted(
            &mut self.images,
            &other.images,
            FLOATS_PER_GLYPH_VERTEX,
            dx,
            dy,
        );
        #[cfg(feature = "font-atlas")]
        shifted(
            &mut self.glyphs,
            &other.glyphs,
            FLOATS_PER_GLYPH_VERTEX,
            dx,
            dy,
        );
    }

    pub fn is_empty(&self) -> bool {
        #[cfg(feature = "font-atlas")]
        if !self.glyphs.is_empty() {
            return false;
        }
        self.verts.is_empty() && self.images.is_empty()
    }

    /// **Where each of its triangles lies**, flat and glyph, as `[x0, y0,
    /// x1, y1]` in device pixels: what a frame reads to know which pixels a
    /// batch covers.
    pub fn triangle_bounds(&self) -> Vec<[f32; 4]> {
        fn bounds(out: &mut Vec<[f32; 4]>, verts: &[f32], stride: usize) {
            for tri in verts.chunks_exact(stride * 3) {
                let (mut b, mut i) = ([f32::MAX, f32::MAX, f32::MIN, f32::MIN], 0);
                while i < tri.len() {
                    b = [
                        b[0].min(tri[i]),
                        b[1].min(tri[i + 1]),
                        b[2].max(tri[i]),
                        b[3].max(tri[i + 1]),
                    ];
                    i += stride;
                }
                out.push(b);
            }
        }
        let mut out = Vec::new();
        bounds(&mut out, &self.verts, FLOATS_PER_VERTEX);
        bounds(&mut out, &self.images, FLOATS_PER_GLYPH_VERTEX);
        #[cfg(feature = "font-atlas")]
        bounds(&mut out, &self.glyphs, FLOATS_PER_GLYPH_VERTEX);
        out
    }

    /// Whether this batch draws what `other` does, to within `slack` device
    /// pixels: the same vertices in the same colors, none of them further than
    /// that from its counterpart.
    ///
    /// What a frame asks of a live layer before drawing it again: a line that
    /// moved a hundredth of a pixel since the picture on screen is that
    /// picture, and a frame drawn for it is spent on nothing a reader can see.
    pub fn near(&self, other: &Mesh, slack: f32) -> bool {
        let same = |a: &[f32], b: &[f32], stride: usize| {
            a.len() == b.len()
                && a.chunks_exact(stride)
                    .zip(b.chunks_exact(stride))
                    .all(|(v, w)| {
                        (v[0] - w[0]).abs() <= slack
                            && (v[1] - w[1]).abs() <= slack
                            && v[2..] == w[2..]
                    })
        };
        #[cfg(feature = "font-atlas")]
        if !same(&self.glyphs, &other.glyphs, FLOATS_PER_GLYPH_VERTEX) {
            return false;
        }
        same(&self.images, &other.images, FLOATS_PER_GLYPH_VERTEX)
            && same(&self.verts, &other.verts, FLOATS_PER_VERTEX)
    }

    /// A glyph quad: `r` in device pixels, textured with `uv` (`[u0, v0, u1,
    /// v1]` of the atlas) and tinted `color`.
    ///
    /// Clipping is the same clamp an axis-aligned [`quad`](Self::quad) takes --
    /// a glyph is always axis-aligned -- with the texture coordinates cut in the
    /// same proportion, so half a letter at a `scroll`'s edge shows exactly its
    /// left half rather than a squeezed whole one.
    #[cfg(feature = "font-atlas")]
    pub fn glyph(&mut self, r: Rect, uv: [f32; 4], color: Color) {
        let mut glyphs = std::mem::take(&mut self.glyphs);
        self.textured(&mut glyphs, r, uv, color);
        self.glyphs = glyphs;
    }

    /// **A picture's quad**: `r` in device pixels, showing `uv` (`[u0, v0,
    /// u1, v1]`, texels of the sheet of pictures, [`crate::image`]), clipped
    /// as a glyph is and drawn at the [`Ink`]'s opacity.
    pub fn image(&mut self, r: Rect, uv: [f32; 4]) {
        let mut images = std::mem::take(&mut self.images);
        self.textured(&mut images, r, uv, [1.0, 1.0, 1.0, 1.0]);
        self.images = images;
    }

    /// A textured quad into `out`, clipped to the clip rectangle with its
    /// texture coordinates cut in proportion.
    fn textured(&self, out: &mut Vec<f32>, r: Rect, uv: [f32; 4], color: Color) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let color = [color[0], color[1], color[2], color[3] * self.ink.alpha];
        textured_quad(out, [r.x, r.y, r.x + r.w, r.y + r.h], uv, color, self.clip);
    }

    /// The picture vertices accumulated, laid out as the glyphs'.
    pub fn image_vertices(&self) -> &[f32] {
        &self.images
    }

    /// The flat vertices accumulated, `[x, y, r, g, b, a]` each.
    pub fn flat_vertices(&self) -> &[f32] {
        &self.verts
    }

    /// **The flat triangles drawn into pixels by the processor**: `w` by
    /// `h` of straight-alpha RGBA, the batch's origin at the first pixel's
    /// corner. For a picture a platform takes as pixels -- a pointer drawn
    /// from an icon -- never for a frame, which the card draws.
    ///
    /// Each pixel is sampled four by four. The triangles of one color are
    /// one coverage, as one shape (a stroke's pieces overlap and meet edge
    /// to edge, and two half-covered samples of one shape are one covered
    /// one), and each color in the order drawn is laid over what is under it.
    pub fn rasterize(&self, w: u32, h: u32) -> Vec<u8> {
        const N: usize = 4;
        let (w, h) = (w as usize, h as usize);
        let mut out = vec![[0.0f32; 4]; w * h];
        let tris: Vec<&[f32; 3 * FLOATS_PER_VERTEX]> = self
            .verts
            .as_chunks::<{ 3 * FLOATS_PER_VERTEX }>()
            .0
            .iter()
            .collect();
        let mut i = 0;
        while i < tris.len() {
            let color = [tris[i][2], tris[i][3], tris[i][4], tris[i][5]];
            let mut j = i;
            while j < tris.len() && tris[j][2..6] == color {
                j += 1;
            }
            let mut mask = vec![false; w * h * N * N];
            for t in &tris[i..j] {
                let p = |k: usize| (t[k * FLOATS_PER_VERTEX], t[k * FLOATS_PER_VERTEX + 1]);
                let (a, b, c) = (p(0), p(1), p(2));
                let edge = |p: (f32, f32), q: (f32, f32), x: f32, y: f32| {
                    (q.0 - p.0) * (y - p.1) - (q.1 - p.1) * (x - p.0)
                };
                let area = edge(a, b, c.0, c.1);
                if area.abs() < 1e-9 {
                    continue;
                }
                let lo = |v: f32, n: usize| ((v.floor().max(0.0)) as usize).min(n);
                let hi = |v: f32, n: usize| ((v.ceil().max(0.0)) as usize).min(n);
                let (x0, x1) = (lo(a.0.min(b.0).min(c.0), w), hi(a.0.max(b.0).max(c.0), w));
                let (y0, y1) = (lo(a.1.min(b.1).min(c.1), h), hi(a.1.max(b.1).max(c.1), h));
                for py in y0..y1 {
                    for px in x0..x1 {
                        for sy in 0..N {
                            for sx in 0..N {
                                let x = px as f32 + (sx as f32 + 0.5) / N as f32;
                                let y = py as f32 + (sy as f32 + 0.5) / N as f32;
                                let (e0, e1, e2) =
                                    (edge(a, b, x, y), edge(b, c, x, y), edge(c, a, x, y));
                                let inside = if area > 0.0 {
                                    e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0
                                } else {
                                    e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0
                                };
                                if inside {
                                    mask[((py * N + sy) * w + px) * N + sx] = true;
                                }
                            }
                        }
                    }
                }
            }
            for py in 0..h {
                for px in 0..w {
                    let covered = (0..N)
                        .flat_map(|sy| (0..N).map(move |sx| (sy, sx)))
                        .filter(|&(sy, sx)| mask[((py * N + sy) * w + px) * N + sx])
                        .count();
                    let a = color[3] * covered as f32 / (N * N) as f32;
                    let d = &mut out[py * w + px];
                    // premultiplied, the new over what is there
                    for k in 0..3 {
                        d[k] = color[k] * a + d[k] * (1.0 - a);
                    }
                    d[3] = a + d[3] * (1.0 - a);
                }
            }
            i = j;
        }
        out.iter()
            .flat_map(|&[r, g, b, a]| {
                let un = |c: f32| {
                    let v = if a > 0.0 { c / a } else { 0.0 };
                    (v.clamp(0.0, 1.0) * 255.0).round() as u8
                };
                [
                    un(r),
                    un(g),
                    un(b),
                    (a.clamp(0.0, 1.0) * 255.0).round() as u8,
                ]
            })
            .collect()
    }

    /// The glyph vertices accumulated, `[x, y, u, v, r, g, b, a]` each.
    #[cfg(feature = "font-atlas")]
    pub fn glyph_vertices(&self) -> &[f32] {
        &self.glyphs
    }

    /// The alpha of every accumulated flat vertex -- what a test asks to see
    /// the [`Ink`]'s opacity in the batch itself.
    #[cfg(any(test, feature = "probe"))]
    pub fn alphas(&self) -> impl Iterator<Item = f32> + '_ {
        self.verts
            .as_chunks::<FLOATS_PER_VERTEX>()
            .0
            .iter()
            .map(|v| v[5])
    }

    /// The `(y, colour)` of every accumulated flat vertex -- what a test asks
    /// to see a gradient in the batch itself.
    #[cfg(any(test, feature = "probe"))]
    pub fn colors_by_y(&self) -> impl Iterator<Item = (f32, Color)> + '_ {
        self.verts
            .as_chunks::<FLOATS_PER_VERTEX>()
            .0
            .iter()
            .map(|v| (v[1], [v[2], v[3], v[4], v[5]]))
    }

    /// The `(x, y)` of every accumulated vertex, for bounds/layout tests --
    /// the flat geometry's and, where a face is drawing them, the glyphs'.
    #[cfg(any(test, feature = "probe"))]
    pub fn positions(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        let flat = self
            .verts
            .as_chunks::<FLOATS_PER_VERTEX>()
            .0
            .iter()
            .map(|v| (v[0], v[1]));
        #[cfg(feature = "font-atlas")]
        let flat = flat.chain(
            self.glyphs
                .as_chunks::<FLOATS_PER_GLYPH_VERTEX>()
                .0
                .iter()
                .map(|v| (v[0], v[1])),
        );
        flat
    }

    fn vertex(&mut self, p: [f32; 2], c: Color) {
        self.verts
            .extend_from_slice(&[p[0], p[1], c[0], c[1], c[2], c[3] * self.ink.alpha]);
    }

    /// Sets (or clears) the clip rectangle applied to everything emitted next.
    pub fn set_clip(&mut self, clip: Option<Rect>) {
        self.clip = clip;
    }

    /// The clip rectangle currently in force, so a drawing that bounds itself
    /// can narrow it and put back what it found.
    pub fn clip(&self) -> Option<Rect> {
        self.clip
    }

    /// Sets the [`Ink`] -- the opacity and the corner radius -- everything
    /// emitted next carries. The frame sets one per placed widget, beside its
    /// clip; [`Ink::default`] restores opaque square drawing.
    pub fn set_ink(&mut self, ink: Ink) {
        self.ink = Ink {
            alpha: ink.alpha.clamp(0.0, 1.0),
            radius: ink.radius.max(0.0),
        };
    }

    /// The [`Ink`] currently in force.
    pub fn ink(&self) -> Ink {
        self.ink
    }

    /// A triangle, emitted verbatim -- the caller has already established that
    /// it needs no clipping (there is none, or it survived the clamp).
    fn tri_raw(&mut self, a: [f32; 2], b: [f32; 2], c: [f32; 2], color: Color) {
        self.vertex(a, color);
        self.vertex(b, color);
        self.vertex(c, color);
    }

    /// **Triangles kept at a place, drawn at another**: `corners` (three to a
    /// triangle) moved by `offset`, in `color`. `bounds` is the box they span
    /// before the move: when it lands wholly inside the clip, or there is
    /// none, the corners go straight in with nothing asked of each; otherwise
    /// each triangle is clipped as [`tri`](Self::tri) clips it.
    ///
    /// What a shape kept by size is drawn with -- a symbol, a page -- so the
    /// work of drawing one again is the vertices it is, and no more.
    pub fn tris_at(&mut self, corners: &[[f32; 2]], bounds: Rect, offset: [f32; 2], color: Color) {
        let moved = |p: [f32; 2]| [p[0] + offset[0], p[1] + offset[1]];
        let inside = self.clip.is_none_or(|clip| {
            let (x0, y0) = (bounds.x + offset[0], bounds.y + offset[1]);
            x0 >= clip.x
                && y0 >= clip.y
                && x0 + bounds.w <= clip.x + clip.w
                && y0 + bounds.h <= clip.y + clip.h
        });
        if inside {
            let alpha = color[3] * self.ink.alpha;
            self.verts.reserve(corners.len() * FLOATS_PER_VERTEX);
            for p in corners {
                let p = moved(*p);
                self.verts
                    .extend_from_slice(&[p[0], p[1], color[0], color[1], color[2], alpha]);
            }
            return;
        }
        for t in corners.as_chunks::<3>().0 {
            self.tri(moved(t[0]), moved(t[1]), moved(t[2]), color);
        }
    }

    /// **The corners of the flat triangles accumulated**, three to a
    /// triangle -- what a shape built once is kept as, to be drawn again by
    /// [`tris_at`](Self::tris_at).
    pub fn corners(&self) -> Vec<[f32; 2]> {
        self.verts
            .as_chunks::<FLOATS_PER_VERTEX>()
            .0
            .iter()
            .map(|v| [v[0], v[1]])
            .collect()
    }

    /// A triangle (clipped to the active clip rectangle, if any).
    pub fn tri(&mut self, a: [f32; 2], b: [f32; 2], c: [f32; 2], color: Color) {
        let Some(clip) = self.clip else {
            self.tri_raw(a, b, c, color);
            return;
        };
        // **Most triangles are wholly in or wholly out**, and neither needs
        // cutting: a page of notation or a row of symbols is thousands of
        // small triangles inside one scroll area, and each was being walked
        // round the rectangle's four edges to come out as itself. Which side
        // of each edge a corner is on says it in a few comparisons -- all
        // three inside every edge is the triangle as it is, all three outside
        // one edge is nothing -- and only one that straddles an edge is cut.
        let (x1, y1) = (clip.x + clip.w, clip.y + clip.h);
        let out = |p: [f32; 2]| {
            u8::from(p[0] < clip.x)
                | u8::from(p[0] > x1) << 1
                | u8::from(p[1] < clip.y) << 2
                | u8::from(p[1] > y1) << 3
        };
        let (oa, ob, oc) = (out(a), out(b), out(c));
        if oa | ob | oc == 0 {
            self.tri_raw(a, b, c, color);
            return;
        }
        if oa & ob & oc != 0 {
            return;
        }
        // Sutherland-Hodgman against the clip rect's four half-planes: a
        // triangle clips to a convex polygon of at most 7 vertices, emitted
        // as a fan.
        let mut poly = [[0.0f32; 2]; 8];
        let mut n = 3;
        poly[..3].copy_from_slice(&[a, b, c]);
        for edge in 0..4 {
            let inside = |p: [f32; 2]| match edge {
                0 => p[0] >= clip.x,
                1 => p[0] <= clip.x + clip.w,
                2 => p[1] >= clip.y,
                _ => p[1] <= clip.y + clip.h,
            };
            let cross = |p: [f32; 2], q: [f32; 2]| {
                let (bound, axis) = match edge {
                    0 => (clip.x, 0),
                    1 => (clip.x + clip.w, 0),
                    2 => (clip.y, 1),
                    _ => (clip.y + clip.h, 1),
                };
                let other = 1 - axis;
                let t = (bound - p[axis]) / (q[axis] - p[axis]);
                let mut v = [0.0f32; 2];
                // The clipped axis lands *exactly* on the boundary (an
                // interpolated value can round just past it and re-enter the
                // next edge's outside), the other one interpolates.
                v[axis] = bound;
                v[other] = p[other] + t * (q[other] - p[other]);
                v
            };
            let mut next = [[0.0f32; 2]; 8];
            let mut m = 0;
            for i in 0..n {
                let (p, q) = (poly[i], poly[(i + 1) % n]);
                if inside(p) {
                    next[m] = p;
                    m += 1;
                    if !inside(q) {
                        next[m] = cross(p, q);
                        m += 1;
                    }
                } else if inside(q) {
                    next[m] = cross(p, q);
                    m += 1;
                }
            }
            poly = next;
            n = m;
            if n == 0 {
                return; // fully outside
            }
        }
        for i in 1..n - 1 {
            self.vertex(poly[0], color);
            self.vertex(poly[i], color);
            self.vertex(poly[i + 1], color);
        }
    }

    /// A quad from four corners in order (two triangles); winding-agnostic
    /// because the pipeline does not cull.
    ///
    /// **Clipping an axis-aligned quad is a clamp**, not a polygon pass, and
    /// that is the case almost all of the chrome is: a panel, a lane, a note
    /// body, a waveform column, a horizontal or vertical hairline. Since a
    /// rectangle intersected with a rectangle *is* a rectangle, the general
    /// [`tri`] clipper would spend a four-half-plane Sutherland-Hodgman pass
    /// per triangle to rediscover geometry two `min`/`max` pairs give exactly --
    /// measured at 2.6-6.9x the cost of the unclipped path, against 1.10-1.17x
    /// for the clamp. Only rotated geometry (a disc's fan, a diagonal line, a
    /// glyph outline) still needs the general pass, and still gets it.
    ///
    /// [`tri`]: Mesh::tri
    pub fn quad(&mut self, p: [[f32; 2]; 4], color: Color) {
        if let Some(clip) = self.clip
            && let Some(r) = axis_aligned(&p)
        {
            let x0 = r.x.max(clip.x);
            let y0 = r.y.max(clip.y);
            let x1 = (r.x + r.w).min(clip.x + clip.w);
            let y1 = (r.y + r.h).min(clip.y + clip.h);
            if x1 <= x0 || y1 <= y0 {
                return; // clipped away entirely (or degenerate to begin with)
            }
            self.tri_raw([x0, y1], [x1, y1], [x1, y0], color);
            self.tri_raw([x0, y1], [x1, y0], [x0, y0], color);
            return;
        }
        self.tri(p[0], p[1], p[2], color);
        self.tri(p[0], p[2], p[3], color);
    }

    /// An axis-aligned rectangle -- **the box primitive**, and so the one that
    /// honors the active [`Ink`]'s corner radius: a widget that asked for
    /// rounded corners gets them on every box it lays down, and on nothing
    /// else. A line, a disc, a glyph and a raw quad keep their own shape,
    /// which is what stops a rounded widget from rounding its hairlines and
    /// its traces too.
    pub fn rect(&mut self, r: Rect, color: Color) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if self.ink.radius > 0.0 {
            let radius = self.ink.radius;
            return self.round_rect(r, radius, color);
        }
        self.square_rect(r, color);
    }

    /// A rectangle with square corners, whatever the active [`Ink`] says -- the
    /// primitive [`rect`](Self::rect) is when nothing asked for a radius, and
    /// what [`round_rect`](Self::round_rect) builds its straight parts from.
    fn square_rect(&mut self, r: Rect, color: Color) {
        self.quad(
            [
                [r.x, r.y + r.h],
                [r.x + r.w, r.y + r.h],
                [r.x + r.w, r.y],
                [r.x, r.y],
            ],
            color,
        );
    }

    /// A square-cornered rectangle whose colour runs from `top` at its upper
    /// edge to `bottom` at its lower one: two triangles with a colour per
    /// vertex, which the rasterizer interpolates -- a gradient for the cost of
    /// one quad, on the colours as written, since the surface is plain. The
    /// clip rectangle cuts it where it would cut a flat one, and a cut edge
    /// takes the colour the gradient has there.
    pub fn vgradient(&mut self, r: Rect, top: Color, bottom: Color) {
        let (mut x0, mut y0, mut x1, mut y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
        if let Some(clip) = self.clip {
            x0 = x0.max(clip.x);
            y0 = y0.max(clip.y);
            x1 = x1.min(clip.x + clip.w);
            y1 = y1.min(clip.y + clip.h);
        }
        if x1 <= x0 || y1 <= y0 || r.h <= 0.0 {
            return;
        }
        let at = |y: f32| -> Color {
            let t = (y - r.y) / r.h;
            std::array::from_fn(|i| top[i] + (bottom[i] - top[i]) * t)
        };
        let (upper, lower) = (at(y0), at(y1));
        self.vertex([x0, y1], lower);
        self.vertex([x1, y1], lower);
        self.vertex([x1, y0], upper);
        self.vertex([x0, y1], lower);
        self.vertex([x1, y0], upper);
        self.vertex([x0, y0], upper);
    }

    /// An axis-aligned rectangle with `radius`-rounded corners, tessellated
    /// into **this same batch**: three straight bands plus a quarter fan per
    /// corner, no second pipeline and no texture -- the way the score's outlines
    /// already reach the mesh.
    ///
    /// `radius` is clamped to half the shorter side (so it degenerates to a
    /// stadium, never to a self-crossing shape) and a radius under one pixel is
    /// a square corner: the arc would land inside a single pixel, which is a
    /// dozen triangles nobody can see. That clamp is also what lets the radius
    /// ride the [`Ink`] for a whole widget -- a divider, a track edge and a tick
    /// are one or two pixels thick, so they come out unchanged while the
    /// widget's own box rounds.
    pub fn round_rect(&mut self, r: Rect, radius: f32, color: Color) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let radius = radius.min(r.w * 0.5).min(r.h * 0.5);
        if radius < 1.0 {
            return self.square_rect(r, color);
        }
        // The straight parts: a full-height middle band and the two caps
        // between the corners. Every one of them is axis-aligned, so each takes
        // the clip's cheap clamp.
        self.square_rect(Rect::new(r.x, r.y + radius, r.w, r.h - 2.0 * radius), color);
        self.square_rect(
            Rect::new(r.x + radius, r.y, r.w - 2.0 * radius, radius),
            color,
        );
        self.square_rect(
            Rect::new(r.x + radius, r.y + r.h - radius, r.w - 2.0 * radius, radius),
            color,
        );
        // ...and a quarter fan per corner: the ring from the centre out, which
        // is a fan because its inner radius is zero.
        for (cx, cy, from) in corners(r, radius) {
            self.corner_ring(cx, cy, from, radius, 0.0, color);
        }
    }

    /// **A rounded rectangle whose edge fades over `blur`**: what a surface
    /// casts on the window, drawn as a browser draws a box's shadow -- the
    /// edge's coverage falls as a gaussian whose deviation is half the blur,
    /// from whole at `blur` inside the edge to nothing at `blur` outside it.
    ///
    /// Five contours of the shape, grown and shrunk across the blur, carry
    /// the coverage at their offset (one deviation apart), and the batch's
    /// colors are interpolated between them: rings of triangles with a color
    /// per vertex and a fan inside the innermost, in this same batch.
    pub fn soft_rect(&mut self, r: Rect, radius: f32, blur: f32, color: Color) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if blur < 0.5 {
            return self.round_rect(r, radius, color);
        }
        /// `(offset in blurs, coverage)` from inside the edge outwards.
        const RAMP: [(f32, f32); 5] = [
            (-1.0, 1.0),
            (-0.5, 0.841),
            (0.0, 0.5),
            (0.5, 0.159),
            (1.0, 0.0),
        ];
        let rings: Vec<(Vec<[f32; 2]>, Color)> = RAMP
            .iter()
            .map(|&(at, coverage)| {
                let d = at * blur;
                let mut c = color;
                c[3] *= coverage;
                (contour(r, radius, d), c)
            })
            .collect();
        // the inside, flat, as a fan from the middle
        let (core, c) = (&rings[0].0, rings[0].1);
        let mid = [r.x + r.w * 0.5, r.y + r.h * 0.5];
        for i in 0..core.len() {
            let j = (i + 1) % core.len();
            self.tri_shaded([mid, core[i], core[j]], [c, c, c]);
        }
        // and each ring between two contours
        for pair in rings.windows(2) {
            let ((a, ca), (b, cb)) = (&pair[0], &pair[1]);
            for i in 0..a.len() {
                let j = (i + 1) % a.len();
                self.tri_shaded([a[i], b[i], b[j]], [*ca, *cb, *cb]);
                self.tri_shaded([a[i], b[j], a[j]], [*ca, *cb, *ca]);
            }
        }
    }

    /// A triangle with a color per corner, which the rasterizer interpolates
    /// -- clipped as [`tri`](Self::tri) clips, the colors taken where a cut
    /// falls.
    fn tri_shaded(&mut self, p: [[f32; 2]; 3], c: [Color; 3]) {
        let Some(clip) = self.clip else {
            for i in 0..3 {
                self.vertex(p[i], c[i]);
            }
            return;
        };
        let mut poly: Vec<([f32; 2], Color)> = p.iter().copied().zip(c).collect();
        for edge in 0..4 {
            let side = |q: [f32; 2]| match edge {
                0 => q[0] - clip.x,
                1 => clip.x + clip.w - q[0],
                2 => q[1] - clip.y,
                _ => clip.y + clip.h - q[1],
            };
            let mut next = Vec::with_capacity(poly.len() + 1);
            for i in 0..poly.len() {
                let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                let (sa, sb) = (side(a.0), side(b.0));
                if sa >= 0.0 {
                    next.push(a);
                }
                if (sa >= 0.0) != (sb >= 0.0) {
                    let t = sa / (sa - sb);
                    let at: [f32; 2] = std::array::from_fn(|k| a.0[k] + (b.0[k] - a.0[k]) * t);
                    let col: Color = std::array::from_fn(|k| a.1[k] + (b.1[k] - a.1[k]) * t);
                    next.push((at, col));
                }
            }
            poly = next;
            if poly.len() < 3 {
                return;
            }
        }
        for i in 1..poly.len() - 1 {
            for v in [poly[0], poly[i], poly[i + 1]] {
                self.vertex(v.0, v.1);
            }
        }
    }

    /// One corner's arc as a strip between an outer and an inner radius (a fan
    /// when `inner` is zero) -- the multitrack both the filled box and the frame are
    /// built from, so a rounded border follows exactly the edge its fill drew.
    fn corner_ring(&mut self, cx: f32, cy: f32, from: f32, outer: f32, inner: f32, color: Color) {
        // The segment count follows the radius (a corner is never more than a
        // few pixels of arc), the way `disc` fixes its own.
        let segments = ((outer * 0.75).ceil() as usize).clamp(2, 12);
        let step = std::f32::consts::FRAC_PI_2 / segments as f32;
        for i in 0..segments {
            let (a0, a1) = (from + i as f32 * step, from + (i + 1) as f32 * step);
            let at = |a: f32, rad: f32| [cx + rad * a.cos(), cy + rad * a.sin()];
            self.tri(at(a0, inner), at(a0, outer), at(a1, outer), color);
            if inner > 0.0 {
                self.tri(at(a0, inner), at(a1, outer), at(a1, inner), color);
            }
        }
    }

    /// A thick line segment from `a` to `b` of width `w`.
    pub fn line(&mut self, a: [f32; 2], b: [f32; 2], w: f32, color: Color) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt().max(f32::MIN_POSITIVE);
        let (nx, ny) = (-dy / len * w * 0.5, dx / len * w * 0.5);
        self.quad(
            [
                [a[0] + nx, a[1] + ny],
                [b[0] + nx, b[1] + ny],
                [b[0] - nx, b[1] - ny],
                [a[0] - nx, a[1] - ny],
            ],
            color,
        );
    }

    /// A `w`-pixel-thick outline of `rect` -- four edge rectangles, or a
    /// rounded frame when the active [`Ink`] carries a radius, so a widget's
    /// edge (and the focus ring the frame draws over it) follows the box its
    /// fill drew rather than cutting its corners off.
    pub fn border(&mut self, rect: Rect, w: f32, color: Color) {
        if self.ink.radius > 0.0 {
            let radius = self.ink.radius;
            return self.round_border(rect, w, radius, color);
        }
        self.square_border(rect, w, color);
    }

    /// The four edge strips of a square outline, whatever the [`Ink`] says.
    fn square_border(&mut self, rect: Rect, w: f32, color: Color) {
        self.square_rect(Rect::new(rect.x, rect.y, rect.w, w), color);
        self.square_rect(Rect::new(rect.x, rect.y + rect.h - w, rect.w, w), color);
        self.square_rect(Rect::new(rect.x, rect.y, w, rect.h), color);
        self.square_rect(Rect::new(rect.x + rect.w - w, rect.y, w, rect.h), color);
    }

    /// A `w`-thick frame around `rect` with `radius`-rounded corners: four
    /// straight edge strips between the corners, and a ring segment per corner
    /// from `radius` in to `radius - w` (a fan where the frame is thicker than
    /// the corner is round).
    pub fn round_border(&mut self, rect: Rect, w: f32, radius: f32, color: Color) {
        if rect.w <= 0.0 || rect.h <= 0.0 || w <= 0.0 {
            return;
        }
        let radius = radius.min(rect.w * 0.5).min(rect.h * 0.5);
        if radius < 1.0 {
            return self.square_border(rect, w, color);
        }
        let span_w = (rect.w - 2.0 * radius).max(0.0);
        let span_h = (rect.h - 2.0 * radius).max(0.0);
        self.square_rect(Rect::new(rect.x + radius, rect.y, span_w, w), color);
        self.square_rect(
            Rect::new(rect.x + radius, rect.y + rect.h - w, span_w, w),
            color,
        );
        self.square_rect(Rect::new(rect.x, rect.y + radius, w, span_h), color);
        self.square_rect(
            Rect::new(rect.x + rect.w - w, rect.y + radius, w, span_h),
            color,
        );
        let inner = (radius - w).max(0.0);
        for (cx, cy, from) in corners(rect, radius) {
            self.corner_ring(cx, cy, from, radius, inner, color);
        }
    }

    /// **A dashed rounded frame**: the outline of `rect` with
    /// `radius`-rounded corners, `w` thick, walked along its middle in
    /// dashes `dash` long with as much between them -- a drop zone's edge.
    pub fn dashed_round_border(
        &mut self,
        rect: Rect,
        w: f32,
        radius: f32,
        dash: f32,
        color: Color,
    ) {
        if rect.w <= w || rect.h <= w || w <= 0.0 || dash <= 0.0 {
            return;
        }
        // the path along the middle of the stroke, its corners in segments
        let half = w * 0.5;
        let r = (radius - half).clamp(0.0, (rect.w.min(rect.h) - w) * 0.5);
        let (x0, y0) = (rect.x + half, rect.y + half);
        let (x1, y1) = (rect.x + rect.w - half, rect.y + rect.h - half);
        const STEPS: usize = 6;
        let mut path: Vec<[f32; 2]> = Vec::new();
        let corner = |path: &mut Vec<[f32; 2]>, cx: f32, cy: f32, from: f32| {
            for i in 0..=STEPS {
                let a = from + std::f32::consts::FRAC_PI_2 * i as f32 / STEPS as f32;
                path.push([cx + r * a.cos(), cy + r * a.sin()]);
            }
        };
        use std::f32::consts::PI;
        corner(&mut path, x0 + r, y0 + r, PI);
        corner(&mut path, x1 - r, y0 + r, 1.5 * PI);
        corner(&mut path, x1 - r, y1 - r, 0.0);
        corner(&mut path, x0 + r, y1 - r, 0.5 * PI);
        path.push(path[0]);
        // dashes along it: on for `dash`, off for `dash`
        let mut along = 0.0f32;
        for pair in path.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
            let mut t = 0.0f32;
            while t < len {
                let phase = along % (2.0 * dash);
                let room = if phase < dash {
                    dash - phase
                } else {
                    2.0 * dash - phase
                };
                let step = room.min(len - t);
                if phase < dash {
                    let p = |u: f32| {
                        [
                            a[0] + (b[0] - a[0]) * u / len,
                            a[1] + (b[1] - a[1]) * u / len,
                        ]
                    };
                    self.line(p(t), p(t + step), w, color);
                }
                t += step;
                along += step;
            }
        }
    }

    /// A filled circle approximated by a triangle fan.
    pub fn disc(&mut self, cx: f32, cy: f32, radius: f32, color: Color) {
        const SEGMENTS: usize = 32;
        let center = [cx, cy];
        for i in 0..SEGMENTS {
            let a0 = std::f32::consts::TAU * i as f32 / SEGMENTS as f32;
            let a1 = std::f32::consts::TAU * (i + 1) as f32 / SEGMENTS as f32;
            self.tri(
                center,
                [cx + radius * a0.cos(), cy + radius * a0.sin()],
                [cx + radius * a1.cos(), cy + radius * a1.sin()],
                color,
            );
        }
    }

    /// **Where the batch stands now**: what [`move_since`](Self::move_since)
    /// moves everything drawn after.
    pub fn mark(&self) -> Mark {
        Mark {
            verts: self.verts.len(),
            images: self.images.len(),
            #[cfg(feature = "font-atlas")]
            glyphs: self.glyphs.len(),
        }
    }

    /// **Everything drawn since `mark`, moved as `motion` says**: scaled
    /// about its origin, shifted, and its opacity multiplied -- flat
    /// geometry, pictures and glyphs alike, so a thing drawn whole moves
    /// whole. What a popup coming in is drawn with: it is drawn where it
    /// stands, then moved to where it is on its way there.
    pub fn move_since(&mut self, mark: Mark, motion: Motion) {
        if motion.is_rest() {
            return;
        }
        fn moved(verts: &mut [f32], stride: usize, m: Motion) {
            let [ox, oy] = m.origin;
            let sx = if m.mirrored { -m.scale } else { m.scale };
            for v in verts.chunks_exact_mut(stride) {
                v[0] = ox + (v[0] - ox) * sx + m.shift[0];
                v[1] = oy + (v[1] - oy) * m.scale + m.shift[1];
                v[stride - 1] *= m.alpha;
            }
        }
        let from = mark.verts.min(self.verts.len());
        moved(&mut self.verts[from..], FLOATS_PER_VERTEX, motion);
        let from = mark.images.min(self.images.len());
        moved(&mut self.images[from..], FLOATS_PER_GLYPH_VERTEX, motion);
        #[cfg(feature = "font-atlas")]
        {
            let from = mark.glyphs.min(self.glyphs.len());
            moved(&mut self.glyphs[from..], FLOATS_PER_GLYPH_VERTEX, motion);
        }
    }

    /// The number of vertices accumulated (three per triangle).
    pub fn vertex_count(&self) -> u32 {
        (self.verts.len() / FLOATS_PER_VERTEX) as u32
    }

    /// The bounding box of everything accumulated, `None` for an empty mesh --
    /// how much of the area a drawing actually inked, which is the one thing a
    /// test can ask about a picture without a window.
    #[cfg(any(test, feature = "probe"))]
    pub fn extent(&self) -> Option<Rect> {
        let mut it = self.positions();
        let (fx, fy) = it.next()?;
        let (mut x0, mut x1) = (fx, fx);
        let (mut y0, mut y1) = (fy, fy);
        for (x, y) in it {
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
        Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
    }
}

/// **A place in a batch** ([`Mesh::mark`]): how much of each of its lists
/// was drawn when it was taken.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mark {
    verts: usize,
    images: usize,
    #[cfg(feature = "font-atlas")]
    glyphs: usize,
}

/// **How a run of a batch is moved** ([`Mesh::move_since`]): every point
/// taken to `origin + (point - origin) * scale + shift`, every alpha
/// multiplied by `alpha`; **mirrored** about the vertical line through
/// `origin` first, where it says so (a picture of samples read backwards,
/// drawn forwards and turned).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub origin: [f32; 2],
    pub scale: f32,
    pub shift: [f32; 2],
    pub alpha: f32,
    pub mirrored: bool,
}

impl Motion {
    /// What leaves a run where it was drawn.
    pub const REST: Self = Self {
        origin: [0.0, 0.0],
        scale: 1.0,
        shift: [0.0, 0.0],
        alpha: 1.0,
        mirrored: false,
    };

    /// **The mirror about the vertical line at `x`**, and nothing else.
    pub fn mirror(x: f32) -> Self {
        Self {
            origin: [x, 0.0],
            mirrored: true,
            ..Self::REST
        }
    }

    /// Whether it moves nothing.
    pub fn is_rest(&self) -> bool {
        self.scale == 1.0 && self.shift == [0.0, 0.0] && self.alpha == 1.0 && !self.mirrored
    }
}

/// **A picture kept in parts**: what an element draws, as meshes built once
/// and copied into the frame's while what each was drawn from stays the same.
///
/// An element that draws much from little -- a page of notation, a stack of
/// tracks -- splits its picture into parts and says, for each, the key it is
/// drawn from: where it is, its ink, the theme's colors, the text's
/// generation and the part's own state. A part whose key is the one it was
/// built under is copied; one whose key moved is drawn again, and nothing
/// else is. Copying a part is appending finished vertices, so a frame drawn
/// from kept parts is the frame drawn in one pass, part for part.
///
/// **The clip is not part of the key**: a part is kept with the clip it was
/// built under, and asked under a clip inside that one (a rect of the
/// window drawn again, a strip a scroll uncovered) it is copied cut to it
/// ([`Mesh::append_cut`]), which is what drawing it there would have drawn.
/// Only a clip that reaches past the one it was built under draws it again,
/// so a frame of rects copies the parts a whole frame kept and keeps them.
///
/// One facility for every element that keeps its picture, rather than a
/// cache written into each.
pub struct KeptParts<K> {
    parts: std::cell::RefCell<Vec<Option<Kept<K>>>>,
    /// How many parts were drawn again, for a test that counts them.
    #[cfg(any(test, feature = "probe"))]
    drawn: std::cell::Cell<usize>,
}

/// One part of a [`KeptParts`]: its key, the clip it was built under and
/// what it drew.
struct Kept<K> {
    key: K,
    clip: Option<Rect>,
    mesh: Mesh,
}

/// Whether a part built under `built` holds all of what `now` lets through.
fn holds(built: Option<Rect>, now: Option<Rect>) -> bool {
    match (built, now) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(b), Some(c)) => {
            c.w <= 0.0
                || c.h <= 0.0
                || (c.x >= b.x && c.y >= b.y && c.x + c.w <= b.x + b.w && c.y + c.h <= b.y + b.h)
        }
    }
}

impl<K> Default for KeptParts<K> {
    fn default() -> Self {
        Self {
            parts: std::cell::RefCell::new(Vec::new()),
            #[cfg(any(test, feature = "probe"))]
            drawn: std::cell::Cell::new(0),
        }
    }
}

impl<K> Clone for KeptParts<K> {
    /// A copy draws its own parts the first time.
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl<K> std::fmt::Debug for KeptParts<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "KeptParts({})", self.parts.borrow().len())
    }
}

impl<K: PartialEq> KeptParts<K> {
    /// **Part `part`, drawn into `mesh`**: copied when it was built under
    /// `key` and a clip that holds `mesh`'s, cut to `mesh`'s where that is
    /// narrower. Otherwise it is built by `draw` first, into a mesh of its
    /// own carrying `mesh`'s clip and ink, as it would have been drawn there.
    /// Answers whether it was drawn again.
    pub fn draw(&self, mesh: &mut Mesh, part: usize, key: K, draw: impl FnOnce(&mut Mesh)) -> bool {
        let mut parts = self.parts.borrow_mut();
        if parts.len() <= part {
            parts.resize_with(part + 1, || None);
        }
        let clip = mesh.clip();
        let again = parts[part]
            .as_ref()
            .is_none_or(|was| was.key != key || !holds(was.clip, clip));
        if again {
            let mut built = Mesh::new();
            built.set_ink(mesh.ink());
            built.set_clip(clip);
            draw(&mut built);
            parts[part] = Some(Kept {
                key,
                clip,
                mesh: built,
            });
            #[cfg(any(test, feature = "probe"))]
            self.drawn.set(self.drawn.get() + 1);
        }
        if let Some(kept) = &parts[part] {
            if kept.clip == clip {
                mesh.append(&kept.mesh);
            } else {
                mesh.append_cut(&kept.mesh);
            }
        }
        again
    }

    /// **What it holds is not the picture any more**: every part is drawn
    /// again the next time.
    pub fn forget(&mut self) {
        self.parts.get_mut().clear();
    }

    /// Parts from `parts` on are gone: the picture has fewer now.
    pub fn keep(&self, parts: usize) {
        self.parts.borrow_mut().truncate(parts);
    }

    /// How many parts it holds built.
    #[cfg(any(test, feature = "probe"))]
    pub fn built(&self) -> usize {
        self.parts
            .borrow()
            .iter()
            .filter(|part| part.is_some())
            .count()
    }

    /// How many parts were drawn again since it was made.
    #[cfg(any(test, feature = "probe"))]
    pub fn drawn(&self) -> usize {
        self.drawn.get()
    }

    /// Every part it holds, in order, as one mesh.
    #[cfg(any(test, feature = "probe"))]
    pub fn joined(&self) -> Mesh {
        let mut out = Mesh::new();
        for kept in self.parts.borrow().iter().flatten() {
            out.append(&kept.mesh);
        }
        out
    }
}

#[cfg(test)]
mod tests {

    /// **A dashed frame stays on its outline**, inside the rectangle, and
    /// leaves gaps: it covers well under what a whole frame does.
    #[test]
    fn a_dashed_frame_keeps_to_its_outline_with_gaps() {
        use super::{Mesh, Rect};
        let r = Rect::new(10.0, 20.0, 200.0, 100.0);
        let mut dashed = Mesh::new();
        dashed.dashed_round_border(r, 2.0, 8.0, 6.0, [1.0, 1.0, 1.0, 1.0]);
        assert!(!dashed.is_empty());
        for (x, y) in dashed.positions() {
            assert!(x >= r.x - 0.5 && x <= r.x + r.w + 0.5, "x {x}");
            assert!(y >= r.y - 0.5 && y <= r.y + r.h + 0.5, "y {y}");
            let near_edge = (x - r.x).abs() < 3.0
                || (x - r.x - r.w).abs() < 3.0
                || (y - r.y).abs() < 3.0
                || (y - r.y - r.h).abs() < 3.0;
            let in_corner =
                (x < r.x + 9.0 || x > r.x + r.w - 9.0) && (y < r.y + 9.0 || y > r.y + r.h - 9.0);
            assert!(near_edge || in_corner, "({x}, {y}) is off the outline");
        }
        let area = |m: &Mesh| {
            m.flat_vertices()
                .chunks(18)
                .map(|t| {
                    let (a, b, c) = ((t[0], t[1]), (t[6], t[7]), (t[12], t[13]));
                    ((b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)).abs() * 0.5
                })
                .sum::<f32>()
        };
        let mut whole = Mesh::new();
        whole.round_border(r, 2.0, 8.0, [1.0, 1.0, 1.0, 1.0]);
        let (d, w) = (area(&dashed), area(&whole));
        assert!(d > 0.3 * w && d < 0.7 * w, "dashed {d} against whole {w}");
    }

    /// **A shadow fades across its blur**: whole inside it, half at the
    /// edge, nothing past it, so the surface's shape with no line around
    /// it; and with no blur it is the rounded box itself.
    #[test]
    fn a_soft_rect_fades_from_inside_its_edge_to_past_it() {
        let r = Rect::new(20.0, 20.0, 60.0, 40.0);
        let mut m = Mesh::new();
        m.soft_rect(r, 8.0, 6.0, [0.0, 0.0, 0.0, 0.2]);
        let e = m.extent().unwrap();
        assert!(
            (e.x - 14.0).abs() < 0.01 && (e.w - 72.0).abs() < 0.01,
            "{e:?}"
        );
        let alphas: Vec<f32> = m.alphas().collect();
        let most = alphas.iter().copied().fold(0.0, f32::max);
        let least = alphas.iter().copied().fold(1.0, f32::min);
        assert!((most - 0.2).abs() < 1e-6 && least == 0.0, "{most} {least}");
        assert!(
            alphas.iter().any(|a| (a - 0.1).abs() < 1e-6),
            "half at the edge"
        );

        let mut sharp = Mesh::new();
        sharp.soft_rect(r, 8.0, 0.0, [0.0, 0.0, 0.0, 0.2]);
        let mut round = Mesh::new();
        round.round_rect(r, 8.0, [0.0, 0.0, 0.0, 0.2]);
        assert_eq!(sharp.flat_vertices(), round.flat_vertices());

        // clipped, the colors are taken where the cut falls
        let mut cut = Mesh::new();
        cut.set_clip(Some(Rect::new(0.0, 0.0, 50.0, 100.0)));
        cut.soft_rect(r, 8.0, 6.0, [0.0, 0.0, 0.0, 0.2]);
        let e = cut.extent().unwrap();
        assert!(e.x + e.w <= 50.0 + 1e-3, "{e:?}");
    }

    /// **A shape drawn into pixels** covers what it covers and leaves the
    /// rest clear: two triangles of one square meet with no seam, a half
    /// covered pixel at its edge is half opaque, and a color drawn after
    /// another is over it.
    #[test]
    fn a_mesh_rasterizes_into_its_pixels() {
        let mut m = Mesh::new();
        m.rect(Rect::new(1.0, 1.0, 2.5, 2.0), [1.0, 1.0, 1.0, 1.0]);
        m.rect(Rect::new(2.0, 2.0, 1.0, 1.0), [0.0, 0.0, 0.0, 1.0]);
        let px = m.rasterize(4, 4);
        let at = |x: usize, y: usize| &px[(y * 4 + x) * 4..(y * 4 + x) * 4 + 4];
        assert_eq!(at(0, 0), &[0, 0, 0, 0], "clear outside");
        assert_eq!(at(1, 1), &[255, 255, 255, 255], "covered, no seam");
        assert_eq!(at(2, 2), &[0, 0, 0, 255], "the later color over");
        assert_eq!(at(3, 1)[3], 128, "half covered at the edge");
    }

    /// A batch joined with a shift lands moved, its colors untouched.
    #[test]
    fn a_shifted_append_moves_the_geometry_only() {
        use super::*;
        let mut pane = Mesh::new();
        pane.rect(
            crate::rect::Rect::new(0.0, 0.0, 10.0, 10.0),
            [1.0, 0.0, 0.0, 1.0],
        );
        let mut dock = Mesh::new();
        dock.append_shifted(&pane, 100.0, 50.0);
        let b = dock.triangle_bounds();
        let x0 = b.iter().map(|t| t[0]).fold(f32::MAX, f32::min);
        let y1 = b.iter().map(|t| t[3]).fold(f32::MIN, f32::max);
        assert_eq!((x0, y1), (100.0, 60.0));
        assert!(dock.colors_by_y().all(|(_, c)| c == [1.0, 0.0, 0.0, 1.0]));
    }

    /// **A gradient is one quad, and a clip cuts it at its own colour.** Two
    /// triangles with the top colour above and the bottom colour below, and a
    /// clip through the middle leaves an edge the colour the gradient has
    /// there rather than either end's.
    #[test]
    fn a_vertical_gradient_is_one_quad_cut_at_its_own_colour() {
        let mut mesh = Mesh::new();
        let r = crate::rect::Rect::new(0.0, 0.0, 10.0, 100.0);
        mesh.vgradient(r, [1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(mesh.vertex_count(), 6);
        for (y, c) in mesh.colors_by_y() {
            let want = if y == 0.0 {
                [1.0, 0.0, 0.0, 1.0]
            } else {
                [0.0, 0.0, 1.0, 1.0]
            };
            assert_eq!(c, want, "at y {y}");
        }
        mesh.clear();
        mesh.set_clip(Some(crate::rect::Rect::new(0.0, 25.0, 10.0, 50.0)));
        mesh.vgradient(r, [1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]);
        for (y, c) in mesh.colors_by_y() {
            let t = y / 100.0;
            assert!(
                (c[0] - (1.0 - t)).abs() < 1e-6 && (c[2] - t).abs() < 1e-6,
                "at y {y}: {c:?}"
            );
            assert!((25.0..=75.0).contains(&y));
        }
    }

    use super::*;

    #[test]
    fn rect_emits_two_triangles() {
        let mut m = Mesh::new();
        m.rect(Rect::new(0.0, 0.0, 10.0, 10.0), [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(m.vertex_count(), 6);
    }

    #[test]
    fn zero_size_rect_emits_nothing() {
        let mut m = Mesh::new();
        m.rect(Rect::new(0.0, 0.0, 0.0, 10.0), [1.0; 4]);
        assert!(m.is_empty());
    }

    #[test]
    fn clip_keeps_every_vertex_inside_the_rect() {
        let clip = Rect::new(10.0, 10.0, 50.0, 40.0);
        let mut m = Mesh::new();
        m.set_clip(Some(clip));
        // A rect poking out on every side, a line crossing it, a disc around
        // a corner: all clipped geometrically.
        m.rect(Rect::new(0.0, 0.0, 100.0, 100.0), [1.0; 4]);
        m.line([0.0, 30.0], [100.0, 30.0], 4.0, [1.0; 4]);
        m.disc(10.0, 10.0, 20.0, [1.0; 4]);
        m.set_clip(None);
        assert!(!m.is_empty());
        for (x, y) in m.positions() {
            assert!((10.0..=60.0).contains(&x) && (10.0..=50.0).contains(&y));
        }
    }

    /// The mesh's triangles as corner triples.
    fn triangles(m: &Mesh) -> Vec<[[f32; 2]; 3]> {
        let p: Vec<(f32, f32)> = m.positions().collect();
        p.as_chunks::<3>()
            .0
            .iter()
            .map(|t| [[t[0].0, t[0].1], [t[1].0, t[1].1], [t[2].0, t[2].1]])
            .collect()
    }

    /// Whether `(x, y)` falls in a triangle (winding-agnostic, like the
    /// pipeline, which does not cull).
    fn inside(t: &[[f32; 2]; 3], x: f32, y: f32) -> bool {
        // A *degenerate* triangle covers nothing, and that has to be said
        // explicitly: the half-plane test alone reports every point as inside
        // one, since all three edge signs are zero. The general clipper does
        // emit them -- a quad flush against a clip edge collapses to a sliver of
        // three equal vertices -- and the rasterizer paints no pixel for it, so
        // neither does this.
        let (u, v) = (
            [t[1][0] - t[0][0], t[1][1] - t[0][1]],
            [t[2][0] - t[0][0], t[2][1] - t[0][1]],
        );
        if (u[0] * v[1] - u[1] * v[0]).abs() < 1e-6 {
            return false;
        }
        let side =
            |a: [f32; 2], b: [f32; 2]| (x - b[0]) * (a[1] - b[1]) - (a[0] - b[0]) * (y - b[1]);
        let (d0, d1, d2) = (side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0]));
        !((d0 < 0.0 || d1 < 0.0 || d2 < 0.0) && (d0 > 0.0 || d1 > 0.0 || d2 > 0.0))
    }

    fn covers(m: &Mesh, x: f32, y: f32) -> bool {
        triangles(m).iter().any(|t| inside(t, x, y))
    }

    /// The milestone's own check: the axis-aligned clamp must paint **exactly**
    /// what the general Sutherland-Hodgman pass paints. Vertex lists cannot be
    /// compared directly -- the general path emits a fan of up to seven vertices
    /// where the clamp emits six -- so the comparison is the only thing that
    /// actually matters, the covered area.
    ///
    /// The grid offsets are deliberately non-dyadic. The general path splits
    /// the quad into two triangles along a **diagonal**, and a sample landing
    /// exactly on it is inside both, neither or one depending on rounding -- the
    /// one place the two paths may legitimately disagree, since a boundary
    /// point has no answer. (The rasterizer never sees it: the two triangles
    /// share exact vertices and the fill rule settles the seam. The clamp has
    /// no interior diagonal at all.) A half-pixel grid lands on those diagonals
    /// constantly, because they run between integer corners.
    #[test]
    fn the_axis_aligned_clamp_paints_what_the_general_clipper_paints() {
        let clip = Rect::new(10.0, 10.0, 40.0, 30.0);
        let cases = [
            ("fully inside", Rect::new(15.0, 15.0, 10.0, 10.0)),
            ("over the left edge", Rect::new(2.0, 15.0, 20.0, 10.0)),
            ("over the right edge", Rect::new(40.0, 15.0, 30.0, 10.0)),
            ("over the top edge", Rect::new(15.0, 2.0, 10.0, 20.0)),
            ("over the bottom edge", Rect::new(15.0, 30.0, 10.0, 30.0)),
            ("over a corner", Rect::new(5.0, 5.0, 12.0, 12.0)),
            ("larger on every side", Rect::new(0.0, 0.0, 100.0, 100.0)),
            ("flush with the clip", Rect::new(10.0, 10.0, 40.0, 30.0)),
            ("fully outside", Rect::new(70.0, 70.0, 10.0, 10.0)),
            ("touching one edge only", Rect::new(50.0, 15.0, 10.0, 10.0)),
        ];
        for (name, r) in cases {
            let corners = [
                [r.x, r.y + r.h],
                [r.x + r.w, r.y + r.h],
                [r.x + r.w, r.y],
                [r.x, r.y],
            ];
            let mut fast = Mesh::new();
            fast.set_clip(Some(clip));
            fast.quad(corners, [1.0; 4]);

            // The same quad through the general clipper: `tri` never takes the
            // fast path, so this is the reference implementation.
            let mut general = Mesh::new();
            general.set_clip(Some(clip));
            general.tri(corners[0], corners[1], corners[2], [1.0; 4]);
            general.tri(corners[0], corners[2], corners[3], [1.0; 4]);

            let mut x = 0.2713;
            while x < 80.0 {
                let mut y = 0.6367;
                while y < 80.0 {
                    assert_eq!(
                        covers(&fast, x, y),
                        covers(&general, x, y),
                        "{name}: the two paths disagree at ({x}, {y})"
                    );
                    y += 1.0;
                }
                x += 1.0;
            }
        }
    }

    #[test]
    fn axis_aligned_recognizes_the_chrome_and_rejects_the_rest() {
        // What `rect` builds, whichever corner it starts from.
        let r = Rect::new(4.0, 6.0, 10.0, 20.0);
        let corners = [[4.0, 26.0], [14.0, 26.0], [14.0, 6.0], [4.0, 6.0]];
        let got = axis_aligned(&corners).expect("a rect is axis-aligned");
        assert_eq!((got.x, got.y, got.w, got.h), (r.x, r.y, r.w, r.h));
        // Rotating the starting corner and reversing the winding keep it.
        let rotated = [corners[2], corners[3], corners[0], corners[1]];
        assert!(
            axis_aligned(&rotated).is_some(),
            "start corner is irrelevant"
        );
        let reversed = [corners[3], corners[2], corners[1], corners[0]];
        assert!(axis_aligned(&reversed).is_some(), "winding is irrelevant");
        // A diagonal line's quad is not, and neither is a sheared one.
        let mut diagonal = Mesh::new();
        diagonal.line([0.0, 0.0], [10.0, 10.0], 2.0, [1.0; 4]);
        assert!(
            axis_aligned(&[[0.0, 0.0], [10.0, 10.0], [12.0, 8.0], [2.0, -2.0]]).is_none(),
            "a diagonal quad needs the general clipper"
        );
        assert!(!diagonal.is_empty());
    }

    /// A hairline is a quad too -- `line` funnels through `quad`, so a
    /// horizontal or vertical one (a divider, a tick, a playhead, a baseline:
    /// most of the chrome) takes the clamp, and only a slanted one does not.
    #[test]
    fn axis_parallel_lines_take_the_fast_path() {
        for (a, b) in [
            ([0.0f32, 30.0], [100.0f32, 30.0]),
            ([30.0, 0.0], [30.0, 100.0]),
        ] {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = (dx * dx + dy * dy).sqrt();
            let (nx, ny) = (-dy / len * 2.0, dx / len * 2.0);
            let corners = [
                [a[0] + nx, a[1] + ny],
                [b[0] + nx, b[1] + ny],
                [b[0] - nx, b[1] - ny],
                [a[0] - nx, a[1] - ny],
            ];
            assert!(axis_aligned(&corners).is_some(), "{a:?} -> {b:?}");
        }
    }

    /// The opacity reaches the batch the only way it can without a second
    /// target: every vertex the widget emits carries it, glyphs included, and
    /// nothing else in the mesh is touched.
    #[test]
    fn the_inks_opacity_multiplies_every_emitted_alpha() {
        let mut m = Mesh::new();
        m.set_ink(Ink {
            alpha: 0.5,
            ..Ink::default()
        });
        m.rect(Rect::new(0.0, 0.0, 10.0, 10.0), [1.0, 1.0, 1.0, 1.0]);
        // A color that is already translucent composes with it rather than
        // being replaced -- a selection band at 0.18 inside a widget at 0.5 is
        // fainter, not reset.
        m.rect(Rect::new(0.0, 0.0, 10.0, 10.0), [1.0, 1.0, 1.0, 0.4]);
        let alphas: Vec<f32> = m.alphas().collect();
        assert_eq!(alphas.len(), 12);
        assert!(alphas[..6].iter().all(|a| (a - 0.5).abs() < 1e-6));
        assert!(alphas[6..].iter().all(|a| (a - 0.2).abs() < 1e-6));
        // ...and the default is opaque, which is what every widget that says
        // nothing draws at.
        m.set_ink(Ink::default());
        m.rect(Rect::new(0.0, 0.0, 10.0, 10.0), [1.0; 4]);
        assert!(m.alphas().skip(12).all(|a| a == 1.0));
    }

    /// What is moved since a mark is the run after it, and all of it: what
    /// came before stays where it was drawn.
    #[test]
    fn a_run_moves_from_its_mark_and_no_further_back() {
        let mut m = Mesh::new();
        m.rect(Rect::new(0.0, 0.0, 10.0, 10.0), [1.0; 4]);
        let mark = m.mark();
        m.rect(Rect::new(10.0, 10.0, 10.0, 10.0), [1.0, 1.0, 1.0, 0.8]);
        m.move_since(
            mark,
            Motion {
                origin: [10.0, 10.0],
                scale: 0.5,
                shift: [0.0, -4.0],
                alpha: 0.5,
                mirrored: false,
            },
        );
        let points: Vec<(f32, f32)> = m.positions().collect();
        let alphas: Vec<f32> = m.alphas().collect();
        assert!(points[..6].iter().all(|&(x, y)| x <= 10.0 && y <= 10.0));
        assert!(alphas[..6].iter().all(|&a| a == 1.0));
        for &(x, y) in &points[6..] {
            assert!((10.0..=15.0).contains(&x), "{x}");
            assert!((6.0..=11.0).contains(&y), "{y}");
        }
        assert!(alphas[6..].iter().all(|a| (a - 0.4).abs() < 1e-6));
        // at rest nothing moves
        let before: Vec<(f32, f32)> = m.positions().collect();
        m.move_since(Mark::default(), Motion::REST);
        assert_eq!(before, m.positions().collect::<Vec<_>>());
        // mirrored about a line, a point stands as far on its other side
        let mut m = Mesh::new();
        m.rect(Rect::new(10.0, 0.0, 10.0, 10.0), [1.0; 4]);
        m.move_since(Mark::default(), Motion::mirror(30.0));
        let xs: Vec<f32> = m.positions().map(|(x, _)| x).collect();
        assert!(xs.iter().all(|x| (40.0..=50.0).contains(x)), "{xs:?}");
    }

    /// A rounded box is the same box with its corners cut: it never leaves its
    /// rectangle, it still fills the middle and the edges, and the corner pixel
    /// it used to cover is gone.
    #[test]
    fn a_radius_cuts_the_corners_and_keeps_the_box() {
        let r = Rect::new(10.0, 10.0, 80.0, 40.0);
        let mut m = Mesh::new();
        m.set_ink(Ink {
            radius: 8.0,
            ..Ink::default()
        });
        m.rect(r, [1.0; 4]);
        for (x, y) in m.positions() {
            assert!(
                (10.0..=90.0).contains(&x) && (10.0..=50.0).contains(&y),
                "the rounding stays inside the rect: ({x}, {y})"
            );
        }
        assert!(covers(&m, 50.0, 30.0), "the middle is filled");
        assert!(covers(&m, 11.0, 30.0), "the left edge is filled");
        assert!(covers(&m, 50.0, 11.0), "the top edge is filled");
        assert!(!covers(&m, 10.6, 10.6), "the corner is cut");
        assert!(!covers(&m, 89.4, 49.4), "every corner is cut");
    }

    /// The clamp is what lets one radius ride a whole widget: a hairline (a
    /// divider, a tick, a track edge) has no room for an arc, so it comes out
    /// exactly as it always did, while the widget's own box rounds.
    #[test]
    fn a_hairline_is_unchanged_by_a_radius_the_box_uses() {
        let hairline = Rect::new(0.0, 0.0, 100.0, 1.0);
        let mut square = Mesh::new();
        square.rect(hairline, [1.0; 4]);
        let mut rounded = Mesh::new();
        rounded.set_ink(Ink {
            radius: 6.0,
            ..Ink::default()
        });
        rounded.rect(hairline, [1.0; 4]);
        assert_eq!(rounded.vertex_count(), square.vertex_count());
        assert_eq!(
            rounded.positions().collect::<Vec<_>>(),
            square.positions().collect::<Vec<_>>()
        );
    }

    /// A frame follows the box its fill drew: the corner the fill cut is not
    /// squared off by the border (or by the focus ring, which is one).
    #[test]
    fn a_border_follows_the_rounded_box() {
        let r = Rect::new(10.0, 10.0, 80.0, 40.0);
        let mut m = Mesh::new();
        m.set_ink(Ink {
            radius: 8.0,
            ..Ink::default()
        });
        m.border(r, 2.0, [1.0; 4]);
        assert!(covers(&m, 50.0, 10.6), "the top edge is drawn");
        assert!(covers(&m, 10.6, 30.0), "the left edge is drawn");
        assert!(!covers(&m, 10.6, 10.6), "and the corner is not squared off");
        assert!(!covers(&m, 50.0, 30.0), "a frame is not a fill");
    }

    /// **A batch appended cut is the batch drawn under the clip**: flat
    /// shapes, a gradient, a line and a disc cut across the clip's edges
    /// cover the same pixels, inked once; a picture's quad is cut with its
    /// texture coordinates, mirrored or not; and what lies inside is copied
    /// as it is.
    #[test]
    fn a_batch_appended_cut_is_the_batch_drawn_under_the_clip() {
        let clip = Rect::new(12.5, 8.0, 25.0, 30.0);
        let draw = |m: &mut Mesh| {
            m.set_ink(Ink {
                alpha: 0.5,
                radius: 0.0,
            });
            m.rect(Rect::new(4.0, 4.0, 30.0, 20.0), [1.0, 0.0, 0.0, 1.0]);
            m.line([0.0, 40.0], [60.0, 2.0], 3.0, [0.0, 1.0, 0.0, 1.0]);
            m.disc(30.0, 30.0, 12.0, [0.0, 0.0, 1.0, 1.0]);
            let band = Rect::new(30.0, 0.0, 16.0, 60.0);
            m.vgradient(band, [1.0, 1.0, 0.0, 1.0], [0.0, 1.0, 1.0, 1.0]);
            m.image(Rect::new(10.0, 30.0, 40.0, 20.0), [0.0, 0.0, 80.0, 40.0]);
            m.rect(Rect::new(20.0, 12.0, 4.0, 4.0), [1.0; 4]);
        };
        let mut wide = Mesh::new();
        draw(&mut wide);
        let mut there = Mesh::new();
        there.set_clip(Some(clip));
        draw(&mut there);
        let mut cut = Mesh::new();
        cut.set_clip(Some(clip));
        cut.append_cut(&wide);
        assert_eq!(cut.rasterize(64, 64), there.rasterize(64, 64));
        assert!(cut.alphas().all(|a| a <= 0.5), "inked once");
        assert_eq!(quads(&cut), quads(&there));
        // a picture turned about a line keeps its texture turned
        let turned = |clip: Option<Rect>| {
            let mut m = Mesh::new();
            m.set_clip(clip);
            m.image(Rect::new(10.0, 30.0, 40.0, 20.0), [0.0, 0.0, 80.0, 40.0]);
            m.move_since(Mark::default(), Motion::mirror(32.0));
            m
        };
        let mirrored = Rect::new(64.0 - clip.x - clip.w, clip.y, clip.w, clip.h);
        let mut cut = Mesh::new();
        cut.set_clip(Some(clip));
        cut.append_cut(&turned(None));
        assert_eq!(quads(&cut), quads(&turned(Some(mirrored))));
        // inside the clip, the batch as it is
        let mut inside = Mesh::new();
        inside.rect(Rect::new(20.0, 12.0, 4.0, 4.0), [1.0; 4]);
        let mut cut = Mesh::new();
        cut.set_clip(Some(clip));
        cut.append_cut(&inside);
        assert_eq!(cut.flat_vertices(), inside.flat_vertices());
    }

    /// Each picture's quad as its bounds and the texture at them, whichever
    /// way its corners run, rounded to a thousandth.
    fn quads(m: &Mesh) -> Vec<[i64; 8]> {
        let round = |v: f32| (v * 1000.0).round() as i64;
        m.image_vertices()
            .as_chunks::<{ 6 * FLOATS_PER_GLYPH_VERTEX }>()
            .0
            .iter()
            .map(|q| {
                let (a, b) = (&q[..8], &q[16..24]);
                let ((x0, u0), (x1, u1)) = if a[0] <= b[0] {
                    ((a[0], a[2]), (b[0], b[2]))
                } else {
                    ((b[0], b[2]), (a[0], a[2]))
                };
                let ((y0, v0), (y1, v1)) = if a[1] <= b[1] {
                    ((a[1], a[3]), (b[1], b[3]))
                } else {
                    ((b[1], b[3]), (a[1], a[3]))
                };
                [x0, y0, x1, y1, u0, v0, u1, v1].map(round)
            })
            .collect()
    }

    /// **A part kept is copied cut into a narrower clip**, and drawn again
    /// only under a key that moved or a clip that reaches past the one it
    /// was built under; the part built wide stays kept.
    #[test]
    fn a_kept_part_is_copied_cut_into_a_narrower_clip() {
        let kept: KeptParts<u32> = KeptParts::default();
        let ask = |clip: Option<Rect>, key: u32| {
            let mut m = Mesh::new();
            m.set_clip(clip);
            let again = kept.draw(&mut m, 0, key, |m| {
                m.rect(Rect::new(0.0, 0.0, 100.0, 40.0), [1.0; 4]);
            });
            (again, m)
        };
        let narrow = Rect::new(10.0, 5.0, 20.0, 10.0);
        assert!(ask(None, 1).0, "built");
        let (again, cut) = ask(Some(narrow), 1);
        assert!(!again, "copied cut");
        assert_eq!(cut.extent(), Some(narrow));
        assert!(!ask(None, 1).0, "the wide part is still the one kept");
        assert!(ask(Some(narrow), 2).0, "a key that moved");
        let past = Rect::new(25.0, 5.0, 20.0, 10.0);
        assert!(
            ask(Some(past), 2).0,
            "a clip past the one it was built under"
        );
        assert_eq!(kept.drawn(), 3);
    }

    /// **A veil over a line greys what is above it and moves nothing**: the
    /// batch covers what it did, each part of it once, in the color the veil
    /// over it would show.
    #[test]
    fn a_veil_greys_a_batch_above_its_line() {
        let mut m = Mesh::new();
        m.rect(Rect::new(0.0, 0.0, 40.0, 10.0), [1.0, 0.0, 0.0, 1.0]);
        m.veil_above(
            &[[10.0, 10.0], [20.0, 5.0], [30.0, 0.0]],
            [0.0, 0.0, 1.0, 0.5],
        );
        let mut areas = [0.0f32; 2];
        for t in m.verts.as_chunks::<{ 3 * FLOATS_PER_VERTEX }>().0 {
            let area = (t[6] - t[0]) * (t[13] - t[1]) - (t[12] - t[0]) * (t[7] - t[1]);
            let veiled = t[2..6] == [0.5, 0.0, 0.5, 1.0];
            assert!(veiled || t[2..6] == [1.0, 0.0, 0.0, 1.0]);
            areas[usize::from(veiled)] += area.abs() * 0.5;
            let (x, y) = ((t[0] + t[6] + t[12]) / 3.0, (t[1] + t[7] + t[13]) / 3.0);
            let above = x > 10.0 && x < 30.0 && y < 10.0 - (x - 10.0) * 0.5;
            assert_eq!(veiled, above, "at {x} {y}");
        }
        assert!((areas[1] - 100.0).abs() < 1e-2, "half of the 200 it spans");
        assert!((areas[0] - 300.0).abs() < 1e-2, "{areas:?}");
    }

    #[test]
    fn clip_drops_fully_outside_geometry_and_keeps_inside_intact() {
        let mut m = Mesh::new();
        m.set_clip(Some(Rect::new(0.0, 0.0, 10.0, 10.0)));
        m.rect(Rect::new(50.0, 50.0, 10.0, 10.0), [1.0; 4]);
        assert!(m.is_empty(), "fully outside geometry is dropped");
        m.rect(Rect::new(2.0, 2.0, 4.0, 4.0), [1.0; 4]);
        assert_eq!(m.vertex_count(), 6, "fully inside geometry is unchanged");
    }
}
