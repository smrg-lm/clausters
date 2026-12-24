//! **What a live view keeps between ticks**, and the one tick that advances it.
//!
//! A signal element over a **bus** is fed forward-only: the source has a
//! present and no past, so whatever a view shows over time is something *it*
//! accumulated -- a rolling trace's history, an oscilloscope's triggered window,
//! a spectrum's smoothed curves, a waterfall's rolling transform. All four used
//! to live in the front, in four maps keyed by widget id, filled by four walks
//! of the tree that each matched on the kind. They are one struct here, and one
//! [`SignalElement::tick`].
//!
//! **The rate is the reason this is not the draw.** A tick runs at the front's
//! steady animation rate, so a scope scrolls at a speed the reader can read
//! whatever the window's repaint rate happens to be -- a window that repaints
//! twice must not scroll twice, and one that repaints never must not lose its
//! history. The draw that follows only ever draws what the tick left.
//!
//! The one thing that stays outside is the **retained history of a bus**
//! ([`crate::host::live::BusHistory`]), because it is the bus's and not the drawing's: one per bus
//! however many views watch it, filled once per tick and read here through
//! [`Live::history`].

use std::collections::VecDeque;
use std::fmt;

use crate::host::graphics::oscil;

use super::{Presentation, SignalElement};
use crate::host::graphics::signal::phasescope;
use crate::host::graphics::signal::spectrum::SpectrumState;
use crate::host::graphics::signal::waterfall::Waterfall;
use crate::host::live::{TapWindow, paired};
use crate::host::widget::element::Live;
use clausters_core::analysis::measure::correlation_running;

/// Most recent control-bus samples a rolling trace keeps and plots.
pub(crate) const SCOPE_HISTORY: usize = 512;

/// How many loudness readings a live curve keeps -- the same depth a rolling
/// trace keeps of its bus, for the same reason: a curve is read as a shape, and
/// the shape is the last few hundred readings.
pub(crate) const LOUDNESS_HISTORY: usize = 512;

/// **What a live loudness layer keeps**: the meter it feeds and the readings it
/// has taken off it.
///
/// This is the live half of the same measurement a stored view reads off a
/// [`Profile`](clausters_core::analysis::loudness::Profile) -- the *streaming* face of the
/// core's one algorithm, fed from the bus's retained history so no sample is
/// counted twice and none is skipped. A meter fed from the triggered display
/// window instead would be fed overlapping windows and would read the same
/// audio several times over, which is why this reads the history and not the
/// window beside it.
#[derive(Clone)]
pub struct LiveLoudness {
    meter: clausters_core::analysis::loudness::LoudnessMeter,
    channels: usize,
    rate: f64,
    /// The stream position just past the newest sample already fed.
    at: Option<u64>,
    /// The readings, oldest first: what a meter showed at each tick.
    pub momentary: VecDeque<f32>,
    pub short: VecDeque<f32>,
}

impl LiveLoudness {
    fn new(channels: usize, rate: f64) -> Self {
        LiveLoudness {
            meter: clausters_core::analysis::loudness::LoudnessMeter::new(channels, rate),
            channels,
            rate,
            at: None,
            momentary: VecDeque::new(),
            short: VecDeque::new(),
        }
    }

    /// Whether this state is still the one a bus of `channels` at `rate` wants
    /// -- a `/gui_set` of either is a different measurement, not a continuation
    /// of this one.
    fn matches(&self, channels: usize, rate: f64) -> bool {
        self.channels == channels && self.rate == rate
    }

    /// Feeds whatever each channel's history has grown since the last tick, and
    /// takes one reading of each window.
    ///
    /// The channels are advanced **together**, by the shortest run any of them
    /// grew, because a loudness is a sum across the channels of one instant: a
    /// frame built from one channel's newest samples and another's older ones
    /// would be a measurement of audio that never existed.
    fn advance(&mut self, histories: &[&crate::host::live::BusHistory]) {
        // **A channel that has read nothing yet has grown nothing**, and it
        // counts in the minimum rather than dropping out of it: skipping it
        // would take another channel's run as the run *every* channel grew and
        // then read that many samples off the empty one. The reading waits a
        // tick instead, which is what "the channels are advanced together"
        // means when one of them has not started.
        let fresh = histories
            .iter()
            .map(|h| match (h.end(), self.at) {
                (None, _) => 0,
                (Some(end), Some(at)) => (end.saturating_sub(at) as usize).min(h.samples().len()),
                (Some(_), None) => h.samples().len(),
            })
            .min()
            .unwrap_or(0);
        // The position every channel has been read up to, which is `None` while
        // any of them has none: a position taken from the channels that *do*
        // have one would make the late channel's first samples read as already
        // consumed. `min` over the options answers exactly that, since `None`
        // is the smallest.
        let end = histories.iter().map(|h| h.end()).min().flatten();
        if fresh > 0 {
            let channels = self.channels;
            let mut block = Vec::with_capacity(fresh * channels);
            for i in 0..fresh {
                for h in histories {
                    let samples = h.samples();
                    block.push(samples[samples.len() - fresh + i]);
                }
            }
            self.meter.feed(&block);
        }
        self.at = end;
        push_sample_capped(
            &mut self.momentary,
            self.meter.momentary() as f32,
            LOUDNESS_HISTORY,
        );
        push_sample_capped(
            &mut self.short,
            self.meter.short_term() as f32,
            LOUDNESS_HISTORY,
        );
    }
}

impl fmt::Debug for LiveLoudness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveLoudness")
            .field("channels", &self.channels)
            .field("readings", &self.momentary.len())
            .finish()
    }
}

/// **How long a correlation is read over**, in seconds: what such a meter
/// integrates, long enough for a needle that moves gently.
pub const CORRELATION_SECONDS: f32 = 0.6;

/// How long a pair takes to fade off a phasescope's trail, in seconds, from its
/// `window_ms`: at most two seconds, past which a figure is a filled field.
pub fn trail_seconds(window_ms: f32) -> f32 {
    (window_ms / 1000.0).clamp(0.001, 2.0)
}

/// What a live presentation accumulates from a forward-only source. Empty for a
/// view over stored samples, which has its past already.
#[derive(Clone, Default)]
pub struct LiveState {
    /// A control-rate trace's rolling history, oldest first.
    pub history: VecDeque<f32>,
    /// The triggered multichannel window an audio-rate trace draws.
    pub window: TapWindow,
    /// The pairs a phasescope draws.
    pub trail: phasescope::Trail,
    /// A phasescope's reading of how the pair moves together, over
    /// [`CORRELATION_SECONDS`]; `None` for silence.
    pub correlation: Option<f32>,
    /// The persistent analysis of a live spectrum, one state per channel.
    pub spectra: Vec<SpectrumState>,
    /// The rolling time-frequency transform of a retained waterfall.
    pub roll: Option<Waterfall>,
    /// The streaming loudness meter and its readings, for a view whose
    /// measures ask for a loudness curve.
    pub loudness: Option<LiveLoudness>,
}

impl fmt::Debug for LiveState {
    /// The accumulated windows are hundreds of samples apiece and say nothing a
    /// reader of a `{:?}` tree wants: the sizes are the state.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveState")
            .field("history", &self.history.len())
            .field("window", &self.window.frames())
            .field("trail", &self.trail.pairs())
            .field("spectra", &self.spectra.len())
            .field("roll", &self.roll.is_some())
            .field("loudness", &self.loudness.is_some())
            .finish()
    }
}

impl SignalElement {
    /// One tick of whatever this element accumulates. A view over stored
    /// samples does nothing here -- its past is the data it was given.
    ///
    /// A live view answers that it moved on every tick: a trace scrolls and
    /// a window re-triggers whether or not the signal changed, and telling a
    /// still one from a moving one would cost the comparison a frame saves.
    pub fn tick(&mut self, live: &Live) -> bool {
        let Some(bus) = self.source.bus().filter(|bus| bus.bus >= 0).cloned() else {
            return false;
        };
        // **What a tick accumulates is what the stack draws**, not what the
        // presentation is named: a live view with a texture under its trace
        // needs both the rolling transform and the triggered window, and
        // asking the name for one of them would leave the other layer drawing
        // nothing. The spectrum and the phase view have no stack of their own
        // and answer for themselves.
        match self.presentation {
            Presentation::Phase => {
                self.tick_phase(live, &bus);
                return true;
            }
            Presentation::Spectrum => {
                self.tick_spectrum(live, &bus);
                return true;
            }
            _ => {}
        }
        if self.is_texture_view() {
            self.tick_roll(live, &bus);
        }
        if self.draws_traces() {
            // A control-rate trace takes one sample per tick; an audio-rate one
            // re-triggers a whole window out of the tap.
            if bus.rate.is_audio() {
                self.tick_window(live, &bus);
                self.tick_loudness(live, &bus);
            } else {
                push_sample(&mut self.live.history, live.control(bus.bus));
            }
        }
        true
    }

    /// The seconds of its bus this element wants kept addressable, `0.0` for
    /// one that reads only the present.
    pub fn retention(&self) -> f32 {
        self.source.bus().map_or(0.0, |bus| bus.retention.max(0.0))
    }

    /// The window one tick reads out of each of this element's taps, in frames
    /// -- the sizing half of what [`tick`](Self::tick) then reads, stated where
    /// the read itself is written so the two cannot drift apart.
    ///
    /// A retained view, the phase view among them, answers `0`: it reads its
    /// bus's *history*, which the retention span sizes ([`Needs::retention`]),
    /// not a window of its own.
    ///
    /// [`Needs::retention`]: crate::host::widget::Needs::retention
    pub fn tap_frames(&self, sample_rate: f64) -> usize {
        let Some(bus) = self.source.bus() else {
            return 0;
        };
        if self.presentation == Presentation::Spectrum {
            return self.spectral.fft_size;
        }
        // A control-rate trace is read as a bus value, one number per tick, and
        // a texture layer reads its bus's history rather than a window -- so the
        // read is the traces' when there are any, and nothing otherwise.
        if !self.draws_traces() || !bus.rate.is_audio() {
            return 0;
        }
        // The trigger searches past the display window, so the raw read is
        // wider than what is drawn.
        oscil::raw_frames(oscil::display_frames(bus.window_ms, sample_rate))
    }

    /// The audio-rate trace's triggered window: the trigger is searched in the
    /// **first** channel and the found alignment applied to every channel, so
    /// the channels keep their true relative phase. A `hold` trace keeps its
    /// last window; one whose first channel has no data yet is left alone
    /// (later channels with no data draw silence, so a short run does not blank
    /// the whole view).
    fn tick_window(&mut self, live: &Live, bus: &super::Bus) {
        if bus.hold {
            return;
        }
        let display = oscil::display_frames(bus.window_ms, live.rate());
        let raw = oscil::raw_frames(display);
        let Some(chans) = live.read_together(bus.bus, bus.channels, raw) else {
            return;
        };
        let (start, locked) = oscil::align(&chans[0], display, bus.trigger);
        let end = (start + display).min(chans[0].len());
        let mut samples = Vec::with_capacity((end - start) * bus.channels);
        for f in start..end {
            for ch in &chans {
                samples.push(ch[f]);
            }
        }
        self.live.window = TapWindow {
            samples,
            channels: bus.channels,
            locked,
        };
    }

    /// **The live loudness curve**: the meter fed from the bus's retained
    /// history, one reading a tick.
    ///
    /// It is the tick's work and not the draw's for the reason every live view
    /// states: a window that repaints twice must not measure twice, and one
    /// that repaints never must not lose its readings.
    fn tick_loudness(&mut self, live: &Live, bus: &super::Bus) {
        if !self.wants_loudness() || !bus.rate.is_audio() {
            self.live.loudness = None;
            return;
        }
        let (channels, rate) = (bus.channels.max(1), live.rate());
        let histories: Vec<&crate::host::live::BusHistory> = (0..channels)
            .filter_map(|k| live.history(bus.bus + k as i32))
            .collect();
        if histories.len() != channels {
            return;
        }
        let state = match self.live.loudness.take() {
            Some(state) if state.matches(channels, rate) => state,
            _ => LiveLoudness::new(channels, rate),
        };
        let state = self.live.loudness.insert(state);
        state.advance(&histories);
    }

    /// **The goniometer's trail**: the pairs of a bus and the one beside it
    /// over the last [`trail_seconds`], out of the buses' histories.
    ///
    /// A history has every sample once and knows where it is in the stream,
    /// which settles what a read of the newest window left moving. The two
    /// channels are paired by position, since a pair one block apart opens a
    /// mono line into an ellipse; and a pair is on the trail from the frame it
    /// is written until it has faded, whatever the frame rate, so the figure
    /// changes only as the signal does. What a long trail keeps of its older
    /// pairs is chosen **by position** ([`phasescope::Trail::new`]).
    fn tick_phase(&mut self, live: &Live, bus: &super::Bus) {
        if bus.hold {
            return;
        }
        let (Some(left), Some(right)) = (live.history(bus.bus), live.history(bus.bus + 1)) else {
            return;
        };
        let frames = |seconds: f32| (seconds as f64 * live.rate()).round() as usize;
        let trail = frames(trail_seconds(bus.window_ms)).max(2);
        let Some((l, r, end)) = paired(left, right, trail) else {
            return;
        };
        self.live.trail = phasescope::Trail::new(l, r, end - l.len() as u64);
        self.live.correlation = paired(left, right, frames(CORRELATION_SECONDS))
            .and_then(|(l, r, _)| correlation_running(l, r));
    }

    /// One FFT window per channel, folded into the persistent analysis (the
    /// smoothed and peak-hold curves). A channel with no data yet keeps the
    /// curve it had, so a gap does not flash the display to the floor.
    fn tick_spectrum(&mut self, live: &Live, bus: &super::Bus) {
        let (size, averaging, peak_hold) = (
            self.spectral.fft_size,
            self.spectral.averaging,
            self.spectral.peak_hold,
        );
        self.live
            .spectra
            .resize_with(bus.channels, || SpectrumState::new(size));
        let mut raw = Vec::new();
        for (k, state) in self.live.spectra.iter_mut().enumerate() {
            state.ensure_size(size);
            raw.resize(state.window_len(), 0.0);
            if live.read(bus.bus + k as i32, &mut raw) {
                state.update(&raw, averaging, peak_hold);
            }
        }
    }

    /// The retained waterfall: the columns the bus's history has grown since
    /// the last tick. The **history is the bus's and the transform is the
    /// view's** -- two views of one bus may analyze it at different sizes -- and
    /// this is where the two meet.
    fn tick_roll(&mut self, live: &Live, bus: &super::Bus) {
        if bus.retention <= 0.0 {
            self.live.roll = None;
            return;
        }
        let rate = live.rate() as f32;
        let (window_size, hop) = (self.spectral.fft_size, self.spectral.hop.max(1));
        // The span in columns: the seconds the axis declared, at this
        // transform's own hop. The texture's cap applies on top.
        let columns = ((bus.retention as f64 * rate as f64) / hop as f64).ceil() as usize;
        let roll = match self.live.roll.take() {
            // A `/gui_set` of the analysis restarts the roll: the columns of one
            // transform are not the columns of another.
            Some(roll) if roll.matches(window_size, hop, rate) => roll,
            _ => Waterfall::new(window_size, hop, rate, columns),
        };
        let roll = self.live.roll.insert(roll);
        roll.set_capacity(columns);
        if let Some(history) = live.history(bus.bus)
            && let Some(end) = history.end()
        {
            roll.advance(history.samples(), end);
        }
    }
}

/// Pushes one value into a rolling history, capped at `cap`.
fn push_sample_capped(history: &mut VecDeque<f32>, value: f32, cap: usize) {
    history.push_back(value);
    while history.len() > cap {
        history.pop_front();
    }
}

/// Pushes one sample into a rolling history, capped at [`SCOPE_HISTORY`].
fn push_sample(history: &mut VecDeque<f32>, value: f32) {
    history.push_back(value);
    while history.len() > SCOPE_HISTORY {
        history.pop_front();
    }
}

#[cfg(test)]
mod tests {
    //! Driven the way the front drives it: build a tree, hand it a source, and
    //! tick -- because the tick *is* what these accumulate through. The source
    //! is a `BusSource` rather than a closure, so a test reads its data through
    //! the same door the segment and the stream do.

    use std::collections::HashMap;

    use super::*;
    use crate::host::guidef::GuiNode;
    use crate::host::live::tick_tree;
    use crate::host::seams::BusSource;
    use crate::host::widget::Widget;

    /// A source that answers control buses with their index and fills a tap
    /// window from `fill`, so what a view accumulated says where it read.
    struct Source<F: Fn(i32, &mut [f32])> {
        offset: f32,
        fill: F,
    }

    impl<F: Fn(i32, &mut [f32]) + Send + Sync> BusSource for Source<F> {
        fn control(&self, index: usize) -> f32 {
            index as f32 + self.offset
        }

        fn read_bus(&self, bus: i32, out: &mut [f32]) -> bool {
            (self.fill)(bus, out);
            true
        }
    }

    fn tree(json: &str) -> Widget {
        Widget::from_node(1, &GuiNode::parse(json.as_bytes()).unwrap(), &[]).unwrap()
    }

    /// The live state of the one signal element in `tree`.
    fn state(tree: &Widget, id: i32) -> &LiveState {
        &tree.find(id).unwrap().signal().expect("a signal").live
    }

    fn tick(tree: &mut Widget, source: &dyn BusSource) {
        let histories = HashMap::new();
        tick_tree(
            tree,
            &Live {
                bus: Some(source),
                sample_rate: 48_000.0,
                dt: 1.0 / 60.0,
                histories: &histories,
            },
        );
    }

    /// A control-rate trace takes **one sample per tick** and keeps the newest
    /// window of them -- which is what makes the scroll time-based rather than
    /// repaint-based.
    #[test]
    fn a_control_trace_advances_one_sample_a_tick_and_caps() {
        let mut w = tree(
            r#"{"type":"window","children":[{"id":2,"type":"signal","view":"trace","bus":3,"rate":"control"}]}"#,
        );
        for i in 0..(SCOPE_HISTORY + 10) {
            tick(
                &mut w,
                &Source {
                    offset: i as f32,
                    fill: |_, _: &mut [f32]| {},
                },
            );
        }
        let history = &state(&w, 2).history;
        assert_eq!(history.len(), SCOPE_HISTORY, "history is capped");
        // Oldest samples fell off the front; the newest is the last push.
        assert_eq!(
            *history.back().unwrap(),
            3.0 + (SCOPE_HISTORY + 9) as f32,
            "newest sample read from the trace's own bus"
        );
    }

    /// The trigger is searched in the first channel and the alignment applied
    /// to every channel, so a multichannel window keeps its true relative
    /// phase.
    #[test]
    fn a_tap_window_interleaves_channels_aligned_on_the_first() {
        let mut w = tree(
            r#"{"type":"window","children":[
                {"id":7,"type":"signal","view":"trace","bus":0,"channels":2,"window_ms":1.0}]}"#,
        );
        // Channel 0 rises through zero at a known index; channel 1 counts, so
        // the alignment applied to it is directly observable.
        tick(
            &mut w,
            &Source {
                offset: 0.0,
                fill: |tap: i32, out: &mut [f32]| {
                    for (i, s) in out.iter_mut().enumerate() {
                        *s = if tap == 0 {
                            if i % 24 < 12 { -1.0 } else { 1.0 }
                        } else {
                            i as f32
                        };
                    }
                },
            },
        );
        let win = &state(&w, 7).window;
        assert_eq!(win.channels, 2);
        assert!(win.locked, "a periodic square locks");
        let frames = win.frames();
        assert!(frames >= 16);
        assert_eq!(win.samples.len(), frames * 2);
        assert_eq!(win.samples[0], 1.0, "starts at the rising edge");
        let ch1_start = win.samples[1];
        assert_eq!(win.samples[3], ch1_start + 1.0, "channel 1 is consecutive");
        assert_eq!(ch1_start % 24.0, 12.0, "aligned to channel 0's crossing");
    }

    /// One analysis state per channel, each folding its **own** tap: the
    /// channels of one spectrum are separate measurements.
    #[test]
    fn a_spectrum_keeps_one_state_per_channel() {
        let mut w = tree(
            r#"{"type":"window","children":[
                {"id":9,"type":"signal","view":"spectrum","bus":2,"channels":2,"fft_size":256}]}"#,
        );
        // Bus 2 carries a tone, bus 3 silence: the two channel states diverge.
        tick(
            &mut w,
            &Source {
                offset: 0.0,
                fill: |bus: i32, out: &mut [f32]| {
                    for (i, s) in out.iter_mut().enumerate() {
                        *s = if bus == 2 {
                            (std::f32::consts::TAU * i as f32 / 8.0).sin()
                        } else {
                            0.0
                        };
                    }
                },
            },
        );
        let chans = &state(&w, 9).spectra;
        assert_eq!(chans.len(), 2);
        let peak = |s: &SpectrumState| s.avg_db.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert!(peak(&chans[0]) > -6.0, "the tone channel peaks near 0 dB");
        assert!(peak(&chans[1]) < -60.0, "the silent channel stays down");
    }

    /// Ticks a phase view over two buses whose sample at stream position `at`
    /// is `pair(at)`, once per `(left, right)` in `ends`: where the newest
    /// window of each ended when that tick read it.
    fn tick_pair(w: &mut Widget, pair: fn(u64) -> (f32, f32), ends: &[(u64, u64)]) {
        let mut histories = HashMap::new();
        for (left, right) in ends {
            crate::host::live::update_retention(
                w,
                48_000.0,
                4_096,
                |bus, out| {
                    let end = if bus == 0 { *left } else { *right };
                    let first = end + 1 - out.len() as u64;
                    for (at, s) in (first..).zip(out.iter_mut()) {
                        *s = if bus == 0 { pair(at).0 } else { pair(at).1 };
                    }
                    Some(end)
                },
                &mut histories,
            );
            tick_tree(
                w,
                &Live {
                    bus: None,
                    sample_rate: 48_000.0,
                    dt: 1.0 / 60.0,
                    histories: &histories,
                },
            );
        }
    }

    fn phase(window_ms: f32) -> Widget {
        tree(&format!(
            r#"{{"type":"window","children":[
                {{"id":5,"type":"signal","view":"phase","bus":0,"window_ms":{window_ms}}}]}}"#
        ))
    }

    /// **The two channels are paired by where they are in the stream**: each
    /// bus is a read of its own, and the engine writes between the two, so the
    /// newest window of one ends a block past the newest of the other. Paired
    /// by their ends, a mono signal opens into an ellipse for a frame.
    #[test]
    fn a_phase_view_pairs_the_same_instant_of_the_two_buses() {
        let mut w = phase(10.0);
        tick_pair(
            &mut w,
            |at| (at as f32, -(at as f32)),
            &[(5_000, 5_064), (5_800, 5_800), (6_664, 6_600)],
        );
        let trail = &state(&w, 5).trail;
        assert_eq!((trail.pairs(), trail.older.len()), (480, 0));
        assert!(trail.line.chunks(2).all(|p| p[0] == -p[1]));
        assert_eq!(trail.line[2 * 479], 6_600.0, "up to where both have come");
    }

    /// **A trail with more pairs than its line keeps the same older ones on every
    /// tick**, chosen by their place in the stream and not in the window: the
    /// ones a tick chose afresh would make a still figure shimmer.
    #[test]
    fn a_long_trail_keeps_the_same_pairs_from_tick_to_tick() {
        let drawn = |ends: &[(u64, u64)]| {
            let mut w = phase(300.0);
            tick_pair(&mut w, |at| (at as f32, at as f32), ends);
            let older = &state(&w, 5).trail.older;
            older.chunks(2).map(|p| p[0]).collect::<Vec<_>>()
        };
        let ends: Vec<(u64, u64)> = (0..8)
            .map(|k| (8_000 + 3_001 * k, 8_000 + 3_001 * k))
            .collect();
        let (before, after) = (drawn(&ends[..7]), drawn(&ends));
        assert!(before.len() > 2_000 && before.len() <= phasescope::MAX_PAIRS);
        let shared = |pairs: &[f32]| {
            let (from, to) = (after[0], before[before.len() - 1]);
            pairs
                .iter()
                .copied()
                .filter(|at| (from..=to).contains(at))
                .collect::<Vec<_>>()
        };
        assert!(!shared(&before).is_empty());
        assert_eq!(shared(&before), shared(&after));
    }

    /// **The correlation is read over its own time**, longer than the trail: a
    /// low tone's window alone reads anything from one end to the other as it
    /// turns, while the pair is the same distance apart all along.
    #[test]
    fn a_phase_view_s_correlation_holds_still_under_a_low_tone() {
        // 40 Hz, a quarter turn apart: no correlation over whole cycles.
        fn pair(at: u64) -> (f32, f32) {
            let turn = std::f32::consts::TAU * (at % 1_200) as f32 / 1_200.0;
            (turn.sin(), turn.cos())
        }
        let ends: Vec<(u64, u64)> = (0..12)
            .map(|k| (5_000 + 4_000 * k, 5_000 + 4_000 * k))
            .collect();
        for upto in 9..=12 {
            let mut w = phase(5.0);
            tick_pair(&mut w, pair, &ends[..upto]);
            let read = state(&w, 5).correlation.expect("a signal");
            assert!(read.abs() < 0.05, "{read}");
        }
    }

    /// **Nor does its last figure move**, wherever in a turn the stretch it is
    /// read over ends: 56 Hz against its fifth.
    #[test]
    fn a_phase_view_s_correlation_is_the_same_figure_at_every_end() {
        fn pair(at: u64) -> (f32, f32) {
            let turn = std::f32::consts::TAU * (at % 6_000) as f32 / 6_000.0;
            ((7.0 * turn).sin(), (10.5 * turn).sin())
        }
        for k in 0..40u64 {
            let mut w = phase(5.0);
            let ends: Vec<(u64, u64)> = (1..=12)
                .map(|n| (1_000 + 4_000 * n + 211 * k, 1_000 + 4_000 * n + 211 * k))
                .collect();
            tick_pair(&mut w, pair, &ends);
            let read = state(&w, 5).correlation.expect("a signal");
            assert!(read.abs() < 0.005, "{read} at {k}");
        }
    }

    /// **A trace's channels are of the same instant too**, though the engine
    /// wrote between the read of one and the next; a bus with no window is
    /// silent.
    #[test]
    fn a_trace_s_channels_are_read_at_the_same_instant() {
        struct Moving;
        impl BusSource for Moving {
            fn control(&self, _index: usize) -> f32 {
                0.0
            }
            fn read_bus_at(&self, bus: i32, out: &mut [f32]) -> Option<u64> {
                let end = 10_000 + 64 * bus as u64;
                let first = end + 1 - out.len() as u64;
                for (at, s) in (first..).zip(out.iter_mut()) {
                    *s = at as f32;
                }
                (bus < 2).then_some(end)
            }
        }
        let mut w = tree(
            r#"{"type":"window","children":[
                {"id":7,"type":"signal","view":"trace","bus":0,"channels":3,"window_ms":1.0}]}"#,
        );
        tick(&mut w, &Moving);
        let win = &state(&w, 7).window;
        assert_eq!((win.channels, win.frames()), (3, 48));
        assert!(win.samples.chunks(3).all(|f| f[0] == f[1] && f[2] == 0.0));
        assert_eq!(win.samples[3 * 47], 10_000.0);
    }

    /// A frozen trace keeps the window it had: `hold` is what makes a
    /// measurement readable.
    #[test]
    fn a_held_trace_keeps_its_window() {
        let mut w = tree(
            r#"{"type":"window","children":[
                {"id":3,"type":"signal","view":"trace","bus":0,"window_ms":1.0}]}"#,
        );
        let ones = Source {
            offset: 0.0,
            fill: |_: i32, out: &mut [f32]| out.fill(1.0),
        };
        tick(&mut w, &ones);
        let held = state(&w, 3).window.samples.clone();
        assert!(!held.is_empty());
        // Freeze it, then feed something else entirely.
        let widget = w.find_mut(3).unwrap();
        assert!(crate::host::widget::apply_widget(
            widget,
            "hold",
            &serde_json::Value::from(true)
        ));
        tick(
            &mut w,
            &Source {
                offset: 0.0,
                fill: |_: i32, out: &mut [f32]| out.fill(-1.0),
            },
        );
        assert_eq!(state(&w, 3).window.samples, held, "a held trace is frozen");
    }

    /// **A channel that has read nothing yet holds the measurement back**, and
    /// does not take another channel's run as its own. The second bus of a
    /// stereo meter can be a tick behind the first -- a stream that has not
    /// answered for it yet -- and the reading used to take the first channel's
    /// fresh run as the run *every* channel grew, then index that many samples
    /// off an empty history: a panic that took the whole host down, in the page
    /// as surely as in a window.
    #[test]
    fn a_channel_with_no_history_yet_holds_the_loudness_back() {
        let mut tree = Widget::from_node(
            1,
            &GuiNode::parse(
                br#"{"id":1,"type":"signal","view":"trace","bus":0,"rate":"audio",
                     "channels":2,"retention":0.2,"measure":"peak momentary"}"#,
            )
            .unwrap(),
            &[],
        )
        .unwrap();
        let rate = 48_000.0;
        let mut histories = HashMap::new();
        // The first bus answers, the second does not: one history grows and the
        // other stays empty, which is the race this is about.
        crate::host::live::update_retention(
            &tree,
            rate,
            512,
            |bus, out| {
                if bus != 0 {
                    return None;
                }
                for (k, s) in out.iter_mut().enumerate() {
                    *s = (k as f32 * 0.01).sin();
                }
                Some(511)
            },
            &mut histories,
        );
        let source = Source {
            offset: 0.0,
            fill: |_bus: i32, out: &mut [f32]| out.fill(0.0),
        };
        tick_tree(
            &mut tree,
            &Live {
                bus: Some(&source),
                sample_rate: rate,
                dt: 1.0 / 60.0,
                histories: &histories,
            },
        );
        let el = tree.signal().expect("a signal element");
        assert!(
            el.live
                .loudness
                .as_ref()
                .is_some_and(|l| l.momentary.iter().all(|v| !v.is_finite() || *v <= 0.0)),
            "the meter reads silence rather than the other channel's samples"
        );
    }
}
