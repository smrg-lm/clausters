//! What a **press** does: the containers' plans over the hit chain, then the
//! element under the cursor.
//!
//! The press is the phase that decides *which* gesture a pointer-down starts --
//! every [`Drag`] in the machine is opened here, and nowhere else.
//! It runs in two layers, and the split is the reason a widget's own behaviour
//! stays small: the **containers** over the point declare what a modifier means
//! on them ([`GestureStep`]), innermost first, and only when every step has
//! declined does the press reach the **element** -- which is the one arm per
//! widget kind in [`Gestures::element_press`].
//!
//! Both layers are one match apiece rather than a function apiece, deliberately:
//! the arms are short (a hit-test, a snapshot, a `Drag`), and the exhaustive
//! match is what makes a new widget kind impossible to forget here.

use super::super::Host;
use super::super::graphics::signal::trace;
use super::super::interact::{self, Hit};
use super::super::widget::element::PendingEdit;
use super::super::widget::{BRUSH, Claim, DrawnLine, GestureStep, WidgetKind};
use super::effects::*;
use super::nav::*;
use super::under::{self, Density, Strip, Under};
use super::{Drag, Edge, GestureCtx, GestureEffect, Gestures, element, focus};
use clausters_core::wire::osc::OscType;

/// The reasons the two sample-editing arms give, written once because both give
/// them and a reason spelled twice is a reason that will be spelled two ways.
///
/// **What earns a reason, and what earns a decline.** A step that finds nothing
/// to act on where the picture is perfectly good -- the samples are not drawn one
/// by one, the view starts before the take does -- is not this gesture's press to
/// take: it declines and the plan tries its next step, which is what
/// `"sample select"` is composed of. A step that finds the *picture* wrong -- a
/// view holding no samples at all, one that cannot hold an edit in flight -- has
/// hit a fault, and a fault is said out loud and consumed, because falling
/// through there is how a pencil silently becomes a selection tool.
///
/// A refusal that reads as an internal note is still better than the silence it
/// replaced: it tells the reader the gesture arrived and did not work, which is
/// the one thing the silence could not.
const BEFORE_THE_START: &str = "there is no sample here: the view starts before the take does";
const NO_SAMPLES: &str = "these samples are not loaded yet: the view is drawing a summary, and a stroke needs the \
     frames themselves";
const NO_PENDING: &str = "this view cannot hold an edit in flight";

/// **Zoom in until the samples are dots** -- the one refusal with something to
/// aim at, in two readings of one fact, each in the unit that is legible in its
/// own range: far out a pixel holds many samples, and close in a sample holds a
/// fraction of a pixel.
fn zoom_in(Density { per_px, radius }: Density) -> String {
    let need = 1.0 / trace::drawable_per_px(radius);
    if per_px > 1.0 {
        format!(
            "zoom in until the samples are dots: one pixel is {per_px:.0} samples, and a dot \
             needs {need:.0} px per sample"
        )
    } else {
        format!(
            "zoom in until the samples are dots: one sample is {:.1} px, and a dot needs \
             {need:.0}",
            1.0 / per_px.max(f64::MIN_POSITIVE)
        )
    }
}

impl Gestures {
    /// Press: run the **containers' gesture plans** over the hit, innermost
    /// first, until one of their steps consumes it.
    ///
    /// The order is the containers', not the widget's. Each container over the
    /// point declares what a modifier does on it ([`GestureMap`](super::super::widget::GestureMap)) -- pan its axis,
    /// sweep a selection, locate the transport, or hand the press to the
    /// element under the cursor -- and a step that declines passes the press on,
    /// outward through the chain. That is why Shift+drag pans the same way over
    /// a waveform, a lane and a piano-roll (their axis claims it before any of
    /// them sees it), and why Shift on a patcher's empty canvas still pans the
    /// workspace *around* the patcher: the canvas declines and the plane
    /// outside it takes over.
    pub fn press(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
    ) -> Vec<GestureEffect> {
        if self.dragging() {
            return self.pressed(host, ctx, cx, cy);
        }
        // **What the pointer said there is what the press holds**, unless
        // what took it says otherwise (`pointer`).
        let before = self.pointer_at(host, ctx, cx, cy);
        let out = self.pressed(host, ctx, cx, cy);
        self.pressed_pointer(host, ctx, before, cx, cy);
        out
    }

    /// The press itself ([`Self::press`]).
    fn pressed(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
    ) -> Vec<GestureEffect> {
        let mut out = Vec::new();
        // a press shows the caret where it lands
        host.caret_moved(ctx.now_ms);
        self.end_walk(host, ctx, &mut out);
        self.walk = None;
        // **One press per gesture**, which is the single-pointer rule the touch
        // slot already states for fingers and nothing stated for the pointer. A
        // press arriving while a drag is in flight is never a new gesture: it is
        // a second button chorded onto the first, or a stream that repeated the
        // one already in hand -- and a browser's does. Winit turns any
        // `pointermove` carrying a button (`PointerEvent.button != -1`) into a
        // synthesized `PointerButton` whose state is *pressed* while that button is
        // down, so a drag arrives as a fresh press **per frame**; taking it
        // re-runs every press-time decision, and anything anchored at the press
        // -- a bend's origin, a note's press time, a clip's grab sample -- is
        // re-anchored to where the pointer is now. That is the incremental drift
        // the absolute forms were written to end, coming back in through the
        // door beside them.
        //
        // Here rather than in the browser front, because the fronts must hand
        // this machine the same press -> drag -> release and the rule is the
        // machine's, not a platform's. The one thing a front still owes it is a
        // release it can lose (`Front::released_unseen`, the pointer that
        // comes up outside the window), since without one the drag below
        // would never end.
        if self.dragging() {
            return out;
        }
        // **Which press in a run this is**, counted before anything else can
        // return early: a double click is two presses close in time and place,
        // and the run has to be tracked whether or not either press ends up
        // reaching an element.
        self.count_press(ctx, cx, cy);
        self.click = None;
        // where a popover this press asks for stands -- unless it lands on a
        // list that is open, which picks or closes it: a popover a menu's
        // entry asks for stands where the press that opened the menu was
        if host.popup(ctx.def_id).is_none() {
            host.pressed(ctx.def_id, (cx, cy));
        }
        // **A name typed in place takes a press on it**, a caret and a drag
        // that selects; a press anywhere else gives the name, as a field
        // loses its edit to a click elsewhere, and then goes on -- unless
        // giving it moves what the press was on, which only gives it
        match super::in_place::press(host, &mut out, ctx, (cx, cy), self.clicks()) {
            Some(super::in_place::Pressed::Field) => {
                self.drag = Some(Drag::InPlace);
                return out;
            }
            Some(super::in_place::Pressed::Given) => return out,
            Some(super::in_place::Pressed::Elsewhere) | None => {}
        }
        // **A press on a hover card selects in it**, and the card stays.
        if self.card_press(host, ctx, cx, cy, &mut out) {
            return out;
        }
        // A press ends a rest: the tip that was up, or waiting, goes.
        self.press_began(host, ctx, (cx, cy), &mut out);
        // **What is under the press, in the order the window's layers stand**
        // ([`under`]): the pointer's shape read the same answer before it.
        let mut hit = match self.under(host, ctx, cx, cy) {
            // **Nothing behind a dialog can be reached.** With one up and no
            // list open, a press off it reaches not the bar, not the status
            // log, not a widget: it asks the dialog to go, as Escape does --
            // all but an alert dialog, which is answered by its buttons alone.
            Under::Scrim => {
                self.press_on_scrim(host, ctx, &mut out);
                return out;
            }
            // **The popup layer is modal**: an open list takes the press
            // either way -- a row picks, anywhere else closes -- and a title
            // of the menu bar opens its list.
            Under::Popup => {
                self.popup_press(host, ctx, cx, cy, &mut out);
                return out;
            }
            Under::List(at, id, list) => {
                self.own_press(host, ctx, (at, id, list), (cx, cy), &mut out);
                return out;
            }
            // **The work-in-progress panel's button calls the work off**:
            // chrome, over the tree, and the owner's to stop.
            Under::CallOff => {
                super::effects::emit(
                    host,
                    &mut out,
                    ctx.def_id,
                    ctx.def_id,
                    vec![OscType::String(super::CALL_OFF.into())],
                );
                return out;
            }
            // **The status bar**: a section performs its verb, and the last
            // thing done opens the window's recent lines over the bar.
            Under::StatusBar => {
                self.status_press(host, ctx, cx, &mut out);
                return out;
            }
            Under::Chrome(found) => {
                self.chrome_press(host, ctx, found, (cx, cy), &mut out);
                return out;
            }
            // A press on empty space drops the focus (a caret disappears).
            Under::Nothing => {
                focus::on_press(host, &mut out, ctx, None);
                self.pan_sole_axis(host, ctx, &[], cx);
                return out;
            }
            Under::Tree(hit) => *hit,
        };
        // With no body in hand, pointing at editable contents selects the
        // existing role address. Once selected, only that body takes presses.
        if let Some((layer, _)) = under::pane_body(host, ctx, &hit, cx, cy) {
            let name = {
                let widget = host
                    .window_def_mut(ctx.def_id)
                    .unwrap()
                    .find_mut(hit.id)
                    .unwrap();
                crate::host::layers::Selection::of(widget)
                    .unwrap()
                    .set(layer);
                layer.name(widget)
            };
            emit(
                host,
                &mut out,
                ctx.def_id,
                hit.id,
                vec![OscType::String("layer".into()), OscType::String(name)],
            );
            if let Some(body) = super::nav::hit(host, ctx, cx, cy) {
                hit = body;
            }
        }
        // The focus follows the press: onto a widget that takes one, off
        // whatever held it otherwise. It is asked of the widget rather than
        // matched on its kind, so a registered element is a stop like any other.
        focus::on_press(host, &mut out, ctx, Some((hit.id, &hit.kind)));
        // **A hand down on a view that follows holds it while it is down**,
        // whatever the press becomes: what it drags does not slide under it
        host.hold_follow_under(hit.id);
        // An axis grabbed on its own strip, before any modifier and any plan.
        match under::strip_at(host, ctx, &hit, cx, cy) {
            // What is folded is the owner's to say, so the press asks it
            // rather than unfolding here.
            Some(Strip::Folded { id, row }) => {
                super::effects::emit(
                    host,
                    &mut out,
                    ctx.def_id,
                    id,
                    vec![OscType::String("unfold".into()), OscType::Int(row as i32)],
                );
                return out;
            }
            Some(Strip::Vertical {
                id,
                start,
                row_h,
                channel,
            }) => {
                self.drag = Some(Drag::PanY {
                    id,
                    origin_y: cy,
                    y_start: start,
                    row_h,
                    channel,
                });
                return out;
            }
            Some(Strip::Frequency { start, body_w }) => {
                self.drag = Some(Drag::PanX {
                    id: hit.id,
                    origin_x: cx,
                    x_start: start,
                    body_w,
                });
                return out;
            }
            None => {}
        }
        // **The click is the machine's, not a step's**, and what it places is
        // the **position cursor** -- so where the press landed on the axis is
        // read here, once, whatever the plans below do with it (see
        // [`Gestures::release`]).
        //
        // **A click places the mark where it landed on nothing.** The cursor
        // says where the reader is -- where a playback starts and where a paste
        // lands -- so it is never a side effect of pointing *at* something: a
        // press that an element takes (a box, a note, a curve, a header
        // control) is that thing's, and the mark stays where it was. What is
        // left is the ruler and the slack -- the space between boxes, a lane's
        // empty tail, a grid nothing is drawn on -- and clicking there is the
        // ordinary way to say "here", without reaching for the strip at the top
        // of the window every time. The press below clears this again if an
        // element claims it. Beside the axis -- a lane's header -- there is no
        // position at all.
        self.click = hit.chain.iter().rev().find_map(|f| match (f.id, f.coords) {
            (Some(id), interact::Coords::Time(axis)) if axis.spans(cx) => Some(super::Click {
                id,
                body: axis.body,
                ruler: f
                    .ruler
                    .then(|| crate::host::frame::ruler_strip(f.rect, axis.body)),
                origin_x: cx,
            }),
            _ => None,
        });
        // **A marker's tag, a change's or a span's edge, carried**: a press on one with no
        // modifier holds it, and a drag moves it along the axis; short of the
        // hit slop it stays a click (its moment, or a double click's card).
        if !(ctx.shift || ctx.ctrl || ctx.alt)
            && let Some(c) = self.click.as_ref()
            && let Some(strip) = c.ruler
            && let Some((start, len, _)) = super::nav::group_view(host, c.id)
            && let Some((grip, time)) =
                super::nav::grip_taken(host, ctx.def_id, c.id, strip, (cx, cy))
        {
            let x = (cx - f64::from(strip.x)) / f64::from(strip.w).max(1.0);
            self.drag = Some(Drag::Grip {
                id: c.id,
                grip,
                strip,
                nav: (start, len),
                origin_x: cx,
                off: start + len * x - time,
                moved: false,
            });
            return out;
        }
        let mut element_ran = false;
        for frame in hit.chain.iter().rev() {
            for step in frame.map.plan(ctx.shift, ctx.ctrl, ctx.alt).steps() {
                let consumed = match step {
                    // The element gets exactly one turn, wherever the first
                    // container that offers it sits.
                    GestureStep::Element if !element_ran => {
                        element_ran = true;
                        self.element_press(host, ctx, &hit, cx, cy, &mut out)
                    }
                    GestureStep::Element => false,
                    action => {
                        self.container_press(host, ctx, frame, &hit, action, cx, cy, &mut out)
                    }
                };
                if consumed {
                    // **The steps that already answered for this pixel.** A
                    // locate has put the cursor there itself, and the three
                    // editing steps wrote something *at* the press: neither is a
                    // click looking for a place, so the release adds none.
                    //
                    // And an **element** that took the press had something under
                    // the pointer -- a box, a note, a curve, a control -- so the
                    // click is that thing's and not a place. What is left for
                    // the mark is the ruler and the slack.
                    if matches!(
                        step,
                        GestureStep::Locate
                            | GestureStep::Marker
                            | GestureStep::Sample
                            | GestureStep::Draw
                            | GestureStep::Element
                    ) {
                        self.click = None;
                    }
                    return out;
                }
            }
        }
        // Nobody took it.
        self.pan_sole_axis(host, ctx, &hit.chain, cx);
        out
    }

    /// Shift+drag means "pan the axis" wherever it starts, so in a window with
    /// **one** navigation group it means that off the lanes too -- the gap
    /// between them, the slack under the last one, a container's margin, the
    /// window's own edge. Not inside a column beside the axis, though:
    /// `chain` is the containers over the press (`SoleAxis::reaches`).
    /// Returns whether it grabbed.
    fn pan_sole_axis(
        &mut self,
        host: &Host,
        ctx: &GestureCtx,
        chain: &[interact::Frame],
        cx: f64,
    ) -> bool {
        if !ctx.shift {
            return false;
        }
        let Some(sole) =
            interact::sole_time_axis(host, ctx.def_id, ctx.fb_w, ctx.fb_h, &|id, kind| {
                ctx.rows(id, kind)
            })
            .filter(|sole| sole.reaches(chain))
        else {
            return false;
        };
        self.drag = Some(Drag::Pan {
            id: sole.id,
            origin_x: cx,
            start: sole.axis.nav.start,
            body: sole.axis.body,
        });
        true
    }

    /// One container-level step of a press: the gestures that belong to the
    /// coordinate system rather than to what is drawn in it. Each reads the
    /// frame the chain resolved -- the axis' own body, window and view state --
    /// so a pan is one implementation for the five timeline views and a plane
    /// pan is one for every workspace. Returns whether the step consumed the
    /// press; a step that has nothing to act on (a locate outside the axis'
    /// body, a selection on a canvas with no marquee) declines, and the plan
    /// goes on.
    #[allow(clippy::too_many_arguments)] // one press: a container, a step, a cursor
    fn container_press(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        frame: &interact::Frame,
        hit: &interact::Hit,
        step: GestureStep,
        cx: f64,
        cy: f64,
        out: &mut Vec<GestureEffect>,
    ) -> bool {
        let def_id = ctx.def_id;
        let Some(id) = frame.id else {
            return false; // an unaddressable container navigates nothing
        };
        match (step, frame.coords) {
            (GestureStep::Pan, interact::Coords::Time(axis)) => {
                self.drag = Some(Drag::Pan {
                    id,
                    origin_x: cx,
                    start: axis.nav.start,
                    body: axis.body,
                });
                true
            }
            (GestureStep::Pan, interact::Coords::Plane(view)) => {
                // A plane with nowhere to go **declines**, the way its wheel
                // does: the slack under a short stack is not a surface with a
                // gesture of its own, and eating the press there is what left
                // Shift+drag dead everywhere except over a lane.
                if !interact::plane_can_pan(host, def_id, id, frame.rect, view) {
                    return false;
                }
                self.drag = Some(Drag::ScrollPan {
                    id,
                    area: frame.rect,
                    origin_x: cx,
                    origin_y: cy,
                    x0: view.view_x,
                    y0: view.view_y,
                });
                true
            }
            (
                step @ (GestureStep::Select | GestureStep::SelectBox | GestureStep::Range),
                interact::Coords::Time(axis),
            ) => {
                if !axis.spans(cx) {
                    return false;
                }
                // The second axis, where the plan asked for it *and* the view
                // under it measures one. A `select_box` over a picture with one
                // measured axis declines rather than degrading, so a plan can
                // name both steps and get a rectangle where there is one to
                // draw and the plain span where there is not.
                let value = (step == GestureStep::SelectBox)
                    .then(|| value_axis(host, ctx, frame, hit).filter(|v| v.body.contains(cx, cy)))
                    .flatten();
                if step == GestureStep::SelectBox && value.is_none() {
                    return false;
                }
                // The press collapses the shared selection to the sample under
                // it; the drag sweeps from there. An element that sweeps a
                // *rectangle* over that span -- a roll picking the notes inside
                // it -- claims the press itself and asks for the selection
                // (`Events::and_select`), so the container's plan is the sweep
                // and never what is drawn in it.
                let anchor = interact::sample_at(
                    axis.nav.start,
                    axis.nav.len,
                    axis.body.x as f64,
                    axis.body.w as f64,
                    cx,
                );
                let anchor_v = value.map(|v| v.value_at(cy));
                set_selection(host, out, def_id, id, anchor, anchor, None);
                // The element under the sweep answers what its rectangle caught
                // -- a roll's notes -- and a press is that rectangle at no size,
                // which is what lets go of what it held.
                let element = element::At::widget(hit.id, hit.rect, hit.scale, hit.indent);
                // A range asks nothing of what is drawn in it, and keeps the
                // element for the click the press may turn out to be.
                let range = step == GestureStep::Range;
                if range {
                    self.range_click = Some(element);
                } else {
                    sweep_element(host, ctx, element, (cx, cy), (cx, cy));
                }
                self.drag = Some(Drag::Select {
                    id,
                    body: axis.body,
                    nav_start: axis.nav.start,
                    nav_len: axis.nav.len,
                    anchor,
                    origin_x: cx,
                    origin_y: cy,
                    value: value.zip(anchor_v),
                    element: (!range).then_some(element),
                    banded: range.then_some(element),
                });
                out.push(GestureEffect::Parts(def_id));
                true
            }
            // **The marquee**: the objects the rectangle covers, and no span --
            // the patcher's gesture and the multitrack's, one `Drag::Marquee`,
            // while a *time range* over the same view is the other selection
            // and is `Select` above.
            (GestureStep::Marquee, interact::Coords::Time(axis)) => {
                if !axis.spans(cx) {
                    return false;
                }
                // The element under it is what answers: a rectangle asks
                // whoever holds the contents -- a roll's notes, a patcher's
                // boxes, a multitrack's clips.
                let element = element::At::widget(hit.id, hit.rect, hit.scale, hit.indent);
                // A press is the rectangle at no size, so it covers nothing and
                // the hand lets go of whatever it held -- the one rule every
                // view answers a click with.
                marquee_caught(host, ctx, Some(element), (cx, cy), (cx, cy));
                self.drag = Some(Drag::Marquee {
                    at: Some(element),
                    origin: (cx, cy),
                    cursor: (cx, cy),
                });
                out.push(GestureEffect::Parts(def_id));
                true
            }
            // **The ruler's one edit.** A press adds a marker at the time it
            // points at, or takes away the one it landed on -- the same
            // add-or-remove Ctrl already means over a roll's notes and a
            // curve's break-points. It is not a drag: a marker is a moment,
            // and the press has already said which.
            (GestureStep::Marker, interact::Coords::Time(axis)) => {
                if !axis.spans(cx) {
                    return false;
                }
                let strip = crate::host::frame::ruler_strip(frame.rect, axis.body);
                if strip.h <= 0.0 || !strip.contains(cx, cy) {
                    return false;
                }
                // an axis that states no markers keeps no lane for them, and
                // takes none by hand
                let Some(mut markers) = host
                    .widget_kind(def_id, id)
                    .and_then(|k| k.editor()?.markers.clone())
                else {
                    return false;
                };
                match super::nav::marker_under(host, def_id, id, strip, (cx, cy)) {
                    Some(i) => {
                        markers.remove(i);
                    }
                    None => {
                        let time = interact::sample_at(
                            axis.nav.start,
                            axis.nav.len,
                            axis.body.x as f64,
                            axis.body.w as f64,
                            cx,
                        )
                        .max(0.0);
                        // **with no text**: the ruler numbers it, and its
                        // owner is told at once; a double click on it asks
                        // the owner to edit it
                        markers = super::ruler_menu::added(markers, time);
                    }
                }
                super::nav::set_markers(host, out, def_id, id, markers);
                true
            }
            (step @ (GestureStep::Lasso | GestureStep::Brush), interact::Coords::Time(axis)) => {
                let brush = step == GestureStep::Brush;
                let Some(value) = value_axis(host, ctx, frame, hit)
                    .filter(|v| v.body.contains(cx, cy) && (v.hertz.is_some() || !brush))
                    .filter(|_| axis.spans(cx))
                else {
                    return false;
                };
                let at = interact::sample_at(
                    axis.nav.start,
                    axis.nav.len,
                    axis.body.x as f64,
                    axis.body.w as f64,
                    cx,
                );
                let row = value.row_at(cy);
                let wide = host
                    .widget_kind(def_id, id)
                    .and_then(|kind| kind.editor())
                    .map_or(BRUSH, |editor| editor.brush);
                let trail = DrawnLine {
                    points: vec![(at, value.value_in(row, cy))],
                    radius: brush.then_some(wide.max(1.0) / 2.0),
                    ..Default::default()
                };
                // a brush paints where it is pressed: no click places a cursor
                if brush {
                    self.click = None;
                }
                set_trail(host, def_id, id, Some(trail.clone()));
                self.drag = Some(Drag::Shape {
                    id,
                    axis: value,
                    body: axis.body,
                    nav_start: axis.nav.start,
                    nav_len: axis.nav.len,
                    row,
                    from: (cx, cy),
                    trail,
                });
                out.push(GestureEffect::Parts(def_id));
                true
            }
            (GestureStep::Sample, interact::Coords::Time(axis)) => {
                // **Outside the surface this arm acts on: not mine.** These two
                // are the only declines left in the arm -- past them the press
                // is this gesture's, and every way it can fail is refused out
                // loud (`effects::refuse`) rather than handed to a sweep.
                if !axis.spans(cx) {
                    return false;
                }
                let Some(value) = value_axis(host, ctx, frame, hit)
                    .filter(|v| v.body.contains(cx, cy) && v.hertz.is_none())
                else {
                    return false;
                };
                // A sample is grabbable exactly where it is **drawn**: the
                // trace marks each one with a disc only when they are far
                // enough apart to be told apart, and the same question decides
                // whether there is anything here to take hold of. Read from the
                // drawing's own rule rather than restated, so the two can never
                // drift into offering a grab on a picture that shows no points.
                //
                // **And this one declines rather than refusing**, which is the
                // opposite of what the pencil's identical gate does one arm
                // below. Both are specified, one line apart, and the difference
                // is the point: there is nothing here to *grab*, so the plan
                // falls through and `"sample select"` edits where the samples
                // are visible and sweeps where they are not -- while a stroke
                // that fell through would turn a refused edit into a selection,
                // which is what a pencil must never do.
                if !Density::of(host, ctx, &axis).drawn() {
                    return false;
                }
                let frames = interact::sample_at(
                    axis.nav.start,
                    axis.nav.len,
                    axis.body.x as f64,
                    axis.body.w as f64,
                    cx,
                );
                // Before the take begins: still "not a thing on screen", so it
                // declines with the gate above rather than refusing.
                if frames < 0.0 {
                    return false;
                }
                let index = frames.round().max(0.0) as usize;
                let channel = value.row_at(cy);
                // What it is now, so the intent that leaves on release is
                // absolute *and* carries its own inverse.
                let Some(previous) = host
                    .window_def(ctx.def_id)
                    .and_then(|t| t.find(id))
                    .and_then(|w| w.kind.sample_value(channel, index))
                else {
                    return refuse(host, out, def_id, id, "sample", NO_SAMPLES.into());
                };
                let held =
                    PendingEdit::one(channel, index, value.value_in(channel, cy) as f32, previous);
                if !set_pending(host, def_id, id, Some(held)) {
                    return refuse(host, out, def_id, id, "sample", NO_PENDING.into());
                }
                self.drag = Some(Drag::Sample {
                    id,
                    axis: value,
                    channel,
                    frame: index,
                    previous,
                });
                out.push(GestureEffect::Redraw(def_id));
                true
            }
            (GestureStep::Draw, interact::Coords::Time(axis)) => {
                // **Outside the surface this arm acts on: not mine.** As in the
                // `Sample` arm above -- past these two the press is the
                // pencil's, and every way it can fail is said out loud.
                if !axis.spans(cx) {
                    return false;
                }
                let Some(value) = value_axis(host, ctx, frame, hit)
                    .filter(|v| v.body.contains(cx, cy) && v.hertz.is_none())
                else {
                    return false;
                };
                // **Refused until the picture draws its samples one by one**,
                // and said out loud: a stroke over a summarized trace writes
                // values the reader cannot see, and a pencil that silently does
                // nothing teaches that it sometimes does not work.
                //
                // The threshold is the *drawing's*, asked rather than restated
                // (`trace::samples_are_drawn`). It used to be
                // one pixel per sample, which is a different number from the one
                // that puts the dots on the trace: between the two a stroke was
                // allowed over a picture with no dots in it, and a drag across
                // the body wrote hundreds of samples the hand could not aim at.
                // The example's own instructions had the rule right all along --
                // *zoom in until the samples are discs, then draw*.
                let density = Density::of(host, ctx, &axis);
                if !density.drawn() {
                    return refuse(host, out, def_id, id, "draw", zoom_in(density));
                }
                let frames = interact::sample_at(
                    axis.nav.start,
                    axis.nav.len,
                    axis.body.x as f64,
                    axis.body.w as f64,
                    cx,
                );
                if frames < 0.0 {
                    return refuse(host, out, def_id, id, "draw", BEFORE_THE_START.into());
                }
                let index = frames.round().max(0.0) as usize;
                let channel = value.row_at(cy);
                let Some(previous) = host
                    .window_def(ctx.def_id)
                    .and_then(|t| t.find(id))
                    .and_then(|w| w.kind.sample_value(channel, index))
                else {
                    return refuse(host, out, def_id, id, "draw", NO_SAMPLES.into());
                };
                let v = value.value_in(channel, cy) as f32;
                if !set_pending(
                    host,
                    def_id,
                    id,
                    Some(PendingEdit::one(channel, index, v, previous)),
                ) {
                    return refuse(host, out, def_id, id, "draw", NO_PENDING.into());
                }
                self.drag = Some(Drag::Draw {
                    id,
                    axis: value,
                    body: axis.body,
                    nav_start: axis.nav.start,
                    nav_len: axis.nav.len,
                    channel,
                    last_frame: index,
                    last_value: v,
                });
                out.push(GestureEffect::Redraw(def_id));
                true
            }
            (GestureStep::Locate, interact::Coords::Time(axis)) => {
                if !axis.spans(cx) {
                    return false; // beside the axis (a lane's header): no position
                }
                locate_timeline(host, out, ctx, id, axis.body, cx);
                true
            }
            _ => false,
        }
    }

    /// Offers a press to the element `at` addresses: it takes it (and holds it
    /// from here, the drag carrying no geometry of its own because what the
    /// drag *means* is the element's) or declines and the press walks on.
    ///
    /// One function, because a widget and a container's **body** differ only in
    /// the address ([`element::At`]) -- everything the machine does with the
    /// claim is the same, and a second copy of it is how the two would drift.
    fn element_at(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        at: element::At,
        cx: f64,
        cy: f64,
        out: &mut Vec<GestureEffect>,
    ) -> bool {
        // A press starts a gesture of its own: whatever run the window's order
        // had open is over.
        host.panel_gesture_over(ctx.def_id, at.id);
        // and one that ended with no release, its window gone or its element
        // replaced, holds nothing any more
        for id in host.parameters.held() {
            super::effects::let_go(host, out, ctx.def_id, id);
        }
        let take = match element::press(host, ctx, at, cx, cy).unwrap_or(Claim::Decline) {
            Claim::Take(take) => take,
            Claim::Pass(events) => {
                element::report(host, out, ctx, at.id, events);
                out.push(GestureEffect::Parts(ctx.def_id));
                return false;
            }
            Claim::Decline => return false,
        };
        // An element that asked for a **marquee** gets the machine's, not a
        // drag of its own: the press is where its bare canvas is, and
        // everything after it is the one sweep every view shares.
        self.drag = Some(if take.marquee {
            marquee_caught(host, ctx, Some(at), (cx, cy), (cx, cy));
            Drag::Marquee {
                at: Some(at),
                origin: (cx, cy),
                cursor: (cx, cy),
            }
        } else {
            host.parameters.hold(at.id);
            Drag::Element {
                at,
                edge: take.edge_scroll.then(|| {
                    let slop = f64::from(host.metrics_for(ctx.def_id).hit_slop);
                    let around = |c: f64| [c - slop, c + slop];
                    Edge {
                        time: around(cx),
                        rows: take.edge_rows.then(|| around(cy)),
                    }
                }),
            }
        });
        element::report(host, out, ctx, at.id, take.events);
        out.push(GestureEffect::Parts(ctx.def_id));
        if let Some(metered) = take.lamps_out {
            let shown = host.lamps_out(ctx.def_id, metered);
            out.extend(shown.into_iter().map(GestureEffect::Redraw));
        }
        true
    }

    /// The press the containers handed down: what the widget under the cursor
    /// does with it -- a control's value, a note, a break-point, a clip, a piano
    /// key, a cord. Returns whether it was consumed; declining (empty space in
    /// a lane, a patch's bare canvas) hands the press back to the chain.
    fn element_press(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        hit: &Hit,
        cx: f64,
        cy: f64,
        out: &mut Vec<GestureEffect>,
    ) -> bool {
        let Hit {
            id,
            rect,
            scale,
            indent,
            ..
        } = *hit;
        let effects_before = out.len();
        // A registered element gets the press on the live widget (the `kind` the
        // hit carries is a copy), and answers the way it answers anywhere: it
        // consumed it, or it declines and the press goes back up the chain. The
        // claim is taken before anything is delivered, so the element's borrow
        // of the tree is over by the time the event leaves.
        if matches!(hit.kind, WidgetKind::Custom(_)) {
            // A button that carries a `menu` opens it instead of firing: the
            // press is the menu's, and what is reported is the entry picked.
            if self.button_menu(host, ctx, id, rect, out) {
                return true;
            }
            return self.element_at(
                host,
                ctx,
                element::At {
                    clicks: self.clicks(),
                    ..element::At::widget(id, rect, scale, indent)
                },
                cx,
                cy,
                out,
            );
        }
        // Nothing the element wanted: the press goes back to the chain.
        self.drag.is_some() || out.len() > effects_before
    }
}

/// Makes the text the focused element of this window has selected, if any,
/// the primary selection -- what a middle click pastes.
pub(super) fn note_primary(host: &mut Host, ctx: &GestureCtx) {
    let Some((def, id)) = host.focused() else {
        return;
    };
    if def != ctx.def_id {
        return;
    }
    let selected = super::in_place::selected_text(host, def).or_else(|| {
        host.widget_kind(def, id)
            .and_then(|k| k.as_element())
            .and_then(|el| el.selected_text())
    });
    if let Some(text) = selected {
        host.clipboard.set_primary(&text);
    }
}

impl Gestures {
    /// **The middle button: the primary selection pasted where the pointer
    /// is**, into an element that takes text ([`Element::paste_at`]) -- the
    /// selection another program made, on a desktop that has one, or the last
    /// one made inside this host. The element takes the focus, as a press
    /// would give it. Anywhere else the button does nothing.
    ///
    /// [`Element::paste_at`]: crate::host::widget::Element::paste_at
    pub fn middle(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
    ) -> Vec<GestureEffect> {
        let mut out = Vec::new();
        // One pointer, one gesture; and a press over an open list dismisses it.
        if self.dragging() {
            return out;
        }
        if host.close_popup(ctx.def_id) {
            out.push(GestureEffect::Redraw(ctx.def_id));
            return out;
        }
        // on a dock's tab it closes that panel
        if super::dock::middle(host, ctx, (cx, cy), &mut out) {
            return out;
        }
        let Some(Hit {
            id,
            rect,
            scale,
            indent,
            ..
        }) = hit(host, ctx, cx, cy)
        else {
            return out;
        };
        let Some(text) = host.clipboard.primary() else {
            return out;
        };
        // a name typed in place takes it where it lands on the field
        if let Some(typed) = super::in_place::paste_at(host, ctx, (cx, cy), &text) {
            out.extend(typed);
            return out;
        }
        let at = element::At::widget(id, rect, scale, indent);
        let Some(events) = element::with(host, ctx, at, |el, input| {
            el.paste_at((cx, cy), input, &text)
        })
        .flatten() else {
            return out;
        };
        super::focus::set(host, &mut out, ctx, Some(id));
        element::report(host, &mut out, ctx, id, events);
        out.push(GestureEffect::Parts(ctx.def_id));
        out
    }
}
