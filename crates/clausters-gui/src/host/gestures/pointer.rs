//! **What the pointer says before a press, and while one is held.**
//!
//! The shape is the press's own question asked with no button down: what
//! lies under the pointer, and what a press there would start
//! ([`crate::host::pointer`]). So it is answered here, in the press's order
//! -- what is modal first, then the window's chrome, then the containers'
//! plans innermost first and the element under the pointer where a plan
//! hands it the press -- and nothing is pressed to find it out.
//!
//! **A press keeps the shape it began with until the release**, as a drag
//! owns the pointer: a selection swept out of a text keeps its I-beam over
//! the line numbers it crosses. An element whose drag changes what it is
//! doing says so ([`Element::held_pointer`]), and a pan holds the view under
//! a closed hand.
//!
//! [`Element::held_pointer`]: crate::host::widget::element::Element::held_pointer

use super::super::Host;
use super::super::interact;
use super::super::pointer::Pointer;
use super::super::popup::Tip;
use super::super::widget::{GestureStep, WidgetKind};
use super::nav::{hit, value_axis};
use super::under::{self, Density, Strip, Under};
use super::{Drag, GestureCtx, Gestures, card, element};

impl Gestures {
    /// **The pointer's shape this window asks for**: what a press under the
    /// pointer would do, or what the press in hand is doing. The front sets
    /// it on its window when it changes.
    pub fn pointer(&self) -> Pointer {
        self.pointer
    }

    /// **The window changed under a pointer standing at `(cx, cy)`**: what a
    /// press there would do is asked again. A press in hand keeps its own.
    pub fn repoint(&mut self, host: &mut Host, ctx: &GestureCtx, cx: f64, cy: f64) {
        if !self.dragging() {
            self.pointer = self.pointer_at(host, ctx, cx, cy);
        }
    }

    /// The press at `(cx, cy)` was handled, and `before` is what the pointer
    /// said over that point: the shape the press holds until its release.
    pub(super) fn pressed_pointer(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        before: Pointer,
        cx: f64,
        cy: f64,
    ) {
        self.pointer = match &self.drag {
            None => self.pointer_at(host, ctx, cx, cy),
            Some(Drag::Element { at, .. }) => {
                element::look(host, ctx, *at, |el, input| el.held_pointer(input))
                    .flatten()
                    .unwrap_or(before)
            }
            Some(drag) if is_pan(drag) => Pointer::Grabbing,
            Some(_) => before,
        };
    }

    /// A drag step: an element holding the press may say its drag now does
    /// something else.
    pub(super) fn held_moved(&mut self, host: &mut Host, ctx: &GestureCtx) {
        if let Some(Drag::Element { at, .. }) = &self.drag
            && let Some(Some(p)) = element::look(host, ctx, *at, |el, input| el.held_pointer(input))
        {
            self.pointer = p;
        }
    }

    /// **What a press at `(x, y)` would do**, as a shape. The same order the
    /// press walks ([`Gestures::press`]), each step asking whether it would
    /// take the press rather than taking it.
    pub(super) fn pointer_at(&self, host: &mut Host, ctx: &GestureCtx, x: f64, y: f64) -> Pointer {
        // a hover card's text is selected by a press on it; its bars and
        // buttons are pressed
        if let Some(pointer) = card::pointer_on(host, ctx, x, y) {
            return pointer;
        }
        // the I-beam over a name typed in place
        if let Some(pointer) = super::in_place::pointer(host, ctx, (x, y)) {
            return pointer;
        }
        let found = match self.under(host, ctx, x, y) {
            // a list picks, a button is pressed, a dialog's scrim dismisses
            Under::Scrim | Under::Popup | Under::List(..) | Under::CallOff | Under::StatusBar => {
                return Pointer::Default;
            }
            Under::Chrome(found) => return found.pointer(),
            Under::Nothing => return self.sole_axis_pointer(host, ctx, &[]),
            Under::Tree(hit) => *hit,
        };
        if let Some((_, pointer)) = under::pane_body(host, ctx, &found, x, y) {
            return pointer;
        }
        match under::strip_at(host, ctx, &found, x, y) {
            // a click, which unfolds it
            Some(Strip::Folded { .. }) => return Pointer::Default,
            Some(Strip::Vertical { .. } | Strip::Frequency { .. }) => return Pointer::Grab,
            None => {}
        }
        self.plans_pointer(host, ctx, &found, x, y)
            .unwrap_or_else(|| self.sole_axis_pointer(host, ctx, &found.chain))
    }

    /// **What the plans over `found` would do with a press**, walked as the
    /// press walks them: the containers innermost first, and the element
    /// where the first plan hands it the press. `None` where every step would
    /// decline.
    fn plans_pointer(
        &self,
        host: &mut Host,
        ctx: &GestureCtx,
        found: &interact::Hit,
        x: f64,
        y: f64,
    ) -> Option<Pointer> {
        let mut element_asked = false;
        for frame in found.chain.iter().rev() {
            for step in frame.map.plan(ctx.shift, ctx.ctrl, ctx.alt).steps() {
                if step == GestureStep::Element {
                    let first = !std::mem::replace(&mut element_asked, true);
                    if let Some(p) = first
                        .then(|| element_pointer(host, ctx, found, x, y))
                        .flatten()
                    {
                        return Some(p);
                    }
                    continue;
                }
                if let Some(p) = step_pointer(host, ctx, frame, found, step, x, y) {
                    return Some(p);
                }
            }
        }
        None
    }

    /// Off everything with a plan: Shift pans the window's one axis, if it
    /// has exactly one and `chain` is in its region ([`Gestures::press`]).
    fn sole_axis_pointer(
        &self,
        host: &Host,
        ctx: &GestureCtx,
        chain: &[interact::Frame],
    ) -> Pointer {
        let sole = ctx.shift
            && interact::sole_time_axis(host, ctx.def_id, ctx.fb_w, ctx.fb_h, &|id, kind| {
                ctx.rows(id, kind)
            })
            .is_some_and(|sole| sole.reaches(chain));
        if sole {
            Pointer::Grab
        } else {
            Pointer::Default
        }
    }
}

/// Whether a drag is a view panned under the hand.
fn is_pan(drag: &Drag) -> bool {
    matches!(
        drag,
        Drag::Pan { .. } | Drag::ScrollPan { .. } | Drag::PanX { .. } | Drag::PanY { .. }
    )
}

/// **What one step of a container's plan would do with a press**
/// (`Gestures::container_press`): `None` where it would decline.
fn step_pointer(
    host: &Host,
    ctx: &GestureCtx,
    frame: &interact::Frame,
    found: &interact::Hit,
    step: GestureStep,
    x: f64,
    y: f64,
) -> Option<Pointer> {
    // an unaddressable container navigates nothing
    let id = frame.id?;
    let axis = match frame.coords {
        interact::Coords::Time(axis) => axis,
        interact::Coords::Plane(view) => {
            return (step == GestureStep::Pan
                && interact::plane_can_pan(host, ctx.def_id, id, frame.rect, view))
            .then_some(Pointer::Grab);
        }
        interact::Coords::Layout => return None,
    };
    // an edge on a ruler that a press takes before any step does
    if frame.ruler && !(ctx.shift || ctx.ctrl || ctx.alt) {
        let strip = crate::host::frame::ruler_strip(frame.rect, axis.body);
        if super::nav::edge_under(host, ctx.def_id, id, strip, (x, y)) {
            return Some(Pointer::ColResize);
        }
    }
    // a pan takes the axis wherever it is grabbed; the rest need a place on it
    if step == GestureStep::Pan {
        return Some(Pointer::Grab);
    }
    if !axis.spans(x) {
        return None;
    }
    let on_values = || value_axis(host, ctx, frame, found).is_some_and(|v| v.body.contains(x, y));
    match step {
        // a stretch of the axis swept, as text is
        GestureStep::Select | GestureStep::Range => Some(Pointer::Text),
        // a rectangle of time and value: placed precisely
        GestureStep::SelectBox | GestureStep::Lasso => on_values().then_some(Pointer::Crosshair),
        GestureStep::Brush => value_axis(host, ctx, frame, found)
            .is_some_and(|v| v.hertz.is_some() && v.body.contains(x, y))
            .then_some(Pointer::Crosshair),
        // a sample is there to grab where the trace draws it, and the step
        // declines where it does not
        GestureStep::Sample => {
            (on_values() && Density::of(host, ctx, &axis).drawn()).then_some(Pointer::Crosshair)
        }
        // the pencil takes the press either way, and refuses it over a
        // summary: nothing is drawn there
        GestureStep::Draw => on_values().then(|| {
            if Density::of(host, ctx, &axis).drawn() {
                Pointer::Crosshair
            } else {
                Pointer::Default
            }
        }),
        GestureStep::Marquee | GestureStep::Locate => Some(Pointer::Default),
        GestureStep::Marker => {
            let strip = crate::host::frame::ruler_strip(frame.rect, axis.body);
            (strip.h > 0.0 && strip.contains(x, y)).then_some(Pointer::Default)
        }
        GestureStep::Element | GestureStep::Pan => None,
    }
}

/// The element under the pointer, asked on the shape its press filters with
/// ([`element::press`]): its answer, or `None` where it would decline.
fn element_pointer(
    host: &Host,
    ctx: &GestureCtx,
    found: &interact::Hit,
    x: f64,
    y: f64,
) -> Option<Pointer> {
    if !matches!(found.kind, WidgetKind::Custom(_)) {
        return None;
    }
    let at = element::At::widget(found.id, found.rect, found.scale, found.indent);
    element::look(host, ctx, at, |el, input| {
        if !el.hit_area(input).hit(x, y, input.metrics.hit_slop) {
            return None;
        }
        // **over any bar, the arrow**, answered here once for every element
        if el.bars(input).iter().any(|b| b.track.contains(x, y)) {
            return Some(Pointer::Default);
        }
        el.pointer((x, y), input)
    })
    .flatten()
}

/// **The tip of the place under the pointer**, where the element there names
/// one ([`Element::tip_at`]); else the widget's own `tip`.
///
/// [`Element::tip_at`]: crate::host::widget::element::Element::tip_at
pub(super) fn tip_at(host: &mut Host, ctx: &GestureCtx, x: f64, y: f64) -> Option<Tip> {
    // the status bar is chrome, over the tree's last pixels
    if let Some(on_bar) = host.status_tip(ctx.def_id, ctx.fb_w, ctx.fb_h, x, y) {
        return on_bar;
    }
    // **a marker's tab**, of its colour, while the pointer is on its arrow
    if let Some(tab) = super::nav::marker_tab(host, ctx, x, y) {
        return Some(tab);
    }
    let point = hit(host, ctx, x, y)
        .filter(|found| matches!(found.kind, WidgetKind::Custom(_)))
        .and_then(|found| {
            let at = element::At::widget(found.id, found.rect, found.scale, found.indent);
            element::look(host, ctx, at, |el, input| el.tip_at((x, y), input))
                .flatten()
                .map(|t| Tip {
                    widget: found.id,
                    text: t.text,
                    key: None,
                    anchor: t.anchor,
                    fill: None,
                    at_once: false,
                })
        });
    point.or_else(|| host.tip_at(ctx.def_id, ctx.fb_w, ctx.fb_h, x, y))
}
