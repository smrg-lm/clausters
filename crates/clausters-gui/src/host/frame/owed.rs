//! **What a view owes at the zoom it is shown at**: the span of samples, the
//! texture or the columns it has not got yet for the window it draws, so a
//! front asks for exactly that and nothing finer than the screen.

use super::*;
use crate::spectrogram::tiles::{Grid, Index, Shown, Whole};

/// **What the view could not draw, and in what shape** -- or `None` when it
/// answered for everything it showed.
///
/// A column finer than the summary's base bucket can only come from something
/// finer than the summary: a view holding neither draws the bucket, which is
/// the honest picture and one the eye has stopped getting anything new from.
/// So something is owed only when the view is zoomed past its summary over a
/// span nothing it holds answers for: not zoomed out (the summary *is* the
/// answer), and not answered already (mapped samples, a whole owned buffer, a
/// window over this span, a finer grid over this span).
///
/// **Which shape is owed is a question about the zoom alone**, and it is
/// [`Owed`]'s whole subject: zoomed out the picture is min/max columns, which a
/// finer *summary* answers in one reply of a few kilobytes; zoomed in far
/// enough the summary stops being cheaper than the samples it describes -- and
/// past that the trace is the polyline through the samples, where only the
/// samples will do. [`detail_bucket`] draws the line and picks the grid: a
/// column holds two buckets or more, so the position error of the fold stays
/// under half a column, and the bucket is coarsened until the whole span fits
/// one grid, because a second grid would replace the first rather than extend
/// it.
///
/// **The span asked reaches half a view past either edge** ([`OWED_REACH`]),
/// and it is asked again once the view comes within a quarter of a view of
/// the edge of what is held ([`OWED_NEAR`]). A pan reveals what is beside
/// the view, and what is beside it was being drawn from the coarsest summary
/// there is until a reply came -- over a long take a block of seconds,
/// drawn where the music is, at every step of a pan. Held a little past the
/// view, a pan at a hand's pace stays inside what is held while the next
/// span comes, which is the same margin the columns of a spectrogram keep.
///
/// **A take still being written is asked for what is behind the frontier, and
/// never for what is past it** (`written`, the `fills` prop's frontier). Past
/// it there is nothing to read: the buffer holds the zeros it was allocated
/// with, and a run or a bucket over them would claim measured silence over
/// audio that has not arrived. Behind it the samples are **final** -- a recorder
/// writes forward and does not come back, and the frontier is what the writer
/// says it has already written -- so a span that ends there is as readable as
/// any other, and a page zoomed past its summary sees the samples rather than
/// the bucket the stream reports.
///
/// This is what makes a page's zoom the window's: natively the samples are the
/// mapped cells, so a view answers for any span with nothing told to it and
/// this function returns `None` on `covers` alone. A client that cannot map
/// took the same picture only down to the bucket, because `fills` was reading
/// as *this take is not readable* rather than as *this much of it exists*.
pub(super) fn owed(
    view: &WaveformView,
    nav: &View,
    width: f64,
    written: Option<u64>,
    reach: Reach,
) -> Option<Owed> {
    let data = view.data();
    let total = data.total_samples();
    if width <= 0.0 || nav.len <= 0.0 || total == 0 {
        return None;
    }
    let per_px = nav.len / width;
    let base = data.base_bucket();
    if per_px >= base as f64 {
        return None; // the summary answers at this zoom, exactly as it should
    }
    // The view and `reach` frames past either edge, clamped to the samples.
    // The frontier is the ceiling, and it is the only thing `fills` does here.
    // No margin under it: the frames the report counts were written before it
    // was measured, so the last of them is as settled as the first. The margin
    // that would be needed is *above* -- which is not a margin but the clamp
    // itself, since what the report has not counted yet may not be there.
    let span = |(before, after): (f64, f64)| {
        let a = ((nav.start - nav.len * before).floor().max(0.0) as usize).min(total);
        let b = ((nav.start + nav.len * (1.0 + after)).ceil().max(0.0) as usize).clamp(a, total);
        (a, written.map_or(b, |w| b.min(w as usize)))
    };
    let seen = span((0.0, 0.0));
    if seen.1 <= seen.0 {
        return None;
    }
    let near = span(reach.near());
    if data.covers(near.0, near.1) {
        return None;
    }
    let (a, b) = span(reach.far());
    match detail_bucket(per_px, b - a, base) {
        Some(bucket) if !data.detail_covers(near.0, near.1, per_px) => {
            Some(Owed::Summary { a, b, bucket, seen })
        }
        Some(_) => None,
        None => Some(Owed::Samples { a, b }),
    }
}

/// The most frames a texture over a summary asks back at once: about
/// forty seconds at 48 kHz. Wider, the run around the view's middle is
/// analyzed, and the rest of the view waits for a zoom.
pub(crate) const TEXTURE_SPAN: usize = 1 << 21;

/// **The samples a texture over a summary owes the view `nav`**, or `None`
/// when what it holds covers it.
///
/// A summary is peaks, and peaks are no spectrum: a view that cannot map
/// its samples (a page, a remote server) drew its trace from the summary at
/// any zoom and its spectrogram from nothing. So a view that draws a
/// texture asks the run around what it shows whatever the zoom, as
/// [`owed()`] asks it only past the summary's bucket, and analyzes that run
/// where it lies. A list asks its tiles instead ([`tiles_owed`]).
pub(crate) fn texture_owed(
    view: &WaveformView,
    nav: &View,
    written: Option<u64>,
    reach: Reach,
) -> Option<Owed> {
    let data = view.data();
    let total = data.total_samples();
    if nav.len <= 0.0 || total == 0 {
        return None;
    }
    // the view and `reach` frames past either edge, clamped to what is
    // written, and no wider than [`TEXTURE_SPAN`] about the view's middle
    let middle = (nav.start + nav.len * 0.5).max(0.0) as usize;
    let span = |(before, after): (f64, f64)| {
        let a = ((nav.start - nav.len * before).floor().max(0.0) as usize).min(total);
        let b = ((nav.start + nav.len * (1.0 + after)).ceil().max(0.0) as usize).clamp(a, total);
        let (a, b) = if b - a > TEXTURE_SPAN {
            let a = middle
                .saturating_sub(TEXTURE_SPAN / 2)
                .min(total.saturating_sub(TEXTURE_SPAN));
            (a, (a + TEXTURE_SPAN).min(total))
        } else {
            (a, b)
        };
        (a, written.map_or(b, |w| b.min(w as usize).max(a)))
    };
    let near = span(reach.near());
    if near.1 <= near.0 || data.covers(near.0, near.1) {
        return None;
    }
    let (a, b) = span(reach.far());
    Some(Owed::Run { a, b })
}

/// **The tiles a texture of a list owes the view `nav`**, `width` pixels wide
/// over the part `y` of its frequency axis, or `None` when it holds them:
/// what [`tiles_owed_of`] says of the tiles it has of the analysis `look` asks
/// for. A transform in memory owes none.
pub(crate) fn tiles_owed(
    slot: &SpectrogramSlot,
    nav: &View,
    width: f64,
    look: &crate::host::widget::element::TextureLook,
    y: (f64, f64),
    reach: Reach,
) -> Option<Owed> {
    let stale = slot.stale.get();
    let (grid, shown) = shown_of(slot, nav, width, look, y)?;
    // what it has of the take as it was is nothing of the take as it is
    let held = if stale.is_none() {
        slot.view.held(&grid)
    } else {
        None
    };
    let worth = look.keep
        && grid.summary_bytes(slot.view.channels()) <= crate::host::disk::answer::BUILT_BYTES;
    tiles_owed_of(
        &grid,
        held,
        (stale.is_some(), worth),
        look.keep,
        &shown,
        reach,
    )
}

/// The grid of the analysis `look` asks for over the take as it is now, and
/// what the view `nav` shows of it. `None` for a transform in memory.
fn shown_of(
    slot: &SpectrogramSlot,
    nav: &View,
    width: f64,
    look: &crate::host::widget::element::TextureLook,
    y: (f64, f64),
) -> Option<(Grid, Shown)> {
    let list = slot.view.list()?;
    let total = slot.stale.get().unwrap_or(list.total);
    let grid = Grid::of_take(look.analysis, list.sample_rate, total);
    let shown = Shown {
        start: nav.start,
        len: nav.len,
        width,
        bins: crate::spectrogram::bins_shown(&grid, look.freq_scale, look.tuning, y),
    };
    Some((grid, shown))
}

/// **Whether nothing drawn is of what the view `nav` shows**: the tiles held
/// are of the take before an edit or of another analysis, or none of them
/// lies in the view.
pub(crate) fn behind(
    slot: &SpectrogramSlot,
    nav: &View,
    width: f64,
    look: &crate::host::widget::element::TextureLook,
    y: (f64, f64),
) -> bool {
    let Some((grid, shown)) = shown_of(slot, nav, width, look, y) else {
        return false;
    };
    slot.stale.get().is_some()
        || (slot.view.held(&grid)).is_none_or(|held| {
            let drawn = held.draw(&grid, &shown);
            drawn.map.iter().all(|entry| *entry == tiles::MISSING)
        })
}

/// [`tiles_owed`] over `grid`, with the tiles `held` of it, `None` where what
/// is drawn is of another analysis or of the take before an edit.
///
/// A picture of a list is two: **the span shown**, at about a column to the
/// pixel and never finer than the analysis's own hop, since a column narrower
/// than that would be one more window a few frames from the last, which
/// measures nothing a window on the analysis's grid did not; and **the whole
/// take**, coarse, which is drawn wherever nothing finer is held. What is on
/// screen is owed first and then what is beside it ([`Reach`]), so a pan or a
/// zoom out at a hand's pace finds its tiles here.
///
/// The whole take comes ahead of the view where the files have it summarized,
/// which answers it in a few milliseconds, and after an edit, whose windows
/// the answerer mostly holds already and whose old picture would be drawn at
/// the old length. It comes last where a summary of the analysis is being
/// kept (`worth`), which it waits for and is then read from. Any other
/// analysis reads and analyzes every frame of the take for it, so it is never
/// owed but by a view that shows all of it.
pub(crate) fn tiles_owed_of(
    grid: &Grid,
    held: Option<&Index>,
    (edited, worth): (bool, bool),
    keep: bool,
    shown: &Shown,
    reach: Reach,
) -> Option<Owed> {
    let whole = if edited || grid.summarized() {
        Whole::First
    } else if worth {
        Whole::Last
    } else {
        Whole::Never
    };
    let run = grid.owed(shown, (reach.first(), reach.far()), whole, |tile| {
        held.is_some_and(|index| index.holds(tile))
    })?;
    Some(Owed::Tiles(crate::host::columns::TileRun {
        grid: *grid,
        run,
        keep,
        together: held.is_none(),
    }))
}

/// **How far past either edge of a view what it is owed reaches**, in views.
pub(super) const OWED_REACH: f64 = 0.5;

/// **How close to the edge of what it holds a view may come** before the
/// next span is asked, in views: under [`OWED_REACH`], so the next span is on
/// its way while the one held still covers what is on screen.
pub(super) const OWED_NEAR: f64 = 0.25;

/// **Where past a view what it is owed reaches**: [`OWED_REACH`] past
/// either edge for a view a hand moves, which may go either way, and two
/// views past the edge a view that follows the playing cursor moves
/// toward, and nothing behind it. A following view goes forward only, and
/// a page at a time it moves a whole view at once: it holds the next page
/// whole before it turns ([`Self::near`]), so a page turned is drawn from
/// what is held and the one after it is asked while it is shown, where a
/// reach of half a view left half of every page to come after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Reach {
    /// Past both edges alike.
    Around,
    /// Past the edge the view moves toward, the later one.
    Ahead,
}

impl Reach {
    /// The reach a view on group `key` asks with, from how the group follows.
    pub(crate) fn of(timelines: &crate::host::timeline::TimelineGroups, key: GroupKey) -> Self {
        let follows = timelines
            .follows
            .get(&key)
            .is_some_and(|f| f.mode != crate::host::timeline::Follow::Off);
        if follows { Self::Ahead } else { Self::Around }
    }

    /// Before and after the view, in views, what is asked reaches.
    fn far(self) -> (f64, f64) {
        match self {
            Self::Around => (OWED_REACH, OWED_REACH),
            Self::Ahead => (0.0, 4.0 * OWED_REACH),
        }
    }

    /// Before and after the view, in views, what is asked first reaches
    /// when nothing held draws the view: the view alone where a hand moves
    /// it, and [`OWED_REACH`] ahead where it follows, since it moves on
    /// while the columns come. What is held then falls short of
    /// [`Self::near`], so the far span is asked as soon as it lands.
    fn first(self) -> (f64, f64) {
        match self {
            Self::Around => (0.0, 0.0),
            Self::Ahead => (0.0, OWED_REACH),
        }
    }

    /// Before and after the view, in views, what is held has to reach for
    /// nothing to be asked: the same share of each side's reach.
    fn near(self) -> (f64, f64) {
        let (before, after) = self.far();
        let share = OWED_NEAR / OWED_REACH;
        (before * share, after * share)
    }
}

/// **How many buckets one detail grid may hold**: what bounds the span one
/// grid summarizes. A grid comes over as many replies as it needs (a reply is
/// 8 KiB, `docs/schemas.md`) and is handed to the view whole, so this is a
/// bound on the grid's cost -- two dozen replies of stereo at most from a
/// server, one from the host's own answer over a list -- and not on one
/// reply. It holds a span two views wide ([`OWED_REACH`]) at two buckets a
/// column on a window a few thousand pixels wide; the three views a view
/// that follows asks ([`Reach`]) are summarized a bucket coarser there.
pub(super) const DETAIL_GRID_BUCKETS: usize = 8192;

/// **The grid to ask for a span of `span` frames at `per_px` samples a pixel**,
/// or `None` where no summary is worth asking for and the samples are the
/// answer.
///
/// Two rules meet here. The picture wants **two buckets a column or more**, so
/// the fold's position error stays under half a pixel -- one bucket a column
/// would put it at a whole one, which is the resolution the coarse summary
/// already has and the reason this is being asked for at all. And the span has
/// to fit **one grid**: a detail grid is replaced rather than extended (one
/// grid per view, like one window per view), so a span that would need more
/// than [`DETAIL_GRID_BUCKETS`] is summarized at a coarser bucket instead,
/// which is still finer than the view's own.
///
/// It returns a power of two so a zoom holds still: a grid at `bucket` answers
/// every column from `bucket` samples wide upwards (the levels above it are the
/// same pyramid), so zooming *out* is free and zooming *in* asks again only
/// after a factor of two.
pub(super) fn detail_bucket(per_px: f64, span: usize, base: usize) -> Option<usize> {
    // Two buckets to a column, and never finer than a summary is worth.
    let target = per_px * 0.5;
    if span == 0 || target < MIN_DETAIL_BUCKET as f64 {
        return None;
    }
    let mut bucket = MIN_DETAIL_BUCKET;
    while (bucket * 2) as f64 <= target {
        bucket *= 2;
    }
    // Coarsened until one grid holds the whole span.
    while bucket < base && span.div_ceil(bucket) > DETAIL_GRID_BUCKETS {
        bucket *= 2;
    }
    (bucket < base).then_some(bucket)
}

/// **The bucket below which a summary is not worth asking for**, and the number
/// is the wire's own. A bucket is three floats (min, max, mean square) where a
/// sample is one, so a grid only pays where a bucket holds *well* more than
/// three samples: at four it carries three quarters of what it describes, which
/// is no saving at all for a second grid to keep, and at sixteen it carries a
/// fifth. Below that the samples are both nearly as cheap and **exact**, and
/// they answer every deeper zoom as well -- a grid answers only down to its own
/// bucket.
///
/// With a column holding two buckets or more, this puts the crossing at about
/// **thirty-two samples a pixel**: coarser than that a view asks for the grid,
/// finer than it a view reads the samples and keeps them.
pub(super) const MIN_DETAIL_BUCKET: usize = 16;
