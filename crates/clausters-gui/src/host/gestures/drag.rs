//! What a **drag** does while it is held, and what its **release** delivers.
//!
//! One arm per [`Drag`] variant, twice: [`Gestures::drag_to`]
//! moves the thing under the cursor, [`Gestures::release`] ends the gesture and
//! emits whatever the edit owes its owner (an edit-back payload, a final value,
//! a note-off). Keeping the two matches side by side is what keeps them in
//! step -- a variant that grows a drag behaviour and forgets its release is
//! visible here rather than three hundred lines away.
//!
//! [`Gestures::tick`] belongs to the same phase: it is the frame step of a drag
//! held against an edge of its view, which scrolls it and carries the drag with
//! it, and it exists for no other reason.

use super::super::Host;
use super::super::interact::{self};
use super::super::protocol::frames_arg;
use super::super::timeline;
use super::super::widget::WidgetKind;
use super::effects::*;
use super::nav::*;
use super::{Drag, GestureCtx, GestureEffect, Gestures, element};
use clausters_core::wire::osc::OscType;

/// The axis of view `id` panned by a drag held at its edge for `held` seconds,
/// towards its start for a negative one. Whether it moved.
fn pan_held(
    host: &mut Host,
    ctx: &GestureCtx,
    out: &mut Vec<GestureEffect>,
    id: i32,
    held: f64,
) -> bool {
    let Some((start, len, _)) = group_view(host, id) else {
        return false;
    };
    // **by whole pixels of the axis**, as the follow moves it, so the picture
    // moves with the view and only what it uncovered and what the hand holds
    // are drawn again
    let step = len * EDGE_SCROLL_PER_SEC * held;
    let step = match host
        .timeline_key(id)
        .and_then(|key| host.timelines().drawn_px(key))
    {
        Some(px) if px > 0.0 => {
            let per = len / f64::from(px);
            (step / per).round() * per
        }
        _ => step,
    };
    if step == 0.0 {
        return false;
    }
    for root in host.pan_timeline(id, start + step) {
        out.push(GestureEffect::Scroll(root));
    }
    emit_view(host, out, ctx.def_id, id);
    true
}

/// [`pan_held`] over the stack of rows the element at `at` shows, up for a
/// negative `held`: at its first row or its last there is nowhere to go.
fn roll_held(
    host: &mut Host,
    ctx: &GestureCtx,
    out: &mut Vec<GestureEffect>,
    at: element::At,
    held: f64,
) -> bool {
    let m = *host.metrics_for(ctx.def_id);
    let Some(seen) = host
        .widget_kind(ctx.def_id, at.id)
        .and_then(WidgetKind::as_element)
        .and_then(|el| el.stack_seen(at.rect, at.indent, &m))
    else {
        return false;
    };
    let step = f64::from(seen.span.seen) * EDGE_SCROLL_PER_SEC * held;
    // a pixel at least, however short the frame
    let step = step.signum() * step.abs().round().max(1.0);
    let to = seen.span.clamp(seen.at + step as f32);
    if to == seen.at {
        return false;
    }
    super::nav::set_lanes(host, out, ctx.def_id, at.id, to);
    true
}

impl Gestures {
    /// Advances an edge-held drag by `dt` seconds: scrolls the view in the
    /// held direction, across and down, and re-applies the drag at the standing
    /// cursor, so what is being dragged travels with the view.
    ///
    /// This is what lets a clip -- or a note -- be moved further than one
    /// window's worth. The drag itself maps the cursor through the *current*
    /// window, so scrolling is the whole mechanism: nothing here touches the
    /// placement math, and an element that asked for this reads its axis from
    /// [`Input::time`](crate::host::widget::element::Input::time) each step for
    /// exactly the same reason.
    pub fn tick(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
        dt: f64,
    ) -> Vec<GestureEffect> {
        let mut out = Vec::new();
        let (across, down) = self.edge_direction((cx, cy));
        let Some(Drag::Element { at, .. }) = self.drag else {
            return out;
        };
        if dt <= 0.0 {
            return out;
        }
        let panned = across != 0.0 && pan_held(host, ctx, &mut out, at.id, across * dt);
        let rolled = down != 0.0 && roll_held(host, ctx, &mut out, at, down * dt);
        if !panned && !rolled {
            return out;
        }
        // the scroll plus an ordinary drag step: the element mutates itself
        // against the view it is left with
        let events = element::step(host, ctx, at, |el, input| el.drag((cx, cy), input));
        if let Some(events) = events {
            element::report(host, &mut out, ctx, at.id, events);
        }
        out
    }

    /// Pointer moved while a drag is active: drive the dragged target. The drag
    /// descriptor is cloned out (cheap: geometry plus, for the block gestures, a
    /// small snapshot vec) so the host tree can be mutated under it.
    pub fn drag_to(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
    ) -> Vec<GestureEffect> {
        let out = self.dragged(host, ctx, cx, cy);
        self.held_moved(host, ctx);
        out
    }

    /// The drag step itself ([`Self::drag_to`]).
    fn dragged(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
    ) -> Vec<GestureEffect> {
        let mut out = Vec::new();
        let def_id = ctx.def_id;
        self.press_moved(host.metrics_for(def_id).hit_slop as f64, (cx, cy));
        let Some(drag) = self.drag.clone() else {
            return out;
        };
        match drag {
            Drag::Card { owner, thumb, pan } => {
                return self.card_drag(host, ctx, owner, (thumb, pan), cx, cy);
            }
            Drag::Grip {
                id,
                grip,
                strip,
                nav: (start, len),
                origin_x,
                off,
                moved,
            } => {
                let slop = f64::from(host.metrics_for(def_id).hit_slop);
                if !moved && (cx - origin_x).abs() <= slop {
                    return out;
                }
                let x = (cx - f64::from(strip.x)) / f64::from(strip.w).max(1.0);
                if !super::nav::carry_grip(host, def_id, id, grip, start + len * x - off) {
                    self.drag = None;
                    super::nav::grip_gone(host, &mut out, def_id, id, grip, false);
                    return out;
                }
                self.drag = Some(Drag::Grip {
                    id,
                    grip,
                    strip,
                    nav: (start, len),
                    origin_x,
                    off,
                    moved: true,
                });
                out.push(GestureEffect::Redraw(def_id));
                return out;
            }
            Drag::ListBar { level, own, grip } => {
                return self.list_bar_drag(host, ctx, level, own, grip, (cx, cy));
            }
            // **The marquee, wherever a hand sweeps one over a plane**: the
            // machine holds the anchor and the frame draws the rectangle; the
            // element only says what fell inside it.
            Drag::Marquee { at, origin, .. } => {
                marquee_caught(host, ctx, at, origin, (cx, cy));
                self.drag = Some(Drag::Marquee {
                    at,
                    origin,
                    cursor: (cx, cy),
                });
                out.push(GestureEffect::Parts(def_id));
            }
            Drag::Carry { .. } => self.carry_step(host, ctx, (cx, cy), false, &mut out),
            Drag::InPlace => {
                super::in_place::drag(host, ctx, (cx, cy));
                out.push(GestureEffect::Redraw(def_id));
            }
            Drag::Element { at, .. } => {
                let events = element::step(host, ctx, at, |el, input| el.drag((cx, cy), input));
                if let Some(mut events) = events {
                    // **the drag became a carry**: the machine holds it now
                    if let Some(carry) = events.take_carry() {
                        element::report(host, &mut out, ctx, at.id, events);
                        self.start_carry(host, ctx, at, carry, (cx, cy), &mut out);
                        return out;
                    }
                    // **A held drag always repaints**, whether or not it
                    // reported: an element was given the drag because it
                    // changes something, and what it changes is not always
                    // deliverable -- a text selection extending, a score's
                    // element crossing a diatonic step. Reporting already asks
                    // for the repaint, so this is the other case; only the
                    // element that is *gone* (a widget freed under the drag)
                    // skips both.
                    let silent = events.is_empty();
                    element::report(host, &mut out, ctx, at.id, events);
                    if silent {
                        out.push(GestureEffect::Parts(def_id));
                    }
                }
            }
            Drag::Pan {
                id,
                origin_x,
                start,
                body,
                ..
            } => {
                let body_w = body.w.max(1.0) as f64;
                pan_timeline(host, &mut out, def_id, id, start, (cx - origin_x) / body_w);
            }
            Drag::PanY {
                id,
                origin_y,
                y_start,
                row_h,
                ..
            } => {
                // Dragging down moves the window down with the cursor;
                // absolute from the snapshot, so a clamped edge never drifts.
                let y_len = host
                    .widget_kind(def_id, id)
                    .and_then(WidgetKind::editor)
                    .map_or(1.0, |e| e.y_view().1);
                let start = y_start + (cy - origin_y) / row_h * y_len;
                set_y_view(host, &mut out, def_id, id, start, y_len);
            }
            Drag::Split(split) => {
                let at = if split.row { cx } else { cy };
                self.split_to(host, ctx, &split, at, &mut out);
            }
            Drag::Overview(held) => self.overview_to(host, ctx, &held, cx, &mut out),
            Drag::Bar(bar) => self.bar_to(host, ctx, &bar, (cx, cy), &mut out),
            Drag::Dock(id) => super::dock::drag(host, ctx, id, (cx, cy), &mut out),
            Drag::ScrollPan {
                id,
                area,
                origin_x,
                origin_y,
                x0,
                y0,
            } => {
                // Dragging the plane moves the content with the cursor: the
                // view offsets run against the drag, in content units (the
                // zoom divides the pixel displacement), gated by the axis.
                let Some(view) = scroll_view(host, def_id, id) else {
                    return out;
                };
                let zoom = view.zoom(host.metrics_for(def_id));
                let (across, down) = view.moves();
                let along =
                    |moves: bool, from: f64, by: f64| if moves { from - by / zoom } else { from };
                let nx = along(across, x0, cx - origin_x);
                let ny = along(down, y0, cy - origin_y);
                set_scroll_view(host, &mut out, def_id, id, area, (nx, ny, zoom));
            }
            Drag::PanX {
                id,
                origin_x,
                x_start,
                body_w,
            } => {
                // Dragging right moves the axis right with the cursor: the
                // frequency grabbed stays under it. Over the window on the
                // screen, which is what the hand is on -- where the floor has
                // opened the axis, a pixel is worth more hertz than the
                // request would say.
                let x_len = freq_window(host, def_id, id, ctx.sample_rate).map_or(1.0, |w| w.1);
                let start = x_start - (cx - origin_x) / body_w * x_len;
                pan_x_view(host, &mut out, def_id, id, start, ctx.sample_rate);
            }
            Drag::Select {
                id,
                body,
                nav_start,
                nav_len,
                anchor,
                origin_x,
                origin_y,
                value,
                element,
                banded,
            } => {
                // Against the group's **current** window (the press-time one is
                // the fallback for a view that is in no group): the axis may
                // have moved under the sweep, and the anchor is already a
                // timeline coordinate.
                let (start, len) =
                    group_view(host, id).map_or((nav_start, nav_len), |(s, l, _)| (s, l));
                // A sweep that never left the slop is a **click**, and stays
                // one: the hand that releases a button moves it a pixel, and
                // the two-sample selection that leaves is meaningless for a
                // copy and audible as a loop. The same tolerance every other
                // gesture allows the hand.
                let slop = host.metrics_for(def_id).hit_slop as f64;
                let cx = if (cx - origin_x).abs() <= slop {
                    origin_x
                } else {
                    cx
                };
                let cur = interact::sample_at(start, len, body.x as f64, body.w as f64, cx);
                // The second axis, where the view has one. A sweep that never
                // left its height names one value twice, which `value_span`
                // reads as the empty range it is: a horizontal drag restricts
                // nothing, and only a rectangle reports a band.
                let range = value.and_then(|(axis, from)| {
                    let (min, max) = axis.band(from, axis.value_at(cy));
                    // a hand that stayed at its height swept a stretch of time
                    let held = (cy - origin_y).abs() <= slop;
                    (!held && max > min && !axis.is_whole(min, max)).then_some((min, max))
                });
                // **What the element under the sweep caught**, and the band it
                // caught it in: a roll answers in semitones, which is the same
                // second axis a waveform answers in amplitudes -- so the two
                // reach `sel_min`/`sel_max` by one road. A view holding no
                // element of its own (a lane, whose contents are widgets)
                // answers nothing here and is served below.
                let band = element
                    .and_then(|at| sweep_element(host, ctx, at, (origin_x, origin_y), (cx, cy)))
                    .or_else(|| {
                        banded.and_then(|at| {
                            super::element::range_band(
                                host,
                                ctx,
                                at,
                                (origin_x, origin_y),
                                (cx, cy),
                            )
                        })
                    });
                set_selection(host, &mut out, def_id, id, anchor, cur, range.or(band));
                // The span follows the hand; the head does not. A loop set
                // while the take repeats inside it changes where it wraps and
                // leaves the multitrack where it is, which is why this is live and
                // the locate at the press is not repeated here.
                let (a, b) = timeline::snap_selection(anchor, cur);
                transport_follows_selection(host, def_id, id, a, b, false);
            }
            Drag::Shape {
                id,
                axis,
                body,
                nav_start,
                nav_len,
                row,
                from,
                mut trail,
            } => {
                let px = cx;
                let (start, len) =
                    group_view(host, id).map_or((nav_start, nav_len), |(s, l, _)| (s, l));
                let cx = cx.clamp(body.x as f64, (body.x + body.w) as f64);
                let at = interact::sample_at(start, len, body.x as f64, body.w as f64, cx);
                let now = (at, axis.value_in(row, cy));
                // a line that comes back to where it began is no click
                let slop = f64::from(host.metrics_for(def_id).hit_slop);
                if (px - from.0).abs() > slop || (cy - from.1).abs() > slop {
                    self.click = None;
                }
                if trail.points.last() != Some(&now) {
                    trail.points.push(now);
                    set_trail(host, def_id, id, Some(trail.clone()));
                    out.push(GestureEffect::Parts(def_id));
                }
                self.drag = Some(Drag::Shape {
                    id,
                    axis,
                    body,
                    nav_start: start,
                    nav_len: len,
                    row,
                    from,
                    trail,
                });
            }
            Drag::Sample {
                id,
                axis,
                channel,
                frame,
                previous,
            } => {
                // Only the value follows the pointer: which sample is held was
                // decided at the press, and a view scrolling under the drag must
                // not hand the hand a different one.
                // Read **in the channel's own lane**: a drag belongs to the
                // channel it started on, so leaving that lane clamps to its end
                // instead of reading whatever the lane above would show there.
                let held = crate::host::widget::element::PendingEdit::one(
                    channel,
                    frame,
                    axis.value_in(channel, cy) as f32,
                    previous,
                );
                set_pending(host, def_id, id, Some(held));
                out.push(GestureEffect::Redraw(def_id));
            }
            Drag::Draw {
                id,
                axis,
                body,
                nav_start,
                nav_len,
                channel,
                last_frame,
                last_value,
            } => {
                let (start, len) =
                    group_view(host, id).map_or((nav_start, nav_len), |(s, l, _)| (s, l));
                // **The stroke stops at the edge of the view**, because that is
                // the same rule the pencil is refused under: it writes what the
                // reader can see. A hand that slides off the picture -- or out
                // of the window, where the pointer keeps reporting -- would
                // otherwise go on rewriting samples nobody is looking at, and
                // the damage is only discovered by scrolling there. Clamped
                // rather than stopped, so the last visible column still follows
                // the hand and the stroke ends where the eye does.
                let cx = cx.clamp(body.x as f64, (body.x + body.w) as f64);
                let frames =
                    interact::sample_at(start, len, body.x as f64, body.w as f64, cx).max(0.0);
                // ...and inside what exists: the right edge of a view showing
                // the whole contents maps to one *past* its last sample, and a
                // stroke carrying that frame is refused whole by the owner.
                let last = host
                    .buffer_frames(def_id, id)
                    .unwrap_or(0)
                    .saturating_sub(1);
                let now = (
                    (frames.round() as u64).min(last) as usize,
                    axis.value_in(channel, cy) as f32,
                );
                extend_stroke(host, def_id, id, channel, (last_frame, last_value), now);
                self.drag = Some(Drag::Draw {
                    id,
                    axis,
                    body,
                    nav_start,
                    nav_len,
                    channel,
                    last_frame: now.0,
                    last_value: now.1,
                });
                out.push(GestureEffect::Redraw(def_id));
            }
        }
        out
    }

    /// Release: a held button emits 0 and reports its release (a **click** when
    /// the pointer was still on it); a knob/number drag releases its pointer
    /// grab; a pulled wire lands (rewire over a bus, unwire elsewhere); any
    /// drag ends.
    ///
    /// **And a press that never left the slop is a click, which is where the
    /// cursor goes** -- on the axis the press landed on, whatever was drawn there
    /// and whatever took the press. It is answered here, after the drag's own
    /// arm, because that is what makes it one rule rather than one per view: a
    /// clip, a note, empty lane space and a ruler all place the same cursor, and
    /// the content never moves it.
    ///
    /// **The position cursor is placed when the button comes up**, not when it
    /// goes down. A
    /// press is not yet a gesture -- the same movement is a click or a sweep
    /// depending on what happens next -- and placing the head at the press puts
    /// it where the hand *started* rather than where the selection *begins*,
    /// which are different the moment a sweep runs leftwards. A plain click
    /// still lands immediately, because a click is a press and a release with
    /// nothing in between.
    pub fn release(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
    ) -> Vec<GestureEffect> {
        let mut out = self.release_inner(host, ctx, cx, cy);
        // the hand is free: the pointer says what is under it again
        self.pointer = self.pointer_at(host, ctx, cx, cy);
        // **What a hand selected in a field is the primary selection** -- a
        // drag, a double or a triple click -- which a middle click pastes.
        super::press::note_primary(host, ctx);
        super::effects::tell_marks(host, &mut out, ctx.def_id);
        out
    }

    fn release_inner(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
    ) -> Vec<GestureEffect> {
        self.press_ended();
        // the hand let go: the views it held follow again
        host.let_go_follows();
        // Taken either way: a gesture that swept is no longer a click, and the
        // press it came from is spent.
        let click = self
            .click
            .take()
            .filter(|c| (cx - c.origin_x).abs() <= host.metrics_for(ctx.def_id).hit_slop as f64);
        let range = self.range_click.take();
        let mut out = self.release_drag(host, ctx, cx, cy);
        // **A range that never moved is a click on what is under it**: the
        // element gets the press it would have had -- a toggle of the note or
        // the box there -- and only where it declines is it a place.
        if click.is_some()
            && let Some(at) = range
            && super::element::click(host, ctx, &mut out, at, cx, cy)
        {
            return out;
        }
        if let Some(c) = click {
            // **A click lets go of a time range**: a place in the view, so what
            // was swept over it is over, whichever gesture swept it.
            super::nav::let_go_range(host, &mut out, ctx.def_id, c.id);
            // **A click on a marker is that marker's moment**, not the pixel's:
            // the arrow is a handle onto an exact time, which is most of what a
            // marker is for. Anywhere else it is the ordinary placing, at the
            // time the pointer names.
            let marker = c.ruler.and_then(|strip| {
                let i = super::nav::marker_under(host, ctx.def_id, c.id, strip, (cx, cy))?;
                let editor = host.widget_kind(ctx.def_id, c.id)?.editor()?;
                editor.marks().get(i).map(|m| (i, m.time))
            });
            // **A click on a change is its moment as well**, and its owner is
            // told which one it is; a double click asks it to open the change
            if marker.is_none()
                && let Some(strip) = c.ruler
                && let Some((i, change)) =
                    super::nav::change_under(host, ctx.def_id, c.id, strip, (cx, cy))
            {
                let on = (ctx.def_id, c.id);
                let twice = self.clicks() >= 2;
                if !twice {
                    super::nav::locate_at(host, &mut out, ctx, c.id, change.time);
                }
                let tag = if twice {
                    crate::host::changes::EDIT
                } else {
                    crate::host::changes::SELECT
                };
                super::nav::tell_change(host, &mut out, on, tag, i, None);
                out.push(GestureEffect::Redraw(ctx.def_id));
                return out;
            }
            match marker {
                // **A double click on a marker opens its card** where it was
                // clicked, a popover in which its text, its time and its
                // colour are edited; the first click already went to its
                // moment.
                Some((i, _)) if self.clicks() >= 2 => {
                    host.open_ruler_card(ctx.def_id, c.id, false, i);
                    out.push(GestureEffect::Redraw(ctx.def_id));
                }
                Some((_, time)) => super::nav::locate_at(host, &mut out, ctx, c.id, time),
                // **A double click on a span opens its card** where it was
                // clicked, a popover in which its name, its start and its end
                // are edited
                None if self.clicks() >= 2
                    && let Some((i, _)) = c.ruler.and_then(|strip| {
                        super::nav::span_under(host, ctx.def_id, c.id, strip, (cx, cy))
                    }) =>
                {
                    host.open_ruler_card(ctx.def_id, c.id, true, i);
                    out.push(GestureEffect::Redraw(ctx.def_id));
                }
                // **A double click on a take selects all of it**, as Select
                // all does; the first click placed the cursor
                None if self.clicks() >= 2
                    && c.ruler.is_none()
                    && let Some(all) = self.take_span_key(host, ctx, cx, cy, None) =>
                {
                    out.extend(all);
                }
                None => locate_timeline(host, &mut out, ctx, c.id, c.body, cx),
            }
        }
        out
    }

    /// What the drag itself delivers on release -- one arm per [`Drag`] variant,
    /// and the half of the release that is about *what was held* rather than
    /// about where the hand pointed.
    /// **Lets go of the press without a click**: what a hold that became a
    /// context request does to the press it grew out of. An element is told
    /// the button came up *off* it, so a button closes its gate and fires no
    /// command; anything else ends the way a release where it stands ends.
    pub(super) fn abandon(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
    ) -> Vec<GestureEffect> {
        self.click = None;
        self.range_click = None;
        host.let_go_follows();
        if let Some(Drag::Element { at, .. }) = self.drag {
            self.drag = None;
            let mut out = Vec::new();
            if let Some(events) = element::with(host, ctx, at, |el, input| {
                el.release((cx, cy), false, input)
            }) {
                element::report(host, &mut out, ctx, at.id, events);
            }
            out.push(GestureEffect::Parts(ctx.def_id));
            return out;
        }
        self.release_drag(host, ctx, cx, cy)
    }

    fn release_drag(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
    ) -> Vec<GestureEffect> {
        let mut out = Vec::new();
        let def_id = ctx.def_id;
        if self.carrying() {
            self.carry_step(host, ctx, (cx, cy), true, &mut out);
            return out;
        }
        // a marker or a span's edge let go where it was carried, reported
        // as the ruler's list; one never carried was a click
        if let Some(Drag::Grip {
            id, grip, moved, ..
        }) = self.drag
        {
            self.drag = None;
            super::nav::grip_gone(host, &mut out, def_id, id, grip, moved);
            return out;
        }
        if let Some(Drag::Card { owner, .. }) = self.drag {
            self.drag = None;
            self.card_release(host, ctx, owner);
            // a copy button let go is drawn at rest again
            out.push(GestureEffect::Redraw(def_id));
            return out;
        }
        // **A click on a channel's ruler chooses that channel**, beside the
        // ones already chosen with Ctrl: which are is the owner's to say.
        if let Some(Drag::PanY {
            id,
            origin_y,
            channel: Some(channel),
            ..
        }) = self.drag
            && (cy - origin_y).abs() <= host.metrics_for(def_id).hit_slop as f64
        {
            self.drag = None;
            let args = vec![
                OscType::String("edit_channel".into()),
                OscType::Int(channel as i32),
                OscType::Bool(ctx.ctrl),
            ];
            emit(host, &mut out, def_id, id, args);
            return out;
        }
        // **One arm**, which is what the port left behind: every other drag the
        // machine holds is a container's navigation, and a plan acts along the
        // way rather than at the end.
        // A stroke leaves as **one intent**, whatever it passed over: one
        // gesture is one edit, and what the hand did on the way is the pending
        // drawing's business rather than the owner's.
        if let Some(Drag::Draw { id, channel, .. }) = self.drag.clone() {
            self.drag = None;
            let held = host
                .window_def(def_id)
                .and_then(|t| t.find(id))
                .and_then(|w| w.kind.pending_edit())
                .cloned();
            if let Some(held) = held {
                // The samples ride as **blobs**, the convention every bulk
                // payload in this system already follows: a stroke over a few
                // thousand samples as typed arguments is the encode this rule
                // exists to avoid. Both runs go, so the intent carries its own
                // inverse exactly as a single dragged sample does.
                emit(
                    host,
                    &mut out,
                    def_id,
                    id,
                    vec![
                        OscType::String("draw".into()),
                        OscType::Int(channel as i32),
                        OscType::Long(held.start as i64),
                        OscType::Blob(clausters_core::wire::osc::sample_blob(&held.values)),
                        OscType::Blob(clausters_core::wire::osc::sample_blob(&held.previous)),
                    ],
                );
            }
            out.push(GestureEffect::Redraw(def_id));
            return out;
        }
        // A dragged sample leaves as **one intent at the end**, not a stream of
        // them: one gesture is one edit, and what the hand did on the way is
        // the pending drawing's business rather than the owner's.
        if let Some(Drag::Sample {
            id,
            axis,
            channel,
            frame,
            previous,
        }) = self.drag.clone()
        {
            self.drag = None;
            let value = axis.value_in(channel, cy) as f32;
            // The pending stays until the owner answers: dropping it here would
            // snap the picture back to the contents for as long as the round
            // trip takes, which reads as the edit having been refused.
            set_pending(
                host,
                def_id,
                id,
                Some(crate::host::widget::element::PendingEdit::one(
                    channel, frame, value, previous,
                )),
            );
            emit(
                host,
                &mut out,
                def_id,
                id,
                vec![
                    OscType::String("sample".into()),
                    OscType::Int(channel as i32),
                    // A sample index is exact or it is the wrong sample: a
                    // float runs out of integers at 16.7 million, which is six
                    // minutes of audio.
                    OscType::Long(frame as i64),
                    OscType::Float(value),
                    OscType::Float(previous),
                ],
            );
            out.push(GestureEffect::Redraw(def_id));
            return out;
        }
        // **A marquee ends where it is**: the objects it covered followed it
        // live and stay selected, and the rectangle -- which was the gesture's
        // own picture and never a state -- goes with the drag that held it. A
        // sweep that never moved is a click, and the cursor it places is
        // [`Gestures::release`]'s, not this arm's.
        if let Some(Drag::Marquee { .. }) = self.drag {
            self.drag = None;
            out.push(GestureEffect::Parts(def_id));
            return out;
        }
        // A divider reports where it was left, once, at the end -- what moved
        // on the way was the picture, and one gesture is one report.
        if let Some(Drag::Dock(id)) = self.drag {
            self.drag = None;
            super::dock::release(host, ctx, id, (cx, cy), &mut out);
            return out;
        }
        if let Some(Drag::Split(split)) = self.drag.clone() {
            self.drag = None;
            let at = if split.row { cx } else { cy };
            self.split_done(host, ctx, &split, at, &mut out);
            return out;
        }
        if let Some(Drag::Select { id, .. }) = self.drag {
            let_go_selection(host, &mut out, def_id, id);
        }
        // **A shape leaves whole, once**: a lasso as the selection it closed
        // on, a brush's as the paint the owner does something with.
        if let Some(Drag::Shape {
            id,
            axis,
            body,
            nav_len,
            row,
            trail,
            ..
        }) = self.drag.clone()
        {
            self.drag = None;
            set_trail(host, def_id, id, None);
            out.push(GestureEffect::Parts(def_id));
            let px = f64::from(host.metrics_for(def_id).ui_scale);
            let high = axis.lanes.rect(axis.body, axis.rows.max(1), row).h;
            let per_px = (
                px * nav_len / f64::from(body.w.max(1.0)),
                px * axis.y.1 / f64::from(high.max(1.0)),
            );
            let far = match host.timeline_key(id) {
                Some(key) => host.timeline_far(key),
                None => return out,
            };
            let shape = drawn_shape(&axis, per_px, &trail, far);
            match (shape, trail.radius) {
                (Some(shape), None) => set_shape(host, &mut out, def_id, id, shape),
                (Some(((start, len), (low, high), mask)), Some(_)) => {
                    let args = vec![
                        OscType::String("paint".into()),
                        frames_arg(start),
                        frames_arg(len),
                        OscType::Double(low),
                        OscType::Double(high),
                        OscType::String(serde_json::to_string(&mask).unwrap_or_default()),
                    ];
                    emit(host, &mut out, def_id, id, args);
                }
                // a lasso closed on nothing lets go of what was selected
                (None, None) => let_go_range(host, &mut out, def_id, id),
                (None, Some(_)) => {}
            }
            return out;
        }
        if let Some(Drag::Element { at, .. }) = self.drag.take() {
            // **Was the pointer still on it?** The machine's own hit test, the
            // one the press was filtered through, asked again where the button
            // came up: it is what separates a click from a press the hand slid
            // off and abandoned, and no element should answer it twice.
            let inside = element::inside(host, ctx, at, cx, cy);
            // What the drag *delivers*, as against what it showed along the way.
            let events = element::with(host, ctx, at, |el, input| {
                el.release((cx, cy), inside, input)
            });
            if let Some(events) = events {
                element::report(host, &mut out, ctx, at.id, events);
            }
            // The hold is one entry of the window's own order, closed here.
            host.panel_gesture_over(def_id, at.id);
            super::effects::let_go(host, &mut out, def_id, at.id);
            out.push(GestureEffect::Parts(def_id));
        }
        out
    }
}
