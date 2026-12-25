//! **The nesting band**: thin columns down the left of the headers that say
//! which group or folder holds each track.
//!
//! Every track has a column with its number, by its place among the tracks
//! of its kind (`t1`, `t2` for tracks, `g1` for groups, `f1` for folders),
//! whatever its name. A group's or a folder's column goes on down as a thin
//! strip over every row it holds, at any depth, and each row it holds has its
//! own column to the strip's right, so the columns nest as the containment
//! does and a level takes only the strip off a header. A folder's
//! column carries its fold toggle under its number.
//!
//! The columns take their width off the headers ([`track::Header::nest`]),
//! never off the axis: the tracks are drawn where they were.

use super::*;

/// One track's column: where it is drawn and what it says.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Column {
    /// The track, by its index.
    pub track: usize,
    /// Over its own rows, as wide as its number.
    pub rect: Rect,
    /// On a folder, the strip down every row of what it holds.
    pub held: Option<Rect>,
    /// Its number (`t1`, `g1`, `f1`).
    pub label: String,
    /// Its fold toggle, on a folder whose window offers it.
    pub fold: Option<Rect>,
}

impl Multitrack {
    /// **How many folders hold `track`**, at any depth. A folder that holds
    /// itself, however far round, stops counting where it repeats.
    pub(super) fn depth(&self, track: &str) -> usize {
        let mut at = track;
        let mut depth = 0;
        while let Some(folder) = self.folders.get(at) {
            if depth >= self.folders.len() {
                break;
            }
            depth += 1;
            at = folder;
        }
        depth
    }

    /// **Each track's number**, by its place among the tracks of its kind in
    /// the stack's order, folded away or not: `t` a track, `g` a group, `f`
    /// a folder. The rows of a [`fixed`](super::Multitrack::fixed) view are
    /// not the stack's and have none.
    pub(super) fn numbers(&self) -> Vec<String> {
        if self.fixed {
            return vec![String::new(); self.tracks.len()];
        }
        let (mut t, mut g, mut f) = (0, 0, 0);
        self.tracks
            .iter()
            .map(|row| {
                let (letter, n) = if !self.is_folder(&row.name) {
                    ('t', &mut t)
                } else if self.has_strip(&row.name) {
                    ('g', &mut g)
                } else {
                    ('f', &mut f)
                };
                *n += 1;
                format!("{letter}{n}")
            })
            .collect()
    }

    /// **The columns, each where it is drawn**: a track's down its row and
    /// its curves' and lanes', and a folder's strip down the rows of what it
    /// holds.
    pub(super) fn columns(&self, rect: Rect, m: &Metrics) -> Vec<Column> {
        let w = track::nest_column_w(m);
        let step = track::nest_step(m);
        let index: HashMap<&str, usize> = self
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.name.as_str(), i))
            .collect();
        let stack = self.stack(m);
        type Span = Option<(f32, f32)>;
        let mut spans: Vec<(Span, Span)> = vec![(None, None); self.tracks.len()];
        for (j, row) in stack.rects(rect, self.scrolled(rect, m)).iter().enumerate() {
            let owner = match stack.row(j) {
                Some(stack::Row::TrackRow(n)) => self.tracks.get(n).map(|t| t.name.as_str()),
                Some(stack::Row::Curve(n)) => self.curves.get(n).map(|c| c.owner.as_str()),
                Some(stack::Row::Lane(n)) => self.lanes.get(n).map(|l| l.track.as_str()),
                None => None,
            };
            // the row is its owner's, and each folder's that holds it
            let mut at = owner;
            for _ in 0..=self.folders.len() {
                let Some(name) = at else { break };
                if let Some(&i) = index.get(name) {
                    let (own, held) = &mut spans[i];
                    let span = if at == owner { own } else { held };
                    let span = span.get_or_insert((row.y, row.y + row.h));
                    span.0 = span.0.min(row.y);
                    span.1 = span.1.max(row.y + row.h);
                }
                at = self.folders.get(name).map(String::as_str);
            }
        }
        let numbers = self.numbers();
        let caption = font::height(m.caption_scale);
        let at = self.track_rects(rect, m);
        spans
            .into_iter()
            .enumerate()
            .filter_map(|(i, (own_span, held))| {
                let (top, bottom) = own_span?;
                let name = &self.tracks[i].name;
                let x = rect.x + self.depth(name) as f32 * step;
                let own = at[i];
                // under the number, a header's toggle as wide as the column
                // lets it be, while the folder's own row has room
                let side = (w - m.pad * 0.5).min(m.box_side).max(0.0);
                let fold = self
                    .folded
                    .as_ref()
                    .filter(|_| self.is_folder(name))
                    .map(|_| {
                        Rect::new(
                            x + ((w - side) * 0.5).round(),
                            own.y + m.pad + caption + m.pad * 0.5,
                            side,
                            side,
                        )
                    })
                    .filter(|r| r.y + r.h <= own.y + own.h);
                Some(Column {
                    track: i,
                    rect: Rect::new(x, top, w, bottom - top),
                    held: held.map(|(top, bottom)| Rect::new(x, top, step, bottom - top)),
                    label: numbers[i].clone(),
                    fold,
                })
            })
            .collect()
    }

    /// **The column under `at`**: its track, and whether the press is on its
    /// fold toggle.
    pub(super) fn column_at(
        &self,
        rect: Rect,
        m: &Metrics,
        at: (f64, f64),
    ) -> Option<(usize, bool)> {
        self.columns(rect, m)
            .into_iter()
            .find(|c| c.rect.contains(at.0, at.1) || c.held.is_some_and(|r| r.contains(at.0, at.1)))
            .map(|c| (c.track, c.fold.is_some_and(|r| r.contains(at.0, at.1))))
    }

    /// **Draws the columns** over the headers: each a framed strip with its
    /// number at the top of what shows of it, and a folder's `-` or `+`.
    pub(super) fn paint_nest(&self, d: &mut Draw, ctx: &Ctx) {
        let (mesh, m, theme) = d.parts();
        let caption = font::height(m.caption_scale);
        let bottom = ctx.rect.y + ctx.rect.h;
        for column in self.columns(ctx.rect, m) {
            if let Some(r) = column.held {
                let top = r.y.max(ctx.rect.y);
                let end = (r.y + r.h).min(bottom);
                if end > top {
                    let shown = Rect::new(r.x, top, r.w, end - top);
                    mesh.rect(shown, theme.header);
                    mesh.border(shown, m.divider_w, theme.frame);
                }
            }
            let r = column.rect;
            let top = r.y.max(ctx.rect.y);
            let end = (r.y + r.h).min(bottom);
            if end <= top || r.w <= 0.0 {
                continue;
            }
            let shown = Rect::new(r.x, top, r.w, end - top);
            mesh.rect(shown, theme.header);
            mesh.border(shown, m.divider_w, theme.frame);
            // **the number stays in sight** while any of the column does
            let label = Rect::new(r.x, top + m.pad * 0.5, r.w, caption);
            if label.y + label.h <= end {
                font::text_centered(mesh, &column.label, label, m.caption_scale, theme.text);
            }
            // **`+` on a folded folder, `-` on an open one**: what a press
            // does to the tracks it holds, on the toggle a header draws
            if let Some(cell) = column
                .fold
                .filter(|c| c.y >= ctx.rect.y && c.y + c.h <= bottom)
            {
                let folded = self
                    .folded
                    .as_ref()
                    .is_some_and(|f| f.contains(&self.tracks[column.track].name));
                let sign = if folded { "+" } else { "-" };
                track::draw_toggle(
                    &mut Draw::new(mesh, m, theme),
                    cell,
                    folded,
                    sign,
                    theme.selection,
                );
            }
        }
    }
}
