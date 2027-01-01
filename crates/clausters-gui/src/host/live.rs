//! Live control-bus plumbing shared by the native and browser fronts.
//!
//! Meters, scopes and `canvas` bus parameters read control buses every
//! animation frame. Natively the values come from the shared-memory segment
//! ([`super::native::shm`], zero messages); in the browser they arrive as periodic
//! `/bus_stream.reply` snapshots from the server's `/bus_stream` subscription (the
//! counterpart of the segment). Everything around that difference -- which
//! buses a tree reads, how a scope's rolling history advances, how a window
//! decides it is animated -- is platform-independent and lives here, so both
//! fronts share one implementation and only the [`BusSource`] fill differs.

use std::collections::HashMap;
use std::sync::Mutex;

use clausters_core::timing::transport_pass::{TransportPass, TransportReading};

pub use super::graphics::meters::TapWindow;
use super::seams::BusSource;
use super::timeline::{TimelineGroups, group_key};
use super::widget::Widget;

/// The `/bus_stream` period the browser front subscribes with: the same ~30 fps
/// the animation tick runs at, so every frame paints a fresh snapshot.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // browser-front only
pub(crate) const STREAM_PERIOD_MS: i32 = 33;

/// The distinct, sorted tap indices a tree reads live each frame -- every
/// audio-rate scope, spectrum and phasescope (two taps each). The browser front
/// subscribes exactly this set with `/bus_tapStream`.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // browser-front only
pub(crate) fn collect_live_taps(tree: &Widget, out: &mut Vec<i32>) {
    let mut taps: Vec<i32> = tree
        .descendants()
        .flat_map(|w| w.kind.needs().taps)
        .collect();
    taps.retain(|tap| !out.contains(tap));
    out.extend(taps);
    out.sort_unstable();
    out.dedup();
}

/// Whether a widget tree contains a live widget: a bus-backed meter/scope,
/// any audio-tap consumer (scope/spectrum/phasescope), or a timeline view
/// with an active playhead (its line tracks the engine clock every frame) --
/// so the window animates.
pub(crate) fn tree_has_live_widget(widget: &Widget, groups: &TimelineGroups) -> bool {
    let needs = widget.kind.needs();
    !needs.buses.is_empty()
        || !needs.levels.is_empty()
        || !needs.taps.is_empty()
        || has_playhead(widget, groups)
        || widget
            .children
            .iter()
            .any(|child| tree_has_live_widget(child, groups))
}

/// Whether `widget` shows a live playhead -- so its window must animate, the
/// line tracking the engine sample clock every frame.
///
/// Two shapes, because a playhead has two owners. An element that carries its
/// **own** anchor declares it ([`Needs::clock`](super::widget::Needs::clock)) --
/// a `score`'s sweeping cursor. A timeline view has no anchor of its own: it
/// draws its navigation *group*'s, and only the group's props (its member's are
/// the def-time seed) say whether one is running.
fn has_playhead(widget: &Widget, groups: &TimelineGroups) -> bool {
    if widget.kind.needs().clock {
        return true;
    }
    let Some(editor) = widget.kind.editor() else {
        return false;
    };
    let anchor = widget
        .id
        .and_then(|id| groups.state(group_key(id, editor.link)))
        .map_or(editor.playhead_at, |state| state.playhead_at);
    anchor >= 0.0
}

/// Whether a widget tree contains a view with an active playhead (a timeline
/// view or a `score`).
/// The browser front polls the server clock (`/clock_query`) each tick only then;
/// the native front reads the shm header, which needs no message at all.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // browser-front only
pub(crate) fn tree_has_playhead(widget: &Widget, groups: &TimelineGroups) -> bool {
    has_playhead(widget, groups)
        || widget
            .children
            .iter()
            .any(|child| tree_has_playhead(child, groups))
}

/// **A retained history of one bus** -- the addressable past a forward-only
/// source does not have, and the whole of what `retention` is for.
///
/// The ring is sized by the axis's declared span (seconds times the sample
/// rate) and filled from the same per-tick read every live view already does,
/// appending only the samples past the last stream position it saw. Two
/// consequences are worth stating, because they are what makes the history
/// *true* rather than merely long:
///
/// - **The append is exact.** Two ticks read overlapping windows and the
///   overlap depends on the frame rate; taking the tail past the position is
///   what keeps a second of history a second wide at any frame rate.
/// - **A gap is a gap.** When more samples elapsed than the source's window
///   holds, the missing ones are gone -- the engine wrote them and the ring
///   they passed through wrapped. They are appended as **silence** rather than
///   skipped, so the time axis stays honest and the drop-out is visible instead
///   of being compressed away.
#[derive(Clone, Debug, Default)]
pub struct BusHistory {
    /// The retained samples, oldest first. A plain `Vec` drained from the front
    /// rather than a wrapping index: the readers want a contiguous slice (an
    /// FFT window, a texture column run), and the drain is a memmove of at most
    /// the span, once per tick.
    samples: Vec<f32>,
    /// The capacity in samples the current span asks for.
    capacity: usize,
    /// The stream position of the newest sample retained, or `None` before the
    /// first read.
    at: Option<u64>,
}

impl BusHistory {
    /// The retained samples, oldest first.
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    /// How many samples are retained. A test accessor: the readers want the
    /// slice, not its length.
    #[cfg(test)]
    #[allow(clippy::len_without_is_empty)] // a history is read as a slice; `len` is the test's
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// The stream position just past the newest retained sample -- the anchor a
    /// rolling analysis measures its columns against. `None` before the first
    /// read.
    pub fn end(&self) -> Option<u64> {
        self.at.map(|at| at + 1)
    }

    /// Resizes the history to `capacity` samples, dropping the oldest when it
    /// shrinks -- a live `/gui_set retention` narrowing the span, which must
    /// take effect on this frame rather than when the ring next fills.
    fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity;
        self.trim();
    }

    fn trim(&mut self) {
        if self.samples.len() > self.capacity {
            let excess = self.samples.len() - self.capacity;
            self.samples.drain(..excess);
        }
    }

    /// Appends whatever of `window` is new, given that its last sample sits at
    /// stream position `at`. Returns how many samples were appended.
    fn append(&mut self, window: &[f32], at: u64) -> usize {
        if self.capacity == 0 || window.is_empty() {
            return 0;
        }
        let Some(seen) = self.at else {
            // The first read seeds the history with the whole window: there is
            // no earlier position to measure a gap against.
            self.at = Some(at);
            let n = window.len().min(self.capacity);
            self.samples.extend_from_slice(&window[window.len() - n..]);
            self.trim();
            return n;
        };
        if at <= seen {
            return 0; // the same window again: a tick faster than the engine
        }
        let fresh = (at - seen) as usize;
        self.at = Some(at);
        let gap = fresh.saturating_sub(window.len());
        if gap > 0 {
            // Samples the engine wrote and this reader never saw. Silence keeps
            // the axis honest -- see the type's documentation.
            self.samples
                .extend(std::iter::repeat_n(0.0, gap.min(self.capacity)));
        }
        let take = fresh.min(window.len());
        self.samples
            .extend_from_slice(&window[window.len() - take..]);
        self.trim();
        gap.min(self.capacity) + take
    }
}

/// **The newest samples two histories have of the same stretch**, at most
/// `frames`, and the stream position just past the last: each is its own
/// bus's, and one may have been read a block past the other. `None` where they
/// share nothing yet.
pub(crate) fn paired<'a>(
    left: &'a BusHistory,
    right: &'a BusHistory,
    frames: usize,
) -> Option<(&'a [f32], &'a [f32], u64)> {
    let end = left.end()?.min(right.end()?);
    let upto = |history: &'a BusHistory| {
        let ahead = (history.end().unwrap_or(end) - end) as usize;
        let samples = history.samples();
        &samples[..samples.len().saturating_sub(ahead)]
    };
    let (left, right) = (upto(left), upto(right));
    let frames = frames.min(left.len()).min(right.len());
    (frames > 0).then(|| {
        (
            &left[left.len() - frames..],
            &right[right.len() - frames..],
            end,
        )
    })
}

/// One retaining view's per-tick spec: the bus it watches and how many samples
/// of it the axis declared.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct RetentionSpec {
    pub bus: i32,
    pub capacity: usize,
}

/// The [`RetentionSpec`] of every widget declaring a retention span,
/// **merged per bus**: a bus watched by two views is retained once, at the
/// longest span either asked for, since the history is the bus's and not the
/// drawing's.
///
/// Both halves are the declaration's ([`Needs`]) -- the span in seconds and the
/// taps it applies to -- so a widget retains exactly the buses it reads. The
/// seconds become samples here and only here: the rate is the front's, and the
/// same span is the same span at any of them.
///
/// [`Needs`]: super::widget::Needs
pub(crate) fn collect_retention(tree: &Widget, sample_rate: f64) -> Vec<RetentionSpec> {
    let sr = if sample_rate > 0.0 {
        sample_rate
    } else {
        48_000.0
    };
    let mut specs: Vec<RetentionSpec> = Vec::new();
    for widget in tree.descendants() {
        let needs = widget.kind.needs();
        if needs.retention <= 0.0 {
            continue;
        }
        let capacity = (needs.retention as f64 * sr).round().max(0.0) as usize;
        for bus_id in needs.taps {
            match specs.iter_mut().find(|s| s.bus == bus_id) {
                Some(s) => s.capacity = s.capacity.max(capacity),
                None => specs.push(RetentionSpec {
                    bus: bus_id,
                    capacity,
                }),
            }
        }
    }
    specs
}

/// The raw window a retaining read asks for: a quarter second, capped by what
/// the source will serve in one read (`limit`, 0 = it does not say).
///
/// A quarter second is an order of magnitude more than a frame tick's worth of
/// samples at any frame rate anyone runs, and reading more than elapsed costs
/// nothing -- the retainer takes only the tail past the position it saw, so the
/// slack is the point. The cap is not an optimization: a source refuses a
/// window it cannot copy safely, and a refusal is indistinguishable from a bus
/// nobody writes, so asking for more than the ring can give retains **nothing**
/// and looks like silence.
pub(crate) fn retention_window(sample_rate: f64, limit: usize) -> usize {
    let sr = if sample_rate > 0.0 {
        sample_rate
    } else {
        48_000.0
    };
    let want = (sr * 0.25).round() as usize;
    if limit > 0 { want.min(limit) } else { want }
}

/// Advances every retained bus of one window's tree by whatever the engine
/// wrote since the last tick, and forgets the buses nothing retains any more
/// (a `/gui_set retention 0`, or the view leaving the tree).
///
/// `read_at` is the source's positioned read -- the segment natively, the
/// `/bus_tapStream.reply` store in the browser -- filling the newest window and
/// saying where it ends. `window` sizes that read: it must be at least a
/// tick's worth of samples, or every tick reports a gap it could have carried.
pub(crate) fn update_retention(
    tree: &Widget,
    sample_rate: f64,
    window: usize,
    read_at: impl Fn(i32, &mut [f32]) -> Option<u64>,
    histories: &mut HashMap<i32, BusHistory>,
) {
    let specs = collect_retention(tree, sample_rate);
    histories.retain(|bus, _| specs.iter().any(|s| s.bus == *bus));
    if specs.is_empty() {
        return;
    }
    let mut raw = vec![0.0f32; window.max(1)];
    for spec in specs {
        let history = histories.entry(spec.bus).or_default();
        history.set_capacity(spec.capacity);
        if let Some(at) = read_at(spec.bus, &mut raw) {
            history.append(&raw, at);
        }
    }
}

/// The largest raw tap window any of a tree's tap consumers needs, so the
/// browser's one `/bus_tapStream` subscription is sized to feed all of them.
/// Zero when the tree reads no taps.
///
/// Each widget answers for itself
/// ([`WidgetKind::tap_frames`](super::widget::WidgetKind::tap_frames)) and this
/// takes the widest, which is the whole of the arithmetic: a subscription
/// serves every consumer at once, so the one that asks for most decides. The
/// retained span is the exception and is added here, because what a retaining
/// view reads is not a window of its own but *whatever elapsed*.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // browser-front only
pub(crate) fn tap_stream_frames(tree: &Widget, sample_rate: f64) -> usize {
    let mut frames = tree
        .descendants()
        .map(|w| w.kind.tap_frames(sample_rate))
        .max()
        .unwrap_or(0);
    // A retained view reads a whole tick's worth per frame, not a display
    // window: the subscription has to carry it or the history never fills.
    if !collect_retention(tree, sample_rate).is_empty() {
        frames = frames.max(stream_retention_frames(sample_rate));
    }
    frames
}

/// **What a retained view asks a `/bus_tapStream` for**, in samples: four
/// stream periods, which is the slack a page's tick actually needs.
///
/// Not [`retention_window`]'s quarter second. That figure is the *native* read
/// out of the segment's ring, where reading more than elapsed costs a memcpy
/// nobody notices; here every sample is a byte on a carrier, sent again every
/// period and for every bus in the subscription. A quarter second of stereo is
/// 96 KB a period against a 64 KB ring, so the second bus's snapshot was
/// dropped every turn -- silently, since a full ring is backpressure rather
/// than an error -- and a stereo meter read the silence that left behind.
///
/// Four periods is the same slack in kind: the history is appended by stream
/// position, so what a window has to cover is the gap between two *drains*,
/// and anything longer is retransmission. A hiccup past it lands as the
/// silence it was, exactly as a longer window's would past its own bound.
pub(crate) fn stream_retention_frames(sample_rate: f64) -> usize {
    let sr = if sample_rate > 0.0 {
        sample_rate
    } else {
        48_000.0
    };
    ((sr * STREAM_PERIOD_MS as f64 / 1000.0) * 4.0).round() as usize
}

/// Whether a widget tree holds anything whose picture follows the clock rather
/// than a value (a `canvas`), so the window animates each frame.
pub(crate) fn tree_animates(tree: &Widget) -> bool {
    tree.descendants().any(|w| w.kind.needs().animated)
}

/// **The frame a tick asks of a window**: none, its live layers, or its
/// whole picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TickFrame {
    /// Nothing the window shows changed: the frame on screen stands.
    None,
    /// Only what is drawn on the live layers moved.
    Live,
    /// The picture itself moved, where the widgets that moved it are
    /// ([`Moved::pictures`]): a frame of their parts.
    Parts,
    /// The picture itself moved.
    Whole,
}

/// **What frame a tick asks of `tree`**, given what its tick moved
/// ([`tick_tree`]) and whether its playheads moved
/// ([`Host::playheads_moved`](super::Host::playheads_moved)).
///
/// The rule both fronts draw by. A picture that follows the clock -- a
/// `canvas` shader -- moves on every tick whatever it read; anything else
/// moves when its tick said so. What moved decides the layer, element by
/// element: one that draws its values into the picture and moved asks for a
/// whole frame, one that keeps them to its live layer and a playhead ask for
/// the live layers alone. A still element that would draw into the picture
/// asks for nothing, whatever moved beside it.
///
/// `live` is the tree's needs as the tick read them, once
/// ([`Host::tree_needs`](super::Host::tree_needs)): the same walk that
/// said why the window ticks says what its frame is.
pub(crate) fn tick_frame(live: LiveNeeds, moved: &Moved, heads: bool) -> TickFrame {
    if live.clock_picture || (moved.picture && moved.pictures.is_none()) {
        TickFrame::Whole
    } else if moved.picture {
        TickFrame::Parts
    } else if moved.live || heads || live.animated {
        TickFrame::Live
    } else {
        TickFrame::None
    }
}

/// **What a tick moved, by the layer it is drawn on**: what [`tick_tree`]
/// answers and [`tick_frame`] decides from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Moved {
    /// An element drawn on its live layer
    /// ([`Needs::live`](super::widget::Needs::live)) moved.
    pub live: bool,
    /// An element that draws into the window's picture moved.
    pub picture: bool,
    /// The elements that moved the picture, by id: what a frame of parts
    /// draws again, or `None` where one of them has no id to be found by.
    pub pictures: Option<Vec<i32>>,
}

impl Default for Moved {
    fn default() -> Self {
        Self {
            live: false,
            picture: false,
            pictures: Some(Vec::new()),
        }
    }
}

impl Moved {
    /// What moved, where it is `widget`.
    pub(crate) fn of(widget: &Widget) -> Self {
        if widget.kind.needs().live {
            Self {
                live: true,
                ..Self::default()
            }
        } else {
            Self {
                live: false,
                picture: true,
                pictures: widget.id.map(|id| vec![id]),
            }
        }
    }
}

impl std::ops::BitOrAssign for Moved {
    fn bitor_assign(&mut self, other: Self) {
        self.live |= other.live;
        self.picture |= other.picture;
        self.pictures = self.pictures.take().zip(other.pictures).map(|(mut a, b)| {
            a.extend(b);
            a
        });
    }
}

/// **What a tree's live elements ask for, read in one walk**: the questions
/// a tick asks of every window, which were four walks of their own and each
/// asked every widget for its needs again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LiveNeeds {
    /// Something moves on its own ([`tree_animates`]).
    pub animated: bool,
    /// Something moves on its own and draws into the picture: a frame is a
    /// whole one on every tick.
    pub clock_picture: bool,
    /// Something reads a bus, a level or a tap: a value the server writes
    /// with nothing to say it did.
    pub fed: bool,
}

impl LiveNeeds {
    pub(crate) fn of(tree: &Widget) -> Self {
        let mut out = Self::default();
        for w in tree.descendants() {
            let needs = w.kind.needs();
            let fed = !needs.buses.is_empty() || !needs.levels.is_empty() || !needs.taps.is_empty();
            out.animated |= needs.animated;
            out.clock_picture |= needs.animated && !needs.live;
            out.fed |= fed;
        }
        out
    }
}

/// **The tick**: every widget of one window's tree advances whatever it keeps
/// of the outside, once per animation frame.
///
/// One walk, one question -- the four maps and four walks this replaced were the
/// front holding a live view's state for it, which is what the element seam
/// exists to end. The retained bus histories are the exception and are filled
/// *before* this ([`update_retention`]), because a history is the bus's rather
/// than any view's: this is where a view reads one.
///
/// Answers what the tree shows that changed, by the layer each element that
/// moved is drawn on, so a front draws a frame for a tick only when one did
/// and draws the window whole only when what moved is in its picture.
pub(crate) fn tick_tree(tree: &mut Widget, live: &super::widget::element::Live) -> Moved {
    let mut moved = Moved::default();
    if tree.kind.tick(live) {
        moved = Moved::of(tree);
    }
    for child in &mut tree.children {
        moved |= tick_tree(child, live);
    }
    moved
}

/// The distinct, sorted control buses a tree reads live each frame: whatever
/// each widget declares it reads. The browser front subscribes exactly this set
/// with `/bus_stream`.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // browser-front only
pub(crate) fn collect_live_buses(tree: &Widget, out: &mut Vec<i32>) {
    for widget in tree.descendants() {
        for bus in widget.kind.needs().buses {
            if bus >= 0 && !out.contains(&bus) {
                out.push(bus);
            }
        }
    }
    out.sort_unstable();
}

/// The distinct, sorted audio buses a tree reads the **level** of, which a
/// page subscribes to with `/bus_levelStream`.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // browser-front only
pub(crate) fn collect_live_levels(tree: &Widget, out: &mut Vec<i32>) {
    for widget in tree.descendants() {
        out.extend(widget.kind.needs().levels.iter().filter(|bus| **bus >= 0));
    }
    out.sort_unstable();
    out.dedup();
}

/// What a set of drawing trees asks of the audio server and of the frame clock.
///
/// The browser front holds one canvas per `window`-rooted def and derives
/// these from the canvases that are **visible**, so a component
/// scrolled out of the viewport costs nothing: not a frame computed here, not a
/// bus streamed over the wire, not the server CPU that fills it. (The same
/// waste exists on the desktop behind an occluded window; only the browser front
/// acts on it so far.)
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct LiveDemand {
    /// The `/bus_stream` set: distinct, sorted.
    pub buses: Vec<i32>,
    /// The `/bus_levelStream` set: distinct, sorted.
    pub levels: Vec<i32>,
    /// The `/bus_tapStream` set: distinct, sorted.
    pub taps: Vec<i32>,
    /// The window every tap consumer needs, in frames -- the largest any of them
    /// asks for, since one subscription serves them all.
    pub tap_frames: usize,
    /// Whether anything on screen animates (a live widget or a `canvas`), which
    /// is what decides the ~30 fps tick runs at all.
    pub animated: bool,
    /// Whether anything on screen shows a playhead, which needs the engine's
    /// sample clock polled each tick.
    pub playhead: bool,
}

/// The union of what `trees` demand -- the drawing canvases' trees, in any
/// order. Pure and platform-independent: the front supplies the set, this
/// decides the subscriptions.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // browser-front only
pub(crate) fn demand<'a>(
    trees: impl IntoIterator<Item = &'a Widget>,
    groups: &TimelineGroups,
    sample_rate: f64,
) -> LiveDemand {
    let mut out = LiveDemand::default();
    for tree in trees {
        collect_live_buses(tree, &mut out.buses);
        collect_live_levels(tree, &mut out.levels);
        collect_live_taps(tree, &mut out.taps);
        out.tap_frames = out.tap_frames.max(tap_stream_frames(tree, sample_rate));
        out.animated |= tree_animates(tree) || tree_has_live_widget(tree, groups);
        out.playhead |= tree_has_playhead(tree, groups);
    }
    out.buses.sort_unstable();
    out.buses.dedup();
    out.taps.sort_unstable();
    out.taps.dedup();
    out
}

/// A [`BusSource`] filled from `/bus_stream`'s periodic snapshots -- the
/// message-based counterpart of the shared-memory segment, for the browser.
/// Unsubscribed or never-streamed buses read `0.0`, exactly like unmapped or
/// out-of-range buses natively. The `Mutex` only satisfies the trait's
/// `Send + Sync` bound; on the single-threaded wasm runtime it is uncontended.
#[derive(Default)]
pub struct StreamedBuses {
    values: Mutex<HashMap<usize, f32>>,
    /// The levels of the audio buses a meter reads, from
    /// `/bus_levelStream.reply`.
    levels: Mutex<HashMap<i32, f32>>,
    /// The counters a playhead can be drawn from, polled rather than mapped:
    /// the device clock from `/clock_query.reply` and each transport's
    /// position from `/transport_query.reply`, keyed by transport. They live
    /// **here** and not on the front so that the browser answers
    /// [`BusSource::sample_clock`]/[`BusSource::transport_position`] the way
    /// the segment does, and the choice between them is made once, on the host.
    clocks: Mutex<(f64, HashMap<usize, f64>)>,
    /// Each transport's whole reading, from the same replies.
    readings: Mutex<HashMap<usize, TransportReading>>,
    /// How many snapshots of the buses arrived: what orders a reading of
    /// them, since the clock is polled apart.
    snapshots: std::sync::atomic::AtomicU64,
}

impl StreamedBuses {
    /// A whole snapshot of the buses arrived (`/bus_stream.reply`), each
    /// value of it [`set`](Self::set).
    pub fn snapshot(&self) {
        self.snapshots
            .fetch_add(1, std::sync::atomic::Ordering::Release);
    }

    /// Stores one streamed `(busIndex, value)` pair.
    pub fn set(&self, index: usize, value: f32) {
        self.values.lock().unwrap().insert(index, value);
    }

    /// Stores one streamed `(busIndex, level)` pair of an audio bus.
    pub fn set_level(&self, bus: i32, level: f32) {
        self.levels.lock().unwrap().insert(bus, level);
    }

    /// Stores the newest device sample clock (`/clock_query.reply`).
    pub fn set_clock(&self, samples: f64) {
        self.clocks.lock().unwrap().0 = samples;
    }

    /// Stores transport `transport`'s newest position
    /// (`/transport_query.reply`).
    pub fn set_position(&self, transport: usize, samples: f64) {
        self.clocks.lock().unwrap().1.insert(transport, samples);
    }

    /// Stores transport `transport`'s newest whole reading -- its clock, its
    /// position and its pass, from one `/transport_query.reply` -- and its
    /// position with it.
    pub fn set_reading(&self, transport: usize, reading: TransportReading) {
        self.set_position(transport, reading.position as f64);
        self.readings.lock().unwrap().insert(transport, reading);
    }
}

/// **A transport's whole reading out of a `/transport_query.reply`**: its
/// clock (`transportSample`), its position (`positionSample`) and its pass
/// (`playing`, `loopStart`/`loopEnd`, `endSample`). `None` for a reply that
/// does not carry them all.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // browser-front only
pub(crate) fn transport_reading(
    args: &[clausters_core::wire::osc::OscType],
) -> Option<TransportReading> {
    use clausters_core::wire::osc::OscType::{Int, Long};
    let long = |i: usize| match args.get(i) {
        Some(Long(v)) => Some(*v),
        _ => None,
    };
    let Some(Int(playing)) = args.get(3) else {
        return None;
    };
    let (clock, position) = (long(6)?, long(7)?);
    let (loop_start, loop_end, end) = (long(8)?, long(9)?, long(10)?);
    Some(TransportReading {
        clock: clock.max(0) as u64,
        position: position.max(0) as u64,
        pass: TransportPass {
            rolling: *playing != 0,
            looping: (loop_end != loop_start)
                .then_some((loop_start.max(0) as u64, loop_end as u64)),
            end: (end >= 0).then_some(end as u64),
        },
        // a server counts what it plays at its own speed
        ..TransportReading::default()
    })
}

impl BusSource for StreamedBuses {
    fn control(&self, index: usize) -> f32 {
        self.values
            .lock()
            .unwrap()
            .get(&index)
            .copied()
            .unwrap_or(0.0)
    }

    fn level(&self, bus: i32) -> f32 {
        let levels = self.levels.lock().unwrap();
        levels.get(&bus).copied().unwrap_or(0.0)
    }

    fn mark(&self) -> f64 {
        self.snapshots.load(std::sync::atomic::Ordering::Acquire) as f64
    }

    /// The next snapshot to arrive was made after it.
    fn passed(&self, mark: f64) -> bool {
        self.mark() > mark
    }

    fn sample_clock(&self) -> f64 {
        self.clocks.lock().unwrap().0
    }

    fn transport_position(&self, transport: usize) -> f64 {
        self.clocks
            .lock()
            .unwrap()
            .1
            .get(&transport)
            .copied()
            .unwrap_or(0.0)
    }

    fn transport_reading(&self, transport: usize) -> Option<TransportReading> {
        self.readings.lock().unwrap().get(&transport).copied()
    }
}

/// The `/bus_tapStream.reply` store -- the message-based counterpart of the shared-memory
/// tap rings, for the browser. Keeps the newest streamed raw window per tap;
/// the tick reads it through this source exactly as the native front reads the
/// segment. The `Mutex` is uncontended on the single-threaded
/// wasm runtime, as in [`StreamedBuses`].
#[derive(Default)]
pub struct StreamedTaps {
    windows: Mutex<HashMap<i32, (Vec<f32>, u64)>>,
}

impl StreamedTaps {
    /// Stores the newest streamed window of one tap, with the stream position
    /// its last sample sits at -- what a retainer appends by (see
    /// [`super::seams::BusSource::read_bus_at`]).
    pub fn set(&self, tap: i32, samples: Vec<f32>, at: u64) {
        self.windows.lock().unwrap().insert(tap, (samples, at));
    }

    /// Fills `out` with the newest raw samples of `tap`, right-aligned (the
    /// newest sample last, a short store zero-padded at the front), or returns
    /// `false` when nothing has been streamed for it yet.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // browser-front only
    pub(crate) fn read_raw(&self, tap: i32, out: &mut [f32]) -> bool {
        self.read_raw_at(tap, out).is_some()
    }

    /// [`read_raw`](Self::read_raw), returning the stream position the window
    /// ends at -- the browser half of
    /// [`super::seams::BusSource::read_bus_at`].
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // browser-front only
    pub(crate) fn read_raw_at(&self, tap: i32, out: &mut [f32]) -> Option<u64> {
        let map = self.windows.lock().unwrap();
        let (w, at) = map.get(&tap).filter(|(w, _)| !w.is_empty())?;
        out.fill(0.0);
        let n = w.len().min(out.len());
        let start = out.len() - n;
        out[start..].copy_from_slice(&w[w.len() - n..]);
        Some(*at)
    }
}

/// **The browser's one source**: the streamed control buses and the streamed
/// tap windows behind a single [`BusSource`] door.
///
/// The native front has one object for both -- the shared segment -- and the tick
/// asks it for a control value and for a tap window alike. The browser fills the
/// halves from different subscriptions (`/bus_stream` and `/bus_levelStream`,
/// and `/bus_tapStream`), and this is where they become one thing, so nothing
/// above here has to know that a page reads its data more than once.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // browser-front only
pub struct StreamedSource {
    pub buses: std::sync::Arc<StreamedBuses>,
    pub taps: std::sync::Arc<StreamedTaps>,
}

impl BusSource for StreamedSource {
    fn control(&self, index: usize) -> f32 {
        self.buses.control(index)
    }

    fn level(&self, bus: i32) -> f32 {
        self.buses.level(bus)
    }

    fn mark(&self) -> f64 {
        self.buses.mark()
    }

    fn passed(&self, mark: f64) -> bool {
        self.buses.passed(mark)
    }

    fn sample_clock(&self) -> f64 {
        self.buses.sample_clock()
    }

    fn transport_position(&self, transport: usize) -> f64 {
        self.buses.transport_position(transport)
    }

    fn transport_reading(&self, transport: usize) -> Option<TransportReading> {
        self.buses.transport_reading(transport)
    }

    fn read_bus(&self, bus: i32, out: &mut [f32]) -> bool {
        self.taps.read_raw(bus, out)
    }

    fn read_bus_at(&self, bus: i32, out: &mut [f32]) -> Option<u64> {
        self.taps.read_raw_at(bus, out)
    }
}

/// What a page's leg believes its `/bus_stream` ceiling is **before the server
/// says** -- the limit every server has allowed since the command existed.
///
/// Starting at the configured default instead would be optimistic in the one
/// direction that costs something: the canvases of a document open in one
/// synchronous pass, each re-deriving the subscription, and the engine cannot
/// answer `/server_query` until its next serving turn -- so an over-large set
/// is asked for, and refused, once per canvas before the first reply lands.
/// Believing the floor asks for less than it may for a few frames (a meter
/// holds its last value) and asks for nothing it will be refused.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) const INITIAL_STREAM_BUS_CAP: usize = 128;

// Both rules below belong to the *page's* leg -- a native host reads the buses
// out of the shared segment and subscribes to nothing -- but they are
// decisions rather than I/O, so they live on the agnostic side of the seam and
// are tested here, with no browser. That is also why the native build sees no
// caller for them.
/// Trims a `/bus_stream` set to what the server will accept, answering how
/// many buses were left out.
///
/// The set is the union over every visible canvas, so it grows with the
/// *document* rather than with a widget, and a page can walk into the server's
/// ceiling by opening one more view. The request is refused whole past it, so
/// asking for everything is asking for nothing: what is kept is the head of
/// the set, which is def-id order -- the canvases that opened first hold their
/// stream, and the ones that arrived after it are the ones that stop moving.
/// Arbitrary, and stated here so it is one rule instead of an accident of
/// where the truncation happened to be written.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn clamp_stream_set(wanted: &mut Vec<i32>, cap: usize) -> usize {
    if wanted.len() <= cap {
        return 0;
    }
    let dropped = wanted.len() - cap;
    wanted.truncate(cap);
    dropped
}

/// The ceiling a `/bus_stream` refusal names, out of the reason it carries
/// ("at most N bus indices per subscription on this carrier").
///
/// Reading a limit out of prose is not how a client should learn one --
/// `/server_query.reply` reports it -- and this is the fallback for a server
/// that refused before the query was answered, or for a refusal the query
/// could not have predicted. A reason it cannot parse leaves the ceiling
/// alone; what matters either way is that the belief in the subscription is
/// dropped.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn refused_stream_cap(reason: &str) -> Option<usize> {
    let (count, _) = reason.strip_prefix("at most ")?.split_once(' ')?;
    count.parse().ok().filter(|n| *n > 0)
}

/// **How long since the last tick** -- the one thing a time-based element
/// cannot read for itself.
///
/// A tick runs once per animation frame, and an animation frame is not a fixed
/// period: a window that misses one, a display at 120 Hz and a page throttled
/// in a background tab all tick at rates nothing declares. So the front
/// measures the interval and hands it over (`Live::dt`), and a meter's fall
/// is the same fall on all of them.
///
/// The delta is **clamped**: a tick after a long stall (a window that was
/// hidden, a page that was in another tab) reports the cap rather than the
/// whole gap, so what comes back is a picture catching up and not a meter that
/// fell to silence while nobody was looking.
#[derive(Debug, Default)]
pub struct TickClock {
    last: Option<web_time::Instant>,
}

impl TickClock {
    /// The longest interval one tick is allowed to be worth, in seconds.
    const CAP: f64 = 0.25;

    /// Seconds since the previous call -- `0.0` on the first, which advances
    /// nothing.
    pub fn delta(&mut self) -> f64 {
        let now = web_time::Instant::now();
        let dt = self
            .last
            .map_or(0.0, |last| now.duration_since(last).as_secs_f64());
        self.last = Some(now);
        dt.min(Self::CAP)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::guidef::GuiNode;
    use super::super::widget::element::{Ctx, Element};
    use super::super::widget::size::Natural;
    use super::*;
    use clausters_gui_draw::draw::Draw;
    use clausters_gui_draw::metrics::Metrics;

    /// A page reads a transport's clock, position and pass out of one
    /// `/transport_query.reply`, the way the segment publishes them.
    #[test]
    fn a_transport_reply_is_a_whole_reading() {
        use clausters_core::wire::osc::OscType::{Double, Int, Long};
        let reply = |playing: i32, loop_span: (i64, i64), end: i64| {
            vec![
                Long(0),
                Double(120.0),
                Int(1),
                Int(playing),
                Double(0.5),
                Int(-1),
                Long(4096),
                Long(150),
                Long(loop_span.0),
                Long(loop_span.1),
                Long(end),
                Long(-1),
                Int(2),
                Int(-1),
                Long(0),
            ]
        };
        assert_eq!(
            transport_reading(&reply(1, (100, 209), 900)),
            Some(TransportReading {
                clock: 4096,
                position: 150,
                pass: TransportPass {
                    rolling: true,
                    looping: Some((100, 209)),
                    end: Some(900),
                },
                speed: 1.0,
            })
        );
        let stopped = transport_reading(&reply(0, (0, 0), -1)).unwrap();
        assert_eq!(stopped.pass, TransportPass::default(), "nothing set");
        assert_eq!(transport_reading(&reply(1, (0, 0), -1)[..7]), None);
    }

    /// Whether anything in the tree moves on a tick of its own accord or
    /// because a value fed it.
    pub(crate) fn fed(tree: &Widget) -> bool {
        let live = LiveNeeds::of(tree);
        live.fed || live.animated
    }

    /// Whether anything in the tree that moves, on its own or fed, draws
    /// into the window's picture rather than on its live layer.
    pub(crate) fn repaints(tree: &Widget) -> bool {
        tree.descendants().any(|w| {
            let needs = w.kind.needs();
            let fed = !needs.buses.is_empty() || !needs.levels.is_empty() || !needs.taps.is_empty();
            !needs.live && (needs.animated || fed)
        })
    }

    /// No navigation group registered: a timeline view then answers from its
    /// own def-time props, and a `score` (which is in no group ever) from its
    /// own either way.
    fn groups() -> TimelineGroups {
        TimelineGroups::default()
    }

    pub(crate) fn tree(json: &str) -> Widget {
        let node = GuiNode::parse(json.as_bytes()).unwrap();
        Widget::from_node(1, &node, &[]).unwrap()
    }

    /// **A window with a piano roll in it is not, by itself, animated.** The
    /// roll declared `clock` for its kind rather than for its anchor, so any
    /// tree holding one asked for the ~30 fps tick -- and a page then repainted
    /// for as long as it was open with nothing moving in it. The tick is what
    /// the whole window pays, so what turns it on has to be a thing that moves.
    #[test]
    fn a_roll_with_nothing_sweeping_leaves_the_window_still() {
        let idle = tree(
            r#"{"type":"window","children":[
                {"id":5,"type":"notes","notes":[0.0,50.0,60.0,100.0,0.0]}]}"#,
        );
        assert!(
            !demand([&idle], &groups(), 48000.0).animated,
            "a still roll keeps no window awake"
        );
        let sweeping = tree(
            r#"{"type":"window","children":[
                {"id":5,"type":"notes","notes":[0.0,50.0,60.0,100.0,0.0],
                 "playhead_at":480.0}]}"#,
        );
        assert!(
            demand([&sweeping], &groups(), 48000.0).animated,
            "an anchored one does: its line follows the engine clock"
        );
    }

    /// **A control a bus drives keeps the window's picture.** Each of
    /// them drew into the picture, so a mixer with one fader over a curve
    /// drew its whole window on every tick in which a meter moved: thirty
    /// whole frames a second while it played. Drawn on its live layer, a
    /// tick that moved it asks for the live layers alone, and one that
    /// reads no bus stays in the picture.
    #[test]
    fn a_control_a_bus_drives_draws_on_its_live_layer() {
        for control in [
            r#"{"id":5,"type":"slider"}"#,
            r#"{"id":5,"type":"knob"}"#,
            r#"{"id":5,"type":"number"}"#,
            r#"{"id":5,"type":"toggle"}"#,
            r#"{"id":5,"type":"choice","options":["a","b"]}"#,
        ] {
            let mut window = tree(&format!(
                r#"{{"type":"window","children":[
                    {{"id":4,"type":"meter","bus":2,"rate":"control"}}, {control}]}}"#
            ));
            let drive = |window: &mut Widget, bus: Option<i32>| {
                let shown = window.children[1].kind.as_element_mut();
                shown.expect("an element").drive(None, bus);
            };
            drive(&mut window, Some(30));
            assert!(window.children[1].kind.needs().live, "{control}");
            let moved = Moved {
                live: true,
                ..Moved::default()
            };
            assert_eq!(
                tick_frame(LiveNeeds::of(&window), &moved, false),
                TickFrame::Live,
                "{control}"
            );
            drive(&mut window, None);
            assert!(
                !window.children[1].kind.needs().live,
                "{control} reading none"
            );
        }
    }

    /// A view that reads a bus, draws it into the picture and did not move:
    /// what a registered element can be, since every built-in that draws a
    /// bus into the picture moves on every tick.
    #[derive(Debug, Clone)]
    struct StillReader;

    impl Element for StillReader {
        fn kept(&self) -> &'static [&'static str] {
            &[]
        }

        fn set(&mut self, _key: &str, _v: &serde_json::Value) -> bool {
            false
        }

        fn draw(&self, _d: &mut Draw, _ctx: &Ctx) {}

        fn natural(&self, _m: &Metrics, _scale: f32) -> Natural {
            (None, None)
        }

        fn needs(&self) -> super::super::widget::Needs {
            super::super::widget::Needs {
                buses: vec![3],
                ..Default::default()
            }
        }

        fn clone_box(&self) -> Box<dyn Element> {
            Box::new(self.clone())
        }
    }

    /// **A track's meter asks for a frame as its bus moves**, with nothing
    /// playing to ask for one, and one standing still asks for none.
    #[test]
    fn a_track_s_meter_moves_with_nothing_playing() {
        let mut window = tree(
            r#"{"type":"window","children":[{"id":4,"type":"multitrack",
                "tracks":["noise","",100,1],"meters":["noise",8,-1,1]}]}"#,
        );
        let buses = std::sync::Arc::new(StreamedBuses::default());
        let source = StreamedSource {
            buses: buses.clone(),
            taps: Default::default(),
        };
        let histories = HashMap::new();
        let live = super::super::widget::element::Live {
            bus: Some(&source),
            sample_rate: 48_000.0,
            dt: 1.0 / 30.0,
            histories: &histories,
        };
        let mut tick = || tick_tree(&mut window, &live);
        tick();
        assert_eq!(tick(), Moved::default());
        buses.set(8, 0.5);
        let moved = tick();
        assert!(moved.live && !moved.picture, "{moved:?}");
        assert_eq!(tick(), Moved::default());
    }

    /// **A meter moving beside a still element that draws into the picture
    /// keeps the picture.** The tick read whether anything moved and
    /// whether anything fed drew into the picture, each for the whole tree,
    /// so a still view of a bus beside a meter that moved drew the whole
    /// window on every tick. The tick now says which layer moved, and only
    /// an element in the picture that moved asks for the whole frame.
    #[test]
    fn a_meter_beside_a_still_picture_draws_its_live_layer_alone() {
        super::super::widget::element::register("still_reader", |_, _| Ok(Box::new(StillReader)));
        let mut window = tree(
            r#"{"type":"window","children":[
                {"id":4,"type":"meter","bus":2,"rate":"control"},
                {"id":5,"type":"still_reader"}]}"#,
        );
        assert!(repaints(&window), "the reader draws into the picture");
        let buses = std::sync::Arc::new(StreamedBuses::default());
        let source = StreamedSource {
            buses: buses.clone(),
            taps: Default::default(),
        };
        let histories = HashMap::new();
        let live = super::super::widget::element::Live {
            bus: Some(&source),
            sample_rate: 48_000.0,
            dt: 1.0 / 30.0,
            histories: &histories,
        };
        buses.set(2, 0.5);
        let moved = tick_tree(&mut window, &live);
        assert_eq!(
            moved,
            Moved {
                live: true,
                ..Moved::default()
            },
            "the meter moved, on its live layer"
        );
        assert_eq!(
            tick_frame(LiveNeeds::of(&window), &moved, false),
            TickFrame::Live
        );
        let picture = Moved {
            live: false,
            picture: true,
            pictures: Some(vec![5]),
        };
        assert_eq!(
            tick_frame(LiveNeeds::of(&window), &picture, false),
            TickFrame::Parts,
            "what moved in the picture draws it again where it is"
        );
        let anonymous = Moved {
            pictures: None,
            ..picture
        };
        assert_eq!(
            tick_frame(LiveNeeds::of(&window), &anonymous, false),
            TickFrame::Whole,
            "and all of it, where what moved cannot be found"
        );
    }

    /// A tree with one retained waterfall on bus 0.
    fn retaining(seconds: f32) -> Widget {
        tree(&format!(
            r#"{{"type":"window","children":[
                {{"id":5,"type":"signal","view":"spectrogram","bus":0,
                  "retention":{seconds},"navigable":1,"window_size":256}}
            ]}}"#
        ))
    }

    /// The span is declared in seconds and resolved against the sample rate:
    /// the same seconds are the same seconds whatever the rate.
    #[test]
    fn a_span_in_seconds_becomes_a_capacity_in_samples() {
        let w = retaining(2.0);
        assert_eq!(
            collect_retention(&w, 48_000.0),
            vec![RetentionSpec {
                bus: 0,
                capacity: 96_000
            }]
        );
        assert_eq!(collect_retention(&w, 96_000.0)[0].capacity, 192_000);
        // No span declared, nothing retained.
        assert!(collect_retention(&retaining(0.0), 48_000.0).is_empty());
    }

    /// The history is the **bus's**: two views of one bus retain it once, at
    /// the longest span either asked for.
    #[test]
    fn two_views_of_one_bus_share_one_history() {
        let w = tree(
            r#"{"type":"window","children":[
                {"id":5,"type":"signal","view":"spectrogram","bus":3,
                 "retention":1.0,"navigable":1},
                {"id":6,"type":"signal","view":"spectrogram","bus":3,
                 "retention":4.0,"navigable":1}
            ]}"#,
        );
        let specs = collect_retention(&w, 48_000.0);
        assert_eq!(specs.len(), 1, "one history for one bus");
        assert_eq!(
            specs[0],
            RetentionSpec {
                bus: 3,
                capacity: 192_000
            }
        );
    }

    /// A view retains exactly the buses it **reads**, which is the declaration
    /// answering both halves: a goniometer taps a pair, so a span on it retains
    /// the pair.
    #[test]
    fn a_span_retains_the_buses_the_view_taps() {
        let w = tree(
            r#"{"type":"window","children":[
                {"id":5,"type":"signal","view":"phase","bus":2,"retention":1.0}]}"#,
        );
        let specs = collect_retention(&w, 48_000.0);
        assert_eq!(specs.iter().map(|s| s.bus).collect::<Vec<_>>(), vec![2, 3]);
        assert!(specs.iter().all(|s| s.capacity == 48_000));
    }

    /// One subscription serves every tap consumer, so it is sized by the one
    /// that asks for most -- and each of them answers for itself, which is what
    /// replaced three per-kind collectors.
    #[test]
    fn the_subscription_is_sized_by_the_widest_reader() {
        let rate = 48_000.0;
        // A 10 ms scope window (plus the trigger slack) against a 4096-point
        // FFT: the spectrum is wider, so the spectrum decides.
        let w = tree(
            r#"{"type":"window","children":[
                {"id":1,"type":"signal","view":"trace","bus":0,"rate":"audio","window_ms":10.0},
                {"id":2,"type":"signal","view":"spectrum","bus":4,"fft_size":4096}]}"#,
        );
        assert_eq!(tap_stream_frames(&w, rate), 4096);
        // Nothing tapped at all: no window to ask for.
        let quiet = tree(r#"{"type":"window","children":[{"id":1,"type":"label"}]}"#);
        assert_eq!(tap_stream_frames(&quiet, rate), 0);
        // A retaining view reads whatever elapsed rather than a window of its
        // own, and that floor is wider than any display window here.
        assert_eq!(
            tap_stream_frames(&retaining(2.0), rate),
            stream_retention_frames(rate)
        );
    }

    /// The append is by **stream position**, not by window: two ticks reading
    /// overlapping windows retain each sample once, so a second of history is a
    /// second wide at any frame rate.
    #[test]
    fn the_append_takes_only_what_is_past_the_position_it_saw() {
        let mut h = BusHistory::default();
        h.set_capacity(100);
        // The first read seeds with the whole window.
        assert_eq!(h.append(&[1.0, 2.0, 3.0, 4.0], 4), 4);
        assert_eq!(h.samples(), &[1.0, 2.0, 3.0, 4.0]);
        // The same window again: nothing new.
        assert_eq!(h.append(&[1.0, 2.0, 3.0, 4.0], 4), 0);
        assert_eq!(h.len(), 4);
        // Two samples on: only the two past the position land, though the
        // window still carries four.
        assert_eq!(h.append(&[3.0, 4.0, 5.0, 6.0], 6), 2);
        assert_eq!(h.samples(), &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(h.end(), Some(7));
    }

    /// More elapsed than the window holds: the samples in between are gone,
    /// and they are appended as silence rather than skipped -- a drop-out is
    /// visible instead of being compressed out of the time axis.
    #[test]
    fn a_gap_is_retained_as_silence_so_the_axis_stays_true() {
        let mut h = BusHistory::default();
        h.set_capacity(100);
        h.append(&[1.0, 2.0], 2);
        // Ten samples elapsed, the window carries two: eight are lost.
        assert_eq!(h.append(&[9.0, 9.0], 12), 10);
        assert_eq!(h.len(), 12);
        assert_eq!(&h.samples()[2..10], &[0.0; 8], "the lost stretch");
        assert_eq!(&h.samples()[10..], &[9.0, 9.0]);
    }

    /// The span caps the history, and narrowing it live drops the oldest at
    /// once rather than when the ring next fills.
    #[test]
    fn the_span_caps_the_history_and_narrows_live() {
        let mut h = BusHistory::default();
        h.set_capacity(4);
        h.append(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 6);
        assert_eq!(h.samples(), &[3.0, 4.0, 5.0, 6.0]);
        h.set_capacity(2);
        assert_eq!(h.samples(), &[5.0, 6.0]);
    }

    /// The tick forgets a bus nothing retains any more -- a `/gui_set
    /// retention 0`, or the view leaving the tree.
    #[test]
    fn the_tick_forgets_a_bus_nothing_retains() {
        let mut histories = HashMap::new();
        let read = |_bus: i32, out: &mut [f32]| {
            out.fill(0.5);
            Some(out.len() as u64)
        };
        update_retention(&retaining(1.0), 48_000.0, 64, read, &mut histories);
        assert_eq!(histories.len(), 1);
        update_retention(&retaining(0.0), 48_000.0, 64, read, &mut histories);
        assert!(histories.is_empty(), "the history goes with the span");
    }

    /// The union over several drawing canvases: buses and taps merge and
    /// deduplicate, the tap window is the largest any of them needs, and one
    /// animated tree is enough to run the frame clock for the page.
    #[test]
    fn demand_unions_what_the_drawing_canvases_ask_for() {
        let one = tree(
            r#"{"type":"window","children":[
                {"id":1,"type":"meter","bus":9,"rate":"control"},
                {"id":2,"type":"signal","view":"trace","bus":3,"rate":"control"}]}"#,
        );
        let two = tree(
            r#"{"type":"window","children":[
                {"id":3,"type":"meter","bus":3,"rate":"control"},
                {"id":4,"type":"meter","bus":1,"rate":"control"}]}"#,
        );
        let d = demand([&one, &two], &groups(), 48_000.0);
        assert_eq!(d.buses, vec![1, 3, 9]);
        assert!(d.animated, "meters and scopes animate");
    }

    /// **A level is asked for as one**: an audio-rate meter's buses are their
    /// own subscription, apart from the control buses with the same numbers,
    /// and what it brings is what the meter reads.
    #[test]
    fn levels_are_a_subscription_of_their_own() {
        let strip = tree(
            r#"{"type":"window","children":[
                {"id":1,"type":"meter","bus":2,"rate":"audio","channels":2},
                {"id":2,"type":"meter","bus":2,"rate":"audio"},
                {"id":3,"type":"meter","bus":3,"rate":"control"}]}"#,
        );
        let d = demand([&strip], &groups(), 48_000.0);
        assert_eq!((d.levels, d.buses), (vec![2, 3], vec![3]));
        let source = StreamedSource {
            buses: Default::default(),
            taps: Default::default(),
        };
        source.buses.set(3, 0.25);
        source.buses.set_level(3, 0.75);
        assert_eq!((source.control(3), source.level(3)), (0.25, 0.75));
        assert_eq!(source.level(2), 0.0, "none has come yet");
    }

    /// The point of the visibility flag: what the caller leaves out of the set
    /// leaves the subscription with it. A component scrolled out of the
    /// viewport stops costing wire and server CPU, not just compositing.
    #[test]
    fn a_canvas_left_out_of_the_set_drops_its_buses() {
        let shown = tree(
            r#"{"type":"window","children":[{"id":1,"type":"meter","bus":9,"rate":"control"}]}"#,
        );
        let hidden = tree(
            r#"{"type":"window","children":[{"id":2,"type":"meter","bus":4,"rate":"control"}]}"#,
        );
        assert_eq!(
            demand([&shown, &hidden], &groups(), 48_000.0).buses,
            vec![4, 9]
        );
        assert_eq!(demand([&shown], &groups(), 48_000.0).buses, vec![9]);
        // Nothing drawing at all: no subscription and no frame clock.
        let none: [&Widget; 0] = [];
        let quiet = demand(none, &groups(), 48_000.0);
        assert!(quiet.buses.is_empty() && !quiet.animated);
    }

    /// An audio-rate meter reads a **level**, which costs neither a streamed
    /// bus nor a recording -- and used to cost the window its animation too,
    /// because the liveness walk only knew about control buses and taps. The
    /// declaration says it reads something, so the window follows it.
    #[test]
    fn a_level_meter_animates_its_window() {
        let w = tree(r#"{"type":"window","children":[{"id":1,"type":"meter","bus":2}]}"#);
        let d = demand([&w], &groups(), 48_000.0);
        assert!(
            d.buses.is_empty() && d.taps.is_empty(),
            "a level costs neither"
        );
        assert!(d.animated, "but the column still has to move");
    }

    /// A still tree asks for nothing per frame -- the tick stays off, however
    /// many canvases the document holds.
    #[test]
    fn a_still_tree_does_not_animate() {
        let still = tree(r#"{"type":"window","children":[{"id":1,"type":"label","text":"hi"}]}"#);
        let d = demand([&still], &groups(), 48_000.0);
        assert!(d.buses.is_empty());
        assert!(!d.animated);
    }

    #[test]
    fn live_buses_cover_meters_scopes_and_canvases_deduped() {
        let w = tree(
            r#"{"type":"window","children":[
                {"id":1,"type":"meter","bus":9,"rate":"control"},
                {"id":2,"type":"signal","view":"trace","bus":3,"rate":"control"},
                {"id":3,"type":"meter","bus":3,"rate":"control"},
                {"id":4,"type":"canvas","shader":"fn shade(){}","buses":[7]},
                {"id":5,"type":"label","text":"no bus"}]}"#,
        );
        let mut buses = Vec::new();
        collect_live_buses(&w, &mut buses);
        // Deduplicated, sorted, and the canvas's unset (-1) slots are skipped.
        assert_eq!(buses, vec![3, 7, 9]);
    }

    #[cfg(feature = "notation")]
    #[test]
    fn an_anchored_score_makes_its_window_animate() {
        // A score whose cursor is anchored to the engine clock has to be a live
        // widget, or the window repaints only on messages and the cursor freezes
        // where the anchor left it.
        let anchored = tree(
            r#"{"type":"window","children":[{"type":"plane","id":1,"children":[
                {"id":2,"type":"score","vb":[100,50],"playhead_at":48000.0}]}]}"#,
        );
        assert!(tree_has_live_widget(&anchored, &groups()));
        assert!(tree_has_playhead(&anchored, &groups()));
        // A static cursor (or none) needs no animation: it does not move.
        let still = tree(
            r#"{"type":"window","children":[
                {"id":2,"type":"score","vb":[100,50],"playhead":250.0}]}"#,
        );
        assert!(!tree_has_live_widget(&still, &groups()));
        assert!(!tree_has_playhead(&still, &groups()));
    }

    #[test]
    fn streamed_buses_read_back_and_default_to_zero() {
        let buses = StreamedBuses::default();
        assert_eq!(buses.control(5), 0.0, "never-streamed buses read zero");
        buses.set(5, 0.25);
        buses.set(9, -1.5);
        assert_eq!(buses.control(5), 0.25);
        assert_eq!(buses.control(9), -1.5);
        assert_eq!(buses.control(1000), 0.0);
    }

    /// The union is trimmed from the tail, and a set that fits is untouched --
    /// including the empty one, which is how a page with nothing live cancels.
    #[test]
    fn a_stream_set_is_trimmed_from_the_tail() {
        let mut wanted = vec![3, 5, 8, 13];
        assert_eq!(clamp_stream_set(&mut wanted, 4), 0);
        assert_eq!(wanted, vec![3, 5, 8, 13], "a set that fits is left alone");

        assert_eq!(clamp_stream_set(&mut wanted, 2), 2);
        assert_eq!(wanted, vec![3, 5], "the head is what keeps streaming");

        let mut none: Vec<i32> = Vec::new();
        assert_eq!(clamp_stream_set(&mut none, 0), 0);
    }

    /// A refusal names the ceiling, and anything else leaves it alone: the
    /// number is a hint, and the reply that carries it is prose.
    #[test]
    fn a_refusal_names_the_ceiling_or_says_nothing() {
        assert_eq!(
            refused_stream_cap("at most 819 bus indices per subscription on this carrier"),
            Some(819)
        );
        assert_eq!(refused_stream_cap("expected int periodMs"), None);
        assert_eq!(refused_stream_cap("at most zero buses"), None);
        assert_eq!(
            refused_stream_cap("at most 0 buses"),
            None,
            "a cap of none is no cap"
        );
    }
}
