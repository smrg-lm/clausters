//! What a `multitrack` owns: its tracks, its clips, and where they land.
//!
//! This is the model half of the multitrack widget ([`crate::host::elements`]),
//! and the thing that tells it from [`super::track`]: `track` draws a *widget
//! tree* -- a `Track` container holding `Clip` children, one widget per box --
//! while this holds the multitrack as **data** the way [`super::pianoroll`]
//! holds a roll's notes. A track is a row of this structure, not a widget, so it
//! cannot sit in a void and there is exactly one thing that owns it.
//!
//! That is the whole reason the type exists. With the tracks spread over N
//! widgets there was nobody to report *the multitrack*, so a gesture reported
//! what the hand did to whichever widget it touched -- under one of three tags,
//! chosen by the gesture rather than by the clip, which two independent readers
//! got wrong (`crates/clausters-gui/PLAN.md`, "The multitrack editor reuses the widget
//! set that grew past it"). One owner answers with the result
//! instead, exactly as a roll answers with its notes.
//!
//! Pure over geometry and numbers: no `Host`, no props map, no wire. What a
//! *mixer* makes of a track's mute, solo and gain is not decided here either --
//! that is the client's rule, as it is the document's (`clausters-document`
//! says a solo is the mixer's rule and not the model's). This carries the
//! numbers and places the boxes.

use crate::host::bands::Bands;
use crate::host::structures::clips::{Clip, Curve, LaneRow, TrackRow};
use crate::viewport::View;
use clausters_gui_draw::rect::Rect;

/// Where a clip's box lands on `body` under `nav`, or `None` when it falls
/// entirely outside the window.
///
/// `min_w` is what keeps a very short clip from vanishing at a wide zoom: a box
/// narrower than that is drawn at that width, because a clip nobody can see is
/// a clip nobody can grab.
pub fn clip_x(clip: &Clip, body: Rect, nav: &View, min_w: f32) -> Option<(f32, f32)> {
    super::track::clip_x_range(body, nav, clip.place.offset, clip.place.dur, min_w)
}

/// What one row of the stack is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// A track, by index into the tracks.
    TrackRow(usize),
    /// A track automation drawn under that track, by index into the curves.
    Curve(usize),
    /// A take lane the track does not play, drawn under that track, by index
    /// into the lanes.
    Lane(usize),
}

/// **The stack as rows**: every track, each followed by the automation rows that
/// name it.
///
/// The vertical axis of a multitrack was the tracks and is now the rows, because
/// a track automation is a row of its own -- a track of curve under the track of
/// boxes, spanning the whole timeline the way the track does. Everything that
/// reads the vertical axis reads it here, so the drawing and the hit test
/// cannot disagree about where a row begins.
///
/// A curve naming a track that is not here is **kept and drawn nowhere**, the
/// rule a clip already keeps: what cannot be placed can still be reported.
#[derive(Debug, Clone)]
pub struct Stack {
    /// One entry per row, top to bottom: what it is and how tall it is.
    entries: Vec<(Row, f32)>,
    gap: f32,
}

impl Stack {
    /// The rows the tracks and the curves make, in the order they are drawn.
    ///
    /// **Every curve in the list takes a row**; a caller that hides some says
    /// so with [`Stack::shown`].
    pub fn new(tracks: &[TrackRow], curves: &[Curve], gap: f32) -> Stack {
        Self::shown(tracks, curves, gap, 1.0, |_| true, |_| true)
    }

    /// [`Stack::shown`], with **the take lanes of each track `lanes_shown`
    /// answers `true` for** drawn as rows under it, before its curves: the
    /// lanes a hand comps from, under the lane the track plays.
    #[allow(clippy::too_many_arguments)] // the four lists and their three answers are one question
    pub fn with_lanes(
        tracks: &[TrackRow],
        lanes: &[LaneRow],
        curves: &[Curve],
        gap: f32,
        scale: f32,
        track_shown: impl Fn(&TrackRow) -> bool,
        lanes_shown: impl Fn(&TrackRow) -> bool,
        shown: impl Fn(&Curve) -> bool,
    ) -> Stack {
        let mut entries = Vec::with_capacity(tracks.len() + lanes.len() + curves.len());
        for (i, track) in tracks.iter().enumerate() {
            if !track_shown(track) {
                continue;
            }
            entries.push((Row::TrackRow(i), track.height * scale));
            if lanes_shown(track) {
                for (n, lane) in lanes.iter().enumerate() {
                    if lane.track == track.name {
                        entries.push((Row::Lane(n), lane.height * scale));
                    }
                }
            }
            for (n, curve) in curves.iter().enumerate() {
                if curve.owner == track.name && shown(curve) {
                    entries.push((Row::Curve(n), curve.height * scale));
                }
            }
        }
        Stack {
            entries,
            gap: gap * scale,
        }
    }

    /// The rows, with the curves `shown` answers `false` for **left out
    /// altogether** *(found 2026-09-12 by the user: "la A sigue sin ocultar ni
    /// mostrar")*.
    ///
    /// A hidden curve is not a curve drawn as nothing -- it is a row that is not
    /// there. Reserving its band and skipping the drawing leaves a hole exactly
    /// where the row was, which is a picture that does not change when a hand
    /// hides one and does not change when it shows one either: the same gap,
    /// with or without a line in it. The indices `Row::Curve` carries are still
    /// **into the whole list**, so a caller looks a row up the way it always
    /// did.
    ///
    /// **The heights and the gap are logical**, as a `height` on the wire is
    /// a length like `h`, and `scale` (the window's `ui_scale`) resolves them
    /// to the device pixels everything else here is measured in -- so a track
    /// of 100 is as tall beside its header at every density.
    ///
    /// **A track `track_shown` answers `false` for is left out the same way**,
    /// its curves with it: a track a folded folder holds is not there, and
    /// [`Stack::track_rects`] places it with no room.
    pub fn shown(
        tracks: &[TrackRow],
        curves: &[Curve],
        gap: f32,
        scale: f32,
        track_shown: impl Fn(&TrackRow) -> bool,
        shown: impl Fn(&Curve) -> bool,
    ) -> Stack {
        Self::with_lanes(
            tracks,
            &[],
            curves,
            gap,
            scale,
            track_shown,
            |_| false,
            shown,
        )
    }

    /// The bands the rows make, each carrying its own gap.
    ///
    /// The gap is *inside* the band rather than between two of them, and that
    /// is the whole of how a stack has no holes: a **gap belongs to the row
    /// above it**, so a pointer between two rows is on one rather than on
    /// nothing (`gestures/nav.rs` states the same rule for the widget-tree
    /// stack). A hit test that answers "nowhere" there is what makes a dragged
    /// clip snap back for those frames and jump again on the far side.
    ///
    /// [`Bands`] is the shared vertical axis a roll's semitone rows use, which
    /// is why the clamping past either end comes with it rather than being
    /// written again here.
    fn bands(&self) -> Bands {
        Bands::table(self.entries.iter().map(|(_, h)| h + self.gap))
    }

    /// How many rows there are.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// What row `i` is.
    pub fn row(&self, i: usize) -> Option<Row> {
        self.entries.get(i).map(|(r, _)| *r)
    }

    /// How tall the stack is -- a scroll's content height, and what says whether
    /// it scrolls at all. The last band's trailing gap is not counted: it is
    /// the room a drop below the stack lands in, not room the stack occupies.
    pub fn content_height(&self) -> f32 {
        if self.entries.is_empty() {
            return 0.0;
        }
        self.bands().total() - self.gap
    }

    /// Where each row lands inside `rect`, scrolled down by `scroll` pixels --
    /// **including the ones off either end**, so a caller that hit-tests reads
    /// the same rects the drawing used.
    pub fn rects(&self, rect: Rect, scroll: f32) -> Vec<Rect> {
        let bands = self.bands();
        self.entries
            .iter()
            .enumerate()
            .map(|(i, (_, h))| {
                let (y, _) = bands.band(i);
                Rect::new(rect.x, rect.y - scroll + y, rect.w, *h)
            })
            .collect()
    }

    /// The row a pointer is **on**, or `None` off the stack entirely -- the
    /// *press*' question.
    pub fn row_at(&self, rect: Rect, scroll: f32, y: f64) -> Option<usize> {
        self.bands().index_at(y as f32 - rect.y + scroll)
    }

    /// The **track** a pointer is on, or `None` off the stack and `None` on an
    /// automation row: nothing of a track is drawn there, so a press that lands
    /// on one is not a press on the track above it.
    pub fn track_at(&self, rect: Rect, scroll: f32, y: f64) -> Option<usize> {
        match self.row(self.row_at(rect, scroll, y)?)? {
            Row::TrackRow(i) => Some(i),
            Row::Curve(_) | Row::Lane(_) => None,
        }
    }

    /// **The tracks a rectangle swept from `y0` to `y1` crosses**, as the
    /// first and the last by index, or `None` when it crosses none -- the
    /// *sweep*'s question.
    ///
    /// A track is crossed where its drawn row is: the gap under it, an
    /// automation row, a take lane and the space past either end of the stack
    /// hold none of its boxes, so a rectangle that lies only there covers
    /// nothing. A click is a rectangle of no size, which is what keeps a click
    /// below the last track from taking that track's box under the pointer.
    pub fn tracks_crossed(
        &self,
        rect: Rect,
        scroll: f32,
        y0: f64,
        y1: f64,
    ) -> Option<(usize, usize)> {
        let (lo, hi) = (y0.min(y1) as f32, y0.max(y1) as f32);
        self.rects(rect, scroll)
            .iter()
            .zip(&self.entries)
            .filter_map(|(r, (row, _))| match row {
                Row::TrackRow(n) if r.h > 0.0 && r.y <= hi && r.y + r.h >= lo => Some(*n),
                _ => None,
            })
            .fold(None, |span, n| match span {
                None => Some((n, n)),
                Some((a, b)) => Some((a.min(n), b.max(n))),
            })
    }

    /// The track a hand **is heading for**, always: the nearest row's track,
    /// clamped to the stack at both ends.
    ///
    /// A drag has to answer for every pixel the pointer crosses -- the gaps, the
    /// automation rows, the space past either end. An automation row answers
    /// with the track it belongs to, which is the only track a clip dropped there
    /// could sensibly mean.
    pub fn track_toward(&self, rect: Rect, scroll: f32, y: f64) -> usize {
        if self.entries.is_empty() {
            return 0;
        }
        let at = self.bands().index_of(y as f32 - rect.y + scroll);
        let i = (at.floor() as usize).min(self.entries.len() - 1);
        // Walk back to the track that owns the row: the entries are built track
        // first, so there is always one at or above any curve row.
        self.entries[..=i]
            .iter()
            .rev()
            .find_map(|(r, _)| match r {
                Row::TrackRow(n) => Some(*n),
                Row::Curve(_) | Row::Lane(_) => None,
            })
            .unwrap_or(0)
    }

    /// Whether `y` is **past the last row**, in the empty space under the
    /// stack.
    pub fn is_under(&self, rect: Rect, scroll: f32, y: f64) -> bool {
        let at = self.bands().index_of(y as f32 - rect.y + scroll);
        at >= self.entries.len() as f32
    }

    /// The **row** a hand is heading for, always: the row under `y`, clamped
    /// to the stack at both ends: what a sweep's corner names, wherever it
    /// was let go.
    pub fn row_toward(&self, rect: Rect, scroll: f32, y: f64) -> usize {
        if self.entries.is_empty() {
            return 0;
        }
        let at = self.bands().index_of(y as f32 - rect.y + scroll);
        (at.max(0.0).floor() as usize).min(self.entries.len() - 1)
    }

    /// Where each **take lane** lands, by lane index -- what places the boxes
    /// on it. A lane the stack leaves out lands at the top with no height.
    pub fn lane_rects(&self, rect: Rect, scroll: f32, lanes: usize) -> Vec<Rect> {
        let rects = self.rects(rect, scroll);
        let mut out = vec![Rect::new(rect.x, rect.y, rect.w, 0.0); lanes];
        for (i, (row, _)) in self.entries.iter().enumerate() {
            if let Row::Lane(n) = row
                && let Some(slot) = out.get_mut(*n)
            {
                *slot = rects[i];
            }
        }
        out
    }

    /// Where each **track** lands, by track index -- what places the clips. A
    /// track the stack leaves out lands at the top with no height.
    pub fn track_rects(&self, rect: Rect, scroll: f32, tracks: usize) -> Vec<Rect> {
        let rects = self.rects(rect, scroll);
        let mut out = vec![Rect::new(rect.x, rect.y, rect.w, 0.0); tracks];
        for (i, (row, _)) in self.entries.iter().enumerate() {
            if let Row::TrackRow(n) = row
                && let Some(slot) = out.get_mut(*n)
            {
                *slot = rects[i];
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks() -> Vec<TrackRow> {
        vec![TrackRow::new("noise", 100.0), TrackRow::new("tone", 60.0)]
    }

    /// The stack is the tracks at their own thicknesses, and a scroll moves all
    /// of them by one number.
    #[test]
    fn the_stack_lays_the_lanes_at_their_own_heights() {
        let tracks = tracks();
        let rect = Rect::new(10.0, 20.0, 400.0, 300.0);
        let stack = Stack::new(&tracks, &[], 4.0);
        let at = stack.rects(rect, 0.0);
        assert_eq!(at.len(), 2);
        assert_eq!((at[0].y, at[0].h), (20.0, 100.0));
        assert_eq!((at[1].y, at[1].h), (124.0, 60.0)); // 20 + 100 + 4
        assert_eq!(at[0].x, 10.0);

        let scrolled = stack.rects(rect, 30.0);
        assert_eq!(
            scrolled[0].y, -10.0,
            "a track off the top is still reported"
        );
        assert_eq!(scrolled[1].y, 94.0);

        // The content height is what says whether it scrolls at all.
        assert_eq!(stack.content_height(), 164.0);
        assert_eq!(Stack::new(&[], &[], 4.0).content_height(), 0.0);
    }

    fn curve(name: &str, owner: &str, height: f32) -> Curve {
        Curve {
            name: name.into(),
            owner: owner.into(),
            label: String::new(),
            min: 0.0,
            max: 1.0,
            height,
        }
    }

    /// **A track automation is a row of its own, under the track it names** --
    /// not a layer on it and not a track of clips. So the vertical axis is the
    /// rows, and the track below an automation is where the automation left it.
    #[test]
    fn an_automation_row_sits_under_its_lane_and_pushes_the_next_one_down() {
        let tracks = tracks();
        let curves = vec![curve("gain", "noise", 40.0)];
        let rect = Rect::new(0.0, 0.0, 400.0, 300.0);
        let stack = Stack::new(&tracks, &curves, 4.0);
        assert_eq!(stack.len(), 3);
        assert_eq!(stack.row(1), Some(Row::Curve(0)));

        let at = stack.rects(rect, 0.0);
        assert_eq!((at[1].y, at[1].h), (104.0, 40.0));
        assert_eq!(at[2].y, 148.0, "the second track is below the row");

        // The tracks are still addressed by track index.
        let track_rects = stack.track_rects(rect, 0.0, tracks.len());
        assert_eq!(track_rects[1].y, 148.0);
    }

    /// **A press on an automation row is not a press on a track** -- nothing of
    /// a track is drawn there -- but a *drag* still has to answer, and it answers
    /// with the track the row belongs to.
    #[test]
    fn a_curve_row_answers_a_drag_and_not_a_press() {
        let tracks = tracks();
        let curves = vec![curve("gain", "noise", 40.0)];
        let rect = Rect::new(0.0, 0.0, 400.0, 300.0);
        let stack = Stack::new(&tracks, &curves, 4.0);
        assert_eq!(stack.track_at(rect, 0.0, 50.0), Some(0));
        assert_eq!(stack.track_at(rect, 0.0, 120.0), None, "an automation row");
        assert_eq!(stack.track_toward(rect, 0.0, 120.0), 0);
        assert_eq!(stack.track_toward(rect, 0.0, 160.0), 1);
        assert_eq!(stack.track_toward(rect, 0.0, 9_000.0), 1, "clamped");
    }

    /// A curve naming a track that is not here is kept and drawn nowhere, the
    /// rule a clip already keeps.
    #[test]
    fn a_curve_naming_no_lane_takes_no_row() {
        let stack = Stack::new(&tracks(), &[curve("gain", "vanished", 40.0)], 4.0);
        assert_eq!(stack.len(), 2);
    }
}
