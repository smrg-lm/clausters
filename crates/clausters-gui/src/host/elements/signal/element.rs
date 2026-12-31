//! **The signal element behind the trait**: the constructor the schema looks
//! up, and the one `impl Element` that gathers every door the rest of this
//! module answers.
//!
//! Nothing new is decided here. Each method is one line of routing to the file
//! that owns the answer -- [`bulk`](super::bulk) for what to load and where it
//! lands, [`slot`](super::slot) for what an uploaded picture is fed,
//! [`live`](super::live) for what a tick accumulates and how wide a read has to
//! be, [`chrome`](super::chrome) for the band left of a shared axis,
//! [`freq`](super::freq) for the one axis this element measures itself,
//! [`body`](super::body) for what it is inside a clip -- which is what makes
//! this file the *shape* of the seam rather than a place logic hides in.
//!
//! **What is drawn here and what is not.** The four presentations that go into
//! the window's one mesh draw in [`Element::draw`]; the two that cannot claim a
//! slot and describe their frame in [`Slotted::slots`], because a trace
//! decimated per pixel and a texture sampled per texel are pipelines the window
//! owns. The chrome *around* a heavy view -- the rulers, the playhead, the
//! selection, the readout -- stays the frame's: it is shared with the lane, the
//! roll and the free-standing ruler, and belongs to the **axis** rather than to
//! whatever is drawn on it.

use std::sync::Arc;

use serde_json::{Map, Value};

use super::live::{CORRELATION_SECONDS, trail_seconds};
use super::{Presentation, SignalElement, Source};
use crate::host::graphics::meters;
use crate::host::graphics::selection;
use crate::host::graphics::signal::{phasescope, plot, spectrum};
use crate::host::pointer::Pointer;
use crate::host::widget::element::BodyRole;
use crate::host::widget::element::{
    Claim, ControlPart, Ctx, Element, Events, FreqAxis, Input, Live, Loaded, Measured, Needs,
    OnAxis, PointTip, Read, SampleBlock, Samples, Scrolls, SlotFill, SlotFrame, SlotKey, Slotted,
    StackSeen, TextureLook, TimeSpace, ValueAxis,
};
use crate::host::widget::{EditorProps, GestureMap};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

/// Builds the element from a `signal` node's props -- every view of a signal,
/// in one constructor, because there is one element: the props say which point
/// of the product ([`super::point`]) and the rest are read over that base.
pub(crate) fn build(
    props: &Map<String, Value>,
    blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(crate::host::elements::build::signal_element(
        props, blobs,
    )?))
}

impl SignalElement {
    /// **Whether this view is drawn on the live layer**: a forward-only view
    /// of a bus, which shows what the last tick read and nothing else. A
    /// navigable view and a stored one are the window's picture, and so is a
    /// view whose picture is a texture -- that is uploaded with a whole frame.
    fn on_live_layer(&self) -> bool {
        // no bus sounds nothing, and what reads nothing is the picture's
        let reads = self.source.bus().is_some_and(|bus| bus.bus >= 0);
        (reads && !self.caps.navigable && self.slot_kind().is_none())
            || self.bands.as_ref().is_some_and(|bands| bands.driven())
    }

    /// The four presentations the shared mesh can carry. The two navigable
    /// heavy ones draw nothing here -- their picture is the slot's -- and a
    /// stored view of a live source has nothing to draw until it has data.
    fn paint(&self, d: &mut Draw, ctx: &Ctx) {
        let rect = ctx.rect;
        match (self.presentation, &self.source) {
            // The navigable heavy views: the slot draws the *picture*, on the
            // GPU, and the label strip is not part of it -- so it is drawn
            // here, out of the same helper and into the same mesh as every
            // other view's, over the rect the slot's body was taken out of.
            (Presentation::Signal | Presentation::TimeFrequency, _) if self.caps.navigable => {
                meters::label_strip(d, self.display.label.as_deref(), rect);
            }
            // A forward-only trace: the audio-rate window the tick aligned, or
            // the control bus's rolling history.
            (Presentation::Signal, Source::Bus(bus)) => {
                if bus.rate.is_audio() {
                    meters::draw_wave(
                        d,
                        rect,
                        &meters::WaveParams {
                            window: &self.live.window,
                            min: self.domain().0,
                            max: self.domain().1,
                            window_ms: bus.window_ms,
                            trigger: bus.trigger,
                            overlay: self.display.overlay,
                            ruler: self.editor.ruler != crate::host::widget::Ruler::Off,
                            ruler_y: self.editor.y_strip(),
                            label: self.display.label.as_deref(),
                            layers: &self.layers,
                            loudness: self.live_curve(),
                        },
                    );
                } else {
                    let samples: Vec<f32> = self.live.history.iter().copied().collect();
                    meters::draw_scope(
                        d,
                        rect,
                        &samples,
                        self.domain().0,
                        self.domain().1,
                        self.display.label.as_deref(),
                        &self.layers,
                    );
                }
            }
            (Presentation::Phase, _) => phasescope::draw_phasescope(
                d,
                rect,
                &self.live.trail,
                self.live.correlation,
                self.display.label.as_deref(),
            ),
            (Presentation::Spectrum, Source::Bus(_)) => {
                let params = spectrum::SpectrumParams {
                    sample_rate: ctx.world.sample_rate,
                    fft_size: self.spectral.fft_size,
                    db_floor: self.spectral.db_floor,
                    db_ceil: self.spectral.db_ceil,
                    freq_scale: self.spectral.freq_scale,
                    tuning: self.spectral.tuning,
                    peak_hold: self.spectral.peak_hold,
                    ruler: self.editor.ruler != crate::host::widget::Ruler::Off,
                    ruler_y: self.editor.y_strip(),
                    // The window the axis can show, not the one that was asked
                    // for: the floor of the analysis is part of the drawing.
                    x_view: self.freq_window(ctx.world.sample_rate),
                    y_view: self.editor.y_view(),
                    label: self.display.label.as_deref(),
                    gains: self.bands.as_ref().map(|_| self.band_range),
                };
                spectrum::draw_spectrum(d, rect, &self.live.spectra, &params);
                self.draw_bands(d, rect, ctx.world.sample_rate);
            }
            // A stored signal nobody navigates: the mesh plot, whichever of the
            // two presentations it shows.
            (_, Source::Data(_)) => plot::draw(d, rect, &self.plot_params(ctx.world.sample_rate)),
            // A live source with no live renderer for its presentation (a
            // stored presentation over a bus): nothing to draw until it has one.
            (_, Source::Bus(_)) => {}
        }
    }
}

impl Element for SignalElement {
    fn kept(&self) -> &'static [&'static str] {
        &[]
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        self.apply(key, v)
    }

    /// **The owner's menu over the samples**: its verbs over the selection,
    /// as the bar lists them, with the selection as it is.
    fn context_menu(
        &mut self,
        _at: (f64, f64),
        _input: &Input,
    ) -> Option<(
        Vec<crate::host::menu::Entry>,
        crate::host::widget::element::Events,
    )> {
        (!self.item_menu.is_empty()).then(|| {
            (
                self.item_menu.clone(),
                crate::host::widget::element::Events::none(),
            )
        })
    }

    fn drawn_width(&self) -> f32 {
        self.drawn_px.get()
    }

    fn note_width(&self, px: f32) {
        self.drawn_px.set(px);
    }

    fn scrolls(&self, ctx: &Ctx) -> Option<Scrolls> {
        self.scrolled(ctx)
    }

    /// **The columns of its body its axis' marks moved through**: the
    /// selection and the cursor drawn over it (by the frame for a view
    /// standing alone, by its pane over the pane's body otherwise), and
    /// nothing for the pointer, whose reading the status bar says. Whole
    /// where a stored plot marks the point under the pointer, and where a
    /// loudness measures the selection.
    fn reached(&self, ctx: &Ctx, was: &Read) -> Option<Vec<Rect>> {
        if was.pointer != ctx.world.cursor && self.marks_pointer() {
            return None;
        }
        let now = Read::marks_of(ctx.time.as_ref());
        if now == was.marks() {
            return Some(Vec::new());
        }
        let loudness = || self.layers.drawn_measures().any(|(m, _)| m.is_loudness());
        if now.0 != was.sel && loudness() {
            return None;
        }
        let time = ctx.time.as_ref()?;
        let (body, _) = OnAxis::axis_body(self, ctx.rect, ctx.indent, ctx.metrics)?;
        Some(selection::moved_columns(
            body,
            &time.view,
            was.marks(),
            now,
            ctx.metrics.trace_w,
        ))
    }

    fn stack_seen(&self, rect: Rect, indent: f32, m: &Metrics) -> Option<StackSeen> {
        let (body, _) = OnAxis::axis_body(self, rect, indent, m)?;
        let (lanes, rows) = (self.lanes(m), self.rows(self.channels()));
        Some(StackSeen {
            body,
            span: crate::host::scroll::Span::new(body.h + lanes.overflow(rows, body.h), body.h),
            at: lanes.clamped(rows, body.h),
        })
    }

    fn channel_scroll(&self) -> Option<f32> {
        Some(self.lane_scroll)
    }

    /// The channels a hand scrolled to stay in view over a window defined
    /// again, a panel shown beside them or a view of the take put in; and the
    /// band a hand has stays in it.
    fn carry_view(&mut self, from: &dyn Element) {
        let was = from
            .as_any()
            .and_then(|a| a.downcast_ref::<SignalElement>());
        if let Some(mut was) = was.and_then(|was| was.bands.clone()) {
            self.bands = was.restated(self.bands.take());
        }
        if let Some(scroll) = from.channel_scroll() {
            self.lane_scroll = scroll;
        }
    }

    fn set_lane_scroll(&mut self, px: f32, _m: &Metrics) -> bool {
        let px = px.max(0.0);
        let moved = (px - self.lane_scroll).abs() > 0.5;
        self.lane_scroll = px;
        moved
    }

    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        if !self.on_live_layer() {
            self.paint(d, ctx);
        }
    }

    /// The take's envelope, every channel over the others, whichever way the
    /// view itself draws it; a view of what is live holds no whole.
    fn draw_whole(&self, d: &mut Draw, strip: Rect, total: f64) {
        use crate::host::graphics::signal::trace::{self, TraceStyle};
        let Some(data) = self.source.data().filter(|_| total > 0.0) else {
            return;
        };
        let trace = data.trace();
        let per_unit = f64::from(strip.w) / total;
        // **no wider than the strip**: a take longer than its axis -- the one
        // before, on the axis of the file that replaced it -- is as many
        // columns as it has frames
        let from = (self.editor.offset * per_unit).max(0.0);
        let to = (self.editor.offset + trace.frames() as f64) * per_unit;
        let rect = Rect::new(
            strip.x + from as f32,
            strip.y,
            (to.min(f64::from(strip.w)) - from) as f32,
            strip.h,
        );
        let left = f64::from(strip.x) + self.editor.offset * per_unit;
        let (lo, hi) = self.domain();
        let (mesh, m, theme) = d.parts();
        for ch in 0..trace.channels() {
            trace::draw_channel(
                mesh,
                rect,
                &trace,
                ch,
                |x| (f64::from(x) - left) / per_unit,
                |s| (left + s * per_unit) as f32,
                |v| strip.y + strip.h * (1.0 - (v - lo) / (hi - lo).max(f32::EPSILON)),
                TraceStyle::new(theme.text_dim, m.divider_w),
            );
        }
    }

    /// A view fed live is drawn whole on the live layer: everything it shows
    /// -- the trace, the field under it, the label -- is what the last tick
    /// read, and a window with it in keeps the rest of its picture.
    fn draw_live(&self, d: &mut Draw, ctx: &Ctx) {
        if self.on_live_layer() {
            self.paint(d, ctx);
        }
    }

    /// The mark of a **stored** view's reading: a hairline and a dot on the
    /// trace under the pointer. It rides the overlay mesh for the same reason
    /// a timeline view's chrome does -- it reads over the picture, not into
    /// it.
    fn draw_over(&self, d: &mut Draw, ctx: &Ctx) {
        if let Some(said) = self.plot_readout(ctx) {
            plot::draw_marker(d, &said);
        }
    }

    /// **What a stored view reads under the pointer**, which the status bar
    /// says: the sample or the bin, named.
    fn reading(&self, ctx: &Ctx) -> Option<String> {
        self.plot_readout(ctx).map(|said| said.text)
    }

    /// **What a stack answers a query with**: the layers, in the form they were
    /// written in -- the word list where every layer is at its defaults, the
    /// array where any of them is not. A script reads back what it set, and a
    /// script that set nothing reads what the presentation drew.
    fn info(&self) -> Vec<(String, Value)> {
        let mut info = vec![("layers".into(), Value::String(self.layers.to_wire()))];
        if let Some(bands) = &self.bands {
            info.push(("bands".into(), bands.props()));
        }
        info
    }

    /// The bands state what they are the views of, where they are of any.
    fn states(&self, key: &str) -> bool {
        key == "bands" && self.bands.as_ref().is_some_and(|b| b.shows_params())
    }

    /// Each part of a band that shows a parameter ([`super::bands`]).
    fn parts(&self) -> Vec<(ControlPart, i32)> {
        self.bands.as_ref().map_or(Vec::new(), |b| b.parts())
    }

    fn drive(&mut self, part: Option<&ControlPart>, bus: Option<i32>) {
        if let (Some(bands), Some(part)) = (&mut self.bands, part) {
            bands.drive(part, bus);
        }
    }

    fn show(&mut self, part: Option<&ControlPart>, value: &Value) {
        if let (Some(bands), Some(part)) = (&mut self.bands, part) {
            bands.show(part, value);
        }
    }

    fn bus_value(&self, part: Option<&ControlPart>, read: f32) -> Value {
        match (&self.bands, part) {
            (Some(bands), Some(part)) => bands.bus_value(part, read),
            _ => Value::from(read),
        }
    }

    fn part_said(&self, part: &ControlPart) -> Option<String> {
        self.bands.as_ref()?.part_said(part)
    }

    fn pointer(&self, at: (f64, f64), input: &Input) -> Option<Pointer> {
        self.on_band(at, input).then_some(Pointer::Move)
    }

    fn tip_at(&self, at: (f64, f64), input: &Input) -> Option<PointTip> {
        self.band_tip(at, input)
    }

    fn press(&mut self, at: (f64, f64), input: &Input) -> Claim {
        self.band_press(at, input)
    }

    fn drag(&mut self, at: (f64, f64), input: &Input) -> Events {
        self.band_drag(at, input)
    }

    fn release(&mut self, _at: (f64, f64), _inside: bool, _input: &Input) -> Events {
        self.band_release();
        Events::none()
    }

    fn wheel(&mut self, at: (f64, f64), delta: (f64, f64), input: &Input) -> Option<Events> {
        self.band_wheel(at, delta.1, input)
    }

    fn needs(&self) -> Needs {
        let mut needs = Needs {
            retention: self.retention(),
            bulk: self.want(),
            slot: self.slot_kind(),
            ..Default::default()
        };
        // A control-rate trace reads a bus **value**; every other live view
        // reads recorded samples out of a tap.
        // **A loudness curve is fed a stream, not a window.** The triggered
        // window a scope draws is re-read every tick and overlaps itself; a
        // meter fed that would count the same audio several times. So a view
        // measuring loudness asks for the bus's *history*, which is
        // de-duplicated by stream position, and asks for at least the longest
        // window it reads.
        if self.wants_loudness() && self.source.bus().is_some_and(|bus| bus.rate.is_audio()) {
            needs.retention = needs
                .retention
                .max(clausters_core::analysis::loudness::SHORT_TERM_SECONDS as f32);
        }
        needs.live = self.on_live_layer();
        if let Some(bands) = &self.bands {
            needs.buses.extend(bands.buses());
        }
        if let Some(bus) = self.source.bus().filter(|bus| bus.bus >= 0) {
            match self.presentation {
                // The phase view is a stereo pair by construction: a bus and
                // the one beside it, whatever `channels` says.
                // Its trail and its reading come out of the buses' histories.
                Presentation::Phase => {
                    needs.taps.extend([bus.bus, bus.bus + 1]);
                    needs.retention = needs
                        .retention
                        .max(trail_seconds(bus.window_ms))
                        .max(CORRELATION_SECONDS);
                }
                Presentation::Signal if !bus.rate.is_audio() => needs.buses.push(bus.bus),
                _ => needs
                    .taps
                    .extend((0..bus.channels as i32).map(|k| bus.bus + k)),
            }
        }
        needs
    }

    fn tick(&mut self, live: &Live) -> bool {
        SignalElement::tick(self, live)
    }

    fn body_role(&self) -> Option<BodyRole> {
        Some(BodyRole::Take)
    }

    /// **A take's samples are the whole of the box it fills** -- samples run
    /// edge to edge, so there is no empty space inside one -- and it is claimed
    /// only when the take can actually be edited (`editable`).
    ///
    /// That gate is what keeps a clip draggable: a clip's take is built with
    /// every capability off, so it never takes the press and the background
    /// stays the clip's. A take a script *did* make editable is a different
    /// statement -- the samples are what the hand is there for, the way it is in
    /// an editor's own view -- and the clip is then moved from its grips or by
    /// naming its layer.
    fn layer_hit(&self, at: (f64, f64), input: &Input) -> bool {
        self.caps.editable && input.rect.contains(at.0, at.1)
    }

    fn draw_body(&self, d: &mut Draw, rect: Rect, time: &TimeSpace) {
        SignalElement::draw_body(self, d, rect, time);
    }

    fn hover_readout(&self) -> bool {
        !self.is_live()
    }

    fn pending_edit(&self) -> Option<&crate::host::widget::element::PendingEdit> {
        self.pending.as_ref()
    }

    fn set_pending_edit(
        &mut self,
        pending: Option<crate::host::widget::element::PendingEdit>,
    ) -> bool {
        // Only a navigable trace can hold one: it is the presentation where a
        // sample is a thing on screen, and the only one whose samples the
        // owner can be asked to change.
        if !self.caps.navigable || self.presentation != Presentation::Signal {
            return false;
        }
        self.pending = pending;
        true
    }

    fn gesture_map(&self) -> Option<GestureMap> {
        SignalElement::gesture_map(self)
    }

    fn zoom_about(&self) -> f64 {
        SignalElement::zoom_about(self)
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }

    fn samples(&self) -> Option<&dyn Samples> {
        Some(self)
    }

    fn samples_mut(&mut self) -> Option<&mut dyn Samples> {
        Some(self)
    }

    fn measured(&self) -> Option<&dyn Measured> {
        Some(self)
    }

    fn measured_mut(&mut self) -> Option<&mut dyn Measured> {
        Some(self)
    }

    fn on_axis(&self) -> Option<&dyn OnAxis> {
        Some(self)
    }

    fn on_axis_mut(&mut self) -> Option<&mut dyn OnAxis> {
        Some(self)
    }

    fn slotted(&self) -> Option<&dyn Slotted> {
        Some(self)
    }

    fn slotted_mut(&mut self) -> Option<&mut dyn Slotted> {
        Some(self)
    }
}

impl SignalElement {
    /// **The body, and its time ruler under it, move with the axis**, for a
    /// trace or a picture of a take navigated in time; a live view, whose
    /// picture is the newest samples wherever the view stands, cannot say.
    fn scrolled(&self, ctx: &Ctx) -> Option<Scrolls> {
        if !self.navigates_time() || self.is_live() {
            return None;
        }
        let (body, _) = OnAxis::axis_body(self, ctx.rect, ctx.indent, ctx.metrics)?;
        let bottom = ctx.rect.y + ctx.rect.h;
        let m = ctx.metrics;
        // the names of its rows stay at its left as it moves
        let last = crate::host::frame::channel_name(self.rows(self.channels()));
        let names = clausters_gui_draw::font::width(&last, m.caption_scale) + 2.0 * m.pad;
        Some(Scrolls {
            body: Rect::new(body.x, body.y, body.w, (bottom - body.y).max(0.0)),
            margin: crate::host::frame::ruler_pinned(m).max(names),
        })
    }
}

impl OnAxis for SignalElement {
    /// Where the axis lies inside the rect, and whether a vertical surface sits
    /// beside it. A signal view answers for itself rather than taking the
    /// generic body, because the **label strip is the element's**: nothing
    /// outside it knows whether this widget carries one, so a hit test that
    /// took the generic answer would map a pointer onto a body the picture is
    /// not drawn in.
    fn axis_body(&self, rect: Rect, indent: f32, m: &Metrics) -> Option<(Rect, bool)> {
        Some((
            crate::host::layout::timeline_body(
                rect,
                &self.editor,
                self.display.label.is_some(),
                indent,
                m,
            ),
            self.editor.y_strip(),
        ))
    }

    fn editor(&self) -> Option<&EditorProps> {
        Some(&self.editor)
    }

    fn editor_mut(&mut self) -> Option<&mut EditorProps> {
        Some(&mut self.editor)
    }

    fn navigates_time(&self) -> bool {
        SignalElement::navigates_time(self)
    }

    fn gutter(&self, m: &Metrics) -> f32 {
        SignalElement::gutter(self, m)
    }

    fn rows(&self, uploaded: usize) -> usize {
        SignalElement::rows(self, uploaded)
    }

    fn lanes(&self, m: &Metrics) -> crate::host::bands::Lanes {
        SignalElement::lanes(self, m)
    }

    /// A navigable view of stored samples is a take, and a take's axis ends
    /// with it; a live view slides and bounds nothing.
    fn bounds_axis(&self) -> bool {
        self.caps.navigable && !self.is_live()
    }

    fn centres_y_zoom(&self) -> bool {
        SignalElement::centres_y_zoom(self)
    }

    fn value_axis(
        &self,
        rect: Rect,
        indent: f32,
        m: &Metrics,
        channels: usize,
    ) -> Option<ValueAxis> {
        SignalElement::value_axis(self, rect, indent, m, channels)
    }
}

impl Slotted for SignalElement {
    fn fills(&mut self) -> Vec<(SlotKey, SlotFill)> {
        SignalElement::fill(self)
            .into_iter()
            .map(|fill| (SlotKey::SELF, fill))
            .collect()
    }

    fn slot_dropped(&mut self) {
        self.slot_dirty = true;
    }

    /// What a claimed slot draws this frame. The horizontal window is not here:
    /// it is the **navigation group's**, which is addressed by an id this
    /// element does not carry, and the lane count is the slot's own.
    fn slots(&self, ctx: &Ctx) -> Vec<(SlotKey, SlotFrame)> {
        self.one_slot(ctx)
            .map(|frame| (SlotKey::SELF, frame))
            .into_iter()
            .collect()
    }
}

impl Samples for SignalElement {
    fn bulk_of(&mut self, bufnum: i32, _data: Loaded) -> bool {
        // An answer for a take this view does not read is consumed rather
        // than applied through its own source's unlabelled fallback.
        self.source_buffer() != Some(bufnum)
    }

    fn wants_reload(&mut self) -> Option<crate::host::widget::element::Bulk> {
        self.take_reload()
    }

    fn tap_frames(&self, sample_rate: f64) -> usize {
        SignalElement::tap_frames(self, sample_rate)
    }

    fn bulk(&mut self, data: Loaded) -> bool {
        self.take(data)
    }

    fn owed_summary(&self) -> Option<crate::host::widget::element::OwedSummary> {
        self.owed_summary
    }

    fn summary_base(&self) -> usize {
        self.source
            .data()
            .map_or(super::DEFAULT_BASE_BUCKET, |d| d.base_bucket.max(1))
    }

    fn drawn_px(&self) -> f32 {
        self.drawn_px.get()
    }

    fn another_take(&self) -> bool {
        self.source.data().is_some_and(|d| d.another_take)
    }

    fn let_go_of_picture(&mut self) {
        if let Some(data) = self.source.data_mut() {
            data.body = None;
            data.another_take = false;
            self.slot_dirty = true;
        }
    }

    fn set_overviewed(&mut self, on: bool) {
        if let Some(data) = self.source.data_mut() {
            data.overviewed = on;
        }
    }

    fn owe_summary(&mut self, owed: Option<crate::host::widget::element::OwedSummary>) -> bool {
        if self.source_buffer().is_none() {
            return false;
        }
        self.owed_summary = owed;
        true
    }

    fn written(&self) -> Option<u64> {
        self.written_frames()
    }

    fn set_written(&mut self, frames: u64) -> bool {
        if !self.fills || self.written == frames {
            return false;
        }
        self.written = frames;
        self.slot_dirty = true;
        true
    }

    fn write_buckets(&mut self, start_frame: u64, bucket: usize, stats: &[f32]) -> bool {
        SignalElement::write_buckets(self, start_frame, bucket, stats)
    }

    fn set_window(&mut self, start: u64, channels: usize, samples: &[f32]) -> bool {
        SignalElement::set_window(self, start, channels, samples)
    }

    fn set_detail(&mut self, start: u64, bucket: usize, stats: &[f32]) -> bool {
        SignalElement::set_detail(self, start, bucket, stats)
    }

    fn stream_want(&self) -> Option<(i32, usize)> {
        SignalElement::stream_want(self)
    }

    fn sample_shape(&self) -> Option<(usize, u64)> {
        SignalElement::sample_shape(self)
    }

    fn source_buffer(&self) -> Option<i32> {
        SignalElement::source_buffer(self)
    }

    fn segments(&self) -> Option<Arc<crate::host::disk::List>> {
        self.source.data()?.segments.clone()
    }

    fn list_to_copy(&self, server_rate: f64) -> Option<(Arc<crate::host::disk::List>, f64)> {
        let list = self.source.data()?.segments.clone()?;
        Some((list, self.freq_rate(server_rate)))
    }

    fn settle_long(&mut self, list: Option<Arc<crate::host::disk::List>>) {
        self.settled(list);
    }

    fn name_list(&mut self, key: i32) -> bool {
        let Some(data) = self.source.data_mut() else {
            return false;
        };
        if data.segments.is_none() {
            return false;
        }
        data.buffer = Some(key);
        true
    }

    fn samples_rate(&self) -> Option<f64> {
        (self.editor.sample_rate > 0.0).then_some(self.editor.sample_rate)
    }

    fn write_samples(&mut self, ch: usize, start: u64, values: &[f32]) -> bool {
        SignalElement::write_samples(self, ch, start, values)
    }

    fn resummarize(&mut self, ch: Option<usize>, start: u64, frames: usize) -> bool {
        SignalElement::resummarize(self, ch, start, frames)
    }

    fn summary_bucket(&self) -> Option<usize> {
        SignalElement::summary_bucket(self)
    }

    fn sample_block(&self, start: u64, frames: u64, server_rate: f64) -> Option<SampleBlock> {
        SignalElement::sample_block(self, start, frames, server_rate)
    }

    fn owner_copies(&self) -> bool {
        self.owner_copies
    }

    fn sample_value(&self, channel: usize, frame: usize) -> Option<f32> {
        let data = self.source.data()?;
        let trace = data.trace();
        trace
            .reads(frame, frame + 1)
            .then(|| trace.at(channel, frame as f64))
    }

    /// **The samples this element was drawing, kept.** What travels is the
    /// inline run and the resolved pyramid, both behind an `Arc`, so honouring
    /// a keep costs two refcount bumps against re-sending the audio.
    ///
    /// Only between two **stored** sources: a bus has no past to keep, and a
    /// def that turned a stored view into a live one is describing a different
    /// picture rather than the same one twice. Where the def names a resource
    /// of its own (a file, a peaks cache, a server buffer) that resource is the
    /// answer and the loader will read it, so the keep steps aside -- it is a
    /// word about bulk that came over the wire, and nothing else.
    fn keep_bulk(&mut self, from: &dyn Element) -> bool {
        let Some(Source::Data(was)) = from
            .as_any()
            .and_then(|a| a.downcast_ref::<SignalElement>().map(|el| &el.source))
        else {
            return false;
        };
        let Source::Data(now) = &mut self.source else {
            return false;
        };
        if now.path.is_some() || now.cache.is_some() || now.buffer.is_some() {
            return false;
        }
        now.samples = Arc::clone(&was.samples);
        now.body = was.body.clone();
        if was.reads_raw() {
            now.segments = was.segments.clone();
            now.buffer = was.buffer;
            now.named = was.named.clone();
            now.written_in = was.written_in.clone();
            now.settled = was.settled;
        }
        self.read_whole_if_needed();
        self.slot_dirty = true;
        self.refresh_analysis();
        true
    }
    /// The summary of the same server buffer, carried: the pyramid (with the
    /// spans read back and the finer grids under it, all behind one `Arc`)
    /// and how far a recording had written. Only between two stored sources
    /// naming the same buffer and no file or cache, holding the same channels
    /// in the same form, from an element that holds a summary, and only when
    /// neither def told it to read the buffer again.
    fn carry_resolved(&mut self, from: &dyn Element) -> bool {
        let Some(was_el) = from
            .as_any()
            .and_then(|a| a.downcast_ref::<SignalElement>())
        else {
            return false;
        };
        // Told to read again by either def -- the one it was or the one it is
        // now, which can say `reload` in the same message -- the owner is
        // saying these samples changed: the picture is carried to be drawn
        // until the new one has come, and the read is still owed.
        let reload = was_el.reload_asked || self.reload_asked;
        let form = self.draws_form();
        let spans = self.reads_spans();
        let Source::Data(was) = &was_el.source else {
            return false;
        };
        let Source::Data(now) = &mut self.source else {
            return false;
        };
        // **A list keeps its take key across a def**: the key is the host's,
        // given to the element the def built before, and the def names the
        // list rather than the key. A list that changed is the same take
        // edited, so the picture is carried and the read is owed.
        let mut reload = reload;
        // **A file read a span at a time is the same list while it is as it
        // was**, which whoever loads for the host looks at: the list and its
        // picture are carried, and the file is still to be looked at.
        let raw = spans
            && was.reads_raw()
            && now.segments.is_none()
            && now.cache.is_none()
            && now.path.is_some()
            && now.path == was.named
            && now.channels == was.channels;
        if raw {
            now.segments = was.segments.clone();
            now.buffer = was.buffer;
        }
        if let (Some(was_list), Some(now_list)) = (&was.segments, &now.segments)
            && now.buffer.is_none()
            && was.buffer.is_some()
        {
            now.buffer = was.buffer;
            reload |= was_list != now_list;
        }
        let same = now.buffer.is_some()
            && now.buffer == was.buffer
            && (now.path.is_none() || raw)
            && now.cache.is_none()
            && was.path.is_none()
            && was.cache.is_none()
            && now.bulk == was.bulk
            && now.channels == was.channels
            && now.base_bucket == was.base_bucket;
        if !same || now.body.is_some() {
            return false;
        }
        // **A list's picture is one form, not every form**: a server buffer
        // is one resource the element rebuilds into a trace or a texture,
        // but a list's summary is a pyramid and its spectrogram is columns
        // analyzed where they are looked at. A def that moved between the
        // two keeps the take key and asks for the other picture.
        if now.segments.is_some() && was_el.draws_form() != form {
            return false;
        }
        let Some(body) = &was.body else {
            return false;
        };
        now.body = Some(Arc::clone(body));
        self.written = was_el.written;
        self.reload_asked = reload;
        self.owed_summary = was_el.owed_summary;
        self.drawn_px.set(was_el.drawn_px.get());
        self.slot_dirty = true;
        self.refresh_analysis();
        true
    }

    fn patch_span(&mut self, start: u64, channels: usize, samples: &[f32]) -> bool {
        SignalElement::patch_span(self, start, channels, samples)
    }
}

impl Measured for SignalElement {
    fn navigates_freq(&self) -> bool {
        SignalElement::navigates_freq(self)
    }

    fn freq_axis(&self, rect: Rect, m: &Metrics, sample_rate: f64) -> Option<FreqAxis> {
        SignalElement::freq_axis(self, rect, m, sample_rate)
    }

    fn freq_window_of(&self, sample_rate: f64, want: Option<(f64, f64)>) -> Option<(f64, f64)> {
        self.freq_window_shown(sample_rate, want)
    }

    fn freq_min_span(&self, sample_rate: f64, start: f64) -> Option<f64> {
        SignalElement::freq_min_span(self, sample_rate, start)
    }
}

impl SignalElement {
    /// The look a texture slot is sampled with -- shared by the view and by the
    /// clip body, which differ only in the axis they are drawn against.
    pub(crate) fn look(&self) -> TextureLook {
        TextureLook {
            db_floor: self.spectral.db_floor,
            db_ceil: self.spectral.db_ceil,
            freq_scale: self.spectral.freq_scale,
            colormap: self.spectral.colormap,
            normalize: self.spectral.normalize,
            interpolate: self.spectral.interpolate,
            tuning: self.spectral.tuning,
            analysis: (
                self.spectral.fft_size,
                self.spectral.hop,
                self.spectral.wintype,
            ),
            keep: self.spectral.keep,
        }
    }

    /// The mesh plot's parameters, borrowed out of the element -- the drawing
    /// and its hover readout read the same ones, so a hairline lands on the
    /// curve under it. A plot over a bus has no samples: it is the case that
    /// draws nothing at all.
    /// The live loudness curve this element draws, or `None` when no measure
    /// asks for one or the meter has taken no readings yet.
    fn live_curve(&self) -> Option<crate::host::graphics::signal::loudness::LiveCurve> {
        use crate::host::graphics::signal::trace::Measure;
        let state = self.live.loudness.as_ref()?;
        let readings: Vec<(Measure, f32, Vec<f32>)> = self
            .layers
            .drawn_measures()
            .filter(|(m, _)| m.is_loudness())
            .map(|(m, alpha)| {
                let run = match m {
                    Measure::Short => &state.short,
                    _ => &state.momentary,
                };
                (m, alpha, run.iter().copied().collect())
            })
            .collect();
        (!readings.is_empty()).then(|| crate::host::graphics::signal::loudness::LiveCurve {
            readings,
            y: self.editor.y_view(),
            domain: self.loudness.domain(),
            target: self.loudness.target,
            ruler: self.loudness.ruler,
        })
    }

    /// The [`plot::Readout`] of a stored view under the pointer; `None` for
    /// one on a time axis that navigates, which the time views' pass reads
    /// instead, and for a live one.
    /// Whether it marks the point under the pointer: a stored plot does, and
    /// so does a stored spectrum that navigates, whose axis is its own.
    fn marks_pointer(&self) -> bool {
        !self.navigates_time() && matches!(self.source, Source::Data(_))
    }

    fn plot_readout(&self, ctx: &Ctx) -> Option<plot::Readout> {
        if !self.marks_pointer() {
            return None;
        }
        let params = self.plot_params(ctx.world.sample_rate);
        plot::readout(ctx.rect, &params, ctx.metrics, ctx.world.cursor?)
    }

    pub(super) fn plot_params(&self, sample_rate: f64) -> plot::PlotParams<'_> {
        let (samples, channels): (&[f32], usize) = match &self.source {
            Source::Data(data) => (&data.samples, data.channels),
            Source::Bus(_) => (&[], 1),
        };
        plot::PlotParams {
            samples,
            channels,
            view: if self.presentation == Presentation::Spectrum {
                plot::PlotView::Spectrum
            } else {
                plot::PlotView::Signal
            },
            overlay: self.display.overlay,
            sample_rate: self.editor.sample_rate,
            min: self.value.min,
            max: self.value.max,
            ruler: self.editor.ruler,
            ruler_y: self.editor.y_strip(),
            spectrum: self.analysis.as_deref(),
            db_floor: self.spectral.db_named.0.then_some(self.spectral.db_floor),
            db_ceil: self.spectral.db_named.1.then_some(self.spectral.db_ceil),
            freq_scale: self.spectral.freq_scale,
            tuning: self.spectral.tuning,
            // What the axis can show, not what was asked of it.
            x_view: self.freq_window(sample_rate),
            y_view: self.editor.y_view(),
            label: self.display.label.as_deref(),
            layers: &self.layers,
            values: self.editor.measures_values(),
            written: self.written_frames(),
        }
    }
}

impl SignalElement {
    /// The one picture a signal is, or `None` when it draws on the mesh.
    fn one_slot(&self, ctx: &Ctx) -> Option<SlotFrame> {
        if !self.caps.navigable {
            return None;
        }
        let body = crate::host::layout::timeline_body(
            ctx.rect,
            &self.editor,
            self.display.label.is_some(),
            ctx.indent,
            ctx.metrics,
        );
        // **One slot frame for the whole stack**, whatever the base
        // presentation is: the layers share the body, the axis and the chrome,
        // and which of them is a texture and which a trace is the stack's to
        // say rather than the presentation's.
        match self.presentation {
            Presentation::Signal | Presentation::TimeFrequency => Some(SlotFrame::Signal {
                body,
                layers: self.drawn_layers().into_owned(),
                axis: self.axis_domain(),
                domain: self.domain(),
                y: self.editor.y_view(),
                overlay: self.display.overlay,
                lanes: self.lanes(ctx.metrics),
                loudness: self.loudness.frame(),
                look: self.look(),
                placed: None,
                mirrored: false,
                route: None,
                greyed: false,
                gain: None,
                sum: None,
            }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::host::guidef::GuiNode;
    use crate::host::widget::element::{Ctx, TimeSpace};
    use crate::host::widget::{Widget, WidgetKind};
    use crate::viewport::View;
    use clausters_gui_draw::draw::Draw;
    use clausters_gui_draw::metrics::Metrics;
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::rect::Rect;
    use clausters_gui_draw::theme::Theme;

    /// **A group's axis is not a container's.** `Ctx::time` carries two
    /// different facts: the axis a *body* is drawn against, and -- since a leaf
    /// placed on its own reads its navigation group's window through the same
    /// field -- the axis a standalone view shares. This element once read the
    /// second as the first and drew itself as a chromeless body: a still plot
    /// that had a group space drew two points against an axis that was not its
    /// own instead of its own picture over its own samples.
    ///
    /// So the door decides, not the context: a body is drawn through
    /// `Element::draw_body` and nothing else, and `draw` means the same thing
    /// whether or not an axis came with it.
    #[test]
    fn a_still_plot_draws_the_same_with_or_without_a_group_axis() {
        let json = r#"{"id":1,"type":"signal","view":"trace","navigable":0,"min":-1.0,"max":1.0,
            "label":"a plot","data":[0.0,0.5,-0.5,1.0,-1.0,0.25,0.0,-0.75]}"#;
        let w = Widget::from_node(1, &GuiNode::parse(json.as_bytes()).unwrap(), &[]).unwrap();
        let WidgetKind::Custom(el) = &w.kind else {
            panic!("a signal is an element")
        };
        let (m, theme) = (Metrics::default(), Theme::default());
        let world = Default::default();
        let ctx = |time| Ctx {
            world: &world,
            metrics: &m,
            rect: Rect::new(0.0, 0.0, 400.0, 200.0),
            indent: 0.0,
            clip: None,
            scale: 1.0,
            time,
            focused: false,
            hovered: false,
            clock: 0.0,
            text_fit: 1.0,
            covered: 0.0,
            header: None,
        };
        let draw = |time| {
            let mut mesh = Mesh::default();
            el.draw(&mut Draw::new(&mut mesh, &m, &theme), &ctx(time));
            mesh.positions().collect::<Vec<_>>()
        };

        let alone = draw(None);
        assert!(!alone.is_empty(), "a plot with samples draws something");
        let in_a_group = draw(Some(TimeSpace::of(
            View {
                start: 0.0,
                len: 8.0,
            },
            8.0,
        )));
        assert_eq!(
            alone, in_a_group,
            "the group's window is chrome for the axis to draw, not a licence \
             to draw this element as somebody else's body"
        );
    }

    /// **A view's default stack is its presentation's**, and naming one
    /// replaces it: a spectrogram draws its texture until a stack says what
    /// else is on the body.
    #[test]
    fn the_presentation_states_the_stack_and_a_prop_replaces_it() {
        use crate::host::graphics::signal::layers::Paint;
        let el = |json: &str| {
            let w = Widget::from_node(1, &GuiNode::parse(json.as_bytes()).unwrap(), &[]).unwrap();
            w.signal().expect("a signal element").clone()
        };
        let spectral = el(r#"{"id":1,"type":"signal","view":"spectrogram","navigable":1}"#);
        assert!(spectral.is_texture_view());
        assert!(!spectral.draws_traces());
        let trace = el(r#"{"id":1,"type":"signal","view":"trace","navigable":1}"#);
        assert!(!trace.is_texture_view());
        assert!(trace.draws_traces());

        // The acceptance case: a texture with the wave over it, on one body.
        let both = el(r#"{"id":1,"type":"signal","view":"trace","navigable":1,
                "layers":["spectrogram",{"draw":"peak","y":"box"},{"draw":"rms","y":"box","alpha":0.5}]}"#);
        assert!(both.is_texture_view() && both.draws_traces());
        assert_eq!(
            both.axis_domain(),
            crate::host::elements::signal::Domain::Frequency
        );
        assert_eq!(
            both.layers.alpha_of(Paint::Measure(
                crate::host::graphics::signal::trace::Measure::Rms
            )),
            Some(0.5)
        );
    }

    /// **The axis is ruled even when no layer claims it.** A stack whose
    /// layers are all in boxes of their own still has a vertical -- it is what
    /// a zoom acts on -- so the element answers with its presentation's own
    /// quantity rather than with nothing, which is what a hidden claimant used
    /// to leave behind.
    #[test]
    fn a_stack_of_boxes_still_rules_the_presentation_s_axis() {
        use crate::host::elements::signal::Domain;
        let el = |json: &str| {
            let w = Widget::from_node(1, &GuiNode::parse(json.as_bytes()).unwrap(), &[]).unwrap();
            w.signal().expect("a signal element").clone()
        };
        let boxed = el(
            r#"{"id":1,"type":"signal","view":"spectrogram","navigable":1,
                "layers":[{"draw":"spectrogram","y":"box"},{"draw":"peak","y":"box"}]}"#,
        );
        assert_eq!(boxed.axis_domain(), Domain::Frequency, "the view's own");
        let hidden = el(r#"{"id":1,"type":"signal","view":"trace","navigable":1,
                "layers":[{"draw":"spectrogram","visible":false},{"draw":"peak","y":"box"}]}"#);
        assert_eq!(
            hidden.axis_domain(),
            Domain::Amplitude,
            "hiding the claimant gives the axis back to the presentation"
        );
    }

    /// The stack is read back the way it was written, which is what makes it
    /// queryable at all.
    #[test]
    fn a_query_answers_the_stack() {
        let w = Widget::from_node(
            1,
            &GuiNode::parse(br#"{"id":1,"type":"signal","view":"trace","measure":"peak rms"}"#)
                .unwrap(),
            &[],
        )
        .unwrap();
        let info: Vec<(String, serde_json::Value)> = w.kind.info();
        assert_eq!(
            info.iter().find(|(k, _)| k == "layers").map(|(_, v)| v),
            Some(&serde_json::json!("peak rms"))
        );
    }

    /// **A list's summary is not its spectrogram.** A server buffer is one
    /// resource every form is rebuilt from, but a list of segments is read
    /// as a pyramid for a trace and as columns for a texture, so a take that
    /// moves to the spectrogram alone asks for it under the take key it
    /// keeps -- on a live set, and on a def that rebuilds it. On a live set
    /// the peaks are kept for the trace to come back to.
    #[test]
    fn a_list_moved_to_the_spectrogram_asks_for_it() {
        use crate::host::widget::element::{Bulk, Element, Samples};
        let def = |measure: &str| {
            let json = format!(
                r#"{{"id":1,"type":"signal","view":"trace","measure":"{measure}",
                    "segments":{{"channels":1,"sample_rate":48000.0,"parts":[
                        {{"path":"/a.wav","start":0,"frames":4096,"source_channels":1,
                          "source_frames":4096,"source_rate":48000.0}}]}}}}"#
            );
            let w = Widget::from_node(1, &GuiNode::parse(json.as_bytes()).unwrap(), &[]).unwrap();
            w.signal().expect("a signal element").clone()
        };
        let summarized = || {
            let mut wave = def("peak rms");
            assert!(wave.name_list(-2));
            wave.source.data_mut().unwrap().body = Some(std::sync::Arc::new(
                crate::waveform::WaveformData::from_interleaved(&[0.5; 4096], 1, 64),
            ));
            assert_eq!(wave.want(), None, "the trace has its picture");
            wave
        };

        let mut live = summarized();
        assert!(live.set("layers", &serde_json::json!("spectrogram")));
        assert!(matches!(live.take_reload(), Some(Bulk::Buffer(-2))));
        assert!(matches!(live.want(), Some(Bulk::Buffer(-2))));
        // **The pyramid is kept while the spectrogram is shown**, with the
        // grid a zoom grew in it, and is drawn again with nothing asked; it
        // is never analyzed as if it were the list's samples.
        assert!(
            live.analyzable().is_none(),
            "a list's columns are the list's"
        );
        assert!(live.source.data().unwrap().body.is_some());
        assert!(live.set("layers", &serde_json::json!("peak rms")));
        assert_eq!(live.take_reload(), None, "the trace has its picture");
        assert!(live.slot_dirty, "and draws it again");
        // An edit while the spectrogram is shown leaves the pyramid of the
        // samples as they were, so it is forgotten and asked again.
        assert!(live.set("layers", &serde_json::json!("spectrogram")));
        live.take_reload();
        live.reread();
        assert!(live.source.data().unwrap().body.is_none());

        let was = summarized();
        let mut rebuilt = def("spectrogram");
        assert!(!rebuilt.carry_resolved(&was), "the peaks are not carried");
        assert!(
            matches!(rebuilt.want(), Some(Bulk::Buffer(-2))),
            "the take key is"
        );

        let mut same = def("peak rms");
        assert!(same.carry_resolved(&was), "a trace still carries its own");
    }

    /// **Two layers cannot claim one vertical for two quantities**, and the
    /// refusal happens at both doors: the def fails to build, and a live set
    /// leaves the picture as it was.
    #[test]
    fn a_second_claim_on_the_axis_is_refused() {
        let def = GuiNode::parse(
            br#"{"id":1,"type":"signal","view":"trace","navigable":1,
                 "layers":["spectrogram","peak"]}"#,
        )
        .unwrap();
        let built = Widget::from_node(1, &def, &[]);
        assert!(
            built.is_err(),
            "a stack with a texture and a wave both on the axis is not a picture"
        );

        let mut w = Widget::from_node(
            1,
            &GuiNode::parse(br#"{"id":1,"type":"signal","view":"trace","navigable":1}"#).unwrap(),
            &[],
        )
        .unwrap();
        let WidgetKind::Custom(el) = &mut w.kind else {
            panic!("a signal is an element")
        };
        assert!(
            !el.set("layers", &serde_json::json!(["spectrogram", "peak"])),
            "and the same stack over the wire is refused too"
        );
        assert!(
            el.set(
                "layers",
                &serde_json::json!(["spectrogram", {"draw": "peak", "y": "box"}])
            ),
            "...until one of them takes the box"
        );
    }

    /// **A stack that draws both fills both slots**, out of the one source: the
    /// pyramid its traces are decimated from and the analysis its texture is
    /// sampled from, which is why such a view asks for the samples rather than
    /// for either summary.
    #[test]
    fn a_layered_view_fills_a_geometry_slot_and_a_texture_slot() {
        use crate::host::widget::element::SlotFill;
        let ramp: Vec<String> = (0..2048)
            .map(|k| format!("{:.4}", (k as f32 * 0.01).sin()))
            .collect();
        let w = Widget::from_node(
            1,
            &GuiNode::parse(
                format!(
                    r#"{{"id":1,"type":"signal","view":"trace","navigable":1,
                         "window_size":256,"hop":128,
                         "layers":["spectrogram",{{"draw":"peak","y":"box"}}],
                         "data":[{}]}}"#,
                    ramp.join(",")
                )
                .as_bytes(),
            )
            .unwrap(),
            &[],
        )
        .unwrap();
        let mut el = w.signal().expect("a signal element").clone();
        let fills = el.fill();
        assert_eq!(fills.len(), 2, "one picture per slot, out of one source");
        assert!(matches!(fills[0], SlotFill::Geometry(_)));
        assert!(matches!(fills[1], SlotFill::Texture(_)));
        assert!(el.fill().is_empty(), "and neither is uploaded twice");
    }
}
