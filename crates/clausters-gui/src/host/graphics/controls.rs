//! Drawing and pointer-math for the standard control widgets.
//!
//! Each control is built from the painter's flat primitives plus bitmap text, so
//! it needs no GPU code of its own: a `slider` is a track with a handle, a `knob`
//! a disc with a pointer, a `button`/`toggle`/`choice`/`number` a labelled box. The
//! drawing lives here; the *value* math a drag turns into (which fraction of a
//! slider's track the cursor is at, how far a vertical drag moves a knob) is
//! exposed as pure functions so it is unit-testable without a window. The
//! interaction *state* (what is pressed, drag anchors) lives in the windowed
//! front, which calls these.

use super::meters::db_of;
use super::textedit;
use crate::host::values::length::{Length, TextSize};
use crate::host::values::{Align, Range, Warp};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font::{self, Family};
use clausters_gui_draw::metrics;
use clausters_gui_draw::metrics::{Elevation, Metrics};
use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::{Color, Touch, with_alpha};

/// The label strip height when a control carries a label, else 0 -- **and 0 when
/// the cell cannot hold both**.
///
/// A squeezed control drops its label before it squeezes its body: a field box
/// shorter than the text inside it is a drawing that lies (the glyphs stand
/// clear of their own background), while a value with no caption is merely
/// terser. Every geometry here goes through this, so the strip that is not
/// reserved is also not drawn.
pub fn label_height(rect_h: f32, has_label: bool, text_size: f32, m: &Metrics) -> f32 {
    // The line, its descent and a pad: a caption clears what it sits over by
    // the same distance whether or not it happens to contain a `p`
    // ([`font::descent`]). Which side the pad is on is the drawing's
    // ([`label_strip_at`]).
    let strip = font::height(text_size) + font::descent(text_size) + m.pad;
    if has_label && rect_h - strip - 2.0 * m.pad >= font::height(text_size) {
        strip
    } else {
        0.0
    }
}

/// The control body at the host's own text scale (the views that keep the fixed
/// label scale). Shared by drawing and hit-math so they agree on the track.
pub fn body_rect(rect: Rect, has_label: bool, m: &Metrics) -> Rect {
    body_rect_at(rect, has_label, m.text_scale, m)
}

/// The control body (the rect minus its label strip -- sized by the widget's
/// `text_size` -- and a small inset).
///
/// **In a short cell the inset gives way before the body does**, for the same
/// reason the label goes first ([`label_height`]): the inset is air, and a box
/// shorter than its text is a drawing that lies. So a cell with room for the
/// text and not for the air around it gets a body as tall as the text or as
/// the cell, and the sides keep their inset.
pub fn body_rect_at(rect: Rect, has_label: bool, text_size: f32, m: &Metrics) -> Rect {
    let top = rect.y + label_height(rect.h, has_label, text_size, m);
    let room = (rect.y + rect.h - top).max(0.0);
    let inset = ((room - font::height(text_size)) * 0.5).clamp(0.0, m.pad);
    Rect::new(
        rect.x + m.pad,
        top + inset,
        (rect.w - 2.0 * m.pad).max(0.0),
        room - 2.0 * inset,
    )
}

/// The strip a control reserves at the **bottom** of its body for its value
/// read-out: one row of text and the gap above it. The number lives there and
/// nowhere else, so it never lands on the thing it is reading -- a knob's disc,
/// a slider's groove and handle.
pub fn readout_h(text_size: f32, m: &Metrics) -> f32 {
    font::height(text_size) + m.pad
}

/// A slider's **track area**: its body minus the read-out strip
/// ([`readout_h`]) when it has one, the rect the groove and the handle live in.
///
/// Drawing and hit math both go through here, so a grab lands where the groove
/// is drawn. That matters most on a *vertical* slider, whose fraction runs along
/// the very axis the strip shortens: a body-wide hit would read the bottom of
/// the number row as the minimum, below where the track visibly ends.
pub fn slider_track(
    rect: Rect,
    has_label: bool,
    readout: bool,
    text_size: f32,
    m: &Metrics,
) -> Rect {
    let body = body_rect_at(rect, has_label, text_size, m);
    let strip = if readout {
        readout_h(text_size, m)
    } else {
        0.0
    };
    Rect::new(body.x, body.y, body.w, (body.h - strip).max(0.0))
}

/// **The band a slider is actually drawn in**, inside its track area -- the
/// groove down the middle plus the handle's grip across it, which is as thick
/// as this control ever gets.
///
/// The track area is the whole cell minus the label and the read-out, and the
/// slider fills a fraction of it: a groove `track_thick` across with a grip
/// `handle_grip` long over it, centred. So the area answers for a control that
/// is drawn several times thinner than it, which is why the press reads this
/// instead -- the hit is the drawing, the same rule the dial and the notehead
/// follow (`graphics::shape`).
pub fn slider_groove(body: Rect, vertical: bool, fader: bool, m: &Metrics) -> Rect {
    if vertical {
        let grip = if fader { m.cap_w } else { m.handle_grip };
        let t = m.track_thick.max(grip.min(body.w));
        Rect::new(body.x + (body.w - t) * 0.5, body.y, t, body.h)
    } else {
        let t = m.track_thick.max(m.handle_grip.min(body.h));
        Rect::new(body.x, body.y + (body.h - t) * 0.5, body.w, t)
    }
}

/// The 0..1 fraction along a horizontal track at pixel `px` (for a slider).
pub fn slider_fraction(body: Rect, px: f64) -> f32 {
    if body.w <= 0.0 {
        return 0.0;
    }
    (((px as f32) - body.x) / body.w).clamp(0.0, 1.0)
}

/// The 0..1 fraction along a vertical track at pixel `py` -- bottom is 0, top is
/// 1, so dragging up raises the value (for a `vertical` slider).
pub fn slider_fraction_v(body: Rect, py: f64) -> f32 {
    if body.h <= 0.0 {
        return 0.0;
    }
    (1.0 - ((py as f32) - body.y) / body.h).clamp(0.0, 1.0)
}

/// **Whether a slider is a fader**: upright, and on the fader's law. It is
/// drawn with a cap, and its value is a level.
pub fn is_fader(r: &Range, vertical: bool) -> bool {
    vertical && r.law() == Warp::Fader
}

/// The levels a fader marks beside its groove, in decibels, where it has no
/// scale of its own to read them on; unity is the one written in full.
const FADER_MARKS: [f32; 6] = [6.0, 0.0, -6.0, -12.0, -24.0, -40.0];

/// How wide a fader is: its cap, and as much at each side as its marks reach
/// past it.
pub fn fader_across(m: &Metrics) -> f32 {
    m.cap_w + 2.0 * m.pad
}

/// **A fader**, in the groove's area `body`: the groove, the levels marked at
/// its right with unity the longest, and the cap with a line across it at the
/// level it says. Neither the groove's fill nor the cap carries the accent:
/// what is colored beside a fader is the signal.
pub fn fader(d: &mut Draw, r: &Range, body: Rect, marks: bool, touch: Touch) {
    let (mesh, m, theme) = d.parts();
    let cx = body.x + body.w * 0.5;
    let over = m.cap_h * 0.5;
    mesh.round_rect(
        Rect::new(
            cx - m.track_thick * 0.5,
            body.y - over,
            m.track_thick,
            body.h + 2.0 * over,
        ),
        m.track_radius,
        theme.groove,
    );
    let across = m.cap_w.min(body.w);
    if marks {
        let from = cx + across * 0.5 - m.tick_gap * 0.5;
        for db in FADER_MARKS {
            let level = clausters_core::analysis::measure::amplitude_of_db(db);
            if level > r.max.max(r.min) {
                continue;
            }
            let at = Range {
                value: level,
                ..r.clone()
            };
            let y = body.y + body.h * (1.0 - at.fraction());
            let unity = db == 0.0;
            let (long, ink) = if unity {
                (m.tick_v, theme.text)
            } else {
                (m.tick_v * 0.5, theme.ruler_text)
            };
            let y = (y - m.divider_w * 0.5).round();
            mesh.rect(Rect::new(from, y, long, m.divider_w), ink);
        }
    }
    let y = body.y + body.h * (1.0 - r.fraction());
    let cap = Rect::new(cx - across * 0.5, y - over, across, m.cap_h);
    mesh.round_rect(cap, m.handle_radius, theme.touched(theme.cap, touch));
    let line = m.knob_line;
    mesh.rect(
        Rect::new(cap.x, y - line * 0.5, cap.w, line),
        theme.cap_line,
    );
}

/// The fraction change from a vertical drag of `dy` device pixels over a body of
/// height `body_h`: dragging up (negative `dy`) increases the value. A full body
/// height is one full range; the factor keeps fine control on tall bodies.
pub fn drag_fraction_delta(dy: f64, body_h: f32) -> f32 {
    let span = body_h.max(40.0);
    (-(dy as f32)) / span
}

/// Draws the label strip above a control body, if it has a label (clipped to
/// the cell with an ellipsis).
pub(crate) fn label_strip(d: &mut Draw, label: Option<&str>, rect: Rect, size: f32) {
    let pad = d.m.pad;
    label_strip_at(d, label, rect, size, pad);
}

/// **How wide a control's caption is drawn** ([`label_strip`]): in the
/// medium weight it is drawn in, a pad in from the cell and a pad short of
/// its end. A caption measured in the regular weight is narrower than it is
/// drawn, and a control fitted to it cut its own caption.
pub(crate) fn caption_w(text: &str, size: f32, m: &Metrics) -> f32 {
    font::width_in(Family::UiMedium, text, size) + 2.0 * m.pad
}

/// **A control's label strip**, as the design system's label: the medium
/// weight, its start `inset` in from the cell's -- where the control's body
/// starts, so the caption stands flush with what it names (a field's box
/// is flush with its cell, a slider's track a pad in). The strip's own pad
/// follows the body's: above the caption where the body stands a pad in, and
/// under it where the body is flush, or the caption would touch the box.
pub(crate) fn label_strip_at(d: &mut Draw, label: Option<&str>, rect: Rect, size: f32, inset: f32) {
    let (mesh, m, theme) = d.parts();
    if label_height(rect.h, label.is_some(), size, m) <= 0.0 {
        return; // no room for both: the body keeps the cell
    }
    if let Some(text) = label {
        font::text_ellipsis_in(
            mesh,
            Family::UiMedium,
            text,
            rect.x + inset,
            rect.y + inset,
            (rect.w - inset - m.pad).max(0.0),
            size,
            theme.text,
        );
    }
}

///
/// `body` is the groove's area in the cell `rect` ([`slider_track`], less the
/// scale beside it where the slider has one). `marks` says whether a fader
/// marks its levels, having no such scale.
#[allow(clippy::too_many_arguments)] // where it goes, and three flags of how it stands
pub fn slider(
    d: &mut Draw,
    r: &Range,
    rect: Rect,
    body: Rect,
    vertical: bool,
    readout: bool,
    marks: bool,
    size: f32,
    touch: Touch,
) {
    label_strip(d, r.label.as_deref(), rect, size);
    // The groove lives in the track area, the number in the strip under it (the
    // knob's posture): the read-out is beside what it reads, never over it.
    let whole = slider_track(rect, r.label.is_some(), readout, size, d.m);
    if is_fader(r, vertical) {
        fader(d, r, body, marks, touch);
        if readout {
            let strip = Rect::new(whole.x, whole.y + whole.h, whole.w, readout_h(size, d.m));
            value_text(d, r, strip, size);
        }
        return;
    }
    let (mesh, m, theme) = d.parts();
    // The track's groove, the value riding it and the handle's grip across the
    // axis: the handle is a short grip, **not** the full body span.
    let (track_thick, handle_thick) = (m.track_thick, m.handle_thick);
    let f = r.fraction();
    let handle = theme.touched(theme.handle, touch);
    if vertical {
        // Track down the centre; min at the bottom, max at the top.
        let cx = body.x + body.w * 0.5;
        mesh.round_rect(
            Rect::new(cx - track_thick * 0.5, body.y, track_thick, body.h),
            m.track_radius,
            theme.groove,
        );
        let hy = body.y + body.h * (1.0 - f);
        mesh.round_rect(
            Rect::new(
                cx - track_thick * 0.5,
                hy,
                track_thick,
                (body.y + body.h - hy).max(0.0),
            ),
            m.track_radius,
            theme.groove_fill,
        );
        let grip = m.handle_grip.min(body.w);
        mesh.round_rect(
            Rect::new(cx - grip * 0.5, hy - handle_thick * 0.5, grip, handle_thick),
            m.handle_radius,
            handle,
        );
    } else {
        let mid = body.y + body.h * 0.5;
        mesh.round_rect(
            Rect::new(body.x, mid - track_thick * 0.5, body.w, track_thick),
            m.track_radius,
            theme.groove,
        );
        let hx = body.x + body.w * f;
        mesh.round_rect(
            Rect::new(
                body.x,
                mid - track_thick * 0.5,
                (hx - body.x).max(0.0),
                track_thick,
            ),
            m.track_radius,
            theme.groove_fill,
        );
        let grip = m.handle_grip.min(body.h);
        mesh.round_rect(
            Rect::new(
                hx - handle_thick * 0.5,
                mid - grip * 0.5,
                handle_thick,
                grip,
            ),
            m.handle_radius,
            handle,
        );
    }
    if readout {
        let strip = Rect::new(whole.x, whole.y + whole.h, whole.w, readout_h(size, m));
        value_text(d, r, strip, size);
    }
}

/// **Where a knob's dial is**, as `(cx, cy, radius)` inside its `body` -- one
/// function so the drawing and the hit-test cannot disagree about the disc.
///
/// The read-out takes a strip at the bottom of the body and the disc is sized
/// in the area above it, so the number stays inside the body: it never overlaps
/// the disc nor spills past the cell into the row below.
pub fn knob_disc(body: Rect, size: f32, m: &Metrics) -> (f32, f32, f32) {
    let disc_h = (body.h - readout_h(size, m)).max(0.0);
    (
        body.x + body.w * 0.5,
        body.y + disc_h * 0.5,
        (body.w.min(disc_h) * 0.5 - 2.0).max(2.0),
    )
}

/// **The diameter a knob's disc keeps at least**: the `knob_d` role, grown
/// with the knob's own `text_size` where that is larger than the default one
/// (both logical, so a display's scale moves neither), so a disc is never
/// small beside its own caption and read-out -- a disc a hand cannot aim at is
/// not a control. It is what the knob's floor keeps, on both axes.
pub fn knob_disc_d(r: &Range, m: &Metrics) -> f32 {
    m.knob_d * r.text_size.over_text(m).max(1.0)
}

/// **Whether a knob in a cell `rect_h` tall draws its label**: only where the
/// disc and the read-out still get their whole height under it. The label is
/// what a knob gives up first ([`label_give`]), so a knob placed at its floor
/// draws its disc at full size and no caption -- never a caption over a disc
/// shrunk to make room for it.
pub fn knob_labelled(r: &Range, rect_h: f32, size: f32, m: &Metrics) -> bool {
    r.label.is_some()
        && rect_h + 0.5
            >= metrics::label_strip(true, size, m)
                + metrics::body_inset(m)
                + knob_disc_d(r, m)
                + readout_h(size, m)
}

/// The body a knob draws its disc and read-out in: the cell under its label
/// where it draws one ([`knob_labelled`]), the cell whole where it does not.
pub fn knob_body(r: &Range, rect: Rect, size: f32, m: &Metrics) -> Rect {
    body_rect_at(rect, knob_labelled(r, rect.h, size, m), size, m)
}

pub fn knob(d: &mut Draw, r: &Range, rect: Rect, size: f32, touch: Touch) {
    let labelled = knob_labelled(r, rect.h, size, d.m);
    if labelled && let Some(text) = r.label.as_deref() {
        // over the disc, as the reading is under it
        let (mesh, m, theme) = d.parts();
        let avail = (rect.w - 2.0 * m.pad).max(0.0);
        let w = font::width_in(Family::UiMedium, text, size).min(avail);
        let x = rect.x + (rect.w - w) * 0.5;
        let ink = theme.text;
        font::text_ellipsis_in(
            mesh,
            Family::UiMedium,
            text,
            x,
            rect.y + m.pad,
            avail,
            size,
            ink,
        );
    }
    let body = body_rect_at(rect, labelled, size, d.m);
    let (cx, cy, radius) = knob_disc(body, size, d.m);
    let text_h = readout_h(size, d.m);
    knob_dial(d, cx, cy, radius, r.fraction(), false, touch);
    let (mesh, _, theme) = d.parts();
    let s = shortest_fitting(r, body.w, size);
    let x = font::centered(&s, body.x, body.w, size);
    let y = body.y + body.h - text_h + (text_h - font::height(size));
    font::text_ellipsis_in(mesh, Family::Figures, &s, x, y, body.w, size, theme.text);
}

/// **The dial itself** -- the ring, the face and the pointer at `fraction` of a
/// 270-degree sweep, min at lower-left and max at lower-right.
///
/// Apart from the widget so that a *header's* level knob is the same dial as a
/// `knob` widget's rather than a second drawing of the same idea: a control
/// that reads one way in one place and another way in another is two controls
/// to a reader. What the widget adds around it is its own -- a label strip, a
/// read-out -- and a header cell has room for neither.
///
/// `inline` is the dial of a line of control, in the neutral roles of a
/// fader's cap: beside a meter, what is colored is the signal.
pub fn knob_dial(
    d: &mut Draw,
    cx: f32,
    cy: f32,
    radius: f32,
    fraction: f32,
    inline: bool,
    touch: Touch,
) {
    let (mesh, m, theme) = d.parts();
    if inline {
        mesh.disc(cx, cy, radius, theme.touched(theme.dial, touch));
        let angle = (135.0 + 270.0 * fraction.clamp(0.0, 1.0)).to_radians();
        let tip = [cx + radius * angle.cos(), cy + radius * angle.sin()];
        mesh.line([cx, cy], tip, m.knob_line, theme.dial_mark);
        return;
    }
    mesh.disc(cx, cy, radius, theme.touched(theme.knob_edge, touch));
    mesh.disc(cx, cy, (radius - m.knob_rim).max(0.0), theme.knob);
    let angle = (135.0 + 270.0 * fraction.clamp(0.0, 1.0)).to_radians();
    let tip = [cx + radius * angle.cos(), cy + radius * angle.sin()];
    let mark = theme.touched(theme.knob_mark, touch);
    mesh.line([cx, cy], tip, m.knob_line, mark);
}

/// The two cells of a number's **stepper**: the arrow that raises it, over the
/// one that lowers it, at the right edge of its body. One function for the
/// drawing and the press.
pub fn stepper_cells(body: Rect, size: f32, m: &Metrics) -> (Rect, Rect) {
    let w = (font::height(size) + m.pad).min(body.w * 0.5);
    let x = body.x + body.w - w;
    let half = body.h * 0.5;
    (
        Rect::new(x, body.y, w, half),
        Rect::new(x, body.y + half, w, body.h - half),
    )
}

/// **What a number's field shows**: the figure, the caret in it while it is
/// typed into (after which byte), and the part of it that is in hand.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Figure<'a> {
    pub text: std::borrow::Cow<'a, str>,
    pub caret: Option<usize>,
    pub hand: Option<std::ops::Range<usize>>,
    /// How wide its widest reading is, `0` for a figure centred by itself
    /// ([`figure_x`]).
    pub room: f32,
}

/// The run of a number's field its figure is placed in: `body` without the
/// cells of its `stepper`.
pub fn figure_run(body: Rect, size: f32, stepper: bool, m: &Metrics) -> Rect {
    let cells = if stepper {
        stepper_cells(body, size, m).0.w
    } else {
        0.0
    };
    Rect::new(body.x, body.y, (body.w - cells).max(0.0), body.h)
}

/// Where byte `at` of `text` is drawn in `run`. One function for the drawing
/// and the press.
///
/// The text ends where a reading `room` wide, centred in the run, ends: its
/// last figure stands still while the reading gains or loses one at its
/// front. With no `room` it is centred by itself.
pub fn figure_x(run: Rect, text: &str, room: f32, at: usize, size: f32) -> f32 {
    let wide = font::width_in(Family::Figures, text, size);
    let end = run.x + (run.w + room.min(run.w).max(wide)) * 0.5;
    end - wide + font::width_in(Family::Figures, &text[..at], size)
}

pub fn number(
    d: &mut Draw,
    label: Option<&str>,
    rect: Rect,
    size: f32,
    stepper: bool,
    figure: &Figure,
) {
    label_strip_at(d, label, rect, size, 0.0);
    let whole = field_box(rect, label.is_some(), size, d.m);
    let typed = figure.caret.is_some() || figure.hand.is_some();
    // The figure alone in a field's own box: a number is read, so nothing
    // behind it draws a level the way a meter or a slider would.
    field_box_look(d, whole, false, typed);
    // The arrows take their cells off the field, so the value is centred in
    // what is left of it rather than under them.
    let cells = stepper.then(|| stepper_cells(whole, size, d.m));
    let body = figure_run(whole, size, stepper, d.m);
    if let Some((up, down)) = cells {
        let (mesh, _, theme) = d.parts();
        // The arrows are half a field tall each, so they draw a size down.
        let small = font::quantize_size(size * 0.5).max(1.0);
        for (cell, glyph) in [
            (up, font::symbol::POINT_UP),
            (down, font::symbol::POINT_DOWN),
        ] {
            font::text_centered(mesh, &glyph.to_string(), cell, small, theme.text_dim);
        }
    }
    let (mesh, m, theme) = d.parts();
    let Figure {
        text,
        caret,
        hand,
        room,
    } = figure;
    let x = |at: usize| figure_x(body, text, *room, at, size);
    let ty = body.y + (body.h - font::height(size)) * 0.5;
    if caret.is_none() && hand.is_none() {
        let left = x(0).max(body.x);
        let ink = theme.text;
        font::text_ellipsis_in(
            mesh,
            Family::Figures,
            text,
            left,
            ty.max(body.y),
            body.w,
            size,
            ink,
        );
        return;
    }
    let (top, tall) = band_in(body, ty, size);
    if let Some(hand) = hand {
        let (x0, x1) = (x(hand.start), x(hand.end));
        mesh.rect(
            Rect::new(x0, top, x1 - x0, tall),
            with_alpha(theme.selection, 0.6),
        );
    }
    font::text_in(mesh, Family::Figures, text, x(0), ty, size, theme.text);
    if let Some(at) = caret {
        let caret = Rect::new(x(*at), top, m.divider_w.max(1.0), tall);
        mesh.rect(caret, theme.text);
    }
}

/// Draws a `label` into its rect: the line block vertically centered, each
/// line placed by `align`. With `wrap` the text word-wraps on the font's
/// fixed advance and lines past the rect's bottom are dropped; without it the
/// single line clips with an ellipsis instead of bleeding into a neighbor.
pub fn draw_label(d: &mut Draw, text: &str, rect: Rect, size: f32, wrap: bool, align: Align) {
    draw_label_as(d, text, rect, size, wrap, align, LabelLook::default());
}

/// **How a label reads besides its text**: a dot before it in a role of the
/// theme (a state: `success`, `warning`, `destructive`), and the text
/// muted, as a status line's is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LabelLook {
    pub dot: Option<clausters_gui_draw::theme::Color>,
    pub muted: bool,
    pub variant: LabelVariant,
    /// Whether it is a number read while it changes: in the figures' face,
    /// whose digits are as wide as one another.
    pub figures: bool,
}

impl LabelLook {
    /// The face its text is drawn and measured in.
    pub fn family(&self) -> Family {
        if self.figures {
            Family::Figures
        } else {
            self.variant.family()
        }
    }
}

/// **What a label is**, the design system's: plain text, a field's caption
/// (the medium weight, set solid, flush with its field), the help under a
/// field (the small size, quiet), a badge (a pill on the `secondary`
/// fill, in the small size and the medium weight), a path (a value a
/// person reads and does not type: a field's box with the `border` edge on
/// `muted` at two fifths, the code face at the type scale's size), or code
/// (a path or a command in a line of a list: the code face, small and
/// quiet, as a help is).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LabelVariant {
    #[default]
    Text,
    Caption,
    Help,
    Badge,
    Path,
    Code,
}

impl LabelVariant {
    pub(crate) fn from_str(s: &str) -> Option<LabelVariant> {
        Some(match s {
            "text" => LabelVariant::Text,
            "caption" => LabelVariant::Caption,
            "help" => LabelVariant::Help,
            "badge" => LabelVariant::Badge,
            "path" => LabelVariant::Path,
            "code" => LabelVariant::Code,
            _ => return None,
        })
    }

    /// The face it is drawn in.
    pub fn family(self) -> Family {
        match self {
            LabelVariant::Caption | LabelVariant::Badge => Family::UiMedium,
            LabelVariant::Path | LabelVariant::Code => Family::Mono,
            _ => Family::Ui,
        }
    }

    /// The scale its text is drawn at when its `text_size` is the default:
    /// the type scale's size for it.
    pub fn size(self, m: &Metrics) -> Option<f32> {
        match self {
            LabelVariant::Text => None,
            LabelVariant::Caption => Some(font::em_scale(Family::UiMedium, m.type_sm)),
            LabelVariant::Help => Some(font::em_scale(Family::Ui, m.type_xs)),
            LabelVariant::Badge => Some(font::em_scale(Family::UiMedium, m.type_xs)),
            LabelVariant::Path => Some(font::em_scale(Family::Mono, m.type_sm)),
            LabelVariant::Code => Some(font::em_scale(Family::Mono, m.type_xs)),
        }
    }

    /// The line its text is set on, for a variant of the type scale.
    pub fn line(self, m: &Metrics) -> Option<f32> {
        match self {
            LabelVariant::Text => None,
            LabelVariant::Caption => Some(m.type_sm),
            LabelVariant::Help => Some(m.line_xs),
            LabelVariant::Badge => Some(m.badge_h),
            LabelVariant::Path => Some(m.field_h),
            LabelVariant::Code => Some(m.line_xs),
        }
    }

    /// The inset its text stands in across: a plain label's pad, nothing
    /// for a caption or a help, which line up with their field.
    pub fn inset(self, m: &Metrics) -> f32 {
        match self {
            LabelVariant::Caption | LabelVariant::Help | LabelVariant::Code => 0.0,
            LabelVariant::Badge => m.badge_x,
            LabelVariant::Path => m.field_x,
            LabelVariant::Text => m.pad,
        }
    }
}

/// [`draw_label`], with its [`LabelLook`]: the dot, the size of a lower
/// case letter, stands at the line's start and the text after it.
pub fn draw_label_as(
    d: &mut Draw,
    text: &str,
    rect: Rect,
    size: f32,
    wrap: bool,
    align: Align,
    look: LabelLook,
) {
    let (mesh, m, theme) = d.parts();
    let family = look.family();
    if look.variant == LabelVariant::Badge {
        // a pill as wide as what it says, at the start of its cell
        let h = m.badge_h.min(rect.h);
        let w = (font::width_in(family, text, size) + 2.0 * m.badge_x).min(rect.w);
        let x = align_x(align, rect.x, rect.w, w);
        let pill = Rect::new(x, rect.y + (rect.h - h) * 0.5, w, h);
        mesh.round_rect(pill, h * 0.5, theme.secondary);
        let ty = pill.y + (pill.h - font::height(size)) * 0.5;
        font::text_ellipsis_in(
            mesh,
            family,
            text,
            pill.x + m.badge_x,
            ty,
            (pill.w - 2.0 * m.badge_x).max(0.0),
            size,
            theme.secondary_text,
        );
        return;
    }
    if look.variant == LabelVariant::Path {
        // the box across its cell, one field high, in the middle of it
        let h = m.field_h.min(rect.h);
        let body = Rect::new(rect.x, rect.y + (rect.h - h) * 0.5, rect.w, h);
        mesh.round_rect(body, m.radius_md, with_alpha(theme.muted, 0.4));
        mesh.round_border(body, m.divider_w, m.radius_md, theme.separator);
    }
    let inset = look.variant.inset(m);
    let mut left = rect.x + inset;
    let mut avail = (rect.w - 2.0 * inset).max(0.0);
    if let Some(color) = look.dot {
        let r = (font::height(size) * 0.4).max(1.0);
        let cy = rect.y + rect.h * 0.5;
        mesh.disc(left + r, cy, r, color);
        let taken = 2.0 * r + m.pad;
        left += taken;
        avail = (avail - taken).max(0.0);
    }
    let ink = if look.muted || matches!(look.variant, LabelVariant::Help | LabelVariant::Code) {
        theme.text_dim
    } else {
        theme.text
    };
    if wrap {
        let lines = font::wrap_in(family, text, avail, size);
        let advance = look
            .variant
            .line(m)
            .unwrap_or_else(|| font::line_advance(size));
        let block_h = lines.len() as f32 * advance;
        let mut y = (rect.y + (rect.h - block_h) * 0.5).max(rect.y);
        for (i, line) in lines.iter().enumerate() {
            // The first line always draws; later lines drop once they overflow.
            if i > 0 && y + font::height(size) > rect.y + rect.h {
                break;
            }
            let x = align_x(align, left, avail, font::width_in(family, line, size));
            let ty = match look.variant.line(m) {
                Some(_) => y + (advance - font::height(size)).max(0.0) * 0.5,
                None => y,
            };
            font::text_in(mesh, family, line, x, ty, size, ink);
            y += advance;
        }
    } else {
        let y = (rect.y + (rect.h - font::height(size)) * 0.5).max(rect.y);
        let x = align_x(
            align,
            left,
            avail,
            font::width_in(family, text, size).min(avail),
        );
        font::text_ellipsis_in(mesh, family, text, x, y, avail, size, ink);
    }
}

/// The x a line of width `tw` starts at inside `[left, left + avail]`.
fn align_x(align: Align, left: f32, avail: f32, tw: f32) -> f32 {
    match align {
        Align::Start => left,
        Align::Center => left + (avail - tw) * 0.5,
        Align::End => left + avail - tw,
    }
    .max(left)
}

/// **A button's variant**, the design system's: what it is for, read in
/// its fill, its edge and its ink.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Variant {
    /// The button that does what a form is for: the `primary` fill.
    #[default]
    Default,
    /// An edge and the ground: a second action beside the first.
    Outline,
    /// The `secondary` fill: a quieter action.
    Secondary,
    /// No fill until the pointer is over it: a tool in a row of tools.
    Ghost,
    /// An action that destroys, in the `destructive` ink on its faint fill.
    Destructive,
    /// Words, underlined under the pointer.
    Link,
}

impl Variant {
    pub(crate) fn from_str(s: &str) -> Option<Variant> {
        Some(match s {
            "default" => Variant::Default,
            "outline" => Variant::Outline,
            "secondary" => Variant::Secondary,
            "ghost" => Variant::Ghost,
            "destructive" => Variant::Destructive,
            "link" => Variant::Link,
            _ => return None,
        })
    }
}

/// **A button's size**, the design system's: the height of its box, which
/// an icon alone fills as a square.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ButtonSize {
    #[default]
    Default,
    Sm,
    Xs,
    Lg,
}

impl ButtonSize {
    pub(crate) fn from_str(s: &str) -> Option<ButtonSize> {
        Some(match s {
            "default" => ButtonSize::Default,
            "sm" => ButtonSize::Sm,
            "xs" => ButtonSize::Xs,
            "lg" => ButtonSize::Lg,
            _ => return None,
        })
    }

    /// The height of its box.
    pub fn height(self, m: &Metrics) -> f32 {
        match self {
            ButtonSize::Default => m.button_h,
            ButtonSize::Sm => m.button_sm_h,
            ButtonSize::Xs => m.button_xs_h,
            ButtonSize::Lg => m.button_lg_h,
        }
    }
}

/// How a button stands right now, and which look it wears.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ButtonLook {
    /// On: a tool whose switch is on, a toggle drawn as a button.
    pub active: bool,
    /// The pointer is over it.
    pub hovered: bool,
    /// The `flat` look: the ghost variant, whatever `variant` says -- what a
    /// row of tools wants, where a wall of filled boxes would outweigh the
    /// work.
    pub flat: bool,
    /// Its variant.
    pub variant: Variant,
    /// Held down by the hand: on the `toggled` fill, a switch's that is on,
    /// whatever its variant.
    pub held: bool,
}

/// Whether `theme` is a dark look: its ground darker than its middle grey.
pub(crate) fn dark(theme: &clausters_gui_draw::theme::Theme) -> bool {
    let [r, g, b, _] = theme.background;
    0.2126 * r + 0.7152 * g + 0.0722 * b < 0.5
}

/// The scale a control's words are drawn at when its `text_size` is the
/// default: the interface's size of the type scale, in `family`.
pub fn ui_size(family: Family, m: &Metrics) -> f32 {
    font::em_scale(family, m.type_sm)
}

/// **The character of the icon `name`** the host carries, or `fallback`
/// where it carries none (a build that strokes no path): what a tool of the
/// host's own chrome is drawn with.
pub fn icon(name: &str, fallback: char) -> char {
    font::outline::icon(name).unwrap_or(fallback)
}

/// The text a button shows: its icon, its label, or the two with a space
/// between them. A button given neither says `BUTTON`, as it always has.
pub fn button_text(label: Option<&str>, icon: Option<char>) -> String {
    match (icon, label) {
        (Some(i), Some(l)) => format!("{i} {l}"),
        (Some(i), None) => i.to_string(),
        (None, Some(l)) => l.to_string(),
        (None, None) => "BUTTON".to_string(),
    }
}

/// **The lone symbol a caption is**, when it is one character a window
/// brought the outline of: a shape that scales to any size, unlike the
/// bitmap face's whole steps.
fn lone_symbol(caption: &str) -> Option<char> {
    let mut chars = caption.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => font::outline::advance(c, 1.0).map(|_| c),
        _ => None,
    }
}

/// **The smallest size a lone symbol is drawn at**: the host's text size, or
/// the caption's own where that is smaller -- a symbol shrunk to fit its
/// box never goes under the text beside it.
fn symbol_floor_size(size: f32, m: &Metrics) -> f32 {
    size.min(m.text_scale)
}

/// **The size a lone symbol is drawn at**: its own `size` times `fit`, the
/// factor its container found for every lone symbol it holds
/// ([`Ctx::text_fit`](crate::host::widget::element::Ctx::text_fit)), never
/// under [`symbol_floor_size`] -- and any other caption at its own size. So
/// the symbols of a palette shrink together, keeping their sizes against each
/// other, where a word is cut to an ellipsis instead.
pub fn symbol_size(caption: &str, size: f32, fit: f32, m: &Metrics) -> f32 {
    if lone_symbol(caption).is_none() || fit >= 1.0 {
        return size;
    }
    (size * fit).max(symbol_floor_size(size, m)).min(size)
}

/// **The caption an element draws, when it is a lone symbol**, and the size
/// it is drawn at: what a container shares one fit among
/// ([`crate::host::widget::Element::lone_symbol`]).
pub fn as_lone_symbol(caption: String, size: TextSize) -> Option<(String, TextSize)> {
    lone_symbol(&caption).map(|_| (caption, size))
}

/// **The narrowest a button's caption is given**: a lone symbol at its
/// smallest size ([`symbol_floor_size`]), any other caption cut to an
/// ellipsis, in the medium face a button is written in ([`cut_w`]). No
/// padding: a squeezed control gives that up first.
pub fn caption_floor(caption: &str, size: f32, m: &Metrics) -> f32 {
    match lone_symbol(caption) {
        Some(_) => font::width(caption, symbol_floor_size(size, m)),
        None => cut_w(caption, size).ceil(),
    }
}

/// **The narrowest a button's label is written in**: the label itself, or the
/// ellipsis where that is narrower.
fn cut_w(label: &str, size: f32) -> f32 {
    let w = |text: &str| font::width_in(Family::UiMedium, text, size);
    w(label).min(w("\u{2026}"))
}

/// **A button**, as the design system draws one: its box with the medium
/// corner in its variant's fill and edge, and centred in it the icon, then
/// the label in the medium weight, its variant's ink. Its states are its
/// variant's: under the pointer, a ghost or an outlined button takes the
/// `muted` fill and a filled one fades to four fifths; on, a ghost or an
/// outlined one takes the `toggled` fill, which reads on the bar it stands
/// in. **Held, any of them takes that `toggled` fill** and the text's
/// ink, a link the ink alone: a press is seen on a lone
/// icon, where a shift of a pixel or two was not, in the one grey a bar's
/// tools use for a state.
pub fn button(
    d: &mut Draw,
    label: Option<&str>,
    icon: Option<char>,
    rect: Rect,
    look: ButtonLook,
    size: f32,
) {
    let variant = if look.flat {
        Variant::Ghost
    } else {
        look.variant
    };
    let lit = look.hovered || look.active;
    let radius = d.m.radius_md;
    if variant == Variant::Outline {
        d.shadow(rect, radius, Elevation::Xs);
    }
    let (mesh, m, theme) = d.parts();
    let dark = dark(theme);
    let fade = |c: Color| if lit { with_alpha(c, 0.8) } else { c };
    let (fill, edge, ink) = match variant {
        Variant::Default => (Some(fade(theme.primary)), None, theme.primary_text),
        Variant::Secondary => (Some(fade(theme.secondary)), None, theme.secondary_text),
        Variant::Outline => {
            let ground = if look.active {
                theme.toggled
            } else if lit {
                theme.muted
            } else if dark {
                with_alpha(theme.input, 0.3)
            } else {
                theme.background
            };
            let edge = if dark { theme.input } else { theme.separator };
            (Some(ground), Some(edge), theme.text)
        }
        Variant::Ghost if look.active => (Some(theme.toggled), None, theme.text),
        Variant::Ghost => (lit.then_some(theme.muted), None, theme.text),
        Variant::Destructive => (
            Some(with_alpha(theme.destructive, if lit { 0.2 } else { 0.1 })),
            None,
            theme.destructive,
        ),
        Variant::Link => (None, None, theme.primary),
    };
    let (fill, edge, ink) = match (look.held, variant) {
        (true, Variant::Link) => (None, None, theme.text),
        (true, _) => (Some(theme.toggled), None, theme.text),
        (false, _) => (fill, edge, ink),
    };
    if let Some(fill) = fill {
        mesh.round_rect(rect, radius, fill);
    }
    if let Some(edge) = edge {
        mesh.round_border(rect, m.divider_w, radius, edge);
    }
    let (left, right) = button_face(mesh, label, icon, rect, size, m, ink);
    if variant == Variant::Link && look.hovered && right > left {
        let y = rect.y + (rect.h + font::height(size)) * 0.5 + m.divider_w;
        mesh.rect(Rect::new(left, y, right - left, m.divider_w), ink);
    }
}

/// **The mark of an icon with more to choose from**: a small triangle that
/// points down, in the lower right corner of the tool's box `rect`.
pub fn more_mark(d: &mut Draw, rect: Rect) {
    let (mesh, m, theme) = d.parts();
    let (half, tall, inset) = (m.px(2.5), m.px(3.0), m.px(2.5));
    let (x, y) = (rect.x + rect.w - inset - half, rect.y + rect.h - inset);
    let ink = with_alpha(theme.text, 0.8);
    mesh.tri([x - half, y - tall], [x + half, y - tall], [x, y], ink);
}

/// **What a button says, centred in `face`**: its icon, the button's gap,
/// its label in the medium weight -- cut short where the box is narrower.
/// The span the label took, for an underline.
fn button_face(
    mesh: &mut Mesh,
    label: Option<&str>,
    icon: Option<char>,
    face: Rect,
    size: f32,
    m: &Metrics,
    ink: Color,
) -> (f32, f32) {
    let glyph = font::height(size);
    let ty = face.y + (face.h - glyph) * 0.5;
    let icon_s = icon.map(|c| c.to_string());
    let icon_w = icon_s.as_deref().map_or(0.0, |c| font::width(c, size));
    let label = match (label, icon) {
        (Some(l), _) => Some(l),
        (None, Some(_)) => None,
        (None, None) => Some("BUTTON"),
    };
    let gap = if icon.is_some() && label.is_some() {
        m.button_gap
    } else {
        0.0
    };
    let label_w = label.map_or(0.0, |l| font::width_in(Family::UiMedium, l, size));
    // the padding is given up before what the button says is: its icon and
    // its label cut to an ellipsis are what its floor promises
    let least = icon_w + gap + label.map_or(0.0, |l| cut_w(l, size));
    let room = (face.w - 2.0 * m.pad.min(m.button_x))
        .max(least.min(face.w))
        .max(0.0);
    let full = icon_w + gap + label_w;
    // **An icon alone is centred whole**, as any lone symbol is, even where
    // it is wider than the room inside the box: cut to the room it stood
    // off centre, a few pixels from where the same icon is drawn when it
    // cannot be pressed. Words are cut to the room.
    let total = if label.is_none() {
        full
    } else {
        full.min(room)
    };
    let mut x = face.x + (face.w - total) * 0.5;
    if let Some(c) = &icon_s {
        font::text(mesh, c, x, ty, size, ink);
        x += icon_w + gap;
    }
    let start = x;
    if let Some(l) = label {
        let avail = (face.x + face.w - x)
            .max(0.0)
            .min(label_w.max(room - icon_w - gap));
        font::text_ellipsis_in(mesh, Family::UiMedium, l, x, ty, avail, size, ink);
        x += label_w.min(avail);
    }
    (start, x)
}

/// **Where a carry would be let go**, marked: a tint of the selection and a
/// line of it around `at`, at the placement's `scale`. A folder's row of a
/// file tree and a widget that declares what it takes are marked alike.
pub fn drop_place(mesh: &mut Mesh, at: Rect, scale: f32, theme: &clausters_gui_draw::theme::Theme) {
    mesh.rect(at, with_alpha(theme.selection, 0.2));
    mesh.border(at, scale, theme.selection);
}

/// **A scroll bar's thumb**, as the design system draws one: no track,
/// the thumb `thumb` (as thick as `scrollbar_w`) kept `scrollbar_inset`
/// off its edges, a pill of the quiet text at two fifths. Every scroll bar
/// the host draws is this one.
pub fn scroll_thumb(
    mesh: &mut Mesh,
    thumb: Rect,
    m: &Metrics,
    theme: &clausters_gui_draw::theme::Theme,
) {
    let r = thumb.inset(m.scrollbar_inset);
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    mesh.round_rect(r, r.w.min(r.h) * 0.5, with_alpha(theme.text_dim, 0.4));
}

/// **A scroll bar over content an element scrolls itself** (the code, the
/// documentation): where its thumb stands along its track, and the hand on
/// it. A press on the thumb holds it where it was taken; a press on the
/// track off it brings the thumb's middle to the pointer first, as a
/// plane's bar does; a drag moves the view as far as the thumb moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollBar {
    /// Whether it runs down the element's right edge (and scrolls down).
    pub vertical: bool,
    /// The groove the thumb travels in.
    pub track: Rect,
    /// The thumb: where the view stands, and how much of it is seen.
    pub thumb: Rect,
    /// The most the view's offset goes to.
    span: f32,
}

/// What a press on a [`ScrollBar`] holds: where along the track it was and
/// the offset the view had then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbGrip {
    vertical: bool,
    from: f32,
    offset: f32,
}

impl ScrollBar {
    /// The bar along `track` of a view `seen` long over content it scrolls
    /// by up to `span`, at `offset`; `None` when there is nothing to scroll.
    /// **Every bar's thumb is no shorter than a grip a hand can take**
    /// ([`Metrics::handle_grip`]), whatever it scrolls.
    pub fn new(
        vertical: bool,
        track: Rect,
        seen: f32,
        span: f32,
        offset: f32,
        m: &Metrics,
    ) -> Option<Self> {
        if span <= 0.5 {
            return None;
        }
        let least = m.handle_grip;
        let len = if vertical { track.h } else { track.w };
        let size = (len * seen / (seen + span)).max(least.min(len)).min(len);
        let at = (len - size) * (offset / span).clamp(0.0, 1.0);
        let thumb = if vertical {
            Rect::new(track.x, track.y + at, track.w, size)
        } else {
            Rect::new(track.x + at, track.y, size, track.h)
        };
        Some(Self {
            vertical,
            track,
            thumb,
            span,
        })
    }

    /// The most the view's offset goes to.
    pub fn span(&self) -> f32 {
        self.span
    }

    fn along(&self, (x, y): (f64, f64)) -> f32 {
        if self.vertical { y as f32 } else { x as f32 }
    }

    /// The view's offset per pixel of the thumb's travel.
    fn per_px(&self) -> f32 {
        let (len, size) = if self.vertical {
            (self.track.h, self.thumb.h)
        } else {
            (self.track.w, self.thumb.w)
        };
        self.span / (len - size).max(1.0)
    }

    /// **A press at `at`**, the view at `offset`: on the track, the hold and
    /// the offset the view takes now (the thumb's middle at the pointer when
    /// the press was off it); elsewhere, `None`.
    pub fn press(&self, at: (f64, f64), offset: f32) -> Option<(ThumbGrip, f32)> {
        if !self.track.contains(at.0, at.1) {
            return None;
        }
        let along = self.along(at);
        let (start, size) = if self.vertical {
            (self.thumb.y, self.thumb.h)
        } else {
            (self.thumb.x, self.thumb.w)
        };
        let offset = if along < start || along > start + size {
            (offset + (along - (start + size * 0.5)) * self.per_px()).clamp(0.0, self.span)
        } else {
            offset
        };
        let grip = ThumbGrip {
            vertical: self.vertical,
            from: along,
            offset,
        };
        Some((grip, offset))
    }

    /// The offset the view takes with the thumb held by `grip` dragged to
    /// `at`.
    pub fn drag(&self, grip: ThumbGrip, at: (f64, f64)) -> f32 {
        (grip.offset + (self.along(at) - grip.from) * self.per_px()).clamp(0.0, self.span)
    }
}

impl ThumbGrip {
    /// Whether it holds the vertical bar's thumb.
    pub fn vertical(&self) -> bool {
        self.vertical
    }
}

/// How a toggle is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ToggleView {
    /// A box that is filled or empty, with a word beside it.
    #[default]
    Check,
    /// A track with a knob that sits at one end or the other.
    Switch,
    /// A button that stays pressed.
    Button,
}

impl ToggleView {
    pub(crate) fn from_str(s: &str) -> Option<ToggleView> {
        Some(match s {
            "check" => ToggleView::Check,
            "switch" => ToggleView::Switch,
            "button" => ToggleView::Button,
            _ => return None,
        })
    }
}

/// **The box a toggle is drawn as**, inside its cell: the design system's
/// checkbox (`check_w` square) or switch (`switch_w` by `switch_h`),
/// centred vertically at the left of the rect.
pub fn toggle_box(rect: Rect, view: ToggleView, m: &Metrics) -> Rect {
    let (w, h) = match view {
        ToggleView::Switch => (m.switch_w, m.switch_h),
        _ => (m.check_w, m.check_w),
    };
    let h = h.min(rect.h);
    let w = w.min(rect.w);
    Rect::new(rect.x, rect.y + (rect.h - h) * 0.5, w, h)
}

/// **What a toggle answers the pointer on**: the box, plus the label beside it
/// when there is one -- the two things drawn, and nothing of the cell the
/// layout stretched around them.
///
/// A checkbox is a small square with a word next to it, and a cell it does not
/// fill on **either** axis: a row of controls is as tall as the tallest of
/// them, so a toggle beside a slider gets a column of air over and under its
/// box as well as the run of it after the label. Both are the layout's, not the
/// control's, so a click landing on them goes back to the chain -- the first
/// pass here bounded only the width, which is exactly half a fix and reads as
/// none at all in the panel that showed it.
///
/// The label counts because it is drawn as part of the affordance (clicking the
/// word toggles, as everywhere else), and it counts for **what fits**: a label
/// ellipsized to the cell is hit over the part that is on screen. Its line is
/// centred on the box, so the band is the taller of the two.
pub fn toggle_hit(
    rect: Rect,
    view: ToggleView,
    label: Option<&str>,
    size: f32,
    m: &Metrics,
) -> Rect {
    // Drawn as a button it *is* its cell, like a button.
    if view == ToggleView::Button {
        return rect;
    }
    let b = toggle_box(rect, view, m);
    let Some(text) = label else { return b };
    let tx = b.x + b.w + m.check_gap;
    let w = font::width(text, size).min((rect.x + rect.w - tx).max(0.0));
    let h = b.h.max(font::height(size)).min(rect.h);
    Rect::new(
        rect.x,
        rect.y + (rect.h - h) * 0.5,
        (tx + w - rect.x).max(b.w),
        h,
    )
}

/// **A toggle**, as the design system draws its three: a checkbox (a
/// rounded square on the field's edge, filled `primary` with a check in its
/// text when on), a switch (a round track, `primary` when on and the field's
/// edge when off, its thumb on the ground crossing to the far end), or a
/// toggle button (a ghost button whose on state is the `muted` fill). The
/// words stand after the box in the interface's size.
#[allow(clippy::too_many_arguments)] // one control: its state, its place, its look
pub fn toggle(
    d: &mut Draw,
    on: bool,
    label: Option<&str>,
    icon: Option<char>,
    rect: Rect,
    view: ToggleView,
    hovered: bool,
    size: f32,
) {
    if view == ToggleView::Button {
        let (mesh, m, theme) = d.parts();
        let radius = m.radius_md;
        if on {
            mesh.round_rect(rect, radius, theme.toggled);
        } else if hovered {
            mesh.round_rect(rect, radius, theme.muted);
        }
        let ink = if hovered && !on {
            theme.text_dim
        } else {
            theme.text
        };
        button_face(mesh, label, icon, rect, size, m, ink);
        return;
    }
    let b = toggle_box(rect, view, d.m);
    let (mesh, m, theme) = d.parts();
    let dark = dark(theme);
    match view {
        ToggleView::Switch => {
            let radius = b.h * 0.5;
            let track = if on {
                theme.primary
            } else if dark {
                with_alpha(theme.input, 0.8)
            } else {
                theme.input
            };
            mesh.round_rect(b, radius, track);
            let knob = (b.h - 2.0 * m.divider_w).max(1.0);
            let x = if on {
                b.x + b.w - m.divider_w - knob
            } else {
                b.x + m.divider_w
            };
            let thumb = match (dark, on) {
                (true, true) => theme.primary_text,
                (true, false) => theme.text,
                _ => theme.background,
            };
            mesh.round_rect(
                Rect::new(x, b.y + m.divider_w, knob, knob),
                knob * 0.5,
                thumb,
            );
        }
        _ => {
            let radius = m.check_radius;
            if on {
                mesh.round_rect(b, radius, theme.primary);
                let check = self::icon("check", font::symbol::CHECK);
                let scale = font::em_scale(Family::Ui, b.h * 0.875);
                font::text_centered(mesh, &check.to_string(), b, scale, theme.primary_text);
            } else {
                if dark {
                    mesh.round_rect(b, radius, with_alpha(theme.input, 0.3));
                }
                mesh.round_border(b, m.divider_w, radius, theme.input);
            }
        }
    }
    let text = match (icon, label) {
        (None, None) => return,
        (icon, label) => button_text(label.or(Some("")), icon),
    };
    let tx = b.x + b.w + m.check_gap;
    let ty = rect.y + (rect.h - font::height(size)) * 0.5;
    let avail = (rect.x + rect.w - tx).max(0.0);
    font::text_ellipsis(mesh, text.trim_end(), tx, ty, avail, size, theme.text);
}

/// **A switch that says its state in color**: a button's box with an edge,
/// its caption in the caption size, and while it is on filled with `lit`
/// (the `toggled` fill where none is given) under the ink that reads on it.
/// A mixer's mute and solo and a track header's are this one control.
#[allow(clippy::too_many_arguments)] // one control: its state, its place, its look
pub fn lit_switch(
    d: &mut Draw,
    on: bool,
    label: Option<&str>,
    icon: Option<char>,
    rect: Rect,
    lit: Option<Color>,
    hovered: bool,
    size: f32,
) {
    let (mesh, m, theme) = d.parts();
    let radius = m.radius_md;
    let ground = if hovered { theme.muted } else { theme.field };
    let (fill, edge, ink) = match (on, lit) {
        (true, Some(lit)) => (lit, theme.edge_of(lit), theme.text_on(lit)),
        (true, None) => (theme.toggled, theme.text_dim, theme.text),
        (false, _) => (ground, theme.input, theme.text),
    };
    mesh.round_rect(rect, radius, fill);
    mesh.round_border(rect, m.divider_w, radius, edge);
    button_face(mesh, label, icon, rect, size, m, ink);
}

/// **A [`lit_switch`]'s ring: a border that says something its fill does
/// not**, in the color it is lit with, wide enough to be read as one and as
/// strong as `strength`, whether the switch is on or not.
pub fn ring_switch(d: &mut Draw, rect: Rect, lit: Color, strength: f32) {
    let (mesh, m, _) = d.parts();
    let ring = with_alpha(lit, strength);
    mesh.round_border(rect, 2.0 * m.divider_w, m.radius_md, ring);
}

/// Draws a `choice` as the design system's select: the chosen option in a
/// field, and a chevron at its right pointing down, since a press opens the
/// option list over the window. The chevron's room is taken out of the
/// text's width, so a long option is cut before it reaches it.
pub fn choice(d: &mut Draw, current: &str, label: Option<&str>, rect: Rect, size: f32) {
    let m = d.m;
    let body = field_box(rect, label.is_some(), size, m);
    let chevron_w = m.icon + m.field_x;
    let look = FieldLook {
        end: chevron_w,
        ..FieldLook::default()
    };
    field_with(d, current, label, rect, size, false, None, look);
    let (mesh, m, theme) = d.parts();
    let chevron = icon("chevron-down", font::symbol::POINT_DOWN);
    let cell = Rect::new(body.x + body.w - chevron_w, body.y, m.icon, body.h);
    let scale = font::em_scale(Family::Ui, m.type_sm);
    font::text_centered(
        mesh,
        &chevron.to_string(),
        cell,
        scale,
        with_alpha(theme.text_dim, 0.5),
    );
}

/// **Where a field's caption stands** (the `label_w` prop): over the field,
/// or beside it at its left, in a column of its own -- fields one under
/// another then line up, a line each.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum CaptionPlace {
    #[default]
    Over,
    /// In a column this wide.
    Beside(Length),
    /// In one as wide as the caption: a field in a row of them.
    Fit,
}

impl CaptionPlace {
    fn read(v: &serde_json::Value) -> Option<Self> {
        match v {
            v if v.as_f64() == Some(0.0) => Some(CaptionPlace::Over),
            v if v.as_str() == Some("fit") => Some(CaptionPlace::Fit),
            v => Length::parse(v).map(CaptionPlace::Beside),
        }
    }

    pub(crate) fn of(props: &serde_json::Map<String, serde_json::Value>) -> Self {
        props
            .get("label_w")
            .and_then(Self::read)
            .unwrap_or_default()
    }

    /// A `/gui_set` of it; `0` puts the caption back over the field.
    pub(crate) fn set(&mut self, v: &serde_json::Value) -> bool {
        Self::read(v).map(|place| *self = place).is_some()
    }

    /// How wide the column of `label` beside the field is, at `size`; none
    /// for a field with no caption, or with it over it.
    pub(crate) fn column(self, label: Option<&str>, size: f32, m: &Metrics, scale: f32) -> f32 {
        match (self, label) {
            (CaptionPlace::Over, _) | (_, None) => 0.0,
            (CaptionPlace::Beside(w), _) => w.px(m, scale),
            (CaptionPlace::Fit, Some(text)) => (font::width(text, size) + m.gap).ceil(),
        }
    }

    /// Whether a caption is over the field, which then has a strip for it.
    pub(crate) fn over(self, labelled: bool) -> bool {
        labelled && self == CaptionPlace::Over
    }

    /// The field's own cell in `rect`: less the column, which takes half of a
    /// narrow one at most.
    pub(crate) fn cell(
        self,
        rect: Rect,
        label: Option<&str>,
        size: f32,
        m: &Metrics,
        scale: f32,
    ) -> Rect {
        let w = self.column(label, size, m, scale).min(rect.w * 0.5).round();
        Rect::new(rect.x + w, rect.y, rect.w - w, rect.h)
    }

    /// **Draws the caption in its column of `rect`**, level with the field, and
    /// answers the one the field still draws over itself, and the field's
    /// cell.
    pub(crate) fn draw<'a>(
        self,
        d: &mut Draw,
        label: Option<&'a str>,
        rect: Rect,
        size: f32,
        scale: f32,
    ) -> (Option<&'a str>, Rect) {
        let cell = self.cell(rect, label, size, d.m, scale);
        let Some(text) = label.filter(|_| self != CaptionPlace::Over) else {
            return (label, cell);
        };
        let (mesh, m, theme) = d.parts();
        font::text_ellipsis(
            mesh,
            text,
            rect.x,
            rect.y + (rect.h - font::height(size)) * 0.5,
            (cell.x - rect.x - m.pad).max(0.0),
            size,
            theme.text_dim,
        );
        (None, cell)
    }
}

/// **The box a field is drawn as**: its whole cell under the label strip,
/// as wide as the cell -- the design system's input, flush with the caption
/// over it.
pub fn field_box(rect: Rect, has_label: bool, size: f32, m: &Metrics) -> Rect {
    let top = rect.y + label_height(rect.h, has_label, size, m);
    Rect::new(rect.x, top, rect.w, (rect.y + rect.h - top).max(0.0))
}

/// Where a field's text starts across its box, and how wide it may run.
fn field_text(body: Rect, m: &Metrics, end: f32) -> (f32, f32) {
    let x = body.x + m.field_x;
    (x, (body.w - 2.0 * m.field_x - end).max(0.0))
}

/// The top inset of a text area's lines.
fn area_top(m: &Metrics) -> f32 {
    2.0 * m.field_y
}

/// How tall a text area of `lines` lines is.
pub(crate) fn area_h(lines: f64, size: f32, m: &Metrics) -> f32 {
    (lines as f32 * font::line_advance(size) + 2.0 * area_top(m))
        .ceil()
        .max(m.text_area_h)
}

/// The editable text field, as the design system's input: a box with the
/// medium corner on the field's edge (the ring's while it has the keys, the
/// destructive's while it is `invalid`), lifted a little, its text inset.
/// `caret` is `Some` only while the field is focused (it then draws the
/// selection and the caret). The **layout does not depend on focus**: a
/// multiline field always lays its lines top-aligned like a text editor (not a
/// centered label), and a single-line field always sits on one
/// vertically-centered row -- an unfocused field uses a caret at the start
/// (scroll offset 0), so the pre-written text reads exactly as it will once
/// clicked into. A single-line field clips overflow with an ellipsis when
/// unfocused, and scrolls to the caret when focused. (A `choice`'s read-out
/// reuses this as an unfocused single-line field.)
pub fn field(
    d: &mut Draw,
    value: &str,
    label: Option<&str>,
    rect: Rect,
    size: f32,
    multiline: bool,
    caret: Option<textedit::Caret>,
) {
    field_with(
        d,
        value,
        label,
        rect,
        size,
        multiline,
        caret,
        FieldLook::default(),
    );
}

/// **What a field's owner adds to its look**: room kept free at its right
/// (a select's chevron), its edge in the destructive role (`invalid`), and
/// the words it shows quieter while it holds none (`placeholder`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FieldLook<'a> {
    pub end: f32,
    pub invalid: bool,
    pub placeholder: Option<&'a str>,
}

/// **A field's own box**: its ground, its shadow and its edge, the edge in
/// the destructive role where what it holds is refused and in the focus's
/// while it is typed in.
fn field_box_look(d: &mut Draw, body: Rect, invalid: bool, focused: bool) {
    let radius = d.m.radius_md;
    d.shadow(body, radius, Elevation::Xs);
    let ground = if dark(d.theme) {
        with_alpha(d.theme.input, 0.3)
    } else {
        d.theme.background
    };
    d.mesh.round_rect(body, radius, ground);
    let edge = if invalid {
        d.theme.destructive
    } else if focused {
        d.theme.focus
    } else {
        d.theme.input
    };
    d.mesh.round_border(body, d.m.divider_w, radius, edge);
}

/// [`field`], with what its owner adds to it ([`FieldLook`]).
#[allow(clippy::too_many_arguments)] // the field, and what its owner adds to it
pub fn field_with(
    d: &mut Draw,
    value: &str,
    label: Option<&str>,
    rect: Rect,
    size: f32,
    multiline: bool,
    caret: Option<textedit::Caret>,
    look: FieldLook,
) {
    let (end, invalid) = (look.end, look.invalid);
    label_strip_at(d, label, rect, size, 0.0);
    let m = d.m;
    let body = field_box(rect, label.is_some(), size, m);
    field_box_look(d, body, invalid, caret.is_some());
    let (text_x, text_w) = field_text(body, m, end);
    // Unfocused: lay out around a caret at the start (no scroll, no caret drawn).
    let lay = caret.unwrap_or_default();

    if !multiline {
        // One row, vertically centered. Unfocused text that overflows clips with
        // an ellipsis (the label/choice look); focused, it scrolls to the caret.
        let ty = (body.y + (body.h - font::height(size)) * 0.5).max(body.y);
        let first = value.split('\n').next().unwrap_or("");
        if let (true, Some(words)) = (value.is_empty(), look.placeholder) {
            font::text_ellipsis(d.mesh, words, text_x, ty, text_w, size, d.theme.text_dim);
        }
        if caret.is_none() {
            font::text_ellipsis(d.mesh, first, text_x, ty, text_w, size, d.theme.text);
            return;
        }
        let shown = visible_line(first, lay.pos, text_w, size);
        let here = shown.start <= lay.pos && lay.pos <= shown.end;
        draw_line(d, value, shown, (text_x, ty), body, size, caret, here);
        return;
    }

    // Several lines: a top-aligned block of rows, each line broken where the
    // field's width ends, scrolled (when focused) to the caret's row.
    let rows = field_rows(value, text_w, size);
    let (first, seen) = rows_seen(&rows, lay.pos, body, size, m);
    if let (true, Some(words)) = (value.is_empty(), look.placeholder) {
        let y = body.y + area_top(m);
        font::text_ellipsis(d.mesh, words, text_x, y, text_w, size, d.theme.text_dim);
    }
    let at = row_of(&rows, lay.pos);
    for (i, row) in rows.iter().enumerate().skip(first).take(seen) {
        let y = body.y + area_top(m) + (i - first) as f32 * font::line_advance(size);
        draw_line(
            d,
            value,
            row.clone(),
            (text_x, y),
            body,
            size,
            caret,
            i == at,
        );
    }
}

/// **The rows a field of several lines shows `value` in**, as the bytes of it
/// each holds: a line broken after the last space that fits `text_w`, by the
/// rule the post window breaks its own ([`rows`](super::post::rows)), its
/// break in none.
pub fn field_rows(value: &str, text_w: f32, size: f32) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    for line in value.split('\n') {
        let starts = super::post::rows(line, text_w, |g| font::width(g, size));
        let ends = starts.iter().skip(1).copied().chain([line.len()]);
        out.extend(starts.iter().zip(ends).map(|(a, b)| from + a..from + b));
        from += line.len() + 1;
    }
    out
}

/// The row of `rows` byte `pos` is on: where one row ends and the next begins
/// is the next one's.
pub fn row_of(rows: &[std::ops::Range<usize>], pos: usize) -> usize {
    rows.iter().rposition(|r| r.start <= pos).unwrap_or(0)
}

/// The first of `rows` a field shows with its caret at `pos`, and how many.
fn rows_seen(
    rows: &[std::ops::Range<usize>],
    pos: usize,
    body: Rect,
    size: f32,
    m: &Metrics,
) -> (usize, usize) {
    let seen = ((body.h - 2.0 * area_top(m)) / font::line_advance(size)) as usize;
    let seen = seen.max(1);
    (textedit::h_scroll(row_of(rows, pos), seen), seen)
}

/// The width the text of a field in `rect` breaks at.
pub fn field_text_w(rect: Rect, has_label: bool, size: f32, m: &Metrics) -> f32 {
    field_text(field_box(rect, has_label, size, m), m, 0.0).1
}

/// **The part of `line` a field shows with its caret at byte `pos`**, as the
/// byte range of `line` it holds: the line whole where it fits `text_w`
/// pixels as drawn, else from its start until the caret would leave the
/// field, and from there on what leaves the caret at the field's end.
///
/// It is measured and never counted, since a proportional face draws as many
/// letters in half the width or in twice it; and never wider than the field,
/// whose text no scissor clips. A cluster -- a letter with its marks, a
/// syllable -- is shown whole or not at all.
fn visible_line(line: &str, pos: usize, text_w: f32, size: f32) -> std::ops::Range<usize> {
    use unicode_segmentation::UnicodeSegmentation;
    let fits = |from: usize, to: usize| font::width(&line[from..to], size) <= text_w;
    if fits(0, line.len()) {
        return 0..line.len();
    }
    let bounds: Vec<usize> = (line.grapheme_indices(true).map(|(at, _)| at))
        .chain([line.len()])
        .collect();
    // the end of the cluster the caret is at, or in
    let caret = bounds.partition_point(|b| *b < pos).min(bounds.len() - 1);
    let first = bounds[..caret].partition_point(|b| !fits(*b, bounds[caret]));
    let seen = bounds[first + 1..].partition_point(|b| fits(bounds[first], *b));
    // a field narrower than one cluster still shows it
    let last = (first + seen.max(1)).min(bounds.len() - 1);
    bounds[first]..bounds[last]
}

/// Draws one line of a field: the glyphs of `shown`, its part of `value`, and
/// -- only when `caret` is `Some` (focused) -- the selection highlight over
/// the spans its selected part covers on the line, and the caret, drawn where
/// its logical position stands when it is on this line (`here`), neither past
/// the field's box, `body`.
#[allow(clippy::too_many_arguments)] // the line and its place, past the context
fn draw_line(
    d: &mut Draw,
    value: &str,
    shown: std::ops::Range<usize>,
    (x, y): (f32, f32),
    body: Rect,
    size: f32,
    caret: Option<textedit::Caret>,
    here: bool,
) {
    let (mesh, _m, theme) = d.parts();
    let (from, to) = (shown.start, shown.end);
    let visible = &value[from..to];

    let (top, tall) = band_in(body, y, size);

    // Selection highlight (drawn under the text): the part of the selection
    // this line shows, painted over every span it covers as drawn -- one, or
    // several where it crosses a change of direction.
    if let Some((s, e)) = caret.and_then(|c| c.selection()) {
        let (a, b) = (s.clamp(from, to), e.clamp(from, to));
        if b > a {
            for (x0, x1) in font::spans(visible, a - from, b - from, size) {
                mesh.rect(Rect::new(x + x0, top, x1 - x0, tall), theme.selection);
            }
        }
    }

    // The visible glyphs.
    font::text(mesh, visible, x, y, size, theme.text);

    // The caret, when focused and sitting on this line within the visible
    // window, at the visual place of its logical position.
    if let Some(caret) = caret
        && crate::host::blink::shown()
        && here
    {
        let cx = x + font::caret_x(visible, caret.pos - from, size);
        mesh.rect(Rect::new(cx, top, size.max(1.0), tall), theme.text);
    }
}

/// **The band a selection and the caret cover** on a line of `body` whose
/// text stands at `y`: the line's ([`font::line_band`]), cut to a box shorter
/// than it. Its top and its height.
fn band_in(body: Rect, y: f32, size: f32) -> (f32, f32) {
    let (top, tall) = font::line_band(y, size);
    let end = (top + tall).min(body.y + body.h);
    let top = top.max(body.y);
    (top, (end - top).max(0.0))
}

/// The caret byte offset a click at `(x, y)` lands on in a text `field`,
/// reconstructing the same layout [`field`] draws (label strip, body inset,
/// horizontal/vertical scroll from `current`) so a click lands on the glyph it
/// points at. `has_label` and `size` are the widget's; `current` is the caret
/// before the click (its scroll offset is what the field is showing).
#[allow(clippy::too_many_arguments)] // a hit-test needs the field's full layout
pub fn caret_at(
    rect: Rect,
    value: &str,
    has_label: bool,
    size: f32,
    multiline: bool,
    current: textedit::Caret,
    x: f64,
    y: f64,
    m: &Metrics,
) -> usize {
    let body = field_box(rect, has_label, size, m);
    let (text_x, text_w) = field_text(body, m, 0.0);
    // The position a click lands on is **measured against the glyphs actually
    // shown**, the same part of the value that was drawn, as drawn -- so a
    // click lands on the letter it points at, in a right-to-left run too.
    let at_in = |shown: std::ops::Range<usize>| {
        let visible = &value[shown.clone()];
        shown.start + font::byte_at(visible, x as f32 - text_x, size)
    };

    if !multiline {
        let line = value.split('\n').next().unwrap_or("");
        return at_in(visible_line(line, current.pos, text_w, size));
    }

    let rows = field_rows(value, text_w, size);
    let (first, _) = rows_seen(&rows, current.pos, body, size, m);
    let rel = ((y as f32 - (body.y + area_top(m))) / font::line_advance(size)).max(0.0);
    let row = (first + rel as usize).min(rows.len().saturating_sub(1));
    let at = at_in(rows[row].clone());
    // past the end of a row broken in the middle of a line is still that row
    if row_of(&rows, at) == row {
        at
    } else {
        textedit::before(value, at)
    }
}

/// A value read-out at the bottom-right of a body. **A body narrower than
/// the number draws it shorter, never cut**: with fewer decimals, down to
/// none, and only a whole number that still does not fit ends in an
/// ellipsis.
fn value_text(d: &mut Draw, r: &Range, body: Rect, size: f32) {
    let (mesh, m, theme) = d.parts();
    let avail = (body.w - m.pad).max(0.0);
    let s = shortest_fitting(r, avail, size);
    let s = s.as_str();
    let w = font::width_in(Family::Figures, s, size).min(avail);
    let x = (body.x + body.w - w - m.pad).max(body.x);
    let y = (body.y + body.h - font::height(size)).max(body.y);
    font::text_ellipsis_in(mesh, Family::Figures, s, x, y, avail, size, theme.text);
}

/// **A dial's value beside it**, at the left of `cell` and level with it, in
/// a column as wide as the widest reading of its range.
pub(crate) fn value_beside(d: &mut Draw, r: &Range, cell: Rect, size: f32) {
    let (mesh, _, theme) = d.parts();
    let s = shortest_fitting(r, cell.w, size);
    let y = cell.y + (cell.h - font::height(size)) * 0.5;
    let wide = font::width_in(Family::Figures, &s, size);
    // a column as wide as its widest reading, the number at its right
    let x = cell.x + (widest_reading(r, size).min(cell.w) - wide).max(0.0);
    font::text_ellipsis_in(mesh, Family::Figures, &s, x, y, cell.w, size, theme.text);
}

/// The cell width a control's value **read-out** needs: the widest number this
/// range can ever show, plus the insets [`value_text`] draws it inside (the
/// body's on both sides and its own on the right).
///
/// It measures the **bounds**, never the current value -- `min` and `max` are
/// props and the value is not, so a control fitted to its content keeps one
/// width while it is turned instead of resizing under the hand turning it.
pub(crate) fn readout_w(r: &Range, size: f32, m: &Metrics) -> f32 {
    widest_reading(r, size) + 3.0 * m.pad
}

/// [`readout_w`] of a value written as `ends` at the ends of its range: the
/// wider of them.
pub(crate) fn figures_w(ends: &[String], size: f32, m: &Metrics) -> f32 {
    widest_of(ends, size) + 3.0 * m.pad
}

/// How wide the widest of `ends` is written.
pub(crate) fn widest_of(ends: &[String], size: f32) -> f32 {
    ends.iter()
        .map(|text| font::width_in(Family::Figures, text, size))
        .fold(0.0, f32::max)
}

/// **How wide the widest reading of `r` is**: its ends as [`fmt`] writes
/// them, and, where a value between them can be fractional, a reading with
/// [`DECIMALS`] decimals and as many whole digits as the wider end has.
/// Measured from the props alone, never from the value, as [`readout_w`] says.
pub(crate) fn widest_reading(r: &Range, size: f32) -> f32 {
    let wide = |text: &str| {
        let text = format!("{text}{}", r.suffix);
        font::width_in(Family::Figures, &text, size)
    };
    if r.law() == Warp::Fader {
        // two figures and a tenth, and the silence under them
        return wide("-00.0").max(wide(SILENCE));
    }
    let ends = wide(&fmt(r.min)).max(wide(&fmt(r.max)));
    // every value a whole number: what a whole step from a whole end reaches
    let whole = r.step >= 1.0 && r.step.fract() == 0.0 && r.min.fract() == 0.0;
    if whole {
        return ends;
    }
    let places = |v: f32| format!("{:.0}", v.abs().trunc()).len();
    let sign = if r.min < 0.0 || r.max < 0.0 { "-" } else { "" };
    let whole_part = "0".repeat(places(r.min).max(places(r.max)));
    let fraction = "0".repeat(DECIMALS);
    ends.max(wide(&format!("{sign}{whole_part}.{fraction}")))
}

/// How many decimals a fractional control value is written with ([`fmt`]).
const DECIMALS: usize = 2;

/// How silence is written in decibels.
pub(crate) const SILENCE: &str = "-INF";

/// **A gain read as a level in decibels**, to a tenth, and silence as
/// [`SILENCE`].
pub(crate) fn decibels(gain: f32) -> String {
    if gain <= 0.0 {
        return SILENCE.to_string();
    }
    // `+ 0.0` so that unity is never a negative zero
    let tenths = (db_of(gain) * 10.0).round() + 0.0;
    format!("{:.1}", tenths / 10.0)
}

/// **A control's value as it is read**: a level in decibels on a fader, else
/// the value itself ([`fmt`]), its suffix after it. One with a suffix is a
/// measure said in words (`1.3x`), so it drops the zeros that end its decimals.
pub(crate) fn reading(r: &Range) -> String {
    let figure = match r.law() {
        Warp::Fader => decibels(r.value),
        _ => fmt(r.value),
    };
    suffixed(figure, r)
}

/// `figure` with the suffix of `r` after it, if it has one.
fn suffixed(figure: String, r: &Range) -> String {
    if r.suffix.is_empty() {
        return figure;
    }
    let short = match figure.contains('.') && r.law() != Warp::Fader {
        true => figure.trim_end_matches('0').trim_end_matches('.'),
        false => figure.as_str(),
    };
    format!("{short}{}", r.suffix)
}

/// Formats a control value compactly: a whole number with no decimals, any
/// other with [`DECIMALS`].
pub(crate) fn fmt(v: f32) -> String {
    if v.fract() == 0.0 && v.abs() < 1e6 {
        format!("{v:.0}")
    } else {
        format!("{v:.DECIMALS$}")
    }
}

/// **The widest reading of `r` that fits in `avail`**: [`reading`]'s, else with
/// one decimal fewer at a time, down to the whole number, which is drawn
/// whatever its width.
fn shortest_fitting(r: &Range, avail: f32, size: f32) -> String {
    let full = reading(r);
    let wide = |text: &str| font::width_in(Family::Figures, text, size);
    if wide(&full) <= avail || !full.contains('.') {
        return full;
    }
    let v = match r.law() {
        Warp::Fader => db_of(r.value),
        _ => r.value,
    };
    (0..DECIMALS)
        .rev()
        .map(|places| suffixed(format!("{v:.places$}"), r))
        .find(|s| wide(s) <= avail)
        .unwrap_or_else(|| suffixed(format!("{v:.0}"), r))
}

// --- Natural sizes ----------------------------------------------------------
//
// How tall a control wants to be is the same fact as how it is drawn: the
// read-out strip a slider reserves under its groove is one number, read here by
// the drawing and by the size. They lived apart, which is how the size pass came
// to import this module; they are one section now, and an element's `natural`
// calls straight into it.

/// What a labelled control gives up first when the strip holding it is short:
/// its **label strip**, and nothing else. Subtracted from a natural height it
/// is that control's floor
/// ([`Element::floor`](crate::host::widget::element::Element::floor)).
///
/// It is the same term [`label_height`] stops reserving once the cell cannot
/// hold both, read from one place so the floor a widget offers and the drawing
/// that follows cannot name different numbers -- offer a strip the drawing
/// keeps and the body is cut instead; keep one the drawing drops and the
/// control floats in dead space. Unlabelled, there is nothing to give and this
/// is zero.
pub fn label_give(r: &Range, m: &Metrics, scale: f32) -> f32 {
    metrics::label_strip(r.label.is_some(), r.text_size.at(m, scale), m)
}

/// A number's height, in the field's box a text one is drawn in: its label
/// strip where the caption is `over` it, and the box.
pub fn field_h(r: &Range, over: bool, m: &Metrics, scale: f32) -> f32 {
    let size = r.text_size.at(m, scale);
    metrics::label_strip(over, size, m) + m.field_h.max(metrics::control_box(size, m))
}

/// A horizontal slider's thickness: the label strip, the body inset, the
/// handle's grip across the track and the read-out strip under it when it has
/// one -- the same reservation the drawing makes ([`slider_track`]), so the
/// groove gets the grip it asked for and the number gets its own row.
pub fn slider_thick(r: &Range, readout: bool, m: &Metrics, scale: f32) -> f32 {
    let size = r.text_size.at(m, scale);
    let strip = if readout { readout_h(size, m) } else { 0.0 };
    metrics::label_strip(r.label.is_some(), size, m)
        + metrics::body_inset(m)
        + m.handle_grip.max(m.handle_thick)
        + strip
}

/// **How many control lines of travel a slider's track keeps at least**:
/// short enough for a dense panel, long enough that a hand still sets a value
/// along it rather than only jumping between its ends.
pub const SLIDER_TRAVEL_LINES: f32 = 3.0;

/// **The least travel a slider's track keeps**, beside its grip
/// ([`SLIDER_TRAVEL_LINES`] control lines).
pub fn slider_travel(m: &Metrics) -> f32 {
    SLIDER_TRAVEL_LINES * m.control_h
}

/// A vertical slider's width: the grip across the track, inset in the body.
/// The value read-out shares that width and ellipsizes -- a number's own length
/// is data, and no size here may follow it.
pub fn slider_across(m: &Metrics) -> f32 {
    metrics::body_inset(m) + m.handle_grip.max(m.box_side)
}

/// A knob's height: the label strip, the body inset, the disc and the read-out
/// strip the drawing reserves under it.
pub fn knob_h(r: &Range, m: &Metrics, scale: f32) -> f32 {
    let size = r.text_size.at(m, scale);
    metrics::label_strip(r.label.is_some(), size, m)
        + metrics::body_inset(m)
        + knob_disc_d(r, m)
        + readout_h(size, m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_gui_draw::theme::Theme;

    /// **A knob at its floor gives up its label, not its disc**: placed at the
    /// height its floor promises, it draws no caption and its disc at full
    /// size; at its whole height it draws both.
    #[test]
    fn a_knob_at_its_floor_keeps_its_disc_whole() {
        let m = Metrics::default();
        let r = Range::parse(
            &serde_json::json!({"label": "cutoff"})
                .as_object()
                .unwrap()
                .clone(),
        );
        let size = r.text_size.declared();
        let whole = knob_h(&r, &m, 1.0);
        let floor = whole - label_give(&r, &m, 1.0);
        assert!(knob_labelled(&r, whole, size, &m));
        assert!(!knob_labelled(&r, floor, size, &m));
        let disc = |h: f32| {
            let rect = Rect::new(0.0, 0.0, 200.0, h);
            knob_disc(knob_body(&r, rect, size, &m), size, &m).2
        };
        assert_eq!(disc(floor), disc(whole), "the same disc either way");
        assert!(disc(floor) * 2.0 >= m.knob_d - 4.0, "and a whole one");
        // **text larger than the default's makes a disc as much larger**
        let big = Range::parse(
            serde_json::json!({"label": "cutoff", "text_size": 3.0})
                .as_object()
                .unwrap(),
        );
        assert_eq!(knob_disc_d(&big, &m), m.knob_d * (3.0 / m.text_scale));
        assert_eq!(knob_disc_d(&r, &m), m.knob_d);
    }

    /// A cell too short for the inset keeps its text inside its box; one with
    /// room keeps the inset, and one shorter than the text is all box.
    #[test]
    fn a_short_cell_gives_up_the_inset_before_the_box_is_under_its_text() {
        let m = Metrics::default();
        let text = font::height(m.text_scale);
        let cell = |h: f32| Rect::new(0.0, 10.0, 100.0, h);

        let roomy = body_rect_at(cell(m.control_h + 2.0 * m.pad), false, m.text_scale, &m);
        assert_eq!((roomy.y, roomy.h), (10.0 + m.pad, m.control_h));

        let short = body_rect_at(cell(text + m.pad), false, m.text_scale, &m);
        assert_eq!(short.h, text, "as tall as the text, centred in the cell");
        assert_eq!(short.y, 10.0 + m.pad * 0.5);
        assert_eq!((short.x, short.w), (m.pad, 100.0 - 2.0 * m.pad));

        let shorter = body_rect_at(cell(text - 2.0), false, m.text_scale, &m);
        assert_eq!(shorter.y, 10.0);
        assert!((shorter.h - (text - 2.0)).abs() < 1e-3);
    }

    /// **A button at its floor draws what it says**: a word cut to an
    /// ellipsis, a symbol whole, an icon beside either. The padding is what
    /// goes, not the face.
    #[test]
    fn a_button_at_its_floor_draws_its_face() {
        let m = Metrics::default();
        let theme = Theme::default();
        let size = m.text_scale;
        let drawn = |label: &str, w: f32| {
            let mut mesh = Mesh::new();
            let face = Rect::new(0.0, 0.0, w, m.control_h);
            button_face(&mut mesh, Some(label), None, face, size, &m, theme.text);
            !mesh.is_empty()
        };
        for label in ["Voice 1", "Entry", "S", "#", "II"] {
            let floor = caption_floor(label, size, &m);
            assert!(drawn(label, floor), "{label} at {floor}");
        }
    }

    #[test]
    fn slider_fraction_spans_the_body() {
        let body = Rect::new(10.0, 0.0, 100.0, 20.0);
        assert_eq!(slider_fraction(body, 10.0), 0.0);
        assert_eq!(slider_fraction(body, 60.0), 0.5);
        assert_eq!(slider_fraction(body, 110.0), 1.0);
        assert_eq!(slider_fraction(body, 200.0), 1.0, "clamped past the end");
    }

    #[test]
    fn vertical_slider_fraction_runs_bottom_to_top() {
        let body = Rect::new(0.0, 10.0, 20.0, 100.0);
        assert_eq!(slider_fraction_v(body, 110.0), 0.0, "bottom edge is min");
        assert_eq!(slider_fraction_v(body, 60.0), 0.5, "centre is half");
        assert_eq!(slider_fraction_v(body, 10.0), 1.0, "top edge is max");
        assert_eq!(slider_fraction_v(body, -50.0), 1.0, "clamped above the top");
    }

    #[test]
    fn drag_up_increases_value() {
        // Dragging up (dy negative) yields a positive fraction delta.
        assert!(drag_fraction_delta(-50.0, 100.0) > 0.0);
        assert!(drag_fraction_delta(50.0, 100.0) < 0.0);
    }

    #[test]
    fn body_sits_below_the_label_strip() {
        let rect = Rect::new(0.0, 0.0, 100.0, 80.0);
        let m = Metrics::default();
        let with = body_rect(rect, true, &m);
        let without = body_rect(rect, false, &m);
        assert!(with.y > without.y, "a label pushes the body down");
    }

    #[test]
    fn text_size_scales_the_label_strip() {
        let rect = Rect::new(0.0, 0.0, 100.0, 80.0);
        let m = Metrics::default();
        let small = body_rect_at(rect, true, 1.0, &m);
        let big = body_rect_at(rect, true, 4.0, &m);
        assert!(big.y > small.y, "a bigger label strip pushes the body down");
        assert_eq!(
            body_rect(rect, true, &m),
            body_rect_at(rect, true, m.text_scale, &m)
        );
    }

    #[test]
    fn label_alignment_places_the_line() {
        let rect = Rect::new(0.0, 0.0, 200.0, 40.0);
        let mut xs = Vec::new();
        for align in [Align::Start, Align::Center, Align::End] {
            let mut mesh = Mesh::new();
            draw_label(
                &mut Draw::new(&mut mesh, &Metrics::default(), &Theme::default()),
                "HI",
                rect,
                2.0,
                false,
                align,
            );
            xs.push(mesh.positions().map(|(x, _)| x).fold(f32::MAX, f32::min));
        }
        assert!(xs[0] < xs[1] && xs[1] < xs[2], "start < center < end");
    }

    #[test]
    fn wrapped_label_stays_inside_its_rect() {
        let rect = Rect::new(10.0, 10.0, 90.0, 60.0);
        let mut m = Mesh::new();
        draw_label(
            &mut Draw::new(&mut m, &Metrics::default(), &Theme::default()),
            "a rather long label that must wrap over several lines",
            rect,
            2.0,
            true,
            Align::Start,
        );
        assert!(!m.is_empty());
        let max_x = m.positions().map(|(x, _)| x).fold(f32::MIN, f32::max);
        let max_y = m.positions().map(|(_, y)| y).fold(f32::MIN, f32::max);
        assert!(max_x <= rect.x + rect.w, "wrap bleeds right");
        assert!(max_y <= rect.y + rect.h, "overflowing lines must drop");
    }

    #[test]
    fn unwrapped_label_clips_with_an_ellipsis() {
        let rect = Rect::new(0.0, 0.0, 60.0, 30.0);
        let mut m = Mesh::new();
        draw_label(
            &mut Draw::new(&mut m, &Metrics::default(), &Theme::default()),
            "far too long to fit here",
            rect,
            2.0,
            false,
            Align::Start,
        );
        let max_x = m.positions().map(|(x, _)| x).fold(f32::MIN, f32::max);
        assert!(max_x <= rect.x + rect.w, "single line bleeds past the rect");
    }

    /// **An icon alone stands where it stands unpressable**: a button's
    /// lone icon wider than the room inside its box is centred whole, as
    /// the same glyph drawn as text is, so a way back that becomes possible
    /// does not move.
    #[test]
    fn a_lone_icon_is_centred_whole_like_its_text() {
        let theme = Theme::default();
        let m = Metrics::default();
        let r = Rect::new(10.0, 0.0, 14.0, 24.0);
        let left = |mesh: &Mesh| mesh.positions().map(|(x, _)| x).fold(f32::MAX, f32::min);
        let mut pressed = Mesh::new();
        button(
            &mut Draw::new(&mut pressed, &m, &theme),
            None,
            Some('W'),
            r,
            ButtonLook {
                flat: true,
                ..ButtonLook::default()
            },
            2.0,
        );
        let mut text = Mesh::new();
        font::text_centered(&mut text, "W", r, 2.0, theme.text);
        assert!((left(&pressed) - left(&text)).abs() < 0.01);
    }

    /// **A button held is seen held, whatever its variant**: on the
    /// `toggled` fill, a switch's that is on, which neither its rest nor its
    /// hover takes, and its icon stands where it stood.
    #[test]
    fn a_held_button_takes_the_toggled_fill_and_stays_put() {
        let theme = Theme::default();
        let m = Metrics::default();
        let r = Rect::new(0.0, 0.0, 30.0, 30.0);
        let draw = |look: ButtonLook| {
            let mut mesh = Mesh::new();
            button(
                &mut Draw::new(&mut mesh, &m, &theme),
                None,
                Some('W'),
                r,
                look,
                2.0,
            );
            mesh
        };
        let fills = |mesh: &Mesh| mesh.colors_by_y().map(|(_, c)| c).collect::<Vec<_>>();
        for variant in [
            Variant::Default,
            Variant::Secondary,
            Variant::Outline,
            Variant::Ghost,
            Variant::Destructive,
        ] {
            for flat in [false, true] {
                let look = ButtonLook {
                    variant,
                    flat,
                    ..ButtonLook::default()
                };
                let held = ButtonLook { held: true, ..look };
                assert!(fills(&draw(held)).contains(&theme.toggled), "{variant:?}");
                for other in [
                    look,
                    ButtonLook {
                        hovered: true,
                        ..look
                    },
                ] {
                    assert!(!fills(&draw(other)).contains(&theme.toggled), "{variant:?}");
                }
            }
        }
        // the icon's top, read in its ink
        let top = |mesh: &Mesh, ink: Color| {
            mesh.colors_by_y()
                .filter(|&(_, c)| c == ink)
                .map(|(y, _)| y)
                .fold(f32::MAX, f32::min)
        };
        let look = ButtonLook {
            flat: true,
            ..ButtonLook::default()
        };
        let held = draw(ButtonLook { held: true, ..look });
        let rest = top(&draw(look), theme.text);
        assert!(rest < r.h);
        assert_eq!(rest, top(&held, theme.text));
    }

    /// **A latch is the design system's toggle**: off, no fill; on, the
    /// `toggled` fill, which differs from the bar's `secondary` ground.
    #[test]
    fn a_latch_is_drawn_as_a_toggle_on_or_off() {
        let theme = Theme::default();
        let fill = |on: bool| {
            let mut mesh = Mesh::new();
            toggle(
                &mut Draw::new(&mut mesh, &Metrics::default(), &theme),
                on,
                Some("x"),
                None,
                Rect::new(0.0, 0.0, 40.0, 30.0),
                ToggleView::Button,
                false,
                2.0,
            );
            mesh.colors_by_y().next().map(|(_, color)| color)
        };
        assert_ne!(fill(false), Some(theme.toggled));
        assert_eq!(fill(true), Some(theme.toggled));
        assert_ne!(theme.toggled, theme.secondary);
    }

    /// A control's range at rest, from `min` to `max`.
    fn range(min: f32, max: f32) -> Range {
        Range {
            value: min,
            min,
            max,
            curve: 0.0,
            warp: Warp::Curve,
            step: 0.0,
            default: None,
            reads: None,
            suffix: String::new(),
            label: None,
            text_size: TextSize::default(),
        }
    }

    /// **A read-out has room for every reading of its range**: a fader
    /// over `0..2` reads `0.46`, wider than either end, and the room it asks
    /// for holds it; a range of whole steps reads whole numbers only, and
    /// asks for its ends. *(A mixer's fader at 0.462 drew `0....`.)*
    #[test]
    fn a_readout_holds_every_reading_of_its_range() {
        let size = font::DEFAULT_SIZE;
        let m = Metrics::default();
        let range = |min: f32, max: f32, step: f32| Range {
            value: min,
            min,
            max,
            curve: 0.0,
            warp: Default::default(),
            step,
            default: None,
            reads: None,
            suffix: String::new(),
            label: None,
            text_size: TextSize::default(),
        };
        let fader = range(0.0, 2.0, 0.0);
        for v in [0.46, 1.99, 0.88, 1.0] {
            assert!(
                font::width_in(Family::Figures, &fmt(v), size) + 3.0 * m.pad
                    <= readout_w(&fader, size, &m),
                "{v} fits"
            );
        }
        let pan = range(-1.0, 1.0, 0.0);
        let low = font::width_in(Family::Figures, &fmt(-0.88), size);
        assert!(low + 3.0 * m.pad <= readout_w(&pan, size, &m));
        let count = range(0.0, 16.0, 1.0);
        assert_eq!(
            readout_w(&count, size, &m),
            font::width_in(Family::Figures, "16", size) + 3.0 * m.pad,
            "whole steps read whole numbers"
        );
    }

    /// **Given less room than its reading, a read-out draws it shorter**:
    /// one decimal fewer at a time, down to the whole number.
    #[test]
    fn a_readout_with_too_little_room_drops_decimals_not_digits() {
        let size = font::DEFAULT_SIZE;
        let w = |s: &str| font::width_in(Family::Figures, s, size);
        let at = |v: f32| Range {
            value: v,
            ..range(0.0, 2.0)
        };
        assert_eq!(shortest_fitting(&at(0.462), w("0.46"), size), "0.46");
        assert_eq!(shortest_fitting(&at(0.462), w("0.5"), size), "0.5");
        assert_eq!(shortest_fitting(&at(0.462), w("0"), size), "0");
        assert_eq!(
            shortest_fitting(&at(2.0), 0.0, size),
            "2",
            "a whole number whole"
        );
        let fader = Range {
            warp: Warp::Fader,
            ..at(0.5)
        };
        assert_eq!(shortest_fitting(&fader, w("-6.0"), size), "-6.0");
        assert_eq!(shortest_fitting(&fader, 0.0, size), "-6");
    }

    /// **A fader is read in decibels**: unity is `0.0`, never a negative
    /// zero, silence is written, and the room asked for holds the lowest.
    #[test]
    fn a_fader_reads_in_decibels() {
        assert_eq!(decibels(1.0), "0.0");
        assert_eq!(decibels(0.9999), "0.0");
        assert_eq!(decibels(1.995_262_3), "6.0");
        assert_eq!(decibels(0.5), "-6.0");
        assert_eq!(decibels(0.0), SILENCE);
        let size = font::DEFAULT_SIZE;
        let m = Metrics::default();
        let fader = Range {
            warp: Warp::Fader,
            ..range(0.0, 2.0)
        };
        for v in [0.0, 0.0011, 0.07, 1.0, 2.0] {
            let wide = font::width_in(Family::Figures, &decibels(v), size);
            assert!(wide + 3.0 * m.pad <= readout_w(&fader, size, &m));
        }
    }

    /// **A measure is read with its suffix**, short where it can be, and the
    /// room asked for holds the longest.
    #[test]
    fn a_suffix_follows_the_figure() {
        let of = |value: f32| Range {
            value,
            suffix: "x".into(),
            step: 0.01,
            ..range(0.25, 4.0)
        };
        for (value, read) in [(1.0, "1x"), (1.3, "1.3x"), (0.5, "0.5x"), (1.25, "1.25x")] {
            assert_eq!(reading(&of(value)), read);
        }
        let size = font::DEFAULT_SIZE;
        let longest = font::width_in(Family::Figures, "1.25x", size);
        assert!(widest_reading(&of(1.0), size) >= longest);
    }

    #[test]
    fn knob_geometry_stays_within_its_cell() {
        // A wide, short labelled cell like gui_panel's knob row: the disc is
        // bounded by the short side, leaving little vertical room. The value
        // read-out used to be placed past the body and spilled below the cell
        // into the next row; it must now stay within the cell.
        let cell = Rect::new(12.0, 34.0, 175.0, 103.0);
        let r = Range {
            value: 800.0,
            min: 20.0,
            max: 20000.0,
            curve: 0.0,
            warp: Default::default(),
            step: 0.0,
            default: None,
            reads: None,
            suffix: String::new(),
            label: Some("cutoff".into()),
            text_size: TextSize::default(),
        };
        let mut mesh = Mesh::new();
        knob(
            &mut Draw::new(&mut mesh, &Metrics::default(), &Theme::default()),
            &r,
            cell,
            r.text_size.declared(),
            Touch::Away,
        );
        let bottom = cell.y + cell.h;
        let max_y = mesh.positions().map(|(_, y)| y).fold(f32::MIN, f32::max);
        assert!(
            max_y <= bottom,
            "knob geometry spills {:.1}px below the cell (max_y {max_y} > bottom {bottom})",
            max_y - bottom
        );
    }

    /// **A scroll bar is held where it is taken**: a press on the thumb
    /// keeps the view, a press on the track off it brings the thumb's middle
    /// there, and a drag moves the view as far as the thumb moves, between
    /// the top and the end.
    #[test]
    fn a_scroll_bar_is_dragged_by_its_thumb() {
        let track = Rect::new(90.0, 0.0, 10.0, 100.0);
        // a quarter seen: the thumb is 25 long, 75 of travel over 300
        let bar =
            ScrollBar::new(true, track, 100.0, 300.0, 0.0, &Metrics::default()).expect("a bar");
        assert_eq!((bar.thumb.y, bar.thumb.h), (0.0, 25.0));
        assert!(ScrollBar::new(true, track, 100.0, 0.0, 0.0, &Metrics::default()).is_none());
        let (grip, offset) = bar.press((95.0, 10.0), 0.0).expect("on the thumb");
        assert_eq!(offset, 0.0, "a press on the thumb keeps the view");
        assert!((bar.drag(grip, (95.0, 35.0)) - 100.0).abs() < 1e-3);
        assert_eq!(
            bar.drag(grip, (95.0, 500.0)),
            300.0,
            "no further than the end"
        );
        let (_, offset) = bar.press((95.0, 50.0), 0.0).expect("on the track");
        assert!(
            (offset - 150.0).abs() < 1e-3,
            "the thumb's middle at the press"
        );
        assert!(bar.press((50.0, 50.0), 0.0).is_none(), "off the track");
    }

    /// **What is selected of a field is marked from over its accents to under
    /// its tails**, the line's band, and in a box shorter than that no
    /// further than the box.
    /// **A field of one line shows all the text that fits it**, whatever the
    /// width of its letters, and past that as much as fits, the caret's end
    /// among it; a click finds the same part.
    #[test]
    fn a_line_that_fits_a_field_is_shown_whole() {
        let size = 1.0;
        for line in ["illicit little lilies", "WWWWMMMMWWWW", "a plain name"] {
            let wide = font::width(line, size);
            for pos in [0, 5, line.len()] {
                let shown = |w: f32| visible_line(line, pos, w, size);
                assert_eq!(shown(wide), 0..line.len(), "{line} at {pos}");
                let part = shown(wide * 0.5);
                assert!(part.start <= pos && pos <= part.end, "{line} at {pos}");
                assert!(font::width(&line[part.clone()], size) <= wide * 0.5);
                let next = part.end.min(line.len() - 1) + 1;
                let full = part.end == line.len()
                    || font::width(&line[part.start..next], size) > wide * 0.5;
                assert!(full, "{line} at {pos}: {part:?}");
            }
        }
        assert_eq!(visible_line("", 0, 10.0, size), 0..0);
        assert_eq!(visible_line("wide", 0, 0.5, size), 0..1);
    }

    #[test]
    fn a_fields_selection_is_as_tall_as_its_line() {
        let (m, theme) = (Metrics::default(), Theme::default());
        let size = m.text_scale;
        let marked = |h: f32| {
            let mut mesh = Mesh::new();
            let caret = textedit::Caret {
                pos: 3,
                anchor: Some(0),
            };
            let rect = Rect::new(0.0, 10.0, 200.0, h);
            field(
                &mut Draw::new(&mut mesh, &m, &theme),
                "gap",
                None,
                rect,
                size,
                false,
                Some(caret),
            );
            let ys: Vec<f32> = mesh
                .colors_by_y()
                .filter(|(_, c)| *c == theme.selection)
                .map(|(y, _)| y)
                .collect();
            let top = ys.iter().copied().fold(f32::MAX, f32::min);
            (top, ys.iter().copied().fold(f32::MIN, f32::max))
        };
        let (top, bottom) = marked(40.0);
        let (at, tall) = font::line_band(10.0 + (40.0 - font::height(size)) * 0.5, size);
        assert!((top - at).abs() < 0.01 && (bottom - at - tall).abs() < 0.01);
        assert!(tall > font::height(size));
        let (top, bottom) = marked(font::height(size));
        assert!(top >= 10.0 && bottom <= 10.0 + font::height(size) + 0.01);
    }
}
