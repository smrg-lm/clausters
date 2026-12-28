//! **One geometry for every box that lives on a time axis**: a note in a roll
//! and a clip on a lane.
//!
//! A note's rectangle and a clip's rectangle are the same object with respect
//! to editing and positioning -- both are a span `[offset, offset + dur)` on a
//! **row**, grabbed by one of three parts, snapped to a grid, floored at a
//! shortest length, and bounded by whatever domain they sit in. They differ in
//! what they *contain* and in what they *send*, and in nothing else. So the
//! arithmetic is written here once and both call it, on the crate's standing
//! rule that a model and its hit-test primitives are extracted once and reused
//! (`graphics::pianoroll`'s own module doc says the same about `bpf`).
//!
//! **What is unified is the behaviour, never the storage.** A note stays five
//! numbers in a contiguous `Vec<Note>`; a clip stays a widget in the tree.
//! Making either the other's shape was measured and rejected: a `Widget` is
//! 13.5x a `Note` and the layout pass that places it runs per frame *and* per
//! pointer event. Hence [`Placements`], an accessor over **indexed** storage
//! rather than a common item type -- monomorphised over a slice of notes it
//! compiles to the contiguous access that is there today, and over a lane's
//! clip children it reads the tree.
//!
//! The pixel mappings stay with their renderers -- `graphics::pianoroll` maps a
//! pitch to a row and `interact::coords` maps a cursor to a sample -- and both
//! hand the *numbers* to this module.
//!
//! # And the verbs over a selection, which are the layer above
//!
//! A drag moves one box and a **verb** acts on the several a hand is holding:
//! cut them at the cursor, drop them, put a block down somewhere else. Those
//! were written once per holder -- a clip's `e` and a note's `e` doing the same
//! thing in two files -- and they had already drifted, one of them refusing out
//! loud and the other returning silence. So they are here too, over [`Holder`],
//! which is [`Placements`] plus the two questions a verb asks and a drag never
//! does: make another one, and take these away. What is *not* general stays
//! with the holder, and the split is where the identity of a new box comes
//! from: a clip is minted with a fresh name, a note keeps the pitch of the one
//! it came from, and neither is something the arithmetic could state.

use std::sync::Arc;

use clausters_core::timing::counting::BeatGrid;
use clausters_core::timing::tempomap::TempoMap;

/// Which part of a box a press grabbed: its body (move) or one of its edges
/// (resize).
///
/// The same three for a note and a clip. What differs is how the strips are
/// read off the picture -- a clip's are the grips the renderer draws
/// ([`track::clip_grips`]), a note's are a margin at each end of the bar
/// ([`part_at`]) -- and that is a drawing question, answered where the drawing
/// is.
///
/// [`track::clip_grips`]: crate::host::graphics::track::clip_grips
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Body,
    Start,
    End,
}

/// **Where a box sits, how long it is, and which part of its contents it
/// shows.**
///
/// The three move together and that is the whole of what an edge drag means: a
/// box is a window onto a segment of data, so pulling its **start** edge to the
/// right hides the contents's head rather than compressing it -- the offset, the
/// duration and the window's `start` all advance by the same amount. Its **end**
/// edge changes only the duration, since the head of the window has not moved.
///
/// `start` is the source frame the box's own time zero reads. A note has no
/// source to window, so its `start` is always `0.0` and its accessor ignores
/// what a drag writes there.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Placement {
    pub offset: f64,
    pub dur: f64,
    /// The source frame the box's own time zero reads.
    pub start: f64,
}

/// What the contents behind a box allows a drag to do: how many frames there
/// are, and whether the window may run off them.
///
/// `total` is `None` for a box with no contents to run off -- a roll, a bare
/// automation, **a note** -- and then an edge drag is bounded by nothing but the
/// box's own floor and the domain it sits in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contents {
    pub total: Option<f64>,
    pub looping: bool,
    /// **How many frames of the source one unit of the box's time is.**
    ///
    /// The box is placed and trimmed on its container's axis and the contents
    /// are counted in the source's own frames, and those are the same number
    /// only while the samples were written at the rate the axis measures in. A
    /// 44.1 kHz take on a 48 kHz axis reads `0.91875`, and an edge that
    /// compared the two directly stopped 8.8% short of the samples it has --
    /// or, the other way, left that much box with nothing in it.
    ///
    /// It is the ratio the picture draws by ([`SourceWindow::rate`]) and the
    /// one the reader sounds by, which is the point of there being one.
    ///
    /// [`SourceWindow::rate`]: crate::host::widget::SourceWindow::rate
    pub rate: f64,
    /// **Whether the contents have a beginning** a window cannot start
    /// before, known length or not: a take begins at its first frame, and a
    /// sequence of notes -- a roll, a page -- is a time line that begins at
    /// its start, with nothing before it to pull an edge onto. What it does
    /// not have is an end: past its last note it may be pulled as far as a
    /// hand likes. A note inside a roll has no contents of this kind, and its
    /// front edge is bounded by nothing but its domain.
    pub begins: bool,
    /// **The box's snap point**, in its own units from its start: the
    /// instant of it a body drag and a quantize put on the grid, rather than
    /// its start. Zero, the start, for a box that names none.
    pub snap: f64,
}

impl Default for Contents {
    fn default() -> Self {
        Self {
            total: None,
            looping: false,
            rate: 1.0,
            begins: false,
            snap: 0.0,
        }
    }
}

impl Contents {
    /// Whether an edge may be pulled past the contents -- a **looping** box's
    /// may, because past the end is the beginning again and before the start is
    /// the tail of the iteration before.
    fn unbounded(&self) -> bool {
        self.looping || self.total.is_none()
    }

    /// [`rate`](Self::rate) with its sign, never zero -- the same floor the
    /// window's own ratio takes, and for the same reason. Negative for a box
    /// read backwards.
    fn signed_rate(&self) -> f64 {
        if self.rate.is_finite() && self.rate != 0.0 {
            self.rate
        } else {
            1.0
        }
    }

    /// **How much box** the frames behind it can fill, from the frame its zero
    /// reads: the bound an end edge stops at, in the box's own units -- what
    /// is after that frame, or before it for a box read backwards.
    fn reach(&self, start: f64) -> Option<f64> {
        let rate = self.signed_rate();
        self.total.filter(|_| !self.unbounded()).map(|total| {
            if rate > 0.0 {
                (total - start) / rate
            } else {
                start / -rate
            }
        })
    }

    /// **How far before the box's zero the frames reach**, in its own units:
    /// the bound a start edge stops at -- what is before its frame, or after
    /// it for a box read backwards. `None` where nothing bounds it.
    fn behind(&self, start: f64) -> Option<f64> {
        let rate = self.signed_rate();
        if self.looping {
            return None;
        }
        if rate > 0.0 {
            (self.begins || self.total.is_some()).then_some(start / rate)
        } else {
            self.total.map(|total| (total - start) / -rate)
        }
    }
}

/// The shortest a **drag** may leave a box: **one sample**, the smallest length
/// the axis addresses.
///
/// A box that can be dragged to nothing is gone for good -- zero duration draws
/// no rectangle, so there is nothing left to press, and the multitrack keeps a clip
/// or a note nobody can see or reach. One sample is the whole of the floor: it
/// is a **length in the axis' own units, never a count of pixels** -- the same
/// rule the time selection follows -- so the same drag stops at the same place at
/// every zoom, and a reader zoomed in to the sample can keep trimming right down
/// to the grain.
///
/// It is deliberately **not the `snap` grid**, which was the first answer here
/// and was wrong in both directions: zoomed in it refused to trim below a grid
/// step the axis can plainly resolve, and zoomed out it made the shortest
/// possible box a different length on every lane. The grid is where an edge
/// *lands*, not how short a box may be. Keeping a box that short *visible* is
/// the drawing's job (`track::clip_x_range`).
pub const MIN_DUR: f64 = 1.0;

/// The device-pixel grab margin for a box's start/end edges, where the picture
/// draws no grip of its own.
pub const EDGE_PX: f32 = 4.0;

/// The far edge of the **domain** a box lives in, or `None` for a domain with
/// no far edge.
///
/// A roll standing on its own has none -- its content is what it spans, so a
/// note dragged rightwards simply lengthens it, the axis has somewhere further
/// to go and nothing is lost. A roll drawn as a **clip's body** has one: the
/// clip's own `dur`, past which a note would still exist and be drawn by no
/// pixel, since the body is clipped to the rectangle. What is edited has to
/// stay visible, so the note stops at the edge and the clip's length stays what
/// its own edge says it is -- content does not silently lengthen the thing
/// containing it. A clip on a lane has none, for the same reason the roll does
/// not: the lane is as long as its clips.
pub type Limit = Option<f64>;

/// What bounds one drag: the grid its edges land on, the shortest it may leave
/// the box, and the far edge of the **domain** the box lives in.
///
/// `limit` is not the contents: [`Contents`] is what lies *behind* the box and
/// [`Limit`] is how far the thing *containing* it lets it go.
#[derive(Debug, Clone)]
pub struct Bounds {
    /// The drag grid an edge lands on.
    pub grid: Grid,
    /// The shortest a drag may leave the box.
    pub min_dur: f64,
    /// The far edge of the domain the box lives in.
    pub limit: Limit,
}

impl Default for Bounds {
    fn default() -> Self {
        Bounds {
            grid: Grid::None,
            min_dur: MIN_DUR,
            limit: None,
        }
    }
}

/// **What a placement lands on**: whole units, a fixed step of units, or a
/// step in **beats** read through a tempo map.
///
/// The axis' unit is the sample, and a grid that is a length in samples is
/// right only where the tempo never moves. A musical grid is a length in
/// beats -- a sixteenth is a quarter of a beat wherever it falls -- so the
/// beat grid carries the map that turns a sample into a beat, and its lines
/// crowd and spread with the tempo, landing where the beat ruler draws them.
#[derive(Debug, Clone, Default)]
pub enum Grid {
    /// No grid: whole units, the finest one there is.
    #[default]
    None,
    /// A fixed step of units (a `snap` prop).
    Units(f64),
    /// A step of `step` beats counted from each bar (`bars`, else every
    /// `quant` beats: [`BeatGrid`]), through `map`, on an axis of `rate` units
    /// a second whose unit 0 is second 0.
    Beats {
        step: f64,
        map: Arc<TempoMap>,
        bars: Arc<Vec<[f64; 3]>>,
        quant: f64,
        rate: f64,
    },
}

/// The lines of a grid of `step` beats.
fn lines(step: f64, quant: f64, runs: &[[f64; 3]]) -> BeatGrid<'_> {
    BeatGrid { step, quant, runs }
}

impl Grid {
    /// A fixed grid of `step` units, or none when `step` is not positive.
    pub fn units(step: f64) -> Self {
        if step > 0.0 {
            Grid::Units(step)
        } else {
            Grid::None
        }
    }

    /// A grid of `step` beats in `bars`, else in bars of `quant`, through
    /// `map` at `rate` units a second, or none when `step` or `rate` is not
    /// positive.
    pub fn beats(
        step: f64,
        (bars, quant): (Arc<Vec<[f64; 3]>>, f64),
        map: Arc<TempoMap>,
        rate: f64,
    ) -> Self {
        if step > 0.0 && rate > 0.0 {
            Grid::Beats {
                step,
                map,
                bars,
                quant,
                rate,
            }
        } else {
            Grid::None
        }
    }

    /// Whether there are grid lines at all, rather than whole units.
    pub fn is_set(&self) -> bool {
        !matches!(self, Grid::None)
    }

    /// **The grid line nearest `v`** (units), or the nearest whole unit with
    /// no grid.
    pub fn snap(&self, v: f64) -> f64 {
        match self {
            Grid::None => v.round(),
            Grid::Units(step) => snap(v, *step),
            Grid::Beats {
                step,
                map,
                bars,
                quant,
                rate,
            } => {
                let grid = lines(*step, *quant, bars);
                grid.snap_secs(map, v / rate) * rate
            }
        }
    }

    /// **The place nearest `v` a whole number of grid steps from `origin`**:
    /// the relative grid, which keeps what is off the grid as far off it
    /// as it was. In beats through the map on a beat grid, so a step is a
    /// step wherever the tempo puts it.
    pub fn snap_from(&self, origin: f64, v: f64) -> f64 {
        match self {
            Grid::None => origin + (v - origin).round(),
            Grid::Units(step) => origin + snap(v - origin, *step),
            Grid::Beats {
                step, map, rate, ..
            } => {
                let from = map.beats_at(origin / rate);
                let steps = ((map.beats_at(v / rate) - from) / step).round();
                map.secs_at(from + steps * step) * rate
            }
        }
    }

    /// **How long one grid step is, starting at the line nearest `v`** --
    /// what a note entered on the grid lasts. Zero with no grid.
    pub fn step_at(&self, v: f64) -> f64 {
        match self {
            Grid::None => 0.0,
            Grid::Units(step) => *step,
            Grid::Beats {
                step,
                map,
                bars,
                quant,
                rate,
            } => {
                let grid = lines(*step, *quant, bars);
                let b = grid.snap(map.beats_at(v / rate));
                map.span_secs(b, grid.next(b)) * rate
            }
        }
    }
}

/// Snaps a timeline sample value to a drag grid: to the nearest multiple of
/// `grid` when it is positive, else to a whole sample.
///
/// The axis' unit is the sample, so "no grid" is still a grid -- the finest one
/// there is. Two spellings of this used to exist, and the roll's returned the
/// raw value while its own doc said whole units.
pub fn snap(v: f64, grid: f64) -> f64 {
    if grid > 0.0 {
        (v / grid).round() * grid
    } else {
        v.round()
    }
}

/// The part of a box spanning pixels `[x0, x1]` that `x` fell on -- edges before
/// the body, and only when the bar is wide enough to carry two edge zones and
/// still have a body between them.
pub fn part_at(x0: f32, x1: f32, x: f32) -> Part {
    if x1 - x0 < 3.0 * EDGE_PX {
        return Part::Body;
    }
    if x - x0 <= EDGE_PX {
        Part::Start
    } else if x1 - x <= EDGE_PX {
        Part::End
    } else {
        Part::Body
    }
}

/// **The placement one drag step produces**, against the press-time snapshot
/// (`orig`) so a clamped edge never drifts.
///
/// `target` is where the grabbed part is being pulled to, on the box's own
/// axis: the new **offset** for a body or a start drag, the new **end** for an
/// end drag. A body drag moves the offset, an edge drag trims -- never below the
/// floor, never past the contents unless the box loops, never past the domain's
/// far edge, and the start stays within `[0, end]`.
pub fn drag(
    part: Part,
    target: f64,
    orig: Placement,
    contents: Contents,
    bounds: Bounds,
) -> Placement {
    let end = orig.offset + orig.dur;
    // A box already shorter than the floor is not *grown* to it -- a drag moves
    // the edge it was given hold of, and snapping the far end out to a minimum
    // nobody asked for is an edit of its own. It simply cannot shrink further.
    let floor = bounds.min_dur.min(orig.dur.max(0.0));
    match part {
        // the box's snap point is what lands on the grid
        Part::Body => Placement {
            offset: place_body(
                bounds.grid.snap(target + contents.snap) - contents.snap,
                orig.dur,
                bounds.limit,
            ),
            ..orig
        },
        Part::End => {
            let mut new_end = bounds.grid.snap(target);
            // The domain runs out where the picture does: a note in a clip's
            // body stops at the clip's own length, because past it the note is
            // still in the list and drawn by no pixel.
            if let Some(limit) = bounds.limit {
                new_end = new_end.min(limit);
            }
            // The contents runs out where the window does: without a loop the
            // end edge stops at the last frame, because past it there is
            // nothing to show and nothing to play.
            if let Some(reach) = contents.reach(orig.start) {
                new_end = new_end.min(orig.offset + reach.max(floor));
            }
            Placement {
                dur: new_end.max(orig.offset + floor) - orig.offset,
                ..orig
            }
        }
        Part::Start => {
            // A start drag holds the end still, so it needs no far edge of its
            // own: an edge already inside stays inside.
            let mut new_off = bounds.grid.snap(target).min(end - floor).max(0.0);
            // ...and the same at the head: the window cannot begin before the
            // contents does -- a take's first frame, a sequence's start, known
            // length or not -- unless the box loops, where what lies before
            // frame zero is the tail of the iteration before it.
            if let Some(behind) = contents.behind(orig.start) {
                new_off = new_off.max(orig.offset - behind);
            }
            Placement {
                offset: new_off,
                dur: end - new_off,
                // The trim: the window's head travels with the edge, which is
                // what makes an edge drag a trim and not a squeeze -- by as
                // many frames as the travel is worth, which is the travel
                // itself only while one unit is one frame.
                start: orig.start + (new_off - orig.offset) * contents.signed_rate(),
            }
        }
    }
}

/// **An edge pulled with the contents stretched under it**: the box's
/// edge moves as a trim's does ([`drag`]), on the grid, past the floor and
/// inside the domain, but nothing of the contents bounds it and the window
/// does not slide -- the whole of what the box showed now fills its new
/// length.
pub fn stretch(part: Part, target: f64, orig: Placement, bounds: Bounds) -> Placement {
    let unbounded = Contents {
        total: None,
        looping: true,
        rate: 1.0,
        begins: false,
        snap: 0.0,
    };
    Placement {
        start: orig.start,
        ..drag(part, target, orig, unbounded, bounds)
    }
}

/// Where a box of `dur` may sit inside a domain: past zero, and near enough the
/// far edge that its **tail** still lands inside.
///
/// A box is clamped whole rather than by its onset, which is the difference
/// between one that stops at the edge and one whose head stops there while the
/// rest of it goes over -- the part that would vanish being exactly the part
/// being dragged. A box longer than the whole domain pins to zero: its tail
/// cannot fit, so the near edge is the one that can be honoured.
fn place_body(offset: f64, dur: f64, limit: Limit) -> f64 {
    let last = limit.map_or(f64::INFINITY, |l| l - dur.max(0.0));
    offset.min(last).max(0.0)
}

/// **Cut a box in two** at `at`, a position on the box's own axis strictly
/// inside its span. `None` when the cut falls on an edge or outside: that would
/// leave a box of nothing beside the one that was already there, which is not a
/// cut.
///
/// The **window travels with the second half**, the same rule an edge trim
/// follows: the halves are two windows over one source, and the later one reads
/// further into it by exactly the length of the earlier one. So cutting and
/// joining back leaves what was there.
pub fn split_at(p: Placement, at: f64) -> Option<(Placement, Placement)> {
    if at <= p.offset || at >= p.offset + p.dur {
        return None;
    }
    Some((
        Placement {
            dur: at - p.offset,
            ..p
        },
        Placement {
            offset: at,
            dur: p.offset + p.dur - at,
            start: p.start + (at - p.offset),
        },
    ))
}

/// **Join two boxes into the one that spans both**: from the earlier onset to
/// the later end, reading its source from where the earlier one read.
///
/// The inverse of [`split_at`] on two halves it produced, and a merge of an
/// overlap otherwise -- a join is stated over what is there, not over what the
/// halves were.
pub fn merge(a: Placement, b: Placement) -> Placement {
    let (first, second) = if a.offset <= b.offset { (a, b) } else { (b, a) };
    let end = (first.offset + first.dur).max(second.offset + second.dur);
    Placement {
        offset: first.offset,
        dur: end - first.offset,
        start: first.start,
    }
}

/// Whether `b` begins where `a` ends, within `tol` -- what "two juxtaposed
/// boxes" means on an axis whose positions are snapped and whose lengths are
/// floats. An overlap counts: boxes that share pixels are not two boxes to a
/// reader.
pub fn adjacent(a: Placement, b: Placement, tol: f64) -> bool {
    let (first, second) = if a.offset <= b.offset { (a, b) } else { (b, a) };
    second.offset <= first.offset + first.dur.max(0.0) + tol
}

/// Whether `b` **reads on from where `a` stops** -- the second condition a join
/// has, and the one that was missing.
///
/// [`merge`] states one window over the whole span, reading the source from
/// where the earlier box read: that is exactly right for two halves of a cut,
/// and wrong for anything else. Two boxes that read *different* runs of a
/// source -- reordered fragments, a multitrack whose edge was pulled to show more --
/// cannot be said in one window at all: joined anyway, the box plays straight
/// through material the multitracks skipped, and runs into silence past the end of
/// what it reads. One box over several runs is a **cut**, which is a list of
/// parts its application reads and not a placement (see `crates/clausters-gui/PLAN.md`,
/// "Join over fragments").
///
/// So the test is the inverse of [`split_at`]'s rule: the later box's window
/// opens exactly where the earlier box's window closes.
pub fn continues(a: Placement, b: Placement, tol: f64) -> bool {
    let (first, second) = if a.offset <= b.offset { (a, b) } else { (b, a) };
    (second.start - (first.start + first.dur.max(0.0))).abs() <= tol
}

/// **Indexed access to a run of boxes**, whatever they are stored as.
///
/// Not a common item type and not a slice: notes live contiguously in a
/// `Vec<Note>` and clips live in the widget tree, and the whole point of this
/// plan is that neither moves. Every block operation below is written over this
/// and monomorphised, so a note block edit is the same generated code it was
/// before the trait existed.
///
/// These calls happen **per gesture** -- one press, one drag step, over the
/// selection -- never per item per frame, so the indirection is off every hot
/// path there is.
pub trait Placements {
    fn len(&self) -> usize;
    /// Whether there is nothing to edit.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn placement(&self, i: usize) -> Placement;
    fn set_placement(&mut self, i: usize, p: Placement);
    /// The row the box sits on: a MIDI pitch in a roll, a lane index on a
    /// multitrack.
    fn row(&self, i: usize) -> f32;
    fn set_row(&mut self, i: usize, r: f32);
    /// What lies behind the box, for the edges to stop at.
    fn contents(&self, _i: usize) -> Contents {
        Contents::default()
    }
}

/// The indices of the boxes intersecting the time span `[t0, t1)` whose row
/// touches the band `[r_lo, r_hi]` (a box's row spans half a unit either side
/// of its own). Either range may come reversed -- a marquee drags both ways.
pub fn in_rect<P: Placements + ?Sized>(
    p: &P,
    t0: f64,
    t1: f64,
    r_lo: f32,
    r_hi: f32,
) -> Vec<usize> {
    let (t0, t1) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
    let (r_lo, r_hi) = if r_lo <= r_hi {
        (r_lo, r_hi)
    } else {
        (r_hi, r_lo)
    };
    (0..p.len())
        .filter(|&i| {
            let b = p.placement(i);
            let r = p.row(i);
            b.offset < t1 && b.offset + b.dur.max(0.0) > t0 && r + 0.5 >= r_lo && r - 0.5 <= r_hi
        })
        .collect()
}

/// **A Shift click's selection**: every box inside the rectangle the
/// boxes `selected` and the box `clicked` span, in time and across rows --
/// the rectangle a sweep from the first of them to the last would have
/// drawn, as a range is taken in a two-dimensional list. With nothing
/// selected it is the clicked box alone.
pub fn range_to<P: Placements + ?Sized>(p: &P, selected: &[usize], clicked: usize) -> Vec<usize> {
    let ends = selected
        .iter()
        .chain(std::iter::once(&clicked))
        .filter(|&&i| i < p.len());
    let (mut t0, mut t1) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut r0, mut r1) = (f32::INFINITY, f32::NEG_INFINITY);
    for &i in ends {
        let b = p.placement(i);
        t0 = t0.min(b.offset);
        t1 = t1.max(b.offset + b.dur.max(0.0));
        r0 = r0.min(p.row(i));
        r1 = r1.max(p.row(i));
    }
    if t0 > t1 {
        return Vec::new();
    }
    let mut out = in_rect(p, t0, t1, r0, r1);
    if !out.contains(&clicked) {
        out.push(clicked);
    }
    out
}

/// **A row, snapped to `step`**: the nearest multiple of it, or the row as it
/// is when `step` is 0 -- a lane's tracks and a roll's semitones are whole
/// rows, and a roll in hertz has none, since its axis is continuous.
pub fn snap_row(row: f32, step: f32) -> f32 {
    if step > 0.0 {
        (row / step).round() * step
    } else {
        row
    }
}

/// Move a block of boxes rigidly from a press-time snapshot: `orig` is
/// `(index, offset, row)` per selected box, `dt`/`dr` the drag deltas, and
/// `step` what a row snaps to ([`snap_row`]).
///
/// The deltas are clamped **as one** -- no offset below zero, no tail past
/// `limit`, no row outside `rows` -- so the block stops at an edge instead of
/// folding against it. Durations are kept: a block move never resizes anything.
pub fn move_block<P: Placements + ?Sized>(
    p: &mut P,
    orig: &[(usize, f64, f32)],
    dt: f64,
    dr: f32,
    rows: (f32, f32),
    step: f32,
    limit: Limit,
) {
    if orig.is_empty() {
        return;
    }
    let (lo, hi) = rows;
    let min_start = orig
        .iter()
        .map(|(_, s, _)| *s)
        .fold(f64::INFINITY, f64::min);
    // The block's far end is its last **tail**, so it stops where a single box
    // would. Read from the snapshot's offsets and the boxes' current durations:
    // a block move never touches a duration.
    let max_end = orig
        .iter()
        .filter(|(i, _, _)| *i < p.len())
        .map(|(i, s, _)| s + p.placement(*i).dur.max(0.0))
        .fold(f64::NEG_INFINITY, f64::max);
    // The near edge is applied last, so a block longer than the whole domain
    // pins to zero rather than to a negative offset -- the same choice a single
    // over-long box makes.
    let dt = match limit {
        Some(l) if max_end.is_finite() => dt.min(l - max_end).max(-min_start),
        _ => dt.max(-min_start),
    };
    let (min_r, max_r) = orig
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), (_, _, r)| {
            (a.min(snap_row(*r, step)), b.max(snap_row(*r, step)))
        });
    // A block already wider than the window cannot move rigidly across rows.
    let dr = if lo - min_r <= hi - max_r {
        snap_row(dr, step).clamp(lo - min_r, hi - max_r)
    } else {
        0.0
    };
    for (i, s, r) in orig {
        if *i < p.len() {
            let b = p.placement(*i);
            p.set_placement(
                *i,
                Placement {
                    offset: s + dt,
                    ..b
                },
            );
            // The delta is what snaps, not the row: a row that sits off the
            // grid -- a note with a bend -- keeps how far off it is, and it is
            // its step, not the bend, that is held inside the rows.
            let moved = *r + dr;
            let row = if step > 0.0 {
                let on = snap_row(moved, step);
                on.clamp(lo, hi) + (moved - on)
            } else {
                moved.clamp(lo, hi)
            };
            p.set_row(*i, row);
        }
    }
}

/// **Resize a block of boxes by one box's edge**, from a press-time
/// snapshot: `orig` is `(index, placement)` per box, the grabbed one first.
/// The grabbed box's `part` is pulled to `target` as [`drag`] pulls it, on
/// the grid, and every other box's same edge travels as far, off the grid --
/// each held by its own floor and by the domain, so one box stopping does not
/// stop the rest. A body is no edge, and moves nothing here.
pub fn resize_block<P: Placements + ?Sized>(
    p: &mut P,
    orig: &[(usize, Placement)],
    part: Part,
    target: f64,
    bounds: Bounds,
) {
    let Some(&(lead, held)) = orig.first() else {
        return;
    };
    if part == Part::Body || lead >= p.len() {
        return;
    }
    let edge = |b: Placement| match part {
        Part::Start => b.offset,
        _ => b.offset + b.dur,
    };
    let placed = drag(part, target, held, Contents::default(), bounds.clone());
    let travel = edge(placed) - edge(held);
    let free = Bounds {
        grid: Grid::None,
        ..bounds
    };
    for &(i, was) in orig {
        if i >= p.len() {
            continue;
        }
        let now = if i == lead {
            placed
        } else {
            drag(
                part,
                edge(was) + travel,
                was,
                Contents::default(),
                free.clone(),
            )
        };
        p.set_placement(i, now);
    }
}

/// Quantize box onsets to the `grid`: each box's snap point (its start, for a
/// box that names none) snaps to the nearest grid line, durations untouched. `indices` picks the boxes (the selection); empty
/// quantizes them all. No grid is a no-op. Returns whether anything moved.
pub fn quantize<P: Placements + ?Sized>(p: &mut P, indices: &[usize], grid: &Grid) -> bool {
    if !grid.is_set() {
        return false;
    }
    let mut moved = false;
    let mut apply = |p: &mut P, i: usize| {
        if i >= p.len() {
            return;
        }
        let b = p.placement(i);
        let snap = p.contents(i).snap;
        let offset = (grid.snap(b.offset + snap) - snap).max(0.0);
        if offset != b.offset {
            moved = true;
            p.set_placement(i, Placement { offset, ..b });
        }
    };
    if indices.is_empty() {
        for i in 0..p.len() {
            apply(p, i);
        }
    } else {
        for &i in indices {
            apply(p, i);
        }
    }
    moved
}

/// **What a verb needs of whoever holds the boxes**, beside where each one is.
///
/// Named for the holder rather than for the boxes because that is what an
/// implementor is: a roll's list of notes, a multitrack, the next structure
/// with a time axis under it.
///
/// [`Placements`] answers *where a box is* and is enough for everything that
/// moves one: a drag, a marquee, a rigid block, a quantize. A **verb over a
/// selection** -- cut these, drop those -- needs the two questions that one does
/// not ask, because they are about the list rather than about a box: make
/// another one, and take these away.
///
/// They are two methods and not four because the rest of what a new box needs
/// is the holder's own and nothing general can state it: a clip is minted with
/// a name nothing else answers to, a note carries the pitch and velocity of the
/// one it came from. So [`duplicate`](Holder::duplicate) is *"another one of
/// that"* and the caller then writes where it goes, which is the only part a
/// verb knows.
pub trait Holder: Placements {
    /// **Another box like `i`**, appended, with whatever identity a new box
    /// gets here -- and `None` where there is nothing at `i` to copy.
    ///
    /// Appended rather than inserted so that every index a caller is holding
    /// still means the same box: a verb over a selection is walking one.
    fn duplicate(&mut self, i: usize) -> Option<usize>;

    /// **Drops the named boxes.** Any order, repeats allowed; what is left
    /// keeps its relative order, so an index outside the set shifts down by
    /// however many left before it.
    fn discard(&mut self, indices: &[usize]);
}

/// The indices given as a set: sorted, deduplicated, and with whatever is not
/// there dropped. What every verb starts from, because a selection is a hand's
/// and may hold the same box twice or a box that has since gone.
fn targets<P: Holder + ?Sized>(p: &P, indices: &[usize]) -> Vec<usize> {
    let mut t: Vec<usize> = indices.iter().copied().filter(|&i| i < p.len()).collect();
    t.sort_unstable();
    t.dedup();
    t
}

/// **Cut every held box at `at`**, keeping both halves in the hand.
///
/// The window over the contents moves with the cut ([`split_at`] is the
/// arithmetic), so the second half reads on from where the first stopped rather
/// than from its source's start -- which is what makes a split and a join
/// inverses over material and not only over rectangles.
///
/// Returns the selection that is left: every head and every tail, and **empty
/// when nothing was cut**, which is the answer a caller refuses out loud with.
/// A box the cut falls outside of is not an error and not a refusal on its own
/// -- a selection may hold boxes the cursor is nowhere near, and the ones it is
/// inside are still cut.
pub fn split<P: Holder + ?Sized>(p: &mut P, held: &[usize], at: f64) -> Vec<usize> {
    let mut out = Vec::new();
    for i in targets(p, held) {
        let Some((head, tail)) = split_at(p.placement(i), at) else {
            continue;
        };
        let Some(second) = p.duplicate(i) else {
            continue;
        };
        p.set_placement(i, head);
        p.set_placement(second, tail);
        out.push(i);
        out.push(second);
    }
    out
}

/// **Drops the held boxes**, answering whether any were there to drop.
///
/// The whole of what Delete is over a stack of boxes, and the reason it is here
/// rather than written per holder: the two that had it disagreed about nothing
/// except which list they walked backwards.
pub fn discard<P: Holder + ?Sized>(p: &mut P, held: &[usize]) -> bool {
    let held = targets(p, held);
    if held.is_empty() {
        return false;
    }
    p.discard(&held);
    true
}

/// **Where a block goes when it is put down at `at`**: the offset each box
/// takes so that the earliest of them lands there and the rest keep their
/// distances from it.
///
/// A pasted block is the same block, which is the whole rule -- in time here,
/// and in rows wherever rows mean something to the holder. `None` for an empty
/// block, which is not a paste.
pub fn rebased(offsets: &[f64], at: f64) -> Option<Vec<f64>> {
    let first = offsets.iter().copied().fold(f64::INFINITY, f64::min);
    if !first.is_finite() {
        return None;
    }
    Some(
        offsets
            .iter()
            .map(|o| (o - first + at).max(0.0))
            .collect::<Vec<_>>(),
    )
}

/// The selection re-mapped after the box at `removed` left the list: the
/// removed index drops out, higher indices shift down one.
pub fn selection_after_removal(selected: &[usize], removed: usize) -> Vec<usize> {
    selected
        .iter()
        .filter(|&&i| i != removed)
        .map(|&i| if i > removed { i - 1 } else { i })
        .collect()
}

/// Toggle a box in or out of the selection (Ctrl+click: a non-rectangular
/// selection built one box at a time).
pub fn toggle_selected(selected: &mut Vec<usize>, index: usize) {
    match selected.iter().position(|&i| i == index) {
        Some(p) => {
            selected.remove(p);
        }
        None => selected.push(index),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A holder that is neither a roll nor a multitrack: the verbs are written
    /// against [`Holder`] and nothing else, and this is what says so -- if one of
    /// them ever reaches for something a clip or a note happens to have, it
    /// stops compiling here first.
    #[derive(Default)]
    struct Stack {
        boxes: Vec<(Placement, f32, char)>,
    }

    impl Placements for Stack {
        fn len(&self) -> usize {
            self.boxes.len()
        }
        fn placement(&self, i: usize) -> Placement {
            self.boxes[i].0
        }
        fn set_placement(&mut self, i: usize, p: Placement) {
            self.boxes[i].0 = p;
        }
        fn row(&self, i: usize) -> f32 {
            self.boxes[i].1
        }
        fn set_row(&mut self, i: usize, r: f32) {
            self.boxes[i].1 = r;
        }
    }

    impl Holder for Stack {
        fn duplicate(&mut self, i: usize) -> Option<usize> {
            let it = *self.boxes.get(i)?;
            self.boxes.push(it);
            Some(self.boxes.len() - 1)
        }
        fn discard(&mut self, indices: &[usize]) {
            let mut held = indices.to_vec();
            held.sort_unstable();
            held.dedup();
            for i in held.into_iter().rev() {
                self.boxes.remove(i);
            }
        }
    }

    /// **A box quantizes by its snap point**, not its start: the instant of
    /// it that names lands on the grid, the box around it.
    #[test]
    fn a_box_quantizes_by_its_snap_point() {
        struct Snapped(Stack);
        impl Placements for Snapped {
            fn len(&self) -> usize {
                self.0.len()
            }
            fn placement(&self, i: usize) -> Placement {
                self.0.placement(i)
            }
            fn set_placement(&mut self, i: usize, p: Placement) {
                self.0.set_placement(i, p);
            }
            fn row(&self, i: usize) -> f32 {
                self.0.row(i)
            }
            fn set_row(&mut self, i: usize, r: f32) {
                self.0.set_row(i, r);
            }
            fn contents(&self, _i: usize) -> Contents {
                Contents {
                    snap: 3.0,
                    ..Contents::default()
                }
            }
        }
        let mut held = Snapped(Stack {
            boxes: vec![(
                Placement {
                    offset: 18.0,
                    dur: 10.0,
                    start: 0.0,
                },
                0.0,
                'a',
            )],
        });
        assert!(quantize(&mut held, &[], &Grid::Units(10.0)));
        assert_eq!(held.placement(0).offset, 17.0, "its snap point at 20");
    }

    fn stack() -> Stack {
        Stack {
            boxes: vec![
                (
                    Placement {
                        offset: 0.0,
                        dur: 200.0,
                        start: 1000.0,
                    },
                    0.0,
                    'a',
                ),
                (
                    Placement {
                        offset: 400.0,
                        dur: 100.0,
                        start: 0.0,
                    },
                    1.0,
                    'b',
                ),
            ],
        }
    }

    /// A cut moves the window over the contents with it, so the tail reads on
    /// from where the head stopped -- which is what makes a split and a join
    /// inverses over material rather than over rectangles only.
    #[test]
    fn a_split_leaves_both_halves_in_hand_and_the_tail_reads_on() {
        let mut s = stack();
        let cut = split(&mut s, &[0, 1], 50.0);
        assert_eq!(cut, vec![0, 2], "the box it cut, and the one it made");
        assert_eq!(s.boxes[0].0.dur, 50.0);
        assert_eq!(s.boxes[2].0.offset, 50.0);
        assert_eq!(s.boxes[2].0.dur, 150.0);
        assert_eq!(s.boxes[2].0.start, 1050.0, "it reads on from the head");
        assert_eq!(s.boxes[2].2, 'a', "and it is still that box");
        assert_eq!(s.boxes[1].2, 'b', "the box the cut fell outside of stands");
    }

    /// A verb that acted on nothing answers so, which is what a caller refuses
    /// out loud with instead of returning the silence that reads as a dead key.
    #[test]
    fn a_verb_with_nothing_to_act_on_says_it_did_nothing() {
        let mut s = stack();
        assert!(split(&mut s, &[0], 900.0).is_empty(), "outside the box");
        assert!(!discard(&mut s, &[]), "nothing held");
        assert!(!discard(&mut s, &[9]), "nor anything that is not there");
        assert!(discard(&mut s, &[0, 0]), "a repeat is one box");
        assert_eq!(s.boxes.len(), 1);
        assert_eq!(s.boxes[0].2, 'b');
    }

    /// A pasted block is the same block: the earliest lands where it is put and
    /// the rest keep their distances from it.
    #[test]
    fn a_block_put_down_keeps_its_own_shape() {
        assert_eq!(
            rebased(&[400.0, 100.0, 300.0], 1000.0),
            Some(vec![1300.0, 1000.0, 1200.0])
        );
        assert_eq!(rebased(&[100.0], 0.0), Some(vec![0.0]));
        assert_eq!(rebased(&[], 10.0), None, "an empty block is not a paste");
    }

    #[test]
    fn a_block_resized_by_one_edge_moves_every_edge_as_far() {
        let mut stack = Stack {
            boxes: vec![
                (
                    Placement {
                        offset: 0.0,
                        dur: 100.0,
                        start: 0.0,
                    },
                    0.0,
                    'a',
                ),
                (
                    Placement {
                        offset: 200.0,
                        dur: 10.0,
                        start: 0.0,
                    },
                    1.0,
                    'b',
                ),
            ],
        };
        let orig: Vec<(usize, Placement)> = (0..2).map(|i| (i, stack.placement(i))).collect();
        let bounds = Bounds {
            min_dur: 5.0,
            ..Bounds::default()
        };
        // the first's start pulled 50 later: the second can only lose 5
        resize_block(&mut stack, &orig, Part::Start, 50.0, bounds);
        assert_eq!(stack.placement(0).offset, 50.0);
        assert_eq!(stack.placement(0).dur, 50.0);
        assert_eq!(stack.placement(1).dur, 5.0, "held at its floor");
        assert_eq!(stack.placement(1).offset + stack.placement(1).dur, 210.0);
    }

    /// **The relative grid keeps what is off a line as far off it**: a box
    /// at 3 on a grid of 10 moves to 23, not to 20; on a beat grid, by whole
    /// beats of the map.
    #[test]
    fn the_relative_grid_moves_by_whole_steps_from_where_it_was() {
        assert_eq!(Grid::units(10.0).snap_from(3.0, 27.0), 23.0);
        assert_eq!(Grid::units(10.0).snap(27.0), 30.0);
        // two beats a second: a beat is 500 units at 1000 a second
        let map = Arc::new(TempoMap::new(2.0));
        let beats = Grid::beats(1.0, Default::default(), map, 1000.0);
        assert!((beats.snap_from(100.0, 1180.0) - 1100.0).abs() < 1e-9);
    }
}
