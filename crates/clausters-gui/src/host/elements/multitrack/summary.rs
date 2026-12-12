//! **A group's row and a folder's row: what the tracks it holds have.**
//!
//! A track that holds others has no boxes of its own, so its row shows the
//! boxes of the tracks it holds, at any depth and folded or not, each at its
//! own place in time. It has two views, alternatives of one kind of track,
//! and which it draws follows whether it sums:
//!
//! - **The minimap** (a folder, which does not sum): each box a strip in its
//!   track's band, in the box's color -- where each track has what.
//! - **The sum** (a group): each box's samples -- the audio editor's view of
//!   the take, the very one the box is drawn with -- over the whole row,
//!   overlaid and greyed by one veil over the row, with no box drawn round
//!   any of them: what goes into its sum.
//!
//! Each one on the row **is that box**: a press holds it and a drag moves it
//! in time on its own track, Ctrl and Shift select as they do on a box, a
//! sweep across the row takes the ones it crosses, and its menu is the box's.
//! What leaves is the box's own report, so nothing here is a second kind of
//! box or a second way of editing one.

use super::*;

/// **One box shown on a group's or a folder's row**: the box, by index, the
/// row, where it is drawn there, and the band of its track on that row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Summary {
    pub(super) clip: usize,
    pub(super) row: usize,
    pub(super) rect: Rect,
    pub(super) band: Rect,
    /// The box's window onto its own time where it is drawn: the axis its
    /// samples are drawn against on a group's row.
    pub(super) local: View,
    /// Whether the row's track sums (a group), so the box draws its samples.
    pub(super) sums: bool,
}

impl Multitrack {
    /// **Every box shown on a group's or a folder's row**, on screen: for each
    /// track that holds others, each box of the tracks it holds, its band the
    /// slice of the row its track has among them.
    pub(super) fn summaries(
        &self,
        rect: Rect,
        indent: f32,
        metrics: &Metrics,
        time: Option<TimeSpace>,
    ) -> Vec<Summary> {
        let nav = self.view(time);
        let at = self.track_rects(rect, metrics);
        let mut out = Vec::new();
        for (row, track) in self.tracks.iter().enumerate() {
            if !self.is_folder(&track.name) {
                continue;
            }
            let Some(place) = at
                .get(row)
                .copied()
                .filter(|r| r.h > 0.0 && Self::on_screen(*r, rect))
            else {
                continue;
            };
            let body = track::track_body(place, false, indent, metrics);
            if body.w <= 0.0 || body.h <= 0.0 {
                continue;
            }
            let held = self.held_by(&track.name);
            let sums = self.has_strip(&track.name);
            let inner = Rect::new(body.x, body.y + 2.0, body.w, (body.h - 4.0).max(0.0));
            let band_h = inner.h / held.len().max(1) as f32;
            for (clip, c) in self.clips.iter().enumerate() {
                let Some(n) = held.iter().position(|t| *t == c.track) else {
                    continue;
                };
                let Some((x0, x1)) =
                    track::clip_x_range(body, &nav, c.place.offset, c.place.dur, 1.0)
                else {
                    continue;
                };
                let band = Rect::new(x0, inner.y + band_h * n as f32, x1 - x0, band_h);
                let rect = if sums {
                    track::clip_rect(body, x0, x1)
                } else {
                    let h = (band_h * 0.6).clamp(1.0, 6.0);
                    Rect::new(x0, band.y + (band_h - h) / 2.0, x1 - x0, h)
                };
                let local = track::clip_local_view(body, &nav, c.place.offset, c.place.dur, rect);
                out.push(Summary {
                    clip,
                    row,
                    rect,
                    band,
                    local,
                    sums,
                });
            }
        }
        out
    }

    /// **The box a pointer at `at` points at on a group's or a folder's
    /// row**: of the boxes there whose time holds it, the one of the track
    /// whose band it is in, else the first.
    pub(super) fn summary_at(&self, input: &Input, at: (f64, f64)) -> Option<usize> {
        let (x, y) = (at.0 as f32, at.1 as f32);
        let row = self.track_rects(input.rect, input.metrics);
        let under: Vec<Summary> = self
            .summaries(input.rect, input.indent, input.metrics, input.time)
            .into_iter()
            .filter(|s| {
                let r = row[s.row];
                y >= r.y && y <= r.y + r.h && x >= s.band.x && x <= s.band.x + s.band.w
            })
            .collect();
        under
            .iter()
            .find(|s| y >= s.band.y && y <= s.band.y + s.band.h)
            .or_else(|| under.first())
            .map(|s| s.clip)
    }

    /// **The boxes a sweep over the rows `r0..=r1` and the span `t0..t1`
    /// takes through the group's and folder's rows it crossed**: every box
    /// shown on such a row that the span overlaps, one in `taken` left out.
    pub(super) fn summaries_swept(
        &self,
        t0: f64,
        t1: f64,
        r0: f32,
        r1: f32,
        taken: &[usize],
    ) -> Vec<usize> {
        let (lo, hi) = (r0.min(r1).round() as usize, r0.max(r1).round() as usize);
        let mut out: Vec<usize> = Vec::new();
        for (row, track) in self.tracks.iter().enumerate() {
            if row < lo || row > hi || !self.is_folder(&track.name) {
                continue;
            }
            let held = self.held_by(&track.name);
            for (i, clip) in self.clips.iter().enumerate() {
                let over = clip.place.offset < t1 && clip.end() > t0;
                if over && held.contains(&clip.track) && !taken.contains(&i) && !out.contains(&i) {
                    out.push(i);
                }
            }
        }
        out
    }

    /// **A folder's minimap**: each box a strip in its track's band, in its
    /// color, held as a box is. A group's boxes are their samples, drawn as
    /// the boxes' views are ([`Self::view_slots`]) and veiled over them
    /// ([`Self::paint_summaries_over`]).
    pub(super) fn paint_summaries(&self, d: &mut Draw, ctx: &Ctx) {
        for s in self.summaries(ctx.rect, ctx.indent, ctx.metrics, ctx.time) {
            if s.sums {
                continue;
            }
            let (mesh, _, theme) = d.parts();
            let clip = &self.clips[s.clip];
            let ink = self.box_color(clip).unwrap_or(theme.object_edge);
            mesh.rect(s.rect, ink);
            if self.selected.contains(&s.clip) {
                track::draw_clip_held(d, s.rect);
            }
        }
    }

    /// **A group's sum, greyed with no box drawn round it**: one veil over
    /// the row's body, as the minimap draws no box either, so the samples
    /// read as what goes into the sum and not as boxes of the group's own.
    /// The boxes held are left out of the veil, their samples drawn whole,
    /// which is how a held one shows on the row.
    pub(super) fn paint_summaries_over(&self, d: &mut Draw, ctx: &Ctx) {
        let shown = self.summaries(ctx.rect, ctx.indent, ctx.metrics, ctx.time);
        let at = self.track_rects(ctx.rect, ctx.metrics);
        for (row, track) in self.tracks.iter().enumerate() {
            if !self.is_folder(&track.name) || !self.has_strip(&track.name) {
                continue;
            }
            let Some(place) = at
                .get(row)
                .copied()
                .filter(|r| r.h > 0.0 && Self::on_screen(*r, ctx.rect))
            else {
                continue;
            };
            let body = track::track_body(place, false, ctx.indent, ctx.metrics);
            // the spans of the boxes held, in order and joined where they meet
            let mut held: Vec<(f32, f32)> = shown
                .iter()
                .filter(|s| s.row == row && self.selected.contains(&s.clip))
                .map(|s| {
                    (
                        s.rect.x.max(body.x),
                        (s.rect.x + s.rect.w).min(body.x + body.w),
                    )
                })
                .filter(|(a, b)| b > a)
                .collect();
            held.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut from = body.x;
            for (a, b) in held {
                if a > from {
                    track::draw_clip_veil(d, Rect::new(from, body.y, a - from, body.h));
                }
                from = from.max(b);
            }
            if body.x + body.w > from {
                track::draw_clip_veil(d, Rect::new(from, body.y, body.x + body.w - from, body.h));
            }
        }
    }
}
