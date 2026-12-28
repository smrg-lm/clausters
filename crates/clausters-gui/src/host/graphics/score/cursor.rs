//! **Where the staves are, and what time it is**: the staff index and the
//! questions asked of it.
//!
//! An engraved page is a flat list of primitives, and a pitch needs it as
//! something else: the **staff index** (`index_staves`), which is what a ledger
//! line, a diatonic step and a press on blank paper are measured against. It is
//! built with the hit index (`super::hit`), once, when the display list
//! arrives, because the geometry never moves afterwards.
//!
//! Beside them, the two mappings a gesture needs: [`ScoreData::fit`], the
//! transform placing the page in its rectangle (the one every screen
//! coordinate goes through, in both directions), and [`ScoreData::head_ms`],
//! which reads the transport's position as a musical time on the client's
//! timemap.

use std::collections::HashMap;

use super::tess::staff_distance;
use super::{Affine, Bounds, Cursor, Entry, Prim, ScoreData, Staff};

/// One side of a row walked out from a press, as `(distance, entry)` in
/// order of distance: an entry that `sounds` and is nearer than `best` -- or as
/// near and drawn first -- becomes it, and the walk stops at the first entry
/// further than `best`, since none past it can be nearer.
fn nearest_on(
    side: impl Iterator<Item = (f32, u32)>,
    sounds: &impl Fn(u32) -> bool,
    best: &mut Option<(f32, u32)>,
) {
    for (off, i) in side {
        if best.is_some_and(|(o, _)| off > o) {
            break;
        }
        if sounds(i) && best.is_none_or(|(o, j)| off < o || i < j) {
            *best = Some((off, i));
        }
    }
}

/// How far from a staff, in diatonic steps, a press in note entry still
/// writes on it: the reach of four ledger lines.
const LEDGER_REACH: f32 = 8.0;

/// What a cursor's time is written to, in ms.
const TENTH: f64 = 0.1;
use clausters_gui_draw::rect::Rect;

impl ScoreData {
    /// Cluster the staff lines into staves. A staff line is the one primitive
    /// every system draws the same way -- one of the page's **longest**
    /// horizontal strokes -- and within a staff they sit exactly one space (two
    /// diatonic steps) apart, so a wider gap starts the next system.
    ///
    /// Long relative to the other horizontal strokes rather than to the page:
    /// a short phrase engraved onto a wide sheet draws its system across a
    /// fraction of the viewBox (a two-note page comes out 21000 units wide with
    /// a 2838-unit system), and measuring against the viewBox finds no staff at
    /// all. What this must tell a staff line apart from is a ledger line (a
    /// notehead wide) and a beam (a few noteheads), both far shorter. The rule
    /// is `clausters_notation::DisplayList::staves`' and is kept
    /// identical to it: a pitch position measured here and resolved there has
    /// to mean the same thing.
    pub(super) fn index_staves(&mut self) {
        // (length, y, stroke, id, x0)
        let horizontals: Vec<(f32, f32, f32, Option<&str>, f32)> = self
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Line { pts, width, id, .. }
                    if pts.len() == 2 && (pts[0][1] - pts[1][1]).abs() < 1.0 =>
                {
                    Some((
                        (pts[0][0] - pts[1][0]).abs(),
                        pts[0][1],
                        *width,
                        id.as_deref(),
                        pts[0][0].min(pts[1][0]),
                    ))
                }
                _ => None,
            })
            .collect();
        let longest = horizontals.iter().fold(0.0f32, |m, (len, ..)| m.max(*len));
        // **a staff line is what the engraver says is one**, where the page
        // says what its ids are; a page that does not is measured. The
        // engraver draws a measure's ledger lines inside its staff, under the
        // staff's id, so of the lines a staff measure holds its own are the
        // ones that run its whole width: a ledger line spans one notehead.
        let kinds = &self.kinds;
        let staff_kind =
            |id: Option<&str>| id.is_some_and(|id| kinds.get(id).is_some_and(|k| k == "staff"));
        let named = horizontals.iter().any(|(_, _, _, id, _)| staff_kind(*id));
        let mut widest: HashMap<&str, f32> = HashMap::new();
        for (len, _, _, id, _) in &horizontals {
            if let Some(id) = id.filter(|id| staff_kind(Some(id))) {
                let w = widest.entry(id).or_insert(0.0);
                *w = w.max(*len);
            }
        }
        let is_staff = |len: f32, id: Option<&str>| {
            if named {
                staff_kind(id) && id.is_some_and(|id| len >= widest[id] - 0.5)
            } else {
                len >= 0.5 * longest && longest > 0.0
            }
        };
        // **The ids of the lines that survived**, which is the staff's own
        // drawing and nothing else on the page: the same filter, so the set and
        // the staves cannot disagree about what a staff line is.
        let staff_lines = || {
            horizontals
                .iter()
                .filter(|(len, _, _, id, _)| is_staff(*len, *id))
        };
        let staff_ids: std::collections::HashSet<String> = staff_lines()
            .filter_map(|(_, _, _, id, _)| id.map(str::to_string))
            .collect();
        // **each staff measure's paper**, the union of its lines: what a
        // press between them finds and what its selection is drawn as
        self.staff_boxes.clear();
        for (len, y, width, id, x0) in staff_lines() {
            let Some(id) = id else { continue };
            let line = Bounds {
                x0: *x0,
                y0: y - 0.5 * width,
                x1: x0 + len,
                y1: y + 0.5 * width,
            };
            match self.staff_boxes.iter_mut().find(|(at, _)| at == id) {
                Some((_, b)) => *b = b.union(line),
                None => self.staff_boxes.push((id.to_string(), line)),
            }
        }
        let mut lines: Vec<(f32, f32)> = staff_lines()
            .map(|(_, y, width, _, _)| (*y, *width))
            .collect();
        self.staff_ids = staff_ids;
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        lines.dedup_by(|a, b| (a.0 - b.0).abs() < 0.5);
        self.staves.clear();
        let gap = 2.5 * self.step;
        let mut group: Option<Staff> = None;
        for (y, width) in lines {
            match &mut group {
                Some(s) if y - s.y1 <= gap => s.y1 = y,
                other => {
                    if let Some(s) = other.take() {
                        self.staves.push(s);
                    }
                    *other = Some(Staff {
                        y0: y,
                        y1: y,
                        width,
                    });
                }
            }
        }
        self.staves.extend(group);
    }

    /// Which staff **of the score** a drawn staff is: its rank inside its own
    /// system, not its place down the page.
    ///
    /// The two differ the moment a score wraps: the third system's upper staff
    /// is the fifth drawn on a two-staff page, and naming it staff 4 names a
    /// staff no model has. Systems come from the client (`systems`), because
    /// telling a grand staff from two systems is a notation fact -- a barline
    /// through the brace -- and not something a measurement settles. With none
    /// sent, a one-system page is the only case that can be right, and the rank
    /// down the page is that.
    fn staff_of_system(&self, staff: Staff) -> Option<usize> {
        let down_the_page = self.staves.iter().position(|s| *s == staff)?;
        let mid = 0.5 * (staff.y0 + staff.y1);
        let Some(system) = self
            .systems
            .iter()
            .find(|[y0, y1]| mid >= *y0 - self.step && mid <= *y1 + self.step)
        else {
            return Some(down_the_page);
        };
        Some(
            self.staves[..down_the_page]
                .iter()
                .filter(|s| {
                    let m = 0.5 * (s.y0 + s.y1);
                    m >= system[0] - self.step && m <= system[1] + self.step
                })
                .count(),
        )
    }

    /// The staff a page-y belongs to: the nearest one, since a note off the
    /// staff still belongs to it (that is what ledger lines are for).
    pub fn staff_at(&self, y: f32) -> Option<Staff> {
        self.staff_index_at(y).map(|i| self.staves[i])
    }

    /// Which of `staves` is nearest the page height `y`, by its place in
    /// them. The staves are top to bottom and apart, so the nearest is the
    /// first that has not ended above `y` or the one before it -- the upper of
    /// two equally near.
    pub(super) fn staff_index_at(&self, y: f32) -> Option<usize> {
        let below = self.staves.partition_point(|s| s.y1 < y);
        [below.checked_sub(1), Some(below)]
            .into_iter()
            .flatten()
            .filter(|&i| i < self.staves.len())
            .min_by(|&a, &b| {
                staff_distance(&self.staves[a], y).total_cmp(&staff_distance(&self.staves[b], y))
            })
    }

    /// Where an engraved element sits on its staff, in **whole diatonic steps
    /// from the staff's top line**, positive upward -- the absolute coordinate a
    /// pitch edit names instead of a displacement.
    ///
    /// It is the reading `ledger_ys` already performs, given a name: both
    /// measure the same page-y against the same staff in the same `step` units,
    /// which is what makes the position something the host may report without
    /// owning any notation. The client can derive the identical number from the
    /// display list it engraved and sent, so the two sides cannot disagree
    /// about it.
    ///
    /// The element's **first** primitive is its notehead (verovio draws it
    /// before the stem), and the anchor is that glyph's **placement origin**
    /// rather than the middle of its bounds: a SMuFL notehead is drawn about
    /// its origin, so the origin *is* the pitch, while the bounds' middle is
    /// only the same number for a vertically symmetric outline. Ledger lines
    /// can use the bounds -- they are centred on the ink -- but a pitch cannot,
    /// and `clausters_notation::DisplayList::staff_position` reads the
    /// origin, which this must agree with byte for byte.
    pub fn staff_position(&self, id: &str) -> Option<i32> {
        let y = self
            .prims
            .iter()
            .find(|p| p.id() == Some(id))
            .and_then(|p| {
                Some(match p {
                    Prim::Glyph { xf, .. } | Prim::Fill { xf, .. } => xf.ty,
                    Prim::Line { pts, .. } => {
                        let (lo, hi) = pts.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
                            (lo.min(p[1]), hi.max(p[1]))
                        });
                        if lo > hi {
                            return None;
                        }
                        0.5 * (lo + hi)
                    }
                    Prim::Text { y, .. } => *y,
                })
            })?;
        let staff = self.staff_at(y)?;
        Some((((staff.y0 - y) / self.step).round()) as i32)
    }

    /// Where a press on a staff landed, for a page in note entry: which
    /// staff, how far up it, and the element whose column it fell in.
    ///
    /// This is the gesture's whole contribution, and the division is the same
    /// one every other score gesture keeps: the host measures the *page*, which
    /// is the only thing it has, and names what it found by the ids the client
    /// engraved. It decides no duration, no pitch and no spelling -- a staff
    /// position is not a pitch until something knows the clef and the key, and
    /// the host knows neither.
    ///
    /// `at` is the sounding element of that staff nearest the press across,
    /// so a client writes at the time it stands for; `None` is a staff with
    /// nothing on it. A press further from every staff than its ledger lines
    /// reach is on none, and `None` comes back.
    pub fn entry_at(&self, rect: Rect, x: f32, y: f32) -> Option<Entry> {
        let inv = self.fit(rect).invert()?;
        let [px, py] = inv.apply(x, y);
        let staff = self.staff_at(py)?;
        if staff_distance(&staff, py) > LEDGER_REACH * self.step {
            return None;
        }
        let index = self.staff_of_system(staff)?;
        // The elements of this staff, which is the nearest one to each: a hit
        // is placed by where it is drawn, exactly as a note off the staff still
        // belongs to the staff its ledger lines count from.
        let at = self
            .staff_index_at(py)
            .and_then(|row| self.nearest_element(row, px))
            .map(|h| h.id.clone());
        Some(Entry {
            staff: index,
            position: (((staff.y0 - py) / self.step).round()) as i32,
            at,
        })
    }

    /// **The sounding element of staff `row` nearest `x` across**, the first
    /// drawn of two as near. The row is in order of `x`, so the search starts
    /// where `x` falls and walks out both ways, and a side stops once what it
    /// reaches is further than the nearest found: what it visits is the
    /// neighbourhood of the press, not the page.
    fn nearest_element(&self, row: usize, x: f32) -> Option<&super::HitBox> {
        let row = self.rows.get(row)?;
        let start = row.partition_point(|(at, _)| *at < x);
        let sounds = |i: u32| self.elements.contains(&self.hits[i as usize].id);
        let mut best = None;
        nearest_on(
            row[start..].iter().map(|&(at, i)| (at - x, i)),
            &sounds,
            &mut best,
        );
        nearest_on(
            row[..start].iter().rev().map(|&(at, i)| (x - at, i)),
            &sounds,
            &mut best,
        );
        best.map(|(_, i)| &self.hits[i as usize])
    }

    /// **Where what is drawn after `x` starts, on the staff at height `y`**:
    /// the next element that sounds, or the end of the measure's staff lines,
    /// whichever is first. The lines are drawn a measure at a time, so the one
    /// that holds `x` ends at its barline.
    fn after(&self, y: f32, x: f32) -> Option<f32> {
        let row = self.rows.get(self.staff_index_at(y)?)?;
        let hit = |i: u32| &self.hits[i as usize];
        let sounding = row
            .iter()
            .map(|(_, i)| hit(*i))
            .filter(|h| h.bounds.x0 > x && self.elements.contains(&h.id))
            .map(|h| h.bounds.x0)
            .min_by(f32::total_cmp);
        let barline = row
            .iter()
            .map(|(_, i)| hit(*i))
            .filter(|h| h.bounds.x0 <= x && h.bounds.x1 > x && !self.elements.contains(&h.id))
            .filter(|h| h.bounds.x1 - h.bounds.x0 > 4.0 * self.step)
            .map(|h| h.bounds.x1)
            .min_by(f32::total_cmp);
        [sounding, barline]
            .into_iter()
            .flatten()
            .min_by(f32::total_cmp)
    }

    /// **The rectangle the edit cursor covers**, in page units: the column of
    /// its element (or, at the end of a voice, past it and against what is
    /// drawn next, a barline as a rule, or part of the way there, inside a
    /// long rest), over the
    /// staff it names in that element's system, a step beyond its lines.
    pub fn edit_cursor_box(&self) -> Option<super::Bounds> {
        let cursor = self.edit_cursor.as_ref()?;
        let column = self.boxes_of(&cursor.at).next()?.bounds;
        let mid = 0.5 * (column.y0 + column.y1);
        let own = self.staff_at(mid)?;
        // the staves of the system the element is in, top down
        let system = self
            .systems
            .iter()
            .find(|[y0, y1]| mid >= *y0 - 8.0 * self.step && mid <= *y1 + 8.0 * self.step);
        let staves: Vec<Staff> = match system {
            Some([y0, y1]) => self
                .staves
                .iter()
                .copied()
                .filter(|s| {
                    let m = 0.5 * (s.y0 + s.y1);
                    m >= y0 - self.step && m <= y1 + self.step
                })
                .collect(),
            None => vec![own],
        };
        let staff = staves.get(cursor.staff).copied().unwrap_or(own);
        let width = (column.x1 - column.x0).max(2.0 * self.step);
        // its dots are the element's too
        let past = self.boxes_of(&cursor.at).map(|h| h.bounds.x1);
        let past = past.fold(column.x1, f32::max);
        let x0 = if cursor.end {
            let next = self.after(mid, past);
            let against = next.map(|x| x - width - self.step);
            against.unwrap_or(f32::MIN).max(past + self.step)
        } else {
            let from = column.x0 - 0.25 * self.step;
            let to = self.after(mid, past).unwrap_or(from + width) - width;
            from + cursor.into * (to - from).max(0.0)
        };
        Some(super::Bounds {
            x0,
            x1: x0 + width + 0.5 * self.step,
            y0: staff.y0 - self.step,
            y1: staff.y1 + self.step,
        })
    }

    /// The musical time (ms) the cursor sits at this frame: the engine clock
    /// mapped through the `playhead_at` origin while a pass is playing, else the
    /// static `playhead`. `sample_clock` is the engine's sample count and
    /// `host_rate` the server's sample rate, used when the widget names none.
    pub fn head_ms(&self, sample_clock: f64, host_rate: f64) -> f64 {
        let rate = if self.sample_rate > 0.0 {
            self.sample_rate
        } else {
            host_rate
        };
        if self.playhead_at >= 0.0 && sample_clock > 0.0 && rate > 0.0 {
            let swept = ((sample_clock - self.playhead_at) / rate) * 1000.0;
            if self.playhead_loop_len > 0.0 {
                // The same wrap the timeline views' chrome does, in ms: a
                // repeated passage keeps the cursor inside it. `rem_euclid`
                // so a loop starting past the anchor never parks the cursor
                // left of the region during the first pass.
                let start = self.playhead_loop_start.max(0.0);
                start + (swept - start).rem_euclid(self.playhead_loop_len)
            } else {
                swept
            }
        } else {
            self.playhead
        }
    }

    /// The cursor active at musical time `head` (ms): the last one whose time
    /// is at or before it, or the first; none before time zero. A cursor's
    /// time is written to a tenth, so one a little after `head` is at it.
    pub(super) fn cursor_at(&self, head: f64) -> Option<Cursor> {
        let i = self.cursors.partition_point(|c| c.t <= head + TENTH);
        let c = self.cursors.get(i.saturating_sub(1))?;
        (head >= 0.0).then_some(*c)
    }

    /// Where the playback cursor stands at `head` (ms) on the page fitted into
    /// `rect`: the line it is drawn as.
    pub fn cursor_place(&self, rect: Rect, head: f64) -> Option<Rect> {
        let c = self.cursor_at(head)?;
        let fit = self.fit(rect);
        let ([x, y0], [_, y1]) = (fit.apply(c.x, c.y0), fit.apply(c.x, c.y1));
        Some(Rect::new(x, y0, 0.0, y1 - y0))
    }

    /// The transform fitting the whole page into `rect`, preserving aspect and
    /// centring (uniform scale, no navigation yet). Returns identity for an
    /// empty page so a def with no geometry is a harmless no-op.
    pub fn fit(&self, rect: Rect) -> Affine {
        if self.vb_w <= 0.0 || self.vb_h <= 0.0 {
            return Affine::IDENTITY;
        }
        let s = (rect.w / self.vb_w)
            .min(rect.h / self.vb_h)
            .max(f32::MIN_POSITIVE);
        Affine::scaled(
            rect.x + (rect.w - s * self.vb_w) * 0.5,
            rect.y + (rect.h - s * self.vb_h) * 0.5,
            s,
            s,
        )
    }

    /// How many **diatonic steps** a vertical drag of `dy` screen pixels
    /// amounts to, with the page fitted into `rect`: dragging up (a negative
    /// `dy`) is positive, and the result is whole steps -- a pitch has no
    /// in-between position, so the gesture quantizes rather than the client.
    pub fn steps_for(&self, rect: Rect, dy: f32) -> i32 {
        let px = self.step * self.fit(rect).sy;
        if px <= 0.0 {
            return 0;
        }
        (-dy / px).round() as i32
    }
}
