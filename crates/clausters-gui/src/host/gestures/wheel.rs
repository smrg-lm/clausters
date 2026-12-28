//! What the **wheel** does: zoom and scroll, over whatever is under the cursor.
//!
//! The odd phase out -- it opens no [`Drag`](super::Drag) and ends none, so it
//! reads the same chain a press does and acts immediately. Which axis it moves
//! is the container's, not the widget's: a navigable view zooms its time window
//! (its value window with the modifier), a scroll plane zooms or scrolls its
//! own, and a plain container passes the wheel outward.

use super::super::interact::{self, Hit};
use super::super::widget::{Axis, ScrollView, WidgetKind};
use super::super::{Host, scroll};
use super::nav::*;
use super::{GestureCtx, GestureEffect, Gestures, element};
use clausters_gui_draw::rect::Rect;

/// One wheel event as the shell reported it, in the shell's own terms -- the
/// two shapes every source has, and the only two this crate has to know.
///
/// It exists so the arithmetic below can live here, where the wheel's meaning
/// is, rather than in each shell: the module is platform-agnostic by rule
/// (no winit, no web-sys), so a shell translates its own event into this and
/// the conversion to *steps* is written once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WheelDelta {
    /// Scroll in **lines** -- an X11 wheel button, a browser's
    /// `DOM_DELTA_LINE`.
    Lines(f64),
    /// Scroll in **physical pixels** -- a trackpad, a browser's
    /// `DOM_DELTA_PIXEL` (which winit has already multiplied by the window's
    /// scale factor before it reaches us).
    Pixels(f64),
}

/// What a **line** report means on a shell -- the half of the calibration that
/// is not a number everywhere.
#[derive(Debug, Clone, Copy)]
pub enum Lines {
    /// One notch is this many lines, in a unit the shell shares with us. X11
    /// and Wayland send exactly one line per notch, so the count divides.
    Per(f64),
    /// The magnitude is the **viewer's own scroll preference** -- how far a
    /// document moves per notch -- so it is not ours to divide by. Measured at
    /// **6** in Firefox 153 on X11, uniform across every event, and it is a
    /// setting rather than a browser constant: the next machine may say 3.
    ///
    /// Nothing there is about zoom. No browser or OS carries a preference for
    /// how far a notch should *zoom*, and the browsers' own `ctrl`+wheel moves
    /// one step per notch whatever the scroll setting says. So the event is
    /// counted as the one notch it is and only its direction is read, which is
    /// also what makes it agree with `Per(1.0)` natively without either being
    /// tuned to the other.
    Notch,
}

/// What one wheel notch reports **on this shell**, and so what turns a scroll
/// report into zoom steps.
///
/// **A notch is a count, not a distance**, and that is the whole of why this
/// type exists. The same two lines were copied into all three shells --
/// `LineDelta(_, y) => y`, `PixelDelta(p) => p.y / 50.0` -- and the divisor was
/// calibrated for the native trackpad, so a wheel click was one step in a
/// window and several in a page. The input was never normalized *per shell*,
/// and one divisor cannot be right for two sources.
///
/// **The pixel figure is logical**, which is the second half. winit hands a
/// browser's `deltaY` over already converted from CSS pixels to physical ones,
/// so the same notch on a 2x display reports twice the pixels -- and dividing
/// that by a constant makes the zoom rate a property of the *display*. A
/// trackpad reports physical pixels natively for the same reason. So the scale
/// comes off before the divisor does.
///
/// **What the host does with a step is its own quantum** -- `0.85^steps` for a
/// zoom, [`super::super::scroll::WHEEL_PAN_PX`] for a pan, `1.1^steps` for a
/// lane's height. None of them is a distance the platform has an opinion about,
/// which is why honouring a raw delta was never respecting a preference; it was
/// letting one leak into a place it means nothing.
#[derive(Debug, Clone, Copy)]
pub struct Wheel {
    /// What a line report means here.
    pub lines: Lines,
    /// **Logical** pixels one notch reports, for a report that is continuous
    /// and cannot be counted (a trackpad, a high-resolution wheel).
    pub pixels_per_step: f64,
}

impl Wheel {
    /// A window on a desktop: one line per notch, and the trackpad figure the
    /// original divisor was calibrated against.
    pub const NATIVE: Wheel = Wheel {
        lines: Lines::Per(1.0),
        pixels_per_step: 50.0,
    };

    /// A canvas in a page, where both halves vary with the browser: Firefox
    /// reports lines, Chrome reports pixels, and the same wheel gives both.
    ///
    /// The pixel figure is the browser's own step at `DOM_DELTA_PIXEL`,
    /// **measured at 120 CSS pixels** per notch in Chrome 151 on X11, identical
    /// across every event. It goes in as read: `deltaY` is already in CSS
    /// pixels, winit converts it to physical ones with the window's scale
    /// factor, and [`Self::steps`] divides that back out -- so the ratio cancels
    /// and the constant stays in the browser's own unit.
    pub const BROWSER: Wheel = Wheel {
        lines: Lines::Notch,
        pixels_per_step: 120.0,
    };

    /// The zoom steps one event means: positive up, and one notch is one step
    /// on every shell, every browser and every display.
    ///
    /// `ui_scale` is the window's own (the page's device-pixel ratio, the
    /// desktop's scale factor), and it is what makes a pixel report comparable
    /// with the constant it is divided by. A line report never sees it: a line
    /// is not a length on screen.
    pub fn steps(&self, delta: WheelDelta, ui_scale: f64) -> f64 {
        match delta {
            WheelDelta::Lines(y) => match self.lines {
                Lines::Per(n) => y / n.max(f64::EPSILON),
                // `f64::signum` answers 1.0 for a zero, which would turn a
                // report of nothing into a zoom.
                Lines::Notch if y == 0.0 => 0.0,
                Lines::Notch => y.signum(),
            },
            WheelDelta::Pixels(y) => {
                let logical = y / ui_scale.max(f64::EPSILON);
                logical / self.pixels_per_step.max(f64::EPSILON)
            }
        }
    }
}

impl Gestures {
    /// Wheel over a timeline view: zoom the shared time axis anchored at the
    /// cursor, or -- over the y-ruler strip / the piano-roll's keyboard gutter --
    /// zoom the vertical display window anchored at the cursor's height.
    pub fn wheel(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
        steps: f64,
    ) -> Vec<GestureEffect> {
        let mut out = self.wheel_over(host, ctx, cx, cy, steps);
        self.wheel_turned(host, ctx, &mut out);
        self.ran(host, ctx, super::hover::WHEEL_STILL_MS, &mut out);
        out
    }

    fn wheel_over(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
        steps: f64,
    ) -> Vec<GestureEffect> {
        // **An open list takes the wheel**, as it takes the press: it scrolls,
        // and what lies under it does not.
        if let Some(out) = self.popup_wheel(host, ctx, cx, cy, steps) {
            return out;
        }
        // and so does an element's own list (the completions)
        if let Some(out) = self.own_wheel(host, ctx, cx, cy, steps) {
            return out;
        }
        // A hover card scrolls its documentation, and what it covers does not.
        if let Some(out) = self.card_wheel(host, ctx, cx, cy, steps) {
            return out;
        }
        let mut out = Vec::new();
        let def_id = ctx.def_id;
        // **The status bar is chrome**, tested before the tree for the reason
        // the press is: the layout never got its pixels, and a wheel over it
        // would otherwise reach whatever the window has at its bottom edge.
        if host
            .status_bar_rect(def_id, ctx.fb_w, ctx.fb_h)
            .is_some_and(|band| band.contains(cx, cy))
        {
            return out;
        }
        // **A plane being scrolled keeps the wheel until it is still**: what it
        // brings under a pointer that has not moved (a fader, a list) was not
        // pointed at, and neither turns nor scrolls. At its end it goes on
        // holding the wheel, for the same reason.
        self.scrolling = self.scrolling.filter(|s| s.goes_on(ctx, (cx, cy)));
        if let Some(held) = self.scrolling
            && let Some(under) = hit(host, ctx, cx, cy)
            && let Some(plane) = interact::planes_of(&under.chain).find(|p| p.0 == held.plane)
        {
            turn_plane(host, ctx, &mut out, plane, (cx, cy), steps);
            self.scrolling = Some(Scrolling::of(held.plane, held.at, ctx));
            return out;
        }
        // **Over the bar of a view the wheel scrolls what the bar does**, a
        // tenth of what is seen a notch, up for up
        let bar = host
            .layout_window(def_id, ctx.fb_w, ctx.fb_h)
            .and_then(|placed| {
                let from = crate::host::chrome::modal_start(&placed).unwrap_or(0);
                let metrics = host.metrics_for(def_id);
                crate::host::chrome::bar_at(&placed[from..], metrics, cx, cy)
            })
            .filter(|(id, _)| scroll_view(host, def_id, *id).is_none());
        if let Some((id, shown)) = bar {
            let to = (shown.at - steps as f32 * shown.area.h * 0.1).clamp(0.0, shown.bar.span());
            scroll_vertical(host, &mut out, def_id, id, shown.area, f64::from(to));
            return out;
        }
        // **Over an overview the wheel is its view's**: the strip stands over
        // the view's body, so the wheel zooms on what is under the pointer
        // and Shift scrolls, as they do at that place of the view.
        let over = host
            .layout_window(def_id, ctx.fb_w, ctx.fb_h)
            .and_then(|placed| {
                let from = crate::host::chrome::modal_start(&placed).unwrap_or(0);
                super::chrome::overview_under(host, &placed, from, (cx, cy))
            });
        if let Some((view, over)) = over {
            if ctx.shift {
                pan_timeline(host, &mut out, def_id, view, over.start, steps * 0.1);
            } else {
                let (start, anchor) = over.aim(cx, steps > 0.0, host.metrics_for(def_id));
                set_timeline(host, &mut out, def_id, view, start, over.len);
                zoom_group(host, &mut out, def_id, view, wheel_zoom(steps), anchor);
            }
            super::chrome::hold_reach(host, view, over.total);
            return out;
        }
        let Some(found) = hit(host, ctx, cx, cy) else {
            return out;
        };
        // A spectrum zooms its **frequency** axis, anchored at the cursor: the
        // one navigable axis in the host that is not the window's time, and the
        // one that needs no history behind it -- every bin is there every frame.
        // Over its decibel strip the wheel zooms the decibels instead, as over
        // a trace's value strip, holding the level under the cursor.
        if let Some(axis) = freq_axis(host, ctx, &found) {
            let factor = wheel_zoom(steps);
            if axis.db_strip.is_some_and(|s| s.contains(cx, cy)) {
                let anchor = db_anchor(&axis, cy);
                zoom_timeline_y(host, &mut out, def_id, found.id, factor, anchor);
                return out;
            }
            if axis.surface.contains(cx, cy) {
                zoom_freq(host, &mut out, def_id, found.id, axis, cx, factor);
                return out;
            }
        }
        let Hit {
            id,
            rect,
            kind,
            chain,
            indent,
            scale: found_scale,
            ruler: _,
        } = found;
        // **An element with a wheel of its own wins over the container it sits
        // in**: a keyboard's range, and whatever a registered element navigates
        // -- a picture it owns is what the reader pointed at. `None` back means
        // it has none, and the container gets its turn below.
        if let WidgetKind::Custom(_) = kind {
            let at = element::At::widget(id, rect, found_scale, indent);
            // **On the shape it draws, like the press.** An element states one
            // hit shape and every pointer question reads it: the wheel over the
            // corner of a knob's cell used to reach the element rather than the
            // axis drawn behind it, which is the same mistake the press made
            // before it was filtered -- and worse to meet, since a wheel is not
            // even aimed, it is where the hand happened to leave the pointer.
            let reported = element::with(host, ctx, at, |el, input| {
                el.hit_area(input)
                    .hit(cx, cy, input.metrics.hit_slop)
                    .then(|| el.wheel((cx, cy), (0.0, steps), input))
                    .flatten()
            })
            .flatten();
            if let Some(events) = reported {
                element::report(host, &mut out, ctx, id, events);
                // An element that took the wheel moved something of its own --
                // a list scrolled -- whether or not it had anything to report.
                out.push(GestureEffect::Redraw(def_id));
                return out;
            }
        }

        // A timeline view's wheel is its **axis'**, and the axis is on the
        // chain: over the vertical strip it zooms the display window, anywhere
        // else the shared time axis, both anchored at the cursor.
        if let Some((tid, axis)) = interact::time_of(&chain) {
            let factor = wheel_zoom(steps);
            match axis.y.filter(|y| y.strip.contains(cx, cy)) {
                // The vertical anchor depends on what the axis *measures*, and
                // the widget is what knows ([`WidgetKind::centres_y_zoom`]):
                // an amplitude axis holds its own centre, so zero stays at the
                // centre of every lane, and an axis of values (frequency,
                // pitch) holds the value under the cursor. Only the second is
                // arithmetic the machine can do, since it is the lane geometry
                // it already has.
                // A keyboard's gutter scrolls through the octaves, as a
                // piano's range does, and Ctrl zooms it: a tenth of the
                // window a notch, up for up.
                Some(_) if kind.wheel_pans_y() && !ctx.ctrl => {
                    pan_timeline_y(host, &mut out, def_id, tid, steps * 0.1);
                }
                // **A stack of rows taller than its body scrolls under the
                // wheel**, and Ctrl zooms the amplitude as the keys' gutter
                // does: the rows are what is out of sight, so they are what
                // the plain wheel reaches. A notch is a row's floor.
                Some(y) if y.scrolls() && !ctx.ctrl => {
                    let rows = y.rows.max(1);
                    let h = y.body_h as f32;
                    let to = (y.lanes.clamped(rows, h) - steps as f32 * y.lanes.min)
                        .clamp(0.0, y.lanes.overflow(rows, h));
                    set_lanes(host, &mut out, def_id, tid, to);
                }
                Some(y) => {
                    let anchor = if kind.centres_y_zoom() {
                        0.5
                    } else {
                        // The lane under the cursor, read off the view's own
                        // band stack -- the same question a roll asks about a
                        // semitone and a multitrack about a lane.
                        let bands = y.bands();
                        let local = y.local(cy, axis.body.y as f64);
                        let i = bands.index_at(local).unwrap_or(0);
                        let (top, h) = bands.band(i);
                        1.0 - (((local - top) / h.max(1.0)) as f64).clamp(0.0, 1.0)
                    };
                    zoom_timeline_y(host, &mut out, def_id, tid, factor, anchor);
                }
                // **Shift turns the wheel sideways**: the time scrolls, a
                // tenth of the window a notch, up toward the start -- as a
                // plane's Shift does, on every view with a time axis
                None if ctx.shift => {
                    let start = axis.nav.start;
                    pan_timeline(host, &mut out, def_id, tid, start, steps * 0.1);
                }
                None => zoom_timeline(host, &mut out, def_id, tid, axis.body, cx, factor),
            }
            return out;
        }
        // The 2D workspace: wheel zooms the plane anchored at the cursor;
        // with zoom disabled it pans along the axis instead (Shift pans x in
        // a two-axis workspace) -- the plain scroll view's wheel. A plane
        // whose zoom waits for Ctrl is both: the wheel pans, Ctrl zooms. A widget
        // with its own wheel (a timeline view, a piano) won above.
        // A plane that **cannot** move passes the wheel on rather than eating
        // it: the slack under a short stack is not a surface with a gesture of
        // its own.
        if let Some(plane) = interact::plane_of(&chain)
            && turn_plane(host, ctx, &mut out, plane, (cx, cy), steps)
        {
            self.scrolling = Some(Scrolling::of(plane.0, (cx, cy), ctx));
            return out;
        }
        // Nothing under the pointer claimed the wheel. The fall-through is for
        // pixels with **nothing drawn on them** -- a gap between lanes, the
        // slack under the last one, a container's margin -- where in a window
        // with one axis those pixels *are* that axis, so the wheel means there
        // what it means over a lane: Ctrl the lanes' thickness, otherwise the
        // time zoom, anchored at the cursor.
        //
        // Over an element that draws a picture of its own and simply has no
        // wheel, they are not empty: the reader pointed at that element (it was
        // asked above and declined). The press path shares the mechanism and
        // means it differently (Shift+drag pans the axis over any element), so
        // the question is asked here and not there.
        //
        // **Both only where the axis lives**: a column beside it (an
        // application's panels, a list and its inspector) keeps the wheel when
        // it has nothing to scroll, as a scrolled area does in every program --
        // the wheel goes out through what holds the pointer, never across to a
        // neighbour (`SoleAxis::reaches`, in the hit test).
        let sole = |host: &Host| {
            interact::sole_time_axis(host, def_id, ctx.fb_w, ctx.fb_h, &|id, kind| {
                ctx.rows(id, kind)
            })
            .filter(|sole| sole.reaches(&chain))
        };
        // **Ctrl+wheel that nothing here took is the size of the text**: the
        // window's `zoom_in` and `zoom_out`, as its keys are, where no time
        // axis claims the empty pixels.
        if ctx.ctrl && sole(host).is_none() {
            return self.size_by_wheel(host, ctx, steps);
        }
        if !kind.is_bare_surface() {
            return out;
        }
        if let Some(sole) = sole(host) {
            let factor = wheel_zoom(steps);
            zoom_timeline(host, &mut out, def_id, sole.id, sole.axis.body, cx, factor);
        }
        out
    }

    /// **A Ctrl+wheel towards the text's size**: gathered until it makes
    /// [`SIZE_STEP`] of a notch, then one step of `zoom_in` (up) or
    /// `zoom_out` (down) and the rest let go -- a wheel's notch is a step,
    /// and a touchpad's stream of small deltas is a step per stretch rather
    /// than one per event.
    fn size_by_wheel(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        steps: f64,
    ) -> Vec<GestureEffect> {
        if self.sizing.signum() != steps.signum() {
            self.sizing = 0.0;
        }
        self.sizing += steps;
        if self.sizing.abs() < SIZE_STEP {
            return Vec::new();
        }
        let verb = if self.sizing > 0.0 {
            "zoom_in"
        } else {
            "zoom_out"
        };
        self.sizing = 0.0;
        // a window whose text has no size of its own is asked for nothing
        if host.has_no_verb(ctx.def_id, verb, &host.clipboard) {
            return Vec::new();
        }
        self.command(host, ctx, verb)
    }
}

/// **A plane the wheel is scrolling**: the notches that follow are its own,
/// whatever it brings under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Scrolling {
    plane: i32,
    /// Where the pointer was as the run began, in window pixels.
    at: (f64, f64),
    /// When the wheel is still, if no notch follows.
    until: f64,
}

impl Scrolling {
    /// Plane `plane` scrolled now, in a run begun at `at`.
    fn of(plane: i32, at: (f64, f64), ctx: &GestureCtx) -> Self {
        Self {
            plane,
            at,
            until: ctx.now_ms + super::hover::WHEEL_STILL_MS,
        }
    }

    /// Whether a notch at `at` is of the same run: the wheel has not been
    /// still, and the pointer is where it was.
    fn goes_on(&self, ctx: &GestureCtx, at: (f64, f64)) -> bool {
        ctx.now_ms < self.until
            && (at.0 - self.at.0).abs() <= super::DOUBLE_PX
            && (at.1 - self.at.1).abs() <= super::DOUBLE_PX
    }
}

/// **The wheel over a plane**, `steps` notches at `at`: it zooms the plane
/// about the pointer, or pans it where its zoom is off or waits for Ctrl.
/// Whether the plane moved.
fn turn_plane(
    host: &mut Host,
    ctx: &GestureCtx,
    out: &mut Vec<GestureEffect>,
    (id, area, view): (i32, Rect, ScrollView),
    at: (f64, f64),
    steps: f64,
) -> bool {
    let def_id = ctx.def_id;
    let zoom = view.zoom(host.metrics_for(def_id));
    let next = if view.zoom_enabled && (!view.zoom_ctrl || ctx.ctrl) {
        let factor = wheel_zoom(-steps); // wheel up zooms in
        scroll::zoom_at((view.view_x, view.view_y, zoom), area, at, factor)
    } else {
        // Shift turns the wheel sideways where the plane scrolls
        // sideways (`scroll::notch`); a strip has only x, a vertical
        // view only y.
        // A strip held shorter than its row has both, and the wheel is
        // its down.
        let d = steps * scroll::WHEEL_PAN_PX / zoom;
        let down = view.axis != Axis::X
            || host
                .window_def(def_id)
                .and_then(|tree| tree.find(id))
                .is_some_and(|plane| {
                    interact::plane_room(plane, area, view, host.metrics_for(def_id)).1
                });
        let sideways = view.axis == Axis::Both || (view.axis == Axis::X && down);
        match scroll::notch((0.0, steps), false, ctx.shift, sideways) {
            scroll::Notch::Down(_) if down => (view.view_x, view.view_y - d, zoom),
            _ => (view.view_x - d, view.view_y, zoom),
        }
    };
    set_scroll_view(host, out, def_id, id, area, next)
}

/// How much of a wheel's notch makes a step of the text's size: 40 pixels of
/// scroll, as a page that sizes its text by the wheel takes them, over the
/// 50 a notch is ([`Wheel::NATIVE`]).
const SIZE_STEP: f64 = 0.8;

#[cfg(test)]
mod wheel_tests {
    use super::{Lines, Wheel, WheelDelta};

    /// **One notch is one step**, on either shell, in either browser and on any
    /// display. The defect was felt as a page zooming faster than a window, so
    /// the assertion is the two agreeing rather than either one's arithmetic.
    #[test]
    fn a_notch_is_a_step_on_every_shell_and_every_display() {
        // A desktop wheel reports one line per notch.
        let native = Wheel::NATIVE.steps(WheelDelta::Lines(1.0), 1.0);
        assert!((native - 1.0).abs() < 1e-9, "a wheel click is one step");

        // Firefox reports lines too, but the count is the viewer's scroll
        // preference: 6 on the machine this was measured on, and a setting
        // rather than a constant. The preference is not read, so a machine set
        // to 3 -- or to 16 -- zooms exactly as far.
        for preference in [1.0, 3.0, 6.0, 16.0] {
            let page = Wheel::BROWSER.steps(WheelDelta::Lines(preference), 1.0);
            assert!(
                (page - native).abs() < 1e-9,
                "a page at {preference} lines a notch zoomed {page} where a window zoomed {native}"
            );
        }
        // Direction survives the counting, and nothing is not a notch.
        assert!(Wheel::BROWSER.steps(WheelDelta::Lines(-6.0), 1.0) < 0.0);
        assert_eq!(Wheel::BROWSER.steps(WheelDelta::Lines(0.0), 1.0), 0.0);

        // Chrome reports pixels, where the magnitude *is* the information: a
        // trackpad's stream cannot be counted, so that half stays a divisor.
        // 120 CSS pixels a notch, measured. winit hands them over multiplied by
        // the window's scale factor, which is what the second argument undoes --
        // so the notch is a step on every display rather than on one.
        for ratio in [1.0, 1.5, 2.0, 2.5] {
            let pixels = Wheel::BROWSER.steps(WheelDelta::Pixels(120.0 * ratio), ratio);
            assert!(
                (pixels - native).abs() < 1e-9,
                "a page at devicePixelRatio {ratio} zoomed {pixels} where a window zoomed {native}"
            );
        }

        // A fraction of a notch is a fraction of a step: a trackpad's fine
        // scroll is not quantized here.
        assert!(Wheel::NATIVE.steps(WheelDelta::Lines(-1.0), 1.0) < 0.0);
        let half = Wheel::NATIVE.steps(WheelDelta::Pixels(25.0), 1.0);
        assert!((half - 0.5).abs() < 1e-9, "a half notch is half a step");
    }

    /// A scale of zero (a shell that has not reported one yet) must not divide
    /// the zoom to infinity, and neither must a calibration of zero: the guards
    /// are in the arithmetic, not at the call sites, since there are three of
    /// those.
    #[test]
    fn an_unreported_scale_does_not_run_away() {
        assert!(
            Wheel::BROWSER
                .steps(WheelDelta::Pixels(100.0), 0.0)
                .is_finite()
        );
        let zeroed = Wheel {
            lines: Lines::Per(0.0),
            pixels_per_step: 0.0,
        };
        assert!(zeroed.steps(WheelDelta::Lines(1.0), 1.0).is_finite());
        assert!(zeroed.steps(WheelDelta::Pixels(1.0), 1.0).is_finite());
    }
}
