//! **The element seam**: one object-safe trait a leaf implements, and the
//! registry that maps a wire `type` onto it.
//!
//! The schema around this module is a closed sum type
//! ([`WidgetKind`](super::WidgetKind)) whose variants the whole renderer
//! matches on, which is right for the containers --
//! the layout pass has to know them -- and wrong for the leaves: adding one
//! edits every pass, and a program *linking* this crate cannot add one at all.
//! This is the other door. A leaf implements [`Element`], registers a
//! constructor under a wire name ([`register`]), and the passes that are a
//! match arm for a built-in are a method call for it:
//!
//! | The pass a built-in spells as an arm | The element spells as |
//! |---|---|
//! | [`build`](crate::host::elements::build) | the registered [`Constructor`] |
//! | [`apply`](super::apply) | [`Element::set`] |
//! | [`size`](super::size) | [`Element::natural`] |
//! | the frame's flat draw | [`Element::draw`] |
//! | the frame's GPU slots | a [`SlotKind`] claimed in [`Needs`], drawn by [`Slotted::slots`] and fed by [`Slotted::fills`] |
//! | the query pass | [`Element::value`] / [`Element::info`] |
//! | the press walk | [`Element::press`] |
//! | the keyboard arms + the host's focused field | [`Element::accepts_focus`] / [`Element::key`] |
//! | the tree collectors | [`Element::needs`], with [`Samples::tap_frames`] sizing a page's tap subscription |
//! | a clip's body draw | [`Element::draw_body`], or [`Slotted::slots`] for the one the frame must route to the GPU |
//! | the shared time axis' chrome | [`OnAxis::gutter`] |
//! | the default drag table | [`Element::gesture_map`] |
//! | the gesture machine's reads | [`OnAxis::rows`] / [`OnAxis::centres_y_zoom`], and [`Measured::freq_axis`] & co. for an element that measures its own x |
//!
//! # The facets: a capability is stated, not declined
//!
//! Not everything a pass asks is a question every element can be asked. A
//! picture of **samples** owes nineteen answers nothing else in the catalog has
//! -- what shape they are, which buffer they came from, what a span of them is
//! worth, how a write lands on them, what the view is asking for next. An
//! element on a **shared time axis** owes eleven more -- how far its content
//! reaches, what it reserves beside the axis, how many rows it stacks, the
//! navigation chrome it carries. One with a **measured axis of its own** owes
//! four, and one whose picture is a **texture** five. As methods of [`Element`]
//! those were thirty-nine defaults every leaf inherited and declined, and the
//! families the other two applications grow would have added to everyone's
//! interface.
//!
//! So they are traits of their own -- [`Samples`], [`OnAxis`], [`Measured`],
//! [`Slotted`] -- reached through [`Element::samples`], [`Element::on_axis`],
//! [`Element::measured`] and [`Element::slotted`], which answer `None` by
//! default. A pass asks the node for the facet it needs
//! ([`WidgetKind::as_samples`](super::WidgetKind::as_samples) and its kin) and
//! gets nothing from everything else, which is what it got method by method
//! before; what changed is that an element now implements the facets it **is**,
//! and a new question about samples reaches the elements that have them.
//!
//! **What stayed on [`Element`] is what a control is.** The hand -- press,
//! drag, release, the keys, the focus -- reads like a candidate and is not one:
//! the median element in this catalog *is* a control, so a gesture facet would
//! be a second impl block on thirteen of nineteen elements to spare four of
//! them a few `None`s. A facet is worth its accessor where the capability is
//! the exception, and interaction is the rule.
//!
//! It is a facet and not a downcast for the same reason [`Element`] is a trait
//! and not an enum: the caller is a pass, and *which element is this* is never
//! the question it is asking.
//!
//! **Three things in, two things out**, and the boundary is narrow on purpose:
//! most of what looks like "what a widget needs from the host" is the widget's
//! own state coming back to it, and that stays home. What genuinely crosses is
//! the roles ([`Draw`] -- the one mesh, the theme, the size table), the
//! [`World`] and the placement (both in [`Ctx`]); and back out, what the
//! element *is and needs* ([`Needs`], [`Element::value`]) and what it asks the
//! front to do ([`Claim`]). None of that grows per widget.
//!
//! **The registry is consulted only when no built-in name matched**, so a
//! built-in never changes meaning and a third party can register an element
//! today, against a host where every leaf is still an enum arm. A registry
//! *miss* stays exactly what an unrecognized type has always been --
//! [`WidgetKind::Unknown`](super::WidgetKind::Unknown), laid out and not
//! painted -- which is what makes an element family compilable out of a build
//! without a new failure mode: a slim host degrades the way an old host does.
//!
//! **Two boundaries, stated rather than discovered.** A **container is not
//! extensible here**: the layout pass owns the coordinate systems (`window`,
//! `layout`, `plane`, `field`, the clip), and a third-party coordinate system
//! is a different and much larger promise. And an element sees a **press**, not
//! the drag machine's internals: the ongoing drag is a state machine over
//! typed built-in drags ([`super::super::gestures`]), so an element claims the
//! press and mutates itself, which covers a click, a toggle and a discrete
//! pick.
//!
//! **The registry is per thread.** The host core is single-threaded by design
//! -- nothing here is `Send`, which is exactly what makes `Box<dyn Element>`
//! cheap -- so registrations live in a `thread_local!` and an element must be
//! registered on the thread that builds the trees (natively the one running
//! the event loop; in a page, the only one there is).

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;

use clausters_core::wire::osc::OscType;
use serde_json::{Map, Value};

use std::path::{Path, PathBuf};

use super::super::graphics::shape;
pub use super::super::keymap::Verb;
use super::super::world::World;
use super::GestureMap;
use super::size::Natural;
use clausters_editing::verbs::{ActionState, ActionTarget, Verb as ActionVerb};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

/// Where an element is being drawn and what it is being drawn *into*: the
/// placement, and the [`World`] the frame reads from.
///
/// One context for the whole trait rather than a widening argument list, so a
/// later seam (the container's coordinate system) is a field here and not a
/// signature change in every element ever written.
pub struct Ctx<'a> {
    /// The read-only per-frame facts no widget owns.
    pub world: &'a World<'a>,
    /// The size roles of this placement, resolved at its scale -- the same table
    /// [`Draw`] carries, for the methods that get no `Draw`.
    pub metrics: &'a Metrics,
    /// The rect this element was placed in, in the window's pixels.
    pub rect: Rect,
    /// Where this element's **shared axis** begins inside its rect: the widest
    /// gutter any member of its navigation group asked for
    /// ([`OnAxis::gutter`]), stamped on the placement by the layout. `0.0`
    /// for an element on no shared axis, which is most of them.
    ///
    /// It is here and not derived because it is the *group's* answer: an
    /// element that measured its own would start the axis somewhere the lane
    /// beside it did not, and the same sample would sit at two different
    /// pixels.
    pub indent: f32,
    /// The clip rectangle of the container this was placed in -- what a scrolled
    /// widget's drawing is cut to -- or `None` outside one.
    ///
    /// The frame has already applied it, so an element that draws plainly never
    /// reads it. It is here for the one that **narrows the clip itself** (a
    /// score fits a page into its rect and cuts to the fit): the placement is
    /// data the frame holds, and an element must not have to ask the mesh what
    /// state it was left in.
    pub clip: Option<Rect>,
    /// The placement's zoom -- 1.0 outside a `plane` workspace. The metrics
    /// already carry it, so it is needed for exactly one thing: the element's
    /// **own** `text_size` prop, which is a number the script sent and no table
    /// resolved (`self.text_size.at(m, scale)`), matching what
    /// [`natural`](Element::natural) measured.
    pub scale: f32,
    /// The container's coordinate system, when this element was placed inside
    /// one -- a clip's own time axis. `None` for an element standing on its own
    /// rectangle, which is every element outside a `clip` today.
    pub time: Option<TimeSpace>,
    /// Whether this element holds the window's keyboard focus. The host draws
    /// the focus ring itself, in the theme's `focus` role, so an element reads
    /// this only for what the ring cannot say -- a field's caret and selection,
    /// which exist while it is being typed into and not otherwise.
    pub focused: bool,
    /// Whether the pointer is over this element, with no button held -- what a
    /// control that lifts under the hand (a flat button, a tab) draws from.
    pub hovered: bool,
    /// The clock this element's playhead sweeps from this frame -- the counter
    /// named on it or on its nearest ancestor, else its window's, already read
    /// ([`HeadClocks::at`](crate::host::world::HeadClocks::at)).
    pub clock: f64,
    /// **The fit its container found for its lone symbols**, `1.0` for any
    /// other element ([`Element::lone_symbol`], `layout::Placed::text_fit`):
    /// what such an element multiplies its text size by, and never goes
    /// under the host's text size for.
    pub text_fit: f32,
    /// How much of this element's foot a panel shown over the work covers, in
    /// pixels (`layout::Placed::covered`): what is under it is not seen.
    pub covered: f32,
    /// **Where this element draws its strip, when its window took that strip
    /// as its header** ([`Element::strip`]): the middle of the header band
    /// along the window's top, outside the element's own rect -- in a dock,
    /// the middle of its panel's bar, or a row under the panel's tabs. `None` for every other element, and
    /// for this one when its window names no header: it then draws its strip
    /// along its own top, as it always did.
    pub header: Option<crate::host::strip::Slot>,
}

/// **What an element's picture was drawn reading that is not its own**
/// ([`Element::reached`]): where the pointer was, and its time axis'
/// selection and position cursor, in the units [`TimeSpace`] carries them in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Read {
    pub pointer: Option<(f64, f64)>,
    pub sel: Option<(f64, f64)>,
    pub cursor: Option<f64>,
}

impl Read {
    /// The marks of a time axis, `(selection, cursor)`, as `now` holds them.
    pub fn marks_of(time: Option<&TimeSpace>) -> (Option<(f64, f64)>, Option<f64>) {
        time.map_or((None, None), |t| (t.sel, t.cursor))
    }

    /// Its marks, `(selection, cursor)`.
    pub fn marks(&self) -> (Option<(f64, f64)>, Option<f64>) {
        (self.sel, self.cursor)
    }
}

/// **The part of an element's rect a scroll of its time axis moves**
/// ([`Element::scrolls`]), in the window's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrolls {
    /// What moves with the axis.
    pub body: Rect,
    /// How far in from either end of `body` the picture may be pinned to it
    /// (a label kept in sight, a tick's label held inside the strip): drawn
    /// again on every scroll rather than moved.
    pub margin: f32,
}

/// **How a body that draws through a texture slot samples it**: the dB window
/// mapped onto the colormap, the shape of the frequency axis, and the colormap
/// itself.
///
/// A texture layer carries this look in [`SlotFrame::Signal`], alongside its
/// body, layer stack and vertical window. [`Slotted::slots`] supplies those
/// frames; an element that draws only into the mesh claims no texture slot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureLook {
    pub db_floor: f32,
    pub db_ceil: f32,
    pub freq_scale: crate::spectrogram::FreqScale,
    /// The colormap index the texture pipeline resolves.
    pub colormap: i32,
    /// Each frequency band drawn at its own scale.
    pub normalize: bool,
    /// Drawn smooth between the bins and the columns, rather than in blocks.
    pub interpolate: bool,
    /// The reference A4 of a note axis, in hertz.
    pub tuning: f32,
    /// **The analysis the picture is asked to be of**: the window, the hop
    /// between windows and the window's shape. A picture of a list made of
    /// another is asked again.
    pub analysis: (usize, usize, i32),
    /// Whether the files' summary of that analysis is made and kept beside
    /// their peaks (`keep_analysis`).
    pub keep: bool,
}

/// **An element's own measured x axis**: the body its picture is drawn in, the
/// surface the axis answers to the pointer on, and the window it stands at.
///
/// The one axis in the host that is neither the window's shared time nor a
/// container's coordinate system -- a spectrum's frequency. It is the element's
/// alone ([`Measured::freq_axis`]), which is why the gesture machine asks for it
/// instead of holding it: only the element knows where inside its rectangle the
/// picture ended up, and what the analysis behind it can resolve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FreqAxis {
    /// Where the picture maps, exactly what the renderer drew through.
    pub body: Rect,
    /// Where the axis answers to the pointer: the body plus the ruler strip
    /// under it, which is the axis with the ticks drawn on it.
    pub surface: Rect,
    /// The window shown, as a normalized `(start, len)` of the whole axis.
    pub start: f64,
    pub len: f64,
    /// The rate the axis is placed by, so a hertz the gesture resolves is the
    /// hertz the frame drew -- and so a zoom knows the analysis' resolution.
    pub sample_rate: f64,
    /// **The decibel strip beside the body**, where the vertical is grabbed
    /// and zoomed (the element's `y_view`, the same window a trace's value
    /// strip moves); `None` when the strip is off or does not fit.
    pub db_strip: Option<Rect>,
    /// The rows the body stacks (a stored spectrum's channels), each ruled
    /// on its own, so a gesture on the strip anchors in the row under it.
    pub rows: usize,
    /// The vertical window shown, as a normalized `(start, len)` from the
    /// floor of the decibel axis.
    pub db_view: (f64, f64),
}

/// A block of samples an element handed over: interleaved samples, how many
/// channels they interleave, and the rate they were taken at.
///
/// The rate travels with the block and **nothing here converts it**: resampling
/// is an edit, an edit is something an owner performs and logs, and a paste
/// that quietly resampled would change data nobody asked it to change in a step
/// nothing records. That is the crate's rule for the clipboard, and this is the
/// door the rule arrives through.
#[derive(Debug, Clone, PartialEq)]
pub struct SampleBlock {
    /// The samples, interleaved by channel.
    pub samples: Vec<f32>,
    /// How many channels they interleave.
    pub channels: u32,
    /// The rate they were taken at.
    pub sample_rate: f64,
}

/// **An element's own measured y axis**: the body its rows are cut from, the
/// domain they are drawn over and the vertical window they are seen through.
///
/// The counterpart of [`FreqAxis`] on the other axis, and asked for the same
/// reason: a marquee that restricts a selection in *value* needs the number
/// under the pointer to be the one the cursor readout names, and only the
/// element knows the domain it drew through, how many rows it stacked and
/// where inside its rectangle the picture ended up.
///
/// It is the axis of a **trace** -- amplitude, or whatever domain an element
/// declared. A time-frequency picture has a second axis too and it is not this
/// one: bins are the spectral selection's own field in the document's
/// `Selection`, deliberately separate, because an operation that understands a
/// value range need not understand a band of bins.
/// The run of samples the hand is holding, between the gesture and the
/// acknowledgement.
///
/// **A run rather than a sample**, because a grab and a stroke are the same
/// thing at two lengths: one dragged sample is a run of one, and a pencil
/// stroke is the same drawing over as many as it passed. Keeping one shape is
/// what lets the marked overlay, the emit and the drop-on-acknowledgement be
/// written once.
///
/// It lives here beside [`ValueAxis`] rather than in the element that draws it,
/// because the gesture machine sets it and the frame draws it, and neither
/// should have to know which element kind it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingEdit {
    /// Which channel -- the lane the press landed in.
    pub channel: usize,
    /// The first sample of the run.
    pub start: usize,
    /// Where the hand has them now, in the element's own value domain.
    pub values: Vec<f32>,
    /// What they were when the gesture started, so the intent that leaves is
    /// **absolute and invertible** without the owner having to remember what
    /// they used to be.
    pub previous: Vec<f32>,
}

impl PendingEdit {
    /// A run of one -- the dragged sample.
    pub fn one(channel: usize, frame: usize, value: f32, previous: f32) -> Self {
        Self {
            channel,
            start: frame,
            values: vec![value],
            previous: vec![previous],
        }
    }

    /// One past the last sample of the run.
    pub fn end(&self) -> usize {
        self.start + self.values.len()
    }

    /// The value this run holds for `frame`, if it covers it.
    pub fn value_at(&self, frame: usize) -> Option<f32> {
        frame
            .checked_sub(self.start)
            .and_then(|i| self.values.get(i))
            .copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValueAxis {
    /// Where the picture maps: the rectangle the rows are cut from, exactly
    /// what the renderer drew through.
    pub body: Rect,
    /// The value domain the geometry was mapped through -- the element's
    /// `min`/`max`, [`crate::waveform::DEFAULT_DOMAIN`] when it names neither.
    pub domain: (f32, f32),
    /// The visible vertical window, normalized `(start, len)` of the display
    /// axis -- `EditorProps::y_view`, the same pair the renderer used.
    pub y: (f64, f64),
    /// How many rows the body is split into (1 when overlaid).
    pub rows: usize,
    /// How the rows are laid out: folded strips, a floor and a scroll.
    pub lanes: crate::host::bands::Lanes,
    /// What a time-frequency picture's vertical measures instead of a value,
    /// `None` where it is a value.
    pub hertz: Option<Hertz>,
}

/// **The frequency axis of a time-frequency picture**: the geometry its shader
/// maps through, and the cells of the analysis it draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hertz {
    /// The top of the axis.
    pub nyquist: f64,
    pub scale: crate::spectrogram::FreqScale,
    /// The normalized floor of a logarithmic axis.
    pub f_lo: f64,
    /// The size of the analysis, in samples.
    pub window: usize,
    /// How far apart its columns are, in samples.
    pub hop: usize,
}

impl Hertz {
    /// The hertz a bin of the analysis covers.
    pub fn bin(&self) -> f64 {
        2.0 * self.nyquist / self.window.max(1) as f64
    }
}

impl ValueAxis {
    /// The display coordinate (`0` the bottom of the domain, `1` its top) of a
    /// value of this axis.
    pub fn display_of(&self, value: f64) -> f64 {
        match self.hertz {
            Some(hz) => crate::host::ruler::hz_to_display(value, hz.nyquist, hz.scale, hz.f_lo),
            None => crate::waveform::value_to_display(value as f32, self.domain.0, self.domain.1),
        }
    }

    /// The ends of the domain, in order.
    fn ends(&self) -> (f64, f64) {
        match self.hertz {
            Some(hz) => (0.0, hz.nyquist),
            None => (
                f64::from(self.domain.0.min(self.domain.1)),
                f64::from(self.domain.0.max(self.domain.1)),
            ),
        }
    }

    /// **The band a sweep from `a` to `b` covers**: the two values, in order
    /// and inside the domain; on a frequency axis, the bins they passed over,
    /// from the edge of the lowest to the edge of the highest.
    pub fn band(&self, a: f64, b: f64) -> (f64, f64) {
        let (min, max) = crate::host::timeline::value_span(a, b, self.ends());
        let Some(hz) = self.hertz.filter(|_| max > min) else {
            return (min, max);
        };
        let bin = hz.bin();
        let edge = |k: f64| ((k - 0.5) * bin).clamp(0.0, hz.nyquist);
        ((edge((min / bin).round())), edge((max / bin).round() + 1.0))
    }
    /// The row a y pixel is over, clamped to the stack.
    pub fn row_at(&self, cy: f64) -> usize {
        self.lanes.at(self.body, self.rows.max(1), cy as f32)
    }

    /// The value under a y pixel, in the element's own units, clamped to the
    /// domain.
    ///
    /// **Lane-relative**, like every other vertical read: a stacked view shows
    /// the same value axis in each row, so the height is resolved within the
    /// row the pointer is in and the answer is what the cursor readout says at
    /// that height. One inversion, shared with the readout
    /// ([`crate::waveform::display_to_value`]), so the marquee and the number
    /// beside it can never disagree.
    pub fn value_at(&self, cy: f64) -> f64 {
        self.value_in(self.row_at(cy), cy)
    }

    /// The value `cy` names **in a named row**, whatever row it is actually
    /// over -- clamped to that row's own ends.
    ///
    /// This is what an edit reads, and the difference is not a detail: a drag
    /// belongs to the channel it started on, so a hand that slides up into the
    /// row above must write that channel's *maximum*, not the value the
    /// neighbouring row would show at the same height. Reading the row under
    /// the pointer (which is what a hover readout wants, and what
    /// [`Self::value_at`] does) made a stroke jump back to mid-scale the moment
    /// it left its own row.
    pub fn value_in(&self, row: usize, cy: f64) -> f64 {
        let rows = self.rows.max(1);
        let row = self.lanes.rect(self.body, rows, row.min(rows - 1));
        let rel = ((cy - row.y as f64) / row.h.max(1.0) as f64).clamp(0.0, 1.0);
        self.value_of(self.y.0 + (1.0 - rel) * self.y.1)
    }

    /// The value at a display coordinate, inside the domain: what
    /// [`Self::display_of`] undoes.
    pub fn value_of(&self, display: f64) -> f64 {
        let v = match self.hertz {
            Some(hz) => crate::host::ruler::display_to_hz(display, hz.nyquist, hz.scale, hz.f_lo),
            None => crate::waveform::display_to_value(display, self.domain.0, self.domain.1) as f64,
        };
        let (lo, hi) = self.ends();
        v.clamp(lo, hi)
    }

    /// Whether this axis covers the whole domain -- a selection restricted to
    /// all of it is not restricted at all, and travels as the plain span the
    /// wire has always carried.
    pub fn is_whole(&self, min: f64, max: f64) -> bool {
        let (lo, hi) = self.ends();
        min <= lo && max >= hi
    }
}

/// **What an element is fed, once per tick** -- the third moment of the trait,
/// beside drawing ([`Ctx`]) and being dragged ([`Input`]).
///
/// A tick is where a live view *advances*: a rolling trace takes one sample, an
/// oscilloscope re-triggers its window, a spectrum folds a new frame into its
/// analysis. It is deliberately separate from the draw, which is why the
/// context is separate too: the tick runs at a steady rate and mutates, so a
/// window that repaints twice does not scroll twice, and one that repaints
/// never still keeps its history.
///
/// It carries only what a *reader of data* needs -- the source, the rate, and
/// the retained pasts -- and none of what a draw needs (the timeline groups, the
/// node trees, the pointer), because those borrow out of the host tree the tick
/// is walking mutably.
pub struct Live<'a> {
    /// The per-tick data source: control buses, tap windows, levels. `None`
    /// reads nothing, which is the no-transport case and what a test uses.
    pub bus: Option<&'a dyn super::super::seams::BusSource>,
    /// The server's sample rate (`0.0` = unknown; a reader falls back to 48 kHz
    /// rather than dividing by zero).
    pub sample_rate: f64,
    /// **Seconds since the previous tick** -- wall time, measured by the front.
    ///
    /// A tick runs once per animation frame and an animation frame is not a
    /// fixed period, so anything that advances *in time* (a meter's fall, a
    /// peak's hold) has to be told how much time passed rather than assume a
    /// rate. It is the front's rather than the element's because only the front
    /// knows when the previous tick was, and it is wall time rather than the
    /// engine's clock because what it paces is a picture a person is reading.
    pub dt: f64,
    /// The **retained past** of every bus something in this window watches. It
    /// is here rather than in the element because a history is the *bus's*: one
    /// per bus however many views watch it, and two views of one bus may
    /// analyze it differently.
    pub histories: &'a HashMap<i32, super::super::live::BusHistory>,
}

impl Live<'_> {
    /// The current value of control bus `bus` -- the same rule [`World`] states
    /// for a draw, so a tick and a repaint never read one differently.
    pub fn control(&self, bus: i32) -> f32 {
        if bus < 0 {
            return 0.0;
        }
        self.bus.map_or(0.0, |s| s.control(bus as usize))
    }

    /// What a level reader advances against for `bus` at `rate` -- the same
    /// rule [`World`] states for a draw, so a tick and a repaint never read one
    /// differently.
    pub fn level(&self, bus: i32, rate: super::Rate) -> f32 {
        if bus < 0 {
            return 0.0;
        }
        match rate {
            super::Rate::Audio => self.bus.map_or(0.0, |s| s.level(bus)),
            super::Rate::Control => self.control(bus),
        }
    }

    /// Fills `out` with the newest raw samples of audio bus `bus`, returning
    /// whether this source had any.
    pub fn read(&self, bus: i32, out: &mut [f32]) -> bool {
        self.bus.is_some_and(|s| s.read_bus(bus, out))
    }

    /// **The newest `frames` samples of `channels` buses from `first`, each
    /// sample of one beside the same instant of the others.**
    ///
    /// Each bus is a read of its own and the engine writes between two of
    /// them, so the newest window of one ends a block or more past the newest
    /// of another. Every window here ends where the one furthest behind does,
    /// by the position each read says it ends at, so more is read than asked
    /// for. A bus with no window yet, or one of another stretch altogether, is
    /// silent; `None` where the first has none.
    pub fn read_together(
        &self,
        first: i32,
        channels: usize,
        frames: usize,
    ) -> Option<Vec<Vec<f32>>> {
        /// What the engine may write from the first read to the last.
        const BETWEEN_READS: usize = 2048;
        let source = self.bus?;
        let asked = match source.window_limit() {
            0 => frames + BETWEEN_READS,
            limit => (frames + BETWEEN_READS).min(limit.max(frames)),
        };
        let mut read: Vec<(Vec<f32>, Option<u64>)> = Vec::with_capacity(channels);
        for k in 0..channels.max(1) {
            let mut window = vec![0.0f32; asked];
            let bus = first + k as i32;
            let at = source.read_bus_at(bus, &mut window);
            if at.is_none() && !source.read_bus(bus, &mut window) {
                if k == 0 {
                    return None;
                }
                window.fill(0.0);
            }
            read.push((window, at));
        }
        let newest = read.iter().filter_map(|(_, at)| *at).max();
        let near = |at: u64| newest.is_some_and(|newest| newest - at < asked as u64);
        let end = read
            .iter()
            .filter_map(|(_, at)| at.filter(|at| near(*at)))
            .min();
        let ahead = |at: Option<u64>| match (at, end) {
            (Some(at), Some(end)) => at.saturating_sub(end) as usize,
            _ => 0,
        };
        let most = read.iter().map(|(_, at)| ahead(*at)).max().unwrap_or(0);
        let kept = frames.min(asked - most);
        Some(
            read.into_iter()
                .map(|(mut window, at)| {
                    if at.is_some_and(|at| !near(at)) {
                        window.fill(0.0);
                    }
                    window.truncate(asked - ahead(at));
                    window.drain(..window.len() - kept);
                    window
                })
                .collect(),
        )
    }

    /// The retained history of `bus`, if anything asked for one.
    pub fn history(&self, bus: i32) -> Option<&super::super::live::BusHistory> {
        self.histories.get(&bus)
    }

    /// The rate to compute with: the server's, or 48 kHz when it is unknown.
    pub fn rate(&self) -> f64 {
        if self.sample_rate > 0.0 {
            self.sample_rate
        } else {
            48_000.0
        }
    }
}

/// **What of a time axis an element shows** ([`Element::shows`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shows {
    /// Where the play cursor stands: a hand that writes it puts the position
    /// cursor there.
    Playhead,
    /// Where the selection starts.
    SelStart,
    /// Where it ends.
    SelEnd,
    /// How long it is.
    SelLen,
    /// The tempo at the play cursor. A reading: no hand writes it.
    Tempo,
    /// The time signature at the play cursor. A reading.
    Meter,
    /// The ruler's markers, as a list ([`Element::lists`]).
    Markers,
}

impl Shows {
    /// The one the `shows` prop names: the axis' own words for its marks.
    pub fn of_name(name: &str) -> Option<Self> {
        Some(match name {
            "playhead" => Self::Playhead,
            "sel_start" => Self::SelStart,
            "sel_end" => Self::SelEnd,
            "sel_len" => Self::SelLen,
            "tempo" => Self::Tempo,
            "meter" => Self::Meter,
            "markers" => Self::Markers,
            _ => return None,
        })
    }
}

/// **What an element shows of its ruler's axis, as it stands**
/// ([`Element::shows`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub what: Shows,
    /// Whether a drag of it is under way: what it writes then is a step of
    /// one gesture, whose end is the release.
    pub held: bool,
}

/// **What an element asks of the ruler it lists the markers of**
/// ([`Events::and_on_ruler`]), in the ruler's own units.
#[derive(Debug, Clone, PartialEq)]
pub enum OnRuler {
    /// The position cursor put at this place, and shown.
    Locate(f64),
    /// Its markers, as they are from here on.
    Markers(Vec<super::Marker>),
    /// An entry of the menu over one of its markers.
    Verb(String),
}

/// **Where the marks of an axis stand**, in seconds: what the host reads off
/// a navigation group for the elements that show them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Marks {
    /// The play cursor; the position cursor on an axis nothing has played.
    pub head: f64,
    /// The selection's edges, both at the position cursor with nothing
    /// selected: an empty selection is the cursor.
    pub start: f64,
    pub end: f64,
}

/// **Which MIDI input an element reads** ([`Needs::midi`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MidiFrom {
    /// Every one there is.
    Any,
    /// The one of this name.
    Input(String),
}

impl MidiFrom {
    /// A `midi_in` prop: the name of an input, a switch that is on for every
    /// one, and off for none.
    pub fn of(value: &Value) -> Option<MidiFrom> {
        let named = value.as_str().filter(|name| {
            let name = name.trim();
            !name.is_empty() && !matches!(name, "true" | "false") && name.parse::<f64>().is_err()
        });
        match named {
            Some(name) => Some(MidiFrom::Input(name.to_string())),
            None => {
                (clausters_editing::intake::truthy(value) == Some(true)).then_some(MidiFrom::Any)
            }
        }
    }

    /// Whether what came in at `input` is read.
    pub fn reads(&self, input: &str) -> bool {
        match self {
            MidiFrom::Any => true,
            MidiFrom::Input(name) => name == input,
        }
    }
}

/// What an element declares it reads from outside itself. Empty by default: an
/// element that draws only from its own props needs nothing.
///
/// **This is the whole declaration the tree collectors read.** Each field used
/// to be a walk of its own matching on a kind -- which buses to stream, which
/// rings to record, which groups to query, whether the window animates -- and
/// each of those walks now asks every widget one question instead. A collector
/// therefore learns nothing about a new element, which is what makes the
/// element addable by writing a file.
///
/// The sets are declarative and per element: the collectors merge, sort and
/// dedup them, so an element names what *it* reads and never what a window
/// subscribes to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Needs {
    /// Control buses read once per frame (the shm segment natively,
    /// `/bus_stream` in a page) -- what a control-rate meter or a live trace
    /// contributes.
    pub buses: Vec<i32>,
    /// Audio buses whose **published block level** is read: one number per
    /// block out of the same source, costing neither a message nor a recording.
    pub levels: Vec<i32>,
    /// Audio buses whose **samples** are read, which the server has to record
    /// into a ring first (`/bus_tap`, `/bus_tapStream` in a page).
    pub taps: Vec<i32>,
    /// How many **seconds** of each tapped bus this element wants kept
    /// addressable -- the `retention` span, `0.0` (the default) for a view that
    /// only ever reads the present.
    ///
    /// The span is declared here rather than resolved to samples, because the
    /// history is the **bus's** and not the element's: two views of one bus
    /// share one ring, sized at the longest span either asked for and resolved
    /// against the sample rate by the collector
    /// ([`live::collect_retention`](super::super::live::collect_retention)).
    pub retention: f32,
    /// Server groups whose node tree this element draws, so the client leg
    /// knows which trees to keep queried.
    pub node_groups: Vec<i32>,
    /// Whether this element must be redrawn every tick even with no data
    /// arriving -- a picture driven by the clock rather than by a value.
    pub animated: bool,
    /// Whether this element reads the **engine sample clock** -- a cursor that
    /// sweeps on its own from an anchor, rather than being told where to go.
    ///
    /// It is a need and not a flavour of [`animated`](Self::animated) because
    /// the two are answered by different machinery: a front with the server's
    /// shared segment mapped reads the clock for free, while a page has to ask
    /// for it (`/clock_query` per tick), and neither wants to pay when nothing
    /// in the window follows a clock.
    pub clock: bool,
    /// **Server buffers this element draws, several.** The plural of the one
    /// source a [`bulk`](Self::bulk) want names, for the element that holds
    /// *boxes* rather than a picture: a multitrack places N clips over N takes,
    /// and every one of them is a buffer the leg has to fetch or the segment
    /// has to map.
    ///
    /// It is a second field rather than a list of `Bulk` because what comes
    /// back has to be told apart: a `bulk` want is *the* source and arrives
    /// unlabelled ([`Samples::bulk`]), while these arrive by number
    /// ([`Samples::bulk_of`]) so the element can put each where it belongs.
    /// The fetch machine is keyed by buffer, so one download serves every view
    /// waiting on it; a front asks for these through
    /// [`Samples::ask_takes`], which answers each take once.
    pub takes: Vec<i32>,
    /// The GPU slot this element claims, for a view that cannot draw into the
    /// shared mesh. `None` -- the default -- is an element that draws.
    pub slot: Option<SlotKind>,
    /// Whether this element **reads live MIDI input**: a note played on a
    /// keyboard reaches it ([`Element::midi`]) rather than only a script's
    /// `/gui_set`.
    ///
    /// It is a need like the others because it is a *device* the front has to
    /// read -- the port and the devices it holds open on the desktop, the
    /// browser's inputs and the permission they take in a page. It says which
    /// input it reads. What arrives is the platform-neutral [`MidiNote`], the
    /// same posture [`Key`] takes: the front translates, and the element
    /// answers identically wherever it is compiled.
    pub midi: Option<MidiFrom>,
    /// Whether **everything this element draws from what moves** is on its
    /// live layer ([`Element::draw_live`]): the clock, a bus, a level, state
    /// its [`tick`](Element::tick) advances, a prop it names
    /// [`live`](Element::live_prop).
    ///
    /// It is a promise about [`draw`](Element::draw) and
    /// [`draw_over`](Element::draw_over) -- that neither reads any of those --
    /// and it is what lets a frame keep the rest of the window's picture: a
    /// tick then rebuilds the live layers alone, and draws nothing when none
    /// of them moved. An element that reads a bus or a level and does not say
    /// so is repainted whole on every tick, as every element was.
    pub live: bool,
    /// The **bulk resource** this element wants resolved, and in which form.
    ///
    /// Bulk is the data too big for the wire -- a minutes-long take, a peaks
    /// cache, a server buffer -- and it moves through local shared resources
    /// (a mapped file natively, a `fetch` in a page), never re-encoded over
    /// OSC. This is the *declaration*; where the answer goes is not the
    /// loader's decision either: an element that claimed a [`slot`](Self::slot)
    /// is fed through it, and every other one takes the data home through
    /// [`Samples::bulk`].
    pub bulk: Option<Bulk>,
}

/// **What an element wants loaded, and in which form** -- the two halves of one
/// question, because the same file is a pyramid to one view and a run of
/// samples to another.
///
/// The form is the element's own business and not the resource's: a *take* is
/// minutes of audio and is summarized into peaks before it is ever drawn, while
/// a plotted *sequence* is a few thousand values that are kept whole. Neither
/// is a property of the file.
#[derive(Debug, Clone, PartialEq)]
pub enum Bulk {
    /// A prebuilt peak-pyramid cache, used as it is (no raw samples).
    PeakCache(PathBuf),
    /// Raw interleaved `f32` to de-interleave and summarize into a pyramid at
    /// `base_bucket`.
    Peaks {
        path: PathBuf,
        channels: usize,
        base_bucket: usize,
    },
    /// Raw interleaved `f32` kept **whole** (a plotted sequence): every channel
    /// is drawn, so nothing is decimated away.
    Samples { path: PathBuf, channels: usize },
    /// A prebuilt (single-channel) STFT cache.
    StftCache(PathBuf),
    /// Raw interleaved `f32` to analyze into one STFT per channel.
    Stft {
        path: PathBuf,
        channels: usize,
        window_size: usize,
        hop: usize,
        /// The window's shape, as an `FFT`'s `wintype`.
        wintype: i32,
        sample_rate: f64,
    },
    /// A **server buffer**, pulled over the host's client leg rather than off
    /// the local filesystem -- the one resource the host does not own and has to
    /// ask for.
    Buffer(i32),
    /// A server buffer that is **being recorded into**: its shape, and not its
    /// samples.
    ///
    /// A take allocated to record into holds nothing worth fetching -- it is
    /// silence -- and what fills the picture is the overview the server streams
    /// (`fills`, `/buffer_stream`). So the leg asks what shape it is and
    /// builds an empty summary of that length, instead of pulling ten minutes
    /// of zeros through the client leg to draw over them.
    Recording { buffer: i32, base_bucket: usize },
    /// **Samples there may be too many of to hold**: whoever loads for the
    /// host says what it found of them (`Host::settle_long`), and the element
    /// asks again, for a list over their file or for the whole of them.
    Long(crate::host::disk::long::Long),
}

impl Bulk {
    /// The local resource this wants, when it names one (a `Buffer` names
    /// none) -- what a loader maps or fetches.
    pub fn resource(&self) -> Option<&Path> {
        match self {
            Bulk::PeakCache(p) | Bulk::StftCache(p) => Some(p),
            Bulk::Peaks { path, .. } | Bulk::Samples { path, .. } | Bulk::Stft { path, .. } => {
                Some(path)
            }
            Bulk::Buffer(_) | Bulk::Recording { .. } | Bulk::Long(_) => None,
        }
    }
}

/// **What came back**, in the form the [`Bulk`] asked for. The element takes it
/// home through [`Samples::bulk`]; a loader never reaches into an element to
/// place it.
pub enum Loaded {
    /// **Raw interleaved samples**, for the element to make what it draws from
    /// -- a pyramid, or the samples themselves. It is the one form a loader can
    /// hand over without knowing the drawing, which is what the server's own
    /// buffers arrive as.
    Raw { samples: Vec<f32>, channels: usize },
    /// A peak pyramid, from a cache or summarized from raw samples. It is
    /// **shared**: the element keeps it as the samples it may be asked to read
    /// back, and the slot it claimed draws the same one -- a pyramid is a picture
    /// *and* a body, and copying it would have made those two things.
    Peaks(std::sync::Arc<crate::waveform::WaveformData>),
    /// One STFT per channel.
    Stfts(Vec<crate::spectrogram::Stft>),
    /// **Tiles of a take's spectrogram**, analyzed where they are looked at
    /// rather than from a transform held here; with none, the take and the
    /// analysis they will come of.
    Tiles(crate::spectrogram::tiles::Batch),
    /// Interleaved samples, kept whole.
    Samples(std::sync::Arc<[f32]>),
    /// **Samples the host reads where they live** -- a view over a mapped
    /// region, its pyramid already built over the mapping.
    ///
    /// It is `Peaks`' sibling and not a duplicate of it: a pyramid *is* the
    /// samples for a view that draws an overview, and this one carries the
    /// samples too, without a copy of them existing anywhere. An element that
    /// draws from samples rather than from a summary (a plot keeps its run
    /// whole) reads them out of it and owns what it read, which is the one
    /// copy the form cannot avoid.
    Shared(std::sync::Arc<crate::waveform::WaveformData>),
}
/// **Which of an element's pictures a GPU slot is**, inside the widget that
/// holds it.
///
/// A slot is addressed by the pair `(widget id, key)`: the widget says *whose*
/// picture, the key says *which of its own*. Almost every element has one and
/// answers [`SELF`](SlotKey::SELF); a view that holds several -- a multitrack's
/// boxes over several takes -- keys them by its own word for each, which for a
/// take is the server buffer it is a window onto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SlotKey(pub i64);

impl SlotKey {
    /// The element's own one picture -- what a view with a single slot answers.
    pub const SELF: SlotKey = SlotKey(-1);
}

/// The GPU slot an element claims because it cannot draw into the window's one
/// mesh: it needs a texture, a vertex buffer or a shader of its own.
///
/// **The set is closed and belongs to the frame**, which owns the device, the
/// pipelines and the one-batch-per-window rule -- an element *chooses* among
/// these and cannot invent one. Widening it is adding a pipeline to the frame,
/// which the cost rule already prices at once per window and only in the builds
/// that compiled it in. That is the same boundary as "a container is not
/// extensible", drawn where the hardware actually is.
#[derive(Debug, Clone, PartialEq)]
pub enum SlotKind {
    /// A user fragment shader run over the element's rect. The WGSL is a
    /// **parameter** of this slot, not a pipeline of its own, which is what
    /// makes a `canvas` an ordinary element rather than an exemption.
    Shader {
        /// The source the slot is created with; a later change arrives with the
        /// frame ([`SlotFrame::Shader`]) and recompiles in place.
        source: String,
    },
    /// A **vertex-buffer** slot: geometry rebuilt per frame, bounded by the
    /// render width in physical pixels -- the resolution rule the whole crate
    /// draws signals by (never finer than the screen). What the columns are
    /// decimated *from* is a peak pyramid, which is why the bucket is the
    /// slot's parameter: it is what a load has to be summarized at before the
    /// pipeline can take it.
    Geometry {
        /// The peak pyramid's level-0 bucket, in samples.
        base_bucket: usize,
    },
    /// A **texture** slot: an analysis uploaded once and sampled one texel per
    /// pixel, so the GPU cost is constant however far the axis is zoomed. The
    /// analysis parameters ride with the slot because whoever fills it has to
    /// run that analysis, and the element is the only one that knows it.
    Texture {
        window_size: usize,
        hop: usize,
        /// The window's shape, as an `FFT`'s `wintype`.
        wintype: i32,
        /// Whether the analysis is kept beside the take's peaks
        /// (`keep_analysis`).
        keep: bool,
        /// The rate to place the analysis on (`0.0` = the server's).
        sample_rate: f64,
    },
}

/// The role an element fills as one of a **container's bodies** -- the layered
/// contents of a `clip`: the samples, the events over it, the automation over
/// both.
///
/// **The set is closed and belongs to the container**, which owns the layering,
/// the axis the bodies are drawn against and the props they are built from -- an
/// element *chooses* among these and cannot invent one, exactly as it chooses a
/// [`SlotKind`] and cannot invent a pipeline. What the element says is only
/// which role it fills; where that role sits and what it is drawn through stays
/// the clip's, which is the boundary between an element and a coordinate
/// system.
///
/// The declaration order **is** the layering order, back to front: a curve set
/// on a clip that already has a take is drawn over it, which is what makes an
/// envelope over its samples one clip rather than two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BodyRole {
    /// The samples themselves -- a clip's sound, drawn as a signal.
    Take,
    /// The events over it -- the notes of a roll.
    Notes,
    /// The automation over both -- a break-point curve.
    Curve,
}

/// The **coordinate system a container placed an element on**: a clip's own
/// time axis, in the container's units.
///
/// A body is drawn and grabbed against this rather than against its own
/// rectangle, which is what lets one element be both the standalone view and
/// the clip's body: the same picture, mapped through the axis it was given.
/// `None` on [`Ctx`]/[`Input`] is an element standing on its own, which then
/// draws its own chrome and spans its own domain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeSpace {
    /// The visible window of the container's axis, in its own units -- the
    /// slice of `0..span` the element's rectangle spans.
    pub view: crate::viewport::View,
    /// The full span of that axis (a clip's `dur`): the domain a time is
    /// clamped into, whatever part of it is on screen.
    pub span: f64,
    /// The axis' **shared time selection**, or `None` when nothing is selected
    /// -- the band every linked view draws, which is the axis' state and not
    /// any one member's. An element that draws it reads it here; an element
    /// that *moves* it asks ([`Events::and_select`]).
    pub sel: Option<(f64, f64)>,
    /// Where the axis' **playhead** stands, in its units, or `None` for an
    /// axis with no transport on it.
    ///
    /// It is a **draw-time** fact: the engine sample clock is the front's, and
    /// a gesture is handed no clock, so this reads `None` in an [`Input`] and
    /// carries the position in a [`Ctx`]. Nothing a drag decides depends on
    /// where the playhead is.
    pub head: Option<f64>,
    /// Where the axis' **position cursor** stands, in its units, or `None`
    /// where nothing has placed one.
    ///
    /// The other line, and the one that is *placed*: a click that landed on
    /// nothing puts it there -- the ruler, the slack -- and nothing else moves it,
    /// not the content it is drawn over, not playing.
    /// [`head`](Self::head) is where the music is; this is where the reader is,
    /// which is where a playback starts and where a paste lands.
    pub cursor: Option<f64>,
    /// Whether this element is the container's **active edit layer** -- the one
    /// layer that acts and offers affordances
    /// ([`crate::host::layers`]).
    ///
    /// It rides here because it is exactly the same kind of fact as the axis:
    /// something the container decided and the element is told, rather than
    /// something the element can work out. An inactive layer still **draws** --
    /// it is part of the picture -- it simply draws no affordance and takes no
    /// press, so what is lit is always what a press would take.
    ///
    /// `true` for an element standing on its own (a `None` [`TimeSpace`] never
    /// reaches this field): outside a container an element is its own layer.
    pub active: bool,
    /// Whether the container hands this body **its vertical ruler**: in a
    /// pane every body is drawn over one rectangle and one gutter, and the
    /// gutter is ruled in the units of the body in hand
    /// ([`crate::host::layers::child_rules_y`]). `false` everywhere else: an
    /// element standing on its own rules itself, and a clip's body rules
    /// nothing.
    pub rules_y: bool,
    /// **Where its vertical ruler stands, when not in a strip of its own**: the
    /// rectangle of the free-standing value ruler that rules it (or its pane)
    /// and the way it faces it ([`crate::host::layout::value_ruler_of`]).
    /// `None` rules in the element's own strip, as it always did.
    pub y_ruler: Option<(Rect, super::RulerDir)>,
    /// **What of its samples the container is showing** -- where its time zero
    /// reads in the source, whether the window loops
    /// ([`SourceWindow`](super::SourceWindow)).
    ///
    /// It belongs with the axis for the same reason the axis does: it is half
    /// of the mapping between the container's time and the element's data, and
    /// an element that worked it out for itself would be re-deriving what the
    /// container already decided. The default window (from time zero, no loop,
    /// no fit) is the identity, so an element handed a bare axis draws what it
    /// always drew.
    pub window: super::SourceWindow,
}

impl TimeSpace {
    /// A bare axis: a window over a span, with no selection and no transport on
    /// it -- what a container hands a body, and what a test draws against.
    ///
    /// **Active**, because that is what a caller with nothing to say about
    /// layers means: the one-body case, and every test that draws a body to see
    /// what it looks like. A container that layers several says which is which
    /// with [`with_active`](Self::with_active).
    pub fn of(view: crate::viewport::View, span: f64) -> Self {
        Self {
            view,
            span,
            sel: None,
            head: None,
            cursor: None,
            active: true,
            rules_y: false,
            y_ruler: None,
            window: super::SourceWindow::default(),
        }
    }

    /// The same axis, over the part of the samples `window` names.
    pub fn with_window(self, window: super::SourceWindow) -> Self {
        Self { window, ..self }
    }

    /// The same axis, with this element named as the active layer or not.
    pub fn with_active(self, active: bool) -> Self {
        Self { active, ..self }
    }
}

/// What a claimed slot is fed this frame, with its resolved drawing rules.
// A frame's description, built and read in one pass: the signal case is
// nearly every slot there is, so boxing it would allocate per slot per frame
// to shrink the rare shader's.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum SlotFrame {
    /// The shader slot: where in the placement to draw, the current source
    /// (recompiled only when it changed) and the resolved uniform params.
    Shader {
        body: Rect,
        source: String,
        params: [f32; crate::canvas::PARAM_COUNT],
    },
    /// The signal slot: **the layers a signal view draws on its one body** --
    /// traces decimated per frame out of the peak pyramid the slot holds, the
    /// time-frequency texture sampled a texel per pixel, or both over each
    /// other -- into `body` at the element's vertical window.
    ///
    /// What is *not* here is as deliberate as what is: the horizontal window is
    /// the **navigation group's** and the row count is the **slot's**, so an
    /// element states neither -- it would have to know its own id for the first
    /// and what reached the card for the second. `overlay` is the one thing
    /// about the rows that is the element's: whether they stack or share one.
    Signal {
        body: Rect,
        /// **The layer stack**, back to front: what is drawn on this body and
        /// how each layer sits over the one under it. It rides here rather
        /// than being read off the element at draw time for the reason the
        /// domain does: the frame draws what the element *stated*, so the
        /// picture and the chrome around it agree.
        layers: crate::host::graphics::signal::layers::Stack,
        /// The **value domain** the traces are mapped through -- the element's
        /// `min`/`max`, [`crate::waveform::DEFAULT_DOMAIN`] when it names
        /// neither. It is the element's because the same pair decides what the
        /// mesh renderers draw, and a prop that means something in four of an
        /// element's presentations and nothing in the fifth is the divergence
        /// this closed.
        domain: (f32, f32),
        /// **What the body's vertical measures**, resolved: the domain of the
        /// layer that claimed the axis, and -- where every drawn layer sits in
        /// a box of its own -- the presentation's own, since the axis is still
        /// there to be zoomed and still has to be ruled in some unit.
        ///
        /// Resolved by the element rather than re-derived by the frame,
        /// because the element is what the gestures, the headroom and the y
        /// strip's unit already ask.
        axis: crate::host::graphics::signal::layers::Domain,
        /// The vertical window, as a normalized `(start, len)` -- of whichever
        /// quantity the stack put on the axis (amplitude, or the frequency a
        /// texture measures).
        y: (f64, f64),
        overlay: bool,
        /// **How the stacked rows are laid out**: which are folded, how tall a
        /// fold is, the floor an open row has and how far the stack is
        /// scrolled ([`crate::host::bands::Lanes`]).
        lanes: crate::host::bands::Lanes,
        /// **The loudness layer**: the measured curve, its own scale and what
        /// a span of it measures. Empty where no layer asks for one.
        loudness: crate::host::graphics::signal::loudness::LoudnessFrame,
        /// How a texture layer is coloured and scaled. Meaningless where the
        /// stack has none, and cheap enough to state anyway.
        look: TextureLook,
        /// **The span of the samples a container placed this picture over**,
        /// in the picture's own frames -- `None` for a view standing on its
        /// own, which draws at its navigation group's window.
        ///
        /// It is what makes a multitrack's box the audio editor's view of its
        /// take rather than a second picture of it: the same layers, read and
        /// zoomed to the samples as that view is, drawn at the box's own
        /// window onto the take. A placed picture draws its layers and
        /// nothing else -- the rulers, the selection and the playhead are the
        /// container's, drawn around it.
        placed: Option<crate::viewport::View>,
        /// **Whether the picture is drawn mirrored**, its first frame at the
        /// body's right: a box read backwards shows its samples in the order
        /// they sound. Only a placed picture is ever mirrored.
        mirrored: bool,
        /// **The channel of the picture each row draws**, `-1` for a row
        /// drawn empty: a box whose matrix routes its take's channels (a
        /// swap, a channel alone). `None` draws the picture's channels as
        /// they are; only a placed picture is ever routed.
        route: Option<Vec<i32>>,
        /// **Whether the picture is drawn greyed**: shown where it is not
        /// edited, its traces in the disabled text's grey
        /// ([`Theme::greyed`](clausters_gui_draw::theme::Theme::greyed)) -- a
        /// group's row drawing the samples it sums. Only a placed picture is
        /// ever greyed.
        greyed: bool,
        /// **The level the samples sound at**, where a placement changes it:
        /// a box's fades, level and gain curve, placed on the frames this
        /// picture reads ([`Gain`](crate::host::graphics::signal::gain::Gain)).
        /// The samples are drawn at it, and what a fade takes away greyed.
        gain: Option<crate::host::graphics::signal::gain::Gain>,
        /// **What a group's row sums**, which it draws in place of a picture
        /// of its own ([`SumDef`](crate::host::graphics::signal::sum::SumDef)):
        /// the frame reads the parts' slots and draws their sum.
        sum: Option<std::sync::Arc<crate::host::graphics::signal::sum::SumDef>>,
    },
}

/// **What an element hands its claimed slot to upload**, when it has something
/// new for it -- the other half of [`SlotFrame`], which says what that slot
/// *draws* once it is filled.
///
/// The two are separate because they run on different rhythms and in different
/// directions. A [`SlotFrame`] is produced per repaint out of a borrowed
/// element, and carries the frame's own reading of the world; a `SlotFill` is
/// **taken** from the element ([`Slotted::fills`]) at the front's tick, and is
/// the data itself. An element with nothing new hands back `None`, which is
/// what keeps a still picture at zero uploads.
///
/// The variants answer the two slot kinds an element can claim, and the third
/// is the rolling case: an analysis that grows forward and is pushed in
/// column by column rather than rebuilt.
pub enum SlotFill {
    /// A [`SlotKind::Geometry`] slot's whole content: the peak data the
    /// per-frame columns are decimated from, summarized at the element's own
    /// bucket.
    Geometry(std::sync::Arc<crate::waveform::WaveformData>),
    /// A [`SlotKind::Texture`] slot's whole content: one analysis per channel
    /// row, uploaded once and sampled one texel per pixel.
    Texture(Vec<crate::spectrogram::Stft>),
    /// A [`SlotKind::Texture`] slot's tiles, of a take analyzed where it is
    /// looked at: with none, a picture its first draw asks tiles for.
    Tiles {
        /// The list they are the tiles of.
        of: std::sync::Arc<crate::host::disk::List>,
        batch: crate::spectrogram::tiles::Batch,
    },
    /// The picture under this key is let go: what it drew is gone.
    Gone,
    /// A [`SlotKind::Texture`] slot's **new columns**, frame-major and oldest
    /// first: a retained time-frequency picture grows forward, so the upload is
    /// what landed since the last fill and costs one texel write per bin --
    /// where rebuilding the transform each tick made the cost follow the whole
    /// retained span.
    ///
    /// The geometry rides along because a `/gui_set` of the analysis restarts
    /// the roll upstream: a ring built against the old one is not the same
    /// picture and is rebuilt rather than pushed into.
    Columns {
        columns: Vec<f32>,
        window_size: usize,
        hop: usize,
        sample_rate: f32,
        /// The retained span in columns, which a `/gui_set` of the retention
        /// moves under a live view.
        capacity: usize,
    },
}

impl fmt::Debug for SlotFill {
    /// The payload is megabytes of analysis and says nothing a reader of a
    /// `{:?}` wants: the shape is the state, exactly as it is for the live
    /// windows a tick accumulates.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SlotFill::Geometry(data) => f
                .debug_struct("Geometry")
                .field("samples", &data.total_samples())
                .field("channels", &data.num_channels())
                .finish(),
            SlotFill::Texture(stfts) => f
                .debug_struct("Texture")
                .field("rows", &stfts.len())
                .field("frames", &stfts.first().map(|s| s.n_frames()))
                .finish(),
            SlotFill::Gone => f.write_str("Gone"),
            SlotFill::Tiles { batch, .. } => f
                .debug_struct("Tiles")
                .field("grid", &batch.grid)
                .field("tiles", &batch.tiles.len())
                .finish(),
            SlotFill::Columns {
                columns,
                window_size,
                hop,
                sample_rate,
                capacity,
            } => f
                .debug_struct("Columns")
                .field("values", &columns.len())
                .field("window_size", window_size)
                .field("hop", hop)
                .field("sample_rate", sample_rate)
                .field("capacity", capacity)
                .finish(),
        }
    }
}

/// Where an element is and what the pointer is doing to it -- the context of a
/// **gesture**, as [`Ctx`] is the context of a draw.
///
/// It carries no [`World`], and that is a boundary rather than an omission: a
/// gesture *mutates* the host tree, while the world borrows out of it (the
/// timeline groups, the queried node trees), so nothing can hold both at once.
/// An element reads the outside when it draws, and moves itself when it is
/// dragged.
#[derive(Clone, Copy)]
pub struct Input<'a> {
    /// The size roles of this placement, resolved at its scale -- the same table
    /// the renderer drew the element with, so a grab lands on the groove that
    /// was painted.
    pub metrics: &'a Metrics,
    /// The rect the element was placed in when the press landed.
    pub rect: Rect,
    /// Where this element's **shared axis** begins inside its rect -- the same
    /// group answer [`Ctx::indent`] carries, so a press lands on the pixels
    /// that were painted. `0.0` for an element on no shared axis.
    pub indent: f32,
    /// The placement's zoom (see [`Ctx::scale`]).
    pub scale: f32,
    /// The modifier keys held for this event.
    pub mods: Mods,
    /// The window in device pixels -- what a popup that must stay on screen
    /// clamps itself against.
    pub viewport: (f32, f32),
    /// The container's coordinate system (see [`Ctx::time`]), so a grab lands
    /// on the axis the element was drawn against.
    pub time: Option<TimeSpace>,
    /// **Which press in a run this one is**: `1` for a press on its own, `2`
    /// for the second of a double click, and on up while a hand keeps pressing
    /// in the same place.
    ///
    /// The machine counts it, from the clock the front hands it
    /// ([`GestureCtx::now_ms`](crate::host::gestures::GestureCtx::now_ms)), so
    /// there is one answer to "how close is close" and not one per platform. It
    /// is `1` outside a press -- a drag and a key are not clicks -- so an element
    /// that opens something on a double click tests for `>= 2` and needs no
    /// state of its own.
    pub clicks: u32,
    /// Where this element's strip stands as its window's header (see
    /// [`Ctx::header`]), so a press lands on the parts that were painted.
    pub header: Option<crate::host::strip::Slot>,
}

/// The modifier keys a gesture was made with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// A **platform-neutral key**: what the fronts (winit natively, winit-on-canvas
/// in a page) translate their key events into, so a keyboard behaves identically
/// on a desktop and in a tab.
///
/// It is the editing alphabet -- a printable character and the motions every
/// field answers to -- and the function keys a binding may name. A shortcut over
/// a *view* (`q` quantize, `r` reset) is not a key an element reads at all: it
/// is a row of the host's key table ([`crate::host::keymap`]), and what reaches
/// the element is the verb it names ([`Element::verb`]).
///
/// The modifiers ride beside it in [`KeyInput`], not in the variants, so an
/// element writes one arm per key rather than one per combination.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// A printable character to insert (already resolved from the layout).
    Char(char),
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// Enter: a newline in a multiline field, ignored in a single-line one.
    Enter,
    /// Escape: closes whatever is open over the window -- a list, a tip. Only
    /// the popup layer reads it; with nothing open it is the front's.
    Escape,
    /// Tab: **the focus ring's**. The machine consumes it before any element
    /// sees it (see [`Gestures::key`](super::super::gestures::Gestures::key)),
    /// which is what makes a window keyboard-navigable without every element
    /// agreeing to it -- except an element that keeps it
    /// ([`Element::takes_tab`]), from which Ctrl+Tab leaves.
    Tab,
    /// A function key, `F1` to `F12`: nothing edits with one, so it reaches an
    /// element only as the verb a binding gave it.
    F(u8),
}

/// A **platform-neutral MIDI note event**: what the channel-voice messages of
/// a front's live input are read into (`crate::host::midi`, once for both
/// fronts), so an element paints the same note wherever it runs.
///
/// Note-on with velocity 0 is a note-off before it gets here -- the parse is
/// done before the element, exactly as resolving a keyboard layout into a
/// [`Key::Char`] is. So is MPE: a note of a zone arrives with its `bend` in semitones, and a bend
/// that moves while it sounds arrives as a `retune` of the note held at that
/// pitch and channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MidiNote {
    /// Start it, or release the one sounding at this pitch and channel.
    pub on: bool,
    pub channel: i32,
    pub pitch: i32,
    pub velocity: i32,
    /// Semitones from `pitch`: an MPE note's bend, 0 for a plain one.
    pub bend: f32,
    /// The note held at this pitch and channel moved to `pitch + bend`,
    /// rather than a new one starting.
    pub retune: bool,
}

/// What a key arrives with: the modifiers held, and the host-wide clipboard a
/// cut/copy/paste reads and writes.
///
/// The clipboard is here rather than in the element because it is not the
/// element's: one of them serves every field, roll and view of every window
/// (the front's internal one natively, the page's swapped in around this call
/// in a browser), so a selection cut in one place pastes into another.
///
/// It is a [`Clip`](crate::host::clipboard::Clip) rather than a `String`
/// because an editor's clipboard has to carry a range of audio, and the only
/// way to keep that a string is to re-encode it. An element that deals in text
/// still reads and writes text through it -- that is one of the kinds.
pub struct KeyInput<'a> {
    pub mods: Mods,
    pub clipboard: &'a mut crate::host::clipboard::Clip,
    /// **The window's cursor**, in the axis units of the group this element is
    /// on, or `None` where it is on none (or none has been placed yet).
    ///
    /// A key gesture has no pointer to read a position out of -- which is what
    /// left a roll's paste and cut landing on a step position only step entry
    /// ever moved -- so what a block operation is anchored to is the one cursor
    /// the window has: placed by a click, and the same one the transport plays
    /// from. It is read once, where it is known, rather than looked up by every
    /// element that has an anchored key.
    pub cursor: Option<f64>,
    /// **The time range swept on that axis**, `(start, length)` in its units,
    /// or `None` with none: what a verb acts on where the element answers for
    /// a range, which the ruler sweeps and its group holds.
    pub range: Option<(f64, f64)>,
    /// **When the key came**, in the front's milliseconds: what tells the
    /// letters of one typed name from a new one ([`TypeAhead`]).
    ///
    /// [`TypeAhead`]: crate::host::type_ahead::TypeAhead
    pub now_ms: f64,
}

/// The `/gui_event` messages an element asks to be sent for it: each entry is
/// **one message's arguments**, expressed in the owner's terms.
///
/// A control reports one value ([`Events::value`]) and an edit-back reports a
/// payload. It is a list of messages rather than one because of the case that
/// is neither: a patcher's release reports one `"move"` per box it moved.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Events {
    msgs: Vec<Vec<OscType>>,
    /// **Interface events**: what the *hand* did, as against what the widget is
    /// worth. See [`Events::and_interface`].
    interface: Vec<Vec<OscType>>,
    voices: Vec<Voice>,
    select: Option<SelectRequest>,
    /// See [`Events::and_let_go_range`].
    let_go_range: bool,
    /// See [`Events::at_once`].
    at_once: bool,
    /// See [`Events::performed`].
    performed: bool,
    /// Boxed, as the carry is: an `Events` rides in every press's claim.
    popup: Option<Box<PopupRequest>>,
    command: Option<String>,
    /// See [`Events::and_carry`]. Boxed: rare, and an `Events` rides in
    /// every press's claim, which clippy holds to a size.
    carry: Option<Box<Carry>>,
    /// See [`Events::part`]: a point of two parameters writes both.
    wrote: Vec<Wrote>,
    /// See [`Events::and_on_ruler`]. Boxed, as the carry is.
    on_ruler: Option<Box<OnRuler>>,
}

/// **A part of an element that is the control of several parameters**: whose
/// it is and which of its own it is, by name (a track and a port).
pub type ControlPart = (String, String);

/// **The one value an element is the control of**, as the element stands
/// ([`Element::control`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    /// The value it shows.
    pub value: Value,
    /// Whether a hand moves it along a range, so of two values in a queue
    /// the newer is the one meant; a switch's every value is an act.
    pub continuous: bool,
}

/// **What a hand did to one part of an element** ([`Events::part`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Wrote {
    /// The part.
    pub part: ControlPart,
    /// The value it put there.
    pub value: Value,
    /// See [`Control::continuous`].
    pub continuous: bool,
}

/// **The kind of a carry of files**: paths of the platform's filesystem
/// (the disk natively, the page's storage in a tab) as its items, whether a
/// file chooser's entries or files dragged in from outside.
pub const FILES: &str = "files";

/// **What a drag carries from one element to another**, or to another place
/// of the same one: the one mechanism every such drag in the host goes
/// through.
///
/// An element starts one from its own [`drag`](Element::drag), once the hand
/// has moved far enough for the press to be no click ([`Events::and_carry`]).
/// From then on the gesture machine holds it: it offers it to the element
/// under the pointer at every move ([`Element::carry_over`]), draws its
/// [`Proxy`] beside the pointer over every element, and on the release hands
/// it to the element that took it ([`Element::carry_dropped`]), which reports
/// what the drop means to its own owner. The host moves no data: a carry is
/// words of the protocol and their items, and the act is the target owner's.
#[derive(Debug, Clone, PartialEq)]
pub struct Carry {
    /// **What it is**, a word of the protocol a target reads before taking
    /// it: `"files"` (paths of the platform's filesystem, the items an array
    /// of strings) and `"sources"` (an application's sources, the items
    /// theirs to read). `docs/gui-protocol.md` lists them.
    pub kind: String,
    /// What is carried, in the terms its kind says.
    pub items: serde_json::Value,
    /// What follows the pointer while it is carried.
    pub proxy: Proxy,
    /// The element it came from, set by the machine.
    pub from: i32,
}

impl Carry {
    /// A carry of `kind` holding `items`, shown by `proxy`.
    pub fn new(kind: &str, items: serde_json::Value, proxy: Proxy) -> Self {
        Self {
            kind: kind.to_string(),
            items,
            proxy,
            from: 0,
        }
    }

    /// How far the pointer goes, in logical pixels, before a press on what
    /// an element carries is a carry of it.
    pub const SLOP: f64 = 4.0;

    /// **Whether a press at `from` has become a carry** with the pointer at
    /// `at`: once it has gone past [`Self::SLOP`], at the window's `scale`.
    pub fn past_slop(from: (f64, f64), at: (f64, f64), scale: f32) -> bool {
        (at.0 - from.0).hypot(at.1 - from.1) > Self::SLOP * f64::from(scale)
    }

    /// **Its items as strings**, for a kind whose items are an array of
    /// them (`"files"`); empty for any other shape.
    pub fn strings(&self) -> Vec<String> {
        self.items
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// **What follows the pointer while something is carried**: the icon and the
/// name of what is carried, as the row it came from showed them, and how
/// many things it is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Proxy {
    /// The host's icon, by name; none draws the name alone.
    pub icon: Option<String>,
    /// The name of the first thing carried.
    pub label: String,
    /// How many things are carried: a count is drawn beside the name past
    /// one.
    pub count: usize,
}

/// **A list an element asks the host to open for it**: the rows, and the
/// rectangle (in window pixels) it hangs off.
///
/// The third thing an element cannot do for itself, beside a [`Voice`] and the
/// container's selection: a list opens over the whole window, clear of the
/// host's own bands and inside the far edges, and only the popup layer knows
/// where those are.
#[derive(Debug, Clone, PartialEq)]
pub struct PopupRequest {
    pub entries: Vec<crate::host::menu::Entry>,
    /// What the list hangs off: under it, or over it where there is no room.
    pub anchor: Rect,
    /// The text size the rows are drawn at -- the element's own, so the list
    /// reads as part of the control that opened it.
    pub text_size: f32,
}

/// **What an element asks the container's selection to become**: the span in
/// the axis' own units, and the value range restricting it where the element
/// swept a rectangle rather than a stripe.
pub(crate) type SelectRequest = ((f64, f64), Option<(f64, f64)>);

/// **A voice an element asks the host to sound**, beside the event it reports.
///
/// The one thing a keyboard cannot do for itself: sounding a held key is a
/// `/synth_new` on the audio server, and only the host has a leg to it. So the
/// element names the pitch and the host performs it, using the
/// [`VoiceSpec`] the same element declares: *what only the front can do, named
/// in what the element returns*.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Voice {
    pub pitch: i32,
    pub velocity: i32,
    /// Start it, or gate the one sounding at this pitch.
    pub on: bool,
}

impl Voice {
    pub fn on(pitch: i32, velocity: i32) -> Self {
        Voice {
            pitch,
            velocity,
            on: true,
        }
    }

    pub fn off(pitch: i32) -> Self {
        Voice {
            pitch,
            velocity: 0,
            on: false,
        }
    }
}

/// **What one of this element's voices is**: the server def it plays and the
/// extra `/synth_new` controls it is started with (appended after the
/// `freq`/`amp`/`gate` the host fills in).
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceSpec {
    pub def: String,
    pub args: Vec<(String, f32)>,
}

/// Whether a message is a refusal ([`refusal`]).
fn refuses(msg: &[OscType]) -> bool {
    matches!(msg.first(), Some(OscType::String(tag)) if tag == "refused")
}

/// **The arguments a refusal is**: `"refused" <verb> <why>`.
///
/// The one place the three strings are put in order. A gesture that refuses
/// emits them (`gestures::effects::refuse`, private to that module), an element that
/// refuses reports them ([`Events::refused`]), and the status bar recognizes a
/// refusal by reading exactly this shape back
/// ([`status::Line::of_event`](super::super::status::Line::of_event)) -- three
/// readers of one convention, which is a convention that has to be written
/// once.
pub fn refusal(verb: &str, why: &str) -> Vec<OscType> {
    vec![
        OscType::String("refused".into()),
        OscType::String(verb.into()),
        OscType::String(why.into()),
    ]
}

impl Events {
    /// Nothing to report -- the default.
    pub fn none() -> Self {
        Self::default()
    }

    /// **A verb performed that has nothing to report**: what it changed is the
    /// window's, and the window's status bar says the verb by its label.
    pub fn performed() -> Self {
        Self {
            performed: true,
            ..Self::default()
        }
    }

    /// Whether it is [`Self::performed`].
    pub(crate) fn is_performed(&self) -> bool {
        self.performed
    }

    /// The widget's value, the one-argument case every control uses.
    pub fn value(v: OscType) -> Self {
        Self {
            msgs: vec![vec![v]],
            ..Self::default()
        }
    }

    /// One message, its arguments in the owner's terms.
    pub fn message(args: Vec<OscType>) -> Self {
        Self {
            msgs: vec![args],
            ..Self::default()
        }
    }

    /// **A refusal**: `"refused" <verb> <why>`, which is an ordinary message on
    /// the wire and a refused line on the status bar.
    ///
    /// One constructor because the shape is one and it was being spelled out by
    /// hand in six places, each of which had to remember the order of the three
    /// strings and that the first of them is the word the bar keys on
    /// (`status::Line::of_event`). An owner reads it as an event it may ignore,
    /// and a client whose intake does not know the tag answers nothing, which
    /// is the path every other host refusal already takes.
    pub fn refused(verb: &str, why: &str) -> Self {
        Self::message(refusal(verb, why))
    }

    /// Appends another message.
    pub fn and(mut self, args: Vec<OscType>) -> Self {
        self.msgs.push(args);
        self
    }

    /// Asks for a voice beside what is reported.
    pub fn and_voice(mut self, voice: Voice) -> Self {
        self.voices.push(voice);
        self
    }

    /// **A value given whole**, as a figure typed is: a gesture of its own,
    /// neither joined to the run of steps before it nor taking the ones after
    /// it, so each is one entry of its owner's history.
    pub fn at_once(mut self) -> Self {
        self.at_once = true;
        self
    }

    /// Asks the machine to let go of the **container's time range**, for a
    /// click an element took that still lets go of it, as one on what the
    /// element leaves to the axis does.
    pub fn and_let_go_range(mut self) -> Self {
        self.let_go_range = true;
        self
    }

    /// Asks the machine to move the **container's time selection** to
    /// `(start, end)` in the axis' own units (either order).
    ///
    /// The second thing an element cannot do for itself, and the same shape as
    /// [`Voice`]: a marquee swept over a roll sets the selection *every linked
    /// view follows*, which is the navigation group's state and not the roll's
    /// -- so the element names the span and the machine writes it, repaints the
    /// linked windows and reports the `"selection"` the group already emits.
    pub fn and_select(self, start: f64, end: f64) -> Self {
        self.and_select_in(start, end, None)
    }

    /// The same, **restricted on the axis' second axis**: the value range the
    /// sweep covered, in that axis' own units, or `None` for a sweep that
    /// restricts nothing.
    ///
    /// One door with an argument rather than a second builder to remember,
    /// because the two halves of a marquee are written by one gesture and a
    /// range that could be set without a span would be a range of nothing.
    pub fn and_select_in(mut self, start: f64, end: f64, values: Option<(f64, f64)>) -> Self {
        self.select = Some(((start, end), values));
        self
    }

    /// Asks the host to open a list for this element. A pick comes back
    /// through [`Element::picked`].
    pub fn and_popup(mut self, request: PopupRequest) -> Self {
        self.popup = Some(Box::new(request));
        self
    }

    /// **Asks the host to perform the verb `name`** as a key bound to it
    /// would -- on the focused element, the window's `main` one, the window,
    /// and the window's owner, in that order. What a tool does: it names the
    /// verb and is not where it is performed.
    pub fn and_command(mut self, name: &str) -> Self {
        self.command = Some(name.to_string());
        self
    }

    /// **Starts a carry** ([`Carry`]): asked from a drag, it ends the
    /// element's hold of the press -- the element is told the button came
    /// up off it, as an abandoned press is -- and the machine carries `carry`
    /// from there.
    pub fn and_carry(mut self, carry: Carry) -> Self {
        self.carry = Some(Box::new(carry));
        self
    }

    /// **Asks something of the ruler this element shows the markers of**
    /// ([`Element::counts_by`]), which does it and tells its owner as when a
    /// hand does it on the strip.
    pub fn and_on_ruler(mut self, asked: OnRuler) -> Self {
        self.on_ruler = Some(Box::new(asked));
        self
    }

    /// **A value the hand put on one part of the element**, reported under
    /// the parameter the part shows ([`Element::parts`]).
    pub fn part(part: ControlPart, value: impl Into<Value>, continuous: bool) -> Self {
        Self {
            wrote: vec![Wrote {
                part,
                value: value.into(),
                continuous,
            }],
            ..Self::default()
        }
    }

    /// **What a target reports of a drop**: `"dropped" kind items place`,
    /// the items and the place as JSON, the place in the target's own terms
    /// (a folder's path, a second and a track).
    pub fn dropped(carry: &Carry, place: serde_json::Value) -> Self {
        Self::none().and_interface(vec![
            OscType::String("dropped".into()),
            OscType::String(carry.kind.clone()),
            OscType::String(carry.items.to_string()),
            OscType::String(place.to_string()),
        ])
    }

    /// **What the hand did**, reported beside -- or instead of -- what the widget
    /// is worth: `"press"`, `"release"`, `"click"`.
    ///
    /// A widget's value is a *control signal*, and `/gui_bind` exists to send it
    /// somewhere that is not the script -- the audio server, another widget -- so
    /// a bound widget's value never reaches the script at all. An interface
    /// event is the other thing entirely: a command button firing, which the
    /// script must hear whether or not the same widget is also driving a synth.
    ///
    /// So these take a road of their own. They are **never** forwarded by a
    /// binding, never scaled, never turned into a `/node_set`: they go to the
    /// script as a tagged `/gui_event` and nowhere else, bound or not. The two
    /// vocabularies are the two halves of what a button is, and keeping them
    /// apart is what lets one element be a synth's gate and a panel's command
    /// at the same time.
    pub fn and_interface(mut self, args: Vec<OscType>) -> Self {
        self.interface.push(args);
        self
    }

    /// Everything of `other`, after this -- a gesture that both ends one thing
    /// and starts another (a glissando: a note off, then a note on).
    pub fn chain(mut self, other: Events) -> Self {
        self.msgs.extend(other.msgs);
        self.interface.extend(other.interface);
        self.voices.extend(other.voices);
        self.select = other.select.or(self.select);
        self.let_go_range |= other.let_go_range;
        self.at_once |= other.at_once;
        self.popup = other.popup.or(self.popup);
        self.command = other.command.or(self.command);
        self.carry = other.carry.or(self.carry);
        self.wrote.extend(other.wrote);
        self.on_ruler = other.on_ruler.or(self.on_ruler);
        self
    }

    /// Whether it says that something was refused ([`Self::refused`]).
    pub fn is_refusal(&self) -> bool {
        self.msgs.iter().any(|msg| refuses(msg))
    }

    /// The refusals among what it says: what a view that reports for one of
    /// its own passes on.
    pub fn refusals(self) -> impl Iterator<Item = Vec<OscType>> {
        self.msgs.into_iter().filter(|msg| refuses(msg))
    }

    pub fn is_empty(&self) -> bool {
        self.msgs.is_empty()
            && self.wrote.is_empty()
            && self.interface.is_empty()
            && self.voices.is_empty()
            && self.select.is_none()
            && !self.let_go_range
            && self.popup.is_none()
            && self.command.is_none()
            && self.carry.is_none()
            && self.on_ruler.is_none()
    }

    /// The messages, for the gesture machine that delivers them.
    pub(crate) fn into_messages(self) -> Vec<Vec<OscType>> {
        self.msgs
    }

    /// The interface events, which the machine emits straight to the script.
    pub(crate) fn take_interface(&mut self) -> Vec<Vec<OscType>> {
        std::mem::take(&mut self.interface)
    }

    /// **The value reported, taken out of the messages**, for one that is a
    /// time and goes to its axis ([`Element::shows`]).
    pub(crate) fn take_secs(&mut self) -> Option<f64> {
        let at = self
            .msgs
            .iter()
            .position(|args| matches!(args[..], [OscType::Double(_)]))?;
        match self.msgs.remove(at)[..] {
            [OscType::Double(secs)] => Some(secs),
            _ => None,
        }
    }

    /// The voices asked for, for the machine that performs them.
    pub(crate) fn voices(&self) -> &[Voice] {
        &self.voices
    }

    /// The verb asked for, for the machine that performs it.
    pub(crate) fn take_command(&mut self) -> Option<String> {
        self.command.take()
    }

    /// What is asked of the ruler, for the machine that does it.
    pub(crate) fn take_on_ruler(&mut self) -> Option<OnRuler> {
        self.on_ruler.take().map(|asked| *asked)
    }

    /// The carry asked for, for the machine that carries it.
    pub(crate) fn take_carry(&mut self) -> Option<Carry> {
        self.carry.take().map(|carry| *carry)
    }

    /// The next of what a hand wrote on its parts, in the order it did, for
    /// the machine that reports it.
    pub(crate) fn take_wrote(&mut self) -> Option<Wrote> {
        (!self.wrote.is_empty()).then(|| self.wrote.remove(0))
    }

    /// The list asked for, for the machine that opens it.
    pub(crate) fn take_popup(&mut self) -> Option<PopupRequest> {
        self.popup.take().map(|popup| *popup)
    }

    /// Whether what it says is a gesture of its own.
    pub(crate) fn is_at_once(&self) -> bool {
        self.at_once
    }

    /// Whether the element asked for the time range to go.
    pub(crate) fn lets_go_range(&self) -> bool {
        self.let_go_range
    }

    /// The container-selection request, for the machine that performs it.
    pub(crate) fn selection(&self) -> Option<SelectRequest> {
        self.select
    }
}

/// **The shape an element answers the pointer on**, inside the rectangle it was
/// placed in.
///
/// A placement is always a rectangle, and for most elements that *is* the
/// shape: a field, a plot, a lane fill their cell. The exceptions are the ones
/// drawn smaller or rounder than what the layout gave them -- a knob's dial, a
/// slider's groove, a checkbox with a word beside it in a stretched row -- and
/// each of those was acting on presses landing on blank space the layout had
/// left around them, because the routing tested containment in the cell.
///
/// So the element **declares** its shape and the gesture machine applies it
/// (`gestures::element::press`), once, for every element there is. Declaring is
/// what keeps it general: the guard is not three lines each leaf must remember
/// to write, and a leaf that says nothing keeps the rectangle it always had.
/// The slop is added by the machine, so a small target is grabbable without
/// each element deciding how much air it deserves.
///
/// **Slop grows a target, never a region.** The shapes below are things to
/// *hit* -- a dial, a box, a groove -- and a few pixels of air around one is a
/// kindness. [`HitArea::Region`] is the other kind: an area whose edge is a
/// **boundary between two owners**, where the same air makes the two overlap
/// and a gesture change meaning a few pixels before the drawing says it does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HitArea {
    /// The rectangle itself -- the default, and what anything filling its cell
    /// answers.
    Rect(Rect),
    /// A disc: a knob's dial.
    Disc { cx: f32, cy: f32, r: f32 },
    /// The ellipse inscribed in a box.
    Ellipse(Rect),
    /// A rectangle taken **exactly**, with no slop: an area big enough that
    /// nobody hunts for its edge, and whose edge is where one owner stops and
    /// another begins -- a patcher's drawn panel, with the workspace's paper
    /// around it.
    Region(Rect),
}

impl HitArea {
    /// Whether `(x, y)` is on the shape, with `slop` of air around it -- except
    /// for a [`HitArea::Region`], which is taken at its edge.
    pub fn hit(&self, x: f64, y: f64, slop: f32) -> bool {
        match *self {
            HitArea::Rect(r) => r.grown(slop).contains(x, y),
            HitArea::Disc { cx, cy, r } => {
                shape::in_disc(x, y, cx as f64, cy as f64, (r + slop) as f64)
            }
            HitArea::Ellipse(r) => shape::in_ellipse(x, y, r.grown(slop)),
            HitArea::Region(r) => r.contains(x, y),
        }
    }
}

/// **The tip of one place of an element** ([`Element::tip_at`]): what it
/// says, and the rectangle it is the tip of, in the window's pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct PointTip {
    pub text: String,
    pub anchor: Rect,
}

/// **What a rectangle swept over an element caught** ([`Element::select_in`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Swept {
    /// Whether the element's own selected set changed, which is whether the
    /// window has anything new to draw.
    pub changed: bool,
    /// The band the rectangle covered on the element's **own second axis**, in
    /// that axis' unit -- a roll's semitones -- or `None` where it has none, or
    /// where the sweep crossed none of it.
    ///
    /// The container writes it as `sel_min`/`sel_max`, so a roll's marquee
    /// reports its pitch band by the same road a waveform's reports its
    /// amplitudes. The element answers rather than the machine because the unit
    /// is the element's: a pitch axis is discrete and takes the semitones the
    /// sweep *passed over*, exactly as the time axis takes the samples it did.
    pub band: Option<(f64, f64)>,
}

/// What an element did with a press it was offered.
// one a press, handed back and read at once: never held, nor in a list
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Claim {
    /// Not this element's: hand the press back to the chain, exactly as a
    /// lane's empty space or a patcher's bare canvas does.
    Decline,
    /// **Reported, and handed back**: the press did something here (it let a
    /// selection go) and nothing of it is dragged, so what follows is the
    /// chain's, as after a [`Decline`](Self::Decline) -- the drag of a page
    /// pans it, whatever the press selected.
    Pass(Events),
    /// Consumed. The window is redrawn, whatever else the claim asks for, and
    /// the press is **held**: motion reaches [`Element::drag`] and the button
    /// coming up reaches [`Element::release`], however long that takes.
    Take(Take),
}

/// A taken press: what to report for it, and the one thing the element cannot
/// do for itself.
///
/// It is deliberately not a taxonomy of drags. The *kind* of drag -- absolute
/// (a position in a rect becomes a fraction), offset from the press (a travel
/// against the value the press found) or snapshotted (a press-time origin plus
/// an axis) -- is the element's own business, because the element holds the
/// state. What is left is what only the front and the machine can do.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Take {
    /// What to report on `/gui_event` for the press itself.
    pub events: Events,
    /// Ask the machine to keep **ticking** this drag while the cursor is held
    /// past the edge of the axis the element sits on, panning that axis under
    /// it -- what a note dragged off the right of a lane needs, since a held
    /// cursor produces no motion events and the view has to keep moving anyway.
    ///
    /// It is the machine's rather than the element's because the axis is the
    /// *group's*: panning it repaints every linked window and re-reports the
    /// view, none of which an element can reach. What the element gets back is
    /// an ordinary [`drag`](Element::drag) per tick, against a window that has
    /// moved -- which is why the drag must read its axis from
    /// [`Input::time`] each step rather than snapshotting it.
    pub edge_scroll: bool,
    /// With [`edge_scroll`](Self::edge_scroll), the same over the **stack of
    /// rows** the element shows ([`Element::stack_seen`]): held past the top or
    /// the foot, the rows scroll under the drag. For a drag that goes from row
    /// to row; one that stays in its own leaves them where they are.
    pub edge_rows: bool,
    /// Ask the machine to run a **marquee** from this press: the rectangle is
    /// drawn by the frame and what it caught is asked of this element
    /// ([`Element::select_in`]), step by step, until the button comes up.
    ///
    /// It is what an element on a **plane** says instead of sweeping for
    /// itself, and the reason it is a claim rather than a plan step is that
    /// only the element knows where its bare canvas is -- the paper beside a
    /// patcher's graph belongs to the workspace, and a container-level step
    /// there would sweep over nothing. On a **timeline** the container says it
    /// instead ([`GestureStep::Select`](super::GestureStep::Select)), because
    /// there the sweep also sets the axis' own span, which is the group's and
    /// not the element's.
    pub marquee: bool,
    /// **The clip lamps a hand put out with this press**, which every other
    /// element over the same buses puts out too
    /// ([`Element::lamps_out`]): a track's lamp in its header and on its
    /// strip in the mixer are one over, seen once.
    pub lamps_out: Option<Metered>,
}

/// **The buses a meter reads**: `channels` adjacent ones from `bus`, at
/// `rate`, which says of which of the two tables they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metered {
    pub rate: crate::host::widget::Rate,
    pub bus: i32,
    pub channels: usize,
}

impl Claim {
    /// Consumed, with nothing to report.
    pub fn take() -> Self {
        Claim::Take(Take::default())
    }

    /// Consumed, reporting the widget's value.
    pub fn value(v: OscType) -> Self {
        Claim::Take(Take {
            events: Events::value(v),
            ..Take::default()
        })
    }

    /// Consumed, reporting these events.
    pub fn events(events: Events) -> Self {
        Claim::Take(Take {
            events,
            ..Take::default()
        })
    }

    /// ...and let the machine sweep a marquee from this press (see
    /// [`Take::marquee`]).
    pub fn marquee(self) -> Self {
        match self {
            Claim::Take(t) => Claim::Take(Take { marquee: true, ..t }),
            other => other,
        }
    }

    /// ...and keep the axis scrolling while the drag is held past its edge.
    pub fn edge_scrolling(self) -> Self {
        match self {
            Claim::Take(t) => Claim::Take(Take {
                edge_scroll: true,
                ..t
            }),
            decline => decline,
        }
    }
}

/// **What a view holds that an action can act on**, as the hand left it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holding {
    /// What it holds one by one: notes, boxes, a span of samples.
    pub things: bool,
    /// The time range over its axis: what a copy, a cut and a delete act on
    /// with nothing held one by one. An element says here whether they do,
    /// and the host whether there is a range.
    pub area: bool,
    /// A track in hand, which a delete removes.
    pub track: bool,
}

impl Holding {
    /// A view that holds things and nothing else, or none.
    pub fn things(things: bool) -> Self {
        Self {
            things,
            ..Self::default()
        }
    }

    /// Whether there is something in it for action `name`.
    pub fn serves(self, name: &str) -> bool {
        let name = name.split(':').next().unwrap_or(name);
        self.things
            || (self.area && matches!(name, "copy" | "cut" | "delete"))
            || (self.track && name == "delete")
    }
}

/// **What a control holds**, which the status bar says with its name
/// while the pointer is over it: nothing (a button), a switch, a number or
/// the option chosen ([`Element::held`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Held<'a> {
    Nothing,
    Switch(bool),
    Number(f64),
    /// A gain, said as the level in decibels it is.
    Level(f32),
    /// How far something is moved, said with its sign.
    Change(f64),
    /// A number as its control writes it: a time, in its ruler's unit.
    Written(&'a str),
    Option(&'a str),
}

/// **A stack of rows seen through a rectangle** ([`Element::stack_seen`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StackSeen {
    /// The rectangle the rows are seen through.
    pub body: Rect,
    /// The rows' height, and how much of it the rectangle shows.
    pub span: crate::host::scroll::Span,
    /// How far down the rows it stands.
    pub at: f32,
}

/// A leaf the renderer draws without knowing what it is.
///
/// Object-safe and single-threaded on purpose (see the module docs).
/// [`clone_box`](Element::clone_box) is the one multitrack of ceremony: the widget
/// tree is `Clone` (a def is rebuilt by replacement, and the frame copies out
/// of it), so a boxed element has to be too.
///
/// Every method but [`set`](Element::set), [`draw`](Element::draw),
/// [`kept`](Element::kept) and `clone_box` has a default, so the smallest
/// element is those.
pub trait Element: fmt::Debug {
    /// Applies one `/gui_set` key/value, returning whether the key was this
    /// element's. A key it does not know must return `false` -- the host logs
    /// the unknown prop rather than silently dropping it.
    fn set(&mut self, key: &str, v: &Value) -> bool;

    /// **Scrolls a stack of rows to `px`** from its top -- what a wheel over a
    /// stacked view taller than its body does, the reader's own state and no
    /// edit of anything. `false` for an element with no such stack.
    fn set_lane_scroll(&mut self, _px: f32, _m: &Metrics) -> bool {
        false
    }

    /// **How far down its channels a view of a take stands**, in pixels: one
    /// place for every view of the take on one axis, so a waveform over its
    /// spectrogram shows the same channels in both
    /// ([`Host::share_channels`](crate::host::Host)). `None` for an element
    /// whose rows are no channels.
    fn channel_scroll(&self) -> Option<f32> {
        None
    }

    /// **The stack of rows [`set_lane_scroll`](Element::set_lane_scroll)
    /// scrolls**, as the bar the host draws over it needs it: the rectangle
    /// the rows are seen through, how tall they are against how much of them
    /// that shows, and how far down they are seen, in the window's pixels.
    /// `None`, the default, for an element with no such stack.
    fn stack_seen(&self, _rect: Rect, _indent: f32, _m: &Metrics) -> Option<StackSeen> {
        None
    }

    /// **Every row it stacks taller by `factor`**, or shorter: the vertical
    /// zoom of an element whose vertical is its rows. `false`, the default,
    /// for one whose vertical is a window over a value
    /// ([`EditorProps::y_view`](super::EditorProps::y_view)), which the host
    /// zooms itself.
    fn zoom_rows(&mut self, _factor: f32, _m: &Metrics) -> bool {
        false
    }

    /// **What a step of the vertical zoom is about**, up the picture as it is
    /// seen (`0` its bottom, `1` its top): its middle, the default, which is
    /// the zero of an amplitude.
    fn zoom_about(&self) -> f64 {
        0.5
    }

    /// **How wide a picture of this element was last drawn**, in physical
    /// pixels, noted where the frame is collected -- what decides the level
    /// a take's summary is asked at (`fetch::summary_level`), since that is
    /// the one number only a drawing knows. `0` for one never drawn, and for an
    /// element that draws no take.
    fn drawn_width(&self) -> f32 {
        0.0
    }

    /// Notes a picture of this element drawn `px` wide (see
    /// [`Self::drawn_width`]). Takes `&self`: the frame reads the tree.
    fn note_width(&self, _px: f32) {}

    /// **Where what a hand holds is drawn**: the rects outside which a
    /// drag's step changes nothing of the element (the boxes carried, the
    /// columns of the notes moved, the column a note moves up a page in),
    /// in the window's pixels at `ctx`. The frame asks every element after
    /// each frame and keeps the answer with its picture, and a step draws
    /// again where they were and where they are, rather than all of the
    /// element. While held the element is not drawn again for the pointer
    /// it reads either, so the rects hold whatever the step changes: what
    /// the pointer lights, a guide, a label that follows. Empty, the
    /// default, for an element that holds nothing or whose drag reaches
    /// past what it holds (a slur to another note, a track's whole row):
    /// the element is then drawn again whole, which is always correct.
    fn in_hand(&self, _ctx: &Ctx) -> Vec<Rect> {
        Vec::new()
    }

    /// **Whether a set of prop `key` only adds to the end of what is drawn**
    /// (a take or a curve being written): the frame that follows draws where
    /// the element says it was added ([`Self::grown`]) and leaves the rest of
    /// the picture as it is. `false` by default: a set repaints.
    ///
    /// For what is told several times a second while something is recorded,
    /// where a whole picture each time would take from the recording: the
    /// prop sizes nothing, and each set of it says only what is new.
    fn grows(&self, _key: &str) -> bool {
        false
    }

    /// **Where what was added since the last picture is drawn**, in the
    /// window's pixels at `ctx`: none where it is off the screen, and `None`
    /// for an element that cannot say, which is drawn again whole.
    fn grown(&self, _ctx: &Ctx) -> Option<Vec<Rect>> {
        None
    }

    /// What was added is in the picture now ([`Self::grown`]).
    fn grown_drawn(&mut self) {}

    /// **Where a change of what it reads and does not own is drawn**: given
    /// what its picture was drawn reading ([`Read`]: the pointer, its time
    /// axis' selection and position cursor) and `ctx` as they are now, the
    /// rects of the window outside which the change draws nothing of it (the
    /// columns a selection's edge and a cursor moved through, the tab the
    /// pointer lights). The frame asks it of each element on a group whose
    /// marks changed and of each one under a pointer that moved, and draws
    /// those rects rather than all of the element. Empty where the change
    /// draws nothing of it: a reading the status bar says, a ruler that draws
    /// neither mark. `None`, the default, for an element that cannot say,
    /// or that draws something else from them (a measure of the selection):
    /// it is then drawn again whole, which is always correct.
    /// [`graphics::selection::moved_columns`](crate::host::graphics::selection::moved_columns)
    /// is the answer of a view that draws the two marks as every one does.
    fn reached(&self, _ctx: &Ctx, _was: &Read) -> Option<Vec<Rect>> {
        None
    }

    /// **The part of its rect a scroll of its time axis moves**, and how near
    /// either end of it the picture is pinned to the rect rather than to the
    /// axis ([`Scrolls`]): what lets a view that follows the playing cursor
    /// be drawn by moving its picture and drawing the strips the move
    /// uncovered, rather than drawing the window whole on every tick. `None`,
    /// the default, for an element on an axis that cannot say: a scroll of
    /// its group then draws the window whole.
    ///
    /// What the body holds must be **a function of where it is on the axis**
    /// and of the zoom, and of nothing that moves with the view: a label kept
    /// in sight at the body's edge is pinned, and the margin says how far in
    /// such a thing may reach.
    fn scrolls(&self, _ctx: &Ctx) -> Option<Scrolls> {
        None
    }

    /// **The view whose vertical this element rules**, by widget id, and the
    /// way it faces it: a free-standing value ruler's answer, `None` (the
    /// default) for everything else.
    ///
    /// It is what lets the ruler stand anywhere the layout puts it. The frame
    /// draws the view's value ticks into the ruler's rectangle instead of a
    /// strip of the view's own, from the view's own rows, so a tick and the
    /// sample it names agree to the pixel; and a press or a wheel on the ruler
    /// is the view's vertical gesture, as it is on the view's own strip.
    fn rules_y(&self) -> Option<(i32, super::RulerDir)> {
        None
    }

    /// **The view this element is the overview of**, by id: the frame draws
    /// everything on that view's time axis into its rectangle
    /// ([`draw_whole`](Element::draw_whole)) with the window on it over it,
    /// and a hand on it moves that window
    /// ([`crate::host::layout::overview_at`]).
    fn overviews(&self) -> Option<i32> {
        None
    }

    /// **Everything it holds, in small**: `strip` spans its time axis from 0
    /// to `total`, in the axis' units, and its whole height is this
    /// element's. Drawn from what the element holds already, asking for
    /// nothing. Nothing by default.
    fn draw_whole(&self, _d: &mut Draw, _strip: Rect, _total: f64) {}

    /// **The widget whose time axis this element writes its times by**, by id:
    /// a time field's answer, `None` (the default) for everything else.
    ///
    /// The host hands it what that axis counts in ([`Self::count_in`]), so the
    /// unit, the tempo and the bars are stated once, on the ruler, and a field
    /// anywhere follows them.
    fn counts_by(&self) -> Option<i32> {
        None
    }

    /// **Told what the axis it names counts in** ([`Self::counts_by`]); whether
    /// it writes its times another way from here on.
    fn count_in(&mut self, _count: &super::TimeCount) -> bool {
        false
    }

    /// **What of its ruler's axis this element shows**, for one that shows a
    /// time the axis holds rather than one of its own (the `shows` prop):
    /// the play cursor, an edge of the selection, or what is in force there.
    /// The host tells it where they stand ([`stand`](Self::stand)), and a
    /// time a hand puts in it goes to the axis, as the ruler's own gesture
    /// does, and never to the element's owner as a value.
    fn shows(&self) -> Option<Shown> {
        None
    }

    /// **The markers this element lists**, for one that shows its ruler's
    /// ([`Shows::Markers`]), as it holds them: the host tells it the ruler's
    /// ([`list`](Self::list)) when they are others.
    fn lists(&self) -> Option<&[super::Marker]> {
        None
    }

    /// **Told the markers of its ruler**, before a frame they moved in.
    fn list(&mut self, _markers: &[super::Marker]) {}

    /// **Told where the marks of its ruler's axis stand** ([`Marks`]), before
    /// each frame. Answers whether the picture of it moved: what it draws on
    /// the live layer is drawn with every frame and answers `false`.
    fn stand(&mut self, _marks: &Marks) -> bool {
        false
    }

    /// Draws into the window's one mesh, inside `ctx.rect`. `d` carries the
    /// resolved theme and the size table of the placement, so an element names
    /// roles and never literals, the way every built-in does; `ctx` carries the
    /// placement and the [`World`] -- the bus values, the sample clock, the
    /// pointer -- that the frame reads and no widget owns.
    fn draw(&self, d: &mut Draw, ctx: &Ctx);

    /// How big this element wants to be, per axis -- `None` meaning elastic.
    /// Pure over the metrics, the element's own *presentation* props and the
    /// placement's `scale`, never over its data: a size that reads the data
    /// turns a `/gui_set` into a relayout. Elastic on both axes by default.
    fn natural(&self, _m: &Metrics, _scale: f32) -> Natural {
        (None, None)
    }

    /// **Whether it is one line, whatever its strip is tall**: a field holds a
    /// line of text, so in a row taller than it, or in a cell of a grid, it
    /// keeps its natural height (or the `h` it was given) and stands where its
    /// `anchor` puts it. Everything else fills the strip it is in.
    fn one_line(&self) -> bool {
        false
    }

    /// How big this element wants to be **when a container is being fitted to
    /// its content** -- a container carrying `hug`, which is the only caller.
    ///
    /// The one place a size may read what the element draws, and the reason the
    /// method is separate from [`natural`](Element::natural): the ordinary pass
    /// must stay data-free, or a `/gui_set` would relayout the window on every
    /// message, while a container that hugs has asked for exactly that. What
    /// may be read is fixed by *where it is resolved*, not by what it is
    /// called: a prop that settles at a mutation point (a label's text, a
    /// menu's options) may size; a **value** -- a number being turned, a field
    /// being typed into, a scope's samples -- may not, or the widget would
    /// resize under the gesture writing it.
    ///
    /// Defaults to the natural size, which is the right answer for every
    /// element whose content is a value or a signal.
    fn hug(&self, m: &Metrics, scale: f32) -> Natural {
        self.natural(m, scale)
    }

    /// The smallest extent at which this element still says what it is -- what
    /// it keeps when the strip holding it cannot give everyone what they want.
    ///
    /// [`natural`](Element::natural) is the wanted size and this is its floor,
    /// so the two answer the same question from either end and the layout has
    /// a range instead of a single number. A strip short of room takes the
    /// difference back ([`super::super::layout`]), proportionally to what each
    /// child offered, and an element that offers nothing keeps what it asked
    /// for -- being squeezed is a thing a widget **consents** to, one part at a
    /// time, not something the container does to it.
    ///
    /// What is given up is the element's own answer and the reason the door
    /// exists: a labelled control drops its **label strip** and keeps its body,
    /// which is the same order `graphics::controls::label_height` already stops
    /// drawing in, so the reservation and the drawing cannot disagree. A
    /// control with nothing to drop floors at its natural size and says so by
    /// returning it.
    ///
    /// Pure over the metrics and the scale, exactly like `natural` -- a floor
    /// that read the data would relayout on a `/gui_set` just as surely.
    /// Elastic on both axes by default: an element that never declared a
    /// wanted size has nothing to floor.
    fn floor(&self, m: &Metrics, scale: f32) -> Natural {
        self.natural(m, scale)
    }

    /// This element's current value, for `/gui_event` and `/gui_query`.
    fn value(&self) -> Option<OscType> {
        None
    }

    /// **The caption this element draws when it is a lone symbol**, and its
    /// `text_size`: a character a window brought the outline of, alone. A
    /// container gives every lone symbol it holds **one** fit -- the factor
    /// at which the widest of them fits its box -- so a fixed grid of symbols
    /// shrinks them together and keeps their sizes against each other
    /// ([`Ctx::text_fit`]). `None` for everything else, the default.
    fn lone_symbol(&self) -> Option<(String, crate::host::widget::TextSize)> {
        None
    }

    /// Extra `/gui_query` fields, beside the value -- an element's own state a
    /// script may want to read back.
    fn info(&self) -> Vec<(String, Value)> {
        Vec::new()
    }

    /// **What of its state is kept when its window goes**: the names of the
    /// props a hand changes and a later run should find as it left them,
    /// among what its query reports ([`Element::info`], and `value`) and its
    /// `/gui_set` takes, so keeping and restoring are the two doors that
    /// already exist. Kept only for a widget its window names (`remember`,
    /// [`crate::host::widget::kept`]). **Required**, so an element added
    /// later says what it keeps, or that it keeps nothing (`&[]`): no store
    /// names a field.
    fn kept(&self) -> &'static [&'static str];

    /// **The prop that is this element's value**: what a hand writes on it,
    /// its owner states and a bus may drive (a fader's `value`, a choice's
    /// `index`, a curve's `points`). `None`, the default, for an element
    /// that is the control of nothing, and for one that is the control of
    /// several ([`Element::parts`]).
    fn value_prop(&self) -> Option<&'static str> {
        None
    }

    /// **Whether a set of `key` states what it is the control of**: its
    /// value's prop, and whatever else writes it.
    fn states(&self, key: &str) -> bool {
        self.value_prop() == Some(key)
    }

    /// **What this element is the control of**, as it stands: its
    /// [`value_prop`](Element::value_prop), as a parameter. The host keeps its
    /// layers (`host::parameters`) and tells the element what to show
    /// ([`Element::show`]); the element decides nothing of who wrote it.
    fn control(&self) -> Option<Control> {
        None
    }

    /// **The declared parameter each of its parts shows**, for an element that
    /// is the control of several: a part by its name and the parameter's id.
    fn parts(&self) -> Vec<(ControlPart, i32)> {
        Vec::new()
    }

    /// **What `part` is called and what it holds**, in the words the status
    /// bar says a control in ([`control_said`](super::super::status::control_said)):
    /// the line a hand on it leaves. `None` leaves none.
    fn part_said(&self, _part: &ControlPart) -> Option<String> {
        None
    }

    /// **A bus drives what `part` shows from now on**, or none does: what the
    /// element reads, and draws on its live layer.
    fn drive(&mut self, _part: Option<&ControlPart>, _bus: Option<i32>) {}

    /// **What its parameter `part` shows now**, as a value its own
    /// [`control`](Element::control) or [`bus_value`](Element::bus_value) gave.
    fn show(&mut self, _part: Option<&ControlPart>, value: &Value) {
        if let Some(key) = self.value_prop() {
            self.set(key, value);
        }
    }

    /// **The value a reading of the bus that drives `part` stands for**: the
    /// number itself, or the state or the option nearest it.
    fn bus_value(&self, _part: Option<&ControlPart>, read: f32) -> Value {
        Value::from(read)
    }

    /// **What a hand made of its view, carried across a redefine**: the
    /// state the host writes and the wire never states, such as a reader's
    /// zoom of its rows or its scroll, taken from the element this widget
    /// was before its owner composed the window again (a panel shown or
    /// hidden, a row added). The window on the axis and the selection are
    /// carried by the reconcile itself, through [`EditorProps`](super::EditorProps); this is for
    /// what an element keeps of its own. It is of the document it was made
    /// on: a window that shows another one carries none of it. Nothing, the
    /// default.
    fn carry_view(&mut self, _from: &dyn Element) {}

    /// **What a hand made of it that is the window's, whatever document it
    /// shows**, carried across every redefine: the width of a column. Nothing,
    /// the default.
    fn carry_window(&mut self, _from: &dyn Element) {}

    /// What this element reads from outside itself.
    fn needs(&self) -> Needs {
        Needs::default()
    }

    /// Whether this element draws an overlay that **follows the pointer** -- a
    /// cursor readout over stored data. `false` by default.
    ///
    /// The window asks because it decides what a mouse move costs: a picture
    /// with a readout needs a frame per move, where a fully static one has no
    /// other frame source and a live one is being repainted anyway.
    fn hover_readout(&self) -> bool {
        false
    }

    /// **The part of itself this element lights under the pointer at
    /// `at`** (a list's row, a choice's option), for an element whose hover
    /// is finer than the whole widget. The host repaints when it
    /// changes, as it does when the widget under the pointer does, so the
    /// part lit is always the one under the pointer; `None` (the default) is
    /// an element lit whole or not at all.
    ///
    /// The element answers from the same reading its drawing lights by, so
    /// the two cannot disagree.
    fn lit_part(&self, _at: (f64, f64), _input: &Input) -> Option<usize> {
        None
    }

    /// **The def one of this element's voices plays**, or `None` (the default)
    /// for an element that asks for no voices.
    ///
    /// Declared separately from the [`Voice`] requests themselves because the
    /// two answer different questions: *what to play* is a prop a script sets
    /// and changes mid-hold, while *play it now* is a gesture's. The host reads
    /// this when it performs a request, so a `/gui_set` of the def takes effect
    /// on the next key rather than on the next frame.
    fn voice(&self) -> Option<VoiceSpec> {
        None
    }

    /// **The concrete element behind the trait object**, for the few callers
    /// that own it -- `None` by default, which is every element that has no
    /// reason to be reached concretely.
    ///
    /// It exists for the built-ins whose *tests* assert on their own model, and
    /// for a program that registered an element and wants its own type back.
    /// Nothing in the passes uses it: a pass that needs an answer gets a door,
    /// which is the whole point of the seam.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }

    /// The run this element is holding for the hand, if any -- what the frame
    /// draws **over** the picture while an edit is in flight.
    fn pending_edit(&self) -> Option<&PendingEdit> {
        None
    }

    /// Holds a run (or lets go of one), returning whether this element is the
    /// kind that can. `None` clears it, which is what an acknowledgement does
    /// once the owner has answered.
    ///
    /// The value it holds is deliberately **not** written into the samples:
    /// the host owns no data, and a pending value that entered the summary
    /// would make the overview disagree with the samples until the edit landed
    /// -- besides costing a re-summarize per motion event.
    fn set_pending_edit(&mut self, _pending: Option<PendingEdit>) -> bool {
        false
    }

    /// **The owner answered everything this element told it**: what a hand left
    /// and the element kept drawing over what was stated meanwhile
    /// ([`crate::host::held::Hold`], [`PendingEdit`]) is let go of, and what
    /// the owner states from here on is how things are. It changes nothing
    /// that is drawn: the corrections come after it.
    fn answered(&mut self) {
        self.set_pending_edit(None);
    }

    /// **The drag table this element wants** when the wire declares none, or
    /// `None` (the default) to take the generic one -- the press goes to the
    /// element and every modifier with it.
    ///
    /// An element that is placed on a **container's axis** usually wants
    /// otherwise: a navigable view lets a plain drag sweep the container's
    /// selection and Shift pan its window, because those gestures are the
    /// axis's and not the picture's.
    fn gesture_map(&self) -> Option<GestureMap> {
        None
    }

    /// **What this element draws as a clip's body**, into the clip's rectangle
    /// and against the clip's own local axis (`dur` is the clip's span).
    ///
    /// The whole of what "a clip is a container" comes to: the element says what it
    /// is, the container says where it is, and neither knows about the lane,
    /// the group's window or the clip's offset on it. It is a separate draw
    /// from [`draw`](Element::draw) because a body carries **no chrome** -- no
    /// ruler, no gutter, no navigation of its own -- so the two are different
    /// pictures of the same data. The default draws nothing.
    fn draw_body(&self, _d: &mut Draw, _rect: Rect, _time: &TimeSpace) {}

    /// **The content extent this element drives**, in the plane's own units, or
    /// `None` for the element that drives none -- which is every one but a
    /// patcher, whose graph the host lays out.
    ///
    /// It is the two-dimensional twin of [`content_span`](OnAxis::content_span)
    /// and the deliberate opposite of [`natural`](Element::natural): a natural
    /// size is pure over the metrics and the presentation props and must never
    /// follow the data, because it resolves on the layout's main axis; this
    /// *is* the data, and it sizes the workspace a plane scrolls over -- where a
    /// content extent is the one thing a container cannot compute for a child
    /// it does not interpret.
    fn content_size(&self) -> Option<(f32, f32)> {
        None
    }

    /// Places this element inside a layered container; no wire prop is added.
    fn set_body(&mut self) {}

    /// The [`BodyRole`] this element fills when a container holds it as one of
    /// its bodies, or `None` (the default) for an element that is only ever
    /// itself.
    ///
    /// It is how a container **recognizes** one of its bodies, which used to be
    /// a match on the leaf's variant in every pass that layered, routed a
    /// `/gui_set`, drew or hit-tested one. The container asks the element what
    /// role it fills and learns nothing else about it -- so an element family
    /// can fill a clip's curve without the clip knowing what a curve is.
    fn body_role(&self) -> Option<BodyRole> {
        None
    }

    /// Whether the wheel **falls through** this element to whatever is behind
    /// it. True for something that only puts marks on its rect and has no
    /// navigation of its own (a label): in a window with one navigation group,
    /// its pixels are that axis with something written on them. False -- the
    /// default -- for anything drawing a picture it owns,
    /// since turning the wheel over a goniometer must not zoom the waterfall
    /// underneath it.
    fn is_bare_surface(&self) -> bool {
        false
    }

    /// **The shape this element answers the pointer on**, inside its
    /// placement -- the rectangle by default, which is what anything filling
    /// its cell wants.
    ///
    /// It is declared rather than tested here because the machine applies it
    /// before the press is offered at all (adding the hit slop), so an element
    /// drawn smaller or rounder than its cell gets the filter for free and a
    /// press outside its shape falls back to the chain, exactly as a decline
    /// does. What this is *not* is the finer question of which part of itself
    /// was hit -- that stays in [`press`](Element::press), where the element has
    /// its own geometry.
    fn hit_area(&self, input: &Input) -> HitArea {
        // a strip drawn as the window's header is the element's too
        HitArea::Rect((input.header).map_or(input.rect, |h| h.rect.union(input.rect)))
    }

    /// Whether the pointer at `at` is on this element's **own samples** -- the
    /// things it holds and can be asked to change (a curve's break-points and
    /// the segments between them, a note's rectangle), and never the rectangle
    /// it shares with the container that layered it.
    ///
    /// It is the question a container asks to decide **which of its layers a
    /// press belongs to** ([`layers::under_pointer`](crate::host::layers::under_pointer)),
    /// which is why the distinction is exactly that one: the pixels an element
    /// draws nothing on are the container's, and that is what leaves a clip's
    /// background to the clip's own move. An element standing on its own is
    /// never asked.
    ///
    /// **A layer that cannot be edited answers `false`**, the same answer as
    /// empty space: pointing at samples this editor may not write is not a
    /// request to edit it, so the press falls through to the container instead
    /// of being consumed by a refusal. The refusal itself stays in
    /// [`press`](Element::press), for the layer a script activated deliberately.
    ///
    /// The default is `false`: an element is a picture inside its container
    /// until it says otherwise, which is what an unported leaf should be.
    fn layer_hit(&self, _at: (f64, f64), _input: &Input) -> bool {
        false
    }

    /// The press landed on this element at `at`, in the window's pixels.
    /// Declining hands it back to the chain.
    ///
    /// **Which part of itself was hit is the element's own business**, here,
    /// where it has both the point and its own geometry -- a caret, a
    /// break-point, a patcher's port. The host's hit-test answers *which
    /// widget*, which is rect containment over the placements and is generic;
    /// putting a part on this trait would make the host route by a type it
    /// cannot interpret.
    ///
    /// A [`Claim::Take`] **holds the press**: everything that follows is this
    /// element's until the button comes up.
    fn press(&mut self, _at: (f64, f64), _input: &Input) -> Claim {
        Claim::Decline
    }

    /// **What a rectangle swept over this element caught** -- the marquee's one
    /// question, asked of whatever holds contents.
    ///
    /// `from`/`to` are the two corners in **window pixels**, the coordinates a
    /// press and a drag already arrive in, so an element maps them with the
    /// geometry it drew with. The set it keeps is replaced by what the
    /// rectangle covers, which is why a **zero-size** rectangle is the same
    /// question as "let go of everything": a press is a marquee that has not
    /// moved yet, and that is how one rule gives every view the same answer to
    /// a click on its empty space.
    ///
    /// This exists because the marquee was written three times -- the patcher's
    /// boxes, the roll's notes and the lane's clips -- and the three disagreed
    /// about the modifier, about whether a press clears, and about what
    /// counted as inside. The gesture is the machine's now, and the only part
    /// an element can answer is this one.
    ///
    /// The default catches nothing, which is right for every element that has
    /// no set of its own.
    fn select_in(&mut self, _from: (f64, f64), _to: (f64, f64), _input: &Input) -> Swept {
        Swept::default()
    }

    /// **The band a time range swept from `from` to `to` covers** on this
    /// element's own second axis, asked of a range ([`GestureStep::Range`])
    /// that selects nothing drawn in it: a multitrack's rows, which are the
    /// lanes the range is over. `None` by default, where the range is over
    /// the whole of what is drawn.
    ///
    /// [`GestureStep::Range`]: super::GestureStep::Range
    fn range_band(&self, _from: (f64, f64), _to: (f64, f64), _input: &Input) -> Option<(f64, f64)> {
        None
    }

    /// The cursor moved while this element held the press. It mutates *itself*
    /// -- the drag's state is the element's, because the element is the only
    /// thing that knows what its drag means -- and reports what changed.
    fn drag(&mut self, _at: (f64, f64), _input: &Input) -> Events {
        Events::none()
    }

    /// The button came up. What the drag *delivers* -- the edit-back an owner
    /// applies, a momentary control's zero -- as against what it showed along
    /// the way.
    ///
    /// `inside` is whether the pointer was still **on this element** when it
    /// came up, by the same declared shape and slop the press was filtered
    /// through ([`hit_area`](Element::hit_area)). It is the machine's answer
    /// rather than the element's because it is the machine that owns the hit
    /// test, and it is the whole of what separates a **click** from a press the
    /// hand slid off and abandoned -- the cancellation every desktop convention
    /// gives a command button. An element with nothing composed over its
    /// release ignores it, which is most of them.
    fn release(&mut self, _at: (f64, f64), _inside: bool, _input: &Input) -> Events {
        Events::none()
    }

    /// **Whether it takes `carry` with the pointer at `at`**, asked at every
    /// move while something is carried over it ([`Carry`]). It keeps where
    /// it would put it, to draw that place itself -- a track's row, the box
    /// where a source would land -- until [`carry_gone`](Element::carry_gone).
    /// `false`, the default, leaves the pointer refusing.
    fn carry_over(&mut self, _carry: &Carry, _at: (f64, f64), _input: &Input) -> bool {
        false
    }

    /// **The carry left it**, dropped or not: what it drew of the place goes.
    fn carry_gone(&mut self) {}

    /// **`carry` was let go over it at `at`**, where
    /// [`carry_over`](Element::carry_over) said it takes it: what the drop
    /// means, reported to its owner ([`Events::dropped`]) or asked in its
    /// own conversation.
    fn carry_dropped(&mut self, _carry: &Carry, _at: (f64, f64), _input: &Input) -> Events {
        Events::none()
    }

    /// **The pointer's shape at `at`**: what a [`press`](Element::press)
    /// there would start, said before the hand presses -- the I-beam over
    /// text a press puts a caret in, a resize arrow over the edge a drag
    /// pulls. It is asked of the same parts the press tells apart, with the
    /// same [`Input`], and the press itself is not run.
    ///
    /// `None` is "a press here is not mine": the press would decline, so the
    /// question goes on to the container's plan exactly as the press would
    /// (a sweep's I-beam over a waveform, a pan's hand). That is the default,
    /// as declining is the press's, so **an element that writes
    /// [`press`](Element::press) writes this too**: one that means a click by
    /// it answers [`Pointer::Default`](crate::host::pointer::Pointer::Default),
    /// which stops the question there.
    fn pointer(&self, _at: (f64, f64), _input: &Input) -> Option<crate::host::pointer::Pointer> {
        None
    }

    /// **The scroll bars it shows**, laid out in `input`: the host's one bar
    /// ([`ScrollBar`](crate::host::graphics::controls::ScrollBar)) for each
    /// view it scrolls itself. The host answers the pointer over any of them
    /// (the arrow, as over every bar) before it asks
    /// [`pointer`](Element::pointer), so an element never answers it itself.
    fn bars(&self, _input: &Input) -> Vec<crate::host::graphics::controls::ScrollBar> {
        Vec::new()
    }

    /// **The pointer while this element holds the press**, asked at every
    /// step of the drag: `None` keeps the one the press began with, which is
    /// what a selection that keeps its I-beam wherever the hand goes needs.
    /// An element whose drag changes what it is doing says so here -- a box
    /// taken and now carried.
    fn held_pointer(&self, _input: &Input) -> Option<crate::host::pointer::Pointer> {
        None
    }

    /// **The tip of what is under the pointer at `at`**, where a part of
    /// this element says more than its widget's one `tip` -- a roll naming
    /// the note under the pointer. The tip layer shows it with the timer it
    /// already has, anchored on the rectangle given; `None` leaves the
    /// widget's own tip, if it has one.
    fn tip_at(&self, _at: (f64, f64), _input: &Input) -> Option<PointTip> {
        None
    }

    /// Whether this element takes the **keyboard focus** -- whether it is a stop
    /// on the window's tab ring, and whether a press on it moves the focus
    /// there. `false` by default: an element that answers no key has no reason
    /// to be a stop, and a ring full of them is a ring nobody can use.
    fn accepts_focus(&self) -> bool {
        false
    }

    /// **How tall it is at width `w`**, for an element whose height follows
    /// its width (a wrapped label's lines): what a column fitted to its
    /// content asks once it knows how wide it is. `None` for one whose
    /// height its width does not change.
    fn height_for(&self, _w: f32, _m: &Metrics, _scale: f32) -> Option<f32> {
        None
    }

    /// Whether it is the **default action** of the dialog it stands in (a
    /// button's `default`), which takes the keyboard as the dialog comes up
    /// when no field does.
    fn is_default(&self) -> bool {
        false
    }

    /// **The chord that presses it while the dialog it stands in is up** (a
    /// button's `chord`): a dialog's own keys, which the window's key table
    /// does not reach while it is up.
    fn chord(&self) -> Option<&crate::host::keymap::Chord> {
        None
    }

    /// **Whether Enter here submits the form it stands in**: a single-line
    /// field, where Enter has nothing of its own to do, so in a dialog it
    /// presses the dialog's default button, as a form submits on Enter. A
    /// multiline field or code keeps Enter for a new line. `false` by
    /// default.
    fn submits(&self) -> bool {
        false
    }

    /// Whether a **press** moves the focus here, for an element that takes it.
    /// `false` keeps the element a stop on the tab ring while a hand that
    /// reaches it leaves the keys where they were. `form` is whether it stands
    /// in the dialog that is up: a control whose keys are its press again (a
    /// button, a checkbox) keeps them in a form and nowhere else, or the space
    /// bar would press it again where it is the window's.
    fn press_takes_focus(&self, _form: bool) -> bool {
        true
    }

    /// **Whether a press turns it**, as a fader and a dial are turned: with the
    /// focus a press left there, which nothing shows, `Home` and `End` are the
    /// window's and not its two ends. A dialog's, and one the keyboard
    /// reached, keep them.
    fn turns(&self) -> bool {
        false
    }

    /// **Whether a copy and a paste are the window's**, where it offers them,
    /// with the focus a press left here: nothing of it is selected and nothing
    /// shows the focus, so what a hand means is what it selected behind.
    fn leaves_clipboard(&self) -> bool {
        self.turns()
    }

    /// **The focus left this element**: what it was in the middle of is
    /// settled, and whatever that comes to is reported like a key's answer.
    ///
    /// Nothing by default -- a field has delivered every keystroke already. It
    /// is for an element that holds an edit *until it is done*: a number
    /// typed into a number box is set when the hand goes elsewhere, as it is
    /// on Enter, since a press on a tool is how most edits end and the
    /// element is not the one that saw it. (A name typed in place is given
    /// by the host when the focus goes, with no `blur` of its owner's.)
    fn blur(&mut self) -> Events {
        Events::none()
    }

    /// **The keyboard brought the focus here**: a Tab, or a dialog coming
    /// up with this as its first field. A single-line field selects what it
    /// holds, so the first key replaces it, as every platform's field does;
    /// a press places its caret instead, and a focus given back or set by a
    /// script moves nothing. Nothing by default.
    fn focused_by_keys(&mut self) {}

    /// **Whether Enter gives the keys back to the window**, once what was typed
    /// is set: a number's is, so a figure or a letter pressed next is a tool's
    /// or a verb's and not typed over the value just given. In a dialog the
    /// keys stay, which is the form's.
    fn gives_the_keys_back(&self) -> bool {
        false
    }

    /// **The name typed in place over this element**, while one is open
    /// ([`InPlace`]): a field over a label the element draws, which the
    /// element opens, draws where the label stands (and does not draw the
    /// label under it), and closes when it is given or given up. Everything
    /// else -- the keys, the window's verbs and actions, the pointer, the
    /// focus going -- is the host's to drive, so the element forwards
    /// nothing. `None` by default, and while none is open.
    ///
    /// [`InPlace`]: super::in_place::InPlaceField
    fn in_place(&self) -> Option<&dyn super::in_place::InPlaceField> {
        None
    }

    /// The name typed in place, to edit ([`Element::in_place`]).
    fn in_place_mut(&mut self) -> Option<&mut dyn super::in_place::InPlaceField> {
        None
    }

    /// **The name typed in place, given**: Enter or Tab, or with `leaving` a
    /// press elsewhere or the focus going. The element closes it, or keeps
    /// it open where it refuses the name, and answers what to report.
    fn in_place_given(&mut self, _leaving: bool) -> Events {
        Events::none()
    }

    /// **Whether giving what is typed in place now moves what this element
    /// drew**, so that a press on it that gives the name first would land on
    /// something else than what it was made on: the press then only gives it.
    /// Not by default, and the press goes on.
    fn in_place_moves(&self) -> bool {
        false
    }

    /// **The name typed in place, given up** (Escape): the element closes
    /// it, the label as it was.
    fn in_place_left(&mut self) -> Events {
        Events::none()
    }

    /// **The name typed in place, edited**: what to report of it, which is
    /// nothing until it is given -- a refusal said of it taken back, at most.
    fn in_place_edited(&mut self) -> Events {
        Events::none()
    }

    /// Whether a move of the focus onto or off this element is **reported**
    /// (`/gui_event <id> "focus" <1|0>`). `true` by default.
    ///
    /// A light control answers `false`. Its event stream is its value, read by
    /// a callback of one argument, and it was not a stop on the ring before
    /// every control became one: a notification of two arguments arriving in
    /// that stream would be an argument no such callback was written for. The
    /// control still takes the focus and still draws the ring -- it only says
    /// nothing about it.
    fn reports_focus(&self) -> bool {
        true
    }

    /// **The keyboard's press**: Space or Enter while this element holds the
    /// focus, when [`key`](Element::key) had no arm for it. `Some` is consumed.
    ///
    /// It is separate from `key` because it is the one key gesture that needs
    /// the element's **placement** -- a chooser opens its list under itself --
    /// and because what it means is one thing everywhere: do what a click on
    /// this control does.
    fn activate(&mut self, _input: &Input) -> Option<Events> {
        None
    }

    /// **Whether this element keeps Tab for itself** while it has the
    /// keyboard: code, where Tab and Shift+Tab indent and unindent. The
    /// focus ring then moves on Ctrl+Tab and Ctrl+Shift+Tab instead. `false`
    /// by default: Tab is the ring's.
    fn takes_tab(&self) -> bool {
        false
    }

    /// **Whether Escape is this element's** now, ahead of the dialog it
    /// stands in: something in it is given up first, as a name being typed
    /// over an entry. `false` by default: Escape is the dialog's.
    fn takes_escape(&self) -> bool {
        false
    }

    /// Whether this element, while focused, is **taking typed text** -- as
    /// against reading keys as commands (a roll's arrows, a list's letters).
    ///
    /// It is the one thing a *shell* has to know about the focus, and only the
    /// browser one uses it: a `<canvas>` hosts no input method, so a dead key
    /// or an IME reaches it as `"Dead"` and the composed character never
    /// exists. The shell answers that by giving the keyboard to a hidden
    /// editable element while this is true, which is the only place composition
    /// can happen -- and by handing it back when it is false, so every gesture,
    /// shortcut and ring walk stays exactly where it was.
    ///
    /// `false` by default, and true for an element whose keys are *characters
    /// it stores*. An element that merely `accepts_focus` is not one: what
    /// separates them is whether an accented letter would mean anything to it.
    fn takes_text(&self) -> bool {
        false
    }

    /// A key while this element holds the focus, with the modifiers and the
    /// host-wide clipboard in [`KeyInput`]. `Some` is **consumed** -- the window
    /// repaints and whatever came back is reported -- and `None` hands the key
    /// on to the host's key table, which is what a key an element has no arm
    /// for must do.
    ///
    /// It is the whole keyboard an element gets, and it never sees
    /// [`Key::Tab`]: moving the focus is the window's, not the focused
    /// element's.
    fn key(&mut self, _key: &Key, _input: &mut KeyInput) -> Option<Events> {
        None
    }

    /// **Draws this element as the control of an action**, whose state as its
    /// owner reads it now is `state` (`None` when the action has no reading):
    /// what a tool draws pressed or not, available or not. The element's own
    /// [`draw`](Element::draw) unless it is such a control.
    fn draw_action(&self, draw: &mut Draw, ctx: &Ctx, _state: Option<&ActionState>) {
        self.draw(draw, ctx);
    }

    /// **The state of action `verb` when this element holds the focus**:
    /// `Some` when the element answers that verb itself -- a text field's
    /// copy, its paste, an undo it has no history for -- which is then read
    /// before any document's, and `None` to leave it to whatever is behind.
    /// `target` is what the reading addresses.
    fn action_state(
        &self,
        _verb: &ActionVerb,
        _target: ActionTarget,
        _clipboard: &crate::host::clipboard::Clip,
    ) -> Option<ActionState> {
        None
    }

    /// **Whether this element holds a selection** an action can act on --
    /// the notes of a roll, the clips of a multitrack -- as the hand left it,
    /// before its owner hears of it. `None` for an element whose selection,
    /// if any, is a span of its navigation group, which is read there.
    fn holds_selection(&self) -> Option<Holding> {
        None
    }

    /// A **verb** of the host's key table, offered to this element because it
    /// holds the focus or is under the pointer: `Some` is consumed, exactly as
    /// for [`key`](Element::key), and `None` declines, so the verb goes on to
    /// the element under the pointer, the window, and finally the window's
    /// owner.
    ///
    /// An element performs verbs and never names the key that asks for one --
    /// which key that is, is the table's (`crate::host::keymap`). A verb that
    /// finds nothing to act on and is the element's to refuse says so with
    /// [`Events::refused`].
    fn verb(&mut self, _verb: Verb, _input: &mut KeyInput) -> Option<Events> {
        None
    }

    /// **Its stacked rows fitted to the height it was last drawn in**: what
    /// Zoom to Fit asks, beside the time, of a view whose rows are its
    /// vertical (a multitrack's tracks). `false` for one with no such rows,
    /// or not drawn yet.
    fn fit_rows(&mut self) -> bool {
        false
    }

    /// **The window of its vertical that shows what it holds**, as a start
    /// and a length of the whole range: what Zoom to Fit goes to on a view
    /// whose range is far wider than its contents (a roll's keys). `None`
    /// for one whose whole range is what there is to see.
    fn fitted_y(&self) -> Option<(f64, f64)> {
        None
    }

    /// **What the point under the pointer is, said**: a short line the
    /// status band shows beside its history while the pointer is over the
    /// element (a roll's note, its pitch, velocity and channel), or `None`.
    /// Asked of the element the pointer is over each frame the band is drawn.
    fn reading(&self, _ctx: &Ctx) -> Option<String> {
        None
    }

    /// **What a control holds, and its own label**, which the status band
    /// says while the pointer is over it, in the words a line of it says the
    /// control in when a hand moves it (the status bar's `control_said`), the
    /// widget's tip naming it before the label. `None` for what is no
    /// control; asked where [`Element::reading`] says nothing.
    fn held(&self) -> Option<(Option<&str>, Held<'_>)> {
        None
    }

    /// **What the element says of itself on its window's status bar**,
    /// while it holds the keys or is the window's `main`: sections of the
    /// bar as a window's `status_items` are, each with the key a reader
    /// hides it by (a code view's line and column). Asked each frame the
    /// bar is drawn; none by default.
    fn status_items(&self) -> Vec<super::Section> {
        Vec::new()
    }

    /// **The transport this element is read against started to roll**: a
    /// play, or one resumed. What it kept of the pass before goes, which is a
    /// meter's clip lamps. Not told of a loop that turns back, which is one
    /// pass.
    fn pass_began(&mut self) {}

    /// **A hand put out the clip lamps over `metered`** in some element of a
    /// window that reads the same buses ([`Take::lamps_out`]). Answers
    /// whether one of this element's went out.
    fn lamps_out(&mut self, _metered: Metered) -> bool {
        false
    }

    /// **What the hand marked, when it changed since the element last said
    /// so** -- for an element whose owner follows its selection (a roll asked
    /// to tell its marks): the reports to send, one per kind of thing marked
    /// (a multitrack's boxes and its tracks), none when nothing changed. The
    /// machine asks at the end of every gesture and every key, so a click, a
    /// marquee, a key and a verb are told alike; a mark set from outside
    /// (`/gui_set selected`) is the owner's own and is not told back.
    fn take_marks(&mut self) -> Vec<Vec<OscType>> {
        Vec::new()
    }

    /// **Whether a set of `key` states again the things the marks are of.** A
    /// thing a hand made stays marked as its owner names it, and the marks
    /// told before that named it in no way the owner knows, so they are told
    /// again after the set ([`Self::take_marks`]).
    fn names_marks(&self, _key: &str) -> bool {
        false
    }

    /// **A command of this element's own**, by name: what an entry of its
    /// [`context_menu`](Element::context_menu) or a menu entry naming a word
    /// the host's table does not hold asks of it. `Some` is consumed and
    /// reported as a verb's is; `None` declines, and the name goes on as a
    /// verb would -- to the window, and to the window's owner.
    ///
    /// A name is a word and what it names (`show:12:1`), so an entry carries
    /// its subject and nothing has to remember where the menu was opened.
    fn command(&mut self, _name: &str, _input: &mut KeyInput) -> Option<Events> {
        None
    }

    /// **This element's own context menu** at `at`, in window pixels: what the
    /// secondary button opens over it where the widget carries no `context` of
    /// its own. The entries' verbs come back through
    /// [`command`](Element::command), or as the host's verbs where they name
    /// one. `None` for an element with nothing to offer there.
    ///
    /// **An element that selects what the menu is over says so**, in the
    /// events beside the entries, as it does for a press: whoever follows its
    /// selection acts on what is seen selected.
    fn context_menu(
        &mut self,
        _at: (f64, f64),
        _input: &Input,
    ) -> Option<(Vec<crate::host::menu::Entry>, Events)> {
        None
    }

    /// **Whether this element carries a strip of tools along its top** (the
    /// documentation's way back and where the page is, the post window's
    /// clear and autoscroll), which its window may take as its header
    /// ([`crate::host::header`]): drawn then in the slot [`Ctx::header`]
    /// names rather than in its own rect.
    fn strip(&self) -> bool {
        false
    }

    /// **The tools of its strip** ([`strip`](Element::strip)), as they stand
    /// now: what is drawn, what a press finds and what its panel's menu lists.
    /// Each one's verb is performed by [`command`](Element::command), or is
    /// its owner's.
    fn strip_tools(&self) -> Vec<crate::host::strip::Tool<'_>> {
        Vec::new()
    }

    /// **The verb this element performs when it is used**, for a tool: a
    /// `button` with a `verb`. A press on it leaves the keyboard focus where
    /// it was, since what a tool acts on is what the focus is on.
    fn tool_verb(&self) -> Option<&str> {
        None
    }

    /// **The text this element has selected**, when it holds text and a hand
    /// selected some: what becomes the primary selection a middle click pastes,
    /// and what its edit menu's Cut, Copy and Delete act on. `None` by default.
    fn selected_text(&self) -> Option<String> {
        None
    }

    /// **The middle button pasting `text` at `at`** -- the primary selection,
    /// put where the pointer is rather than where a caret was. `Some` is
    /// consumed and reported like a key; `None` declines, which is what an
    /// element that takes no text does.
    fn paste_at(&mut self, _at: (f64, f64), _input: &Input, _text: &str) -> Option<Events> {
        None
    }

    /// A **live MIDI note** for an element that declared [`Needs::midi`].
    ///
    /// `playhead` is where the axis' transport stands, in the element's own
    /// units, or `None` when it is stopped -- the one fact the element cannot
    /// read for itself (the engine clock is the front's) and the whole
    /// difference between *recording* a note at the playhead and *entering* one
    /// on a step cursor the element keeps itself.
    ///
    /// Whatever comes back is delivered exactly as a drag's is, so a painted
    /// note reports the same payload an edited one does.
    fn midi(&mut self, _note: MidiNote, _playhead: Option<f64>) -> Option<Events> {
        None
    }

    /// **One tick**: advance whatever this element keeps of the outside -- a
    /// rolling history, a triggered window, an analysis state.
    ///
    /// It runs at the front's steady tick rate and **not** per repaint, which
    /// is the whole reason it is a method of its own: a scope scrolls at a rate
    /// the reader can read, whatever the window's repaint rate happens to be.
    /// Everything it produces is the element's own state, so the draw that
    /// follows only ever *draws* it.
    ///
    /// **It answers whether what the element shows changed**, which is what
    /// decides a frame: a tick that read the same level, or nothing at all,
    /// is a picture already on screen, and a window full of meters over a
    /// silent bus draws nothing. An element that cannot tell answers `true`.
    fn tick(&mut self, _live: &Live) -> bool {
        false
    }

    /// The wheel turned over this element: `delta` in the front's scroll units,
    /// `None` to let it fall through to whatever is behind. Only reached when
    /// [`is_bare_surface`](Element::is_bare_surface) is false -- a bare surface
    /// never sees the wheel, because its pixels belong to the axis under them.
    fn wheel(&mut self, _at: (f64, f64), _delta: (f64, f64), _input: &Input) -> Option<Events> {
        None
    }

    /// What this element draws **over** the window's pictures: into the
    /// overlay mesh, the second pass, after the heavy views. Nothing by
    /// default.
    ///
    /// It is for what reads over a picture rather than into it and still
    /// belongs to the element -- a stored plot's hover readout. It stays inside
    /// the element's own placement and is cut to its container's clip; what
    /// opens *outside* a placement is the popup layer's
    /// ([`Events::and_popup`]).
    fn draw_over(&self, _d: &mut Draw, _ctx: &Ctx) {}

    /// **What this element shows in the popup layer of its own accord**,
    /// placed at `rect` at `scale`: a list its own keys walk and a note
    /// ([`Own`](super::own::Own)): a code editor's completions and
    /// the parameters of the call being typed. Asked at every frame, so what
    /// the element holds is what shows; nothing by default.
    fn own_popups(&self, _rect: Rect, _scale: f32, _m: &Metrics) -> Option<super::own::Own> {
        None
    }

    /// **Whether something of [`own_popups`](Element::own_popups) opened**
    /// since it was last asked (its list, a note, a card): asked by the host
    /// after a prop is applied, since an owner's answer is what shows one.
    /// The last floating thing opened wins, so the others go. `false` by
    /// default.
    fn take_opened(&mut self) -> bool {
        false
    }

    /// **Another floating thing opened** over the host's windows (a menu, a
    /// chooser's list, another element's list), and the last one opened
    /// wins: what this element floats of its own accord goes. Answers
    /// whether it had something up; nothing by default.
    fn close_own_popups(&mut self) -> bool {
        false
    }

    /// Whether this element is told where the pointer **rests** on it
    /// ([`rest`](Element::rest)): a code editor, which asks what the name
    /// there is. `false` by default.
    fn takes_rests(&self) -> bool {
        false
    }

    /// **The pointer rested at `at`** on this element, or (with `None`)
    /// moved on after it had: what the element makes of it, reported as a
    /// key's answer is.
    fn rest(&mut self, _at: Option<(f64, f64)>, _input: &Input) -> Option<Events> {
        None
    }

    /// **A press on row `row` of the list [`own_popups`](Element::own_popups)
    /// shows**: what picking it does, reported as a key's answer is.
    fn pick_own(&mut self, _row: usize) -> Option<Events> {
        None
    }

    /// **The list [`own_popups`](Element::own_popups) shows, scrolled by a
    /// hand to `scroll`** (its bar, the wheel over it): kept, and handed back
    /// as [`OwnList::scroll`](super::own::OwnList::scroll), so it stays where
    /// the hand put it. Answers whether it moved.
    fn scroll_own(&mut self, _scroll: f32) -> bool {
        false
    }

    /// What this element draws **from what moves**: the line a clock sweeps,
    /// the bar a level fills, a reading that is set many times a second. Into
    /// the window's live mesh, over its pictures and under the host's own
    /// bands and lists. Nothing by default.
    ///
    /// The frame keeps a window's picture and calls this alone when only the
    /// clock or a fed value moved, with the placement it was last laid out in
    /// -- so whatever is drawn here costs its own triangles on a tick, and the
    /// toolbar, the page and the boxes beside it cost nothing. An element
    /// that draws all of its moving parts here says so
    /// ([`Needs::live`]); the picture it leaves in [`draw`](Element::draw) is
    /// what it looks like with nothing moving.
    fn draw_live(&self, _d: &mut Draw, _ctx: &Ctx) {}

    /// **Where a time stands on the element's own drawing**, `secs` seconds
    /// from its start, placed in `rect`: an element that draws a cursor on no
    /// shared time axis (an engraved page) answers it, so that a cursor put
    /// there is brought into view. `None`, the default, where it has none.
    fn time_place(&self, _rect: Rect, _secs: f64) -> Option<Rect> {
        None
    }

    /// Whether a `set` of prop `key` changes only what
    /// [`draw_live`](Element::draw_live) draws -- and so asks for the live
    /// layers alone rather than for the window's picture. `false` by default:
    /// a set repaints.
    ///
    /// For a reading written many times a second (a clock's text): a prop
    /// that sizes nothing and that `draw` does not read.
    fn live_prop(&self, _key: &str) -> bool {
        false
    }

    /// **Every prop of a set is in**: what one of them leaves out of place by
    /// another is put right here, once and in no order of theirs (a value past
    /// a bound that moved). Answers whether what it is the control of moved.
    /// `false` by default, where no prop bounds another.
    fn set_whole(&mut self) -> bool {
        false
    }

    /// **Whether `key` goes before the rest of a set it comes in**: what another
    /// key of the same set is read by, the names of a list beside the list.
    /// `false` by default, since the keys of a set are in no order.
    fn leads(&self, _key: &str) -> bool {
        false
    }

    /// **Whether a set of `key` writes into this element** rather than
    /// setting one of its props: a post window's `out` appends a line, and
    /// its `clear` empties it. Such a key reaches [`set`](Element::set) and
    /// is never kept in the widget's document, so a query does not report
    /// the last text written and a redefinition does not write it again.
    /// `false` by default: a set is a prop.
    fn writes(&self, _key: &str) -> bool {
        false
    }

    /// **A directory this element wants listed**, asked once: the element
    /// clears its ask as it answers. `None` (the default) for one that shows
    /// no directory. The front lists it and hands the answer back through
    /// [`listed`](Element::listed) with the ask's ticket
    /// ([`crate::host::files`]).
    fn wants_listing(&mut self) -> Option<crate::host::files::Ask> {
        None
    }

    /// **What this element shows of the storage may have changed** behind it:
    /// its window came to the front, or its owner says so. One that shows a
    /// directory lists it again; the default shows none.
    fn relist(&mut self) {}

    /// The answer to the ask `ticket` -- the listing, or why it could not be
    /// read. Answers whether the element took it; one that has asked again
    /// since does not, whichever directory either ask named.
    fn listed(
        &mut self,
        _ticket: u64,
        _listing: Result<crate::host::files::Listing, String>,
    ) -> bool {
        false
    }

    /// **The change of the storage this element asks for**, once: the
    /// element clears it as it asks. `None` (the default) for one that
    /// changes nothing. The front carries it out and hands the end back
    /// through [`changed`](Element::changed) ([`crate::host::files`]).
    fn wants_change(&mut self) -> Option<crate::host::files::ChangeAsk> {
        None
    }

    /// **The end of the change `ask`**: carried out, or why it was not.
    /// `None` (the default) when the element did not ask it, or asked
    /// another since; else what it reports after `"changed"`, its selection
    /// where the change moved it.
    fn changed(
        &mut self,
        _ask: &crate::host::files::ChangeAsk,
        _done: Result<(), &str>,
    ) -> Option<Vec<Vec<OscType>>> {
        None
    }

    /// **Where its focus ring goes**, in `rect` (its placement): the box
    /// and its corner the ring rounds, grown by the band. `None` (the
    /// default) is the whole placement with the medium corner; a checkbox
    /// or a switch answers its box, which is what the keys point at.
    fn focus_area(&self, _rect: Rect, _m: &Metrics) -> Option<(Rect, f32)> {
        None
    }

    /// **The files this element wants read**, each asked once: the element
    /// clears an ask as it makes it. Empty (the default) for one that reads
    /// none. The front reads each -- off the disk natively, from the page's
    /// storage in a tab -- and hands the bytes back through
    /// [`read`](Element::read) with the ask's ticket ([`crate::host::files`]).
    fn wants_files(&mut self) -> Vec<crate::host::files::Ask> {
        Vec::new()
    }

    /// The answer to the read `ticket` -- the file's bytes, or why it could
    /// not be read. Answers whether the element took it, and so has
    /// something new to draw.
    fn read(&mut self, _ticket: u64, _bytes: Result<Vec<u8>, String>) -> bool {
        false
    }

    /// **A row of the list this element opened was picked**: `path` is the
    /// row's position, from the first list down ([`Events::and_popup`]).
    ///
    /// An element that opens a list does not hold it. The list is the host's
    /// -- placed, drawn, scrolled and walked by the popup layer
    /// ([`crate::host::popup`]) -- and what comes back to the element is the
    /// one thing only it can answer: what the pick means.
    fn picked(&mut self, _path: &[usize], _input: &Input) -> Events {
        Events::none()
    }

    /// Clones this element into a fresh box (the tree is `Clone`).
    fn clone_box(&self) -> Box<dyn Element>;

    /// **What this element holds as samples**, or `None` (the default) for one
    /// that holds none -- which is most of them.
    ///
    /// The first **facet**, and the reason there are facets at all: the
    /// questions a picture of samples answers -- what shape they are, which
    /// buffer they came from, what a span of them is worth, how a write lands
    /// on them, what the view is asking for next -- are eighteen, and they mean
    /// nothing to a knob. Asked through a door, an element implements what it
    /// *is* instead of declining eighteen times, and the family the audio
    /// editor grows adds to [`Samples`] rather than to everyone's interface.
    ///
    /// It is a facet and not a downcast for the same reason every other door
    /// here is: the caller is a pass, and *which element is this* is not the
    /// question it is asking.
    fn samples(&self) -> Option<&dyn Samples> {
        None
    }

    /// [`samples`](Element::samples), mutably -- the half a write, a reload and
    /// a view's own request go through.
    fn samples_mut(&mut self) -> Option<&mut dyn Samples> {
        None
    }

    /// **The view of samples a slot of this element draws**, by the
    /// [`SlotKey`] it was described under -- where a read asked for that
    /// picture lands: the span a zoom went past its summary into, the finer
    /// grid under it.
    ///
    /// An element with one picture answers [`SlotKey::SELF`] with its own
    /// [`samples`](Element::samples), which is the default. One that holds
    /// several -- a multitrack's boxes, each the audio editor's view of its
    /// take -- answers each by its key, so each is read and zoomed as that
    /// view is.
    fn picture(&self, key: SlotKey) -> Option<&dyn Samples> {
        (key == SlotKey::SELF).then(|| self.samples()).flatten()
    }

    /// [`picture`](Element::picture), mutably -- the half a read lands
    /// through.
    fn picture_mut(&mut self, key: SlotKey) -> Option<&mut dyn Samples> {
        if key == SlotKey::SELF {
            self.samples_mut()
        } else {
            None
        }
    }

    /// **The keys of the pictures this element draws**: its own alone by
    /// default, and one per view for an element that holds several.
    fn picture_keys(&self) -> Vec<SlotKey> {
        vec![SlotKey::SELF]
    }

    /// **The GPU slot picture `key` draws into** -- what a read for that
    /// picture is shaped by, such as the analysis its columns are asked
    /// at. This element's own for [`SlotKey::SELF`], the default.
    fn picture_slot(&self, key: SlotKey) -> Option<SlotKind> {
        (key == SlotKey::SELF).then(|| self.needs().slot).flatten()
    }

    /// **The measured axis of this element's own**, or `None` (the default).
    ///
    /// The second facet: an axis in hertz needs no history behind it (every bin
    /// is there every frame) and no navigation group (nothing else in a window
    /// measures in hertz along x), so it is one normalized window the element
    /// carries alone -- and four questions nothing else in the catalog answers.
    fn measured(&self) -> Option<&dyn Measured> {
        None
    }

    /// [`measured`](Element::measured), mutably.
    fn measured_mut(&mut self) -> Option<&mut dyn Measured> {
        None
    }

    /// **What this element is on a shared time axis**, or `None` (the default)
    /// for one that is on none -- a knob, a label, a menu, every control there
    /// is.
    ///
    /// The third facet, and the one the editor views are made of: how far the
    /// content reaches, which band it reserves left of the axis, how many rows
    /// it stacks, the navigation chrome it carries and is written through. It
    /// is eleven questions that mean nothing at all to a widget that is not
    /// placed on an axis, which is most of the catalog.
    fn on_axis(&self) -> Option<&dyn OnAxis> {
        None
    }

    /// [`on_axis`](Element::on_axis), mutably -- a navigation gesture pans the
    /// group and writes the member's window through here.
    fn on_axis_mut(&mut self) -> Option<&mut dyn OnAxis> {
        None
    }

    /// **What the frame's GPU pass has to do for this element**, or `None`
    /// (the default) for one whose picture is triangles in the shared mesh.
    ///
    /// The fourth facet. A slot is a texture the frame uploads and samples, and
    /// an element that has one has to say what it wants, hand over what it has
    /// and be told when the card let go of it. Every other element draws
    /// through [`draw`](Element::draw) and answers none of this.
    fn slotted(&self) -> Option<&dyn Slotted> {
        None
    }

    /// [`slotted`](Element::slotted), mutably -- handing over a fill and being
    /// told a slot was dropped are both writes.
    fn slotted_mut(&mut self) -> Option<&mut dyn Slotted> {
        None
    }
}

/// **What an element placed on a shared time axis owes.**
///
/// A facet of [`Element`], reached through [`Element::on_axis`]. The editor
/// views are made of these: a waveform, a piano roll, a curve and a multitrack
/// are all *members of a navigation group*, and what a group has to ask of a
/// member is the same list whichever of them it is -- how far its content
/// reaches, what it reserves beside the axis, how many rows it stacks, where
/// the axis lies inside its rectangle, and the chrome it carries (the window,
/// the selection, the playhead) which a gesture writes back through.
///
/// Nothing here means anything to a control. That is the whole reason it is a
/// facet: a knob declined eleven questions about an axis it is not on.
pub trait OnAxis {
    /// **The editor chrome this element carries**, or `None` (the default) for
    /// one that carries none.
    ///
    /// [`EditorProps`](super::EditorProps) is what a member of a navigation
    /// group is made of -- its ruler units, its own vertical window, its link,
    /// its offset on the shared axis -- and it is read *and written* from
    /// outside: a gesture pans the group and writes the member's window, a
    /// `/gui_set` of `view_y` lands here. So the door is a borrow of the props
    /// rather than a copy of them.
    fn editor(&self) -> Option<&super::EditorProps> {
        None
    }

    /// [`editor`](OnAxis::editor), mutably -- the door a navigation gesture and
    /// a `/gui_set` of the chrome write through.
    fn editor_mut(&mut self) -> Option<&mut super::EditorProps> {
        None
    }

    /// Whether this element navigates the window's **shared time axis**, and so
    /// joins a navigation group. `false` by default.
    fn navigates_time(&self) -> bool {
        false
    }

    /// This element's [`ValueAxis`] inside the rect it was placed in, or `None`
    /// for one whose vertical measures nothing a selection could name.
    ///
    /// Asked for the same reason [`Measured::freq_axis`] is: the region split is
    /// the element's own, and a marquee that restricts a selection in value has
    /// to read the axis the picture was drawn through. `rows` is what the
    /// front found in the element's slot, resolved by
    /// [`OnAxis::rows`] as everywhere else -- the element states the domain and
    /// the window, never how many channels reached the card. `indent` is where
    /// the shared axis starts inside the rect, as everywhere else.
    fn value_axis(
        &self,
        _rect: Rect,
        _indent: f32,
        _m: &Metrics,
        _channels: usize,
    ) -> Option<ValueAxis> {
        None
    }

    /// **Where the shared time axis lies inside this element's rect**, and
    /// whether it offers a vertical gesture surface beside it -- or `None` (the
    /// default) to take the generic timeline body, which is what every
    /// element on that axis but one wants.
    ///
    /// It is a door because the roll is the one leaf whose picture is *not* the
    /// rectangle minus its chrome: strips are stacked under its grid (a
    /// velocity lane, the OSC markers) that read the same time and are not part
    /// of the body a sample maps into, and its keyboard gutter is a vertical
    /// surface whatever `ruler_y` says. The hit-test has to place the axis
    /// exactly where the drawing did, so it asks.
    fn axis_body(&self, _rect: Rect, _indent: f32, _m: &Metrics) -> Option<(Rect, bool)> {
        None
    }

    /// **The axis length this element's own content occupies**, or `None` (the
    /// default) for an element whose extent is registered from outside -- a
    /// loaded take, a streamed history.
    ///
    /// A navigation group's timeline is the longest of its members' extents, so
    /// a surface that is *authored* rather than loaded -- a roll being written
    /// note by note -- has to say how far its content now reaches, or the axis
    /// stays the length it was defined with and everything painted past it
    /// lands outside the window.
    fn content_span(&self) -> Option<f64> {
        None
    }

    /// Whether this element's time axis is **not bounded by what it holds** --
    /// `false` by default, and `true` for the one view whose empty time is
    /// ordinary time.
    ///
    /// A view of a signal stops at its last sample because there is nothing
    /// after it to select, play or cut. A multitrack's extent is only where its
    /// clips happen to end: the empty bars after them are addressable time -- a
    /// span to paste into, a region to loop over while writing -- so a rectangle
    /// drawn across them is a rectangle, and stopping it at the last clip would
    /// be the axis answering a question about its contents. It is also what
    /// gives such a view its authoring headroom, since a window that could not
    /// scroll past the end could not compose past it either.
    fn unbounded_axis(&self) -> bool {
        false
    }

    /// **Whether this element bounds its group's axis**: a view of a take,
    /// whose time ends where its samples do. A group holding one navigates
    /// exactly that extent -- no authoring headroom, no empty grid -- and the
    /// other members on the axis (a curve over the take) are read
    /// on it without lengthening it. `false` by default.
    fn bounds_axis(&self) -> bool {
        false
    }

    /// **What this element reserves left of its body** for chrome of its own --
    /// a value ruler -- when it sits on a shared time axis. `0.0` by default.
    ///
    /// It is a *wish*, not a placement: the indent every member of a navigation
    /// group draws at is the widest wish on that axis, because the axis is
    /// shared and the same sample must sit at the same pixel in all of them.
    /// Answered from the props alone, so the layout knows it before a single
    /// rectangle exists.
    fn gutter(&self, _m: &Metrics) -> f32 {
        0.0
    }

    /// **How many rows this element stacks on screen**, given the `uploaded`
    /// count the front found in its GPU slot -- the divisor for every
    /// row-relative y gesture.
    ///
    /// The front knows how many channels are actually on the card and nothing
    /// about how they are arranged, which is why the two halves meet here: an
    /// element that *overlays* its channels draws one row however many it was
    /// given, and one that stacks them draws as many as there are. The default
    /// stacks.
    fn rows(&self, uploaded: usize) -> usize {
        uploaded.max(1)
    }

    /// **How its rows are laid out** -- folded strips, a floor an open row is
    /// never thinned past, and the reader's scroll ([`crate::host::bands::Lanes`]).
    /// The default is the even split.
    fn lanes(&self, _m: &Metrics) -> crate::host::bands::Lanes {
        crate::host::bands::Lanes::default()
    }

    /// Whether a y zoom over this element anchors at the **centre** of a row
    /// rather than under the pointer. `false` by default: the pointer is where
    /// a reader expects a zoom to hold still.
    ///
    /// It is a property of what the axis *measures*, because one vertical
    /// window is shared by every row. An axis of **values** -- frequency,
    /// pitch -- says the same thing in each of them, so the value under the
    /// cursor is meaningful and holding it still is what the reader wants. An
    /// **amplitude** axis does not: zero sits at the centre of every row, an
    /// anchor taken from the pointer's height means nothing in the other rows,
    /// and any off-centre window pushes the trace out of its row and clips it.
    fn centres_y_zoom(&self) -> bool {
        false
    }

    /// **Whether a wheel over the vertical strip scrolls the window**, and
    /// Ctrl with it zooms -- a keyboard's gutter, which scrolls through the
    /// octaves the way a piano's range does. `false`, the default, is a strip
    /// whose wheel zooms.
    fn wheel_pans_y(&self) -> bool {
        false
    }
}

/// **What an element whose picture is a texture owes the frame's GPU pass.**
///
/// A facet of [`Element`], reached through [`Element::slotted`]. Most elements
/// draw triangles into the one mesh and answer none of this; the few whose
/// picture is *sampled* -- a spectrogram, a canvas, a multitrack's spectral
/// boxes -- declare what they want, hand over what they have, and are told when
/// the card let go of it.
pub trait Slotted {
    /// What the GPU slots this element claimed draw this frame, each under the
    /// [`SlotKey`] that addresses it **within the element**. Empty for an
    /// element that claimed none, which is the default. An element that claims
    /// one usually still [`draw`](Element::draw)s -- a label, a frame -- into the
    /// shared mesh around it.
    ///
    /// **Plural because a view may hold several pictures.** A signal is one
    /// picture and answers with one entry under [`SlotKey::SELF`]; a multitrack
    /// is a stack of boxes over several takes, and a time-frequency box samples
    /// a texture of its own -- so the key is what tells them apart, and it is the
    /// element's own word for the picture (a server buffer number, there)
    /// rather than anything the front invents.
    fn slots(&self, _ctx: &Ctx) -> Vec<(SlotKey, SlotFrame)> {
        Vec::new()
    }

    /// **What the claimed slots are fed**, empty (the default) when the element
    /// has nothing new for them -- which is every element that claimed none, and
    /// every frame of one whose picture did not move.
    ///
    /// It is a *taking*: the element hands the content over and marks itself
    /// clean, so the front's walk uploads once per change rather than once per
    /// tick. That is why it is separate from [`slots`](Slotted::slots), which
    /// describes a draw and borrows.
    ///
    /// Only the element knows when its picture moved and what shape the upload
    /// has -- a pyramid at its own bucket, an analysis at its own window and
    /// hop, the columns a rolling transform just produced -- so the front's walk
    /// asks every widget the same question and learns nothing about any of
    /// them.
    fn fills(&mut self) -> Vec<(SlotKey, SlotFill)> {
        Vec::new()
    }

    /// **The slot's contents are gone**: the window's GPU resources were
    /// rebuilt (a fresh device, a page's canvas re-attached), so whatever this
    /// element handed over is no longer on the card and the next
    /// [`fills`](Slotted::fills) has to hand it over again.
    ///
    /// It is the one thing a filling element cannot work out for itself -- the
    /// device is the front's -- and it is why a fill can be a taking at all: an
    /// element marks itself clean because the frame kept what it gave, and this
    /// is how it is told that it did not.
    fn slot_dropped(&mut self) {}
}

/// **A take's shape a view is waiting on the summary of** -- what the server
/// said it is, and the level its summary was asked at once the view had been
/// drawn and its width was known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwedSummary {
    pub frames: usize,
    pub channels: usize,
    pub sample_rate: f64,
    /// The bucket asked for, `None` until the view has been drawn.
    pub asked: Option<usize>,
}

/// **What a picture of samples owes**, beside what every element owes.
///
/// A facet of [`Element`], reached through [`Element::samples`]: an element
/// that has samples behind it says so by handing one back, and every element
/// that does not -- a knob, a label, a menu, a score -- says nothing at all.
/// That is the difference from the eighteen defaulted methods this was: a
/// capability is now *stated* rather than declined one question at a time, and
/// a new question about samples reaches the elements that have them instead of
/// every element there is.
///
/// The questions group by what is asking. **What is there**: the shape, the
/// buffer it came from, the value of one sample, a span of them as a block.
/// **What is being written**: a run of samples, the summary that follows it,
/// and whether the element has anything written it has not handed back.
/// **What the view wants next**: the window, the detail, the stream it is
/// asking for, and the bulk it already holds.
pub trait Samples {
    /// **Keep the bulk this element already holds**, rather than the (empty)
    /// bulk the def just built it with. `false` by default -- an element that
    /// carries no bulk has nothing to keep, and says so.
    ///
    /// A def that redraws a lane has to name every clip in it, and a clip's
    /// samples are the largest payload on the wire: re-sending minutes of audio
    /// because a neighbouring clip moved is the same failure as freeing a zoom
    /// because a neighbouring clip moved, one order of magnitude up. So the
    /// wire has a word for *the samples you already have* (`"data": "keep"`),
    /// and this is what honours it -- called by the reconcile, on a widget that
    /// survived, with the element that widget was.
    ///
    /// It is a door and not a downcast because the caller is a pass: the
    /// reconcile knows a widget kept its identity and knows the def said keep,
    /// and neither of those is a question about which element this is. What is
    /// kept is the element's own business, and an element that cannot make
    /// sense of `from` answers `false` -- a keep that could not be honoured is
    /// reported rather than drawn as silence.
    fn keep_bulk(&mut self, _from: &dyn Element) -> bool {
        false
    }

    /// **What this element resolved of a resource the def names again**,
    /// carried from the element the widget was -- with no word from the def,
    /// unlike [`keep_bulk`](Self::keep_bulk), because the resource is not the
    /// client's to vouch for: it is a server buffer the host itself loaded,
    /// and the def naming the same buffer is saying it draws the same thing.
    ///
    /// Without it a redefine forgot every buffer's summary and asked for it
    /// again. A host reading the server's memory found it at once; a page
    /// downloads it, so a view switch -- which redefines the window --
    /// re-fetched every drawn take's shape and peaks and drew a frame for
    /// each reply. What is carried is exactly as fresh as what was drawn: an
    /// element told to read again (`reload`), or one the server announced a
    /// write over, is told so after the carry as before it.
    /// An element that has nothing resolved, or names another resource,
    /// carries nothing and asks as it always did.
    fn carry_resolved(&mut self, _from: &dyn Element) -> bool {
        false
    }

    /// **The samples this element holds over a span of its own frames**, as
    /// interleaved samples with the rate they were taken at -- what a copy puts
    /// on the clipboard.
    ///
    /// `None` where the element has nothing it could honestly hand over: a
    /// picture with no samples behind it (a mapped pyramid is an overview, and
    /// a block of silence is worse than declining), a live view whose data is
    /// gone the moment it is drawn, an element that is not samples at all.
    /// **Read-only, and it is the host's whole part in a copy**: writing the
    /// span back is an edit, and an edit belongs to whoever owns the data.
    /// `server_rate` is what the block is stamped with when the element names
    /// no rate of its own, the same fallback [`Measured::freq_axis`] takes.
    fn sample_block(&self, _start: u64, _frames: u64, _server_rate: f64) -> Option<SampleBlock> {
        None
    }

    /// Whether the element's **owner copies** a span (`copies: "owner"`)
    /// rather than the host, and names the copy on the clipboard.
    fn owner_copies(&self) -> bool {
        false
    }

    /// The value of one sample of this element's samples, in its own domain --
    /// what a grab reads so the intent it later emits can carry the value it
    /// started from.
    fn sample_value(&self, _channel: usize, _frame: usize) -> Option<f32> {
        None
    }

    /// **How wide a window of a tapped bus one read has to bring**, in frames
    /// at `sample_rate`, or `0` (the default) for an element that reads no
    /// taps.
    ///
    /// It is a length and not a set: *which* buses are read is
    /// [`Needs::taps`], and the page's one `/bus_tapStream` subscription serves
    /// every consumer at the widest window any of them asks for. So an element
    /// answers for itself and never for the window -- a scope's display window
    /// plus its trigger slack, a goniometer's window, a spectrum's FFT size --
    /// and a subscription that is too narrow is not a slow drawing but a blank
    /// one, since a source refuses a read it cannot fill.
    ///
    /// The sample rate is a parameter because most of these are declared in
    /// **time** and one window is not the other at 96 kHz.
    fn tap_frames(&self, _sample_rate: f64) -> usize {
        0
    }

    /// **One of the [`Needs::takes`] arrived**, named by its buffer number.
    ///
    /// The plural door: an element drawing several server buffers is handed
    /// each one labelled, because "the samples" is not an answer when there are
    /// six of them. `false` -- the default -- is an element that asked for none.
    fn bulk_of(&mut self, _bufnum: i32, _data: Loaded) -> bool {
        false
    }

    /// **The [`Needs::takes`] to ask for now**, marking them asked.
    ///
    /// `all` is a window being built or redefined, which asks for every one;
    /// otherwise it is a front's per-repaint walk, which gets only the takes
    /// not asked for yet -- a box that just appeared over a new buffer -- and an
    /// empty list on every other frame. Empty by default: an element that
    /// declares no takes has none to ask for.
    /// Additional stored sources drawn by this element, visited by the same
    /// buffer-update walk as its primary source.
    fn secondary_samples(&mut self) -> Vec<&mut dyn Samples> {
        Vec::new()
    }

    fn ask_takes(&mut self, _all: bool) -> Vec<i32> {
        Vec::new()
    }

    /// **The samples of take `bufnum` have changed under this element**, so
    /// the next walk asks for it again. Returns whether this element had asked
    /// for it.
    ///
    /// What makes the per-repaint walk safe to ask once: a box can name its
    /// buffer before the buffer holds its samples, so the first ask can find
    /// it empty. The host forgets it when the server announces a write to it.
    fn forget_take(&mut self, _bufnum: i32) -> bool {
        false
    }

    /// **A bulk resource this element asked for has arrived.** Returns whether
    /// it was taken, so a loader can log what it resolved for nobody.
    ///
    /// The element places the data itself, in whatever shape it draws from --
    /// which is the half of the bulk seam that cannot be a declaration: what
    /// comes back is a pyramid, a set of analyses or a run of samples, and only
    /// the element knows what it is for.
    fn bulk(&mut self, _data: Loaded) -> bool {
        false
    }

    /// **How much of this element's samples exists**, in frames, or `None` when
    /// all of it does -- what a picture of the samples is cut to.
    ///
    /// It is the drawing's half of [`set_written`](Samples::set_written): the
    /// frontier goes in as a fact, and what comes back out is the element's own
    /// answer over its own props, which is where a take being recorded and a
    /// loaded one a single write touched part company.
    fn written(&self) -> Option<u64> {
        None
    }

    /// **The summary this view is waiting for**: the shape of a take it was
    /// told about, whose overview is asked at the level the view is drawn at
    /// and handed over whole. The picture it holds meanwhile -- the take
    /// before an edit -- stays drawn until then.
    fn owed_summary(&self) -> Option<OwedSummary> {
        None
    }

    /// Sets or clears [`Self::owed_summary`]; `false` for a view that draws no
    /// summary of a server buffer.
    fn owe_summary(&mut self, _owed: Option<OwedSummary>) -> bool {
        false
    }

    /// **Whether the picture held is of another take** than the one this view
    /// was told it shows, another file brought into it: unlike the take before
    /// an edit, it says nothing of this one.
    fn another_take(&self) -> bool {
        false
    }

    /// Lets go of the picture held, for a view to draw none until its own
    /// comes.
    fn let_go_of_picture(&mut self) {}

    /// Told whether an overview draws this view's whole take, whatever the
    /// view itself draws of it.
    fn set_overviewed(&mut self, _on: bool) {}

    /// The finest bucket this view summarizes at -- the level its summary is
    /// never asked finer than.
    fn summary_base(&self) -> usize {
        crate::host::graphics::signal::DEFAULT_BASE_BUCKET
    }

    /// How wide this view's picture was last drawn, in physical pixels.
    fn drawn_px(&self) -> f32 {
        0.0
    }

    /// **How far the samples have been written**, in frames -- a buffer's write
    /// frontier, pushed in by the host that reads it from the shared segment.
    /// Returns whether anything changed, which is what asks for a redraw.
    ///
    /// It is a *fact* and not an instruction: whether an element draws only up
    /// to it is the element's own answer to its own props, because the frontier
    /// alone cannot say what the picture is. A take being recorded is samples
    /// up to the frontier and nothing past it; a take read from a file that one
    /// `BufWr` dropped a sample into has a frontier too and is samples
    /// everywhere. Only the client knows which it allocated, so the client says
    /// so (`fills`) and the host supplies the number.
    ///
    /// The default ignores it: an element that draws no samples has nothing to
    /// be told.
    fn set_written(&mut self, _frames: u64) -> bool {
        false
    }

    /// **The shape of the samples this element holds** -- `(channels, frames)`
    /// per channel -- or `None` when it draws no samples.
    ///
    /// The measuring half of [`Samples::bulk`], and it exists for one caller: a
    /// destructive edit has to know what it may address before it addresses it.
    /// It answers the *shape* and not the data, because measuring by handing
    /// the samples over would copy a take per stroke.
    fn sample_shape(&self) -> Option<(usize, u64)> {
        None
    }

    /// **The server buffer the samples are *in***, when the element named one.
    ///
    /// Not [`Needs::bulk`]: that is a *request*, and it goes quiet the moment
    /// the samples land -- which is exactly when a destructive edit becomes
    /// possible. What the write needs is the buffer number the source keeps,
    /// which outlives the load.
    fn source_buffer(&self) -> Option<i32> {
        None
    }

    /// **The list of segments over files this element draws**, when it names
    /// one (`segments`): the take the host answers for itself, with no
    /// server (`host::disk`).
    fn segments(&self) -> Option<std::sync::Arc<crate::host::disk::List>> {
        None
    }

    /// **The list a copy of this element's samples reads**, and the rate they
    /// are at, `server_rate` where it was told none. `None` for one that holds
    /// its samples.
    fn list_to_copy(
        &self,
        _server_rate: f64,
    ) -> Option<(std::sync::Arc<crate::host::disk::List>, f64)> {
        None
    }

    /// **How this element's long samples are read**: as `list`, or whole
    /// (`None`), which it asks for next ([`Bulk::Long`]).
    fn settle_long(&mut self, _list: Option<std::sync::Arc<crate::host::disk::List>>) {}

    /// **Gives the list this element draws its take key**, the buffer number
    /// every question about it is asked under. `false` for an element that
    /// names no list.
    fn name_list(&mut self, _key: i32) -> bool {
        false
    }

    /// **The rate the samples were recorded at**, when the element was told
    /// (its `sample_rate`): what a player converts a frame of them to the
    /// engine's samples with.
    fn samples_rate(&self) -> Option<f64> {
        None
    }

    /// **Re-reads the summary of a span** of samples this element draws
    /// where it lies, returning whether it did. The default is not to: an
    /// element holding its own samples has nothing to re-read.
    ///
    /// It is [`Self::write_samples`]' sibling for a write this host did not
    /// make -- another peer's, announced as a span and nothing more, or a
    /// recording's, which announces only how far it has got.
    ///
    /// `ch` is `None` for **every channel**, which is what a recording wants:
    /// the write frontier is the buffer's and they all advance together, and
    /// asking per channel would copy the whole summary once per channel.
    fn resummarize(&mut self, _ch: Option<usize>, _start: u64, _frames: usize) -> bool {
        false
    }

    /// **Writes a run of samples into the samples**, at frame `start` of
    /// channel `ch`; returns whether it landed.
    ///
    /// The element writes rather than the host because only it knows which form
    /// its samples are in -- a pyramid, inline samples, or both -- and a host
    /// that patched one form left every view holding the other showing the
    /// samples as it was before the stroke. What is written stays the
    /// element's own picture; the *samples* is the server's buffer, and the
    /// host sends that write itself.
    fn write_samples(&mut self, _ch: usize, _start: u64, _values: &[f32]) -> bool {
        false
    }

    /// **Folds a run of already-measured buckets** into this element's
    /// summary, returning whether it did. The default is not to.
    ///
    /// The sibling of [`Self::resummarize`] for the picture that cannot
    /// re-read anything: its samples are a copy, and the samples themselves are
    /// being written somewhere it has no access to (a page and a server
    /// buffer). So the *overview* of what was written arrives instead --
    /// `stats` is `/buffer_stream.reply`'s payload, bucket-major and
    /// channel-minor, `start_frame` on the buffer's own sample axis.
    fn write_buckets(&mut self, _start_frame: u64, _bucket: usize, _stats: &[f32]) -> bool {
        false
    }

    /// **The finest bucket this element's summary holds**, or `None` when it
    /// holds no summary -- what a span read back has to be aligned to before
    /// it can replace what the summary says.
    fn summary_bucket(&self) -> Option<usize> {
        None
    }

    /// **Puts a finer summary over the span this element is showing**, beside
    /// its own, returning whether it took it. The default is not to.
    ///
    /// The other landing of a zoom past the overview, and the cheaper one: the
    /// wire's ordinary overview blob (`/buffer_summary`, bucket-major and
    /// channel-minor) measured at a bucket finer than this element's summary,
    /// which is a few kilobytes where the samples over the same span are a few
    /// hundred. It answers the columns inside its span and the summary goes on
    /// answering everywhere else; the samples are what the deepest zoom still
    /// reads, through [`Samples::set_window`].
    fn set_detail(&mut self, _start: u64, _bucket: usize, _stats: &[f32]) -> bool {
        false
    }

    /// **Puts a fetched run of the samples under this element's summary**,
    /// returning whether it took it. The default is not to.
    ///
    /// The landing of a zoom past the overview: `samples` is interleaved, every
    /// channel of the frames `[start, start + n)`, and it answers exactly
    /// there while the pyramid goes on answering everywhere else.
    fn set_window(&mut self, _start: u64, _channels: usize, _samples: &[f32]) -> bool {
        false
    }

    /// **The stream this element wants to be told about**, `(buffer, bucket)`,
    /// or `None` (the default) for one that wants none.
    ///
    /// The host collects the wants of everything it draws and keeps one
    /// subscription for all of them, so an element says what it needs without
    /// knowing that a wire exists -- the same shape as [`Needs`], one message
    /// later.
    fn stream_want(&self) -> Option<(i32, usize)> {
        None
    }

    /// **This element was told its resource moved**, and this is what it wants
    /// loaded again -- `None` for the overwhelming majority, which were told
    /// nothing.
    ///
    /// The mutable twin of [`needs`](Element::needs)`.bulk`, and mutable for
    /// the reason [`fills`](Slotted::fills) is: **asking clears the ask**, so one
    /// `reload` produces one load. A front's per-repaint walk can call it every
    /// frame and it answers once, which is what a fetch in flight needs -- an
    /// element with no body yet is indistinguishable from one that has not
    /// asked, and a front deriving the ask from that would send a query per
    /// frame for as long as the answer took.
    fn wants_reload(&mut self) -> Option<Bulk> {
        None
    }
    /// **Takes a span another peer wrote**, returning whether it did. The
    /// default is not to.
    ///
    /// The sibling of [`Self::resummarize`] for a picture that cannot re-read
    /// the samples: they are the server's, this element holds its own copy,
    /// and the edit was announced (`/buffer_touched`) and then read back.
    /// `samples` is interleaved, every channel of the frames
    /// `[start, start + n)`.
    fn patch_span(&mut self, _start: u64, _channels: usize, _samples: &[f32]) -> bool {
        false
    }
}

/// **What an element with a measured axis of its own owes.**
///
/// A facet of [`Element`], reached through [`Element::measured`]. The axis is
/// in hertz and the element carries it alone: it is not the window's shared
/// time, so it joins no navigation group, and it needs no history behind it
/// because every bin is there every frame.
pub trait Measured {
    /// Whether this element navigates a **measured x axis of its own** -- a
    /// frequency axis -- instead of joining the window's shared time. `false`
    /// by default.
    ///
    /// Such an axis needs no history behind it (every bin is there every
    /// frame) and no navigation group (nothing else in a window measures in
    /// hertz along x), so it is one normalized window the element carries
    /// alone.
    fn navigates_freq(&self) -> bool {
        false
    }

    /// This element's [`FreqAxis`] inside the rect it was placed in, or `None`
    /// for one that navigates no axis of its own.
    ///
    /// The gesture machine cannot work it out: where the picture sits inside
    /// the rectangle is the element's own region split -- a label above it, a
    /// ruler strip below, a value strip beside -- and it must be the *same* one
    /// the renderer drew through, or a zoom anchors at a hertz the reader is
    /// not pointing at.
    fn freq_axis(&self, _rect: Rect, _m: &Metrics, _sample_rate: f64) -> Option<FreqAxis> {
        None
    }

    /// **What this element's measured axis would actually show**: `want` opened
    /// up wherever it is finer than the analysis behind it resolves, or its
    /// current request when `want` is `None`. `None` for an element with no
    /// such axis.
    ///
    /// Request and display are deliberately kept apart, which is why this is a
    /// question and not a stored value: the floor is a function of *where* the
    /// window sits -- on a log axis a window narrow enough at 12 kHz cannot
    /// exist at 100 Hz -- so writing the opening back would spend the reader's
    /// zoom on the way down the axis and never give it back.
    fn freq_window_of(&self, _sample_rate: f64, _want: Option<(f64, f64)>) -> Option<(f64, f64)> {
        None
    }

    /// The narrowest window this element's measured axis may be **asked** for
    /// at `start`, or `None` for an element with no such axis.
    ///
    /// A zoom needs it as a number rather than as a clamp applied afterwards:
    /// a step that overshot the floor and was corrected later would have
    /// anchored a window narrower than the one it ends up with, sliding the
    /// picture sideways at every further step.
    fn freq_min_span(&self, _sample_rate: f64, _start: f64) -> Option<f64> {
        None
    }
}

impl Clone for Box<dyn Element> {
    fn clone(&self) -> Self {
        self.clone_box()
    }
}

/// Builds one element from the wire's props and the `/gui_def` message's
/// trailing blobs -- the registered counterpart of a [`build`](crate::host::elements::build)
/// arm. An `Err` is a malformed node and is reported the way a built-in's is.
pub type Constructor = fn(&Map<String, Value>, &[Vec<u8>]) -> Result<Box<dyn Element>, String>;

thread_local! {
    static REGISTRY: RefCell<HashMap<String, Constructor>> = RefCell::new(HashMap::new());
}

/// Registers `ctor` under the wire `type` name, replacing any registration
/// under the same name (which is how a program overrides its own, and what
/// makes a test's registration repeatable).
///
/// A name that collides with a built-in is accepted and never consulted: the
/// built-ins are matched first, deliberately, so a registration cannot change
/// what an existing def means.
pub fn register(name: &str, ctor: Constructor) {
    REGISTRY.with(|r| r.borrow_mut().insert(name.to_string(), ctor));
}

/// Drops a registration, returning whether there was one.
pub fn unregister(name: &str) -> bool {
    REGISTRY.with(|r| r.borrow_mut().remove(name).is_some())
}

/// Builds the element registered under `name`, or `None` when nothing is --
/// a registry miss, which the caller turns into
/// [`WidgetKind::Unknown`](super::WidgetKind::Unknown).
pub(crate) fn build_registered(
    name: &str,
    props: &Map<String, Value>,
    blobs: &[Vec<u8>],
) -> Option<Result<Box<dyn Element>, String>> {
    let ctor = REGISTRY.with(|r| r.borrow().get(name).copied())?;
    Some(ctor(props, blobs))
}

/// **A member's axis, read from its navigation group**: written beside the
/// coordinate system it builds, so the groups' model names no element.
impl crate::host::timeline::TimelineGroups {
    /// **The axis widget `id` was placed on**, as the coordinate system an
    /// element is handed ([`TimeSpace`], below): the group's window, this member's own
    /// registered extent on it, the shared selection, and -- for a caller that
    /// has the engine `clock` -- where the playhead stands.
    ///
    /// One function, called by the frame when it draws an element and by the
    /// machine when it drags one, so a note is grabbed by the pixels it was
    /// painted on and a drag follows an axis that pans under it.
    pub(crate) fn space_of(
        &self,
        id: i32,
        link: Option<i32>,
        clock: Option<f64>,
    ) -> Option<TimeSpace> {
        let state = self.state(crate::host::timeline::group_key(id, link))?;
        Some(TimeSpace {
            view: state.nav,
            span: self.total_of(id) as f64,
            sel: state.selection(),
            head: clock.and_then(|c| state.head_at(c)),
            cursor: (state.cursor >= 0.0).then_some(state.cursor),
            // A member of a navigation group stands on its own rectangle: it is
            // its own layer, over its own contents -- nothing above it is
            // deciding between claimants or showing a window of it.
            active: true,
            rules_y: false,
            y_ruler: None,
            window: super::SourceWindow::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    //! The seam's own suite, driven the way a third party reaches it: register
    //! a constructor, then parse a `/gui_def` document that names it and put
    //! the result through the passes -- because that round trip *is* what the
    //! trait promises.
    //!
    //! The registry is per thread and the harness is parallel, so every test
    //! registers what it needs; the names are test-local for the same reason.

    use super::super::super::guidef::GuiNode;
    use super::super::{Widget, WidgetKind};
    use super::*;

    /// The smallest complete element: a counter with a label, a value a script
    /// can set and a press that increments it.
    #[derive(Debug, Clone)]
    struct Counter {
        count: i32,
        bus: i32,
    }

    impl Element for Counter {
        fn kept(&self) -> &'static [&'static str] {
            &[]
        }

        fn set(&mut self, key: &str, v: &Value) -> bool {
            match key {
                "count" => v.as_i64().map(|n| self.count = n as i32).is_some(),
                "bus" => v.as_i64().map(|n| self.bus = n as i32).is_some(),
                _ => false,
            }
        }

        fn draw(&self, d: &mut Draw, ctx: &Ctx) {
            let (mesh, _, theme) = d.parts();
            mesh.rect(ctx.rect, theme.panel);
        }

        fn natural(&self, m: &Metrics, scale: f32) -> Natural {
            (None, Some(m.control_h * scale))
        }

        fn value(&self) -> Option<OscType> {
            Some(OscType::Int(self.count))
        }

        fn info(&self) -> Vec<(String, Value)> {
            vec![("count".into(), Value::from(self.count))]
        }

        fn needs(&self) -> Needs {
            // Deliberately the *whole* declaration: a registered element is the
            // only thing that exercises the fields no built-in fills any more,
            // and each of them is a collector that must not have to know what a
            // counter is.
            Needs {
                buses: vec![self.bus],
                levels: vec![self.bus + 1],
                taps: vec![self.bus + 2],
                retention: 0.5,
                node_groups: vec![self.bus + 3],
                takes: vec![self.bus + 4],
                animated: true,
                clock: true,
                midi: None,
                live: false,
                slot: None,
                bulk: Some(Bulk::Buffer(self.bus + 4)),
            }
        }

        fn gesture_map(&self) -> Option<GestureMap> {
            // Placed on somebody's axis: a plain drag is the axis' selection,
            // Shift its pan -- the table a navigable view wants.
            use super::super::GestureStep::*;
            Some(GestureMap::of_plans(
                &[Select],
                &[Pan],
                &[Select],
                &[Select],
            ))
        }

        fn press(&mut self, _at: (f64, f64), _input: &Input) -> Claim {
            self.count += 1;
            Claim::value(OscType::Int(self.count))
        }

        fn accepts_focus(&self) -> bool {
            true
        }

        fn key(&mut self, key: &Key, _input: &mut KeyInput) -> Option<Events> {
            // Up counts, down counts back; anything else is not this element's
            // and falls through to the key table.
            self.count += match key {
                Key::Up => 1,
                Key::Down => -1,
                _ => return None,
            };
            Some(Events::value(OscType::Int(self.count)))
        }

        fn clone_box(&self) -> Box<dyn Element> {
            Box::new(self.clone())
        }

        fn samples(&self) -> Option<&dyn Samples> {
            Some(self)
        }

        fn on_axis(&self) -> Option<&dyn OnAxis> {
            Some(self)
        }
    }

    impl OnAxis for Counter {
        fn gutter(&self, m: &Metrics) -> f32 {
            // A band of its own left of the body, like a value ruler's.
            m.ruler_w
        }
    }

    impl Samples for Counter {
        fn tap_frames(&self, sample_rate: f64) -> usize {
            // A hundredth of a second of the tap it declared: a length in time,
            // like every real one.
            (sample_rate / 100.0) as usize
        }
    }

    fn counter(props: &Map<String, Value>, _blobs: &[Vec<u8>]) -> Result<Box<dyn Element>, String> {
        Ok(Box::new(Counter {
            count: props.get("count").and_then(Value::as_i64).unwrap_or(0) as i32,
            bus: props.get("bus").and_then(Value::as_i64).unwrap_or(-1) as i32,
        }))
    }

    fn tree(json: &str) -> Widget {
        Widget::from_node(1, &GuiNode::parse(json.as_bytes()).unwrap(), &[]).unwrap()
    }

    /// **A capability is stated, and everything else declines once.**
    ///
    /// What the facets replaced: nineteen defaulted methods about samples and
    /// four about a measured axis, inherited and declined by every leaf in the
    /// catalog. A label has no samples and says so in one answer; a signal view
    /// has both and says so in two. The test is the boundary itself -- if a
    /// question about samples is ever put back on `Element`, a label will start
    /// answering it again and this stops meaning anything.
    #[test]
    fn an_element_states_the_facets_it_is_and_nothing_else() {
        let label = tree(r#"{"id":1,"type":"label","text":"x"}"#);
        let el = label.kind.as_element().expect("a label is an element");
        assert!(el.samples().is_none(), "a label has no samples");
        assert!(el.measured().is_none(), "and measures no axis of its own");
        assert!(label.kind.as_samples().is_none(), "the door agrees");

        assert!(label.kind.as_element().unwrap().on_axis().is_none());
        assert!(label.kind.as_element().unwrap().slotted().is_none());

        let signal = tree(r#"{"id":2,"type":"signal","view":"spectrum","bus":0}"#);
        let el = signal.kind.as_element().expect("so is a signal view");
        assert!(el.samples().is_some(), "a signal view holds samples");
        assert!(
            el.measured().is_some(),
            "and a spectrum measures its own x axis"
        );
        // **A facet says what an element *can* be asked, not what it is doing.**
        // A signal view answers the axis questions whichever view it is; which
        // axis it is actually on is one of those answers
        // ([`OnAxis::navigates_time`]), and a spectrum's is not the shared one.
        let axis = el.on_axis().expect("a signal view is an editor view");
        assert!(!axis.navigates_time(), "a spectrum is on no shared time");

        let canvas = tree(r#"{"id":3,"type":"canvas","w":16,"h":16}"#);
        let el = canvas.kind.as_element().expect("a canvas is an element");
        assert!(el.slotted().is_some(), "its picture is a texture");
        assert!(el.on_axis().is_none(), "and it is on no axis");
        assert!(el.samples().is_none(), "and holds no samples");
    }

    /// The whole promise in one test: a name nothing built in answers to
    /// reaches the registry, and what comes back goes through the passes as a
    /// widget rather than as a hole in the tree.
    #[test]
    fn a_registered_name_builds_and_answers_every_pass() {
        register("test_counter", counter);
        let mut w = tree(r#"{"id":9,"type":"test_counter","count":3,"bus":7}"#);
        assert!(matches!(w.kind, WidgetKind::Custom(_)), "{:?}", w.kind);

        assert_eq!(w.kind.event_value(), Some(OscType::Int(3)));
        assert_eq!(w.kind.needs().buses, vec![7]);
        assert_eq!(w.kind.needs().taps, vec![9]);
        assert_eq!(w.kind.needs().retention, 0.5);
        // And how wide a read of that tap has to be, which is what sizes the
        // page's one subscription: a length in time, resolved at the rate.
        assert_eq!(w.kind.tap_frames(48_000.0), 480);
        assert_eq!(w.kind.tap_frames(96_000.0), 960);
        let m = Metrics::default();
        assert_eq!(w.kind.natural_size(&m, 1.0), (None, Some(m.control_h)));

        // A `/gui_set` lands on the element's own key; one it does not know is
        // reported as unhandled rather than swallowed.
        assert!(super::super::apply_widget(
            &mut w,
            "count",
            &Value::from(11)
        ));
        assert!(!super::super::apply_widget(
            &mut w,
            "nonesuch",
            &Value::from(1)
        ));
        assert_eq!(w.kind.event_value(), Some(OscType::Int(11)));

        // The chrome and the drag are the element's too: the band it reserves
        // left of its body on a shared axis, and the table the press walk
        // reads when the wire declares none.
        assert_eq!(w.kind.gutter(&m), m.ruler_w);
        assert_eq!(
            super::super::GestureMap::of_kind(&w.kind),
            super::super::GestureMap::of_plans(
                &[super::super::GestureStep::Select],
                &[super::super::GestureStep::Pan],
                &[super::super::GestureStep::Select],
                &[super::super::GestureStep::Select],
            )
        );

        // And it is a stop on the window's tab ring, which is the whole of
        // what a keyboard costs an element: one declaration and one method.
        assert!(w.kind.accepts_focus());
        let WidgetKind::Custom(el) = &mut w.kind else {
            unreachable!()
        };
        let mut clipboard = crate::host::clipboard::Clip::default();
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard: &mut clipboard,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        assert_eq!(
            el.key(&Key::Up, &mut input),
            Some(Events::value(OscType::Int(12)))
        );
        assert_eq!(
            el.key(&Key::Char('q'), &mut input),
            None,
            "a key it has no arm for falls through to the key table"
        );

        unregister("test_counter");
    }

    /// A registry miss is what an unrecognized type has always been, which is
    /// the property that lets an element family be compiled out of a build: it
    /// degrades to the behavior of a host older than the def.
    #[test]
    fn a_miss_is_unknown_not_an_error() {
        let w = tree(r#"{"id":9,"type":"nothing_registered_here"}"#);
        assert!(
            matches!(w.kind, WidgetKind::Unknown(ref t) if t == "nothing_registered_here"),
            "{:?}",
            w.kind
        );
    }

    /// The built-ins are matched first, so a registration under a name one
    /// already answers to is inert -- it cannot change what a shipped def means.
    #[test]
    fn a_registration_never_shadows_a_built_in() {
        register("label", counter);
        let w = tree(r#"{"id":9,"type":"label","text":"hello"}"#);
        // The built-in label answered: it reports its text and has no value,
        // where the registered counter would have reported a count.
        assert_eq!(w.kind.event_value(), None, "{:?}", w.kind);
        unregister("label");
    }

    /// The tree is `Clone` (a def is rebuilt by replacement and a frame copies
    /// out of it), so a boxed element clones deeply rather than aliasing.
    #[test]
    fn a_boxed_element_clones_deeply() {
        register("test_clone", counter);
        let mut w = tree(r#"{"id":9,"type":"test_clone","count":1}"#);
        let copy = w.clone();
        super::super::apply_widget(&mut w, "count", &Value::from(5));
        assert_eq!(w.kind.event_value(), Some(OscType::Int(5)));
        assert_eq!(copy.kind.event_value(), Some(OscType::Int(1)));
        unregister("test_clone");
    }

    /// A constructor that rejects its props fails the def the way a malformed
    /// built-in node does, rather than being reported as an unknown type.
    #[test]
    fn a_constructor_error_fails_the_def() {
        fn refuses(
            _props: &Map<String, Value>,
            _blobs: &[Vec<u8>],
        ) -> Result<Box<dyn Element>, String> {
            Err("no".into())
        }
        register("test_refuses", refuses);
        let node = GuiNode::parse(br#"{"id":9,"type":"test_refuses"}"#).unwrap();
        assert_eq!(Widget::from_node(1, &node, &[]).err(), Some("no".into()));
        unregister("test_refuses");
    }
}
