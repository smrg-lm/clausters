//! **A group's row and a folder's row: what the tracks it holds have.**
//!
//! A track that holds others has no boxes of its own, so its row shows the
//! boxes of the tracks it holds, at any depth and folded or not, each at its
//! own place in time. It has two views, alternatives of one kind of track,
//! and which it draws follows whether it sums:
//!
//! - **The minimap** (a folder, which does not sum): each box a strip in its
//!   track's band, in the box's color -- where each track has what.
//! - **The sum** (a group): one signal over the whole row, greyed, each
//!   column the sum of the columns of what reaches the group -- each box at
//!   its gain and its track's fader, a group it holds as its own sum, read
//!   once -- with its channels overlaid, no box drawn round any of it and
//!   the row's ground as every track's: what goes into its sum, edited on
//!   the tracks it comes from (`crate::host::graphics::signal::sum`). The
//!   sum is all the row draws of the samples: a box held there is framed
//!   where it is, never drawn again over the sum. A spectral picture does
//!   not add, so in that view the row draws each box's own picture,
//!   overlaid, the held one in full.
//!
//! **Both show what sounds** ([`Multitrack::heard_on`]): a box that is not
//! heard -- its track or one between muted, the box muted, or silent by the
//! owner's rule (the `silent` prop: a solo elsewhere, a muted VCA) -- is no
//! part of a group's sum and is greyed on a folder's minimap. A row does not
//! read its own silence, which its header shows.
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
    /// **Whether the box is heard on the row** ([`Multitrack::heard_on`]):
    /// a group's sum leaves out a box that is not, and a folder's minimap
    /// greys it.
    pub(super) heard: bool,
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
        let rows: HashMap<&str, &TrackRow> =
            self.tracks.iter().map(|t| (t.name.as_str(), t)).collect();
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
            let quiet = self.quiet_on(&track.name);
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
                    heard: !self.silent.contains(&c.name)
                        && self.heard_on(&c.track, &track.name, quiet, &rows),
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

    /// **Whether a holder's row reads `silent` of what it holds**: not when
    /// the holder is silent itself -- a row shows what it holds, and a mute
    /// of its own or over it is its header's to show.
    pub(super) fn quiet_on(&self, holder: &str) -> bool {
        !self.silent.contains(holder)
    }

    /// **Whether what `track` plays is heard on `holder`'s row**: not where
    /// `track`, or a track between it and `holder`, is muted, nor -- where the
    /// row reads it (`quiet`, [`Self::quiet_on`]) -- where the owner says it
    /// is silent. A folder that does not sum carries no sound of its own, so
    /// only its mute is read. `rows` finds a track by name.
    pub(super) fn heard_on(
        &self,
        track: &str,
        holder: &str,
        quiet: bool,
        rows: &HashMap<&str, &TrackRow>,
    ) -> bool {
        let mut at = track;
        for _ in 0..=self.tracks.len() {
            if at == holder {
                return true;
            }
            let Some(row) = rows.get(at) else {
                return true;
            };
            if row.mute || (quiet && self.has_strip(at) && self.silent.contains(at)) {
                return false;
            }
            match self.folders.get(at) {
                Some(up) => at = up,
                None => return true,
            }
        }
        true
    }

    /// **A folder's minimap**: each box a strip in its track's band, in its
    /// color -- greyed where it is not heard -- held as a box is. A group's
    /// row is the sum of its boxes' samples ([`Self::view_slots`]), and a
    /// box held there is only framed.
    pub(super) fn paint_summaries(&self, d: &mut Draw, ctx: &Ctx) {
        for s in self.summaries(ctx.rect, ctx.indent, ctx.metrics, ctx.time) {
            if s.sums {
                if self.selected.contains(&s.clip) {
                    track::draw_clip_held(d, s.rect);
                }
                continue;
            }
            let (mesh, _, theme) = d.parts();
            let clip = &self.clips[s.clip];
            let ink = if s.heard {
                self.box_color(clip).unwrap_or(theme.object_edge)
            } else {
                theme.text_disabled
            };
            mesh.rect(s.rect, ink);
            if self.selected.contains(&s.clip) {
                track::draw_clip_held(d, s.rect);
            }
        }
    }
}
