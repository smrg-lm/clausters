//! **A folder's row: the parts of what it holds.**
//!
//! A folder has no boxes of its own, so its row shows the boxes of the
//! tracks it holds, at any depth and folded or not: each run of them that
//! overlaps or touches in time is a **part**, drawn as one frame over the
//! span it covers, with each box inside as a thin bar in its track's band.
//! A part is edited as what it shows: a press on it holds every box in it,
//! a drag moves them in time together and a click leaves them held, so a
//! split, a delete or a copy acts on them all. The boxes stay the tracks'
//! own, and what leaves is the same `"clips"` report a drag of them would
//! send: containment acts as a link set for edits, and nothing here is a
//! second kind of box.

use super::*;

/// **One part of a folder's row**: the folder's index among the tracks,
/// the span it covers in samples, and the boxes in it, by index, in time
/// order.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct FolderPart {
    pub(super) folder: usize,
    pub(super) start: f64,
    pub(super) end: f64,
    pub(super) clips: Vec<usize>,
}

impl Multitrack {
    /// **Every folder's parts**: for each folder, the boxes of the tracks it
    /// holds grouped into runs that overlap or touch, in time order. A
    /// folder whose tracks hold no box has none.
    pub(super) fn folder_parts(&self) -> Vec<FolderPart> {
        let mut out = Vec::new();
        for (folder, row) in self.tracks.iter().enumerate() {
            if !self.is_folder(&row.name) {
                continue;
            }
            let held = self.held_by(&row.name);
            let mut boxes: Vec<usize> = (0..self.clips.len())
                .filter(|&i| held.contains(&self.clips[i].track))
                .collect();
            boxes.sort_by(|&a, &b| {
                self.clips[a]
                    .place
                    .offset
                    .total_cmp(&self.clips[b].place.offset)
            });
            let mut part: Option<FolderPart> = None;
            for i in boxes {
                let (start, end) = (self.clips[i].place.offset, self.clips[i].end());
                match part.as_mut() {
                    Some(p) if start <= p.end => {
                        p.end = p.end.max(end);
                        p.clips.push(i);
                    }
                    _ => {
                        out.extend(part.take());
                        part = Some(FolderPart {
                            folder,
                            start,
                            end,
                            clips: vec![i],
                        });
                    }
                }
            }
            out.extend(part);
        }
        out
    }

    /// **Where each part is on screen**: its rectangle on its folder's row
    /// and the row's body it is drawn against, with the part. A part on a
    /// row scrolled off, or off the window, is absent.
    pub(super) fn parts_on_screen(
        &self,
        rect: Rect,
        indent: f32,
        metrics: &Metrics,
        time: Option<TimeSpace>,
    ) -> Vec<(Rect, Rect, FolderPart)> {
        let nav = self.view(time);
        let at = self.track_rects(rect, metrics);
        let mut out = Vec::new();
        for part in self.folder_parts() {
            let Some(row) = at
                .get(part.folder)
                .copied()
                .filter(|r| r.h > 0.0 && Self::on_screen(*r, rect))
            else {
                continue;
            };
            let body = track::track_body(row, false, indent, metrics);
            if body.w <= 0.0 || body.h <= 0.0 {
                continue;
            }
            let Some((x0, x1)) =
                track::clip_x_range(body, &nav, part.start, part.end - part.start, MIN_CLIP_W)
            else {
                continue;
            };
            out.push((track::clip_rect(body, x0, x1), body, part));
        }
        out
    }

    /// **The part a pointer at `at` is on**, if any.
    pub(super) fn part_at(&self, input: &Input, at: (f64, f64)) -> Option<FolderPart> {
        let (x, y) = (at.0 as f32, at.1 as f32);
        self.parts_on_screen(input.rect, input.indent, input.metrics, input.time)
            .into_iter()
            .find(|(r, ..)| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h)
            .map(|(.., part)| part)
    }

    /// **A press on a part**: every box in it is held and the hand takes
    /// them, to move in time together. The grab is the part's first box,
    /// which is where the part begins, so it is what lands on the grid.
    pub(super) fn press_part(&mut self, at: (f64, f64), input: &Input) -> Option<Claim> {
        let part = self.part_at(input, at)?;
        let first = *part.clips.first()?;
        if input.mods.alt {
            // Alt adds the part's boxes, or takes them out when all are held
            if part.clips.iter().all(|i| self.selected.contains(i)) {
                self.selected.retain(|i| !part.clips.contains(i));
            } else {
                for i in &part.clips {
                    if !self.selected.contains(i) {
                        self.selected.push(*i);
                    }
                }
            }
            return Some(Claim::take());
        }
        self.selected = part.clips.clone();
        self.held_tracks.clear();
        self.block = part
            .clips
            .iter()
            .map(|&i| (i, self.clips[i].place.offset, self.row(i)))
            .collect();
        self.grab = Some(Grab {
            clip: first,
            part: Part::Body,
            orig: self.clips[first].place,
            track: self.row(first) as usize,
            grabbed_at: self.time_at(input, at.0),
            axis: self.view(input.time),
            stretch: None,
            folder: true,
        });
        Some(Claim::Take(Take {
            edge_scroll: true,
            ..Take::default()
        }))
    }

    /// **The boxes a sweep over the rows `r0..=r1` and the span `t0..t1`
    /// takes through the folders' rows it crossed**: every box of a part on
    /// such a row that the span overlaps, one in `taken` left out.
    pub(super) fn folders_swept(
        &self,
        t0: f64,
        t1: f64,
        r0: f32,
        r1: f32,
        taken: &[usize],
    ) -> Vec<usize> {
        let (lo, hi) = (r0.min(r1).round() as usize, r0.max(r1).round() as usize);
        let mut out: Vec<usize> = Vec::new();
        for part in self.folder_parts() {
            if part.folder < lo || part.folder > hi {
                continue;
            }
            for &i in &part.clips {
                let clip = &self.clips[i];
                let over = clip.place.offset < t1 && clip.end() > t0;
                if over && !taken.contains(&i) && !out.contains(&i) {
                    out.push(i);
                }
            }
        }
        out
    }

    /// **The parts drawn**: each a frame over its span, held when every box
    /// in it is, and each box inside as a bar in its track's band, in its
    /// color, so where each track has what reads at a glance.
    pub(super) fn paint_parts(&self, d: &mut Draw, ctx: &Ctx) {
        let nav = self.view(ctx.time);
        for (cr, body, part) in self.parts_on_screen(ctx.rect, ctx.indent, ctx.metrics, ctx.time) {
            let selected = part.clips.iter().all(|i| self.selected.contains(i));
            let folder = &self.tracks[part.folder].name;
            let color = self.colors.get(folder).copied();
            track::draw_clip(d, cr, selected, color);
            let held = self.held_by(folder);
            let bands = held.len().max(1) as f32;
            let inner = Rect::new(cr.x, cr.y + 2.0, cr.w, (cr.h - 4.0).max(0.0));
            let band = inner.h / bands;
            let (mesh, _, theme) = d.parts();
            for &i in &part.clips {
                let clip = &self.clips[i];
                let Some(n) = held.iter().position(|t| *t == clip.track) else {
                    continue;
                };
                let Some((x0, x1)) =
                    track::clip_x_range(body, &nav, clip.place.offset, clip.place.dur, 1.0)
                else {
                    continue;
                };
                let h = (band * 0.6).clamp(1.0, 6.0);
                let y = inner.y + band * n as f32 + (band - h) / 2.0;
                let ink = self.box_color(clip).unwrap_or(theme.object_edge);
                mesh.rect(Rect::new(x0, y, x1 - x0, h), ink);
            }
        }
    }
}
