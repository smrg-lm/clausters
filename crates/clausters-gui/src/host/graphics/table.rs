//! **Rows of data**: what a list, a table and a tree are, and where each of
//! their parts is drawn.
//!
//! One model for the three, because they are one structure: a list is the
//! one-column case, and a tree is rows that carry a depth -- a branch row folds
//! the rows under it that are deeper than it. What the host knows is the rows it
//! was sent, which are open, which are selected and which column the owner says
//! they are ordered by; ordering them is the owner's, since the host holds no
//! document.
//!
//! The geometry ([`Geometry`]) is the one function the drawing and the press
//! both read, so a row is hit where it is drawn. Only the rows on screen are
//! laid down: a list of ten thousand rows costs the rows that fit.

use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font::{self, symbol};
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::metrics::line_box;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::{Tint, over, with_alpha};

use super::controls::{self, ToggleView};
use crate::host::values::length::Length;

/// How wide a column is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum ColumnW {
    /// An even part of what the others leave.
    #[default]
    Share,
    /// A length its owner says.
    Fixed(Length),
    /// As wide as its title and the widest of its cells.
    Fit,
    /// As wide as its title and the widest of these texts, for a column that
    /// keeps its width whatever rows it lists.
    Widest(&'static [&'static str]),
}

/// One column: its title, and how wide it is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Column {
    pub title: String,
    pub w: ColumnW,
}

/// **How wide what column `c` holds is**, its title and the room round it
/// included; `sorts` where a header has a mark's room too. `None` for a
/// column measured by nothing it holds.
pub fn measured(
    columns: &[Column],
    rows: &[Row],
    c: usize,
    sorts: bool,
    size: f32,
    m: &Metrics,
) -> Option<f32> {
    let column = columns.get(c)?;
    let widest = match column.w {
        ColumnW::Share | ColumnW::Fixed(_) => return None,
        ColumnW::Widest(texts) => texts
            .iter()
            .map(|t| font::width(t, size))
            .fold(0.0, f32::max),
        ColumnW::Fit => {
            let lead = Lead::of(rows);
            rows.iter()
                .filter_map(|row| {
                    let cell = font::width(row.cells.get(c)?, size);
                    let before = if c == 0 {
                        Geometry::indent(row, lead, size, m)
                    } else {
                        0.0
                    };
                    Some(cell + before)
                })
                .fold(0.0, f32::max)
        }
    };
    let mark = if sorts {
        font::height(size) + m.pad
    } else {
        0.0
    };
    let title = font::width(&column.title, size) + mark;
    Some((widest.max(title) + 2.0 * m.pad + m.gap).ceil())
}

/// One row: its cells, how deep it is, and whether it is a branch and open.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Row {
    pub cells: Vec<String>,
    /// How many levels under the top this row is -- `0` for a flat list.
    pub depth: u32,
    /// `Some` for a **branch**: whether the rows under it are shown.
    pub open: Option<bool>,
    /// Drawn in the dim ink: a row that is there and not in force.
    pub dim: bool,
    /// `Some` for a row with a **check** before its first cell: whether it
    /// is on.
    pub check: Option<bool>,
    /// The color of what the row is, as a swatch before its first cell.
    pub color: Option<Tint>,
}

/// **How many rows a table carries as a prop**: fifty thousand.
///
/// A table's rows ride its def and every `set` of them, as JSON in one OSC
/// argument, and there is no second way in. Measured
/// (`tests/table_rows_cost.rs`, a release host): a thousand rows of three
/// cells are 35 kB and a third of a millisecond to replace, twenty thousand
/// are 700 kB and ten milliseconds, a hundred thousand are 3.5 MB and
/// thirty-seven -- past the thirty-three a frame is. So the line is where a
/// `set` is still well inside a frame, at about nineteen milliseconds and
/// under two megabytes. What bounds a table sooner is its carrier and not
/// the host: a datagram holds some eighteen hundred rows, a stream frame
/// (16 MiB by default) nine times the line.
///
/// It is a line and not a wall. A table past it is shown whole, and the host
/// says so once a set ([`warn_past_the_wire`]): a list that long is one its
/// owner pages -- it holds the rows, and sends the stretch a reader is in --
/// rather than one that needs a second format for rows.
pub const WIRE_ROWS: usize = 50_000;

/// Says that a table of `rows` rows is past [`WIRE_ROWS`], when it is.
pub fn warn_past_the_wire(rows: usize) {
    if rows > WIRE_ROWS {
        crate::host::diag::warn!(
            "a table of {rows} rows: past {WIRE_ROWS} a set of them costs more than a frame              -- hold the list and send the stretch on screen"
        );
    }
}

/// The rows a reader sees: every row but those under a folded branch, as
/// indices into `rows`.
pub fn visible(rows: &[Row]) -> Vec<usize> {
    let mut out = Vec::with_capacity(rows.len());
    // The depth under which rows are hidden, while inside a folded branch.
    let mut hidden_below: Option<u32> = None;
    for (i, row) in rows.iter().enumerate() {
        if let Some(d) = hidden_below {
            if row.depth > d {
                continue;
            }
            hidden_below = None;
        }
        out.push(i);
        if row.open == Some(false) {
            hidden_below = Some(row.depth);
        }
    }
    out
}

/// **What stands before the first cells of the rows**, whichever row has it:
/// each has its room in every row, so the cells line up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lead {
    /// A branch's mark: the rows are a tree.
    tree: bool,
    check: bool,
    color: bool,
}

impl Lead {
    pub fn of(rows: &[Row]) -> Self {
        Self {
            tree: rows.iter().any(|r| r.open.is_some()),
            check: rows.iter().any(|r| r.check.is_some()),
            color: rows.iter().any(|r| r.color.is_some()),
        }
    }
}

/// The row a `Left` on row `i` goes to: the branch it is under, if any.
pub fn parent(rows: &[Row], i: usize) -> Option<usize> {
    let depth = rows.get(i)?.depth;
    (0..i).rev().find(|&j| rows[j].depth < depth)
}

/// The height of one row.
pub fn row_h(size: f32, m: &Metrics) -> f32 {
    line_box(size, m)
}

/// The width one level of a tree indents by, and the cell a branch's
/// disclosure mark takes.
fn level_w(size: f32, m: &Metrics) -> f32 {
    font::height(size) + m.pad
}

/// The side of a row's swatch.
fn swatch_w(size: f32) -> f32 {
    font::height(size) * 0.75
}

/// How much of its ink a dimmed row's text keeps over a fill.
const DIM: f32 = 0.55;

/// Where the parts of a placed list are.
#[derive(Debug, Clone, PartialEq)]
pub struct Geometry {
    /// The header strip -- zero tall when no column has a title.
    pub header: Rect,
    /// Where the rows are drawn, under the header.
    pub list: Rect,
    /// Each column's left edge and width.
    pub columns: Vec<(f32, f32)>,
    pub row_h: f32,
    /// How tall all the visible rows are together.
    pub content: f32,
}

impl Geometry {
    /// The geometry of `columns` and `shown` rows in `body`, drawn at `size`.
    /// `scale` turns a column's logical width into the placement's pixels,
    /// and `fits` is how wide each column measured is ([`measured`]).
    #[allow(clippy::too_many_arguments)] // what is placed, and what it is measured by
    pub fn new(
        body: Rect,
        columns: &[Column],
        fits: &[Option<f32>],
        shown: usize,
        size: f32,
        scale: f32,
        m: &Metrics,
    ) -> Self {
        let rh = row_h(size, m);
        let header_h = if columns.iter().any(|c| !c.title.is_empty()) {
            rh.min(body.h)
        } else {
            0.0
        };
        let header = Rect::new(body.x, body.y, body.w, header_h);
        let list = Rect::new(
            body.x,
            body.y + header_h,
            body.w,
            (body.h - header_h).max(0.0),
        );
        // The named widths first; the rest share what is left evenly.
        let n = columns.len().max(1);
        let said: Vec<Option<f32>> = columns
            .iter()
            .enumerate()
            .map(|(c, column)| match column.w {
                ColumnW::Share => None,
                ColumnW::Fixed(w) => Some(w.px(m, scale)),
                ColumnW::Fit | ColumnW::Widest(_) => fits.get(c).copied().flatten(),
            })
            .collect();
        let fixed: f32 = said.iter().flatten().sum();
        // A list with no columns is one column filling the body.
        let free = said.iter().filter(|w| w.is_none()).count().max(1);
        let share = ((body.w - fixed).max(0.0)) / free as f32;
        let mut x = body.x;
        let widths: Vec<f32> = if columns.is_empty() {
            vec![body.w]
        } else {
            said.into_iter().map(|w| w.unwrap_or(share)).collect()
        };
        let columns = widths
            .into_iter()
            .take(n)
            .map(|w| {
                let at = x;
                x += w;
                (at, w)
            })
            .collect();
        Geometry {
            header,
            list,
            columns,
            row_h: rh,
            content: rh * shown as f32,
        }
    }

    /// How far the list can scroll.
    pub fn max_scroll(&self) -> f32 {
        self.span().most()
    }

    /// The list's axis: its rows, and the height that shows them.
    pub fn span(&self) -> crate::host::scroll::Span {
        crate::host::scroll::Span::new(self.content, self.list.h)
    }

    /// The rectangle of the `k`-th visible row at scroll `scroll` -- outside the
    /// list when it is scrolled out of it.
    pub fn row(&self, k: usize, scroll: f32) -> Rect {
        Rect::new(
            self.list.x,
            self.list.y + k as f32 * self.row_h - scroll,
            self.list.w,
            self.row_h,
        )
    }

    /// The visible rows that are on screen at `scroll`, as positions in the
    /// visible order.
    pub fn on_screen(&self, shown: usize, scroll: f32) -> std::ops::Range<usize> {
        if self.row_h <= 0.0 {
            return 0..0;
        }
        let first = (scroll / self.row_h).floor().max(0.0) as usize;
        let last = ((scroll + self.list.h) / self.row_h).ceil() as usize;
        first.min(shown)..last.min(shown)
    }

    /// The position in the visible order of the row under `y`, if any.
    pub fn row_at(&self, shown: usize, scroll: f32, x: f64, y: f64) -> Option<usize> {
        if !self.list.contains(x, y) || self.row_h <= 0.0 {
            return None;
        }
        let k = ((y - self.list.y as f64 + scroll as f64) / self.row_h as f64).floor();
        (k >= 0.0 && (k as usize) < shown).then_some(k as usize)
    }

    /// The column whose header is under `(x, y)`.
    pub fn header_at(&self, x: f64, y: f64) -> Option<usize> {
        if !self.header.contains(x, y) {
            return None;
        }
        self.columns
            .iter()
            .position(|(at, w)| x >= *at as f64 && x < (*at + *w) as f64)
    }

    /// **How far in row `row`'s first cell starts**: its depth, in a tree
    /// the room a branch's mark takes, so the leaves line up under their
    /// branches, and the room of a check and a swatch where the rows have
    /// them.
    pub fn indent(row: &Row, lead: Lead, size: f32, m: &Metrics) -> f32 {
        let room = |has: bool, w: f32| if has { w + m.check_gap } else { 0.0 };
        Self::nested(row, lead, size, m)
            + room(lead.check, m.check_w)
            + room(lead.color, swatch_w(size))
    }

    /// How far in what stands before a row's first cell starts.
    fn nested(row: &Row, lead: Lead, size: f32, m: &Metrics) -> f32 {
        (row.depth + u32::from(lead.tree)) as f32 * level_w(size, m)
    }

    /// **The check of `row`**, drawn in `at`, and the room a press on it has.
    pub fn check(&self, at: Rect, row: &Row, lead: Lead, size: f32, m: &Metrics) -> Rect {
        let x = at.x + m.pad + Self::nested(row, lead, size, m);
        Rect::new(x, at.y, m.check_w + m.check_gap, at.h)
    }

    /// The disclosure mark of a branch row at `depth`, inside `row`.
    pub fn disclosure(&self, row: Rect, depth: u32, size: f32, m: &Metrics) -> Rect {
        let w = level_w(size, m);
        Rect::new(row.x + m.pad + depth as f32 * w, row.y, w, row.h)
    }

    /// The scroll that keeps visible row `k` on screen, from `scroll`.
    pub fn reveal(&self, k: usize, scroll: f32) -> f32 {
        self.span()
            .reveal(scroll, k as f32 * self.row_h, self.row_h, 0.0)
    }
}

/// What a list is drawn with this frame.
pub struct Look<'a> {
    pub columns: &'a [Column],
    pub rows: &'a [Row],
    pub shown: &'a [usize],
    pub selected: &'a [usize],
    /// The row under the pointer, as an index into `rows`.
    pub hover: Option<usize>,
    /// The column the rows are ordered by, and whether it is ascending.
    pub sort: Option<(usize, bool)>,
    pub scroll: f32,
    pub size: f32,
    /// A line drawn in the list when it has no rows to show -- an error, or
    /// "empty".
    pub empty: Option<&'a str>,
    /// The cell, by its row and its column, drawn with nothing in it: the
    /// one a field stands over.
    pub under: Option<(usize, usize)>,
    /// **The gap a carry over the rows would land in**: before this row, in
    /// the order shown, or after the last.
    pub gap: Option<usize>,
}

/// Draws a list: its ground, its header, the rows on screen and a scroll mark.
pub fn draw(d: &mut Draw, g: &Geometry, look: &Look) {
    let (mesh, m, theme) = d.parts();
    let size = look.size;
    let glyph = font::height(size);
    let ty = |r: Rect| r.y + (r.h - glyph) * 0.5;
    mesh.rect(g.list, theme.field);
    // The header: each title, the ordering mark on the column the rows are
    // ordered by, and a hairline between columns.
    if g.header.h > 0.0 {
        mesh.rect(g.header, theme.header);
        for (c, (x, w)) in g.columns.iter().enumerate() {
            let cell = Rect::new(*x, g.header.y, *w, g.header.h);
            let title = look.columns.get(c).map_or("", |c| c.title.as_str());
            let mark = match look.sort {
                Some((sc, up)) if sc == c => Some(if up {
                    symbol::POINT_UP
                } else {
                    symbol::POINT_DOWN
                }),
                _ => None,
            };
            let room = if mark.is_some() { glyph + m.pad } else { 0.0 };
            font::text_ellipsis(
                mesh,
                title,
                cell.x + m.pad,
                ty(cell),
                (cell.w - 2.0 * m.pad - room).max(0.0),
                size,
                theme.text_dim,
            );
            if let Some(mark) = mark {
                font::text(
                    mesh,
                    &mark.to_string(),
                    cell.x + cell.w - m.pad - glyph,
                    ty(cell),
                    size,
                    theme.accent,
                );
            }
            if c > 0 {
                mesh.rect(
                    Rect::new(*x, g.header.y, m.divider_w, g.header.h),
                    theme.separator,
                );
            }
        }
        mesh.rect(
            Rect::new(
                g.header.x,
                g.header.y + g.header.h - m.divider_w,
                g.header.w,
                m.divider_w,
            ),
            theme.separator,
        );
    }
    // The rows, cut to the list: a row half scrolled out shows its half.
    let outer = mesh.clip();
    let inner = outer.map_or(g.list, |c| c.intersect(g.list));
    mesh.set_clip(Some(inner));
    if look.shown.is_empty()
        && let Some(line) = look.empty
    {
        font::text_ellipsis(
            mesh,
            line,
            g.list.x + m.pad,
            g.list.y + m.pad,
            (g.list.w - 2.0 * m.pad).max(0.0),
            size,
            theme.text_dim,
        );
    }
    let level = level_w(size, m);
    let lead = Lead::of(look.rows);
    for k in g.on_screen(look.shown.len(), look.scroll) {
        let i = look.shown[k];
        let row = &look.rows[i];
        let r = g.row(k, look.scroll);
        let fill = if look.selected.contains(&i) {
            Some(theme.accent_dim)
        } else if look.hover == Some(i) {
            Some(theme.hover)
        } else {
            None
        };
        if let Some(fill) = fill {
            mesh.rect(r, fill);
        }
        let ink = match fill {
            // a row dimmed is dim selected too, in the ink its fill takes
            Some(fill) if row.dim => over(with_alpha(theme.text_on(fill), DIM), fill),
            Some(fill) => theme.text_on(fill),
            None if row.dim => theme.text_dim,
            None => theme.text,
        };
        for (c, (x, w)) in g.columns.iter().enumerate() {
            let mut left = *x + m.pad;
            // The first cell carries the tree: the depth, and a branch's mark.
            if c == 0 {
                let indent = row.depth as f32 * level;
                if let Some(open) = row.open {
                    let mark = if open {
                        symbol::POINT_DOWN
                    } else {
                        symbol::POINT_RIGHT
                    };
                    font::text(
                        mesh,
                        &mark.to_string(),
                        left + indent,
                        ty(r),
                        size,
                        theme.accent,
                    );
                }
                left += Geometry::indent(row, lead, size, m);
                if let Some(color) = row.color.map(|tint| tint.on(theme)) {
                    let side = swatch_w(size);
                    let at = Rect::new(
                        left - m.check_gap - side,
                        r.y + (r.h - side) * 0.5,
                        side,
                        side,
                    );
                    mesh.round_rect(at, m.check_radius.min(side * 0.5), color);
                }
            }
            if look.under == Some((i, c)) {
                continue;
            }
            let text = row.cells.get(c).map_or("", String::as_str);
            font::text_ellipsis(
                mesh,
                text,
                left,
                ty(r),
                (*x + *w - m.pad - left).max(0.0),
                size,
                ink,
            );
        }
    }
    // The checks, each the design system's own.
    for k in g.on_screen(look.shown.len(), look.scroll) {
        let row = &look.rows[look.shown[k]];
        if let Some(on) = row.check {
            let at = g.check(g.row(k, look.scroll), row, lead, size, d.m);
            controls::toggle(d, on, None, None, at, ToggleView::Check, false, size);
        }
    }
    let (mesh, m, theme) = d.parts();
    if let Some(gap) = look.gap {
        let thick = 2.0 * m.divider_w;
        let y = g.row(gap, look.scroll).y - thick * 0.5;
        let y = y.clamp(g.list.y, (g.list.y + g.list.h - thick).max(g.list.y));
        mesh.rect(Rect::new(g.list.x, y, g.list.w, thick), theme.accent);
    }
    mesh.set_clip(outer);
    // Where the view stands in the rows, when they do not all fit.
    let max = g.max_scroll();
    if max > 0.0 && g.list.h > 0.0 {
        let thick = m.track_thick.min(g.list.w);
        let len = (g.list.h * g.list.h / g.content).max(m.handle_grip.min(g.list.h));
        let at = (look.scroll / max) * (g.list.h - len);
        mesh.rect(
            Rect::new(g.list.x + g.list.w - thick, g.list.y + at, thick, len),
            theme.accent_dim,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(depth: u32, open: Option<bool>) -> Row {
        Row {
            cells: vec![format!("{depth}")],
            depth,
            open,
            ..Row::default()
        }
    }

    #[test]
    fn a_folded_branch_hides_what_is_deeper_than_it_and_nothing_else() {
        let rows = vec![
            row(0, Some(false)),
            row(1, None),
            row(1, Some(true)),
            row(2, None),
            row(0, Some(true)),
            row(1, None),
        ];
        assert_eq!(visible(&rows), vec![0, 4, 5]);
        let mut open = rows.clone();
        open[0].open = Some(true);
        open[2].open = Some(false);
        assert_eq!(visible(&open), vec![0, 1, 2, 4, 5]);
        assert_eq!(parent(&rows, 3), Some(2));
        assert_eq!(parent(&rows, 5), Some(4));
        assert_eq!(parent(&rows, 0), None);
    }

    /// **The cell a field stands over draws no text**: what is drawn is the
    /// list with nothing in that cell.
    #[test]
    fn the_cell_under_a_field_draws_no_text() {
        use clausters_gui_draw::{paint::Mesh, theme::Theme};
        let m = Metrics::default();
        let drawn = |cell: &str, under: Option<(usize, usize)>| {
            let mut rows = vec![row(0, None), row(0, None)];
            rows[1].cells = vec![cell.into()];
            let g = Geometry::new(Rect::new(0.0, 0.0, 200.0, 100.0), &[], &[], 2, 2.0, 1.0, &m);
            let look = Look {
                columns: &[],
                rows: &rows,
                shown: &[0, 1],
                selected: &[],
                hover: None,
                sort: None,
                scroll: 0.0,
                size: 2.0,
                empty: None,
                under,
                gap: None,
            };
            let mut mesh = Mesh::new();
            draw(&mut Draw::new(&mut mesh, &m, &Theme::default()), &g, &look);
            mesh.triangle_bounds()
        };
        assert_ne!(drawn("verse", None), drawn("", None));
        assert_eq!(drawn("verse", Some((1, 0))), drawn("", None));
    }

    #[test]
    fn named_widths_are_kept_and_the_rest_share_what_is_left() {
        let m = Metrics::default();
        let cols = vec![
            Column {
                title: "name".into(),
                w: ColumnW::Share,
            },
            Column {
                title: "size".into(),
                w: ColumnW::Fixed(Length::Px(60.0)),
            },
        ];
        let g = Geometry::new(
            Rect::new(0.0, 0.0, 300.0, 200.0),
            &cols,
            &[],
            10,
            2.0,
            1.0,
            &m,
        );
        assert_eq!(g.columns, vec![(0.0, 240.0), (240.0, 60.0)]);
        assert!(g.header.h > 0.0, "a titled column has a header");
        assert_eq!(g.list.y, g.header.h);
        assert_eq!(g.header_at(250.0, 2.0), Some(1));
        let untitled = Geometry::new(Rect::new(0.0, 0.0, 300.0, 200.0), &[], &[], 3, 2.0, 1.0, &m);
        assert_eq!(untitled.header.h, 0.0);
        assert_eq!(untitled.columns, vec![(0.0, 300.0)]);
    }

    #[test]
    fn only_the_rows_on_screen_are_laid_down_and_a_row_is_hit_where_it_is() {
        let m = Metrics::default();
        let g = Geometry::new(
            Rect::new(0.0, 0.0, 200.0, 100.0),
            &[],
            &[],
            10_000,
            2.0,
            1.0,
            &m,
        );
        let range = g.on_screen(10_000, 0.0);
        assert!(range.len() <= (100.0 / g.row_h).ceil() as usize + 1);
        let scroll = 50.0 * g.row_h;
        let k = g
            .row_at(10_000, scroll, 10.0, (g.row_h * 0.5) as f64)
            .unwrap();
        assert_eq!(k, 50);
        let r = g.row(k, scroll);
        assert!(r.contains(10.0, (g.row_h * 0.5) as f64));
        // Revealing a row below the view brings its foot to the list's foot.
        let to = g.reveal(200, 0.0);
        assert!((g.row(200, to).y + g.row_h - (g.list.y + g.list.h)).abs() < 0.01);
    }
}
