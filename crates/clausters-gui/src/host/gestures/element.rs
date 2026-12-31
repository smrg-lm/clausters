//! **How the machine talks to an element**: the one place the four phases of a
//! gesture reach an [`Element`], and the one place
//! what an element reports becomes what the front sends.
//!
//! It is a file of its own because the four phases must agree about it, and
//! because everything here is the *same* three steps: resolve the element by
//! id, build the [`Input`] for its placement, deliver whatever came back. A
//! phase that reached into the tree on its own would be a fifth answer to
//! questions that have one.

use super::super::Host;
use super::super::layers::Layer;
use super::super::popup;
use super::super::strip::Slot;
use super::super::widget::WidgetKind;
use super::super::widget::element::{Claim, Element, Events, Input, Mods, OnRuler, TimeSpace};
use super::effects::{deliver, deliver_args, deliver_part, emit};
use super::{GestureCtx, GestureEffect};
use clausters_gui_draw::rect::Rect;

/// **Where an element is**, for the machine: which widget -- or which *body* of
/// which container -- plus the placement the press was measured against and the
/// coordinate system it was placed on.
///
/// The body half is what a container's routing costs. A clip's bodies carry no
/// id (a script addresses the clip), so a body's address is its container's id
/// plus the **layer** it is ([`Layer::Content`]) -- the same address the
/// selection, the drawing gate and the wire name all use, rather than a second
/// way to name the same child.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct At {
    /// The widget the press was addressed to -- a clip, for a body.
    pub id: i32,
    /// Which **layer** of that widget, or `None` for the widget itself.
    pub layer: Option<Layer>,
    pub rect: Rect,
    /// Where the shared axis begins inside `rect` (see [`Input::indent`]).
    pub indent: f32,
    pub scale: f32,
    /// **Which press in a run this is** (see [`Input::clicks`]) -- `1` for a
    /// press on its own, `2` for the second of a double click.
    ///
    /// It rides on the address because the address is what the machine hands
    /// every phase, and only the press has a number worth carrying: a drag and
    /// a key are not clicks, so both leave it at one.
    pub clicks: u32,
    /// The **container's** axis, for a body -- a clip's own span, resolved by
    /// the container that offered the press.
    ///
    /// A widget addressed directly carries none: its axis is its *navigation
    /// group's*, which is looked up per call ([`with`]) rather than
    /// snapshotted, because the group's window moves under a drag -- a note
    /// held past the edge of a lane is dragged against an axis that is
    /// scrolling.
    pub time: Option<TimeSpace>,
}

impl At {
    /// A widget addressed directly, on no *container's* axis -- every element
    /// outside a clip. `indent` is where its navigation group starts its body
    /// inside `rect`, `0.0` for an element on no shared axis.
    pub(super) fn widget(id: i32, rect: Rect, scale: f32, indent: f32) -> Self {
        Self {
            id,
            layer: None,
            rect,
            indent,
            scale,
            clicks: 1,
            time: None,
        }
    }
}

/// The gesture context for an element placed at `rect`/`scale` in this window.
///
/// The size table is resolved **at the placement's scale**, the same one the
/// renderer drew with, so a grab lands on the groove that was painted rather
/// than on the one an unzoomed table would put there.
pub(super) fn input<'a>(
    metrics: &'a clausters_gui_draw::metrics::Metrics,
    ctx: &GestureCtx,
    at: At,
    time: Option<TimeSpace>,
) -> Input<'a> {
    Input {
        metrics,
        rect: at.rect,
        indent: at.indent,
        scale: at.scale,
        mods: Mods {
            shift: ctx.shift,
            ctrl: ctx.ctrl,
            alt: ctx.alt,
        },
        viewport: (ctx.fb_w as f32, ctx.fb_h as f32),
        clicks: at.clicks,
        time,
        header: None,
    }
}

/// **The slot of the window's header**, when element `id` is the one whose
/// strip it is ([`crate::host::header`]).
pub(super) fn header_slot(host: &Host, ctx: &GestureCtx, id: i32) -> Option<Slot> {
    host.header_place(ctx.def_id, ctx.fb_w, ctx.fb_h)
        .and_then(|h| h.given(Some(id)))
}

/// The coordinate system this address stands on: a container's axis for a body
/// (the press resolved it), else the widget's own **navigation group** looked
/// up now.
///
/// The playhead is deliberately absent -- the engine clock is the front's, and
/// no gesture is decided by where the line is (see [`TimeSpace::head`]).
fn time_of(host: &Host, ctx: &GestureCtx, at: At) -> Option<TimeSpace> {
    if at.layer.is_some() {
        return at.time;
    }
    let link = host.widget_kind(ctx.def_id, at.id)?.editor()?.link;
    host.timelines().space_of(at.id, link, None)
}

/// Runs `f` on the element `at` addresses, with the [`Input`] its placement
/// implies. `None` when the widget is gone, was never an element, or no longer
/// holds the body -- a drag whose widget was freed under it, which is an
/// ordinary thing to survive.
pub(super) fn with<R>(
    host: &mut Host,
    ctx: &GestureCtx,
    at: At,
    f: impl FnOnce(&mut dyn Element, &Input) -> R,
) -> Option<R> {
    reach(host, ctx, at, Mark::Changed, f)
}

/// [`with`] for **a drag's step**, which moves what the element holds and
/// nothing else of it: the widget is marked held
/// (`Host::widget_held_mut`), so a frame draws again where what it holds
/// was and is, as the element says (`Element::in_hand`).
pub(super) fn step<R>(
    host: &mut Host,
    ctx: &GestureCtx,
    at: At,
    f: impl FnOnce(&mut dyn Element, &Input) -> R,
) -> Option<R> {
    reach(host, ctx, at, Mark::Held, f)
}

/// [`with`] for **a question that changes nothing**: the element read as it
/// stands, and nothing marked.
pub(super) fn look<R>(
    host: &Host,
    ctx: &GestureCtx,
    at: At,
    f: impl FnOnce(&dyn Element, &Input) -> R,
) -> Option<R> {
    let metrics = host.metrics_for(ctx.def_id).at(at.scale);
    let time = time_of(host, ctx, at);
    let mut input = input(&metrics, ctx, at, time);
    input.header = header_slot(host, ctx, at.id);
    let widget = host.window_def(ctx.def_id)?.find(at.id)?;
    let kind = match at.layer {
        Some(layer) => widget.layer_body(layer)?,
        None => &widget.kind,
    };
    match kind {
        WidgetKind::Custom(el) => Some(f(&**el, &input)),
        _ => None,
    }
}

/// **What a door to an element marks of the widget it reaches**
/// (`crate::host::damage`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    /// The widget changed ([`with`]).
    Changed,
    /// A hand's step moved what it holds ([`step`]).
    Held,
    /// Nothing: the answer says what changed, and the caller marks that.
    Said,
}

fn reach<R>(
    host: &mut Host,
    ctx: &GestureCtx,
    at: At,
    mark: Mark,
    f: impl FnOnce(&mut dyn Element, &Input) -> R,
) -> Option<R> {
    let metrics = host.metrics_for(ctx.def_id).at(at.scale);
    let time = time_of(host, ctx, at);
    let mut input = input(&metrics, ctx, at, time);
    input.header = header_slot(host, ctx, at.id);
    let widget = match mark {
        Mark::Held if at.layer.is_none() => host.widget_held_mut(ctx.def_id, at.id)?,
        Mark::Said => host.tree_unmarked(ctx.def_id)?.find_mut(at.id)?,
        _ => host.widget_mut(ctx.def_id, at.id)?,
    };
    let before = widget.kind.content_span();
    let kind = match at.layer {
        Some(layer) => widget.layer_body_mut(layer)?,
        None => &mut widget.kind,
    };
    let out = match kind {
        WidgetKind::Custom(el) => f(&mut **el, &input),
        _ => return None,
    };
    // **A gesture that moved how far the content reaches moves the axis
    // with it**, there and then: a box dragged past the end lengthens the
    // multitrack, and the axis has to know it while the hand is still
    // there -- for the edge scroll to carry on past the old end, and for a
    // zoom out to reach the box afterwards. An owner that answers the
    // gesture with an acknowledgement alone sends no set to do it later.
    let after = host
        .window_def(ctx.def_id)
        .and_then(|tree| tree.find(at.id))
        .and_then(|widget| widget.kind.content_span());
    if after.is_some() && after != before {
        host.sync_track_totals_keeping_view();
    }
    Some(out)
}

/// **Asks the element at `at` what a rectangle caught** -- the one marquee's one
/// question ([`Element::select_in`]).
///
/// Answers `Swept::default()` where there is no element (a lane addresses its
/// clips, which are widgets the machine places) so a caller can ask without
/// knowing which kind of view it is sweeping over -- which is the point.
pub(super) fn swept(
    host: &mut Host,
    ctx: &GestureCtx,
    at: At,
    from: (f64, f64),
    to: (f64, f64),
) -> crate::host::widget::element::Swept {
    let swept = reach(host, ctx, at, Mark::Said, |el, input| {
        el.select_in(from, to, input)
    })
    .unwrap_or_default();
    // a sweep that changed nothing of the element's own selection draws
    // nothing of it again: the span it sweeps is the group's, which its
    // members say where they draw (`Element::reached`)
    if swept.changed {
        host.damage_widget(ctx.def_id, at.id);
    }
    swept
}

/// **Asks the element at `at` which band a time range covers** on its own
/// second axis ([`Element::range_band`]), selecting nothing.
pub(super) fn range_band(
    host: &mut Host,
    ctx: &GestureCtx,
    at: At,
    from: (f64, f64),
    to: (f64, f64),
) -> Option<(f64, f64)> {
    with(host, ctx, at, |el, input| el.range_band(from, to, input)).flatten()
}

/// **Offers a press to the element `at` addresses, if the point is on it.**
///
/// The one place an element's declared shape ([`Element::hit_area`]) is
/// applied, with the metrics' hit slop around it. A placement is a rectangle
/// and the layout hands out whole cells, but plenty of elements are drawn
/// smaller or rounder than the cell they were given -- a knob's dial, a
/// slider's groove, a checkbox with a word beside it in a stretched row -- and
/// the air around them belongs to the window, not to the control. Filtering
/// here rather than in each `press` is what makes that general: an element
/// states its shape once and never writes the guard, and one that states
/// nothing keeps the whole rectangle it always had.
///
/// A point off the shape reads exactly as a [`Claim::Decline`], so the press
/// goes back to the chain the way any declined press does.
pub(super) fn press(host: &mut Host, ctx: &GestureCtx, at: At, cx: f64, cy: f64) -> Option<Claim> {
    with(host, ctx, at, |el, input| {
        if !el.hit_area(input).hit(cx, cy, input.metrics.hit_slop) {
            return Claim::Decline;
        }
        el.press((cx, cy), input)
    })
}

/// **A click handed to the element `at` addresses**: the press it would have
/// had and the release after it, where the hand never moved -- what a range
/// sweep that never swept becomes ([`GestureStep::Range`]). Answers whether
/// the element took it; one that declines leaves the click to be a place.
///
/// [`GestureStep::Range`]: crate::host::widget::GestureStep::Range
pub(super) fn click(
    host: &mut Host,
    ctx: &GestureCtx,
    out: &mut Vec<GestureEffect>,
    at: At,
    cx: f64,
    cy: f64,
) -> bool {
    let take = match press(host, ctx, at, cx, cy) {
        Some(Claim::Take(take)) => take,
        Some(Claim::Pass(events)) => {
            report(host, out, ctx, at.id, events);
            out.push(GestureEffect::Parts(ctx.def_id));
            return false;
        }
        _ => return false,
    };
    report(host, out, ctx, at.id, take.events);
    if let Some(events) = with(host, ctx, at, |el, input| el.release((cx, cy), true, input)) {
        report(host, out, ctx, at.id, events);
    }
    out.push(GestureEffect::Parts(ctx.def_id));
    true
}

/// **Whether the pointer is on the element `at` addresses**, by the declared
/// shape and the slop [`press`] filters with.
///
/// The same question the press asks, asked again at the release: it is what
/// separates a **click** from a press the hand slid off and abandoned. It lives
/// here, beside `press`, because there is one hit-test rule and an element that
/// re-implemented it would be a second answer to a question the machine owns.
pub(super) fn inside(host: &mut Host, ctx: &GestureCtx, at: At, cx: f64, cy: f64) -> bool {
    look(host, ctx, at, |el, input| {
        el.hit_area(input).hit(cx, cy, input.metrics.hit_slop)
    })
    .unwrap_or(false)
}

/// Sends what an element reported, and repaints when it reported anything.
///
/// The rule per message is the one the host already had, stated once here: a
/// **single argument is a value** and takes the value road (a bound widget
/// forwards it straight to the audio server), and anything longer is a tagged
/// edit-back payload and takes that road. So an element reports in one
/// vocabulary and the bound-vs-event decision stays where it was.
pub(super) fn report(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    id: i32,
    events: Events,
) {
    if events.is_at_once() && !host.parameters.is_held(id) {
        report_whole(host, out, ctx, id, events);
    } else {
        reported(host, out, ctx, id, events);
    }
    // **an owner that answers nothing has the edit as it is told it**: what
    // the hand left is no longer the hand's
    if !host.answers(id) {
        host.hand_answered(ctx.def_id, id);
    }
}

/// **What an element did as a gesture of its own** (a paste, a figure
/// typed): one entry of the window's order, neither merged into a run of keys
/// before it nor taking the steps after it.
pub(super) fn report_whole(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    id: i32,
    events: Events,
) {
    host.panel_close(ctx.def_id);
    host.parameters.hold(id);
    reported(host, out, ctx, id, events);
    super::effects::let_go(host, out, ctx.def_id, id);
    host.panel_close(ctx.def_id);
}

/// The sending itself ([`report`]).
fn reported(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    id: i32,
    mut events: Events,
) {
    // **The interface events first, and on a road of their own.** What the hand
    // did is not what the widget is worth, so it never takes the value road: a
    // binding does not forward it, does not scale it and does not swallow it,
    // and a bound command button still reaches the script that owns the command
    // (`Events::and_interface`).
    // **A time that is an axis' own goes to the axis**: the mark moves as by
    // a hand on the ruler, and the ruler tells the owner.
    let shown = host.window_def(ctx.def_id).and_then(|tree| {
        let el = tree.find(id)?.kind.as_element()?;
        Some((el.counts_by()?, el.shows()?))
    });
    let on_ruler = shown.map(|(ruler, _)| ruler);
    if let Some((ruler, shown)) = shown
        && let Some(secs) = events.take_secs()
    {
        super::nav::put_mark(host, out, ctx, ruler, shown, secs);
        out.push(GestureEffect::Parts(ctx.def_id));
    }
    // **What a list of a ruler's markers asks of the ruler** is done to it,
    // and told by it, as by a hand on its strip.
    if let Some((asked, ruler)) = events.take_on_ruler().zip(on_ruler) {
        match asked {
            OnRuler::Locate(pos) => super::nav::go_to(host, out, ctx, ruler, pos),
            OnRuler::Markers(markers) => {
                super::nav::set_markers(host, out, ctx.def_id, ruler, markers);
            }
            OnRuler::Verb(verb) => {
                super::ruler_menu::picked(host, ctx, out, (ruler, None), &verb);
            }
        }
    }
    let interface = events.take_interface();
    let reported = !interface.is_empty();
    for args in interface {
        emit(host, out, ctx.def_id, id, args);
    }
    // The voices first: a note that both sounds and reports must sound in the
    // order the element asked, and the host is the only one with a leg to the
    // server.
    for voice in events.voices() {
        if voice.on {
            host.voice_on(ctx.def_id, id, voice.pitch, voice.velocity);
        } else {
            host.voice_off(id, voice.pitch);
        }
    }
    // ...then the container's selection, if the element asked for it: a
    // marquee sweeping a roll moves the axis' shared selection, which every
    // linked view follows and no element can reach.
    let selected = events.selection().inspect(|&((a, b), values)| {
        super::nav::set_selection(host, out, ctx.def_id, id, a, b, values);
    });
    if events.lets_go_range() {
        super::nav::let_go_range(host, out, ctx.def_id, id);
    }
    // ...and the list, if it asked for one: it opens over the window, in the
    // popup layer, hanging off the rectangle the element named.
    let opened = events.take_popup().map(|request| {
        let origin = host
            .layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h)
            .and_then(|placed| {
                placed
                    .iter()
                    .find(|p| p.widget.id == Some(id))
                    .map(|p| (p.rect.x, p.rect.y))
            });
        let mut stack = popup::Stack::new(
            popup::Owner::Element(id),
            request.entries,
            popup::Anchor::Below(request.anchor),
            request.text_size,
        );
        stack.min_w = request.anchor.w;
        stack.origin = origin;
        let others = host.open_popup(ctx.def_id, stack);
        out.extend(others.into_iter().map(GestureEffect::Redraw));
    });
    // ...and the verb, if it named one: a tool is not where its verb is
    // performed, so it is performed as a key bound to it would be.
    if let Some(name) = events.take_command() {
        out.extend(super::Gestures::default().command(host, ctx, &name));
    }
    let voiced = !events.voices().is_empty() || selected.is_some() || opened.is_some();
    // a note sounding lights the element that sounds it
    if !events.voices().is_empty() {
        host.damage_widget(ctx.def_id, id);
    }
    while let Some(wrote) = events.take_wrote() {
        deliver_part(host, out, ctx.def_id, id, wrote);
        out.push(GestureEffect::Parts(ctx.def_id));
    }
    let messages = events.into_messages();
    if messages.is_empty() {
        if voiced || reported {
            out.push(GestureEffect::Parts(ctx.def_id));
        }
        return;
    }
    for mut args in messages {
        match args.len() {
            1 => deliver(host, out, ctx.def_id, id, args.remove(0)),
            _ => deliver_args(host, out, ctx.def_id, id, args),
        }
    }
    out.push(GestureEffect::Parts(ctx.def_id));
}
