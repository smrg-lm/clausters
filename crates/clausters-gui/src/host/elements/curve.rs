//! `curve` -- a drawable break-point function, standing on its own or filling a
//! clip's automation body.
//!
//! **One element, two placements**, which is the whole reason it is the leaf
//! the clip bodies were designed against. On its own it draws a framed field over its own
//! `[0, duration]` domain; as a clip's [`Curve`](BodyRole::Curve) body it is
//! handed the container's axis ([`Ctx::time`]) and draws bare against it, over
//! the clip's span. The mapping is one object either way ([`bpf::Axes`]), so a
//! breakpoint is grabbed by the pixels it was drawn on and the edit that leaves
//! is the same `"points"` payload -- a script consumes it without caring which
//! view drew it.
//!
//! The edit is expressed in the **owner's terms**: the whole breakpoint list in
//! the envelope's own units, never a pixel delta, because whoever owns the data
//! applies it and sends back a fresh drawing.

use serde_json::{Map, Value};

use clausters_core::wire::osc::OscType;

use crate::host::graphics::bpf::{self, Axes};
use crate::host::graphics::controls;
use crate::host::held::{self, Hold};
use crate::host::pointer::Pointer;
use crate::host::ruler;
use crate::host::structures::points::{self, BpfPoint};
use crate::host::values::Warp;
use crate::host::widget::element::{
    BodyRole, Claim, Control, Ctx, Element, Events, Input, OnAxis, Take, TimeSpace,
};
use crate::host::widget::parse::{label, number, number_f64, set_f, set_f64, set_label, truthy};
use crate::host::widget::{EditorProps, Ruler, RulerDir, RulerY};
use crate::viewport::View;
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::{font, metrics::Metrics};

mod menu;
mod stroke;
pub(crate) use menu::PointEdit;
use stroke::{Released, Strokes};

/// A break-point function over `[min, max]`, using the server's own envelope
/// shape numbers -- what it draws is what an `EnvGen` plays.
#[derive(Debug, Clone)]
pub struct Curve {
    points: Vec<BpfPoint>,
    min: f32,
    max: f32,
    /// The time domain when the element spans its own (0 = fit the last point);
    /// a body spans its container's instead.
    duration: f64,
    /// The law its values are read by: `exp`, a frequency's ratios, or
    /// `warp`, by the name a control's law has.
    warp: Warp,
    label: Option<String>,
    /// The grab in flight -- the state that used to be two `Drag` variants,
    /// because the widget could not hold it.
    grab: Option<Grab>,
    /// **The points the gesture holds** ([`Hold`]): the one dragged, the one a
    /// bent segment starts at, or the two corners of a trapezoid's top. A
    /// press that moved none of them is no edit: a click that selects a
    /// segment reports only that.
    hold: Hold<BpfPoint>,
    /// **The spans a hand draws over it** ([`Strokes`]), a line or freehand.
    strokes: Strokes,
    /// **The selected segment**, by the point that starts it: the one a press
    /// on a segment chose, which an editor's controls act on -- its shape,
    /// say. View state, set back by the `segment` prop and reported by the
    /// `"segment"` event (`-1` for none).
    selected: Option<usize>,
    /// Whether a hand may edit this curve. See `notes::Notes::editable`: the
    /// picture must not follow a hand that cannot edit, so the refusal happens
    /// at the press rather than when an owner declines the edit afterwards.
    editable: bool,
    /// The axis chrome of a curve **standing on its own**: its rulers, and the
    /// navigation group it shares them with.
    ///
    /// Both units default **off**, unlike every other timeline view, because a
    /// break-point function is drawn far more often as a bare envelope than as
    /// a measured figure -- and because a curve that grew a ruler nobody asked
    /// for would move the picture in every window that already draws one. A
    /// **body** carries [`EditorProps::body`], which is no chrome at all: a
    /// clip's automation is drawn against the clip's axes and rules nothing.
    editor: EditorProps,
    /// Whether this curve is a **container's body** rather than a view of its
    /// own -- the one thing the placement cannot be asked, now that a standalone
    /// curve is a navigation-group member too and so is handed a
    /// [`TimeSpace`] exactly like a body is.
    ///
    /// The distinction is what the two doors mean: a body fills the rectangle
    /// its clip drew and rules nothing; a view draws its own field, its label
    /// and its strips, and shares only the *axis* with the group it is on.
    body: bool,
    /// Whether its times are frames ([`Self::in_frames`]).
    frames: bool,
    /// **A trapezoid**: four points, silence at both ends and full level
    /// between -- a box's fade envelope. The same element and the same
    /// gestures, with a trapezoid's rules: the two ends cannot be taken, the
    /// two corners of the top move in time only and never past each other, a
    /// point is neither added nor removed, and only the two sloped sides take
    /// a press -- the flat top is the box's, so a press on it moves the box.
    trapezoid: bool,
    /// **A curve that only steps**, by how many steps its range has: one for
    /// a toggle's (a mute's), off at its `min` and on at its `max`, more for
    /// a list's, and none for a curve that takes any value. Every segment
    /// holds its value until the next point (`envshape`'s hold), a point
    /// lands on a step, and a segment is not bent, since a step has no
    /// curvature.
    steps: u32,
}

/// The parts of a standalone curve's rectangle ([`Curve::regions`]).
struct Regions {
    /// Where the curve itself is drawn.
    field: Rect,
    /// The time strip under the field, when one is asked for.
    time: Option<Rect>,
    /// The left edge of the value strip, when one is asked for.
    value: Option<f32>,
}

/// What a held press is moving: a breakpoint, or a segment's curvature.
#[derive(Debug, Clone, Copy)]
enum Grab {
    /// The point held, and where the press took it ([`Grip`]).
    Point(Grip),
    /// A segment bent by a vertical drag, measured **from the press**: the y it
    /// started at and the curvature it had. Absolute, not incremental -- see
    /// [`points::bend_curve`] for what the incremental form got wrong.
    Segment { press_y: f64 },
    /// **A trapezoid's top**, raised or lowered: its two corners together,
    /// in value only: the region's level, between silence and full level.
    Top(Grip),
}

/// **Where a press took what it holds**: a press lands on a point's disc or
/// beside a line, so what is held keeps its distance from the pointer, and
/// along an axis the pointer has not moved in it stays exactly where it was.
#[derive(Debug, Clone, Copy)]
struct Grip {
    press: (f64, f64),
    /// What is held, from the pointer.
    off: (f64, f64),
}

impl Grip {
    fn new(press: (f64, f64), held: (f32, f32)) -> Self {
        Grip {
            press,
            off: (f64::from(held.0) - press.0, f64::from(held.1) - press.1),
        }
    }

    /// Where what is held goes with the pointer at `at`, along each axis it
    /// moved in.
    fn to(self, at: (f64, f64)) -> (Option<f64>, Option<f64>) {
        (
            (at.0 != self.press.0).then_some(at.0 + self.off.0),
            (at.1 != self.press.1).then_some(at.1 + self.off.1),
        )
    }
}

/// The law the `exp` prop names.
fn ratios(on: bool) -> Warp {
    if on { Warp::Ratios } else { Warp::Curve }
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(from_props(props)))
}

/// The **body** flavor: the same element, drawn inside a rectangle a container
/// already decided and over the axis that container hands it.
///
/// It is the same parse as a standalone curve's -- one product of one set of
/// props, which is what keeps the two placements from drifting -- with the
/// chrome dropped and the placement told. What a multitrack builds through this
/// is both of its curves: a track automation's row and a box's envelope layer
/// are the same element in two places, and the only difference between them is
/// the rectangle and the span they are handed.
pub(crate) fn body(props: &Map<String, Value>) -> Curve {
    Curve {
        editor: EditorProps::body(),
        body: true,
        ..from_props(props)
    }
}

fn from_props(props: &Map<String, Value>) -> Curve {
    let min = number(props, "min", 0.0);
    let max = number(props, "max", 1.0);
    let (lo, hi) = (min.min(max), min.max(max));
    Curve {
        points: props
            .get("points")
            .and_then(|v| points::parse_points(v, lo, hi))
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| points::default_points(lo)),
        min: lo,
        max: hi,
        duration: number_f64(props, "duration", 0.0),
        warp: match props.get("warp").and_then(Value::as_str) {
            Some(name) => Warp::from_name(name),
            None => ratios(props.get("exp").and_then(truthy).unwrap_or(false)),
        },
        label: label(props),
        grab: None,
        hold: Hold::default(),
        strokes: Strokes::default(),
        selected: None,
        editable: props.get("editable").and_then(truthy).unwrap_or(true),
        editor: standalone_chrome(props),
        body: false,
        frames: false,
        trapezoid: props.get("trapezoid").and_then(truthy).unwrap_or(false),
        steps: props.get("steps").and_then(step_count).unwrap_or(0),
    }
}

/// The chrome of a curve standing on its own, with **both rulers off** unless
/// the props ask for one: an envelope is a picture before it is a measurement,
/// and the views that already draw one must not move because the element
/// learned to rule itself.
fn standalone_chrome(props: &Map<String, Value>) -> EditorProps {
    let mut editor = EditorProps::parse(props, RulerY::Off);
    editor.ruler = Ruler::parse_with(props, Ruler::Off);
    editor
}

/// How many steps `steps` says a curve's range has: a count, or whether it is
/// a toggle's.
fn step_count(v: &Value) -> Option<u32> {
    match v.as_f64() {
        Some(n) => Some(n.max(0.0) as u32),
        None => truthy(v).map(u32::from),
    }
}

impl Curve {
    /// **A curve that only steps, kept so** ([`Curve::steps`]): each point at
    /// the nearest step of the range, and each segment a hold. Nothing on a
    /// curve that is not one.
    fn stepped(&mut self) {
        if self.steps == 0 {
            return;
        }
        let (steps, range) = (self.steps as f32, self.max - self.min);
        for point in &mut self.points {
            let at = ((point.value - self.min) / range * steps).round();
            point.value = self.min + range * (at.clamp(0.0, steps) / steps);
            if point.shape != clausters_core::math::envshape::SHAPE_STEP {
                point.shape = clausters_core::math::envshape::SHAPE_HOLD;
            }
            point.curve = 0.0;
        }
    }

    /// **The curve counted in frames**, whose owner keeps each point on a whole
    /// one: a hand places its points there, so what the owner states back is
    /// what the hand has.
    pub(crate) fn in_frames(self) -> Self {
        Self {
            frames: true,
            ..self
        }
    }

    /// The law its values are read by.
    pub(crate) fn law(&self) -> Warp {
        self.warp
    }

    /// Whether the curve only steps ([`Curve::steps`]).
    #[cfg(test)]
    pub(crate) fn steps(&self) -> u32 {
        self.steps
    }

    /// **The break-point under `at`** that Ctrl and a click would remove:
    /// `None` on a curve that is read-only or a trapezoid, which keeps its
    /// four, and off every point.
    pub(crate) fn point_under(&self, at: (f64, f64), input: &Input) -> Option<usize> {
        if !self.editable || self.trapezoid {
            return None;
        }
        let ax = self.axes(input.rect, input.indent, input.metrics, input.time);
        self.grab_point(&ax, at, input.metrics)
    }

    /// **The points as the owner states them**, under the hand, and the segment
    /// selected found again among them: the one its point starts, or the one
    /// in its place where as many points are stated.
    fn state(&mut self, mut points: Vec<BpfPoint>) {
        self.hold.adopt(&mut points);
        // one in the hand keeps its instant among the ones stated around it
        points.sort_by(|a, b| a.time.total_cmp(&b.time));
        self.selected = self.selected.and_then(|i| {
            let found = held::carried(&self.points, &[i], &points)[0];
            found.or_else(|| (points.len() == self.points.len()).then_some(i))
        });
        self.points = self.strokes.over(points);
        self.stepped();
    }

    /// **A press that draws over the curve**, off what [`press`](Element::press)
    /// takes of it: the line from here to the pointer, or with `free` every
    /// step the pointer makes. Whoever places the curve says where a press
    /// means that; the drag and the release are the ones every gesture of the
    /// curve has.
    pub(crate) fn press_stroke(&mut self, at: (f64, f64), input: &Input, free: bool) -> Claim {
        let ax = self.axes(input.rect, input.indent, input.metrics, input.time);
        self.grab = None;
        self.hold.take(&self.points, &[]);
        self.strokes.press(&self.points, &ax, at, free);
        Claim::take()
    }

    /// **The curve from `from` to `to` is `points`** (flat `time value shape
    /// curve` quads), both ends included, and what it was outside them: a
    /// span of it written while it is drawn.
    pub(crate) fn write_span(&mut self, from: f64, to: f64, flat: &[f64]) {
        let inside = flat.as_chunks::<4>().0.iter().map(|q| BpfPoint {
            time: q[0].max(0.0),
            value: (q[1] as f32).clamp(self.min, self.max),
            shape: q[2] as i32,
            curve: q[3] as f32,
        });
        let a = self.points.partition_point(|p| p.time < from);
        let b = self.points.partition_point(|p| p.time <= to).max(a);
        let mut points = Vec::with_capacity(self.points.len() + flat.len() / 4);
        points.extend_from_slice(&self.points[..a]);
        points.extend(inside);
        points.extend_from_slice(&self.points[b..]);
        self.state(points);
    }

    /// The container reported its points as they stand: what moves after this is
    /// what its release reports.
    pub(crate) fn told(&mut self) {
        self.hold.told();
    }

    /// **What the hand has of `other`**, this curve built again by the container
    /// that draws it: the same points, the gesture and the segment selected.
    pub(crate) fn keeps_hand(&mut self, other: &Curve) {
        self.points.clone_from(&other.points);
        self.grab = other.grab;
        self.hold = other.hold.clone();
        self.strokes = other.strokes.clone();
        self.selected = other.selected;
    }

    /// **Removes break-point `i`**, as Ctrl and a click on it does: `false`
    /// where it may not go (an end of the curve) and nothing changed.
    pub(crate) fn remove_point(&mut self, i: usize) -> bool {
        if !points::remove_point(&mut self.points, i) {
            return false;
        }
        self.stepped();
        true
    }

    /// The point a press at `at` takes: any point within reach, or -- on a
    /// trapezoid -- one of the two corners of its top, the nearest of the two
    /// when both are in reach (a short fade puts one over the box's corner).
    fn grab_point(&self, ax: &Axes, at: (f64, f64), m: &Metrics) -> Option<usize> {
        if !self.trapezoid {
            return ax.hit_point(&self.points, at.0, at.1, m);
        }
        if self.points.len() != 4 {
            return None;
        }
        let radius = f64::from((m.point_radius + m.hit_slop).max(6.0));
        [1usize, 2]
            .into_iter()
            .map(|i| {
                let p = &self.points[i];
                let (dx, dy) = (
                    f64::from(ax.x(p.time)) - at.0,
                    f64::from(ax.y(p.value)) - at.1,
                );
                (i, dx * dx + dy * dy)
            })
            .filter(|(_, d)| *d <= radius * radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// The segment a press at `at` takes, and only near its line on a
    /// trapezoid: one of its two sloped sides, which a drag bends, or its top,
    /// which a drag raises and lowers. **A side narrower than the grip of an
    /// edge is no handle**: it is drawn on the pixels that pull the box's
    /// edge, and too steep to bend by eye.
    fn grab_segment(&self, ax: &Axes, at: (f64, f64), m: &Metrics) -> Option<usize> {
        let index = ax.hit_segment(&self.points, at.0)?;
        if !self.trapezoid {
            return Some(index);
        }
        let wide = || ax.x(self.points[index + 1].time) - ax.x(self.points[index].time) >= m.grip_w;
        (index <= 2 && (index == 1 || wide()) && ax.on_line(&self.points, at.0, at.1, m))
            .then_some(index)
    }

    /// Whether point `i` is a handle: every point, or on a trapezoid the two
    /// corners of its top -- its ends are where the box is silent, and no
    /// hand takes them.
    fn is_handle(&self, i: usize) -> bool {
        !self.trapezoid || i == 1 || i == 2
    }

    /// Where a press at `at` takes point `i`.
    fn grip(&self, ax: &Axes, at: (f64, f64), i: usize) -> Grip {
        let point = &self.points[i];
        Grip::new(at, (ax.x(point.time), ax.y(point.value)))
    }

    /// A corner of a trapezoid's top moved to `t`: in time only, between its
    /// neighbours.
    fn move_corner(&mut self, i: usize, t: f64) {
        let (lo, hi) = (self.points[i - 1].time, self.points[i + 1].time);
        self.points[i].time = t.clamp(lo, hi.max(lo));
    }

    /// The display mapping for this placement: **which rectangle** the picture
    /// is drawn in, and **which window** of time it is drawn over.
    ///
    /// The two questions are independent, which is the whole of what "the same
    /// element in two places" costs. A **body** fills the rectangle its clip
    /// drew; a **view** draws inside its own field, with the strips and the
    /// label outside it. Either one follows the group's window when it is on a
    /// navigation group ([`Ctx::time`]) and its own domain when it is on none --
    /// so a curve stacked with a ruler shows the ruler's time, and a curve
    /// standing alone shows all of itself.
    fn axes(
        &self,
        rect: Rect,
        indent: f32,
        m: &Metrics,
        time: Option<crate::host::widget::element::TimeSpace>,
    ) -> Axes {
        let field = if self.body {
            crate::host::layout::timeline_body(rect, &self.editor, false, indent, m)
        } else {
            self.regions(rect, indent, m).field
        };
        let mut axes = match time {
            Some(t) => Axes {
                body: field,
                view: t.view,
                dom: t.span,
                lo: self.min,
                hi: self.max,
                warp: self.warp,
                pad: 0.0,
                frames: false,
            },
            None => Axes::spanning(
                field,
                points::domain(&self.points, self.duration),
                self.min,
                self.max,
                self.warp,
            ),
        };
        // **A point at either end of the range is drawn whole**: the range is
        // laid a point's radius in from the field's top and bottom, and the
        // ruler with it.
        axes.pad = m.point_radius;
        axes.frames = self.frames;
        axes
    }

    /// **The three rectangles a curve standing on its own is made of**: the
    /// field its picture is drawn in, the time strip under it and the value
    /// strip left of it.
    ///
    /// The height is settled before the width, as in every ruled view: how
    /// tall the field ends up is what decides how finely the value axis steps,
    /// and therefore how wide the labels the left strip must hold are.
    /// `indent` is the **group's** gutter rather than this curve's own wish, so
    /// a ruler stacked with it starts its ticks at the same pixel.
    fn regions(&self, rect: Rect, indent: f32, m: &Metrics) -> Regions {
        let outer = controls::body_rect(rect, self.label.is_some(), m);
        let strip_h = self.editor.strip_h(m);
        let ruled = strip_h > 0.0 && outer.h > strip_h * 2.0;
        let strip_h = if ruled { strip_h } else { 0.0 };
        let gutter = if !self.editor.y_strip() {
            0.0
        } else {
            indent.min((outer.w * 0.5).max(0.0))
        };
        let field = Rect::new(
            outer.x + gutter,
            outer.y,
            (outer.w - gutter).max(0.0),
            (outer.h - strip_h).max(0.0),
        );
        Regions {
            field,
            time: ruled.then(|| Rect::new(field.x, field.y + field.h, field.w, strip_h)),
            value: (gutter > 0.0).then_some(outer.x),
        }
    }

    /// The window this curve draws: its group's when it is on one, else the
    /// whole of its own domain.
    fn view(&self, time: Option<TimeSpace>) -> View {
        match time {
            Some(t) => t.view,
            None => {
                let dom = points::domain(&self.points, self.duration);
                View {
                    start: 0.0,
                    len: dom.max(1e-9),
                }
            }
        }
    }

    /// Whether a **whole-field** gesture (bending a segment) is this curve's to
    /// take right now.
    ///
    /// A body only owns the rectangle while it is the container's active edit
    /// layer -- inactive, the rectangle means the clip's own drag. A **view**
    /// owns its field always: sharing an axis with a ruler is not being layered
    /// under anything, and a group hands out no active layer for a member to be.
    fn active(&self, time: Option<TimeSpace>) -> bool {
        !self.body || time.is_none_or(|t| t.active)
    }

    /// The sample rate its time ruler labels with: its own, else the world's.
    fn rate(&self, world_rate: f64) -> f64 {
        if self.editor.sample_rate > 0.0 {
            self.editor.sample_rate
        } else {
            world_rate
        }
    }

    /// **The two strips of a curve standing on its own**, drawn only where the
    /// props asked for them.
    ///
    /// The horizontal one is the ordinary time ruler, so a curve laid over a
    /// multitrack can be read in seconds, samples or `bar:beat` -- through the axis'
    /// tempo map where it has one, which is what lets an envelope of tempo be
    /// read against the beats it produces. The vertical one is the plain value
    /// axis over `[min, max]`, the same one a plot draws: a break-point
    /// function's values are its own parameter's, so the amplitude ladders say
    /// nothing about them.
    fn draw_rulers(&self, d: &mut Draw, ctx: &Ctx) {
        let r = self.regions(ctx.rect, ctx.indent, ctx.metrics);
        if let Some(strip) = r.time {
            let nav = self.view(ctx.time);
            let scale = crate::host::frame::time_scale(
                &self.editor,
                self.rate(ctx.world.sample_rate),
                false,
            );
            let span = ctx.time.map_or(nav.start + nav.len, |t| t.span);
            let end = crate::host::timeline::axis_end(span, &nav);
            ruler::Ruler::new(scale, self.editor.dir)
                .over_axis((0.0, end))
                .draw(
                    d,
                    strip,
                    strip,
                    (nav.start, nav.len),
                    ruler::Shared::default(),
                );
        }
        if let Some(strip_x) = r.value {
            let span = self
                .axes(ctx.rect, ctx.indent, ctx.metrics, ctx.time)
                .span();
            let strip = Rect::new(strip_x, span.y, (r.field.x - strip_x).max(0.0), span.h);
            self.value_ruler()
                .draw(d, strip, span, (0.0, 1.0), ruler::Shared::default());
        }
    }

    /// **The value ruler over `[min, max]`**, the plain value axis a plot
    /// draws, standing left of the field.
    fn value_ruler(&self) -> ruler::Ruler<'static> {
        ruler::Ruler::new(
            ruler::Scale::of_law(self.warp, self.min, self.max),
            RulerDir::Right,
        )
    }

    /// **The container's gutter, ruled in this curve's units**: what a pane
    /// hands the body in hand, so an envelope being edited over a take is read
    /// against its own `[min, max]` rather than the take's amplitude. The strip
    /// is the band left of the field, the same one the take rules when it is
    /// the body in hand -- or the free-standing value ruler that rules the
    /// pane, wherever it stands ([`TimeSpace::y_ruler`]).
    fn draw_gutter(&self, d: &mut Draw, ctx: &Ctx, ax: &Axes) {
        if ax.body.h <= 0.0 {
            return;
        }
        let span = ax.span();
        if let Some((ruler, dir)) = ctx.time.and_then(|t| t.y_ruler) {
            // it stands outside the pane, whose clip is the pane's: it is cut
            // at the body's top and bottom instead
            let kept = d.mesh.clip();
            d.mesh
                .set_clip(Some(Rect::new(ruler.x, ax.body.y, ruler.w, ax.body.h)));
            let strip = Rect::new(ruler.x, span.y, ruler.w, span.h);
            ruler::Ruler {
                dir,
                ..self.value_ruler()
            }
            .draw(d, strip, span, (0.0, 1.0), ruler::Shared::default());
            d.mesh.set_clip(kept);
            return;
        }
        if ax.body.x - ctx.rect.x < 1.0 {
            return;
        }
        let strip = Rect::new(ctx.rect.x, span.y, ax.body.x - ctx.rect.x, span.h);
        self.value_ruler()
            .draw(d, strip, span, (0.0, 1.0), ruler::Shared::default());
    }

    /// The break-points as they now stand -- what a container holding this as
    /// a layer reports them *with its own identity* in front of, since there
    /// the payload is the whole multitrack's curves and not this one's.
    pub(crate) fn points(&self) -> &[BpfPoint] {
        &self.points
    }

    /// **What a hover over this curve reads**, drawn into `rect` against
    /// `time`: a break-point's own value when the pointer is on one (and
    /// `true`), else the curve's value at the pointer's time -- anywhere over
    /// the rectangle when `anywhere`, as a lane's row is the curve's own, and
    /// only on the line otherwise, as a layer's field is its note's. `None`
    /// when the pointer is on none of it.
    pub(crate) fn hover_value(
        &self,
        at: (f64, f64),
        rect: Rect,
        time: TimeSpace,
        m: &Metrics,
        anywhere: bool,
    ) -> Option<(f32, bool)> {
        let ax = self.axes(rect, 0.0, m, Some(time));
        if !ax.body.contains(at.0, at.1) {
            return None;
        }
        if let Some(i) = ax.hit_point(&self.points, at.0, at.1, m) {
            return self.points.get(i).map(|p| (p.value, true));
        }
        (anywhere || ax.on_line(&self.points, at.0, at.1, m))
            .then(|| (points::value_at(&self.points, ax.t(at.0)), false))
    }

    /// **What the pointer reads over a curve standing on its own**: the point
    /// under it -- its number, its time and its value -- or the curve's value
    /// at the pointer's time, each against the range the field is drawn over,
    /// which is the rule an editor keeps the curve in; and the shape of the
    /// segment it starts or is over, with the curvature of a custom one.
    /// `None` off the field and off every point.
    fn readout(&self, at: (f64, f64), ax: &Axes, rate: f64, m: &Metrics) -> Option<String> {
        // A point on the field's edge is still under the pointer that grabs
        // it, so a point answers before the field is asked.
        let point = ax.hit_point(&self.points, at.0, at.1, m);
        if point.is_none() && !ax.body.contains(at.0, at.1) {
            return None;
        }
        let per_px = ax.view.len / rate / f64::from(ax.body.w.max(1.0));
        let (head, time, value, segment) = match point {
            Some(i) => {
                let p = self.points.get(i)?;
                let next = (i + 1 < self.points.len()).then_some(i);
                (format!("point {}  ", i + 1), p.time, p.value, next)
            }
            None => {
                let t = ax.t(at.0);
                (
                    "".into(),
                    t,
                    points::value_at(&self.points, t),
                    ax.hit_segment(&self.points, at.0),
                )
            }
        };
        let (lo, hi) = (f64::from(self.min), f64::from(self.max));
        let read = |v: f64| bpf::readout_by(self.warp.over(self.min, self.max), v, lo, hi);
        let shape = segment
            .and_then(|i| self.points.get(i))
            .map(|p| match p.shape {
                clausters_core::math::envshape::SHAPE_CURVE => format!("  curve {:+.2}", p.curve),
                shape => format!("  {}", clausters_core::math::envshape::shape_name(shape)),
            });
        Some(format!(
            "{head}{}  {} [{}, {}]{}",
            ruler::readout(time, rate, ruler::TimeUnit::Seconds, per_px),
            // as wide as the widest of its range, so the time beside it stands
            bpf::column_by(self.warp.over(self.min, self.max), f64::from(value), lo, hi),
            read(lo),
            read(hi),
            shape.unwrap_or_default(),
        ))
    }

    /// The points as the JSON string a set of them takes.
    fn points_value(&self) -> Value {
        Value::from(points::points_json(&self.points).to_string())
    }

    /// The edit-back payload: the `"points"` tag plus the flat `t v shape curve`
    /// list -- the envelope's own units, which is what its owner applies.
    fn points_event(&self) -> Events {
        let mut args = vec![OscType::String("points".into())];
        args.extend(points::points_args(&self.points));
        Events::message(args)
    }

    /// **Selects segment `index`** (or none) on a curve standing on its own,
    /// and the `"segment"` report of it when it changed -- `-1` for none. A
    /// body selects nothing: a clip's curve is its container's to address.
    fn select_segment(&mut self, index: Option<usize>) -> Option<Vec<OscType>> {
        if self.body || self.selected == index {
            return None;
        }
        self.selected = index;
        let at = index.map_or(-1, |i| i as i32);
        Some(vec![OscType::String("segment".into()), OscType::Int(at)])
    }
}

impl Element for Curve {
    fn kept(&self) -> &'static [&'static str] {
        &[]
    }

    fn value_prop(&self) -> Option<&'static str> {
        Some("points")
    }

    /// The shape of the segment under the pointer, and the removal of its
    /// point ([`menu`]).
    fn context_menu(
        &mut self,
        at: (f64, f64),
        input: &Input,
    ) -> Option<(Vec<crate::host::menu::Entry>, Events)> {
        self.own_menu(at, input)
    }

    fn command(
        &mut self,
        name: &str,
        _input: &mut crate::host::widget::element::KeyInput,
    ) -> Option<Events> {
        self.own_command(name)
    }

    /// Every break-point of it is one value, set and reported whole.
    fn control(&self) -> Option<Control> {
        Some(Control {
            value: self.points_value(),
            continuous: false,
        })
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "editable" => {
                let Some(on) = truthy(v) else { return false };
                self.editable = on;
                true
            }
            // The full breakpoint list replaces in one set -- the flat
            // `[t, v, shape, curve, ...]` array, or that array as a JSON string
            // (the `/gui_set` scalar carrier).
            "points" => match points::parse_points(v, self.min, self.max) {
                Some(p) if !p.is_empty() => {
                    self.state(p);
                    true
                }
                _ => false,
            },
            "min" => set_f(&mut self.min, v),
            "max" => set_f(&mut self.max, v),
            "duration" => set_f64(&mut self.duration, v),
            "exp" => truthy(v).map(|b| self.warp = ratios(b)).is_some(),
            "warp" => v
                .as_str()
                .map(|name| self.warp = Warp::from_name(name))
                .is_some(),
            "steps" => step_count(v).map(|n| self.steps = n).is_some(),
            "label" => set_label(&mut self.label, v),
            // The selected segment, by the point that starts it; a negative
            // index, or one past the last segment, is none.
            "segment" => {
                let Some(i) = v.as_f64() else { return false };
                self.selected =
                    (i >= 0.0 && (i as usize) + 1 < self.points.len()).then_some(i as usize);
                true
            }
            _ => false,
        }
    }

    fn set_body(&mut self) {
        self.body = true;
    }

    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        let ax = self.axes(ctx.rect, ctx.indent, ctx.metrics, ctx.time);
        // The field and whatever names it are the *view's*: a body is drawn
        // against the container's axes, inside a rectangle the container drew.
        if !self.body {
            let (mesh, m, theme) = d.parts();
            if let Some(text) = &self.label {
                font::text(
                    mesh,
                    text,
                    ctx.rect.x + m.pad,
                    ctx.rect.y + m.pad,
                    m.text_scale,
                    theme.text,
                );
            }
            if ax.body.w <= 0.0 || ax.body.h <= 0.0 {
                return;
            }
            mesh.rect(ax.body, theme.field);
            mesh.border(ax.body, m.divider_w, theme.accent);
            self.draw_rulers(d, ctx);
        }
        // What a bend would take: the segment being held, or the one under the
        // pointer when nothing is. Only where the curve can be edited at all --
        // an affordance over a read-only body would announce a gesture that is
        // about to be refused -- and only while this curve is the **active edit
        // layer** of whatever placed it. That is the defect this closes: inside
        // a clip the segment used to light up whether or not the curve was the
        // layer in hand, and a press there moved the clip, which is exactly the
        // promise a lit affordance must not make. Active, the bend *is* the
        // gesture, so the mark and the press agree again.
        let lit = if !self.editable || !self.active(ctx.time) {
            None
        } else {
            match self.grab {
                Some(Grab::Segment { .. }) => self
                    .hold
                    .at(&self.points)
                    .and_then(|held| held.first().map(|(i, _)| *i)),
                Some(Grab::Top(_)) => Some(1),
                Some(Grab::Point(_)) => None,
                None => ctx
                    .world
                    .cursor
                    .filter(|(x, y)| ax.body.contains(*x, *y))
                    .and_then(|(x, _)| ax.hit_segment(&self.points, x)),
            }
        };
        bpf::draw_marked(d, &ax, &self.points, lit, self.selected, &|i| {
            self.is_handle(i)
        });
        if self.body && ctx.time.is_some_and(|t| t.rules_y) {
            self.draw_gutter(d, ctx, &ax);
        }
    }

    /// A curve standing on its own reads what is under the pointer.
    fn hover_readout(&self) -> bool {
        !self.body
    }

    /// **What is under the pointer, said** ([`Self::readout`]): on hover
    /// and while editing alike, since a point being dragged is under the
    /// pointer that drags it. A body says it where it rules the vertical,
    /// the body in hand.
    fn reading(&self, ctx: &Ctx) -> Option<String> {
        if self.body && !ctx.time.is_some_and(|t| t.rules_y) {
            return None;
        }
        let at = ctx.world.cursor?;
        let ax = self.axes(ctx.rect, ctx.indent, ctx.metrics, ctx.time);
        self.readout(at, &ax, self.rate(ctx.world.sample_rate), ctx.metrics)
    }

    fn info(&self) -> Vec<(String, Value)> {
        // The list as the JSON string `/gui_set points` already accepts: a
        // query gives back exactly what a set would take.
        vec![
            ("points".into(), self.points_value()),
            (
                "segment".into(),
                Value::from(self.selected.map_or(-1, |i| i as i64)),
            ),
        ]
    }

    fn body_role(&self) -> Option<BodyRole> {
        Some(BodyRole::Curve)
    }

    /// A clip's body: the line over the clip's own axis, with none of the
    /// chrome [`draw`](Self::draw) paints when it stands on its own -- no label,
    /// no field, no border, because the clip drew those.
    ///
    /// **This existing is the whole of it.** `Element::draw_body` defaults to
    /// drawing nothing, and a curve went without it: a clip carrying `points`
    /// built its body, placed it and collected it for the pass, and the pass
    /// called a method that did nothing -- so an automation lane was an empty
    /// rectangle in every client, native and browser alike. What hid it is that
    /// the tests drove `draw` with a `TimeSpace`, which is the *standalone*
    /// door taking the body-shaped branch, and the two doors are only the same
    /// when something connects them. `a_clip_body_draws_the_line` is the test
    /// that goes through this one.
    ///
    /// The lit segment is not drawn here: what a bend would take is read off
    /// the cursor, and a body is handed no world to read it from.
    fn draw_body(&self, d: &mut Draw, rect: Rect, time: &TimeSpace) {
        let ax = {
            let (_mesh, m, _theme) = d.parts();
            self.axes(rect, 0.0, m, Some(*time))
        };
        bpf::draw_marked(d, &ax, &self.points, None, None, &|i| self.is_handle(i));
    }

    /// **A curve's own contents are its break-points and the segments between
    /// them** -- the line, not the field it is drawn over. Everything else in
    /// the rectangle is the container's, which is how an automation drawn
    /// across a whole clip still leaves the clip draggable.
    ///
    /// A read-only curve answers `false`, the same as empty space: the press
    /// falls through to the clip instead of being consumed by a refusal.
    fn layer_hit(&self, at: (f64, f64), input: &Input) -> bool {
        if !self.editable {
            return false;
        }
        let ax = self.axes(input.rect, input.indent, input.metrics, input.time);
        if self.trapezoid {
            return self.grab_point(&ax, at, input.metrics).is_some()
                || self.grab_segment(&ax, at, input.metrics).is_some();
        }
        ax.body.contains(at.0, at.1)
            && (ax
                .hit_point(&self.points, at.0, at.1, input.metrics)
                .is_some()
                || ax.on_line(&self.points, at.0, at.1, input.metrics))
    }

    /// **A break-point moves in both directions**, a segment in hand bends
    /// up and down, and Ctrl off a point adds one where it lands; nothing of
    /// the curve's elsewhere, where the press goes back to the container.
    fn pointer(&self, at: (f64, f64), input: &Input) -> Option<Pointer> {
        // a press is refused, and taken
        if !self.editable {
            return Some(Pointer::Default);
        }
        let ax = self.axes(input.rect, input.indent, input.metrics, input.time);
        let point = self.grab_point(&ax, at, input.metrics);
        if input.mods.ctrl {
            // a trapezoid has its four points and no more
            return (!self.trapezoid).then_some(if point.is_some() {
                Pointer::Default
            } else {
                Pointer::Crosshair
            });
        }
        if point.is_some() {
            return Some(Pointer::Move);
        }
        ((self.trapezoid || self.active(input.time))
            && self.grab_segment(&ax, at, input.metrics).is_some())
        .then_some(Pointer::NsResize)
    }

    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        if !self.editable {
            // Consumed and said out loud, like the roll's: a curve drawn from
            // samples this editor cannot write is not a dead widget.
            return Claim::Take(Take {
                events: Events::refused("points", "this curve is read-only here"),
                ..Take::default()
            });
        }
        let ax = self.axes(input.rect, input.indent, input.metrics, input.time);
        let hit = self.grab_point(&ax, at, input.metrics);
        // A trapezoid has its four points and no more: Ctrl adds and removes
        // nothing on one, and the press goes back to the box.
        if input.mods.ctrl && self.trapezoid {
            return Claim::Decline;
        }
        // Ctrl+click on a point removes it; elsewhere it adds one at the cursor
        // (which then drags until release).
        if input.mods.ctrl {
            match hit {
                Some(i) if self.remove_point(i) => {}
                Some(_) => {
                    return Claim::events(Events::refused("points", "a curve keeps two points"));
                }
                None => {
                    let added = ax.add_point(&mut self.points, at.0, at.1);
                    self.stepped();
                    self.grab = Some(Grab::Point(self.grip(&ax, at, added)));
                    self.hold.take(&self.points, &[]);
                    self.hold.make(&self.points, added);
                }
            }
            // A point added or removed renumbers the segments after it, so
            // the one selected is no longer the one it was.
            let events = self.points_event();
            return Claim::events(match self.select_segment(None) {
                Some(cleared) => events.and(cleared),
                None => events,
            });
        }
        if let Some(i) = hit {
            self.grab = Some(Grab::Point(self.grip(&ax, at, i)));
            self.hold.take(&self.points, &[i]);
            return match self.select_segment(None) {
                Some(cleared) => Claim::events(Events::message(cleared)),
                None => Claim::take(),
            };
        }
        // Bending a **segment** is the gesture of whoever holds the layer.
        // Standing on its own the whole field is the element's; inside a
        // container it is the element's while this curve is the **active**
        // layer -- which is what selecting the curve means, and what the lit
        // segment says is on offer. Inactive, the rectangle means the
        // container's own drag (moving a clip, resizing it), so the press goes
        // back to it.
        // A trapezoid's sloped sides are small and always its own, so they
        // take a press whether or not the layer is the active one.
        if (self.trapezoid || (self.active(input.time) && self.steps == 0))
            && let Some(index) = self.grab_segment(&ax, at, input.metrics)
        {
            // **A trapezoid's top is the region's level**, raised and lowered
            // whole: its corners keep their instants.
            if self.trapezoid && index == 1 {
                self.grab = Some(Grab::Top(self.grip(&ax, at, 1)));
                self.hold.take(&self.points, &[1, 2]);
                return Claim::take();
            }
            self.grab = Some(Grab::Segment { press_y: at.1 });
            self.hold.take(&self.points, &[index]);
            // **A press on a segment selects it**, and the bend is the same
            // press held and moved.
            return match self.select_segment(Some(index)) {
                Some(chosen) => Claim::events(Events::message(chosen)),
                None => Claim::take(),
            };
        }
        // Nothing of this element's: the press goes back to the chain, where a
        // container's own plan (a clip's move, a plane's pan) is waiting.
        Claim::Decline
    }

    /// The curve follows the hand; **the edit leaves on release**.
    ///
    /// One gesture is one edit -- the rule `Drag::Draw` and `Drag::Sample`
    /// already state at their own release, and the one this never had. A value
    /// per frame is a document edit per frame: a hundred entries in the history
    /// for one bend, and a hundred round trips whose acknowledgements the next
    /// frame outruns, so every frame after the first names a version its owner
    /// has moved past and comes back refused. The picture is then snapped to the
    /// answer of the first frame, over and over -- a curve trembling under the
    /// hand editing it.
    fn drag(&mut self, at: (f64, f64), input: &Input) -> Events {
        let ax = self.axes(input.rect, input.indent, input.metrics, input.time);
        if let Some(drawn) = self.strokes.drag(&ax, at) {
            self.points = drawn;
            self.stepped();
            return Events::none();
        }
        let Some(grab) = self.grab else {
            return Events::none();
        };
        let held: Vec<(usize, BpfPoint)> = match self.hold.at(&self.points) {
            Some(held) => held.into_iter().map(|(i, from)| (i, *from)).collect(),
            None => {
                self.grab = None;
                return if self.hold.lost() {
                    Events::refused("points", "the point in the hand is no longer there")
                } else {
                    Events::none()
                };
            }
        };
        let Some(&(index, from)) = held.first() else {
            return Events::none();
        };
        match grab {
            Grab::Point(grip) => {
                let (x, y) = grip.to(at);
                let time = x.map_or(from.time, |x| ax.placed(x));
                if self.trapezoid {
                    self.move_corner(index, time);
                } else {
                    let value = y.map_or(from.value, |y| ax.value(y));
                    points::place_point(&mut self.points, index, time, value, ax.dom);
                    self.stepped();
                }
            }
            Grab::Top(grip) => {
                let value = grip
                    .to(at)
                    .1
                    .map_or(from.value, |y| ax.value(y).clamp(self.min, self.max));
                for corner in [1, 2] {
                    if let Some(point) = self.points.get_mut(corner) {
                        point.value = value;
                    }
                }
            }
            Grab::Segment { press_y } => {
                let dy_frac = (press_y - at.1) / ax.body.h.max(1.0) as f64;
                points::bend_curve(&mut self.points, index, dy_frac, &from);
            }
        }
        let places: Vec<usize> = held.iter().map(|(i, _)| *i).collect();
        self.hold.follow(&self.points, &places);
        Events::none()
    }

    fn release(&mut self, _at: (f64, f64), _inside: bool, input: &Input) -> Events {
        if self.strokes.is_held() {
            let ax = self.axes(input.rect, input.indent, input.metrics, input.time);
            match self.strokes.release(&ax) {
                Released::Nothing => return Events::none(),
                Released::Drew => {}
                // the pencil's click is a point, where there is none
                Released::Click((time, value)) => {
                    let at = (f64::from(ax.x(time)), f64::from(ax.y(value)));
                    if ax
                        .hit_point(&self.points, at.0, at.1, input.metrics)
                        .is_some()
                    {
                        return Events::none();
                    }
                    let added = points::insert_point(&mut self.points, time, value);
                    self.stepped();
                    self.hold.make(&self.points, added);
                    self.hold.let_go(true);
                }
            }
            return self.points_event();
        }
        // What the drag amounts to, once -- see `drag`.
        let held = self.grab.take().is_some();
        if self.hold.lost() {
            return Events::refused("points", "the point in the hand is no longer there");
        }
        let moved = held && self.hold.moved();
        self.hold.let_go(moved);
        if moved {
            self.points_event()
        } else {
            Events::none()
        }
    }

    fn answered(&mut self) {
        self.hold.answered();
        self.strokes.answered();
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }

    fn on_axis(&self) -> Option<&dyn OnAxis> {
        Some(self)
    }

    fn on_axis_mut(&mut self) -> Option<&mut dyn OnAxis> {
        Some(self)
    }
}

impl OnAxis for Curve {
    fn editor(&self) -> Option<&EditorProps> {
        Some(&self.editor)
    }

    fn editor_mut(&mut self) -> Option<&mut EditorProps> {
        Some(&mut self.editor)
    }

    /// How far this curve's own content reaches, so a ruler stacked with it
    /// rules the span the picture actually covers. It is what makes the axis
    /// **shared**: without it a window holding only a curve has no extent at
    /// all, and a `timeruler` over it would label one sample.
    fn content_span(&self) -> Option<f64> {
        Some(points::domain(&self.points, self.duration))
    }

    /// The wish, from the props alone: the ruler role's own width, whatever
    /// its labels -- they shrink to fit it.
    fn gutter(&self, m: &Metrics) -> f32 {
        if !self.editor.y_strip() {
            0.0
        } else {
            m.ruler_w
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_gui_draw::metrics::Metrics;

    use crate::host::widget::element::{Mods, TimeSpace};

    use crate::viewport::View;

    /// The point the hand has, where it is now.
    fn held(c: &Curve) -> Option<usize> {
        Some(c.hold.at(&c.points)?.first()?.0)
    }

    fn props(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).unwrap()
    }

    fn input<'a>(m: &'a Metrics, rect: Rect, time: Option<TimeSpace>) -> Input<'a> {
        Input {
            metrics: m,
            indent: 0.0,
            rect,
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 300.0),
            clicks: 1,
            time,
            header: None,
        }
    }

    /// A ramp with no label, so its field is the whole rect inset by the pad --
    /// the geometry both placements are compared against.
    fn ramp() -> Curve {
        from_props(&props(
            r#"{"min":0.0,"max":1.0,"duration":100.0,
                "points":[0.0,0.0,1,0.0,100.0,1.0,1,0.0]}"#,
        ))
    }

    /// **The readout names the point under the pointer**, its value against
    /// the range the field is drawn over and the shape of the segment it
    /// starts; between points it reads the curve where the pointer is.
    #[test]
    fn the_readout_reads_a_point_against_its_range_and_its_segment() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 400.0, 200.0);
        let c = from_props(&props(
            r#"{"min":0.0,"max":1.0,"duration":2.0,"sample_rate":1.0,
                "points":[0.0,0.0,2,0.0, 1.0,0.5,5,-4.0, 2.0,0.0,1,0.0]}"#,
        ));
        let ax = c.axes(rect, 0.0, &m, None);
        let on = |t: f64, v: f32| (f64::from(ax.x(t)), f64::from(ax.y(v)));
        let point = c
            .readout(on(1.0, 0.5), &ax, 1.0, &m)
            .expect("over the field");
        assert!(point.starts_with("point 2  "), "{point}");
        assert!(point.contains("0.50 [0.00, 1.00]"), "{point}");
        assert!(point.ends_with("curve -4.00"), "{point}");
        let between = c
            .readout(on(0.5, 0.9), &ax, 1.0, &m)
            .expect("over the field");
        assert!(!between.starts_with("point"), "{between}");
        assert!(
            between.ends_with("  exp"),
            "the segment under it: {between}"
        );
        let last = c
            .readout(on(2.0, 0.0), &ax, 1.0, &m)
            .expect("over the field");
        assert!(
            last.ends_with("[0.00, 1.00]"),
            "the last point starts no segment: {last}"
        );
        assert_eq!(c.readout((-5.0, -5.0), &ax, 1.0, &m), None);
    }

    #[test]
    fn props_parse_and_default() {
        let c = ramp();
        assert_eq!((c.min, c.max, c.duration), (0.0, 1.0, 100.0));
        assert_eq!(c.points.len(), 2);

        // No points at all is the default two-point envelope, so the widget is
        // editable from the moment it exists.
        let c = from_props(&props("{}"));
        assert_eq!(c.points.len(), 2);
        // An inverted range is read as a range, not as a mistake.
        let c = from_props(&props(r#"{"min":1.0,"max":-1.0}"#));
        assert_eq!((c.min, c.max), (-1.0, 1.0));
    }

    /// The whole point of the port: **one** element, mapped through whichever
    /// axis it was given. The same press lands on the same breakpoint standing
    /// alone and as a clip's body, because both go through `axes`.
    #[test]
    fn a_press_grabs_the_same_point_on_its_own_axis_and_on_a_container_s() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 100.0 + 2.0 * m.pad, 100.0 + 2.0 * m.pad);
        // Standing alone: the field is the rect inset by the pad, and the
        // domain spans it, so t=100 is the field's right edge.
        let mut c = ramp();
        let field = controls::body_rect(rect, false, &m);
        let at = (field.x as f64 + field.w as f64, field.y as f64);
        assert!(matches!(
            c.press(at, &input(&m, rect, None)),
            Claim::Take(_)
        ));
        assert!(matches!(c.grab, Some(Grab::Point(_))) && held(&c) == Some(1));

        // As a body: the container's rectangle *is* the field, and the window
        // it hands down is what maps time to pixels -- here the second half of
        // the clip, so the same last point sits at the same right edge.
        let mut c = ramp();
        let time = Some(TimeSpace::of(
            View {
                start: 50.0,
                len: 50.0,
            },
            100.0,
        ));
        // the last point sits at the field's right edge, a point's radius
        // below its top, where the range is laid
        let ax = c.axes(rect, 0.0, &m, time);
        assert_eq!(ax.x(100.0), ax.body.x + ax.body.w);
        let at = (rect.w as f64, f64::from(ax.y(1.0)));
        assert!(matches!(
            c.press(at, &input(&m, rect, time)),
            Claim::Take(_)
        ));
        assert!(matches!(c.grab, Some(Grab::Point(_))) && held(&c) == Some(1));
    }

    /// **A point at either end of the range is drawn whole**: the range is
    /// laid a point's radius in from the field's top and bottom, so a fresh
    /// gain envelope, unity at both ends, does not sit in the field's top
    /// corners cut by its edge. Pressed where it is drawn, the point is
    /// grabbed, and the value read back there is the end of the range.
    #[test]
    fn the_ends_of_the_range_are_drawn_whole() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 120.0, 120.0);
        let mut c = ramp();
        let time = Some(TimeSpace::of(
            View {
                start: 0.0,
                len: 100.0,
            },
            100.0,
        ));
        let ax = c.axes(rect, 0.0, &m, time);
        let r = m.point_radius;
        assert_eq!(ax.y(1.0), ax.body.y + r, "the top point below the edge");
        assert_eq!(ax.y(0.0), ax.body.y + ax.body.h - r, "the bottom one above");
        assert_eq!(ax.value(f64::from(ax.y(1.0))), 1.0);
        assert_eq!(
            ax.value(f64::from(ax.body.y)),
            1.0,
            "the pad reads as the end"
        );
        let at = (f64::from(ax.x(100.0)), f64::from(ax.y(1.0)));
        assert!(matches!(
            c.press(at, &input(&m, rect, time)),
            Claim::Take(_)
        ));
        assert!(matches!(c.grab, Some(Grab::Point(_))) && held(&c) == Some(1));
    }

    /// A drag reports the whole list in the envelope's own units -- the owner's
    /// terms, never a pixel delta -- and the release adds nothing to it.
    #[test]
    fn a_point_drag_reports_the_edited_list() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 120.0, 120.0);
        let mut c = ramp();
        let field = controls::body_rect(rect, false, &m);
        c.press(
            (field.x as f64, field.y as f64 + field.h as f64),
            &input(&m, rect, None),
        );
        assert!(matches!(c.grab, Some(Grab::Point(_))) && held(&c) == Some(0));

        // Dragging point 0 to the top of the field takes it to the range top;
        // its time cannot pass its neighbour. The curve follows the hand and
        // says nothing: one gesture is one edit.
        let events = c.drag(
            (field.x as f64 + field.w as f64, field.y as f64),
            &input(&m, rect, None),
        );
        assert_eq!(c.points[0].value, 1.0);
        assert_eq!(c.points[0].time, 100.0, "clamped monotonic to point 1");
        assert!(events.is_empty(), "a frame of a drag is not an edit");

        // The release is the edit, and it carries the whole list.
        let msgs = c
            .release((0.0, 0.0), true, &input(&m, rect, None))
            .into_messages();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0][0], OscType::String("points".into()));
        assert_eq!(msgs[0].len(), 1 + 4 * 2, "the tag plus a quad per point");
        assert!(c.grab.is_none());
    }

    /// **A trapezoid moves the corners of its top in time only**, and takes
    /// nothing else: its ends cannot be grabbed and Ctrl adds and removes no
    /// point -- while a sloped side is bent like any segment, and its flat top
    /// is raised and lowered whole, the region's level.
    #[test]
    fn a_trapezoid_moves_its_top_corners_in_time_only() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 120.0, 120.0);
        let fresh = || {
            from_props(&props(
                r#"{"min":0.0,"max":1.0,"duration":100.0,"trapezoid":true,
                    "points":[0.0,0.0,4,0.0, 20.0,1.0,1,0.0, 80.0,1.0,4,0.0, 100.0,0.0,1,0.0]}"#,
            ))
        };
        let field = controls::body_rect(rect, false, &m);
        let x = |t: f64| field.x as f64 + t / 100.0 * field.w as f64;
        let (top, bottom) = (field.y as f64, (field.y + field.h) as f64);

        // The fade in's corner, dragged right and down: only its time moves,
        // and not past the other corner.
        let mut c = fresh();
        c.press((x(20.0), top), &input(&m, rect, None));
        assert!(matches!(c.grab, Some(Grab::Point(_))) && held(&c) == Some(1));
        c.drag((x(95.0), bottom), &input(&m, rect, None));
        assert_eq!((c.points[1].time, c.points[1].value), (80.0, 1.0));
        assert_eq!(
            c.release((0.0, 0.0), true, &input(&m, rect, None))
                .into_messages()
                .len(),
            1
        );

        // An end is not a handle -- a press there is on the sloped side, and
        // the end stays where it is -- and Ctrl is no edit.
        let mut c = fresh();
        c.press((x(0.0), bottom), &input(&m, rect, None));
        assert!(!matches!(c.grab, Some(Grab::Point(_))));
        c.drag((x(50.0), top), &input(&m, rect, None));
        assert_eq!((c.points[0].time, c.points[0].value), (0.0, 0.0));
        let mut c = fresh();
        let mut ctrl = input(&m, rect, None);
        ctrl.mods.ctrl = true;
        assert!(matches!(c.press((x(20.0), top), &ctrl), Claim::Decline));
        assert_eq!(c.points.len(), 4);

        // A sloped side bends, as any segment does.
        // Half way through an equal-power rise is sin(pi/4) of full level.
        let mid = bottom - std::f64::consts::FRAC_PI_4.sin() * (bottom - top);
        assert!(c.layer_hit((x(10.0), mid), &input(&m, rect, None)));
        c.press((x(10.0), mid), &input(&m, rect, None));
        assert!(matches!(c.grab, Some(Grab::Segment { .. })) && held(&c) == Some(0));

        // The flat top is the level: dragged down half way, both corners go
        // to half, at the instants they had, and the release is one report.
        let mut c = fresh();
        let level = f64::from(c.axes(rect, 0.0, &m, None).y(1.0));
        c.press((x(50.0), level), &input(&m, rect, None));
        assert!(matches!(c.grab, Some(Grab::Top(_))));
        c.drag((x(70.0), (top + bottom) / 2.0), &input(&m, rect, None));
        let corners: Vec<(f64, f32)> = c.points[1..3].iter().map(|p| (p.time, p.value)).collect();
        assert_eq!(corners, [(20.0, 0.5), (80.0, 0.5)]);
        c.drag((x(70.0), top - 50.0), &input(&m, rect, None));
        assert_eq!(c.points[1].value, 1.0, "no higher than the layer's top");
        c.drag((x(70.0), (top + bottom) / 2.0), &input(&m, rect, None));
        let said = c.release((0.0, 0.0), true, &input(&m, rect, None));
        assert_eq!(said.into_messages().len(), 1);
    }

    /// **A drag that changes nothing is no edit**: a point pressed off its
    /// center and let go in place stands where it was, and so does a segment
    /// dragged along itself, shape and all. One that moves keeps its distance
    /// from the pointer, and along the axis the pointer did not move in it
    /// does not move at all.
    #[test]
    fn a_drag_that_changes_nothing_is_no_edit() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 120.0, 120.0);
        let inp = input(&m, rect, None);
        let mut c = from_props(&props(
            r#"{"min":0.0,"max":1.0,"duration":100.0,
                "points":[0.0,0.25,1,0.0, 50.3,0.7,1,0.0, 100.0,0.25,1,0.0]}"#,
        ));
        let was = c.points.clone();
        let ax = c.axes(rect, 0.0, &m, None);
        let at = |t: f64, v: f32| (f64::from(ax.x(t)), f64::from(ax.y(v)));
        let point = at(50.3, 0.7);
        let press = (point.0 + 3.0, point.1 - 2.0);
        c.press(press, &inp);
        c.drag(press, &inp);
        assert!(c.release(press, true, &inp).into_messages().is_empty());
        assert_eq!(c.points, was);

        c.press(press, &inp);
        c.drag((press.0, press.1 + 10.0), &inp);
        assert_eq!(c.release(press, true, &inp).into_messages().len(), 1);
        assert_eq!(c.points[1].time, was[1].time);
        let y = f64::from(ax.y(c.points[1].value));
        assert!((y - (point.1 + 10.0)).abs() < 0.01, "{y}");

        let was = c.points.clone();
        let line = at(25.0, points::value_at(&c.points, 25.0));
        let segment = |c: &mut Curve, to: (f64, f64)| {
            c.press(line, &inp);
            assert!(matches!(c.grab, Some(Grab::Segment { .. })));
            c.drag((to.0, to.1 - 9.0), &inp);
            c.drag(to, &inp);
            let mut said = c.release(to, true, &inp).into_messages();
            said.retain(|args| args[0] == OscType::String("points".into()));
            said
        };
        assert!(segment(&mut c, (line.0 + 20.0, line.1)).is_empty());
        assert_eq!(c.points, was, "bent and brought back");
        assert_eq!(segment(&mut c, (line.0, line.1 - 9.0)).len(), 1);
    }

    /// **A trapezoid marks only its top's corners**: its ends are where the
    /// box is silent and no hand takes them, so they are not drawn as
    /// handles -- one disc less at each end than the same points as a curve.
    #[test]
    fn a_trapezoid_marks_only_the_corners_of_its_top() {
        use clausters_gui_draw::paint::Mesh;
        use clausters_gui_draw::theme::Theme;
        let m = Metrics::default();
        let theme = Theme::default();
        let points = r#""points":[0.0,0.0,1,0.0, 20.0,1.0,1,0.0, 80.0,1.0,1,0.0, 100.0,0.0,1,0.0]"#;
        let drawn = |trapezoid: bool| {
            let c = body(&props(&format!(
                r#"{{"min":0.0,"max":1.0,"duration":100.0,"trapezoid":{trapezoid},{points}}}"#
            )));
            let mut mesh = Mesh::new();
            let time = TimeSpace::of(
                View {
                    start: 0.0,
                    len: 100.0,
                },
                100.0,
            );
            c.draw_body(
                &mut Draw::new(&mut mesh, &m, &theme),
                Rect::new(0.0, 0.0, 200.0, 100.0),
                &time,
            );
            mesh.vertex_count()
        };
        let (curve, trapezoid) = (drawn(false), drawn(true));
        assert!(trapezoid < curve, "two discs fewer: {curve} -> {trapezoid}");
        assert_eq!((curve - trapezoid) % 2, 0, "one disc at each end");
    }

    /// Ctrl adds a point where there is none and removes the one under the
    /// cursor, reporting the list either way.
    #[test]
    fn ctrl_adds_and_removes_a_point() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 120.0, 120.0);
        let field = controls::body_rect(rect, false, &m);
        let mid = (
            field.x as f64 + field.w as f64 * 0.5,
            field.y as f64 + field.h as f64 * 0.5,
        );

        let mut c = ramp();

        let mut ctrl = input(&m, rect, None);
        ctrl.mods = Mods {
            ctrl: true,
            ..Mods::default()
        };
        assert!(matches!(c.press(mid, &ctrl), Claim::Take(_)));
        assert_eq!(c.points.len(), 3, "added under the cursor");
        assert!(matches!(c.grab, Some(Grab::Point(_))) && held(&c) == Some(1));

        // ...and Ctrl on the point it just added takes it away again.
        c.grab = None;
        let on_point = (c.points[1].time, 0.0);
        let ax = c.axes(rect, 0.0, &m, None);
        assert!(matches!(
            c.press(
                (ax.x(on_point.0) as f64, ax.y(c.points[1].value) as f64),
                &ctrl
            ),
            Claim::Take(_)
        ));
        assert_eq!(c.points.len(), 2);
    }

    /// **A curve that only steps** lands every point on an end of its range
    /// and holds each segment: a point added between the two is a step.
    #[test]
    fn a_stepped_curve_holds_and_lands_on_its_ends() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 120.0, 120.0);
        let field = controls::body_rect(rect, false, &m);
        let mut c = ramp();
        c.steps = 1;
        let mut ctrl = input(&m, rect, None);
        ctrl.mods = Mods {
            ctrl: true,
            ..Mods::default()
        };
        // A little above the middle, which is on.
        let at = (
            field.x as f64 + field.w as f64 * 0.5,
            field.y as f64 + field.h as f64 * 0.4,
        );
        assert!(matches!(c.press(at, &ctrl), Claim::Take(_)));
        assert_eq!(c.points.len(), 3);
        assert_eq!(c.points[1].value, c.max, "on");
        assert!(
            c.points
                .iter()
                .all(|p| p.shape == clausters_core::math::envshape::SHAPE_HOLD)
        );
        // a list of four lands on the nearest of its own
        let mut list = ramp();
        list.steps = 3;
        list.points[1].value = list.min + 0.6 * (list.max - list.min);
        list.stepped();
        let third = (list.max - list.min) / 3.0;
        assert!((list.points[1].value - (list.min + 2.0 * third)).abs() < 1e-5);
    }

    /// **The menu over a curve shapes the segment there**: over its line the
    /// one it is on, over its last point the one that ends at it, each marked
    /// with the shape it has, and the shape chosen is reported as an edit. A
    /// shape its values have no ratio for is not offered, a point adds its
    /// removal, and off the line there is no menu, nor on a curve that steps.
    #[test]
    fn the_menu_over_a_curve_shapes_its_segment() {
        use clausters_core::math::envshape::{SHAPE_EXPONENTIAL, SHAPE_LINEAR, SHAPE_SINE};
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 120.0, 120.0);
        let inp = input(&m, rect, None);
        let mut c = ramp();
        (c.points[0].shape, c.points[0].curve) = (SHAPE_LINEAR, 0.0);
        let ax = c.axes(rect, 0.0, &m, None);
        let on = |c: &Curve, t: f64| {
            let y = ax.y(points::value_at(&c.points, t));
            (f64::from(ax.x(t)), f64::from(y))
        };
        let middle = c.points[1].time / 2.0;
        let (menu, _) = c.context_menu(on(&c, middle), &inp).expect("on the line");
        let shape = |s: i32| format!("point_shape::0:{s}");
        let find = |menu: &[crate::host::menu::Entry], s: i32| {
            let verb = Some(shape(s));
            menu.iter()
                .find(|e| e.verb == verb)
                .cloned()
                .expect("offered")
        };
        assert!(find(&menu, SHAPE_LINEAR).marked() && !find(&menu, SHAPE_SINE).marked());
        assert_eq!(
            find(&menu, SHAPE_EXPONENTIAL).enabled,
            c.points[0].value * c.points[1].value > 0.0
        );
        assert_eq!(c.selected, Some(0), "the segment it is over");
        let told = c.own_command(&shape(SHAPE_SINE)).expect("its own");
        assert_eq!(told.into_messages().len(), 1, "one edit");
        assert_eq!(c.points[0].shape, SHAPE_SINE);
        let again = c.own_command(&shape(SHAPE_SINE)).expect("its own");
        assert!(again.into_messages().is_empty(), "nothing changed");

        let (menu, _) = c
            .context_menu(on(&c, c.points[1].time), &inp)
            .expect("on the point");
        assert_eq!(menu[0].verb.as_deref(), Some("point_remove::1"));
        assert!(find(&menu, SHAPE_SINE).marked(), "the one that ends there");
        let off = on(&c, middle);
        assert!(c.context_menu((off.0, off.1 + 40.0), &inp).is_none());
        c.steps = 1;
        assert!(c.context_menu(on(&c, middle), &inp).is_none());
    }

    /// A segment drag bends it, measured from the press.
    #[test]
    fn a_segment_drag_bends_it() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 120.0, 120.0);
        let mut c = ramp();
        let field = controls::body_rect(rect, false, &m);
        let x = field.x as f64 + field.w as f64 * 0.5;
        assert!(matches!(
            c.press(
                (x, field.y as f64 + field.h as f64 * 0.5),
                &input(&m, rect, None)
            ),
            Claim::Take(_)
        ));
        assert!(matches!(c.grab, Some(Grab::Segment { .. })) && held(&c) == Some(0));
        let before = points::value_at(&c.points, 50.0);
        c.drag((x, field.y as f64), &input(&m, rect, None));
        assert!(points::value_at(&c.points, 50.0) > before, "bent upward");
    }

    /// **A press on a segment selects it**, reported as `"segment"`; a press
    /// on a point lets it go, and the prop sets it back. While the press is
    /// held the readout is not drawn: the hand is editing.
    #[test]
    fn a_press_selects_a_segment_and_a_point_lets_it_go() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 120.0, 120.0);
        let mut c = ramp();
        let field = controls::body_rect(rect, false, &m);
        let mid = (
            field.x as f64 + field.w as f64 * 0.5,
            field.y as f64 + field.h as f64 * 0.5,
        );
        let Claim::Take(take) = c.press(mid, &input(&m, rect, None)) else {
            panic!("the segment's press");
        };
        let msgs = take.events.into_messages();
        assert_eq!(
            msgs[0],
            vec![OscType::String("segment".into()), OscType::Int(0)]
        );
        assert_eq!(c.selected, Some(0));
        assert!(
            c.release(mid, true, &input(&m, rect, None)).is_empty(),
            "a press that moved nothing is no edit"
        );
        let corner = (field.x as f64, field.y as f64 + field.h as f64);
        let Claim::Take(take) = c.press(corner, &input(&m, rect, None)) else {
            panic!("the point's press");
        };
        assert_eq!(
            take.events.into_messages()[0],
            vec![OscType::String("segment".into()), OscType::Int(-1)]
        );
        assert_eq!(c.selected, None);
        assert!(c.set("segment", &serde_json::json!(0)));
        assert_eq!(c.selected, Some(0));
        assert!(c.set("segment", &serde_json::json!(1)));
        assert_eq!(c.selected, None, "past the last segment is none");
    }

    /// **A bend is where the pointer is, not where it has been.** The
    /// incremental form -- each step measured from the last -- drifts twice
    /// over: the clamp eats the motion spent past the limit, so coming back
    /// leaves the bend short by however far it went, and a pointer that has
    /// left the element keeps accumulating whatever motion still arrives, so
    /// the shape falls out of phase with the hand. Both were reported as one
    /// symptom: "al salir el cursor del area sigue sumando, se pierde el offset
    /// original y se desfasa el cursor del movimiento".
    #[test]
    fn a_bend_is_absolute_against_the_press() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 120.0, 120.0);
        let field = controls::body_rect(rect, false, &m);
        let x = field.x as f64 + field.w as f64 * 0.5;
        let mid = field.y as f64 + field.h as f64 * 0.5;
        let at = |dy: f64| (x, mid - dy);

        let mut c = ramp();
        c.press(at(0.0), &input(&m, rect, None));
        assert!(matches!(c.grab, Some(Grab::Segment { .. })) && held(&c) == Some(0));
        c.drag(at(20.0), &input(&m, rect, None));
        let twenty = c.points[0].curve;

        // Far past the field -- and past the clamp -- and back to the same
        // twenty pixels: the same bend, because the same cursor position has
        // one answer.
        for dy in [400.0, 4000.0, -4000.0, 20.0] {
            c.drag(at(dy), &input(&m, rect, None));
        }
        assert_eq!(
            c.points[0].curve, twenty,
            "the excursion left no offset behind"
        );

        // And back to the press: no bend at all, which is what "in phase with
        // the hand" means at the one position where it can be checked exactly.
        c.drag(at(0.0), &input(&m, rect, None));
        assert_eq!(c.points[0].curve, 0.0);
    }

    /// **The points stated in the middle of a drag**: the one in the hand is where
    /// the hand has it and the rest as stated, with one more before it; the
    /// segment selected is the same one.
    #[test]
    fn points_stated_under_a_drag_keep_the_one_in_the_hand() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 400.0, 100.0);
        let mut c = from_props(&props(
            r#"{"min":0,"max":1,"duration":1000,
                "points":[0,0,1,0, 400,0.5,1,0, 1000,1,1,0]}"#,
        ));
        c.selected = Some(1);
        let i = input(&m, rect, None);
        let on = |c: &Curve, t: f64, v: f32| {
            let ax = c.axes(rect, 0.0, &m, None);
            (f64::from(ax.x(t)), f64::from(ax.y(v)))
        };
        c.press(on(&c, 400.0, 0.5), &i);
        c.selected = Some(1);
        c.drag(on(&c, 500.0, 0.5), &i);
        assert!((c.points[1].time - 500.0).abs() < 5.0);
        let stated = serde_json::json!([0, 0, 1, 0, 100, 0.2, 1, 0, 400, 0.5, 1, 0, 1000, 1, 1, 0]);
        assert!(c.set("points", &stated));
        assert_eq!(c.points.len(), 4);
        assert_eq!(c.points[1].time, 100.0);
        assert!((c.points[2].time - 500.0).abs() < 5.0, "in the hand");
        assert_eq!(held(&c), Some(2));
        c.drag(on(&c, 600.0, 0.5), &i);
        assert!((c.points[2].time - 600.0).abs() < 5.0);
        assert!(!c.release(on(&c, 600.0, 0.5), true, &i).is_empty());
        // and one that is gone ends it
        c.answered();
        c.press(on(&c, 600.0, c.points[2].value), &i);
        c.set("points", &serde_json::json!([0, 0, 1, 0, 1000, 1, 1, 0]));
        let said = c.drag(on(&c, 650.0, 0.5), &i);
        assert!(said.is_refusal(), "{said:?}");
    }

    /// **A point added is one point**, over an owner that states it back while
    /// the hand is on it: where the curve is counted in frames the hand puts
    /// it on one, as the owner keeps it.
    #[test]
    fn a_point_added_and_stated_back_is_one_point() {
        let m = Metrics::default();
        let rect = Rect::new(0.0, 0.0, 400.0, 100.0);
        let json = props(r#"{"duration":100000,"points":[0,0,1,0,100000,1,1,0]}"#);
        let mut c = body(&json).in_frames();
        let mut ctrl = input(&m, rect, None);
        ctrl.mods.ctrl = true;
        let at = (123.4, 40.0);
        c.press(at, &ctrl);
        assert_eq!(c.points.len(), 3);
        let stated: Vec<BpfPoint> = c
            .points
            .iter()
            .map(|p| BpfPoint {
                time: p.time.round(),
                ..*p
            })
            .collect();
        let answer = points::points_json(&stated);
        assert!(c.set("points", &answer));
        assert_eq!(c.points, stated);
        // and moved further, before and after what it was told is stated
        c.drag((201.7, 40.0), &ctrl);
        assert!(c.set("points", &answer));
        assert_eq!(c.points.len(), 3);
        assert_eq!(c.points[1].time.fract(), 0.0);
        c.release((201.7, 40.0), true, &ctrl);
        assert_eq!(c.points.len(), 3);
    }
}
