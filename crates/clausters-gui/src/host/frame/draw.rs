//! What one frame *draws*: the mesh passes over the collected items.
//!
//! Three passes, in the order the picture is built. The live one reads sources
//! that change every frame (a shared-memory bus, a rolling scope history, a tap
//! window); the timeline one draws the editor views, their rulers and their
//! overlay chrome; the static one draws what is already fixed in the tree
//! (plots, envelopes, node trees, and the menu popup on top of everything).
//! Each works from the items [`super::items`] copied out, never from the host
//! tree.

use super::*;
use crate::host::chrome;
use crate::host::graphics::controls;
use crate::host::graphics::selection;
use crate::host::graphics::signal::layers::{Domain, Paint};
use crate::host::menubar;
use crate::host::motion;
use crate::host::popup;
use crate::host::widget::RulerDir;
use clausters_gui_draw::metrics::Elevation;

/// A position line on a time axis, shared by panes and standalone views.
fn draw_time_line(d: &mut Draw, body: Rect, nav: &View, pos: Option<f64>, color: [f32; 4]) {
    let Some(pos) = pos.filter(|p| *p >= nav.start && *p <= nav.start + nav.len) else {
        return;
    };
    let x = sample_to_x(pos, nav, body);
    d.mesh
        .rect(Rect::new(x, body.y, d.m.trace_w, body.h), color);
}

/// Draws the time-ruler strip under `body` for the visible `nav` window
/// (aligned with the body, so its ticks sit under the samples they label even
/// when a vertical ruler indents the body). `end` is where the axis ends, in
/// samples: what the window is moved over up to, or `f64::INFINITY` for an
/// axis nothing ends. **A file is finite, so a ruler never shows a duration
/// it does not have**: an axis that ends at 0, a take of no samples, shows its
/// start alone (`origin_ticks`, in [`ruler`]).
pub(crate) fn draw_time_ruler(
    d: &mut Draw,
    rect: Rect,
    body: Rect,
    nav: &View,
    rate: f64,
    editor: &EditorProps,
    end: f64,
) {
    if !editor.strip() {
        return;
    }
    let strip = ruler_strip(rect, body);
    if strip.h <= 2.0 || strip.w <= 0.0 {
        return;
    }
    // **the strip's lanes**, stacked away from the ticks: one for each kind
    // the axis states, and the ticks in the row that is left
    let split = editor.split_strip(strip, d.m);
    // each lane on a grey of its own, alternating as a roll's rows do, over
    // the axis' body as a roll's rows are over its grid
    for (k, (_, lane)) in split.lanes.iter().enumerate() {
        let over = Rect::new(body.x, lane.y, body.w, lane.h).intersect(*lane);
        d.mesh.rect(over, ruler::lanes::ground(k, d.theme));
    }
    if let (Some(lane), Some(spans)) = (split.lane(ruler::lanes::Lane::Spans), &editor.spans) {
        draw_spans(d, lane, nav, spans);
    }
    if let (Some(lane), Some(changes)) = (split.lane(ruler::lanes::Lane::Changes), &editor.changes)
    {
        crate::host::changes::draw(d, lane, nav, changes);
    }
    for punch in &editor.punch {
        draw_punch(d, split.ticks, nav, punch);
    }
    ruler::Ruler::new(time_scale(editor, rate, end <= 0.0), editor.dir)
        .over_axis((0.0, end))
        .draw(
            d,
            split.ticks,
            split.ticks,
            (nav.start, nav.len),
            ruler::Shared::default(),
        );
    if let Some(k) = split
        .lanes
        .iter()
        .position(|(l, _)| *l == ruler::lanes::Lane::Markers)
    {
        let (_, lane) = split.lanes[k];
        crate::host::markers::draw(
            d,
            (lane, ruler::lanes::ground(k, d.theme)),
            split.ticks,
            nav,
            editor.marks(),
            editor.dir,
        );
    }
}

/// **Where a recording is kept, on the row of the ticks**: the span in the ink
/// of what is recorded, under the numbers, with a line where it starts and
/// where it ends, which a hand moves.
fn draw_punch(d: &mut Draw, ticks: Rect, nav: &View, punch: &crate::host::widget::Span) {
    let (mesh, m, theme) = d.parts();
    let x_of = |t: f64| ticks.x + ticks.w * ((t - nav.start) / nav.len.max(1e-9)) as f32;
    let (x0, x1) = (x_of(punch.start), x_of(punch.end));
    let (l, r) = (x0.max(ticks.x), x1.min(ticks.x + ticks.w));
    if r <= l {
        return;
    }
    let ink = theme.warn;
    mesh.rect(
        Rect::new(l, ticks.y, r - l, ticks.h),
        clausters_gui_draw::theme::with_alpha(ink, 0.35),
    );
    let edge = m.divider_w * 2.0;
    for x in [x0, x1 - edge] {
        if x >= ticks.x && x + edge <= ticks.x + ticks.w {
            mesh.rect(Rect::new(x, ticks.y, edge, ticks.h), ink);
        }
    }
}

/// **A lane for spans along the edge of `strip` away from the side `dir`
/// faces, and what is left of it**: a ruler's lane ([`ruler::lanes`]), which a
/// curve's row draws its regions in along its top.
pub(crate) fn span_lane(m: &Metrics, strip: Rect, dir: RulerDir) -> (Rect, Rect) {
    let lane = ruler::lanes::Lane::Spans;
    let split = ruler::lanes::split(strip, dir, &[lane], m);
    let none = Rect::new(strip.x, strip.y, strip.w, 0.0);
    (split.lane(lane).unwrap_or(none), split.ticks)
}

/// **The spans over the visible window**, each a placed object's box in the
/// lane -- its fill, an edge where it starts and where it ends -- with its
/// name inside it from its start, shortened to the part of it in view.
pub(crate) fn draw_spans(
    d: &mut Draw,
    lane: Rect,
    nav: &View,
    spans: &[crate::host::widget::Span],
) {
    let (mesh, metrics, theme) = d.parts();
    let scale = metrics.caption_scale;
    let edge = metrics.divider_w;
    let x_of = |t: f64| lane.x + lane.w * ((t - nav.start) / nav.len.max(1e-9)) as f32;
    for span in spans {
        let (x0, x1) = (x_of(span.start), x_of(span.end));
        if x1 <= lane.x || x0 >= lane.x + lane.w {
            continue;
        }
        let (l, r) = (x0.max(lane.x), x1.min(lane.x + lane.w));
        let ink = span
            .color
            .as_deref()
            .and_then(clausters_gui_draw::theme::Tint::parse)
            .map(|tint| tint.on(theme));
        let fill = ink.map_or(theme.object_fill, |c| {
            clausters_gui_draw::theme::with_alpha(c, 0.35)
        });
        let line = ink.unwrap_or(theme.object_edge);
        mesh.rect(Rect::new(l, lane.y, r - l, lane.h), fill);
        for x in [x0, x1 - edge] {
            if x >= lane.x && x + edge <= lane.x + lane.w {
                mesh.rect(Rect::new(x, lane.y, edge, lane.h), line);
            }
        }
        let pad = edge + metrics.divider_w * 2.0;
        let y = lane.y + ((lane.h - font::height(scale)) * 0.5).max(0.0);
        let room = (r - l - 2.0 * pad).max(0.0);
        font::text_ellipsis(mesh, &span.label, l + pad, y, room, scale, theme.text);
    }
}

/// **Where the ruler strip is**, given the widget's rect and the body it is
/// reserved under -- the one derivation, read by the drawing and by the gesture
/// that puts a marker on it, so what is clicked is what was drawn.
pub(crate) fn ruler_strip(rect: Rect, body: Rect) -> Rect {
    Rect::new(body.x, body.y + body.h, body.w, (rect.h - body.h).max(0.0))
}

/// **How near either end of a time ruler's strip its picture is pinned to
/// the strip**: a marker's tag and a span's name are kept in sight, so a
/// scroll draws that much of each end again rather than moving it. A tick's
/// label moves with the axis.
pub(crate) fn ruler_pinned(m: &Metrics) -> f32 {
    16.0 * font::height(m.caption_scale)
}

/// The ticks of a trace's vertical strip, over the value domain its geometry
/// was built through and the visible window `(y0, y_len)`.
///
/// **The amplitude axis *is* the full-scale domain.** `dbfs`, `bits` and
/// `percent` are units of full scale -- a rung at -6 dB or at 2^15 says nothing
/// over a range of, say, `[0, 400]` -- so an element that names a domain of its
/// own is ruled as a plain value axis instead, over the slice its window shows.
/// The default domain keeps the amplitude ladders untouched, which is every
/// view that has ever been drawn.
pub(crate) fn amp_or_value_scale(
    domain: (f32, f32),
    unit: RulerY,
    bit_depth: u32,
    (y0, y_len): (f64, f64),
) -> (ruler::Scale<'static>, (f64, f64)) {
    if domain == crate::waveform::DEFAULT_DOMAIN {
        return (ruler::Scale::Amplitude { unit, bit_depth }, (y0, y_len));
    }
    // The visible slice of the domain. `value_to_display` is affine, so a
    // value's fraction of this slice is exactly its fraction of the window --
    // the ticks land on the samples they name with no margin arithmetic here.
    let lo = crate::waveform::display_to_value(y0, domain.0, domain.1);
    let hi = crate::waveform::display_to_value(y0 + y_len, domain.0, domain.1);
    (
        ruler::Scale::Value {
            lo: lo as f64,
            hi: hi as f64,
        },
        (0.0, 1.0),
    )
}

/// The ticks [`amp_or_value_scale`] draws beside a row `row_h` tall.
#[cfg(test)]
fn amp_or_value_ticks(
    domain: (f32, f32),
    unit: RulerY,
    bit_depth: u32,
    row_h: f64,
    window: (f64, f64),
    m: &Metrics,
) -> Vec<ruler::Tick> {
    let (scale, window) = amp_or_value_scale(domain, unit, bit_depth, window);
    ruler::Ruler::new(scale, RulerDir::Right).ticks(window, row_h, m)
}

/// **The series a channel of one take is inked in.** Stacked, every channel
/// is the same take and is drawn in one colour: channels in colours of their
/// own read as separate tracks. Overlaid on one row they are told apart by
/// colour, which is the only thing that can tell them apart there.
fn channel_series(overlay: bool, ch: usize) -> usize {
    if overlay { ch } else { 0 }
}

/// What a timeline view's **vertical** axis measures, which is what its cursor
/// readout names. It used to be an `Option<(f64, FreqScale, f64)>` where
/// `None` silently meant "a waveform, in amplitude" -- and amplitude is the
/// default of a value domain, not the only one, so the absence had to become a
/// case that carries its own answer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Vertical {
    /// A trace over its value domain (`min`/`max`,
    /// [`crate::waveform::DEFAULT_DOMAIN`] for full-scale amplitude).
    Value((f32, f32)),
    /// A time-frequency texture: the Nyquist, the display scale and the log
    /// floor its shader maps through.
    Frequency(f64, FreqScale, f64),
}

/// How much of the ground covers a channel an edit does not act on.
const ASIDE: f32 = 0.6;

/// Which of [`selection::Vertical`]'s answers this view gives -- the one thing a
/// sweep asks that a view answers differently.
///
/// A trace measures a value and a texture a frequency, and a selection is
/// restricted on whichever it is, in that axis' own unit.
fn sweep_axis(
    editor: &EditorProps,
    vertical: Vertical,
    lanes: crate::host::bands::Lanes,
) -> selection::Vertical {
    match vertical {
        Vertical::Value(domain) => selection::Vertical::Value {
            domain,
            window: editor.y_view(),
            lanes,
        },
        Vertical::Frequency(nyquist, scale, f_lo) => selection::Vertical::Frequency {
            axis: (nyquist, scale, f_lo),
            window: editor.y_view(),
            lanes,
        },
    }
}

/// Draws the selection overlay and playhead of one timeline view -- both read
/// off `chrome`, its navigation group's shared state -- and answers what is
/// under the pointer when it is inside the body, which the status bar says
/// ([`crate::host::status`], "Under the pointer"). `channels` is the channel
/// count of the stacked layout (1 when overlaid), so the vertical reading is
/// computed within the channel's row under the cursor.
#[allow(clippy::too_many_arguments)] // one chrome pass, all inputs by value
pub(super) fn draw_editor_overlay(
    mesh: &mut Mesh,
    item: &TimelineItem,
    body: Rect,
    chrome: &GroupState,
    rate: f64,
    channels: usize,
    inputs: &FrameInputs,
    vertical: Vertical,
    theme: &Theme,
) -> Option<String> {
    let m = inputs.metrics;
    let nav = &chrome.nav;
    mesh.border(body, m.divider_w, theme.view_frame);
    // Selection: a translucent band with hard edges, clipped to the body -- the
    // half-sample rule and the edges are the shared routine's, not this pass'.
    //
    // **The band answers for both axes**, through the one routine every view
    // that lets a hand sweep one draws it with ([`graphics::selection`]):
    // restricted in value it is the rectangle the hand drew and not a
    // full-height wash, or the picture would say the whole signal is selected
    // where the selection holds a band of it.
    //
    // In a pane the plain stretch of time is the pane's, over every layer; a
    // band is on one layer's axis and a channel left out is a row of one
    // layer's, so that layer draws it and the pane does not
    // ([`banded_layer`]).
    let d = &mut Draw::new(mesh, m, theme);
    let axis = sweep_axis(&item.editor, vertical, item.look.lanes);
    let range = item.editor.value_range();
    if item.axis_owned || range.is_some() || item.look.lanes.aside != 0 {
        match (chrome.selection(), range, item.editor.sel_mask.as_deref()) {
            // a shape says itself what the rectangle that bounds it holds
            (Some(span), Some(range), Some(mask)) => {
                selection::draw_shape(d, body, nav, span, channels, range, mask, axis);
            }
            (span, range, _) => {
                selection::draw_span(d, body, nav, span, channels, range, axis);
            }
        }
    }
    if let Some(trail) = item.editor.drawn.as_deref() {
        selection::draw_trail(d, body, nav, channels, trail, axis);
    }
    // the brush in hand, as large as what it covers
    if let (Some(wide), Some(at), Vertical::Frequency(..)) =
        (item.brush, inputs.world.cursor, vertical)
        && body.contains(at.0, at.1)
    {
        let (lanes, n) = (item.look.lanes, channels.max(1));
        let row = lanes.rect(body, n, lanes.at(body, n, at.1 as f32));
        selection::draw_brush(d, at, wide, row.intersect(body));
    }
    // **The edit the hand is making, drawn over the picture and marked as
    // pending.** The samples under it has not changed -- the host owns no data
    // -- so this is the one thing on screen that is not what the document says.
    // It is drawn as a ring rather than a filled disc, and tethered to the
    // sample it replaces by a line, so what is read is *this value, moved from
    // there*, and not a sample that is simply somewhere else.
    // Only a view whose vertical is a *value* can hold one: a spectrogram's is
    // frequency, and a sample has no place on it.
    if let (Some(held), Vertical::Value(domain)) = (item.pending.as_ref(), vertical)
        && (held.end() as f64) > nav.start
        && (held.start as f64) < nav.start + nav.len
    {
        let n = channels.max(1);
        let row = item.look.lanes.rect(body, n, held.channel.min(n - 1));
        let (y0, y_len) = item.editor.y_view();
        let y_of = |v: f32| {
            let d = crate::waveform::value_to_display(v, domain.0, domain.1);
            let rel = 1.0 - ((d - y0) / y_len.max(f64::MIN_POSITIVE));
            row.y + (rel as f32) * row.h
        };
        let r = m.point_radius;
        // One sample or a whole stroke: the same drawing at two lengths. The
        // tethers go down first so the trace and its marks sit on top of them.
        let clamp = |y: f32| y.clamp(row.y, row.y + row.h);
        let mut prev: Option<[f32; 2]> = None;
        let dots = held.values.len() <= 512;
        for (i, (&v, &was)) in held.values.iter().zip(&held.previous).enumerate() {
            let frame = held.start + i;
            let x = sample_to_x(frame as f64, nav, body);
            if x < body.x || x > body.x + body.w {
                prev = None;
                continue;
            }
            let (y_new, y_old) = (clamp(y_of(v)), clamp(y_of(was)));
            mesh.line(
                [x, y_old],
                [x, y_new],
                m.divider_w,
                with_alpha(theme.selection, 0.55),
            );
            if let Some(q) = prev {
                mesh.line(q, [x, y_new], m.divider_w, theme.selection);
            }
            // A ring, not a filled disc: what is drawn is a value the hand is
            // holding and nobody has applied. Past a few hundred samples the
            // rings would be a solid band, so the stroke's own line carries it.
            if dots {
                mesh.disc(x, y_new, r * 1.15, theme.selection);
                mesh.disc(x, y_new, r * 0.5, theme.background);
            }
            prev = Some([x, y_new]);
        }
    }
    // **Two lines, and they mean two things.** The position cursor is where
    // the reader put the mark -- a click on the ruler and nothing else -- and it
    // is drawn here. The playhead is where the music is, and it is drawn over
    // it on the window's live layer ([`draw_timeline_heads`]): it is the one
    // part of this view a clock moves.
    if item.axis_owned {
        draw_time_line(
            &mut Draw::new(mesh, m, theme),
            body,
            nav,
            chrome.cursor(),
            theme.cursor,
        );
    }
    // **What is under the pointer**: time (per the ruler mode) plus
    // value/frequency (per the vertical unit / frequency scale) -- pure math
    // over the view mapping, within the channel's row under the cursor, said
    // on the status bar as every view's reading is. In a pane the reading is
    // the body in hand's, as its gutter is.
    if let Some((cx, cy)) = inputs.world.cursor
        && body.contains(cx, cy)
        && item.rules_y
    {
        let s = nav.start + nav.len * ((cx - body.x as f64) / body.w.max(1.0) as f64);
        let editor = &item.editor;
        let per_px = nav.len / rate / body.w.max(1.0) as f64;
        let time = ruler::readout(s, rate, time_unit(editor), per_px);
        let lanes = item.look.lanes;
        let row = lanes.rect(
            body,
            channels.max(1),
            lanes.at(body, channels.max(1), cy as f32),
        );
        let rel = ((cy - row.y as f64) / row.h.max(1.0) as f64).clamp(0.0, 1.0);
        // The cursor's height mapped through the visible vertical window into
        // an absolute display coordinate (0 = axis bottom) -- so the readout
        // names exactly what is under the cursor at any vertical zoom/pan.
        let (y0, y_len) = editor.y_view();
        let display = y0 + (1.0 - rel) * y_len;
        let text = match vertical {
            // Spectrogram: invert the shader's display->bin mapping at the
            // cursor's height for the frequency under it.
            Vertical::Frequency(nyquist, scale, f_lo) => {
                let f = ruler::display_to_hz(display, nyquist, scale, f_lo);
                match scale {
                    // a note axis names the note, and how far off it
                    crate::spectrogram::FreqScale::Note => format!(
                        "{time}  {}",
                        ruler::note_readout(f, ruler::tuning_of(nyquist, f_lo))
                    ),
                    _ => {
                        let places = (nyquist.round() as i64).to_string().len();
                        let hz = (f.round() as i64).to_string();
                        format!("{time}  {} Hz", font::padded(&hz, places))
                    }
                }
            }
            // A trace: the value at the cursor's height within its row, read
            // through the same domain the geometry was built with -- so the
            // readout names what is under the pointer whatever range the
            // element declared, and not an amplitude it never drew.
            Vertical::Value(domain) => {
                let v = crate::waveform::display_to_value(display, domain.0, domain.1);
                let v = v.clamp(domain.0.min(domain.1), domain.0.max(domain.1));
                let per_px = crate::waveform::value_per_display(domain.0, domain.1) * y_len
                    / row.h.max(1.0) as f64;
                let value = if domain == crate::waveform::DEFAULT_DOMAIN {
                    let (unit, bits) = (editor.ruler_y, editor.bit_depth);
                    font::padded(
                        &ruler::readout_amp(v as f64, unit, bits, per_px),
                        ruler::amp_places(unit, bits, per_px),
                    )
                } else {
                    // A named domain is a plain value axis (see
                    // `amp_or_value_ticks`), so its readout is the number.
                    ruler::fmt_decimal(v as f64, per_px)
                };
                format!("{time}  {value}")
            }
        };
        // a region of the spectrum, whole: its span and its band, and how far
        // the windows its edges fall in reach on each side
        let region = match (vertical, chrome.selection(), item.editor.value_range()) {
            (Vertical::Frequency(..), Some((start, len)), Some((low, high))) => {
                let secs = |at: f64| ruler::readout(at.max(0.0), rate, time_unit(editor), per_px);
                // the window an edit is made with, else the picture's
                let window = match editor.edit_window {
                    w if w > 0.0 => w,
                    _ => item.look.look.analysis.0 as f64,
                };
                format!(
                    "  region {} to {}, {} to {} Hz, windows {} ms past",
                    secs(start),
                    secs(start + len),
                    low.round() as i64,
                    high.round() as i64,
                    (window / rate.max(1.0) * 1000.0).round() as i64,
                )
            }
            _ => String::new(),
        };
        return Some(text + &region);
    }
    None
}

/// **A group's row: the sum of what reaches it**, a lane per channel, drawn
/// with the measures its boxes are drawn with, and each part's slot told what it
/// owes for the span the row shows of it, so a sum zoomed to the samples
/// reads samples while the tracks it sums are folded away.
fn draw_sum(
    mesh: &mut Mesh,
    item: &TimelineItem,
    def: &std::sync::Arc<crate::host::graphics::signal::sum::SumDef>,
    waveforms: &HashMap<SlotAt, WaveformSlot>,
    summed: &crate::host::graphics::signal::sum::Columns,
    inputs: &FrameInputs,
    th: &Theme,
) {
    use crate::host::graphics::signal::sum::{Sum, SumDef, SumSource};
    use crate::host::graphics::signal::trace::{Trace, TraceStyle, measure_color};
    use crate::host::widget::element::SlotKey;
    let (Some(local), body) = (item.placed, item.body) else {
        return;
    };
    let m = inputs.metrics;
    let resolved = |key: i64| {
        waveforms
            .get(&(item.id, SlotKey(key)))
            .filter(|s| s.view.num_channels() > 0)
    };
    let sum = Sum::resolve(
        def,
        (local.start, local.start + local.len),
        &|key| resolved(key).map(|s| Trace::Data(s.view.data())),
        summed,
        item.id,
    );
    if sum.parts.is_empty() {
        return;
    }
    let reach = super::Reach::of(inputs.world.timelines, group_key(item.id, item.editor.link));
    fn owe<'a>(
        def: &SumDef,
        span: (f64, f64),
        width: f64,
        resolved: &dyn Fn(i64) -> Option<&'a WaveformSlot>,
        reach: super::Reach,
    ) {
        for part in &def.parts {
            let Some((a, b)) = part.source_span(span.0, span.1) else {
                continue;
            };
            let share = width * (part.to.min(span.1) - part.from.max(span.0)) / (span.1 - span.0);
            match &part.source {
                SumSource::Take(key) => {
                    if let Some(slot) = resolved(*key)
                        && slot.owed.get().is_none()
                    {
                        let view = View {
                            start: a,
                            len: b - a,
                        };
                        slot.owed.set(owed(&slot.view, &view, share, None, reach));
                    }
                }
                SumSource::Group(group) => owe(group, (a, b), share, resolved, reach),
            }
        }
    }
    if local.len > 0.0 {
        owe(
            def,
            (local.start, local.start + local.len),
            body.w as f64,
            &resolved,
            reach,
        );
    }
    let trace = Trace::Sum(Box::new(sum));
    let look = &item.look;
    let measures = look.layers.measures();
    // **a lane per channel**, as a box's channels are, or one where the row
    // overlays them
    let channels = trace.channels();
    let rows = if look.overlay { 1 } else { channels };
    for layer in look.layers.drawn() {
        let Paint::Measure(measure) = layer.paint else {
            continue;
        };
        if measure.is_loudness() {
            continue;
        }
        for ch in 0..channels {
            let row = look
                .lanes
                .rect(body, rows, if look.overlay { 0 } else { ch });
            let style = TraceStyle::new(
                with_alpha(
                    measure_color(th, measure, th.series(channel_series(look.overlay, ch))),
                    layer.alpha,
                ),
                m.trace_w,
            )
            .with_dots(m.point_radius)
            .with_measure(measure)
            .with_layers(measures)
            .with_rate(item.editor.sample_rate);
            crate::waveform::draw_channel(
                mesh,
                row,
                &trace,
                ch,
                &local,
                look.domain,
                look.y,
                style,
            );
        }
    }
}

/// Draws the timeline views (waveform/spectrogram): the field, time ruler and
/// the vertical-ruler strip go into the base `mesh` (under the GPU view); the
/// border, channel dividers, selection and playhead into `over` (drawn over
/// it).
/// Answers the axes a take of no samples bounds ([`empty_axes`]), which the
/// free-standing rulers over them rule at their start alone, and what the
/// view under the pointer reads there.
pub(super) fn draw_timeline_meshes(
    mesh: &mut Mesh,
    over: &mut Mesh,
    collected: &Collected,
    waveforms: &HashMap<SlotAt, WaveformSlot>,
    spectrograms: &HashMap<SlotAt, SpectrogramSlot>,
    inputs: &FrameInputs,
    theme: &Theme,
) -> (
    std::collections::HashSet<crate::host::timeline::GroupKey>,
    Option<String>,
) {
    let m = inputs.metrics;
    let empty = empty_axes(collected, waveforms, spectrograms);
    let mut reading = None;
    // the columns the groups' rows sum, kept for the frame: a group inside
    // another is read once
    let summed = crate::host::graphics::signal::sum::Columns::default();
    // Timeline views (waveform/spectrogram): the field, time ruler and the
    // vertical-ruler strip go into the base mesh (under the GPU view); the
    // border, channel dividers, selection, playhead and cursor readout into the
    // overlay mesh (over it).
    for item in &collected.timeline_items {
        // a view with its chrome, or a box's take, that its clip leaves out
        let area = if item.axis_owned {
            item.rect
        } else {
            item.body
        };
        if !reaches(area, item.clip) {
            continue;
        }
        mesh.set_clip(item.clip);
        over.set_clip(item.clip);
        mesh.set_ink(item.ink);
        over.set_ink(item.ink);
        let th = item.theme.as_deref().unwrap_or(theme);
        // **a picture shown where it is not edited draws greyed**
        let greyed;
        let th = if item.greyed {
            greyed = th.greyed();
            &greyed
        } else {
            th
        };
        // **A group's row draws the sum of its parts**, off their slots
        if let Some(def) = &item.sum {
            draw_sum(mesh, item, def, waveforms, &summed, inputs, th);
            continue;
        }
        // The body the element stated when it described its frame: one
        // rectangle, so the picture and the chrome around it agree.
        let body = item.body;
        // **One field, painted once, for the whole stack** -- which is the whole
        // reason the layers are inside one element: a second picture here would
        // be a lid on the first rather than a layer over it.
        if item.axis_owned {
            mesh.rect(body, th.view_field);
        }
        let look = &item.look;
        // What each kind of layer draws from. A stack may name a picture whose
        // data has not landed yet (or cannot: a peaks cache holds no spectrum),
        // and then that layer simply draws nothing.
        let wave = waveforms.get(&(item.id, item.key));
        // A waveform slot whose samples were let go of while another view was
        // shown resolves nothing: the axis comes from the picture that does.
        let resolved = wave.filter(|s| s.view.num_channels() > 0);
        let spectro = spectrograms.get(&(item.id, item.key));
        let textured = look.layers.has(Paint::Spectrogram) && spectro.is_some();
        // The axis' extent: whichever resolved picture knows it, and they agree
        // -- both are summaries of the one source this element holds.
        let Some(total) = resolved
            .map(|s| s.view.total_samples())
            .or_else(|| spectro.map(|s| s.total_samples()))
        else {
            over.border(body, 1.0, th.view_frame);
            continue;
        };
        let chrome = chrome_for(inputs, item.id, &item.editor, || View::full(total));
        let nav = chrome.nav;
        // The frequency axis of whatever texture is here, for its ruler and for
        // the rate a spectral view knows nothing else about.
        let (nyquist, f_lo) = spectro
            .map(|s| (s.view.nyquist() as f64, s.view.log_floor() as f64))
            .unwrap_or((24_000.0, 20.0 / 24_000.0));
        let rate = match (item.editor.sample_rate, textured) {
            (r, _) if r > 0.0 => r,
            (_, true) => nyquist * 2.0,
            _ => inputs.world.sample_rate,
        };
        // **A placed picture is its container's to rule**: a box draws its
        // layers inside the box, and the axis, the gutter and what stands
        // over them are the multitrack's.
        let own = item.placed.is_none();
        if own {
            draw_time_ruler(
                &mut Draw::new(mesh, m, th),
                item.rect,
                body,
                &nav,
                rate,
                &item.editor,
                axis_end(inputs, &empty, group_key(item.id, item.editor.link)),
            );
        }
        // The rows are the lanes and the channels are the data: the count comes
        // from whichever picture resolved, and overlaid traces share one row
        // (and one vertical) however many channels there are.
        let channels = picture_channels(
            wave.map(|s| s.view.num_channels()),
            spectro.map(|s| s.view.channels()),
        );
        let (channels, drawn) = item.routed(channels);
        let rows = if look.overlay { 1 } else { channels };
        // **The y ruler belongs to the layer that claimed the axis**, which is
        // what makes the claim mean something: a stack with a texture on the
        // axis is ruled in hertz and one with the traces on it in the value
        // unit, whatever else is drawn over either. Where every drawn layer
        // sits in a box of its own the element's own quantity is what it
        // reports, since the axis is still there to be zoomed -- that
        // resolution is the element's ([`SlotFrame::Signal::axis`]) and is not
        // made a second time here.
        let axis = look.axis;
        // **A stack taller than its body is seen through it**: everything
        // drawn per row from here on is cut at the body's top and bottom, the
        // y ruler beside it included.
        if look.lanes.overflow(rows, body.h) > 0.0 {
            let clip = Some(super::rows_clip(item.clip, item.rect, body));
            mesh.set_clip(clip);
            over.set_clip(clip);
        }
        // In a pane the gutter is the body in hand's: a take not in hand
        // leaves it to the curve that is, folded strip names included.
        //
        // **Where the vertical is ruled**: in the free-standing value ruler
        // that rules this view, when one does -- the same ticks at the same
        // rows, in its rectangle and facing the view from wherever it stands --
        // and otherwise in the strip the view keeps left of its body.
        let strip = match item.y_ruler {
            Some((ruler, dir)) => Some((ruler.x, ruler.w, dir)),
            None if item.editor.y_strip() => Some((
                item.rect.x,
                (body.x - item.rect.x).max(0.0),
                RulerDir::Right,
            )),
            None => None,
        };
        if own
            && item.editor.ruler_y != RulerY::Off
            && item.rules_y
            && let Some((strip_x, strip_w, dir)) = strip
        {
            // A ruler standing beside the view is cut where the view's rows
            // are, at the body's top and bottom, and nowhere else: the view's
            // own clip is the view's.
            let kept = mesh.clip();
            if item.y_ruler.is_some() {
                mesh.set_clip(Some(Rect::new(strip_x, body.y, strip_w, body.h)));
            }
            for ch in 0..rows {
                let row = look.lanes.rect(body, rows, ch);
                let band = Rect::new(strip_x, row.y, strip_w, row.h);
                // A folded row is a strip with the channel's name where its
                // ruler would be, which is also what a press unfolds it by.
                if look.lanes.is_folded(ch) {
                    let name = channel_name(ch);
                    let h = clausters_gui_draw::font::height(m.caption_scale);
                    clausters_gui_draw::font::text_ellipsis(
                        mesh,
                        &name,
                        band.x + m.pad * 0.5,
                        row.y + ((row.h - h) * 0.5).max(0.0),
                        (band.w - m.pad).max(0.0),
                        m.caption_scale,
                        th.text,
                    );
                    continue;
                }
                let (scale, window) = match axis {
                    Domain::Frequency => (
                        ruler::Scale::Hertz {
                            nyquist,
                            scale: look.look.freq_scale,
                            f_lo,
                        },
                        look.y,
                    ),
                    Domain::Amplitude => amp_or_value_scale(
                        look.domain,
                        item.editor.ruler_y,
                        item.editor.bit_depth,
                        look.y,
                    ),
                    _ => continue,
                };
                // a row of a stack rules the edge it shares once
                ruler::Ruler::new(scale, dir).draw(
                    &mut Draw::new(mesh, m, th),
                    band,
                    row,
                    window,
                    ruler::Shared::of(ch, rows),
                );
            }
            mesh.set_clip(kept);
        }
        // The picture itself, placed on the *local* window: a member of a group
        // draws its own samples where it sits, and a picture a container
        // placed draws the span of them it was placed over.
        let local = item
            .placed
            .unwrap_or_else(|| placed_nav(&nav, item.editor.offset));
        // a view that follows the playing cursor asks ahead of it
        let reach = super::Reach::of(inputs.world.timelines, group_key(item.id, item.editor.link));
        // Only a texture that is drawn is owed columns: a view showing its
        // waveform keeps the slot of the spectrogram it showed.
        let textured = look
            .layers
            .drawn()
            .any(|layer| matches!(layer.paint, Paint::Spectrogram));
        if let Some(slot) = wave {
            // **The picture says when it has stopped resolving.** A column
            // finer than the summary's bucket can only be drawn from something
            // finer than the summary, and a view that holds neither draws the
            // bucket instead -- which is correct and is not what the eye asked
            // for. This is the one place that knows both numbers, so it leaves
            // the note for the leg to act on, saying which *shape* would settle
            // it: a finer grid over the span, or the samples themselves where
            // no grid would do. A view that can answer (mapped samples, a whole
            // owned buffer, a window or a detail grid already over this span)
            // leaves nothing.
            // a texture over a summary asks its samples at any zoom: peaks
            // are no spectrum
            slot.owed.set(
                owed(&slot.view, &local, body.w as f64, item.written, reach).or_else(|| {
                    textured
                        .then(|| super::texture_owed(&slot.view, &local, item.written, reach))
                        .flatten()
                }),
            );
        }
        // The same note for a texture of a list, which holds the tiles of
        // what was last looked at.
        if let Some(slot) = spectro {
            let owed = textured
                .then(|| tiles_owed(slot, &local, body.w as f64, &look.look, look.y, reach))
                .flatten();
            slot.behind.set(
                owed.is_some() && super::behind(slot, &local, body.w as f64, &look.look, look.y),
            );
            slot.owed.set(owed);
        }
        // **The stack, back to front.** Everything up to the texture goes into
        // the base mesh, everything after it into the overlay: the GPU pass
        // that samples the texture runs between the two, so a layer drawn over
        // a spectrogram has to be in the mesh that is drawn after it. That is
        // the whole of the compositing order -- one field, one texture, and the
        // curves before and after it.
        let measures = look.layers.measures();
        let mut above_texture = false;
        let mut loudness_drawn = false;
        // **A box read backwards mirrors each layer that displays its take**
        // -- the samples, a measure's trace, the loudness curve, each drawn
        // forwards by its own code under the mirror of the clip it is cut
        // to and then turned about the body's middle -- and **never what
        // annotates it**: a caption, a ruler, a read-out are placed on the
        // body and read forwards, as the box's automation is, drawn by its
        // container outside the mirror. The spectrogram's texture is turned
        // by its own framing, where the frame's pass draws it.
        let middle = item.mirrored.then_some(body.x + body.w * 0.5);
        // What the layers write rather than draw, written once they are all
        // drawn: each over figure with the row it stands in and whether a
        // texture is under it, and the loudness group's ruler and numbers.
        let mut overs: Vec<(Rect, f32, bool)> = Vec::new();
        let mut loudness_over: Option<bool> = None;
        let loudness_params = crate::host::graphics::signal::loudness::LoudnessParams {
            layer: &look.loudness,
            layers: &look.layers,
            selection: item.editor.sel_len > 0.0,
            y: look.y,
        };
        for layer in look.layers.drawn() {
            display_layer(mesh, over, middle, |mesh, over| match layer.paint {
                // The texture is uploaded and drawn by the frame's own pass
                // (it samples a texture, which the window's mesh cannot); what
                // the walk does with it is note that the layers after it are
                // over it.
                Paint::Spectrogram => above_texture |= spectro.is_some(),
                // **The loudness layers are one group**, drawn where the first
                // of them sits: they share a scale, a ruler and a read-out, so
                // splitting them across the order would be three claims on one
                // axis. A loudness is also the channels summed with their
                // weights, so it has no lane to sit in and is drawn once over
                // the whole body.
                Paint::Measure(measure) if measure.is_loudness() => {
                    if !loudness_drawn {
                        loudness_drawn = true;
                        loudness_over = Some(above_texture);
                        let target = if above_texture {
                            &mut *over
                        } else {
                            &mut *mesh
                        };
                        crate::host::graphics::signal::loudness::draw(
                            &mut Draw::new(target, m, th),
                            body,
                            &local,
                            &loudness_params,
                        );
                    }
                }
                Paint::Measure(measure) => {
                    if let Some(slot) = wave {
                        let data =
                            crate::host::graphics::signal::trace::Trace::Data(slot.view.data());
                        // **at the level its placement plays it**: a box's
                        // fades, level and gain curve
                        let gained;
                        let trace = match &item.gain {
                            Some(gain) => {
                                gained = crate::host::graphics::signal::trace::Trace::Gained {
                                    inner: &data,
                                    gain,
                                };
                                &gained
                            }
                            None => &data,
                        };
                        let target = if above_texture {
                            &mut *over
                        } else {
                            &mut *mesh
                        };
                        for &(at, ch) in &drawn {
                            let row =
                                look.lanes
                                    .rect(body, rows, if look.overlay { 0 } else { at });
                            let style = crate::host::graphics::signal::trace::TraceStyle::new(
                                with_alpha(
                                    crate::host::graphics::signal::trace::measure_color(
                                        th,
                                        measure,
                                        th.series(channel_series(look.overlay, ch)),
                                    ),
                                    layer.alpha,
                                ),
                                m.trace_w,
                            )
                            .with_dots(m.point_radius)
                            .with_measure(measure)
                            .with_layers(measures)
                            .with_overs(crate::host::graphics::signal::trace::over_ink(
                                th,
                                item.editor.measures_values(),
                            ))
                            .with_rate(item.editor.sample_rate)
                            .with_written(item.written);
                            if let Some(peak) = crate::waveform::draw_channel(
                                target,
                                row,
                                trace,
                                ch,
                                &local,
                                look.domain,
                                look.y,
                                style,
                            ) {
                                overs.push((row, peak, above_texture));
                            }
                        }
                    }
                }
            });
        }
        // **The annotations**, placed on the body and never mirrored, each
        // in the mesh its layer was drawn into.
        for (row, peak, above) in overs {
            // **Text over a picture stands on a plate**, the same ground
            // every caption over a texture already gets: a figure written
            // straight onto a spectrogram is unreadable wherever the analysis
            // happens to be bright.
            let target = if above { &mut *over } else { &mut *mesh };
            crate::host::graphics::signal::trace::over_caption(
                target,
                row,
                peak,
                th.meter_clip,
                m.caption_scale,
                above.then_some((th.plate, m.plate_radius)),
                m.trace_w,
            );
        }
        if let Some(above) = loudness_over {
            let target = if above { &mut *over } else { &mut *mesh };
            crate::host::graphics::signal::loudness::annotate(
                &mut Draw::new(target, m, th),
                body,
                &loudness_params,
            );
        }
        // the channels an edit does not act on, dimmed towards the ground
        for ch in (0..rows).filter(|ch| look.lanes.is_aside(*ch)) {
            let row = look.lanes.rect(body, rows, ch);
            over.rect(row, with_alpha(th.background, ASIDE));
        }
        for ch in 1..rows {
            let row = look.lanes.rect(body, rows, ch);
            over.rect(
                Rect::new(row.x, row.y, row.w, m.divider_w),
                th.channel_divider,
            );
        }
        // **Which channel each open row is**, where the view rules its
        // vertical; a folded one is named in the ruler's place
        if own && item.rules_y && strip.is_some() && rows > 1 {
            let scroll = look.lanes.overflow(rows, body.h) > 0.0;
            let kept = over.clip();
            if scroll {
                over.set_clip(Some(super::rows_clip(item.clip, item.rect, body)));
            }
            for ch in (0..rows).filter(|ch| !look.lanes.is_folded(*ch)) {
                let row = look.lanes.rect(body, rows, ch);
                if let Some((x, y)) = name_corner(body, row, m) {
                    crate::host::graphics::plate_text(
                        &mut Draw::new(over, m, th),
                        &channel_name(ch),
                        x,
                        y,
                        body.w - 2.0 * m.pad,
                        m.caption_scale,
                        th.text,
                    );
                }
            }
            over.set_clip(kept);
        }
        // **What is on its way, over a picture with nothing to show of the
        // take as it is**: the bar of its columns at the middle of the body,
        // so an analysis being made reads as one, and neither as a take with
        // nothing in it nor as the take before an edit.
        if textured
            && let Some(slot) = spectro
            && let Some(fraction) = slot.on_its_way()
        {
            let size = m.text_scale;
            let w = (body.w * 0.5).min(16.0 * m.control_h).max(0.0);
            let h = crate::host::elements::progress::height(size, m);
            let bar = Rect::new(
                body.x + (body.w - w) * 0.5,
                body.y + (body.h - h) * 0.5,
                w,
                h,
            );
            over.rect(
                Rect::new(
                    bar.x - m.pad,
                    bar.y - m.pad,
                    bar.w + 2.0 * m.pad,
                    bar.h + 2.0 * m.pad,
                ),
                th.plate,
            );
            crate::host::elements::progress::paint(
                &mut Draw::new(over, m, th),
                bar,
                (Some(fraction), 0.0),
                Some(ANALYZING),
                size,
            );
        }
        // The active frequency scale, named over the view (the live views'
        // corner slot) -- log/mel/bark are not tellable apart from the tick
        // spacing at a glance. Only where a texture is what the axis measures.
        if !own {
            continue;
        }
        if axis == Domain::Frequency {
            crate::host::graphics::corner_text(
                &mut Draw::new(over, m, th),
                ruler::scale_tag(look.look.freq_scale),
                body,
            );
        }
        if let Some(said) = draw_editor_overlay(
            &mut *over,
            item,
            body,
            &chrome,
            rate,
            rows,
            inputs,
            match axis {
                Domain::Frequency => Vertical::Frequency(nyquist, look.look.freq_scale, f_lo),
                _ => Vertical::Value(look.domain),
            },
            th,
        ) {
            reading = Some(said);
        }
    }
    (empty, reading)
}

/// What the channel of row `ch` is called.
pub(crate) fn channel_name(ch: usize) -> String {
    format!("Ch {}", ch + 1)
}

/// **Where row `row` of `body` is named**: the top left corner of what is seen
/// of it, so a row scrolled part way out keeps its name; `None` where too
/// little of it is seen to hold the name.
fn name_corner(body: Rect, row: Rect, m: &Metrics) -> Option<(f32, f32)> {
    let top = row.y.max(body.y);
    let bottom = (row.y + row.h).min(body.y + body.h);
    let h = clausters_gui_draw::font::height(m.caption_scale) + 2.0 * m.pad;
    (bottom - top >= h).then_some((body.x + m.pad, top + m.pad))
}

/// **One layer that displays a take**, drawn by `draw` into the two meshes.
/// With a `middle`, the take is read backwards: the layer is drawn forwards
/// under the mirror of the clips it is cut to, then turned about that x, and
/// the clips are put back. Each display layer goes through this on its own,
/// and what annotates the take is drawn outside it, so it is never turned.
pub(super) fn display_layer(
    mesh: &mut Mesh,
    over: &mut Mesh,
    middle: Option<f32>,
    draw: impl FnOnce(&mut Mesh, &mut Mesh),
) {
    let Some(middle) = middle else {
        draw(mesh, over);
        return;
    };
    let mirror =
        |clip: Option<Rect>| clip.map(|c| Rect::new(2.0 * middle - c.x - c.w, c.y, c.w, c.h));
    let kept = (mesh.clip(), over.clip());
    mesh.set_clip(mirror(kept.0));
    over.set_clip(mirror(kept.1));
    let marks = (mesh.mark(), over.mark());
    draw(mesh, over);
    let turned = clausters_gui_draw::paint::Motion::mirror(middle);
    mesh.move_since(marks.0, turned);
    over.move_since(marks.1, turned);
    mesh.set_clip(kept.0);
    over.set_clip(kept.1);
}

/// **The axes a take of no samples bounds**: the groups whose pictures
/// resolved, every one of them to an extent of nothing -- a file with no
/// samples, which has no duration, so its rulers show its start alone. A
/// picture still on its way says nothing, and any picture with samples on
/// the axis rules it as before.
fn empty_axes(
    collected: &Collected,
    waveforms: &HashMap<SlotAt, WaveformSlot>,
    spectrograms: &HashMap<SlotAt, SpectrogramSlot>,
) -> std::collections::HashSet<crate::host::timeline::GroupKey> {
    let mut empty = std::collections::HashSet::new();
    let mut full = std::collections::HashSet::new();
    for item in &collected.timeline_items {
        let total = waveforms
            .get(&(item.id, item.key))
            .filter(|s| s.view.num_channels() > 0)
            .map(|s| s.view.total_samples())
            .or_else(|| {
                spectrograms
                    .get(&(item.id, item.key))
                    .map(|s| s.total_samples())
            });
        let key = group_key(item.id, item.editor.link);
        match total {
            Some(0) => {
                empty.insert(key);
            }
            Some(_) => {
                full.insert(key);
            }
            None => {}
        }
    }
    empty.retain(|key| !full.contains(key));
    empty
}

/// **The playhead of every timeline view in `collected`**, into `mesh`: the
/// engine clock relative to the view's origin while its transport plays, else
/// the parked line of a located, stopped one.
///
/// The one thing a timeline view draws from the clock, and the whole of what
/// a tick draws of it: the picture under it is the window's, kept.
pub(crate) fn draw_timeline_heads(
    mesh: &mut Mesh,
    collected: &Collected,
    waveforms: &HashMap<SlotAt, WaveformSlot>,
    spectrograms: &HashMap<SlotAt, SpectrogramSlot>,
    inputs: &FrameInputs,
    theme: &Theme,
) {
    let m = inputs.metrics;
    for item in &collected.timeline_items {
        if !item.axis_owned {
            continue;
        }
        // The axis' extent, as the picture under this line read it.
        let Some(total) = waveforms
            .get(&(item.id, item.key))
            .map(|s| s.view.total_samples())
            .or_else(|| {
                spectrograms
                    .get(&(item.id, item.key))
                    .map(|s| s.total_samples())
            })
        else {
            continue;
        };
        let chrome = chrome_for(inputs, item.id, &item.editor, || View::full(total));
        let th = item.theme.as_deref().unwrap_or(theme);
        mesh.set_clip(item.clip);
        mesh.set_ink(item.ink);
        draw_time_line(
            &mut Draw::new(mesh, m, th),
            item.body,
            &chrome.nav,
            chrome.head_at(inputs.world.clocks.at(Some(item.id))),
            th.playhead,
        );
    }
    for item in &collected.ruler_items {
        let Some(body) = item.body else {
            continue;
        };
        let chrome = chrome_for(inputs, item.id, &item.editor, || View::full(1));
        let th = item.theme.as_deref().unwrap_or(theme);
        mesh.set_clip(item.clip);
        mesh.set_ink(item.ink);
        draw_time_line(
            &mut Draw::new(mesh, m, th),
            body,
            &chrome.nav,
            chrome.head_at(inputs.world.clocks.at(Some(item.id))),
            th.playhead,
        );
    }
    mesh.set_clip(None);
    mesh.set_ink(Ink::default());
}

pub(super) fn draw_static_meshes(
    mesh: &mut Mesh,
    _over: &mut Mesh,
    collected: &Collected,
    inputs: &FrameInputs,
    theme: &Theme,
    _tree: &Widget,
    empty: &std::collections::HashSet<crate::host::timeline::GroupKey>,
) {
    let m = inputs.metrics;
    // Where the shared time axis begins, per navigation group: a lane, a roll
    // and a free-standing ruler on one axis agree on it, whatever gutter each
    // would have reserved alone (see `timeline::group_indents`).
    // Static plots draw from their (already mapped) samples; node trees draw from
    // the model last read off the client leg. Both are pure mesh work with the
    // host-tree borrow already released.
    // Envelope editors are pure mesh work: the curve evaluated per pixel
    // column through the shared shape math, discs for the breakpoints.
    // Multitrack lanes: the window's tracks share one time axis (aligned
    // lanes), spanning the longest clip end; each lane's clips are placed on it.
    // The hit-test (`interact::clip_hit`) reads the same `window_nav`, so a clip
    // maps to the same pixels for drawing and dragging.
    // The free-standing time rulers: each labels its group's window, in a strip
    // of its own that no lane pays for. Drawn before the lanes so a lane's own
    // chrome still reads over it where both exist.
    for item in &collected.ruler_items {
        mesh.set_clip(item.clip);
        mesh.set_ink(item.ink);
        let th = item.theme.as_deref().unwrap_or(theme);
        // A ruler in no group yet rules an empty axis: it labels whatever its
        // group shows, and until it has one there is nothing to label against.
        let nav = chrome_for(inputs, item.id, &item.editor, || View::full(1)).nav;
        let rate = if item.editor.sample_rate > 0.0 {
            item.editor.sample_rate
        } else {
            inputs.world.sample_rate
        };
        // The strip is indented by its **group's** gutter, so its ticks stand
        // over the samples they label whatever it is stacked with -- the whole
        // point of a ruler that is not inside one.
        let body = layout::ruler_strip_body(item.rect, item.indent);
        draw_time_ruler(
            &mut Draw::new(mesh, m, th),
            item.rect,
            body,
            &nav,
            rate,
            &item.editor,
            axis_end(inputs, empty, group_key(item.id, item.editor.link)),
        );
    }
}

/// Where the axis of group `key` ends for its rulers: at its start for one a
/// take of no samples bounds (`empty`, [`empty_axes`]).
fn axis_end(
    inputs: &FrameInputs,
    empty: &std::collections::HashSet<crate::host::timeline::GroupKey>,
    key: crate::host::timeline::GroupKey,
) -> f64 {
    if empty.contains(&key) {
        0.0
    } else {
        inputs.world.timelines.end_of(key)
    }
}

/// **The markers' lines down the views a ruler rules**: each marker a ruler
/// of a navigation group shows draws its line, as the position cursor's, down
/// the body of every other member of that group, in its colour
/// ([`crate::host::markers::line`]). The ruler draws the part through its own
/// ticks. A member placed inside a container is its container's to draw.
fn draw_marker_lines(
    over: &mut Mesh,
    placed: &[layout::Placed],
    inputs: &FrameInputs,
    theme: &Theme,
) {
    use crate::host::timeline::{GroupKey, group_key};
    // the markers of each group, at their times, in their colours
    // a group's marker lines: each a time and a colour
    type Lines = Vec<(f64, [f32; 4])>;
    let mut marks: Vec<(GroupKey, Lines)> = Vec::new();
    for p in placed {
        let (Some(id), Some(editor)) = (p.widget.id, p.widget.kind.editor()) else {
            continue;
        };
        let ruler = matches!(p.widget.kind, WidgetKind::TimeRuler { .. }) || editor.strip();
        if !ruler || editor.marks().is_empty() {
            continue;
        }
        let th = p.widget.theme.as_deref().unwrap_or(theme);
        let lines = (0..editor.marks().len())
            .map(|i| {
                let hue = crate::host::markers::hue(editor.marks(), i);
                (editor.marks()[i].time, hue.on(th))
            })
            .collect();
        marks.push((group_key(id, editor.link), lines));
    }
    if marks.is_empty() {
        return;
    }
    for p in placed {
        let (Some(id), Some(editor)) = (p.widget.id, p.widget.kind.editor()) else {
            continue;
        };
        // a ruler draws its own; a member inside another on the axis (a
        // pane's body, a box's picture) is drawn over by that one
        let mut up = p.parent;
        let mut inside = false;
        while let Some(i) = up {
            inside |= placed[i].widget.kind.editor().is_some();
            up = placed[i].parent;
        }
        if inside || matches!(p.widget.kind, WidgetKind::TimeRuler { .. }) {
            continue;
        }
        let key = group_key(id, editor.link);
        let Some((_, lines)) = marks.iter().find(|(k, _)| *k == key) else {
            continue;
        };
        let body = match &p.widget.kind {
            WidgetKind::Pane { label, .. } => {
                super::timeline_body(p.rect, editor, label.is_some(), p.indent, &p.metrics)
            }
            kind => kind
                .axis_body(p.rect, p.indent, &p.metrics)
                .map(|(body, _)| body)
                .unwrap_or_else(|| {
                    super::timeline_body(p.rect, editor, false, p.indent, &p.metrics)
                }),
        };
        let nav = chrome_for(inputs, id, editor, || View::full(1)).nav;
        let th = p.widget.theme.as_deref().unwrap_or(theme);
        over.set_clip(Some(p.clip.map_or(p.rect, |c| c.intersect(p.rect))));
        over.set_ink(super::ink_of(p));
        let mut d = Draw::new(over, &p.metrics, th);
        for &(time, color) in lines {
            if (nav.start..=nav.start + nav.len).contains(&time) {
                crate::host::markers::line(&mut d, body, sample_to_x(time, &nav, body), color);
            }
        }
    }
    over.set_clip(None);
}

/// **What is drawn over the tree's pictures**, into the overlay mesh: the
/// marquee a hand is sweeping, and what each element draws over its own
/// placement.
///
/// What used to share this walk -- an element's own open list -- is the popup
/// layer's now ([`draw_popups`]).
/// Answers what the element under the pointer says of the point it is over
/// ([`Element::reading`](super::super::widget::Element::reading)), for the
/// status band.
pub(super) fn draw_element_overlays(
    over: &mut Mesh,
    placed: &[layout::Placed],
    inputs: &FrameInputs,
    theme: &Theme,
) -> Option<String> {
    let mut reading = None;
    let m = inputs.metrics;
    // **The marquee a hand is sweeping over a plane**, through the routine every
    // swept selection in this window is drawn with -- the same wash, the same
    // edges, and here rather than in the element because the drag is the
    // machine's. Over the element it belongs to and clipped to it, so a
    // rectangle dragged out of a scrolled canvas stops at its edge.
    if let Grab::Marquee(id, rect) = inputs.grab
        && let Some(p) = placed.iter().find(|p| p.widget.id == Some(id))
    {
        over.set_clip(p.clip);
        over.set_ink(super::ink_of(p));
        let th = p.widget.theme.as_deref().unwrap_or(theme);
        selection::draw_rect(&mut Draw::new(over, m, th), rect);
    }
    for (i, p) in placed.iter().enumerate().filter(|(_, p)| !cut_away(p)) {
        let WidgetKind::Pane { editor, label } = &p.widget.kind else {
            continue;
        };
        let Some(id) = p.widget.id else {
            continue;
        };
        let body = super::timeline_body(p.rect, editor, label.is_some(), p.indent, &p.metrics);
        let chrome = chrome_for(inputs, id, editor, || View::full(1));
        let th = p.widget.theme.as_deref().unwrap_or(theme);
        over.set_clip(p.clip);
        over.set_ink(super::ink_of(p));
        selection::draw_span(
            &mut Draw::new(over, &p.metrics, th),
            body,
            &chrome.nav,
            chrome.selection().filter(|_| !banded_layer(placed, i)),
            1,
            None,
            selection::Vertical::Whole,
        );
        draw_time_line(
            &mut Draw::new(over, &p.metrics, th),
            body,
            &chrome.nav,
            chrome.cursor(),
            th.cursor,
        );
    }
    // **What each element draws over the pictures**
    // ([`Element::draw_over`](super::super::widget::Element::draw_over)): a
    // stored plot's hover readout. Every element is asked, and the default
    // draws nothing -- this walk used to ask only an element that had declared
    // a rectangle outside its placement, so a readout that stayed inside one
    // was never drawn at all.
    for (i, p) in placed.iter().enumerate() {
        let WidgetKind::Custom(el) = &p.widget.kind else {
            continue;
        };
        if cut_away(p) {
            continue;
        }
        over.set_clip(p.clip);
        over.set_ink(super::ink_of(p));
        let th = p.widget.theme.as_deref().unwrap_or(theme);
        let mut time = p.widget.id.zip(p.widget.kind.editor()).and_then(|(id, e)| {
            inputs
                .world
                .timelines
                .space_of(id, e.link, Some(inputs.world.clocks.at(Some(id))))
        });
        if let Some((owner, index)) = p.pane(placed)
            && let Some(time) = &mut time
        {
            time.active = crate::host::layers::child_is_active(owner, index);
            time.rules_y = crate::host::layers::child_rules_y(owner, index);
        }
        if let Some(time) = &mut time {
            time.y_ruler = layout::value_ruler_of(placed, i);
        }
        let ctx = Ctx {
            world: &inputs.world,
            metrics: m,
            rect: p.rect,
            indent: p.indent,
            clip: p.clip,
            scale: p.scale,
            time,
            focused: p.widget.id.is_some() && p.widget.id == inputs.focused,
            hovered: p.widget.id.is_some() && p.widget.id == inputs.popups.and_then(|o| o.hover),
            clock: inputs.world.clocks.at(p.widget.id),
            text_fit: p.text_fit,
            covered: p.covered,
            header: inputs
                .header
                .filter(|h| p.widget.id == Some(h.id))
                .map(|h| h.slot),
        };
        if p.pane(placed).is_some() && el.slotted().is_none() {
            el.draw(&mut Draw::new(over, &p.metrics, th), &ctx);
        }
        el.draw_over(&mut Draw::new(over, &p.metrics, th), &ctx);
        // the topmost element under the pointer is the one that says it
        let under = inputs.world.cursor.is_some_and(|(x, y)| {
            p.rect.contains(x, y) && p.clip.is_none_or(|clip| clip.contains(x, y))
        });
        // what it reads at the point, else the control it is, by its tip
        // first ([`crate::host::status::control_said`])
        let said = || {
            el.reading(&ctx).or_else(|| {
                let (label, held) = el.held()?;
                crate::host::status::control_said(p.widget.tip.as_deref().or(label), held)
            })
        };
        if under && let Some(said) = said() {
            reading = Some(said);
        }
    }
    // **The markers' lines over all of it**: over every element's own
    // overlay (a box's name, a curve's points, a veil), so a line reads the
    // same down every view; what moves (the playhead) is over them.
    draw_marker_lines(over, placed, inputs, theme);
    over.set_clip(None);
    reading
}

/// **Whether a layer of pane `pane` draws the selection itself**, in the place
/// of the pane's whole height: one that holds a band, on its own axis, or one
/// with channels an edit leaves out, which are outside it.
fn banded_layer(placed: &[layout::Placed], pane: usize) -> bool {
    placed.iter().any(|p| {
        (p.widget
            .kind
            .editor()
            .is_some_and(|editor| editor.value_range().is_some())
            || p.widget.kind.lanes(&p.metrics).aside != 0)
            && p.pane(placed)
                .is_some_and(|(owner, _)| std::ptr::eq(owner, placed[pane].widget))
    })
}

/// **The overview at placement `i`**: all the view it names holds, a pane's
/// every body one over the other, and the window over it
/// ([`layout::overview_at`]). What of its rect is beside the view's body is
/// left as the window's.
pub(super) fn draw_overview(
    mesh: &mut Mesh,
    placed: &[layout::Placed],
    inputs: &FrameInputs,
    i: usize,
    theme: &Theme,
) {
    let p = &placed[i];
    let d = &mut Draw::new(mesh, &p.metrics, theme);
    let Some((view, over)) = layout::overview_at(placed, inputs.world.timelines, i) else {
        return;
    };
    d.mesh.rect(over.strip, theme.key_overview);
    for (n, q) in placed.iter().enumerate() {
        let WidgetKind::Custom(el) = &q.widget.kind else {
            continue;
        };
        if n == view || q.parent == Some(view) {
            el.draw_whole(d, over.strip, over.total);
        }
    }
    over.draw(d);
}

/// Draws the **dividers** of every split strip whose container is one of the
/// placements in `range`: a hairline in each gap a drag can move.
pub(super) fn draw_dividers(
    mesh: &mut Mesh,
    placed: &[layout::Placed],
    range: std::ops::Range<usize>,
    inputs: &FrameInputs,
    theme: &Theme,
) {
    for d in chrome::dividers(placed) {
        if !range.contains(&d.container) {
            continue;
        }
        let p = &placed[d.container];
        mesh.set_clip(p.clip);
        mesh.set_ink(super::ink_of(p));
        let th = p.widget.theme.as_deref().unwrap_or(theme);
        mesh.rect(chrome::divider_line(&d, inputs.metrics), th.separator);
    }
    // the lines between the rows of a divided list
    for (container, line) in chrome::rules(placed, inputs.metrics) {
        if !range.contains(&container) {
            continue;
        }
        let p = &placed[container];
        mesh.set_clip(p.clip);
        mesh.set_ink(super::ink_of(p));
        let th = p.widget.theme.as_deref().unwrap_or(theme);
        mesh.rect(line, th.separator);
    }
    mesh.set_clip(None);
}

/// Draws the **scroll bars** of every widget among `placed` that shows one
/// ([`chrome::bars`]), into the overlay: over what it holds, which is what
/// they measure.
pub(super) fn draw_bars(
    over: &mut Mesh,
    placed: &[layout::Placed],
    inputs: &FrameInputs,
    theme: &Theme,
) {
    for p in placed.iter().filter(|p| !cut_away(p)) {
        let bars = chrome::bars(placed, p, inputs.metrics);
        if bars.is_empty() {
            continue;
        }
        let th = p.widget.theme.as_deref().unwrap_or(theme);
        over.set_clip(Some(p.clip.map_or(p.rect, |c| c.intersect(p.rect))));
        over.set_ink(super::ink_of(p));
        for bar in bars {
            controls::scroll_thumb(over, bar.bar.thumb, inputs.metrics, th);
        }
    }
    over.set_clip(None);
}

/// Draws **what the hand is doing over each dock** of the window: the
/// divider it is on, where a dragged panel would land, a tab's tip, over
/// the leaves.
pub(super) fn draw_docks(over: &mut Mesh, placed: &[layout::Placed], theme: &Theme) {
    for p in placed.iter().filter(|p| !cut_away(p)) {
        let WidgetKind::Dock { dock } = &p.widget.kind else {
            continue;
        };
        let Some(dock) = crate::host::dock::within::of(dock.as_ref()) else {
            continue;
        };
        let th = p.widget.theme.as_deref().unwrap_or(theme);
        over.set_clip(p.clip);
        over.set_ink(super::ink_of(p));
        let dock = dock.at_area(crate::host::dock::within::pane_rect(p.rect), p.metrics);
        dock.draw_hand(&mut clausters_gui_draw::draw::Draw::new(
            over, &p.metrics, th,
        ));
    }
    over.set_clip(None);
}

/// Draws the **popup layer**: every open list of the window's stack, first to
/// last, and the tip.
///
/// The lists are placed here by [`popup::layout`], against the placements this
/// frame just made -- the same call the gesture machine makes through
/// `Host::popup_placed` -- so the picture and the hit test cannot disagree.
#[allow(clippy::too_many_arguments)] // one frame: a tree, its placements, two areas
pub(super) fn draw_popups(
    over: &mut Mesh,
    popups: &popup::Popups,
    tree: &Widget,
    placed: &[layout::Placed],
    window: Rect,
    work: Rect,
    inputs: &FrameInputs,
    theme: &Theme,
) {
    let m = inputs.metrics;
    over.set_ink(Ink::default());
    // where a carry would be let go, on a widget that declares it takes it
    if let Some(p) = popups
        .taking
        .and_then(|id| placed.iter().find(|p| p.widget.id == Some(id)))
    {
        over.set_clip(Some(p.clip.map_or(p.rect, |c| c.intersect(p.rect))));
        let th = p.widget.theme.as_deref().unwrap_or(theme);
        crate::host::graphics::controls::drop_place(over, p.rect, p.scale, th);
        over.set_clip(None);
    }
    if let Some(stack) = &popups.stack {
        // A list reads as part of what opened it, so it draws in the owner's
        // theme group where it has an owner.
        let th = stack
            .owner_widget()
            .and_then(|id| placed.iter().find(|p| p.widget.id == Some(id)))
            .and_then(|p| p.widget.theme.as_deref())
            .unwrap_or(theme);
        let owner = popup::owner_rect(stack, tree, placed, window, m);
        let lists = popup::layout(stack, owner, work, m);
        draw_stack(over, stack, &lists, owner, inputs.entrance, m, th);
    }
    if let Some(tip) = &popups.tip {
        draw_tip(over, tip, work, inputs.entrance, m, theme);
    }
    if let Some(carried) = &popups.carried {
        draw_carried(over, carried, work, m, theme);
    }
    over.set_clip(None);
}

/// How wide a carried name is let be before it is cut, in characters of its
/// text.
const PROXY_CHARS: f32 = 32.0;

/// **What a drag carries, beside the pointer**: a chip under and right of
/// it, drawn as the popup layer's lists are -- the icon and the name of what
/// is carried, and how many past one -- so the pointer's own shape stays
/// clear above it, and held inside `work`.
fn draw_carried(over: &mut Mesh, carried: &popup::Carried, work: Rect, m: &Metrics, theme: &Theme) {
    let proxy = &carried.proxy;
    let size = popup::tip_size(m);
    let glyph = font::height(size);
    let pad = m.tip_x;
    let icon = proxy
        .icon
        .as_deref()
        .and_then(font::outline::icon)
        .map(|c| c.to_string());
    let icon_w = icon.as_ref().map_or(0.0, |_| glyph + m.gap);
    // a long name is cut, as a row's is, at what a list's row is wide
    let full = font::width(&proxy.label, size);
    let label_w = full.min(font::advance(size) * PROXY_CHARS);
    let count = (proxy.count > 1).then(|| proxy.count.to_string());
    let count_w = count
        .as_ref()
        .map_or(0.0, |c| font::width(c, size) + 2.0 * m.gap + m.gap);
    let h = glyph + 2.0 * m.gap;
    let (x, y) = carried.at;
    // clear of the pointer's own shape, which stands over its point, and
    // inside the window: at an edge it is held against it
    let w = pad + icon_w + label_w + count_w + pad;
    let right = (work.x + work.w - w).max(work.x);
    let bottom = (work.y + work.h - h).max(work.y);
    let rect = Rect::new(
        (x + 2.0 * pad).min(right),
        (y + 2.0 * pad).min(bottom),
        w,
        h,
    );
    over.set_clip(None);
    Draw::new(over, m, theme).shadow(rect, m.radius_sm, Elevation::Md);
    over.round_rect(rect, m.radius_sm, theme.popup);
    over.round_border(rect, m.divider_w, m.radius_sm, theme.separator);
    let ty = rect.y + (rect.h - glyph) * 0.5;
    let mut left = rect.x + pad;
    if let Some(icon) = &icon {
        font::text_centered(
            over,
            icon,
            Rect::new(left, ty, glyph, glyph),
            size,
            theme.text_dim,
        );
        left += icon_w;
    }
    if full <= label_w {
        font::text(over, &proxy.label, left, ty, size, theme.text);
    } else {
        font::text_ellipsis(over, &proxy.label, left, ty, label_w, size, theme.text);
    }
    if let Some(count) = &count {
        let w = font::width(count, size) + 2.0 * m.gap;
        let badge = Rect::new(rect.x + rect.w - pad - w, ty, w, glyph);
        over.round_rect(badge, glyph * 0.5, theme.selection);
        font::text_centered(over, count, badge, size, theme.primary_text);
    }
}

/// **A tooltip**, placed by the popup layer's one rule ([`popup::place_tip`])
/// inside `work`: a pane's, and a dock's tab's. The specification's: the
/// text's own color as its fill and the ground's as its text, rounded, an
/// arrow toward what it is the tip of, and the key as a key cap at its end.
/// A tab of something drawn in a colour of its own (a marker) is in that
/// colour, its text in the one that reads on it.
pub(crate) fn draw_tip(
    over: &mut Mesh,
    tip: &popup::Tip,
    work: Rect,
    entrance: Option<&motion::Entrance>,
    m: &Metrics,
    theme: &Theme,
) {
    let part = motion::Part::Tip(tip.widget);
    motion::enter(over, entrance, part, Some(tip.anchor), m, |over| {
        Some(tip_standing(over, tip, work, m, theme))
    });
}

/// A tooltip where it stands ([`draw_tip`]).
fn tip_standing(over: &mut Mesh, tip: &popup::Tip, work: Rect, m: &Metrics, theme: &Theme) -> Rect {
    let size = popup::tip_size(m);
    let place = popup::place_tip(tip, size, work, m);
    let rect = place.rect;
    // a tab is in the colour of what it is the tab of, its text the one that
    // reads on it; a tooltip is the text's colour, its text the ground's
    let (fill, ink) = match tip.fill {
        Some(hue) => {
            let fill = hue.on(theme);
            (fill, theme.text_on(fill))
        }
        None => (theme.text, theme.background),
    };
    tip_card(over, &place, fill, m);
    let glyph = font::height(size);
    let end = place
        .key
        .map_or(rect.x + rect.w - m.tip_x, |k| k.x - m.tip_key_gap);
    let top = rect.y + (rect.h - m.line_xs * place.lines.len() as f32) * 0.5;
    for (i, line) in place.lines.iter().enumerate() {
        font::text_ellipsis(
            over,
            line,
            rect.x + m.tip_x,
            top + m.line_xs * i as f32 + (m.line_xs - glyph) * 0.5,
            (end - rect.x - m.tip_x).max(0.0),
            size,
            ink,
        );
    }
    if let (Some(k), Some(key)) = (place.key, tip.key.as_deref()) {
        over.round_rect(k, m.radius_sm, with_alpha(theme.background, 0.2));
        let w = font::width_in(font::Family::UiMedium, key, size);
        font::text_in(
            over,
            font::Family::UiMedium,
            key,
            k.x + (k.w - w) * 0.5,
            k.y + (k.h - glyph) * 0.5,
            size,
            theme.background,
        );
    }
    rect
}

/// **A tooltip's card where it is placed**: rounded, in `fill`, with its
/// arrow toward what it is the tip of.
fn tip_card(over: &mut Mesh, place: &popup::TipPlace, fill: [f32; 4], m: &Metrics) {
    let rect = place.rect;
    over.set_clip(None);
    over.round_rect(rect, m.radius_md, fill);
    let (ax, ay) = place.arrow;
    let base = if place.above {
        rect.y + rect.h - m.divider_w
    } else {
        rect.y + m.divider_w
    };
    let half = m.tip_arrow + m.divider_w;
    over.tri([ax - half, base], [ax + half, base], [ax, ay], fill);
}

/// Draws **what elements show in the popup layer of their own accord**
/// ([`Element::own_popups`](crate::host::widget::Element::own_popups)): a
/// list, as every list is drawn and placed, and a note.
pub(super) fn draw_own_popups(
    over: &mut Mesh,
    placed: &[layout::Placed],
    work: Rect,
    inputs: &FrameInputs,
    theme: &Theme,
) {
    let m = inputs.metrics;
    for p in placed {
        let (Some(id), Some(el)) = (p.widget.id, p.widget.kind.as_element()) else {
            continue;
        };
        let Some(own) = el.own_popups(p.rect, p.scale, &p.metrics) else {
            continue;
        };
        let th = p.widget.theme.as_deref().unwrap_or(theme);
        over.set_ink(Ink::default());
        if let Some(note) = &own.note {
            let card = inputs
                .popups
                .and_then(|p| p.card.as_ref())
                .filter(|c| note.card && c.owner == id);
            let part = motion::Part::Note(id);
            motion::enter(over, inputs.entrance, part, Some(note.anchor), m, |over| {
                Some(draw_note(over, note, card, work, m, th))
            });
        }
        if let Some(list) = &own.list {
            let stack = list.stack(id);
            let lists = popup::layout(&stack, None, work, m);
            draw_stack(over, &stack, &lists, None, inputs.entrance, m, th);
        }
    }
    over.set_clip(None);
}

/// **A note over the text, as a hover card**: lifted, rounded and edged, its
/// head in the code's face with the marked runs bold and underlined, the
/// word beside it, and its documentation dimmed under it, scrolled and
/// selected as `card` says.
fn draw_note(
    over: &mut Mesh,
    note: &popup::Note,
    card: Option<&popup::Card>,
    work: Rect,
    m: &Metrics,
    theme: &Theme,
) -> Rect {
    let place = popup::place_note(note, work, m);
    let rect = place.rect;
    over.set_clip(None);
    Draw::new(over, m, theme).shadow(rect, m.radius_sm, Elevation::Md);
    over.round_rect(rect, m.radius_sm, theme.popup);
    over.round_border(rect, m.divider_w, m.radius_sm, theme.separator);
    let scroll = card.map_or(0.0, |c| c.scroll.min(place.max_scroll()));
    let pans: &[f32] = card.map_or(&[], |c| &c.pans);
    // the documentation's scroll bar, on a card, where there is more than
    // is seen
    if note.card
        && let Some(bar) = place.bar(scroll, m)
    {
        controls::scroll_thumb(over, bar.thumb, m, theme);
    }
    // the selection, under the text it selects: drawn by the documentation
    // between its grounds and its letters, so it shows on a code block
    let selection = |over: &mut Mesh| {
        let Some((a, b)) = card.and_then(|c| c.select).filter(|(a, b)| a != b) else {
            return;
        };
        let fill = with_alpha(theme.selection, 0.35);
        let flow = popup::Flow::of(place.heads.iter().chain(&place.lines).cloned().collect());
        for (i, from, to, on) in flow.spans(flow.offset(a), flow.offset(b)) {
            let x0 = note.x_of(&place, pans, i, from);
            let mut x1 = note.x_of(&place, pans, i, to);
            if on {
                x1 += font::width(" ", note.text_size);
            }
            let (y, h) = place.line_top(i, scroll);
            let in_head = i < place.heads.len();
            over.set_clip(Some(if in_head { place.head } else { place.doc }));
            over.rect(Rect::new(place.head.x + x0, y, (x1 - x0).max(0.0), h), fill);
        }
    };
    if place.laid.is_none() {
        selection(over);
    }
    over.set_clip(Some(rect));
    let line = place.head_line;
    let code_glyph = font::height(note.code_size);
    // the head's lines, wrapped to the note: their runs, the marked ones
    // bold and underlined
    let mut x = place.head.x;
    for (i, l) in place.heads.iter().enumerate() {
        let (top, _) = place.line_top(i, 0.0);
        let y = top + (line - code_glyph) * 0.5;
        for (k, r) in l.runs.iter().enumerate() {
            let to = l.runs.get(k + 1).map_or(l.text.len(), |n| n.from);
            let piece = &l.text[r.from..to];
            let at = place.head.x + r.x;
            font::text_in(over, r.family, piece, at, y, note.code_size, theme.text);
            if r.family == font::Family::MonoBold {
                let w = font::width_in(r.family, piece, note.code_size);
                let under = y + code_glyph + m.divider_w;
                over.rect(Rect::new(at, under, w, m.divider_w.max(1.0)), theme.text);
            }
        }
        if i + 1 == place.heads.len() {
            x += l.x_of(l.text.len());
        }
    }
    if !note.aside.is_empty() {
        let (top, _) = place.line_top(place.heads.len().saturating_sub(1), 0.0);
        let ty = top + (line - font::height(note.text_size)) * 0.5;
        font::text(
            over,
            &note.aside,
            x + m.card_x,
            ty,
            note.text_size,
            theme.text_dim,
        );
    }
    over.set_clip(Some(place.doc));
    // a card's documentation: its Markdown, as the documentation panel
    // draws a page
    // a code block wider than the card scrolls across on its own, as on the
    // documentation's page
    if let Some(laid) = &place.laid {
        let pan = |i: usize| {
            card.map_or(0.0, |c| c.pan(i))
                .clamp(0.0, laid.pans.get(i).map_or(0.0, |b| b.most()))
        };
        let (left, top) = (place.doc.x, place.doc.y - scroll);
        let held = card.and_then(|c| c.copy_held);
        crate::host::graphics::docs::layout::draw_items_with(
            over,
            laid,
            (left, top),
            place.doc,
            |ink| crate::host::elements::docs::ink_held(theme, ink, held),
            &|_| None,
            &pan,
            &mut |over| {
                selection(over);
                over.set_clip(Some(place.doc));
            },
        );
        laid.draw_pan_bars(over, (left, top), &pan, m, theme);
        return rect;
    }
    let glyph = font::height(note.text_size);
    for (i, line) in place.lines.iter().enumerate() {
        let top = place.doc.y + i as f32 * place.line_h - scroll;
        if top + place.line_h < place.doc.y || top > place.doc.y + place.doc.h {
            continue;
        }
        font::text(
            over,
            &line.text,
            place.doc.x,
            top + (place.line_h - glyph) * 0.5,
            note.text_size,
            theme.text_dim,
        );
    }
    rect
}

/// Draws the **menu bar** into `band`: the titles of the window's menu, the
/// open one and the one under the pointer lifted off the band.
pub(super) fn draw_menu_bar(
    over: &mut Mesh,
    tree: &Widget,
    band: Rect,
    inputs: &FrameInputs,
    theme: &Theme,
) {
    let Some(entries) = menubar::entries(tree) else {
        return;
    };
    let m = inputs.metrics;
    let theme = tree.theme.as_deref().unwrap_or(theme);
    let size = menubar::title_size(m);
    // a bar sharing its row with the tree stands on the window's ground
    let inline = menubar::inline(tree);
    over.set_clip(None);
    over.set_ink(Ink::default());
    over.rect(
        band,
        if inline {
            theme.background
        } else {
            theme.popup
        },
    );
    let open = inputs
        .popups
        .and_then(|p| p.stack.as_ref())
        .and_then(|s| match s.owner {
            popup::Owner::Bar(title) => Some(title),
            _ => None,
        });
    let hover = inputs.popups.and_then(|p| p.bar_hover);
    for (title, rect) in menubar::titles(entries, band, m) {
        let live = menubar::live(entries, title);
        // under the hand or open: a rounded fill a line and its inset high
        if live && (open == Some(title) || hover == Some(title)) {
            let h = (m.line_sm + 2.0 * m.menu_title_y).min(rect.h);
            let lift = Rect::new(rect.x, rect.y + (rect.h - h) * 0.5, rect.w, h);
            over.round_rect(lift, m.radius_sm, theme.hover);
        }
        let label = menubar::label(entries, title);
        let w = font::width_in(menubar::TITLE_FACE, &label, size);
        font::text_in(
            over,
            menubar::TITLE_FACE,
            &label,
            rect.x + ((rect.w - w) * 0.5).max(0.0),
            rect.y + (rect.h - font::height(size)) * 0.5,
            size,
            if live {
                theme.text
            } else {
                theme.text_disabled
            },
        );
    }
    // A hairline under the band, so it reads as a strip and not as the top of
    // whatever is laid out under it; a bar sharing the row has none.
    if inline {
        return;
    }
    over.rect(
        Rect::new(band.x, band.y + band.h - m.divider_w, band.w, m.divider_w),
        theme.separator,
    );
}

/// **Every list of a stack**, first to last: the first raised as a menu is,
/// a submenu (or a list standing on its own) raised further, and the row
/// whose submenu is open shown open.
///
/// Each list comes in on its own ([`motion`]): the first off what opened it
/// (`owner`, where it stands now, else the stack's anchor), a submenu off
/// the row that opened it.
pub(crate) fn draw_stack(
    over: &mut Mesh,
    stack: &popup::Stack,
    lists: &[popup::Placed],
    owner: Option<Rect>,
    entrance: Option<&motion::Entrance>,
    m: &Metrics,
    theme: &Theme,
) {
    for (i, (level, at)) in stack.levels.iter().zip(lists).enumerate() {
        let from = match (i, stack.anchor) {
            (0, popup::Anchor::Below(a)) => Some(owner.unwrap_or(a)),
            (0, popup::Anchor::At(x, y)) => Some(Rect::new(x, y, 0.0, 0.0)),
            (0, popup::Anchor::Centre) => None,
            _ => {
                let parent = &lists[i - 1];
                let row = level.path.last().and_then(|r| parent.rows.get(*r));
                Some(row.map_or(parent.rect, |r| {
                    Rect::new(parent.rect.x, r.y, parent.rect.w, r.h)
                }))
            }
        };
        let mark = over.mark();
        let raised = if i > 0 || stack.anchor == popup::Anchor::Centre {
            Elevation::Lg
        } else {
            Elevation::Md
        };
        let open = stack
            .levels
            .get(i + 1)
            .and_then(|next| next.path.last().copied());
        draw_list(over, level, at, stack.text_size, open, raised, m, theme);
        // where it holds more rows than are seen, the host's one bar
        if let Some(bar) = at.bar(m) {
            over.set_clip(Some(at.rect));
            controls::scroll_thumb(over, bar.thumb, m, theme);
        }
        if let Some(entrance) = entrance {
            let t = entrance.progress(&motion::Part::List(stack.owner.clone(), level.path.clone()));
            over.move_since(mark, motion::motion(t, at.rect, from, m.motion_slide));
        }
    }
    over.set_clip(None);
}

/// **One list of the popup layer**, as the specification draws a menu: a
/// card of the popover's ground with rounded corners, a faint ring and the
/// shadow of its `raised`; its rows inside an inset, the one under the hand
/// (or whose submenu is `open`) on a rounded fill; a mark or an icon in the
/// left gutter, the label, its aside quieter after it, the key at the right
/// in the small size spaced wide, and a submenu's chevron; a disabled row
/// at half strength; a separator across the whole list. A list cut to its
/// place shows the host's one scroll bar, drawn by the stack.
#[allow(clippy::too_many_arguments)] // one list's parts, and the stack's state of it
fn draw_list(
    over: &mut Mesh,
    level: &popup::Level,
    at: &popup::Placed,
    size: f32,
    open: Option<usize>,
    raised: Elevation,
    m: &Metrics,
    theme: &Theme,
) {
    let rect = at.rect;
    let radius = m.radius_md;
    over.set_clip(None);
    Draw::new(over, m, theme).shadow(rect, radius, raised);
    over.round_rect(rect, radius, theme.popup);
    let glyph = font::height(size);
    // A list standing on its own says what it is on a strip, which ends in
    // its close mark -- a dialog's, drawn the same way.
    if let Some(strip) = at.strip {
        over.set_clip(Some(strip));
        let ty = strip.y + (strip.h - glyph) * 0.5;
        let close = at.close();
        let end = close.map_or(strip.x + strip.w, |c| c.x);
        font::text_ellipsis(
            over,
            popup::KEYS_TITLE,
            strip.x + m.menu_item_x + m.menu_inset,
            ty,
            (end - strip.x - 2.0 * m.menu_item_x).max(0.0),
            size,
            theme.text,
        );
        if let Some(c) = close {
            let x = controls::icon("x", font::symbol::CLOSE);
            font::text_centered(over, &x.to_string(), c, size, theme.text_dim);
        }
        over.rect(
            Rect::new(
                strip.x,
                strip.y + strip.h - m.divider_w,
                strip.w,
                m.divider_w,
            ),
            theme.separator,
        );
    }
    // the rows, cut to where they are seen: under the strip
    let body = at.body();
    over.set_clip(Some(body));
    let left = popup::indent(&level.entries, size, m);
    let right = popup::chevrons(&level.entries, m);
    let keys = popup::key_column(&level.entries, size, m);
    let small = popup::small_size(size, m);
    let chevron = controls::icon("chevron-right", font::symbol::POINT_RIGHT);
    for (i, (entry, row)) in level.entries.iter().zip(&at.rows).enumerate() {
        if row.y + row.h < body.y || row.y > body.y + body.h {
            continue; // scrolled out
        }
        if entry.is_separator() {
            let y = row.y + (row.h - m.divider_w) * 0.5;
            over.rect(Rect::new(rect.x, y, rect.w, m.divider_w), theme.separator);
            continue;
        }
        let lit = (level.hover == Some(i) || open == Some(i)) && entry.pickable();
        if lit {
            over.round_rect(*row, m.radius_sm, theme.hover);
        }
        let heading = matches!(entry.kind, crate::host::menu::EntryKind::Heading);
        let ink = if !entry.enabled && !heading {
            with_alpha(theme.text, 0.5)
        } else if lit {
            theme.hover_text
        } else {
            theme.text
        };
        let ty = row.y + (row.h - glyph) * 0.5;
        let x = row.x + m.menu_item_x;
        // the mark or the icon, in the left gutter
        let mark = entry.icon.or_else(|| {
            entry
                .marked()
                .then(|| controls::icon("check", font::symbol::CHECK))
        });
        if let Some(mark) = mark {
            font::text(over, &mark.to_string(), x, ty, size, ink);
        }
        if heading {
            // a section's name, in the medium weight, over the rows it names
            font::text_in(
                over,
                font::Family::UiMedium,
                &entry.label,
                x + left,
                ty,
                size,
                ink,
            );
            continue;
        }
        let avail = (row.w - 2.0 * m.menu_item_x - left - right - keys).max(0.0);
        let label_w = font::width(&entry.label, size).min(avail);
        font::text_ellipsis(over, &entry.label, x + left, ty, avail, size, ink);
        // what it says beside its label: quieter and smaller, cut first
        if let Some(aside) = &entry.aside {
            let ax = x + left + label_w + m.menu_aside;
            let room = (x + left + avail - ax).max(0.0);
            let ay = row.y + (row.h - font::height(small)) * 0.5;
            font::text_ellipsis(over, aside, ax, ay, room, small, theme.text_dim);
        }
        // The chord bound to the entry's verb, flush right before the
        // chevron's gutter, small and spaced wide: a hint, not the command.
        if let Some(key) = &entry.key {
            let ky = row.y + (row.h - font::height(small)) * 0.5;
            let mut kx = row.x + row.w - m.menu_item_x - right - popup::key_width(key, small);
            let step = popup::key_tracking(small);
            for c in key.chars() {
                let s = c.to_string();
                font::text(over, &s, kx, ky, small, theme.text_dim);
                kx += font::width(&s, small) + step;
            }
        }
        if entry.submenu().is_some() {
            let cw = font::width(&chevron.to_string(), size);
            let cx = row.x + row.w - m.menu_item_x - cw;
            font::text(over, &chevron.to_string(), cx, ty, size, ink);
        }
    }
    // more above or below is the bar's to say, as on every view that scrolls
    over.set_clip(None);
    over.round_border(rect, m.divider_w, radius, with_alpha(theme.text, 0.1));
}

/// **Where a bar's readings were drawn** ([`Section::live`]): the band and
/// each live section's index and rect, kept with the picture so a frame of
/// what moves draws them again where they stand ([`draw_status_live`]).
///
/// [`Section::live`]: crate::host::widget::Section::live
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StatusReadings {
    pub band: Rect,
    pub at: Vec<(usize, Rect)>,
}

/// Draws the **status bar** into `band`: one line of sections placed by
/// [`status::row`], the placement the hit test reads -- the owner's at the
/// two ends, what is under the pointer and the work in progress at the
/// right, and the last thing done between them. Its readings (a section
/// that is `live`, the server's figures) go on `live`, over the bar, and
/// where they were drawn is the answer.
///
/// It is drawn into the *overlay* mesh and last, so it reads over a heavy view
/// that runs to the window's edge. What colors a line is the only thing a line
/// is typed by: something done reads as quiet text, something refused reads as
/// the warning role, because the whole point of the bar is that a refusal is
/// seen without being looked for -- and a note about the host's own working
/// (debug builds only) reads as the accent's quiet form, since it is the one
/// kind of line that is not about the work.
pub(crate) fn draw_status(
    over: &mut Mesh,
    live: &mut Mesh,
    band: Rect,
    row: &status::Row,
    m: &Metrics,
    theme: &Theme,
) -> StatusReadings {
    let mut readings = StatusReadings {
        band,
        at: Vec::new(),
    };
    over.set_clip(Some(band));
    over.rect(band, theme.status_bar);
    // The edge that separates the bar from the work above it.
    over.rect(Rect::new(band.x, band.y, band.w, m.divider_w), theme.frame);
    let size = status::text_size(m);
    let text_y = (band.y + (band.h - font::height(size)) * 0.5).max(band.y);
    for (part, rect) in status::row(row, band, m) {
        match part {
            status::Part::Section(i) => match row.sections.get(i) {
                Some((_, section)) if section.live => readings.at.push((i, rect)),
                Some((_, section)) => draw_section(over, section, rect, m, theme),
                None => {}
            },
            status::Part::History => {
                let Some(line) = row.status.and_then(status::Status::last) else {
                    continue;
                };
                let color = match line.kind {
                    status::Kind::Refused => theme.warn,
                    status::Kind::Did => theme.text_dim,
                    // A note reports on the machine and not on the work, so
                    // it is colored apart from both -- the accent's quiet
                    // form, legible beside the dim text without competing
                    // with the warning a refusal is.
                    status::Kind::Note => theme.accent_dim,
                };
                let avail = (rect.w - m.pad).max(0.0);
                font::text_ellipsis(
                    over,
                    &line.text,
                    rect.x + m.pad * 0.5,
                    text_y,
                    avail,
                    size,
                    color,
                );
            }
            // **What is under the pointer**: a reading of the host's, said
            // while the pointer is there and gone when it leaves, so nothing
            // of it enters the log.
            status::Part::Reading => {
                let Some(said) = row.reading else { continue };
                let avail = (rect.w - 2.0 * m.pad).max(0.0);
                let w = font::width_in(font::Family::Figures, said, size).min(avail);
                font::text_ellipsis_in(
                    over,
                    font::Family::Figures,
                    said,
                    rect.x + rect.w - m.pad - w,
                    text_y,
                    w,
                    size,
                    theme.text,
                );
            }
            // **The owner's work in progress**: its name, then a bar filled
            // to the fraction done.
            status::Part::Progress => {
                let Some((fraction, label)) = row.progress else {
                    continue;
                };
                let bar_w = (band.w * 0.2).min(6.0 * m.control_h).max(0.0).min(rect.w);
                let bar_h = (band.h * 0.4).max(1.0);
                let bar = Rect::new(
                    rect.x + rect.w - m.pad - bar_w,
                    band.y + (band.h - bar_h) * 0.5,
                    bar_w,
                    bar_h,
                );
                over.rect(bar, theme.frame);
                over.rect(
                    Rect::new(bar.x, bar.y, bar.w * fraction, bar.h),
                    theme.accent,
                );
                if !label.is_empty() {
                    let w = (bar.x - rect.x - m.pad).max(0.0);
                    font::text_ellipsis(over, label, rect.x, text_y, w, size, theme.text_dim);
                }
            }
        }
    }
    over.set_clip(None);
    draw_readings(live, row, &readings, m, theme);
    readings
}

/// **A bar's readings again, in a frame of what moves**: drawn on `live`
/// where `kept` says they were, when the row places them there still.
/// Answers whether it did: a reading that grew a digit, or a row whose
/// other parts moved it, is placed anew by a whole frame.
pub(crate) fn draw_status_live(
    live: &mut Mesh,
    row: &status::Row,
    kept: &StatusReadings,
    m: &Metrics,
    theme: &Theme,
) -> bool {
    let at: Vec<(usize, Rect)> = status::row(row, kept.band, m)
        .into_iter()
        .filter_map(|(part, rect)| match part {
            status::Part::Section(i) => row
                .sections
                .get(i)
                .is_some_and(|(_, s)| s.live)
                .then_some((i, rect)),
            _ => None,
        })
        .collect();
    if at != kept.at {
        return false;
    }
    draw_readings(live, row, kept, m, theme);
    true
}

/// The readings of a bar, each in its rect, on the live layer.
fn draw_readings(
    live: &mut Mesh,
    row: &status::Row,
    readings: &StatusReadings,
    m: &Metrics,
    theme: &Theme,
) {
    if readings.at.is_empty() {
        return;
    }
    live.set_clip(Some(readings.band));
    for &(i, rect) in &readings.at {
        if let Some((_, section)) = row.sections.get(i) {
            draw_section(live, section, rect, m, theme);
        }
    }
    live.set_clip(None);
}

/// **One section of an owner's**, in `rect`: its dot, its icon and its text,
/// each a pad apart, inside the pad at either side. A section that names a
/// verb is drawn at full strength, as a tool is; one that only says
/// something, quieter.
fn draw_section(
    over: &mut Mesh,
    section: &status::Section,
    rect: Rect,
    m: &Metrics,
    theme: &Theme,
) {
    let size = status::text_size(m);
    let ink = if section.verb.is_some() {
        theme.text
    } else {
        theme.text_dim
    };
    let mut x = rect.x + m.pad;
    let cy = rect.y + rect.h * 0.5;
    if let Some(color) = section.dot.as_deref().and_then(|role| theme.get(role)) {
        let r = (font::height(size) * 0.4).max(1.0);
        over.disc(x + r, cy, r, color);
        x += 2.0 * r + m.pad * 0.5;
    }
    if let Some(c) = section
        .icon
        .as_deref()
        .and_then(clausters_gui_draw::font::outline::icon)
    {
        let icon_size = status::icon_size(m);
        let s = c.to_string();
        font::text(
            over,
            &s,
            x,
            cy - font::height(icon_size) * 0.5,
            icon_size,
            ink,
        );
        x += font::width(&s, icon_size) + m.pad * 0.5;
    }
    if !section.text.is_empty() {
        let w = (rect.x + rect.w - m.pad - x).max(0.0);
        let y = cy - font::height(size) * 0.5;
        // a live section's figures move in place (`status::section_w`)
        let family = if section.live {
            font::Family::Figures
        } else {
            font::Family::Ui
        };
        font::text_ellipsis_in(over, family, &section.text, x, y, w, size, ink);
    }
}

/// **Where the work-in-progress panel's parts are**, at the centre of `area`:
/// the panel, the bar inside it and the button that calls the work off. One
/// function for the drawing and the press, so a click lands on the button
/// that was drawn.
pub(crate) struct ProgressPanel {
    pub panel: Rect,
    pub bar: Rect,
    pub cancel: Rect,
}

/// What the bar over a picture whose columns are on their way says.
pub(crate) const ANALYZING: &str = "Analyzing";

/// What the button that calls the owner's work off says.
pub(crate) const CANCEL: &str = "Cancel";

pub(crate) fn progress_panel(area: Rect, m: &Metrics) -> ProgressPanel {
    let line = font::height(m.text_scale).max(1.0);
    let w = (area.w * 0.5).min(16.0 * m.control_h).max(0.0);
    let h = (line * 2.0 + m.control_h * 1.5 + m.pad * 5.0).min(area.h);
    let panel = Rect::new(
        area.x + (area.w - w) * 0.5,
        area.y + (area.h - h) * 0.5,
        w,
        h,
    );
    let inner = (panel.w - 2.0 * m.pad).max(0.0);
    let bar = Rect::new(
        panel.x + m.pad,
        panel.y + m.pad * 2.0 + line,
        inner,
        (m.control_h * 0.5).max(1.0),
    );
    let cw = (font::width(CANCEL, m.text_scale) + 2.0 * m.pad).min(inner);
    let cancel = Rect::new(
        panel.x + panel.w - m.pad - cw,
        panel.y + panel.h - m.pad - m.control_h,
        cw,
        m.control_h,
    );
    ProgressPanel { panel, bar, cancel }
}

/// **The owner's work in progress, over the window**: a panel at the
/// centre of `area` with what the work is called, a bar filled to the
/// fraction done, the percent and a button that calls the work off, over
/// the window's content dimmed -- so a long render (a reverse over hours) is
/// seen to be running and how far it has got, not taken for a window that
/// stopped, and can be stopped without closing the window. The status bar
/// carries the same reading at its right end; this is what a reader looking
/// at the work sees.
pub(crate) fn draw_progress_overlay(
    over: &mut Mesh,
    area: Rect,
    progress: &(f32, String),
    inputs: &FrameInputs,
    theme: &Theme,
) {
    let m = inputs.metrics;
    let (fraction, label) = progress;
    let fraction = fraction.clamp(0.0, 1.0);
    over.set_clip(Some(area));
    over.rect(area, with_alpha(theme.background, 0.45));
    let size = m.text_scale;
    let ProgressPanel { panel, bar, cancel } = progress_panel(area, m);
    over.rect(panel, theme.status_bar);
    over.border(panel, m.divider_w, theme.frame);
    let inner = panel.w - 2.0 * m.pad;
    let name = if label.is_empty() {
        "working"
    } else {
        label.as_str()
    };
    font::text_ellipsis(
        over,
        name,
        panel.x + m.pad,
        panel.y + m.pad,
        inner.max(0.0),
        size,
        theme.text,
    );
    over.rect(bar, theme.frame);
    over.rect(
        Rect::new(bar.x, bar.y, bar.w * fraction, bar.h),
        theme.accent,
    );
    let percent = format!("{:.0} %", fraction * 100.0);
    font::text(
        over,
        &percent,
        panel.x + m.pad,
        bar.y + bar.h + m.pad * 0.5,
        m.caption_scale,
        theme.text_dim,
    );
    over.rect(cancel, theme.accent_dim);
    font::text_centered(over, CANCEL, cancel, size, theme.text_on(theme.accent_dim));
    over.set_clip(None);
}

/// **How many channels a take's pictures show**: the waveform's, or the
/// spectrogram's where the waveform has none -- a waveform slot whose samples
/// were let go of while the spectrogram was shown (`SignalElement::reread`)
/// stays with no channels, and counted first it ruled a stereo spectrogram as
/// one row. At least one.
fn picture_channels(wave: Option<usize>, spectro: Option<usize>) -> usize {
    wave.filter(|&n| n > 0).or(spectro).unwrap_or(1).max(1)
}

#[cfg(test)]
mod tests {
    /// **A row is named in the corner of what is seen of it**: at its own top
    /// where it is whole, at the body's where it is scrolled part way out,
    /// and nowhere where too little is left to hold the name.
    #[test]
    fn a_row_keeps_its_name_while_it_is_seen() {
        use super::{Rect, name_corner};
        let m = super::Metrics::default();
        let body = Rect::new(10.0, 100.0, 400.0, 200.0);
        let at = |y: f32| name_corner(body, Rect::new(10.0, y, 400.0, 80.0), &m);
        let x = 10.0 + m.pad;
        assert_eq!(at(120.0), Some((x, 120.0 + m.pad)));
        assert_eq!(at(70.0), Some((x, 100.0 + m.pad)), "part of it above");
        assert_eq!(at(22.0), None, "two pixels of it left");
        assert_eq!(at(298.0), None, "two pixels of it in at the bottom");
        assert_eq!(at(400.0), None, "scrolled out");
    }

    /// **The server's figures are a reading on the bar's live layer.** A
    /// reply that moved them drew every window with a bar whole, laid out
    /// again, about once a second: 28 ms of a debug build with the
    /// multitrack's mixer open. Drawn on the live layer, as wide as their
    /// widest digits, a figure that moved is drawn where it stood, and
    /// only one that grew a digit asks to be placed anew.
    #[test]
    fn the_server_figures_are_drawn_on_the_live_layer_where_they_stood() {
        use crate::host::status::{Row, ServerStatus};
        use clausters_gui_draw::metrics::Metrics;
        use clausters_gui_draw::paint::Mesh;
        use clausters_gui_draw::rect::Rect;
        use clausters_gui_draw::theme::Theme;

        let said = |cpu: f64| {
            let status = ServerStatus {
                ugens: 40,
                synths: 3,
                groups: 2,
                defs: 9,
                avg_cpu: Some(cpu),
                peak_cpu: Some(cpu),
                nominal_sr: 48_000.0,
                actual_sr: 48_000.0,
                late_blocks: Some(0),
                starved: Some(0),
            };
            vec![(1, status.section())]
        };
        let (m, theme) = (Metrics::default(), Theme::default());
        let band = Rect::new(0.0, 380.0, 800.0, 20.0);
        let row = |sections| Row {
            sections,
            ..Row::default()
        };
        let five = said(5.0);
        let (mut over, mut live) = (Mesh::new(), Mesh::new());
        let kept = super::draw_status(&mut over, &mut live, band, &row(&five), &m, &theme);
        assert_eq!(kept.at.len(), 1, "the figures are the bar's one reading");
        assert!(!live.is_empty(), "drawn on the live layer");

        let seven = said(7.0);
        let mut again = Mesh::new();
        assert!(
            super::draw_status_live(&mut again, &row(&seven), &kept, &m, &theme),
            "a figure that moved stands where it was"
        );
        assert!(!again.is_empty());
        let twelve = said(12.0);
        assert!(
            !super::draw_status_live(&mut Mesh::new(), &row(&twelve), &kept, &m, &theme),
            "one that grew a digit is placed anew"
        );
    }

    /// A waveform slot that let its samples go counts no rows: the
    /// spectrogram shown instead is ruled per channel.
    #[test]
    fn a_picture_with_no_channels_leaves_the_count_to_the_other() {
        assert_eq!(super::picture_channels(Some(0), Some(2)), 2);
        assert_eq!(super::picture_channels(Some(2), Some(2)), 2);
        assert_eq!(super::picture_channels(Some(3), None), 3);
        assert_eq!(super::picture_channels(Some(0), None), 1);
        assert_eq!(super::picture_channels(None, None), 1);
    }

    /// A stacked take is one colour; overlaid channels are told apart.
    #[test]
    fn the_channels_of_one_take_are_one_colour_unless_overlaid() {
        assert_eq!(
            (0..4)
                .map(|ch| super::channel_series(false, ch))
                .collect::<Vec<_>>(),
            [0, 0, 0, 0]
        );
        assert_eq!(
            (0..3)
                .map(|ch| super::channel_series(true, ch))
                .collect::<Vec<_>>(),
            [0, 1, 2]
        );
    }

    use super::*;
    use crate::waveform::DEFAULT_DOMAIN;

    /// **The view's answer to what its second axis is**, which is the whole of
    /// what a sweep asks it. The drawing that answer feeds is
    /// [`selection`]'s and is tested there; what is tested here is that this
    /// pass hands it the pair the picture was drawn with.
    #[test]
    fn a_view_says_what_its_second_axis_measures() {
        let mut editor = EditorProps::body();
        editor.y_start = 0.25;
        editor.y_len = 0.5;
        assert_eq!(
            sweep_axis(&editor, Vertical::Value(DEFAULT_DOMAIN), Default::default()),
            selection::Vertical::Value {
                domain: DEFAULT_DOMAIN,
                window: (0.25, 0.5),
                lanes: Default::default(),
            },
        );
        // A texture's is a frequency, on the axis its shader maps through.
        let freq = Vertical::Frequency(24_000.0, FreqScale::Linear, 20.0);
        assert_eq!(
            sweep_axis(&editor, freq, Default::default()),
            selection::Vertical::Frequency {
                axis: (24_000.0, FreqScale::Linear, 20.0),
                window: (0.25, 0.5),
                lanes: Default::default(),
            },
        );
    }

    /// The vertical strip follows the domain the geometry was built through.
    /// Full scale keeps the amplitude ladders -- dBFS rungs walking outward from
    /// a silence line -- and a domain of the element's own is ruled as the plain
    /// value axis, because a rung at -6 dB says nothing over `[20, 20000]`.
    #[test]
    fn a_named_domain_is_ruled_as_a_value_axis() {
        let m = Metrics::default();
        let amp = amp_or_value_ticks(DEFAULT_DOMAIN, RulerY::Db, 16, 300.0, (0.0, 1.0), &m);
        assert!(
            amp.iter().any(|t| t.label.as_deref() == Some("-INF")),
            "full scale keeps the dBFS ladder: {amp:?}"
        );
        let named = amp_or_value_ticks((20.0, 20_000.0), RulerY::Db, 16, 300.0, (0.0, 1.0), &m);
        assert!(
            !named.iter().any(|t| t.label.as_deref() == Some("-INF")),
            "a named domain is not an amplitude axis: {named:?}"
        );
        assert!(
            named.iter().any(|t| t
                .label
                .as_deref()
                .and_then(|l| l.replace(['k', 'K'], "").parse::<f64>().ok())
                .is_some_and(|v| v > 1.0)),
            "it labels its own values: {named:?}"
        );
    }

    /// The ticks of a named domain land on the values they name: a value's
    /// fraction of the visible slice is its fraction of the lane, margin
    /// included, so the strip and the geometry cannot disagree.
    #[test]
    fn a_named_domains_ticks_land_where_the_geometry_puts_the_value() {
        let m = Metrics::default();
        let domain = (0.0f32, 400.0f32);
        let window = (0.2, 0.5);
        let ticks = amp_or_value_ticks(domain, RulerY::Norm, 16, 400.0, window, &m);
        assert!(!ticks.is_empty());
        for t in &ticks {
            let Some(v) = t.label.as_deref().and_then(|l| l.parse::<f64>().ok()) else {
                continue;
            };
            // Where the geometry puts that value, as a fraction of the lane.
            let d = crate::waveform::value_to_display(v as f32, domain.0, domain.1);
            let geometry = (d - window.0) / window.1;
            assert!(
                (geometry - t.frac).abs() < 1e-6,
                "tick {v} at {}, geometry at {geometry}",
                t.frac
            );
        }
    }
}
