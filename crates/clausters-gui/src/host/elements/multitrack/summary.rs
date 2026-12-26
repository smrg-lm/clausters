//! **A folder's row: what the tracks it holds have.**
//!
//! A folder holds tracks and has no boxes of its own, so its row is a
//! **minimap**: each box of the tracks it holds, at any depth and folded or
//! not, a strip in its track's band, in the box's color, at its own place in
//! time -- where each track has what. A group's row opens on the sum of what
//! reaches it and a folder's on this, and each shows the other where its
//! window says so (`Multitrack::shows_sum`); on a sum (`super::views`) no box
//! is shown, held or edited.
//!
//! **The minimap shows what sounds** ([`Multitrack::heard_on`]): a box that
//! is not heard -- its track or one between muted, the box muted, or silent
//! by the owner's rule (the `silent` prop: a solo elsewhere, a muted VCA) --
//! is greyed. A row does not read its own silence, which its header shows.
//!
//! Each strip on the row **is that box**: a press holds it and a drag moves
//! it in time on its own track, Ctrl and Shift select as they do on a box, a
//! sweep across the row takes the ones it crosses, and its menu is the box's.
//! What leaves is the box's own report, so nothing here is a second kind of
//! box or a second way of editing one.

use super::*;

/// **One box shown on a folder's row**: the box, by index, the row, where it
/// is drawn there, and the band of its track on that row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Summary {
    pub(super) clip: usize,
    pub(super) row: usize,
    pub(super) rect: Rect,
    pub(super) band: Rect,
    /// **Whether the box is heard on the row** ([`Multitrack::heard_on`]):
    /// the minimap greys a box that is not.
    pub(super) heard: bool,
}

/// **Where the `n`th of the `held` tracks of a folder stands on its row**, over
/// the row's `body`: its band, and the strip its boxes are drawn as in it, each
/// a top and a height.
fn band_of(body: Rect, held: usize, n: usize) -> ((f32, f32), (f32, f32)) {
    let band_h = (body.h - 4.0).max(0.0) / held.max(1) as f32;
    let y = body.y + 2.0 + band_h * n as f32;
    let h = (band_h * 0.6).clamp(1.0, 6.0);
    ((y, band_h), (y + (band_h - h) / 2.0, h))
}

impl Multitrack {
    /// **Every box shown on a folder's row**, on screen: for each folder,
    /// each box of the tracks it holds, its band the slice of the row its
    /// track has among them. A row that shows its sum has none.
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
            if !self.is_folder(&track.name) || self.shows_sum(&track.name) {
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
            let quiet = self.quiet_on(&track.name);
            for (clip, c) in self.clips.iter().enumerate() {
                let Some(n) = held.iter().position(|t| *t == c.track) else {
                    continue;
                };
                let Some((x0, x1)) =
                    track::clip_x_range(body, &nav, c.place.offset, c.place.dur, 1.0)
                else {
                    continue;
                };
                let (band, strip) = band_of(body, held.len(), n);
                let across = |(y, h): (f32, f32)| Rect::new(x0, y, x1 - x0, h);
                let (band, rect) = (across(band), across(strip));
                out.push(Summary {
                    clip,
                    row,
                    rect,
                    band,
                    heard: !self.silent.contains(&c.name)
                        && self.heard_on(&c.track, &track.name, quiet, &rows),
                });
            }
        }
        out
    }

    /// **The box a pointer at `at` points at on a folder's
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

    /// **The boxes a rectangle swept over the folders' rows takes**, `times`
    /// by the heights `ys`, in either order: every box whose strip it crosses,
    /// one in `taken` left out.
    pub(super) fn summaries_swept(
        &self,
        input: &Input,
        times: (f64, f64),
        ys: (f64, f64),
        taken: &[usize],
    ) -> Vec<usize> {
        let (t0, t1) = (times.0.min(times.1), times.0.max(times.1));
        let (y0, y1) = (ys.0.min(ys.1) as f32, ys.0.max(ys.1) as f32);
        let rects = self.track_rects(input.rect, input.metrics);
        let mut out: Vec<usize> = Vec::new();
        for (track, rect) in self.tracks.iter().zip(rects) {
            if !self.is_folder(&track.name) || self.shows_sum(&track.name) || rect.h <= 0.0 {
                continue;
            }
            let body = track::track_body(rect, false, input.indent, input.metrics);
            let held = self.held_by(&track.name);
            for (i, clip) in self.clips.iter().enumerate() {
                let Some(n) = held.iter().position(|t| *t == clip.track) else {
                    continue;
                };
                let (_, (y, h)) = band_of(body, held.len(), n);
                let over = clip.place.offset < t1 && clip.end() > t0 && y <= y1 && y + h >= y0;
                if over && !taken.contains(&i) && !out.contains(&i) {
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
            if row.is_on(rows::MUTE) || (quiet && self.has_strip(at) && self.silent.contains(at)) {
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
    /// color -- greyed where it is not heard -- held as a box is.
    pub(super) fn paint_summaries(&self, d: &mut Draw, ctx: &Ctx) {
        for s in self.summaries(ctx.rect, ctx.indent, ctx.metrics, ctx.time) {
            let (mesh, _, theme) = d.parts();
            let clip = &self.clips[s.clip];
            let ink = if s.heard {
                self.box_color(clip)
                    .map_or(theme.object_edge, |tint| tint.on(theme))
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
