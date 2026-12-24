//! **One vertical axis for a pitch row and a lane**: the stack of horizontal
//! bands a timeline view places its boxes on.
//!
//! A semitone row in a piano roll and a lane in a multitrack are the same
//! structure -- a band of the vertical axis, holding boxes that share a time
//! axis with every other band -- and they differ in exactly one thing: a
//! chromatic roll's bands are all the same height, and a multitrack's are not.
//! So this is an **enum with two arms** rather than two modules: [`Uniform`]
//! for a roll (arithmetic, no storage at all) and [`Table`] for lanes (prefix
//! sums, `4(n+1)` bytes).
//!
//! [`Uniform`]: Bands::Uniform
//! [`Table`]: Bands::Table
//!
//! # Why an enum and not a trait object
//!
//! [`band`](Bands::band) is the call inside a draw loop -- once per row of
//! chrome, once per box -- and it was measured at 1.4-2.2 ns in **both** arms,
//! against ~49 ns per widget for the layout pass that runs beside it. The
//! `match` hoists out of the loop once per pass and the `Uniform` arm compiles
//! to the arithmetic that was written by hand before this module existed. A
//! `dyn` call would be the one thing that could not be hoisted.
//!
//! [`index_at`](Bands::index_at) -- the vertical hit-test, once per pointer
//! event -- is 2.3 ns uniform and 6-15 ns tabulated, growing logarithmically:
//! 60,000x the bands cost 2.1x the lookup. Against the 9.5-112 us a pointer
//! event already pays to lay the window out, the vertical lookup is 0.02%.
//!
//! # The two questions it does not answer
//!
//! A band's **index is not its identity**. A roll's row is derived from a pitch
//! domain: it exists with nothing in it, and its index *is* data (the pitch
//! travels in the payload). A lane is a thing that exists, with a node behind
//! it. So moving a note between rows changes a number in the same list, while
//! moving a clip between lanes reparents -- and that is the owner's business,
//! not this module's.
//!
//! And **the vertical is the container's, never the group's**. A roll linked to
//! a lane shares the time axis and nothing else: two views on one axis have
//! their own pitch windows, their own scroll and their own heights.

use std::ops::Range;

use clausters_gui_draw::rect::Rect;

/// A stack of horizontal bands, measured from the stack's own zero (a caller
/// adds its rectangle's `y`).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Bands {
    /// No bands at all -- a view whose rows have not arrived yet. Every question
    /// below answers about an empty stack rather than refusing.
    #[default]
    None,
    /// Every band the same height -- the chromatic roll. Holds **nothing**: the
    /// count and one height are the whole of it.
    Uniform { n: usize, h: f32 },
    /// Bands of their own heights -- the lanes of a multitrack. Stored as the
    /// `n + 1` **edges** rather than as `n` heights, so a band and a lookup are
    /// both a read instead of a running sum.
    Table { edges: Vec<f32> },
}

impl Bands {
    /// `n` bands of height `h`.
    pub fn uniform(n: usize, h: f32) -> Self {
        Bands::Uniform { n, h }
    }

    /// Bands of the given heights, in order. A negative height is read as zero:
    /// the edges must not run backwards, or every lookup below would be
    /// answering about a stack that cannot be drawn.
    pub fn table(heights: impl IntoIterator<Item = f32>) -> Self {
        let mut edges = vec![0.0];
        let mut y = 0.0;
        for h in heights {
            y += h.max(0.0);
            edges.push(y);
        }
        Bands::Table { edges }
    }

    /// How many bands there are.
    pub fn len(&self) -> usize {
        match self {
            Bands::None => 0,
            Bands::Uniform { n, .. } => *n,
            Bands::Table { edges } => edges.len().saturating_sub(1),
        }
    }

    /// Whether the stack is empty -- a view with no lanes, a roll with no rows.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How tall the whole stack is.
    pub fn total(&self) -> f32 {
        match self {
            Bands::None => 0.0,
            Bands::Uniform { n, h } => *n as f32 * h,
            Bands::Table { edges } => edges.last().copied().unwrap_or(0.0),
        }
    }

    /// Band `i` as `(y, height)` -- the draw loop's call. An index past the end
    /// answers with the stack's end and no height, rather than panicking: a
    /// drawing pass that has fallen out of step should draw nothing, not stop.
    pub fn band(&self, i: usize) -> (f32, f32) {
        match self {
            Bands::None => (0.0, 0.0),
            Bands::Uniform { n, h } => {
                if i >= *n {
                    (*n as f32 * h, 0.0)
                } else {
                    (i as f32 * h, *h)
                }
            }
            Bands::Table { edges } => match (edges.get(i), edges.get(i + 1)) {
                (Some(a), Some(b)) => (*a, b - a),
                _ => (self.total(), 0.0),
            },
        }
    }

    /// The band a position falls in -- **the vertical hit-test**. `None` above
    /// the first band or below the last.
    pub fn index_at(&self, y: f32) -> Option<usize> {
        if y < 0.0 || y >= self.total() {
            return None;
        }
        match self {
            Bands::None => None,
            Bands::Uniform { h, .. } => (*h > 0.0).then(|| (y / h) as usize),
            // The first edge strictly past `y`, less one: the band that holds
            // it. Binary, which is why a stack of half a million bands costs
            // twice a stack of eight rather than sixty thousand times.
            Bands::Table { edges } => edges.partition_point(|e| *e <= y).checked_sub(1),
        }
        .filter(|i| *i < self.len())
    }

    /// The half-open range of bands any part of `[y0, y1)` touches -- what a
    /// drawing pass iterates, so the chrome, the dividers and the labels are
    /// the same set of bands. Clamped to the stack; a reversed range comes back
    /// empty.
    pub fn window(&self, y0: f32, y1: f32) -> Range<usize> {
        let (y0, y1) = if y0 <= y1 { (y0, y1) } else { (y1, y0) };
        let n = self.len();
        let first = match self {
            Bands::None => 0,
            Bands::Uniform { h, .. } if *h > 0.0 => (y0 / h).floor().max(0.0) as usize,
            Bands::Uniform { .. } => 0,
            Bands::Table { edges } => edges.partition_point(|e| *e <= y0).saturating_sub(1),
        }
        .min(n);
        let last = match self {
            Bands::None => 0,
            Bands::Uniform { h, .. } if *h > 0.0 => (y1 / h).ceil().max(0.0) as usize,
            Bands::Uniform { .. } => 0,
            Bands::Table { edges } => edges.partition_point(|e| *e < y1),
        }
        .min(n);
        first..last.max(first)
    }

    /// The position of a **fractional** index: `at(0.0)` is the top of the
    /// first band, `at(1.5)` the middle of the second.
    ///
    /// This is what a continuous axis over the stack needs -- a note's pitch is
    /// a number before it is a row, and a bar half a semitone off is drawn half
    /// a row off. Clamped to the stack's own span at both ends.
    pub fn at(&self, i: f32) -> f32 {
        match self {
            Bands::None => 0.0,
            Bands::Uniform { n, h } => (i * h).clamp(0.0, *n as f32 * h),
            Bands::Table { .. } => {
                let n = self.len();
                if n == 0 {
                    return 0.0;
                }
                let whole = i.floor().clamp(0.0, (n - 1) as f32);
                let (y, h) = self.band(whole as usize);
                (y + (i - whole) * h).clamp(0.0, self.total())
            }
        }
    }

    /// The inverse of [`at`](Self::at): the fractional index a position falls
    /// at. Clamped to `[0, len]`.
    pub fn index_of(&self, y: f32) -> f32 {
        match self {
            Bands::None => 0.0,
            Bands::Uniform { n, h } if *h > 0.0 => (y / h).clamp(0.0, *n as f32),
            Bands::Uniform { .. } => 0.0,
            Bands::Table { .. } => {
                let n = self.len();
                if n == 0 || y <= 0.0 {
                    return 0.0;
                }
                if y >= self.total() {
                    return n as f32;
                }
                let i = self.index_at(y).unwrap_or(n - 1);
                let (top, h) = self.band(i);
                if h > 0.0 {
                    i as f32 + (y - top) / h
                } else {
                    i as f32
                }
            }
        }
    }
}

/// **A channel stack whose rows may be folded**: what a stacked signal view
/// lays its channels out by.
///
/// A folded row is a strip `strip` tall -- room for the channel's name and a
/// summary of its peaks -- and the open rows share what is left. An open row
/// is never shorter than `min`: a stack that does not fit is laid out at that
/// height, taller than its body, and seen from `scroll` pixels down. With
/// nothing folded and room enough it is exactly the even split the stack
/// always was.
///
/// A mask rather than a list, so it is `Copy` and travels with every geometry
/// question a frame asks: channels past the sixty-fourth do not fold.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Lanes {
    /// Bit `i` set: channel `i` is folded.
    pub folded: u64,
    /// A folded row's height.
    pub strip: f32,
    /// The least an open row is given before the stack scrolls; 0 for no
    /// floor.
    pub min: f32,
    /// How far down the stack the body shows, in pixels.
    pub scroll: f32,
    /// Bit `i` set: an edit does not act on channel `i`, which is drawn
    /// dimmed and outside the selection's band.
    pub aside: u64,
}

impl Lanes {
    /// The mask of `channels`, each index folded -- an index past the
    /// sixty-fourth is ignored.
    pub fn mask(channels: impl IntoIterator<Item = usize>) -> u64 {
        channels
            .into_iter()
            .filter(|c| *c < 64)
            .fold(0, |m, c| m | (1u64 << c))
    }

    /// Whether row `i` is folded.
    pub fn is_folded(&self, i: usize) -> bool {
        i < 64 && self.folded & (1u64 << i) != 0
    }

    /// Whether an edit does not act on row `i`.
    pub fn is_aside(&self, i: usize) -> bool {
        i < 64 && self.aside & (1u64 << i) != 0
    }

    /// The rows of a stack of `rows` in a body `h` tall, measured from the
    /// stack's own top (before the scroll).
    pub fn bands(&self, rows: usize, h: f32) -> Bands {
        let rows = rows.max(1);
        let folded = (0..rows).filter(|i| self.is_folded(*i)).count();
        if folded == 0 && (self.min <= 0.0 || h / rows as f32 >= self.min) {
            return Bands::uniform(rows, h / rows as f32);
        }
        let strip = self.strip.max(0.0).min(h / rows as f32);
        let open = rows - folded;
        let share = if open == 0 {
            0.0
        } else {
            ((h - strip * folded as f32) / open as f32).max(self.min)
        };
        Bands::table((0..rows).map(|i| if self.is_folded(i) { strip } else { share }))
    }

    /// How far the stack can be scrolled in a body `h` tall: what it is taller
    /// than the body by.
    pub fn overflow(&self, rows: usize, h: f32) -> f32 {
        (self.bands(rows, h).total() - h).max(0.0)
    }

    /// The scroll, clamped to what a body `h` tall can show.
    pub fn clamped(&self, rows: usize, h: f32) -> f32 {
        self.scroll.clamp(0.0, self.overflow(rows, h))
    }

    /// Row `ch` of a stack of `rows` in `body`, scrolled: it may lie partly or
    /// wholly outside the body, which the caller's scissor clips.
    pub fn rect(
        &self,
        body: clausters_gui_draw::rect::Rect,
        rows: usize,
        ch: usize,
    ) -> clausters_gui_draw::rect::Rect {
        let (y, h) = self.bands(rows, body.h).band(ch);
        let top = body.y + y - self.clamped(rows, body.h);
        clausters_gui_draw::rect::Rect::new(body.x, top, body.w, h)
    }

    /// **The rows inside a box** placed on somebody else's stack, at `floor`
    /// the least an open row is given: the same folds and strips, no scroll
    /// of their own (the stack the box sits on is what scrolls), or `None`
    /// when `rows` do not fit in `h` at that floor -- and the caller draws
    /// the channels another way rather than as lines too thin to read.
    pub fn placed(self, rows: usize, h: f32, floor: f32) -> Option<Lanes> {
        let at = Lanes {
            min: floor,
            scroll: 0.0,
            ..self
        };
        (at.overflow(rows, h) <= 0.0).then_some(at)
    }

    /// The row a position `y` in screen pixels falls in, clamped to the stack.
    pub fn at(&self, body: clausters_gui_draw::rect::Rect, rows: usize, y: f32) -> usize {
        let bands = self.bands(rows, body.h);
        let local = y - body.y + self.clamped(rows, body.h);
        bands
            .index_at(local.clamp(0.0, (bands.total() - 0.001).max(0.0)))
            .unwrap_or(0)
            .min(rows.max(1) - 1)
    }
}

/// The row channel `ch` of `channels` occupies inside `body` (stacked top to
/// bottom, no gap -- the divider line is overlay chrome).
///
/// The **third** row a view stacks, beside a roll's semitone and a
/// multitrack's lane, and the same structure: a band of the vertical axis. So
/// it is a [`Bands`] like the other two, on its uniform arm -- a channel stack
/// divides its body evenly because every channel is worth the same picture.
///
/// Same structure, **different word**: `lane` is the multitrack's, a track's
/// contents, and it is not this. The two were one name until the document
/// claimed the first.
pub(crate) fn channel_rect(body: Rect, channels: usize, ch: usize) -> Rect {
    let channels = channels.max(1);
    let (y, h) = Bands::uniform(channels, body.h / channels as f32).band(ch);
    Rect::new(body.x, body.y + y, body.w, h)
}

/// The stacked-channel index under window y `cy` (clamped into range).
pub(crate) fn channel_at(body: Rect, channels: usize, cy: f64) -> usize {
    let rel = ((cy - body.y as f64) / body.h.max(1.0) as f64).clamp(0.0, 1.0);
    ((rel * channels as f64) as usize).min(channels.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two arms answer the same questions about the same stack -- which is
    /// the whole claim: a roll's rows and a multitrack's lanes differ in
    /// storage and in nothing a caller asks.
    #[test]
    fn the_two_arms_agree_on_a_stack_they_can_both_describe() {
        let uniform = Bands::uniform(4, 10.0);
        let table = Bands::table([10.0; 4]);
        for i in 0..4 {
            assert_eq!(uniform.band(i), table.band(i), "band {i}");
        }
        for y in [-1.0, 0.0, 9.9, 10.0, 25.0, 39.9, 40.0, 100.0] {
            assert_eq!(uniform.index_at(y), table.index_at(y), "index_at {y}");
            assert!((uniform.index_of(y) - table.index_of(y)).abs() < 1e-4);
            assert_eq!(uniform.at(y / 10.0), table.at(y / 10.0));
        }
        assert_eq!(uniform.window(12.0, 31.0), table.window(12.0, 31.0));
        assert_eq!(uniform.total(), table.total());
    }

    /// A band is `[y, y + h)`: the position on an edge belongs to the band
    /// below it, and the bottom of the stack belongs to nothing.
    #[test]
    fn a_band_holds_its_own_top_edge_and_not_the_next_one() {
        let b = Bands::table([20.0, 5.0, 40.0]);
        assert_eq!(b.band(0), (0.0, 20.0));
        assert_eq!(b.band(1), (20.0, 5.0));
        assert_eq!(b.band(2), (25.0, 40.0));
        assert_eq!(b.index_at(0.0), Some(0));
        assert_eq!(b.index_at(19.99), Some(0));
        assert_eq!(b.index_at(20.0), Some(1));
        assert_eq!(b.index_at(25.0), Some(2));
        assert_eq!(b.index_at(-0.01), None);
        assert_eq!(b.index_at(65.0), None, "the stack's own end is past it");
        assert_eq!(b.total(), 65.0);
    }

    /// The window is what a drawing pass iterates: every band any part of the
    /// span touches, and nothing outside the stack.
    #[test]
    fn the_window_takes_every_band_the_span_touches() {
        let b = Bands::table([20.0, 5.0, 40.0]);
        assert_eq!(b.window(0.0, 65.0), 0..3);
        assert_eq!(b.window(21.0, 22.0), 1..2);
        assert_eq!(b.window(19.0, 26.0), 0..3, "half of three bands");
        assert_eq!(b.window(-100.0, 1.0), 0..1);
        assert_eq!(b.window(100.0, 200.0), 3..3);
        // A reversed span is a sweep dragged upwards, and means the same thing.
        assert_eq!(b.window(26.0, 19.0), b.window(19.0, 26.0));
    }

    /// A fractional index and a position are inverses, in both arms -- what a
    /// pitch axis needs, since a pitch is a number before it is a row.
    #[test]
    fn a_fractional_index_and_a_position_are_inverses() {
        for b in [Bands::uniform(8, 12.5), Bands::table([5.0, 30.0, 65.0])] {
            for i in [0.0, 0.5, 1.0, 1.75, 2.0] {
                let round = b.index_of(b.at(i));
                assert!((round - i).abs() < 1e-3, "{b:?}: {i} -> {round}");
            }
        }
    }

    /// A stack with nothing in it answers every question without panicking:
    /// a view whose lanes have not arrived yet is drawn empty, not crashed.
    #[test]
    fn an_empty_stack_answers_everything() {
        for b in [Bands::None, Bands::uniform(0, 10.0), Bands::table([])] {
            assert!(b.is_empty());
            assert_eq!(b.total(), 0.0);
            assert_eq!(b.band(0), (0.0, 0.0));
            assert_eq!(b.index_at(0.0), None);
            assert_eq!(b.window(0.0, 100.0), 0..0);
            assert_eq!(b.at(3.0), 0.0);
            assert_eq!(b.index_of(3.0), 0.0);
        }
    }
    #[test]
    fn a_folded_row_is_a_strip_and_the_open_rows_share_the_rest() {
        use clausters_gui_draw::rect::Rect;
        let body = Rect::new(0.0, 100.0, 50.0, 400.0);
        let even = Lanes::default();
        assert_eq!(even.rect(body, 4, 2), Rect::new(0.0, 300.0, 50.0, 100.0));
        let lanes = Lanes {
            folded: Lanes::mask([1]),
            strip: 20.0,
            ..Lanes::default()
        };
        assert_eq!(lanes.rect(body, 3, 1).h, 20.0);
        assert_eq!(lanes.rect(body, 3, 0).h, 190.0);
        assert_eq!(lanes.rect(body, 3, 2).y, 100.0 + 210.0);
        assert_eq!(lanes.at(body, 3, 100.0 + 195.0), 1);
        assert_eq!(lanes.at(body, 3, 900.0), 2, "clamped to the last row");
    }

    #[test]
    fn a_stack_past_its_floor_scrolls_and_the_scroll_is_clamped() {
        use clausters_gui_draw::rect::Rect;
        let body = Rect::new(0.0, 0.0, 50.0, 300.0);
        let lanes = Lanes {
            min: 60.0,
            scroll: 1e6,
            ..Lanes::default()
        };
        assert_eq!(lanes.overflow(16, 300.0), 16.0 * 60.0 - 300.0);
        let last = lanes.rect(body, 16, 15);
        assert_eq!(
            (last.y, last.h),
            (240.0, 60.0),
            "the end of the stack, in view"
        );
        assert_eq!(lanes.at(body, 16, 250.0), 15);
        let top = Lanes {
            scroll: -5.0,
            ..lanes
        };
        assert_eq!(top.rect(body, 16, 0).y, 0.0);
        assert_eq!(
            Lanes::default().overflow(16, 300.0),
            0.0,
            "no floor, no scroll"
        );
        assert_eq!(Lanes::mask([0, 70]), 1, "past the sixty-fourth is ignored");
    }

    /// **A box lays its rows out by its view's lanes**, at a floor of its own
    /// and with no scroll: a stereo take splits the box as it always did, a
    /// folded channel is a strip there too, and sixteen channels in a short
    /// box do not fit -- the caller draws them another way.
    #[test]
    fn a_box_s_rows_are_its_view_s_lanes_without_a_scroll() {
        let view = Lanes {
            folded: 0,
            strip: 20.0,
            min: 60.0,
            scroll: 30.0,
            ..Default::default()
        };
        let two = view.placed(2, 80.0, 20.0).expect("two rows fit");
        assert_eq!(two.scroll, 0.0, "a box does not scroll");
        assert_eq!(two.bands(2, 80.0).band(1), (40.0, 40.0), "the even split");

        let folded = Lanes {
            folded: Lanes::mask([1, 2]),
            ..view
        };
        let four = folded.placed(4, 100.0, 20.0).expect("two open rows fit");
        assert_eq!(four.bands(4, 100.0).band(1), (30.0, 20.0), "a strip");
        assert_eq!(four.bands(4, 100.0).band(3), (70.0, 30.0));

        assert_eq!(view.placed(16, 96.0, 20.0), None, "sixteen do not fit");
    }

    #[test]
    fn channel_at_picks_the_channel_under_the_cursor() {
        let body = Rect::new(0.0, 0.0, 400.0, 300.0);
        assert_eq!(channel_at(body, 3, 50.0), 0);
        assert_eq!(channel_at(body, 3, 150.0), 1);
        assert_eq!(channel_at(body, 3, 299.0), 2);
        assert_eq!(channel_at(body, 3, 1000.0), 2, "clamped");
    }

    #[test]
    fn channels_split_the_body_evenly_and_share_x() {
        let body = Rect::new(0.0, 0.0, 400.0, 300.0);
        let a = channel_rect(body, 3, 0);
        let b = channel_rect(body, 3, 1);
        let c = channel_rect(body, 3, 2);
        assert_eq!(a.h, 100.0);
        assert_eq!((a.x, a.w), (b.x, b.w));
        assert_eq!(b.y, 100.0);
        assert_eq!(c.y + c.h, 300.0);
    }
}
