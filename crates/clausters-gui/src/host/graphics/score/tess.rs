//! **The painting**: the lyon fill, the painter's strokes, and the drag's
//! ledger lines.
//!
//! Everything that puts a triangle in the mesh lives here -- the page's
//! primitives ([`ScoreData::render`]), the selection highlight, the playback
//! cursor's line, and the ledger lines a pitch drag owes the page while it is
//! in flight. Glyphs are filled through lyon in the path's **own** coordinate
//! space and the vertices mapped afterwards, which is cheaper than transforming
//! every bezier control point and correct because the page transform is affine.
//!
//! The one geometric subtlety is [`xf_shrink`]: a tolerance expressed in a
//! glyph's local font units has to be pre-divided by the local scale, or a
//! notehead flattens to a different smoothness than the staff line beside it.

use super::{Affine, Anchor, FillOf, Prim, ScoreColors, ScoreData, ScoreDrag, Staff, TextEditing};
use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Color;

/// **Where a text of the page is drawn**, in screen pixels: the left of its
/// string, the top of its capitals, how tall they are and the font scale.
/// What the drawing puts the text, its selection and its caret at, and what a
/// press on a text being typed over is read against, so the two never
/// disagree.
#[derive(Clone, Copy, Debug)]
struct TextLine {
    left: f32,
    top: f32,
    cap: f32,
    scale: f32,
}

impl TextLine {
    /// `s` laid out as the engraver placed its text at `x`, `y` (the
    /// baseline), `size` the em, against `anchor`, through `fit`.
    fn of(fit: Affine, s: &str, x: f32, y: f32, size: f32, anchor: Anchor) -> TextLine {
        // **The size is the em, and the host's line is the capitals.** A
        // font size names the em; the host's scale is set by the body box,
        // which a face's capitals fill. Taking the one for the other drew a
        // page's text at 1.4 times the size the engraver laid it out for,
        // and two lines of a head that the engraver had kept apart ran
        // together.
        let cap = (size * fit.sy).abs() * super::CAP_PER_EM;
        let scale = (cap / clausters_gui_draw::font::GLYPH_H as f32).max(0.5);
        let [sx, sy] = fit.apply(x, y);
        // The anchor is resolved here and nowhere earlier, because it takes
        // the width of the string *in the host's font*, which is the one
        // thing the engraver could not know.
        let left = anchor.left(sx, clausters_gui_draw::font::width(s, scale));
        // baseline -> the body box's top
        TextLine {
            left,
            top: sy - cap,
            cap,
            scale,
        }
    }

    /// The band a selection and a caret fill, top and height: a quarter of
    /// the capitals above them and three tenths below, for what descends.
    fn band(&self) -> (f32, f32) {
        let (above, below) = (self.cap * 0.25, self.cap * 0.3);
        (self.top - above, self.cap + above + below)
    }

    /// Where a caret at byte `at` of `s` stands.
    fn caret_x(&self, s: &str, at: usize) -> f32 {
        self.left + clausters_gui_draw::font::caret_x(s, at.min(s.len()), self.scale)
    }

    /// **What a press on `s` lands on**: its band, and its run widened by
    /// the band's margin above, so an empty or a short text is still
    /// pressed.
    fn hit_band(&self, s: &str) -> Rect {
        let (top, h) = self.band();
        let slop = self.cap * 0.25;
        let w = clausters_gui_draw::font::width(s, self.scale);
        Rect::new(self.left - slop, top, w + 2.0 * slop, h)
    }
}

/// **Where the text being typed over stands**, in screen pixels: what a
/// press lands on, where its string begins and the font's size it is drawn
/// at -- what the name typed in place reads a press against.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypedLine {
    pub band: Rect,
    pub left: f32,
    pub size: f32,
}

impl ScoreData {
    /// The text being typed over, laid out where it is drawn in `rect`.
    fn typed_line(&self, rect: Rect, edit: &TextEditing) -> Option<TextLine> {
        let fit = self.fit(rect);
        self.prims.iter().find_map(|prim| match prim {
            Prim::Text {
                x,
                y,
                size,
                anchor,
                id: Some(id),
                ..
            } if *id == edit.id => {
                let fit = self.prim_fit(fit, Some(id));
                Some(TextLine::of(fit, &edit.value, *x, *y, *size, *anchor))
            }
            _ => None,
        })
    }

    /// **Where the text being typed over stands**, the page drawn in
    /// `rect`: `None` when the page does not draw it.
    pub fn typed_place(&self, rect: Rect, edit: &TextEditing) -> Option<TypedLine> {
        let line = self.typed_line(rect, edit)?;
        Some(TypedLine {
            band: line.hit_band(&edit.value),
            left: line.left,
            size: line.scale,
        })
    }

    /// `fit`, shifted by the drag preview when `id` is the element being
    /// dragged -- the one place the displacement enters the drawing, so every
    /// primitive of a note (notehead, stem, dots) travels with it.
    pub(super) fn prim_fit(&self, fit: Affine, id: Option<&str>) -> Affine {
        match &self.drag {
            // page y grows downward, so a step up is a negative offset
            Some(d) if id == Some(d.id.as_str()) => Affine {
                ty: fit.ty - fit.sy * d.steps as f32 * self.step,
                ..fit
            },
            _ => fit,
        }
    }

    /// Tessellate the whole page into `mesh`, mapped into `rect` by [`fit`] and
    /// painted in `colors`: the engraving in the ink, the selected element
    /// highlighted under it, the text `typed` over drawn as it stands, and
    /// the playback cursor over it at musical time `head` ms (negative =
    /// none, as returned by [`head_ms`]). Geometry is
    /// clipped to `rect` intersected with the caller's `clip` (the enclosing
    /// scroll area, if any); the caller's clip is restored on return so the
    /// surrounding frame pass is unaffected.
    ///
    /// [`fit`]: ScoreData::fit
    /// [`head_ms`]: ScoreData::head_ms
    pub fn render(
        &self,
        mesh: &mut Mesh,
        rect: Rect,
        clip: Option<Rect>,
        head: f64,
        colors: ScoreColors,
        typed: Option<&TextEditing>,
    ) {
        self.render_marks(mesh, rect, clip, colors, typed);
        self.render_ink(mesh, rect, clip, colors, typed);
        mesh.set_clip(Some(intersect(rect, clip)));
        self.draw_playhead(mesh, self.fit(rect), head, colors.playhead);
        mesh.set_clip(clip);
    }

    /// **What the hand marks on the page, under the ink**: the selection and
    /// note entry's edit cursor, the first two layers of [`render`]. They are
    /// apart from the ink because they change with every press while the ink
    /// does not, so a caller that keeps the ink draws these fresh under it.
    ///
    /// [`render`]: ScoreData::render
    pub fn render_marks(
        &self,
        mesh: &mut Mesh,
        rect: Rect,
        clip: Option<Rect>,
        colors: ScoreColors,
        typed: Option<&TextEditing>,
    ) {
        let fit = self.fit(rect);
        mesh.set_clip(Some(intersect(rect, clip)));
        // under the ink, so the engraving still reads through the highlight
        self.draw_selection(mesh, fit, colors.selection, typed);
        // the edit cursor of note entry, under the ink as the selection is,
        // in the cursors' color so that it is not taken for what is selected
        if let Some(b) = self.edit_cursor_box() {
            let b = b.transformed(fit);
            mesh.rect(
                Rect::new(b.x0, b.y0, b.x1 - b.x0, b.y1 - b.y0),
                clausters_gui_draw::theme::with_alpha(colors.playhead, 0.35),
            );
        }
        mesh.set_clip(clip);
    }

    /// **What the ink depends on besides the page**: the element a drag is
    /// moving and by how far, and the text `typed` over. A caller that keeps
    /// the ink keys it on this, with the page and where it is drawn.
    pub fn ink_state(
        &self,
        typed: Option<&TextEditing>,
    ) -> (Option<ScoreDrag>, Option<TextEditing>) {
        (self.drag.clone(), typed.cloned())
    }

    /// **The engraving**: every primitive in the ink, the dragged element
    /// displaced with its ledger lines and a text being typed over drawn as
    /// it stands -- the third layer of [`render`], and what depends only on
    /// the page and [`ink_state`](Self::ink_state). It is its
    /// [`ink_parts`](Self::ink_parts) drawn in turn.
    ///
    /// [`render`]: ScoreData::render
    pub fn render_ink(
        &self,
        mesh: &mut Mesh,
        rect: Rect,
        clip: Option<Rect>,
        colors: ScoreColors,
        typed: Option<&TextEditing>,
    ) {
        for part in 0..self.ink_parts() {
            self.render_ink_part(mesh, rect, clip, colors, part, typed);
        }
    }

    /// **How many parts the ink is kept in**: one to each staff, which is
    /// what a primitive is nearest, and one for a page with none.
    pub fn ink_parts(&self) -> usize {
        self.staves.len().max(1)
    }

    /// **The part the primitive at `at` is drawn in**: the staff its height
    /// is nearest, as a note off the staff still belongs to it.
    fn part_of(&self, at: usize) -> usize {
        let parts = self.parts.get_or_init(|| {
            self.prims
                .iter()
                .map(|prim| {
                    let y = match prim {
                        Prim::Line { pts, .. } => {
                            pts.iter().map(|p| p[1]).sum::<f32>() / pts.len().max(1) as f32
                        }
                        Prim::Glyph { xf, .. } | Prim::Fill { xf, .. } => xf.ty,
                        Prim::Text { y, .. } => *y,
                    };
                    self.staff_index_at(y).unwrap_or(0)
                })
                .collect()
        });
        parts.get(at).copied().unwrap_or(0)
    }

    /// **The column a drag draws in**, in the screen's pixels with the page
    /// fitted into `rect`: a drag moves its element up or down the page and
    /// nothing across it, so what it changes of the page -- the element and
    /// its highlight, its ledger lines and the engraved ones they replace --
    /// is across the element's boxes and the ledgers', down the whole of
    /// `rect`. `None` with no drag in flight.
    pub fn drag_column(&self, rect: Rect) -> Option<Rect> {
        let drag = self.drag.as_ref()?;
        // the highlight's padding, as `draw_selection` grows a box
        let (mut x0, mut x1) = self
            .boxes_of(&drag.id)
            .map(|h| (h.bounds.x0 - 20.0, h.bounds.x1 + 20.0))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
        if let Some(l) = self.drag_ledgers() {
            x0 = x0.min(l.x0);
            x1 = x1.max(l.x1);
        }
        let fit = self.fit(rect);
        // a pixel either side for what a stroke's edge covers
        let (a, b) = (fit.apply(x0, 0.0)[0] - 1.0, fit.apply(x1, 0.0)[0] + 1.0);
        let (a, b) = (a.floor().max(rect.x), b.ceil().min(rect.x + rect.w));
        (b > a).then(|| Rect::new(a, rect.y, b - a, rect.h))
    }

    /// **The parts the ink state reaches**: those that hold a primitive of
    /// the element being dragged, or one its ledger lines replace, or the
    /// text being typed over -- and the part the drag's own ledger lines are
    /// drawn in. Every other part is the page alone.
    pub fn moved_parts(&self, typed: Option<&TextEditing>) -> Vec<usize> {
        let ledgers = self.drag_ledgers();
        let drag = self.drag.as_ref().map(|d| d.id.as_str());
        let typed = typed.map(|e| e.id.as_str());
        if drag.is_none() && typed.is_none() {
            return Vec::new();
        }
        let mut parts: Vec<usize> = self
            .prims
            .iter()
            .enumerate()
            .filter(|(_, prim)| {
                let id = prim.id();
                (id.is_some() && (id == drag || id == typed))
                    || ledgers.as_ref().is_some_and(|l| l.covers(prim, self.vb_w))
            })
            .map(|(at, _)| self.part_of(at))
            .collect();
        if let Some(l) = &ledgers {
            parts.extend(self.staff_index_at(0.5 * (l.staff.y0 + l.staff.y1)));
        }
        parts.sort_unstable();
        parts.dedup();
        parts
    }

    /// **One part of the engraving**: the primitives drawn in `part`, in the
    /// page's order, and the drag's ledger lines where they are drawn.
    pub fn render_ink_part(
        &self,
        mesh: &mut Mesh,
        rect: Rect,
        clip: Option<Rect>,
        colors: ScoreColors,
        part: usize,
        typed: Option<&TextEditing>,
    ) {
        let color = colors.ink;
        let fit = self.fit(rect);
        mesh.set_clip(Some(intersect(rect, clip)));
        // Curve-flattening tolerance in page units so it lands ~1/3 device
        // pixel after fitting -- fine enough to read smooth, coarse enough to
        // keep the triangle count bounded by the screen, not the notation.
        let tol_page = 0.33 / fit.sx.max(f32::MIN_POSITIVE);
        // A dragged notehead takes its ledger lines with it: the engraved ones
        // stay where the staff put them, so they are dropped and re-derived at
        // the displaced pitch -- which is also how they disappear when the note
        // comes back onto the staff.
        let ledgers = self.drag_ledgers();
        if let Some(l) = &ledgers
            && self
                .staff_index_at(0.5 * (l.staff.y0 + l.staff.y1))
                .unwrap_or(0)
                == part
        {
            let w = (l.width * fit.sx).max(1.0);
            for y in &l.ys {
                mesh.line(fit.apply(l.x0, *y), fit.apply(l.x1, *y), w, color);
            }
        }
        // a fill mapped to the screen: font or page units, through `xf`
        let filled = |mesh: &mut Mesh, fill: &[[f32; 2]], xf: Affine| {
            for corner in fill.as_chunks::<3>().0 {
                mesh.tri(
                    xf.apply(corner[0][0], corner[0][1]),
                    xf.apply(corner[1][0], corner[1][1]),
                    xf.apply(corner[2][0], corner[2][1]),
                    color,
                );
            }
        };
        for (at, prim) in self.prims.iter().enumerate() {
            if self.part_of(at) != part
                || ledgers.as_ref().is_some_and(|l| l.covers(prim, self.vb_w))
            {
                continue;
            }
            // the page fit, displaced while this element is being dragged
            let fit = self.prim_fit(fit, prim.id());
            match prim {
                Prim::Line { pts, width, .. } => {
                    let w = (width * fit.sx).max(1.0);
                    for seg in pts.windows(2) {
                        mesh.line(
                            fit.apply(seg[0][0], seg[0][1]),
                            fit.apply(seg[1][0], seg[1][1]),
                            w,
                            color,
                        );
                    }
                }
                Prim::Glyph { cp, xf, .. } => {
                    if let Some(d) = self.glyphs.get(cp) {
                        // font -> page (xf) -> screen (fit): still translate+scale.
                        // One fill to the glyph, however often it is placed.
                        let tol = tol_page * xf_shrink(*xf);
                        let fill = self.fills.of(FillOf::Glyph(*cp), d, tol);
                        filled(mesh, &fill, fit.then(*xf));
                    }
                }
                Prim::Fill { d, xf, .. } => {
                    let tol = tol_page * xf_shrink(*xf);
                    let fill = self.fills.of(FillOf::Prim(at), d, tol);
                    filled(mesh, &fill, fit.then(*xf));
                }
                Prim::Text {
                    s,
                    x,
                    y,
                    size,
                    anchor,
                    id,
                } => {
                    // a text being typed over is drawn as it stands
                    let editing = typed.filter(|edit| id.as_deref() == Some(edit.id.as_str()));
                    let s = editing.map_or(s.as_str(), |edit| edit.value.as_str());
                    let line = TextLine::of(fit, s, *x, *y, *size, *anchor);
                    if let Some(edit) = editing {
                        // what is selected, behind the text; the caret, over it
                        let (top, h) = line.band();
                        if let Some((from, to)) = edit.caret.selection() {
                            let (a, b) = (line.caret_x(s, from), line.caret_x(s, to));
                            mesh.rect(
                                Rect::new(a.min(b), top, (b - a).abs(), h),
                                clausters_gui_draw::theme::with_alpha(colors.selection, 0.45),
                            );
                        }
                        clausters_gui_draw::font::text(
                            mesh, s, line.left, line.top, line.scale, color,
                        );
                        let caret = line.caret_x(s, edit.caret.pos).round();
                        mesh.rect(Rect::new(caret, top, line.scale.max(1.0).round(), h), color);
                    } else {
                        clausters_gui_draw::font::text(
                            mesh, s, line.left, line.top, line.scale, color,
                        );
                    }
                }
            }
        }
        mesh.set_clip(clip);
    }

    /// Highlight every primitive of the selected element -- one MEI id can own
    /// several (a note is a notehead plus its stem), so the whole gesture of it
    /// lights up rather than one glyph of it.
    fn draw_selection(
        &self,
        mesh: &mut Mesh,
        fit: Affine,
        color: Color,
        typed: Option<&TextEditing>,
    ) {
        // a text being typed over shows what is selected *in* it instead
        let typed = typed.map(|edit| edit.id.as_str());
        for sel in self
            .selected
            .iter()
            .filter(|sel| Some(sel.as_str()) != typed)
        {
            // **a measure selected on its staff is the measure's paper**, top
            // line to bottom line across it, and not its five lines
            if let Some((_, b)) = self.staff_boxes.iter().find(|(id, _)| id == sel) {
                let b = b.grown(0.5 * self.step).transformed(fit);
                mesh.rect(
                    Rect::new(b.x0, b.y0, b.x1 - b.x0, b.y1 - b.y0),
                    clausters_gui_draw::theme::with_alpha(color, 0.30),
                );
                continue;
            }
            let fit = self.prim_fit(fit, Some(sel));
            for h in self.boxes_of(sel) {
                // a hair of page-unit padding so a hairline stem still shows a band
                let b = h.bounds.grown(20.0).transformed(fit);
                mesh.rect(
                    Rect::new(b.x0, b.y0, b.x1 - b.x0, b.y1 - b.y0),
                    clausters_gui_draw::theme::with_alpha(color, 0.30),
                );
            }
        }
    }

    /// **The playback cursor alone**, at musical time `head` ms, cut to `rect`
    /// and the caller's `clip` as [`render`](Self::render) cuts the page: what
    /// a clock moves of a page, for a caller that keeps the rest.
    pub fn render_playhead(
        &self,
        mesh: &mut Mesh,
        rect: Rect,
        clip: Option<Rect>,
        head: f64,
        color: Color,
    ) {
        mesh.set_clip(Some(intersect(rect, clip)));
        self.draw_playhead(mesh, self.fit(rect), head, color);
        mesh.set_clip(clip);
    }

    /// Draw the playback cursor at musical time `head` (ms): the vertical
    /// staff-spanning line of the latest cursor at or before it. A no-op when no
    /// playhead is set or no timemap was sent.
    fn draw_playhead(&self, mesh: &mut Mesh, fit: Affine, head: f64, color: Color) {
        if head < 0.0 || self.cursors.is_empty() {
            return;
        }
        // the cursor active at `head`: the last one whose time is <= it.
        let idx = self
            .cursors
            .partition_point(|c| c.t <= head)
            .saturating_sub(1);
        let c = self.cursors[idx.min(self.cursors.len() - 1)];
        // points are already in screen pixels after `fit`, so width is px.
        mesh.line(fit.apply(c.x, c.y0), fit.apply(c.x, c.y1), 2.0, color);
    }

    /// The ledger lines a notehead centred on page-y `y` needs on `staff`,
    /// outward from it -- empty while the note is on the staff. One line per
    /// whole line position past the staff's own, and a note in the space
    /// *beyond* the last one gains no further line: the engraving rule, and the
    /// reason this is not simply "one line per step".
    pub fn ledger_ys(&self, staff: Staff, y: f32) -> Vec<f32> {
        let space = 2.0 * self.step;
        let (mut ly, dir) = if y < staff.y0 {
            (staff.y0 - space, -1.0)
        } else {
            (staff.y1 + space, 1.0)
        };
        let mut out = Vec::new();
        // the cap keeps a degenerate page (or a drag off into nowhere) finite
        while (y - ly) * dir >= -0.01 && out.len() < 32 {
            out.push(ly);
            ly += dir * space;
        }
        out
    }

    /// The ledger lines the drag preview owes the page: where the displaced
    /// notehead needs them, how wide, and the box whose engraved ones it
    /// replaces. `None` when nothing is being dragged, the element is not on a
    /// staff, or it left no measurable mark.
    fn drag_ledgers(&self) -> Option<Ledgers> {
        let drag = self.drag.as_ref()?;
        // an element's first primitive is its notehead (verovio draws it
        // before the stem), which is what a ledger line is centred on and sized
        // from -- the stem and flag would stretch the box out of shape.
        let head_of = |id: &str| self.boxes_of(id).next().map(|b| b.bounds);
        let head = head_of(&drag.id)?;
        let y = 0.5 * (head.y0 + head.y1);
        let staff = self.staff_at(y)?;
        let mut ys = self.ledger_ys(staff, y - drag.steps as f32 * self.step);
        // **the column's ledger lines are drawn again whole**: the engraved
        // ones over the notehead's column are dropped (`covers`), and those
        // are also the ones the other noteheads of the column stand on (a
        // chord's other notes), so theirs are derived again beside the moved
        // one's, by the same rule
        let (mut x0, mut x1) = (head.x0, head.x1);
        for id in self.elements.iter().filter(|id| **id != drag.id) {
            let Some(other) = head_of(id) else { continue };
            let oy = 0.5 * (other.y0 + other.y1);
            if other.x0 < head.x1 && other.x1 > head.x0 && self.staff_at(oy) == Some(staff) {
                ys.extend(self.ledger_ys(staff, oy));
                x0 = x0.min(other.x0);
                x1 = x1.max(other.x1);
            }
        }
        ys.sort_by(f32::total_cmp);
        ys.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        let pad = LEDGER_OVERHANG * (head.x1 - head.x0);
        Some(Ledgers {
            ys,
            x0: x0 - pad,
            x1: x1 + pad,
            width: staff.width * LEDGER_WEIGHT,
            staff,
        })
    }
}

/// A ledger line reaches past the notehead by about a fifth of its width on
/// each side, and is stroked heavier than a staff line -- verovio's proportions,
/// so a previewed ledger sits among the engraved ones without looking foreign.
const LEDGER_OVERHANG: f32 = 0.22;
const LEDGER_WEIGHT: f32 = 1.7;

/// What the drag preview owes the page in ledger lines: `ys` to draw across
/// `x0..x1`, and the `staff` they belong to -- which is also what identifies the
/// engraved ledger lines the dragged notehead is leaving behind.
struct Ledgers {
    ys: Vec<f32>,
    x0: f32,
    x1: f32,
    width: f32,
    staff: Staff,
}

impl Ledgers {
    /// Whether this primitive is a ledger line of the dragged notehead -- a
    /// short horizontal stroke off the staff, over the notehead's own column.
    /// The engraver draws them per staff, not inside the note, so they carry
    /// the staff's id and cannot travel with it: they are dropped from the
    /// drawing and re-derived at the displaced position instead.
    fn covers(&self, prim: &Prim, vb_w: f32) -> bool {
        let Prim::Line { pts, .. } = prim else {
            return false;
        };
        if pts.len() != 2 || (pts[0][1] - pts[1][1]).abs() > 1.0 {
            return false;
        }
        let (x0, x1) = (pts[0][0].min(pts[1][0]), pts[0][0].max(pts[1][0]));
        let y = pts[0][1];
        (x1 - x0) < 0.15 * vb_w
            && staff_distance(&self.staff, y) > 0.0
            && x0 < self.x1
            && x1 > self.x0
    }
}

/// How far a page-y sits outside a staff (zero anywhere between its lines).
pub(super) fn staff_distance(staff: &Staff, y: f32) -> f32 {
    (staff.y0 - y).max(y - staff.y1).max(0.0)
}

/// `rect` clamped to `clip` (or `rect` itself when there is no outer clip).
fn intersect(rect: Rect, clip: Option<Rect>) -> Rect {
    let Some(c) = clip else { return rect };
    let x0 = rect.x.max(c.x);
    let y0 = rect.y.max(c.y);
    let x1 = (rect.x + rect.w).min(c.x + c.w);
    let y1 = (rect.y + rect.h).min(c.y + c.h);
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

/// How much a glyph's own transform shrinks page units, so the tolerance passed
/// to the fill (expressed in the glyph's *local* font units) still lands at
/// the same on-screen size. A fill is flattened in the path's own coordinates
/// and then mapped, so its tolerance must be pre-divided by the local scale.
pub(super) fn xf_shrink(xf: Affine) -> f32 {
    1.0 / xf.scales().0.max(f32::MIN_POSITIVE)
}
