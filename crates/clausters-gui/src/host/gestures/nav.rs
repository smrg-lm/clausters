//! What a gesture *reads and moves*: the tree queries a gesture needs (which
//! widget is under the cursor, what a scroll plane or a timeline group is
//! showing) and the navigation writes it makes (pan, zoom, the selection, a
//! clip's placement).
//!
//! Split from the machine itself so the state machine reads as press -> drag ->
//! release, with the geometry it consults kept beside the effects it emits.

use std::sync::Arc;

use clausters_core::dsp::spectral::Mask;
use clausters_core::wire::osc::OscType;

use super::super::Host;
use super::super::held::{Hold, Thing};
use super::super::interact::{self, Hit};
use super::super::protocol::frames_arg;
use super::super::widget::element::{FreqAxis, Shown, Shows, ValueAxis};
use super::super::widget::{DrawnLine, ScrollView, Span, Widget, WidgetKind};
use super::effects::{emit, emit_view, parts_all, redraw_all, report};
use super::{GestureCtx, GestureEffect};
use clausters_gui_draw::rect::Rect;

/// The deepest widget under `(x, y)` and the containers over it -- the lane
/// counts the vertical axes are panned through coming off the front's context.
pub(super) fn hit(host: &Host, ctx: &GestureCtx, x: f64, y: f64) -> Option<Hit> {
    interact::hit(host, ctx.def_id, ctx.fb_w, ctx.fb_h, x, y, &|id, kind| {
        ctx.rows(id, kind)
    })
}

/// A `scroll` widget's **current** view state and configuration. A drag reads
/// it every step: the plane it is panning moves under it, so the chain's
/// press-time snapshot would be one frame stale by the second step.
pub(super) fn scroll_view(host: &Host, def_id: i32, id: i32) -> Option<ScrollView> {
    match host.widget_kind(def_id, id)? {
        WidgetKind::Scroll { view, .. } => Some(*view),
        _ => None,
    }
}

/// Applies a `scroll` view change (clamped through the shared door) and, when
/// it actually moved, emits the `"view" x y zoom` payload and repaints. Always
/// an event, never a bound forward: the view is view state, exactly as the
/// timeline views' `"view"` and the piano's `"range"`.
pub(super) fn set_scroll_view(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    area: Rect,
    next: (f64, f64, f64),
) -> bool {
    if let Some((x, y, zoom)) = interact::scroll_set_view(host, def_id, id, area, next) {
        report(
            host,
            out,
            def_id,
            id,
            vec![
                OscType::String("view".into()),
                OscType::Float(x as f32),
                OscType::Float(y as f32),
                OscType::Float(zoom as f32),
            ],
        );
        out.push(GestureEffect::Redraw(def_id));
        return true;
    }
    false
}

/// The navigation window of timeline view `id`'s group:
/// `(start, len, total)` in timeline samples.
pub(super) fn group_view(host: &Host, id: i32) -> Option<(f64, f64, usize)> {
    host.timeline_nav(id)
        .map(|(nav, total)| (nav.start, nav.len, total))
}

/// Every timeline (waveform/spectrogram) widget id in the tree.
pub(super) fn timeline_ids(tree: &Widget) -> Vec<i32> {
    tree.descendants()
        // **Everything on the shared axis**, not only the signal views: a lane
        // and a time ruler are on it too, and a multitrack whose clips carry
        // notes, curves or nothing at all has no signal element anywhere. Asked
        // the narrower question this found no view to reset in such a window
        // and did nothing at all -- the wheel zoomed the axis and the key that
        // undoes that was inert, which is a worse answer than not offering it.
        .filter(|w| w.is_timeline())
        .filter_map(|w| w.id)
        .collect()
}

/// Every widget id in the tree that navigates a frequency axis of its own.
pub(super) fn freq_nav_ids(tree: &Widget) -> Vec<i32> {
    tree.descendants()
        .filter(|w| w.kind.navigates_freq())
        .filter_map(|w| w.id)
        .collect()
}

/// Hands the element the run the hand is holding, or takes it back.
///
/// Returns whether the element is one that can hold one -- a press that cannot
/// place its pending has nothing to draw and declines, rather than starting a
/// drag whose feedback would be invisible.
pub(super) fn set_pending(
    host: &mut Host,
    def_id: i32,
    id: i32,
    held: Option<crate::host::widget::element::PendingEdit>,
) -> bool {
    host.window_def_mut(def_id)
        .and_then(|t| t.find_mut(id))
        .is_some_and(|w| w.kind.set_pending_edit(held))
}

/// Extends the stroke the element is holding to cover `[from, to]`, writing a
/// straight ramp between the two values
/// ([`clausters_editing::samples::ramp`]).
///
/// The run stays contiguous and may grow either way -- a stroke that doubles
/// back keeps one run rather than two, which is what makes it one intent.
pub(super) fn extend_stroke(
    host: &mut Host,
    def_id: i32,
    id: i32,
    channel: usize,
    from: (usize, f32),
    to: (usize, f32),
) {
    let Some(mut held) = host
        .window_def(def_id)
        .and_then(|t| t.find(id))
        .and_then(|w| w.kind.pending_edit())
        .cloned()
    else {
        return;
    };
    let (lo, hi) = (from.0.min(to.0), from.0.max(to.0));
    // Grow the run to cover the new reach, asking the element what each newly
    // covered sample *was* -- that is what keeps the intent invertible.
    let read = |frame: usize| -> f32 {
        host.window_def(def_id)
            .and_then(|t| t.find(id))
            .and_then(|w| w.kind.sample_value(channel, frame))
            .unwrap_or(0.0)
    };
    while held.start > lo {
        held.start -= 1;
        held.values.insert(0, read(held.start));
        held.previous.insert(0, read(held.start));
    }
    while held.end() <= hi {
        let frame = held.end();
        held.values.push(read(frame));
        held.previous.push(read(frame));
    }
    // The ramp itself, over the span this motion covered: the rule a
    // script's stroke is written by too
    clausters_editing::samples::ramp(
        &mut held.values,
        held.start as u64,
        (from.0 as u64, from.1),
        (to.0 as u64, to.1),
    );
    set_pending(host, def_id, id, Some(held));
}

/// **What a marquee caught**, asked of whoever holds the contents: the element
/// under it.
///
/// One call, so every swept rectangle in the host is the same gesture -- which
/// is the point of there being one [`Drag::Marquee`](super::Drag::Marquee). A
/// rectangle of no size covers nothing, so this is also what a press does, and
/// what makes a click let go.
pub(super) fn marquee_caught(
    host: &mut Host,
    ctx: &GestureCtx,
    at: Option<super::element::At>,
    from: (f64, f64),
    to: (f64, f64),
) {
    if let Some(at) = at {
        sweep_element(host, ctx, at, from, to);
    }
}

/// **What the rectangle caught, of an element's own contents** -- a patcher's
/// boxes, a roll's notes -- and the band of its second axis it covered, where it
/// has one.
pub(super) fn sweep_element(
    host: &mut Host,
    ctx: &GestureCtx,
    at: super::element::At,
    from: (f64, f64),
    to: (f64, f64),
) -> Option<(f64, f64)> {
    super::element::swept(host, ctx, at, from, to).band
}

/// Writes the selection spanning samples `a..b` (any order, clamped to the
/// timeline) into view `id`'s navigation group -- every member follows -- and
/// emits **one** `"selection" start len` event, carrying the interacted
/// member's id.
///
/// `value` is the sweep's second axis, already ordered and clamped to the
/// element's domain ([`timeline::value_span`](crate::host::timeline::value_span)),
/// or `None` for a sweep on one axis. It is written to the **widget** rather
/// than to the group (the group is one time axis over views that measure
/// different things vertically) and it rides on the same event, appended: a
/// selection that is only a span is exactly the two numbers this has always
/// sent, so a reader of the old form keeps working and one that understands the
/// second axis is told when there is one. Passing `None` clears any range the
/// widget carried -- a new sweep replaces the old selection whole, rather than
/// leaving a restriction from a gesture the hand has finished with.
pub(super) fn set_selection(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    a: f64,
    b: f64,
    value: Option<(f64, f64)>,
) {
    let Some((start, len, roots)) = host.select_timeline(id, a, b) else {
        return;
    };
    // The cleared case is the empty pair the reader already means by "no
    // restriction", so there is one convention rather than a second flag.
    restrict(host, def_id, id, value.unwrap_or((0.0, 0.0)));
    alone(host, id);
    parts_all(out, &roots);
    let mut args = vec![
        OscType::String("selection".into()),
        // A count of whole samples, as longs: see `frames_arg`.
        frames_arg(start),
        frames_arg(len),
    ];
    if let Some((min, max)) = value {
        args.push(OscType::Float(min as f32));
        args.push(OscType::Float(max as f32));
    }
    report(host, out, def_id, id, args);
}

/// **View `id`'s selection restricted in value to `band`**, written where
/// it changes, so the view is drawn again only for a band that moved: the
/// span is the group's, drawn where each member says
/// (`Element::reached`).
fn restrict(host: &mut Host, def_id: i32, id: i32, band: (f64, f64)) {
    let was = host
        .widget_kind(def_id, id)
        .and_then(|k| k.editor())
        .map(|e| ((e.sel_min, e.sel_max), e.sel_mask.is_some()));
    if was.is_some_and(|was| was != (band, false))
        && let Some(editor) = host
            .widget_mut(def_id, id)
            .and_then(|w| w.kind.editor_mut())
    {
        (editor.sel_min, editor.sel_max) = band;
        editor.sel_mask = None;
    }
}

/// **A selection made in view `id` restricts no other view of its group**: the
/// span is the group's and replaced whole, so a band another member was swept
/// in goes with the span it was swept with.
fn alone(host: &mut Host, id: i32) {
    let members = host.timeline_members();
    let Some(key) = members.iter().find(|m| m.id == id).map(|m| m.key) else {
        return;
    };
    for other in members.iter().filter(|m| m.key == key && m.id != id) {
        restrict(host, other.root, other.id, (0.0, 0.0));
    }
}

/// **The line a lasso or a brush is drawing over view `id`**, or none.
pub(super) fn set_trail(host: &mut Host, def_id: i32, id: i32, trail: Option<DrawnLine>) {
    if let Some(editor) = host
        .widget_mut(def_id, id)
        .and_then(|w| w.kind.editor_mut())
    {
        editor.drawn = trail.map(Arc::new);
    }
}

/// The most cells a drawn shape keeps on each axis.
const CELLS: f64 = 256.0;

/// A shape drawn over a view: its samples `(start, len)`, its band
/// `(low, high)`, and the cells of the two that are in it.
pub(super) type Shape = ((f64, f64), (f64, f64), Mask);

/// **What a line drawn over a view covers**: its samples `(start, len)`, its
/// band, and the cells of the two that are in it. The cells are those of the
/// analysis on a time-frequency picture, up to [`CELLS`] an axis; `per_px` is
/// what a pixel is, in samples and in the display units of `axis`. `None` for
/// a line that covers none.
pub(super) fn drawn_shape(
    axis: &ValueAxis,
    per_px: (f64, f64),
    trail: &DrawnLine,
    far: f64,
) -> Option<Shape> {
    let points: Vec<(f64, f64)> = trail
        .points
        .iter()
        .map(|(at, value)| (*at, axis.display_of(*value)))
        .collect();
    let radius = trail.radius.unwrap_or(0.0);
    let radius = (radius * per_px.0, radius * per_px.1);
    let ends = |of: &dyn Fn(&(f64, f64)) -> f64| {
        points
            .iter()
            .map(of)
            .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
    };
    let (from, to) = ends(&|p| p.0);
    let (low, high) = ends(&|p| p.1);
    let (start, len) = super::super::timeline::snap_selection(
        (from - radius.0).clamp(0.0, far),
        (to + radius.0).clamp(0.0, far),
    );
    let len = len.min(far - start);
    let (min, max) = axis.band(
        axis.value_of(low - radius.1),
        axis.value_of(high + radius.1),
    );
    if len <= 0.0 || max <= min {
        return None;
    }
    let (across, up) = match axis.hertz {
        Some(hz) => (len / hz.hop.max(1) as f64, (max - min) / hz.bin()),
        None => (CELLS, CELLS),
    };
    let centers = |from: f64, long: f64, cells: f64| {
        let n = cells.ceil().clamp(1.0, CELLS);
        (0..n as usize).map(move |i| from + (i as f64 + 0.5) * long / n)
    };
    let xs: Vec<f64> = centers(start, len, across).collect();
    let ys: Vec<f64> = centers(min, max - min, up)
        .map(|value| axis.display_of(value))
        .collect();
    let mask = match trail.radius {
        Some(_) => Mask::of_stroke(&points, radius, &xs, &ys),
        None => Mask::of_line(&points, &xs, &ys),
    };
    (!mask.is_empty()).then_some(((start, len), (min, max), mask))
}

/// **A lasso let go**: the selection is the rectangle that bounds the shape,
/// with the shape inside it.
pub(super) fn set_shape(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    shape: Shape,
) {
    let ((start, len), band, mask) = shape;
    if host.select_timeline(id, start, start + len - 1.0).is_none() {
        return;
    }
    restrict(host, def_id, id, band);
    alone(host, id);
    if let Some(editor) = host
        .widget_mut(def_id, id)
        .and_then(|w| w.kind.editor_mut())
    {
        editor.sel_mask = Some(Arc::new(mask));
    }
    let_go_selection(host, out, def_id, id);
}

/// **The time range over view `id` goes, if there is one**, told as a selection
/// of no length at its start. A view with no range has nothing to say.
pub(super) fn let_go_range(host: &mut Host, out: &mut Vec<GestureEffect>, def_id: i32, id: i32) {
    let swept = host
        .timeline_key(id)
        .and_then(|key| host.timelines().state(key))
        .filter(|state| state.sel_len > 0.0)
        .map(|state| state.sel_start);
    let Some(start) = swept else {
        return;
    };
    // Not by `set_selection`: a span from a sample to itself holds that sample.
    let roots = host.set_timeline_selection(id, None, Some(0.0));
    restrict(host, def_id, id, (0.0, 0.0));
    parts_all(out, &roots);
    transport_follows_selection(host, def_id, id, start, 0.0, false);
    report(
        host,
        out,
        def_id,
        id,
        vec![
            OscType::String("selection".into()),
            frames_arg(start),
            frames_arg(0.0),
        ],
    );
}

/// **A selection let go**: the span is the transport's loop, and the owner
/// hears it complete (the trailing `true`) -- an audio editor puts its
/// position cursor at the span's start, and the music with it. What a sweep
/// released and what `select_all` makes say the same.
pub(super) fn let_go_selection(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
) {
    let selection = host
        .timeline_key(id)
        .and_then(|key| host.timelines().state(key))
        .map(|state| (state.sel_start, state.sel_len));
    let Some((start, len)) = selection else {
        return;
    };
    // A sweep that never moved is a click, and the cursor it places is
    // [`Gestures::release`]'s: what this answers for is the *span*, which is
    // the transport's loop and not its position.
    transport_follows_selection(host, def_id, id, start, len, true);
    if len <= 0.0 {
        return;
    }
    let mut args = vec![
        OscType::String("selection".into()),
        frames_arg(start),
        frames_arg(len),
    ];
    if let Some(axis) = host
        .widget_kind(def_id, id)
        .and_then(|kind| kind.editor())
        .filter(|axis| axis.sel_max > axis.sel_min)
    {
        args.extend([OscType::Double(axis.sel_min), OscType::Double(axis.sel_max)]);
        // the shape rides as its document, as a paste's clipboard does
        if let Some(mask) = axis.sel_mask.as_deref() {
            let said = serde_json::to_string(mask).unwrap_or_default();
            args.push(OscType::String(said));
        }
    }
    args.push(OscType::Bool(true));
    report(host, out, def_id, id, args);
}

/// **Puts the monitor's transport where the hand put the cursor**, and makes
/// the selection the span it loops inside.
///
/// `place` is what separates the two moments a sweep speaks to the transport,
/// and getting it wrong is audible. The **loop follows the drag live** -- a span
/// can be redrawn while the take repeats inside it, and setting one never moves
/// the multitrack, so the sound goes on from where it is and simply wraps somewhere
/// else. The **head is placed once**, by the press: locating on every frame of
/// a drag makes it chase the pointer, which a rolling transport hears as a
/// retrigger per frame rather than as a selection being drawn.
///
/// **Three conditions, and none is "something is playing".** The host must be
/// the one that bound the governed group (`Host::owns_transport`) -- a script
/// owns its own transport, and a sweep in a window it happens to be drawing is
/// not a request to seek it. The window must not be one its owner plays
/// (`Host::window_plays`): there the sweep is reported and the owner's own
/// playback follows it, and the monitor stays out as it does for the space
/// bar. And the view must draw **contents**: the transport's position is in
/// frames of the multitrack, so a sweep on a lane measuring beats would send
/// a number that means something else on an axis it does not belong to.
///
/// Notably *not* conditioned on the monitor being loaded, which is where this
/// started and was wrong by use: the head is drawn from the moment the window
/// opens, and a cursor you cannot move until you have played once is a cursor
/// that does not work when you first reach for it.
pub(super) fn transport_follows_selection(
    host: &mut Host,
    def_id: i32,
    id: i32,
    start: f64,
    len: f64,
    place: bool,
) {
    if !host.owns_transport() || host.window_plays(def_id) || host.buffer_of(def_id, id).is_none() {
        return;
    }
    let start = start.max(0.0) as u64;
    if place {
        host.locate(start);
    }
    host.set_loop((len > 0.0).then(|| (start, start + len as u64)));
}

/// **The marker a press at `(cx, cy)` landed on**, in the markers' lane of
/// the ruler strip widget `id` draws, asked of the group's *current*
/// window, since the axis may have moved since the markers were set. `None`
/// off the lane: the ticks' row under a marker's tag is the axis' own.
pub(super) fn marker_under(
    host: &Host,
    def_id: i32,
    id: i32,
    strip: Rect,
    (cx, cy): (f64, f64),
) -> Option<usize> {
    let (lane, editor) = marker_lane(host, def_id, id, strip)?;
    if !lane.contains(cx, cy) {
        return None;
    }
    let (start, len, _) = group_view(host, id)?;
    let nav = crate::viewport::View { start, len };
    let m = host.metrics_for(def_id);
    crate::host::markers::at(lane, &nav, editor.marks(), editor.dir, cx, m)
}

/// **The markers' lane of the ruler strip widget `id` draws**, as it is
/// drawn, and the widget's axis; `None` where its axis states no markers.
fn marker_lane(
    host: &Host,
    def_id: i32,
    id: i32,
    strip: Rect,
) -> Option<(Rect, &crate::host::widget::EditorProps)> {
    let editor = host.widget_kind(def_id, id)?.editor()?;
    let lane = editor
        .split_strip(strip, host.metrics_for(def_id))
        .lane(crate::host::ruler::lanes::Lane::Markers)?;
    Some((lane, editor))
}

/// **The tab of the marker under `(x, y)`**, in a ruler's markers' lane: its
/// name, in its colour, over its tag, shown as soon as the pointer is on it
/// where the tag cuts it ([`crate::host::markers::tab`]). `None` off every
/// marker, and over one whose name is being typed, which is on its tab.
pub(super) fn marker_tab(
    host: &Host,
    ctx: &GestureCtx,
    x: f64,
    y: f64,
) -> Option<crate::host::popup::Tip> {
    let found = crate::host::interact::hit(host, ctx.def_id, ctx.fb_w, ctx.fb_h, x, y, &|_, _| 1)?;
    let (id, strip) = found
        .chain
        .iter()
        .rev()
        .find_map(|f| match (f.id, f.coords) {
            (Some(id), crate::host::interact::Coords::Time(axis)) if f.ruler => {
                Some((id, crate::host::frame::ruler_strip(f.rect, axis.body)))
            }
            _ => None,
        })?;
    let i = marker_under(host, ctx.def_id, id, strip, (x, y))?;
    let (lane, editor) = marker_lane(host, ctx.def_id, id, strip)?;
    let m = host.metrics_for(ctx.def_id);
    let (start, len, _) = group_view(host, id)?;
    let nav = crate::viewport::View { start, len };
    let (text, hue, anchor) =
        crate::host::markers::tab(lane, &nav, editor.marks(), i, editor.dir, m)?;
    Some(crate::host::popup::Tip {
        widget: id,
        text,
        key: None,
        anchor,
        fill: Some(hue),
        at_once: true,
    })
}

/// **What a press on a ruler's lanes holds**: a marker, to carry along the
/// axis, or one edge of a span or of the punch, to move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Grip {
    /// A marker.
    Marker,
    /// The start of a span.
    SpanStart,
    /// Its end.
    SpanEnd,
    /// Where the punch starts.
    PunchStart,
    /// Where it ends.
    PunchEnd,
    /// A change of the tempo or the meter.
    Change,
}

/// **The change under `(cx, cy)`** in the changes' lane of the ruler strip
/// widget `id` draws: its place in the list, and the change.
pub(super) fn change_under(
    host: &Host,
    def_id: i32,
    id: i32,
    strip: Rect,
    (cx, cy): (f64, f64),
) -> Option<(usize, crate::host::widget::Change)> {
    let editor = host.widget_kind(def_id, id)?.editor()?;
    let changes = editor.changes.as_deref()?;
    let m = host.metrics_for(def_id);
    let lane = editor
        .split_strip(strip, m)
        .lane(crate::host::ruler::lanes::Lane::Changes)?;
    if !lane.contains(cx, cy) {
        return None;
    }
    let (start, len, _) = group_view(host, id)?;
    let nav = crate::viewport::View { start, len };
    let i = crate::host::changes::at(lane, &nav, changes, cx, m)?;
    Some((i, changes[i].clone()))
}

/// **What a hand did to the `i`th change of ruler `id`**, told to its owner
/// (`crate::host::changes`): `tag`, the change, and `time` where it was carried.
pub(super) fn tell_change(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    (def_id, id): (i32, i32),
    tag: &str,
    i: usize,
    time: Option<f64>,
) {
    let mut args = vec![OscType::String(tag.into()), OscType::Int(i as i32)];
    args.extend(time.map(OscType::Double));
    emit(host, out, def_id, id, args);
}

/// **The spans' lane of the ruler strip widget `id` draws**, as it is
/// drawn, and the widget's axis; `None` where its axis states no spans.
fn span_lane(
    host: &Host,
    def_id: i32,
    id: i32,
    strip: Rect,
) -> Option<(Rect, &crate::host::widget::EditorProps)> {
    let editor = host.widget_kind(def_id, id)?.editor()?;
    let lane = editor
        .split_strip(strip, host.metrics_for(def_id))
        .lane(crate::host::ruler::lanes::Lane::Spans)?;
    Some((lane, editor))
}

/// **The span under `(cx, cy)`** in the spans' lane of ruler strip widget
/// `id`, as [`crate::host::frame::draw_spans`] draws it, and the edge the
/// press is on, within half the hit slop of it: `Some(true)` its start,
/// `Some(false)` its end, `None` its body. The last one drawn is found
/// first, as it is on top.
pub(super) fn span_under(
    host: &Host,
    def_id: i32,
    id: i32,
    strip: Rect,
    (cx, cy): (f64, f64),
) -> Option<(usize, Option<bool>)> {
    let (lane, editor) = span_lane(host, def_id, id, strip)?;
    if !lane.contains(cx, cy) {
        return None;
    }
    let (start, len, _) = group_view(host, id)?;
    let x_of = |t: f64| f64::from(lane.x) + f64::from(lane.w) * (t - start) / len.max(1e-9);
    let slop = f64::from(host.metrics_for(def_id).hit_slop) * 0.5;
    let spans = editor.spans.as_deref().unwrap_or_default();
    spans.iter().enumerate().rev().find_map(|(i, span)| {
        let (x0, x1) = (x_of(span.start), x_of(span.end));
        if (cx - x0).abs() <= slop {
            Some((i, Some(true)))
        } else if (cx - x1).abs() <= slop {
            Some((i, Some(false)))
        } else {
            (x0..=x1).contains(&cx).then_some((i, None))
        }
    })
}

/// **The end of the punch under `(cx, cy)`**, on the row of the ticks of ruler
/// strip widget `id`, within half the hit slop of it: the nearer one where the
/// two are that close.
fn punch_under(
    host: &Host,
    def_id: i32,
    id: i32,
    strip: Rect,
    (cx, cy): (f64, f64),
) -> Option<Grip> {
    let editor = host.widget_kind(def_id, id)?.editor()?;
    let punch = editor.punch.first()?;
    let m = host.metrics_for(def_id);
    let ticks = editor.split_strip(strip, m).ticks;
    if !ticks.contains(cx, cy) {
        return None;
    }
    let (start, len, _) = group_view(host, id)?;
    let away = |t: f64| {
        let x = f64::from(ticks.x) + f64::from(ticks.w) * (t - start) / len.max(1e-9);
        (cx - x).abs()
    };
    let (from, to) = (away(punch.start), away(punch.end));
    let grip = if from < to {
        Grip::PunchStart
    } else {
        Grip::PunchEnd
    };
    (from.min(to) <= f64::from(m.hit_slop) * 0.5).then_some(grip)
}

/// **Whether a press at `(cx, cy)` on ruler strip widget `id` takes an edge**
/// that moves along the axis, a span's or the punch's.
pub(super) fn edge_under(host: &Host, def_id: i32, id: i32, strip: Rect, at: (f64, f64)) -> bool {
    matches!(
        grip_under(host, def_id, id, strip, at),
        Some((
            Grip::SpanStart | Grip::SpanEnd | Grip::PunchStart | Grip::PunchEnd,
            _
        ))
    )
}

/// What a press at `at` on ruler strip widget `id` would take, and its place in
/// the list it is of.
fn grip_under(
    host: &Host,
    def_id: i32,
    id: i32,
    strip: Rect,
    at: (f64, f64),
) -> Option<(Grip, usize)> {
    if let Some(i) = marker_under(host, def_id, id, strip, at) {
        return Some((Grip::Marker, i));
    }
    if let Some((i, change)) = change_under(host, def_id, id, strip, at) {
        return change.moves.then_some((Grip::Change, i));
    }
    if let Some(grip) = punch_under(host, def_id, id, strip, at) {
        return Some((grip, 0));
    }
    match span_under(host, def_id, id, strip, at)? {
        (i, Some(true)) => Some((Grip::SpanStart, i)),
        (i, Some(false)) => Some((Grip::SpanEnd, i)),
        (_, None) => None,
    }
}

/// **What a press at `(cx, cy)` on ruler strip widget `id` takes**: a marker's
/// tag, a change's that may be moved, a span's edge or an end of the punch, and
/// the time it is at.
/// The ruler keeps the thing itself ([`crate::host::held`]), since its owner
/// may state them again under the hand.
pub(super) fn grip_taken(
    host: &mut Host,
    def_id: i32,
    id: i32,
    strip: Rect,
    at: (f64, f64),
) -> Option<(Grip, f64)> {
    let (grip, index) = grip_under(host, def_id, id, strip, at)?;
    let editor = host
        .tree_unmarked(def_id)
        .and_then(|t| t.find_mut(id))
        .and_then(|w| w.kind.editor_mut())?;
    let time = match grip {
        Grip::Marker => {
            let markers = editor.markers.as_deref().unwrap_or_default();
            editor.held_marker.take(markers, &[index]);
            markers[index].time
        }
        Grip::SpanStart | Grip::SpanEnd => {
            let spans = editor.spans.as_deref().unwrap_or_default();
            editor.held_span.take(spans, &[index]);
            let span = &spans[index];
            if grip == Grip::SpanStart {
                span.start
            } else {
                span.end
            }
        }
        Grip::PunchStart | Grip::PunchEnd => {
            editor.held_punch.take(&editor.punch, &[index]);
            let punch = &editor.punch[index];
            if grip == Grip::PunchStart {
                punch.start
            } else {
                punch.end
            }
        }
        Grip::Change => {
            let changes = editor.changes.as_deref().unwrap_or_default();
            editor.held_change.take(changes, &[index]);
            changes[index].time
        }
    };
    Some((grip, time))
}

/// **`grip` of widget `id` carried to `time`**, on the axis' own samples:
/// a marker or a change moved there, or a span's edge, kept on its side of the
/// other.
/// Drawn at once and reported only when the hand lets go ([`report_grip`]).
/// `false` where what the hand had is no longer there.
pub(super) fn carry_grip(host: &mut Host, def_id: i32, id: i32, grip: Grip, time: f64) -> bool {
    let Some(editor) = host
        .window_def_mut(def_id)
        .and_then(|t| t.find_mut(id))
        .and_then(|w| w.kind.editor_mut())
    else {
        return false;
    };
    let time = time.max(0.0);
    /// The one thing `hold` has of `list`, moved by `carry`.
    fn carried<T: Thing>(
        hold: &mut Hold<T>,
        list: Option<&mut Vec<T>>,
        carry: impl FnOnce(&mut T),
    ) -> bool {
        let Some(list) = list else {
            return false;
        };
        let held = hold.at(list).and_then(|held| held.first().map(|(i, _)| *i));
        let Some(at) = held else {
            return false;
        };
        carry(&mut list[at]);
        hold.follow(list, &[at]);
        true
    }
    let starts = |s: &mut Span| s.start = time.min(s.end - 1.0);
    let ends = |s: &mut Span| s.end = time.max(s.start + 1.0);
    match grip {
        Grip::Marker => carried(&mut editor.held_marker, editor.markers.as_mut(), |m| {
            m.time = time;
        }),
        Grip::SpanStart => carried(&mut editor.held_span, editor.spans.as_mut(), starts),
        Grip::SpanEnd => carried(&mut editor.held_span, editor.spans.as_mut(), ends),
        Grip::PunchStart => carried(&mut editor.held_punch, Some(&mut editor.punch), starts),
        Grip::PunchEnd => carried(&mut editor.held_punch, Some(&mut editor.punch), ends),
        Grip::Change => carried(&mut editor.held_change, editor.changes.as_mut(), |c| {
            c.time = time;
        }),
    }
}

/// **The hand let go of `grip`**: what it carried stands where it left it until
/// it is answered, or, `lost`, the ruler says that it is no longer there.
pub(super) fn grip_gone(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    grip: Grip,
    moved: bool,
) {
    let Some(editor) = host
        .tree_unmarked(def_id)
        .and_then(|t| t.find_mut(id))
        .and_then(|w| w.kind.editor_mut())
    else {
        return;
    };
    let mut change = None;
    let (lost, what, why) = match grip {
        Grip::Marker => {
            let lost = editor.held_marker.lost();
            editor.held_marker.let_go(moved);
            (lost, "markers", "the marker in the hand is no longer there")
        }
        Grip::SpanStart | Grip::SpanEnd => {
            let lost = editor.held_span.lost();
            editor.held_span.let_go(moved);
            (lost, "spans", "the section in the hand is no longer there")
        }
        Grip::PunchStart | Grip::PunchEnd => {
            let lost = editor.held_punch.lost();
            editor.held_punch.let_go(moved);
            (lost, "punch", "the punch in the hand is no longer there")
        }
        Grip::Change => {
            let lost = editor.held_change.lost();
            // told by its place, which is the one it has in the list now
            let changes = editor.changes.as_deref().unwrap_or_default();
            let at = editor.held_change.at(changes);
            change = at.and_then(|held| held.first().map(|(i, _)| (*i, changes[*i].time)));
            editor.held_change.let_go(moved);
            let why = "the change in the hand is no longer there";
            (lost, crate::host::changes::CARRIED, why)
        }
    };
    if lost {
        let said = crate::host::widget::element::refusal(what, why);
        emit(host, out, def_id, id, said);
    } else if moved {
        match change {
            Some((i, time)) => {
                let tag = crate::host::changes::CARRIED;
                tell_change(host, out, (def_id, id), tag, i, Some(time));
                out.push(GestureEffect::Redraw(def_id));
            }
            None => report_grip(host, out, def_id, id, grip),
        }
        if !host.answers(id) {
            host.hand_answered(def_id, id);
        }
    }
}

/// **The ruler's list `grip` is in, reported** as it stands now: the
/// markers, the spans or the punch.
fn report_grip(host: &mut Host, out: &mut Vec<GestureEffect>, def_id: i32, id: i32, grip: Grip) {
    let Some(editor) = host.widget_kind(def_id, id).and_then(|k| k.editor()) else {
        return;
    };
    match grip {
        Grip::Marker => {
            let mut markers = editor.marks().to_vec();
            markers.sort_by(|a, b| a.time.total_cmp(&b.time));
            set_markers(host, out, def_id, id, markers);
        }
        Grip::SpanStart | Grip::SpanEnd => {
            let spans = editor.spans.clone().unwrap_or_default();
            set_spans(host, out, def_id, id, spans);
        }
        Grip::PunchStart | Grip::PunchEnd => {
            let args = crate::host::markers::punch_report(&editor.punch);
            emit(host, out, def_id, id, args);
            out.push(GestureEffect::Redraw(def_id));
        }
        // told alone, as it was let go
        Grip::Change => {}
    }
}

/// Writes the widget's spans and reports them: the flat `start end label
/// color` list, the same shape a `/gui_set spans` takes, in the order the
/// owner stated them.
pub(super) fn set_spans(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    spans: Vec<crate::host::widget::Span>,
) {
    let args = crate::host::markers::spans_report(&spans);
    if let Some(editor) = host
        .window_def_mut(def_id)
        .and_then(|t| t.find_mut(id))
        .and_then(|w| w.kind.editor_mut())
    {
        editor.spans = Some(spans);
    }
    emit(host, out, def_id, id, args);
    out.push(GestureEffect::Redraw(def_id));
}

/// Writes the widget's markers and reports them: the flat `time label color`
/// list, the same shape a `/gui_set markers` takes and a `/gui_query` gives
/// back -- **the time and the text are what the owner is handed**, and what it
/// stores against its own document.
pub(super) fn set_markers(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    markers: Vec<crate::host::widget::Marker>,
) {
    let Some(editor) = host
        .window_def_mut(def_id)
        .and_then(|t| t.find_mut(id))
        .and_then(|w| w.kind.editor_mut())
    else {
        return;
    };
    editor.markers = Some(markers);
    let args = crate::host::markers::report(editor.marks());
    emit(host, out, def_id, id, args);
    out.push(GestureEffect::Redraw(def_id));
}

/// **Where a key gesture acts**, in the units of the axis widget `id` is on, or
/// `None` where it is on no navigation group and nowhere a cut or a paste could
/// land.
///
/// The **position cursor** -- the line a click on the ruler placed -- because
/// that is the one a hand put somewhere on purpose: a cut and a paste land where
/// the reader is, not where the music happens to have got to. Where none has
/// been placed it falls back to the playhead ([`GroupState::head_at`]), so a
/// window that has only ever been played still answers with a position rather
/// than refusing the key.
///
/// [`GroupState::head_at`]: super::super::timeline::GroupState::head_at
pub(super) fn cursor_of(host: &Host, ctx: &GestureCtx, id: i32) -> Option<f64> {
    let key = host.timeline_key(id)?;
    let state = host.timelines().state(key)?;
    if state.cursor >= 0.0 {
        return Some(state.cursor);
    }
    state.head_at(ctx.clocks.at(Some(id)))
}

/// The time range swept on the axis widget `id` is on, `(start, length)` in
/// its units: what a verb over a range acts on, read as the cursor is.
pub(super) fn range_of(host: &Host, id: i32) -> Option<(f64, f64)> {
    host.timelines().state(host.timeline_key(id)?)?.selection()
}

/// The transport's cursor at an **exact** position, rather than at the one a
/// pixel names: what a click on a marker means, since a marker is the moment it
/// was placed at and not the pixel it is drawn on.
pub(super) fn locate_at(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    id: i32,
    pos: f64,
) {
    // **Two cursors, and this is the one that is placed.** The mark goes where
    // the hand pointed and the music is left alone: the playhead is never
    // placed, it starts from here and, while the transport runs, it is the
    // engine's own position. So a click mid-playback moves the mark and
    // nothing else. The `"locate"` below tells the owner where the reader put
    // it -- the host owns where the cursor *is*, the owner owns what it means.
    let roots = host.set_timeline_cursor(id, pos);
    // What the owner is told is the mark as placed, on its sample, and as a
    // double: an `f32` holds a whole sample only up to 2^24 of them.
    let placed = host
        .timeline_key(id)
        .and_then(|key| host.timelines().state(key))
        .map_or(pos, |state| state.cursor);
    report(
        host,
        out,
        ctx.def_id,
        id,
        vec![OscType::String("locate".into()), frames_arg(placed)],
    );
    // **The play cursor goes with it while nothing plays**: it is the
    // transport's position, so the monitor's transport is cued there. A window
    // whose owner plays it cues its own, on the `"locate"` above.
    if !host.window_plays(ctx.def_id) {
        host.cue_monitor(id, placed.max(0.0) as u64);
    }
    parts_all(out, &roots);
    out.push(GestureEffect::Parts(ctx.def_id));
}

/// **A time written where a mark of ruler `id`'s axis is shown**
/// ([`Element::shows`]), in seconds: the position cursor put there, or the
/// selection given that edge or that length -- told by the ruler as the same
/// gesture on it is, a step of a drag (`shown.held`) as a sweep under way and
/// anything else as one let go.
///
/// **An edge pushes the other one it passes**, so an end typed after a start
/// past the old end is an end like any other; and an empty selection is the
/// position cursor, which its edges then are, so a length typed with nothing
/// selected selects from there. What lands out of sight is brought into view
/// ([`show_place`]).
///
/// [`Element::shows`]: crate::host::widget::Element::shows
pub(super) fn put_mark(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    id: i32,
    shown: Shown,
    secs: f64,
) {
    let Some((key, (state, rate))) = host.timeline_key(id).and_then(|key| {
        let groups = host.timelines();
        Some((key, groups.state(key).zip(groups.rate(key))?))
    }) else {
        return;
    };
    let far = host.timeline_far(key);
    let at = (secs * rate).round().clamp(0.0, far);
    let (from, len) = state
        .selection()
        .unwrap_or((state.cursor().unwrap_or(0.0), 0.0));
    let to = from + len;
    let (start, end) = match shown.what {
        Shows::SelStart if len > 0.0 => (at, to.max(at)),
        Shows::SelEnd => (from.min(at), at),
        Shows::SelLen => (
            from,
            (from + (secs * rate).round()).clamp(from, far.max(from)),
        ),
        Shows::Playhead | Shows::SelStart => (at, at),
        Shows::Tempo | Shows::Meter | Shows::Markers => return,
    };
    if shown.what == Shows::Playhead {
        // as a click on the ruler: a place in the view, so a range is over
        let_go_range(host, out, ctx.def_id, id);
        locate_at(host, out, ctx, id, at);
    } else if end > start {
        // a sweep is told by the samples it passed over, the last one in
        set_selection(host, out, ctx.def_id, id, start, end - 0.5, None);
        if !shown.held {
            let_go_selection(host, out, ctx.def_id, id);
        }
    } else {
        let_go_range(host, out, ctx.def_id, id);
        locate_at(host, out, ctx, id, start);
    }
    if shown.held {
        return;
    }
    let seen = if shown.what == Shows::SelStart || shown.what == Shows::Playhead {
        start
    } else {
        end
    };
    show_place(host, out, ctx.def_id, id, seen);
}

/// **The position cursor put at `pos` and brought into view**: what choosing
/// a place by its name does, which may be far from what is seen. A click in
/// every other way, so it lets go of a time range.
pub(super) fn go_to(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    id: i32,
    pos: f64,
) {
    let_go_range(host, out, ctx.def_id, id);
    locate_at(host, out, ctx, id, pos);
    show_place(host, out, ctx.def_id, id, pos);
}

/// **The position cursor, put at `secs` by the owner of the window**, brought
/// into view on what draws it in `id`: a time axis, or an element that places
/// a time on a drawing of its own ([`Element::time_place`]), by the planes
/// that pan it.
///
/// [`Element::time_place`]: crate::host::widget::Element::time_place
pub(crate) fn show_placed(
    host: &mut Host,
    ctx: &GestureCtx,
    id: i32,
    secs: f64,
) -> Vec<GestureEffect> {
    let mut out = Vec::new();
    match host.timeline_key(id).and_then(|k| host.timelines().rate(k)) {
        Some(rate) => show_place(host, &mut out, ctx.def_id, id, (secs * rate).round()),
        None if host.cursor_in_view(ctx.def_id) => {
            let place = |p: &crate::host::layout::Placed<'_>| {
                p.widget.kind.as_element()?.time_place(p.rect, secs)
            };
            super::focus::reveal(host, &mut out, ctx, id, place, Some(LEAD as f32));
        }
        None => {}
    }
    out
}

/// How much of the view is before a place it is moved to, as a page turned to
/// it.
const LEAD: f64 = 0.25;

/// The view of `id`'s axis moved to where `pos` is seen, at the zoom it has;
/// nothing where it is in sight, or where the reader chose that the view
/// stays ([`Host::cursor_in_view`]).
pub(super) fn show_place(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    pos: f64,
) {
    if !host.cursor_in_view(def_id) {
        return;
    }
    let Some((view, span, _)) = group_view(host, id) else {
        return;
    };
    if !(view..=view + span).contains(&pos) {
        let start = (pos - span * LEAD).max(0.0);
        set_timeline(host, out, def_id, id, start, span);
    }
}

/// Places the **position cursor**: the timeline position under the pointer
/// becomes the group's, drawn at once on every lane so the click lands where
/// you see it, and leaves as `/gui_event <id> "locate" <position>` -- where the
/// owner starts a playback from and where a paste of its own would land.
pub(super) fn locate_timeline(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    id: i32,
    body: Rect,
    cx: f64,
) {
    let Some((start, len, _total)) = group_view(host, id) else {
        return;
    };
    let pos = interact::sample_at(start, len, body.x as f64, body.w as f64, cx).max(0.0);
    locate_at(host, out, ctx, id, pos);
}

pub(super) fn pan_timeline(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    start: f64,
    dx_fraction: f64,
) {
    let Some((_, len, _)) = group_view(host, id) else {
        return;
    };
    let before = group_view(host, id);
    let roots = host.pan_timeline(id, start - dx_fraction * len);
    if !group_view_moved(host, id, before) {
        return;
    }
    emit_view(host, out, def_id, id);
    redraw_all(out, &roots);
}

/// Shows `[start, start + len)` of timeline view `id`'s group, reported as
/// every move of it is, when it moved.
pub(super) fn set_timeline(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    start: f64,
    len: f64,
) {
    let before = group_view(host, id);
    let roots = host.set_timeline_view(id, Some(start), Some(len));
    if !group_view_moved(host, id, before) {
        return;
    }
    emit_view(host, out, def_id, id);
    redraw_all(out, &roots);
}

/// How near a lane body's edge (device pixels) a held clip drag starts pulling
/// the view along with it.
pub(super) const EDGE_MARGIN: f64 = 28.0;

/// How much of the visible window one second pinned against the edge scrolls.
/// Deliberately a *fraction of the window* rather than a pixel rate: zoomed in,
/// a clip must still travel at a usable speed, and zoomed out the same gesture
/// must not fly off past the content.
pub(super) const EDGE_SCROLL_PER_SEC: f64 = 0.9;

/// Writes timeline view `id`'s vertical display window (clamped) into its
/// editor props and emits the `"view_y" y_start y_len` event -- the vertical
/// sibling of [`emit_view`]'s range.
pub(super) fn set_y_view(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    start: f64,
    len: f64,
) {
    let headroom = host
        .widget_kind(def_id, id)
        .and_then(WidgetKind::editor)
        .map_or(1.0, |e| e.y_headroom);
    let mut axis =
        crate::viewport::Axis::normalized(crate::viewport::Unit::Norm).with_headroom(headroom);
    axis.set_span(start, len);
    let (start, len) = axis.span();
    let mut moved = true;
    if let Some(editor) = host
        .window_def_mut(def_id)
        .and_then(|t| t.find_mut(id))
        .and_then(|w| w.kind.editor_mut())
    {
        moved = window_moved((editor.y_start, editor.y_len), (start, len));
        (editor.y_start, editor.y_len) = (start, len);
    }
    if !moved {
        return;
    }
    report(
        host,
        out,
        def_id,
        id,
        vec![
            OscType::String("view_y".into()),
            OscType::Float(start as f32),
            OscType::Float(len as f32),
        ],
    );
    out.push(GestureEffect::Redraw(def_id));
}

/// The [`FreqAxis`] of the widget a hit landed on, if it navigates one -- the
/// widget's own answer, since where the picture sits inside its rectangle is
/// its region split and not the machine's.
pub(super) fn freq_axis(host: &Host, ctx: &GestureCtx, hit: &interact::Hit) -> Option<FreqAxis> {
    hit.kind
        .freq_axis(hit.rect, host.metrics_for(ctx.def_id), ctx.sample_rate)
}

/// The [`ValueAxis`] a sweep on `frame` may restrict itself on: the hit
/// widget's own answer, and only where that widget *is* the container being
/// swept.
///
/// The guard is what keeps the second axis honest rather than approximately
/// right. A view addressed directly measures what it draws, so the value under
/// the pointer is its own; a lane of clips is a container whose contents each
/// have an axis, and which of them a marquee across three clips would be
/// restricting is a question with no answer yet. So a lane's sweep stays the
/// one-axis sweep it was, and says so by declining rather than by guessing.
pub(super) fn value_axis(
    host: &Host,
    ctx: &GestureCtx,
    frame: &interact::Frame,
    hit: &interact::Hit,
) -> Option<ValueAxis> {
    if frame.id != Some(hit.id) {
        return None;
    }
    hit.kind.value_axis(
        hit.rect,
        hit.indent,
        host.metrics_for(ctx.def_id),
        ctx.rows(hit.id, &hit.kind),
    )
}

/// How far a view window has to move to count as having moved.
///
/// Not a fudge but the resolution the question is asked at. A normalized window
/// spans a body of at most a few thousand pixels, so a billionth of it is a
/// millionth of a pixel; a timeline window is measured in whole samples, so a
/// billionth of one is nothing either. In both units this is float noise rather
/// than a movement -- and it matters because a bound that is itself a function
/// of the window's position converges to it by last bits rather than landing on
/// it, and each of those last bits would otherwise be an event.
const VIEW_EPSILON: f64 = 1e-9;

/// Whether a view window actually moved, past [`VIEW_EPSILON`].
///
/// **A gesture that moves nothing says nothing.** An axis pressed against a
/// bound goes on receiving wheel steps and drag motion, and re-emitting the
/// window it already had fills a script's event stream with a view that never
/// changed -- the reader turning the wheel at the end of an axis is not asking
/// anything, and the script should not be told they were.
fn window_moved(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() > VIEW_EPSILON || (a.1 - b.1).abs() > VIEW_EPSILON
}

/// The narrowest window spectrum `id`'s frequency axis may be **asked** for at
/// a window starting at `start`: the display width of a handful of its own
/// analysis bins.
///
/// A zoom needs it as a number, because a zoom that overshot the floor and was
/// clamped afterwards would have anchored a window narrower than the one it
/// ends up with, sliding the picture sideways at every step. Everyone else
/// wants the window it produces, which is
/// [`SignalElement::freq_window`](crate::host::elements::signal::SignalElement::freq_window).
pub(super) fn freq_min_span(
    host: &Host,
    def_id: i32,
    id: i32,
    sample_rate: f64,
    start: f64,
) -> f64 {
    host.widget_kind(def_id, id)
        .and_then(|kind| kind.freq_min_span(sample_rate, start))
        .unwrap_or(crate::viewport::MIN_SPAN)
}

/// The window spectrum `id` is **showing**: its request opened up to what the
/// analysis resolves there.
pub(super) fn freq_window(
    host: &Host,
    def_id: i32,
    id: i32,
    sample_rate: f64,
) -> Option<(f64, f64)> {
    host.widget_kind(def_id, id)?
        .freq_window_of(sample_rate, None)
}

/// The length spectrum `id`'s frequency window was last **asked** for, which is
/// what a pan carries along: a pan moves an axis, and moving one is no reason
/// to spend the zoom the reader set on it.
fn asked_x_len(host: &Host, def_id: i32, id: i32) -> f64 {
    host.widget_kind(def_id, id)
        .and_then(WidgetKind::editor)
        .map_or(1.0, |e| e.x_view().1)
}

/// Pans spectrum `id`'s frequency window to `start`, keeping the length that
/// was asked for rather than the wider one the floor may be granting where the
/// window currently sits.
///
/// The distinction is the whole of why the two are kept apart: a pan down a log
/// axis has to open the window (four bins at 100 Hz are a quarter of the axis),
/// and writing that opening back would make the pan spend the zoom -- the way
/// up would then arrive somewhere nobody asked to be, and one gesture would no
/// longer undo itself.
pub(super) fn pan_x_view(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    start: f64,
    sample_rate: f64,
) {
    let len = asked_x_len(host, def_id, id);
    set_x_view(host, out, def_id, id, start, len, sample_rate);
}

/// Writes spectrum `id`'s **frequency** window -- the request, clamped through
/// the same normalized axis the vertical one uses -- and emits the
/// `"view_x" start len` event carrying the window that request produces. The
/// horizontal sibling of [`set_y_view`], and deliberately not the group's
/// `"view"`: this window belongs to the element, so nothing else moves with it.
///
/// A request that shows the reader exactly what they are already looking at is
/// **not written down**. It is the wheel at the end of an axis: it asks for a
/// window the axis cannot give, so the one already there stands -- and with it
/// the length the reader chose where it *was* available, which the axis will
/// hand back the moment the pan returns somewhere it fits.
pub(super) fn set_x_view(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    start: f64,
    len: f64,
    sample_rate: f64,
) {
    let mut axis = crate::viewport::Axis::normalized(crate::viewport::Unit::Norm);
    axis.set_span(start, len);
    let (start, len) = axis.span();
    let shown = match (
        freq_window(host, def_id, id, sample_rate),
        host.widget_kind(def_id, id)
            .and_then(|kind| kind.freq_window_of(sample_rate, Some((start, len)))),
    ) {
        (Some(before), Some(after)) if !window_moved(before, after) => return,
        (_, after) => after.unwrap_or((start, len)),
    };
    if let Some(editor) = host
        .window_def_mut(def_id)
        .and_then(|t| t.find_mut(id))
        .and_then(|w| w.kind.editor_mut())
    {
        (editor.x_start, editor.x_len) = (start, len);
    }
    report(
        host,
        out,
        def_id,
        id,
        vec![
            OscType::String("view_x".into()),
            OscType::Float(shown.0 as f32),
            OscType::Float(shown.1 as f32),
        ],
    );
    out.push(GestureEffect::Redraw(def_id));
}

/// Anchor-preserving zoom of a spectrum's frequency axis: `anchor` is the
/// cursor's position across the body (0 = its left edge, 1 = its right), so
/// the frequency under the pointer stays under it.
pub(super) fn zoom_freq(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    axis: FreqAxis,
    cx: f64,
    factor: f64,
) {
    let sample_rate = axis.sample_rate;
    let anchor = ((cx - axis.body.x as f64) / axis.body.w.max(1.0) as f64).clamp(0.0, 1.0);
    let mut a = crate::viewport::Axis::normalized(crate::viewport::Unit::Norm);
    // The floor belongs to the *zoom*, not only to the write: clamping it
    // afterwards would keep the anchor of a window narrower than the floor, so
    // every further step at the bottom would slide the picture sideways instead
    // of standing still.
    a.set_min_span(freq_min_span(host, def_id, id, sample_rate, axis.start));
    a.set_span(axis.start, axis.len);
    a.zoom(factor, anchor);
    let (start, len) = a.span();
    set_x_view(host, out, def_id, id, start, len, sample_rate);
}

/// **Where a spectrum's decibel axis is held under `cy`**: the height across
/// the row under it, `0` at its bottom and `1` at its top -- the anchor
/// [`zoom_timeline_y`] keeps still, so the level under the cursor stays there.
pub(super) fn db_anchor(axis: &FreqAxis, cy: f64) -> f64 {
    let row = db_row(axis, cy);
    1.0 - ((cy - row.y as f64) / row.h.max(1.0) as f64).clamp(0.0, 1.0)
}

/// The row of a spectrum's body under `cy`: its channel's, where a stored
/// spectrum stacks them.
pub(super) fn db_row(axis: &FreqAxis, cy: f64) -> Rect {
    let rows = axis.rows.max(1);
    crate::host::bands::channel_rect(
        axis.body,
        rows,
        crate::host::bands::channel_at(axis.body, rows, cy),
    )
}

/// Anchor-preserving vertical zoom of timeline view `id`: `anchor` in display
/// coordinates (0 = lane bottom, 1 = lane top).
pub(super) fn zoom_timeline_y(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    factor: f64,
    anchor: f64,
) {
    let Some((y0, ylen)) = host
        .widget_kind(def_id, id)
        .and_then(WidgetKind::editor)
        .map(|e| e.y_view())
    else {
        return;
    };
    let headroom = host
        .widget_kind(def_id, id)
        .and_then(WidgetKind::editor)
        .map_or(1.0, |e| e.y_headroom);
    let mut axis =
        crate::viewport::Axis::normalized(crate::viewport::Unit::Norm).with_headroom(headroom);
    axis.set_span(y0, ylen);
    axis.zoom(factor, anchor);
    let (start, len) = axis.span();
    set_y_view(host, out, def_id, id, start, len);
}

/// **Scrolls the vertical of view `id` to `to`** pixels from its top, seen
/// through `area`: where its bar was dragged (`chrome::bars`). A stack of
/// rows is the element's own scroll; a roll's pitches are its vertical
/// window, reported as every move of it is.
pub(super) fn scroll_vertical(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    area: Rect,
    to: f64,
) {
    let pitches = host
        .widget_kind(def_id, id)
        .filter(|kind| kind.wheel_pans_y())
        .and_then(WidgetKind::editor)
        .map(|e| e.y_view());
    if let Some((_, len)) = pitches {
        let start = 1.0 - len - to * len / f64::from(area.h.max(1.0));
        set_y_view(host, out, def_id, id, start, len);
        return;
    }
    set_lanes(host, out, def_id, id, to as f32);
}

/// Scrolls the stack of rows view `id` holds to `to` pixels from its top.
pub(super) fn set_lanes(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    to: f32,
) {
    let m = *host.metrics_for(def_id);
    let moved = host
        .window_def_mut(def_id)
        .and_then(|t| t.find_mut(id))
        .and_then(|w| w.kind.as_element_mut())
        .is_some_and(|el| el.set_lane_scroll(to, &m));
    if moved {
        host.share_channels(def_id, Some(id));
        out.push(GestureEffect::Redraw(def_id));
    }
}

/// **Scrolls a view's vertical window** by `fraction` of its own length, up
/// for a positive one, clamped into the axis like every move of it.
pub(super) fn pan_timeline_y(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    fraction: f64,
) {
    let Some((y0, ylen)) = host
        .widget_kind(def_id, id)
        .and_then(WidgetKind::editor)
        .map(|e| e.y_view())
    else {
        return;
    };
    let start = (y0 + fraction * ylen).clamp(0.0, (1.0 - ylen).max(0.0));
    set_y_view(host, out, def_id, id, start, ylen);
}

/// **What `steps` notches of the wheel multiply the span seen by**: up is
/// closer, on either axis.
pub(super) fn wheel_zoom(steps: f64) -> f64 {
    0.85f64.powf(steps)
}

pub(super) fn zoom_timeline(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    body: Rect,
    cx: f64,
    factor: f64,
) {
    let anchor = ((cx - body.x as f64) / body.w.max(1.0) as f64).clamp(0.0, 1.0);
    zoom_group(host, out, def_id, id, factor, anchor);
}

/// The zoom of view `id`'s group about `anchor`, a fraction of what it shows,
/// reported when it moved.
pub(super) fn zoom_group(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    id: i32,
    factor: f64,
    anchor: f64,
) {
    let before = group_view(host, id);
    let roots = host.zoom_timeline(id, factor, anchor);
    if !group_view_moved(host, id, before) {
        return;
    }
    emit_view(host, out, def_id, id);
    redraw_all(out, &roots);
}

/// Whether view `id`'s group window differs from the `before` snapshot -- the
/// timeline sibling of [`window_moved`], in samples rather than normalized
/// units.
fn group_view_moved(host: &Host, id: i32, before: Option<(f64, f64, usize)>) -> bool {
    match (before, group_view(host, id)) {
        (Some(a), Some(b)) => window_moved((a.0, a.1), (b.0, b.1)),
        (a, b) => a.is_some() != b.is_some(),
    }
}
