//! **One choice, several presentations**: the geometry and the drawing of a
//! `choice` in each of its views.
//!
//! A combobox, a radio group, a segmented control, a row of tabs, a pager and
//! a list all hold the same thing -- some options and which one is current --
//! and differ only in the picture. So they are one element
//! ([`crate::host::elements`]'s `choice`) and this module is the pictures: for
//! each view, the **parts** it is made of ([`parts`]), which is the one
//! function the drawing and the press both read. A part is hit where it is
//! drawn because there is no second derivation of where it is.

use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font::{self, Family, symbol};
use clausters_gui_draw::metrics::{Elevation, Metrics};
use clausters_gui_draw::metrics::{control_box, text_box};
use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Theme;

use super::controls;

/// How a choice is presented.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum View {
    /// A field showing the chosen option, with a list that opens under it.
    #[default]
    Combo,
    /// Every option on a row of its own, with a mark beside the chosen one.
    Radio,
    /// The options side by side in one bar of equal segments.
    Segmented,
    /// The options as tabs: side by side, each as wide as its name.
    Tabs,
    /// Two arrows and the position between them: one step at a time.
    Pager,
    /// Every option on a row of its own, the chosen one lit.
    List,
}

impl View {
    pub(crate) fn from_str(s: &str) -> Option<View> {
        Some(match s {
            "combo" => View::Combo,
            "radio" => View::Radio,
            "segmented" => View::Segmented,
            "tabs" => View::Tabs,
            "pager" => View::Pager,
            "list" => View::List,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            View::Combo => "combo",
            View::Radio => "radio",
            View::Segmented => "segmented",
            View::Tabs => "tabs",
            View::Pager => "pager",
            View::List => "list",
        }
    }

    /// Whether the options stand on rows of their own, one under another.
    fn stacked(self) -> bool {
        matches!(self, View::Radio | View::List)
    }
}

/// One thing a hand can land on in a choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The option at this index.
    Option(usize),
    /// A combobox's field: a press opens the list.
    Field,
    /// A pager's arrows.
    Prev,
    Next,
    /// The tabs from this index on, which did not fit: a press lists them.
    More(usize),
}

/// The width one tab takes: its name, measured in the face it is drawn in
/// ([`draw_tab_list`]), with a panel tab's inset on either side, so every
/// row of tabs spaces its names as a panel's bar does.
fn tab_w(option: &str, size: f32, m: &Metrics) -> f32 {
    font::width_in(Family::UiMedium, option, size) + 2.0 * m.tab_inset
}

/// The side of a pager's arrow cell.
fn arrow_w(size: f32, m: &Metrics) -> f32 {
    font::height(size) + 2.0 * m.pad
}

/// The text a pager shows between its arrows.
pub fn pager_text(options: &[String], index: usize) -> String {
    if options.is_empty() {
        return String::new();
    }
    format!("{} / {}", index + 1, options.len())
}

/// **The parts of a choice**, each with the rectangle it is drawn in, inside
/// `body` -- the control's body, its label strip already taken off.
pub fn parts(
    view: View,
    options: &[String],
    body: Rect,
    size: f32,
    m: &Metrics,
) -> Vec<(Part, Rect)> {
    let n = options.len();
    match view {
        View::Combo => vec![(Part::Field, body)],
        View::Radio | View::List => {
            let row = row_h(size, m);
            (0..n)
                .map(|i| {
                    (
                        Part::Option(i),
                        Rect::new(body.x, body.y + i as f32 * row, body.w, row),
                    )
                })
                .collect()
        }
        View::Segmented => {
            if n == 0 {
                return Vec::new();
            }
            let w = body.w / n as f32;
            (0..n)
                .map(|i| {
                    (
                        Part::Option(i),
                        Rect::new(body.x + i as f32 * w, body.y, w, body.h),
                    )
                })
                .collect()
        }
        View::Tabs => {
            let widths: Vec<f32> = options.iter().map(|o| tab_w(o, size, m)).collect();
            let more = tab_w(&symbol::MENU.to_string(), size, m);
            let total: f32 = widths.iter().sum();
            let fit = if total <= body.w {
                n
            } else {
                let mut used = 0.0;
                widths
                    .iter()
                    .take_while(|w| {
                        used += **w;
                        used + more <= body.w
                    })
                    .count()
            };
            let mut x = body.x;
            let mut out: Vec<(Part, Rect)> = widths[..fit]
                .iter()
                .enumerate()
                .map(|(i, w)| {
                    let r = Rect::new(x, body.y, *w, body.h);
                    x += w;
                    (Part::Option(i), r)
                })
                .collect();
            if fit < n {
                let w = more.min((body.x + body.w - x).max(0.0));
                out.push((Part::More(fit), Rect::new(x, body.y, w, body.h)));
            }
            out
        }
        View::Pager => {
            let a = arrow_w(size, m).min(body.w * 0.5);
            vec![
                (Part::Prev, Rect::new(body.x, body.y, a, body.h)),
                (
                    Part::Next,
                    Rect::new(body.x + body.w - a, body.y, a, body.h),
                ),
            ]
        }
    }
}

/// The part under `(x, y)`.
pub fn part_at(parts: &[(Part, Rect)], x: f64, y: f64) -> Option<Part> {
    parts
        .iter()
        .find(|(_, r)| r.contains(x, y))
        .map(|(p, _)| *p)
}

/// The height of one row of a stacked view.
pub fn row_h(size: f32, m: &Metrics) -> f32 {
    control_box(size, m).max(m.box_side)
}

/// The height a choice's **body** wants in this view: one line of control, or
/// a row per option for the views that stack them.
///
/// The options are a prop, so a size that counts them is still a size read out
/// of props -- no value can move it.
pub fn body_h(view: View, options: usize, size: f32, m: &Metrics) -> f32 {
    if view.stacked() {
        row_h(size, m) * options.max(1) as f32
    } else if matches!(view, View::Combo | View::Tabs | View::List) {
        // a select is a field, and the tabs' well a field high
        m.field_h.max(control_box(size, m))
    } else {
        control_box(size, m)
    }
}

/// **The body a choice draws its parts in**: a select's field box and the
/// tabs' well, flush with its cell ([`controls::field_box`]); any other
/// view's body inside the control's inset.
pub fn body_of(view: View, rect: Rect, has_label: bool, size: f32, m: &Metrics) -> Rect {
    if matches!(view, View::Combo | View::Tabs | View::List) {
        controls::field_box(rect, has_label, size, m)
    } else {
        controls::body_rect_at(rect, has_label, size, m)
    }
}

/// The air a choice's body stands in, around it, by view: none for a
/// select, which is its field box, nor for the tabs' well.
pub fn body_air(view: View, m: &Metrics) -> f32 {
    if matches!(view, View::Combo | View::Tabs | View::List) {
        0.0
    } else {
        clausters_gui_draw::metrics::body_inset(m)
    }
}

/// **The narrowest a choice's body is given**: each option it shows at once
/// cut to an ellipsis, and the arrows and marks whole -- an option's name sets
/// no width of its own. Tabs that do not fit gather behind one tab, so a row
/// of tabs floors at that one.
pub fn body_min_w(view: View, options: usize, size: f32, m: &Metrics) -> f32 {
    let cut = font::width("\u{2026}", size);
    match view {
        View::Combo => cut + 3.0 * m.field_x + m.icon,
        View::Radio => m.check_w + cut + 2.0 * m.pad,
        View::List => cut + 2.0 * m.pad,
        View::Segmented => (cut + 3.0 * m.pad) * options.max(1) as f32,
        View::Tabs => tab_w("\u{2026}", size, m),
        View::Pager => 2.0 * arrow_w(size, m) + cut + 2.0 * m.pad,
    }
}

/// **A toggle group**, as the design system's segmented choice: a bordered
/// well (`well`) with the small corner, each of `segments` (its words and
/// its place) inside a narrow inset, the one at `index` on the `secondary`
/// fill and the one under the hand (`lit`) on the `muted` one. A `choice`
/// drawn `segmented` is this, and so is a find bar's choice of where to look.
#[allow(clippy::too_many_arguments)] // one group: its well, its options, its state
pub fn draw_segments(
    mesh: &mut Mesh,
    m: &Metrics,
    theme: &Theme,
    well: Rect,
    segments: &[(&str, Rect)],
    index: usize,
    lit: Option<usize>,
    size: f32,
) {
    let inset = 2.0 * m.divider_w;
    mesh.round_border(well, m.divider_w, m.radius_sm, theme.input);
    let glyph = font::height(size);
    for (i, (words, r)) in segments.iter().enumerate() {
        let cell = r.inset(inset);
        let (fill, ink) = if i == index {
            (Some(theme.secondary), theme.secondary_text)
        } else if lit == Some(i) {
            (Some(theme.muted), theme.text)
        } else {
            (None, theme.text_dim)
        };
        if let Some(fill) = fill {
            mesh.round_rect(cell, (m.radius_sm - inset).max(0.0), fill);
        }
        font::text_ellipsis(
            mesh,
            words,
            (r.x + (r.w - font::width(words, size)) * 0.5).max(r.x + m.pad),
            r.y + (r.h - glyph) * 0.5,
            (r.w - 2.0 * m.pad).max(0.0),
            size,
            ink,
        );
    }
}

/// **One tab's ground**, every row of tabs' -- a panel's bar, a `choice`'s
/// tabs, the dock's pages: the line that ends it; chosen (`mark`, the color
/// of its line), on the ground with that line along its outer edge; under
/// the hand otherwise, on the `hover` fill.
pub fn tab_ground(
    mesh: &mut Mesh,
    m: &Metrics,
    theme: &Theme,
    r: Rect,
    mark: Option<clausters_gui_draw::theme::Color>,
    hot: bool,
    edge: TabEdge,
) {
    let line = (2.0 * m.divider_w).max(2.0);
    match mark {
        Some(color) => {
            mesh.rect(r, theme.background);
            let y = match edge {
                TabEdge::Top => r.y,
                TabEdge::Bottom => r.y + r.h - line,
            };
            mesh.rect(Rect::new(r.x, y, r.w, line), color);
        }
        None if hot => mesh.rect(r, theme.hover),
        None => {}
    }
    mesh.rect(
        Rect::new(r.x + r.w - m.divider_w, r.y, m.divider_w, r.h),
        theme.separator,
    );
}

/// **A choice's tabs**, as the design system's tabs: a well on the `muted`
/// fill with the large corner, each tab inside it a narrow inset in, the
/// chosen one standing on the ground with the medium corner and the extra
/// small shadow, its words in the medium weight. A tab's words are the
/// text's where it is chosen or under the hand, and else the text's in the
/// light look and the quiet text's in the dark one, as the reference's.
#[allow(clippy::too_many_arguments)] // one row: its place, its tabs, its state
fn draw_tab_list(
    d: &mut Draw,
    body: Rect,
    parts: &[(Part, Rect)],
    options: &[String],
    index: usize,
    hover: Option<Part>,
    size: f32,
) {
    let m = d.m;
    let p = (3.0 * m.divider_w).round().max(1.0);
    let quiet = controls::dark(d.theme);
    d.mesh.round_rect(body, m.radius_lg, d.theme.muted);
    for (part, r) in parts {
        let (text, chosen) = match *part {
            Part::Option(i) => (options[i].clone(), i == index),
            // The gathered tabs light when the chosen one is among them.
            Part::More(from) => (symbol::MENU.to_string(), index >= from),
            _ => continue,
        };
        let cell = Rect::new(
            r.x + p * 0.5,
            r.y + p,
            (r.w - p).max(1.0),
            (r.h - 2.0 * p).max(1.0),
        );
        if chosen {
            d.shadow(cell, m.radius_md, Elevation::Xs);
            d.mesh.round_rect(cell, m.radius_md, d.theme.background);
        }
        let ink = if chosen || hover == Some(*part) || !quiet {
            d.theme.text
        } else {
            d.theme.text_dim
        };
        let w = font::width_in(Family::UiMedium, &text, size);
        font::text_ellipsis_in(
            d.mesh,
            Family::UiMedium,
            &text,
            (cell.x + (cell.w - w) * 0.5).max(cell.x),
            cell.y + (cell.h - font::height(size)) * 0.5,
            cell.w,
            size,
            ink,
        );
    }
}

/// The width a choice's body wants when its container is fitted to it.
pub fn body_w(view: View, options: &[String], size: f32, m: &Metrics) -> f32 {
    let widest = options
        .iter()
        .map(|o| font::width(o, size))
        .fold(0.0f32, f32::max);
    match view {
        View::Combo => widest + 3.0 * m.field_x + m.icon,
        View::Radio => m.check_w + widest + 2.0 * m.pad,
        View::List => widest + 2.0 * m.pad,
        View::Segmented => (widest + 3.0 * m.pad) * options.len().max(1) as f32,
        View::Tabs => options.iter().map(|o| tab_w(o, size, m)).sum(),
        View::Pager => {
            2.0 * arrow_w(size, m)
                + text_box(
                    &pager_text(options, options.len().saturating_sub(1)),
                    size,
                    m,
                )
        }
    }
}

/// **Which edge of a row of tabs is its outer one**: where the chosen tab's
/// line runs, away from what the tabs show. A row over its pages has it at
/// the top, as a panel's bar does; a row under them, as the dock's page
/// strip is, at the bottom -- the same tabs, mirrored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabEdge {
    Top,
    Bottom,
}

/// Draws a choice in `view` over `rect`: its label strip, then its parts.
/// `hover` is the part under the pointer, if any.
#[allow(clippy::too_many_arguments)] // one control: its data, its place, its state
pub fn draw(
    d: &mut Draw,
    view: View,
    options: &[String],
    index: usize,
    label: Option<&str>,
    rect: Rect,
    size: f32,
    hover: Option<Part>,
) {
    if view == View::Combo {
        let current = options.get(index).map_or("", String::as_str);
        return controls::choice(d, current, label, rect, size);
    }
    // Flush with the body it names, as the tabs' well is with its cell.
    let inset = if view == View::Tabs { 0.0 } else { d.m.pad };
    controls::label_strip_at(d, label, rect, size, inset);
    let body = body_of(view, rect, label.is_some(), size, d.m);
    let parts = parts(view, options, body, size, d.m);
    if view == View::Tabs {
        return draw_tab_list(d, body, &parts, options, index, hover, size);
    }
    let (mesh, m, theme) = d.parts();
    let glyph = font::height(size);
    let ty = |r: Rect| r.y + (r.h - glyph) * 0.5;
    match view {
        View::Combo => {}
        View::Radio => {
            for (part, r) in &parts {
                let Part::Option(i) = *part else { continue };
                // the design system's radio: a ring on the field's edge, the
                // chosen one marked with a dot of the primary
                let side = m.check_w.min(r.h);
                let (cx, cy) = (r.x + side * 0.5, r.y + r.h * 0.5);
                mesh.disc(cx, cy, side * 0.5, theme.input);
                mesh.disc(cx, cy, side * 0.5 - m.divider_w, theme.background);
                if i == index {
                    mesh.disc(cx, cy, side * 0.25, theme.primary);
                } else if hover == Some(*part) {
                    mesh.disc(cx, cy, side * 0.25, theme.muted);
                }
                font::text_ellipsis(
                    mesh,
                    &options[i],
                    r.x + side + m.pad,
                    ty(*r),
                    (r.w - side - m.pad).max(0.0),
                    size,
                    theme.text,
                );
            }
        }
        View::List => {
            mesh.rect(body, theme.field);
            for (part, r) in &parts {
                let Part::Option(i) = *part else { continue };
                let fill = if i == index {
                    Some(theme.accent_dim)
                } else if hover == Some(*part) {
                    Some(theme.hover)
                } else {
                    None
                };
                if let Some(fill) = fill {
                    mesh.rect(*r, fill);
                }
                let ink = fill.map_or(theme.text, |f| theme.text_on(f));
                font::text_ellipsis(
                    mesh,
                    &options[i],
                    r.x + m.pad,
                    ty(*r),
                    (r.w - 2.0 * m.pad).max(0.0),
                    size,
                    ink,
                );
            }
        }
        View::Segmented => {
            let segments: Vec<(&str, Rect)> = parts
                .iter()
                .filter_map(|(part, r)| match *part {
                    Part::Option(i) => Some((options[i].as_str(), *r)),
                    _ => None,
                })
                .collect();
            let lit = hover.and_then(|h| match h {
                Part::Option(i) => Some(i),
                _ => None,
            });
            draw_segments(mesh, m, theme, body, &segments, index, lit, size);
        }
        View::Tabs => {}
        View::Pager => {
            let last = options.len().saturating_sub(1);
            for (part, r) in &parts {
                let (glyph_of, live) = match part {
                    Part::Prev => (symbol::POINT_LEFT, index > 0),
                    Part::Next => (symbol::POINT_RIGHT, index < last),
                    _ => continue,
                };
                mesh.rect(
                    *r,
                    if live && hover == Some(*part) {
                        theme.hover
                    } else {
                        theme.field
                    },
                );
                font::text_centered(
                    mesh,
                    &glyph_of.to_string(),
                    *r,
                    size,
                    if live {
                        theme.accent
                    } else {
                        theme.text_disabled
                    },
                );
            }
            font::text_centered(mesh, &pager_text(options, index), body, size, theme.text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    fn body() -> Rect {
        Rect::new(10.0, 20.0, 300.0, 24.0)
    }

    #[test]
    fn the_view_names_round_trip() {
        for name in ["combo", "radio", "segmented", "tabs", "pager", "list"] {
            assert_eq!(View::from_str(name).unwrap().name(), name);
        }
        assert_eq!(View::from_str("carousel"), None);
    }

    #[test]
    fn a_segmented_control_splits_its_body_evenly_and_covers_it() {
        let m = Metrics::default();
        let p = parts(View::Segmented, &options(&["a", "b", "c"]), body(), 2.0, &m);
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].1.w, 100.0);
        assert_eq!(part_at(&p, 15.0, 30.0), Some(Part::Option(0)));
        assert_eq!(part_at(&p, 305.0, 30.0), Some(Part::Option(2)));
    }

    #[test]
    fn a_radio_group_is_a_row_per_option() {
        let m = Metrics::default();
        let opts = options(&["one", "two", "three"]);
        let tall = Rect::new(0.0, 0.0, 200.0, body_h(View::Radio, 3, 2.0, &m));
        let p = parts(View::Radio, &opts, tall, 2.0, &m);
        assert_eq!(p.len(), 3);
        assert!(p.windows(2).all(|w| w[0].1.y + w[0].1.h == w[1].1.y));
        assert_eq!(
            p[2].1.y + p[2].1.h,
            tall.h,
            "the rows fill the body it asked for"
        );
        assert_eq!(
            body_h(View::Radio, 3, 2.0, &m),
            body_h(View::List, 3, 2.0, &m)
        );
        assert!(body_h(View::Radio, 3, 2.0, &m) > body_h(View::Tabs, 3, 2.0, &m));
    }

    #[test]
    fn tabs_are_as_wide_as_their_names_and_the_rest_gather_when_they_do_not_fit() {
        let m = Metrics::default();
        let opts = options(&["one", "a longer name", "three", "four"]);
        let roomy = parts(
            View::Tabs,
            &opts,
            Rect::new(0.0, 0.0, 2000.0, 24.0),
            2.0,
            &m,
        );
        assert_eq!(roomy.len(), 4);
        assert!(roomy[1].1.w > roomy[0].1.w, "a tab follows its own name");
        // Room for two tabs and the gathering one.
        let w = roomy[1].1.x + roomy[1].1.w + roomy[2].1.w * 0.8;
        let tight = parts(View::Tabs, &opts, Rect::new(0.0, 0.0, w, 24.0), 2.0, &m);
        assert_eq!(tight.last().unwrap().0, Part::More(2));
        assert!(tight.iter().all(|(_, r)| r.x + r.w <= w + 0.01));
    }

    #[test]
    fn a_pager_is_two_arrows_at_the_ends_of_its_body() {
        let m = Metrics::default();
        let p = parts(View::Pager, &options(&["a", "b"]), body(), 2.0, &m);
        assert_eq!(p[0].0, Part::Prev);
        assert_eq!(p[1].0, Part::Next);
        assert_eq!(p[0].1.x, 10.0);
        assert_eq!(p[1].1.x + p[1].1.w, 310.0);
        assert_eq!(pager_text(&options(&["a", "b", "c"]), 1), "2 / 3");
    }
}
