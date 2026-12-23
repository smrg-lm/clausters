//! **What a container shows of itself**: a group's title strip and frame, the
//! dividers of a split strip, a plane's scroll bars, and where a dialog begins
//! in a window's placements.
//!
//! None of these is a widget. A title belongs to the group it names, a divider
//! to the two children it stands between, a scroll bar to the plane it
//! measures -- so they are props of the containers there already are, and this
//! module is their **geometry**: one function per part, read by the frame to
//! draw it and by the gesture machine to hit it, so a divider is grabbed where
//! it is drawn.

use super::graphics::bar;
use super::layout::{self, Placed};
use super::scroll::Span;
use super::widget::element::StackSeen;
use super::widget::{Axis, Flow, Group, Layout, WidgetKind};
use clausters_gui_draw::font::{self, Family};
use clausters_gui_draw::metrics::{Metrics, snap_px};
use clausters_gui_draw::rect::Rect;

/// The title strip of a group: the top of its rectangle, one line of control
/// tall. `None` for a container with no title.
pub fn title_strip(p: &Placed) -> Option<Rect> {
    let WidgetKind::Panel { group, .. } = &p.widget.kind else {
        return None;
    };
    let h = group.strip_h(&p.metrics).min(p.rect.h);
    (h > 0.0).then(|| Rect::new(p.rect.x, p.rect.y, p.rect.w, h))
}

/// **The bar a titled group's strip is** ([`bar::Bar`]): its title, and
/// for a section the fold mark, every other part off. A section with no
/// frame stands in a column with others ([`clausters_apps::panels`]'s joined
/// spacing), and its bar's top line parts it from the one above. A dialog's
/// title is in its card ([`Head`]), not on a strip.
pub fn strip_bar(group: &Group, title: &str) -> bar::Bar {
    bar::Bar {
        fold: group.collapsed.map(|folded| bar::Fold {
            folded,
            enabled: true,
        }),
        line_top: group.collapsed.is_some() && !group.frame,
        ..bar::Bar::titled(title)
    }
}

/// The **close mark** of a dialog: its close button at the top right corner
/// of its card, or the square ending a titled group's strip. `None` for
/// anything that is not a dialog, for an alert dialog, which is answered by
/// its buttons alone, and for a popover, which a press off it closes.
pub fn close_mark(p: &Placed) -> Option<Rect> {
    let WidgetKind::Panel { group, .. } = &p.widget.kind else {
        return None;
    };
    if !group.modal || group.alert || group.popover {
        return None;
    }
    Some(close_button(p.rect, &p.metrics))
}

/// Where a dialog's close button stands in its card `card`.
fn close_button(card: Rect, m: &Metrics) -> Rect {
    let side = m.button_sm_h;
    Rect::new(
        card.x + card.w - m.dialog_close - side,
        card.y + m.dialog_close,
        side,
        side,
    )
}

/// **A dialog's header**, at the top of its card inside its inset: the title
/// in the interface's medium weight (an alert dialog's larger), the
/// description under it, quieter and wrapped to the card, and the close
/// button at the corner. The body starts the dialog's gap under it.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    /// The title's line, when the dialog has one.
    pub title: Option<Rect>,
    /// The scale the title is drawn at, in [`Family::UiMedium`].
    pub title_scale: f32,
    /// The description's lines, each on the line it is set on.
    pub lines: Vec<(String, Rect)>,
    /// The scale the description is drawn at, in [`Family::Ui`].
    pub line_scale: f32,
    /// The close button, which an alert dialog has none of.
    pub close: Option<Rect>,
    /// How much of the card the header takes, the gap under it included;
    /// nothing for a dialog with neither a title nor a description.
    pub h: f32,
}

/// A dialog's inset: its `margin`, else the dialog's own.
pub(crate) fn card_inset(flow: &Flow, m: &Metrics, unit: f32) -> f32 {
    flow.margin
        .map_or(flow.default_margin(m), |v| snap_px(v, unit))
        .max(0.0)
}

/// **The header of a dialog** whose card is `card` and whose content stands
/// inside it by `inset`, measured at `m`.
pub fn head_of(group: &Group, card: Rect, inset: f32, m: &Metrics) -> Head {
    let (title_px, title_line, gap) = if group.alert {
        (m.type_lg, m.line_lg, m.alert_title_gap)
    } else {
        // the dialog's title is set solid: its line is its size
        (m.type_sm, m.type_sm, m.dialog_title_gap)
    };
    let title_scale = font::em_scale(Family::UiMedium, title_px);
    let line_scale = font::em_scale(Family::Ui, m.type_sm);
    let close = (group.modal && !group.alert && !group.popover).then(|| close_button(card, m));
    let inner = Rect::new(
        card.x + inset,
        card.y + inset,
        (card.w - 2.0 * inset).max(0.0),
        (card.h - 2.0 * inset).max(0.0),
    );
    let mut y = inner.y;
    let title = group.title.as_ref().map(|_| {
        let r = Rect::new(inner.x, y, inner.w, title_line);
        y += title_line;
        r
    });
    let lines: Vec<(String, Rect)> = group
        .description
        .as_deref()
        .filter(|d| !d.is_empty())
        .map(|d| {
            if title.is_some() {
                y += gap;
            }
            font::wrap_in(Family::Ui, d, inner.w.max(1.0), line_scale)
                .into_iter()
                .map(|line| {
                    let r = Rect::new(inner.x, y, inner.w, m.line_sm);
                    y += m.line_sm;
                    (line, r)
                })
                .collect()
        })
        .unwrap_or_default();
    let said = y - inner.y;
    Head {
        title,
        title_scale,
        lines,
        line_scale,
        close,
        h: if said > 0.0 { said + m.dialog_gap } else { 0.0 },
    }
}

/// The header of the dialog placed as `p`, or `None` for anything else.
pub fn head(p: &Placed) -> Option<Head> {
    let WidgetKind::Panel { group, flow, .. } = &p.widget.kind else {
        return None;
    };
    group.modal.then(|| {
        let inset = card_inset(flow, &p.metrics, p.scale);
        head_of(group, p.rect, inset, &p.metrics)
    })
}

/// How wide a dialog's title wants its card's content to be, at `m`.
pub(crate) fn title_w(group: &Group, m: &Metrics) -> f32 {
    let px = if group.alert { m.type_lg } else { m.type_sm };
    group.title.as_deref().map_or(0.0, |t| {
        font::width_in(Family::UiMedium, t, font::em_scale(Family::UiMedium, px))
    })
}

/// The dialog whose close mark is under `(x, y)`.
pub fn close_at(placed: &[Placed], x: f64, y: f64) -> Option<i32> {
    placed
        .iter()
        .rev()
        .find(|p| close_mark(p).is_some_and(|r| r.contains(x, y)))
        .and_then(|p| p.widget.id)
}

/// The group whose title strip is under `(x, y)` and **folds**: its id, and
/// whether it is folded now. A plain titled group has a strip and no fold.
pub fn fold_at(placed: &[Placed], x: f64, y: f64) -> Option<(i32, bool)> {
    placed.iter().rev().find_map(|p| {
        let strip = title_strip(p)?;
        let WidgetKind::Panel { group, .. } = &p.widget.kind else {
            return None;
        };
        let inside = strip.contains(x, y) && p.clip.is_none_or(|c| c.contains(x, y));
        (inside && p.widget.live).then_some((p.widget.id?, group.collapsed?))
    })
}

/// A divider of a split strip: the gap between two neighbouring children, which
/// a drag moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Divider {
    /// The container, as an index into the placements.
    pub container: usize,
    /// The child before the gap, counted among the container's flow children.
    pub before: usize,
    /// The gap itself.
    pub rect: Rect,
    /// Whether the strip is a row -- the divider then stands upright and is
    /// dragged sideways.
    pub row: bool,
}

/// The flow children of placement `container`, in order, as indices into
/// `placed`: every placement that hangs off it, its dialogs left out.
pub fn flow_children(placed: &[Placed], container: usize) -> Vec<usize> {
    placed
        .iter()
        .enumerate()
        .filter(|(_, p)| p.parent == Some(container) && !p.widget.kind.is_modal())
        .map(|(i, _)| i)
        .collect()
}

/// **The lines of every divided list** (`divide`) in the window: one
/// between each two of its rows, across the whole list, as the container
/// at that index holds them.
pub fn rules(placed: &[Placed], m: &Metrics) -> Vec<(usize, Rect)> {
    let mut out = Vec::new();
    for (i, p) in placed.iter().enumerate() {
        let divided = match &p.widget.kind {
            WidgetKind::Window { layout, flow, .. } | WidgetKind::Panel { layout, flow, .. } => {
                flow.divide && *layout == Layout::Col
            }
            _ => false,
        };
        if !divided {
            continue;
        }
        let kids = flow_children(placed, i);
        for pair in kids.windows(2) {
            let (a, b) = (placed[pair[0]].rect, placed[pair[1]].rect);
            let y = ((a.y + a.h + b.y) * 0.5 - m.divider_w * 0.5).round();
            out.push((i, Rect::new(p.rect.x, y, p.rect.w, m.divider_w)));
        }
    }
    out
}

/// Every divider of every split strip in the window.
pub fn dividers(placed: &[Placed]) -> Vec<Divider> {
    let mut out = Vec::new();
    for (i, p) in placed.iter().enumerate() {
        let (layout, flow) = match &p.widget.kind {
            WidgetKind::Window { layout, flow, .. } | WidgetKind::Panel { layout, flow, .. } => {
                (*layout, *flow)
            }
            _ => continue,
        };
        let row = match layout {
            Layout::Row => true,
            Layout::Col => false,
            _ => continue,
        };
        if !flow.split {
            continue;
        }
        let kids = flow_children(placed, i);
        for (before, pair) in kids.windows(2).enumerate() {
            let (a, b) = (placed[pair[0]].rect, placed[pair[1]].rect);
            let rect = if row {
                Rect::new(a.x + a.w, a.y, (b.x - a.x - a.w).max(0.0), a.h)
            } else {
                Rect::new(a.x, a.y + a.h, a.w, (b.y - a.y - a.h).max(0.0))
            };
            out.push(Divider {
                container: i,
                before,
                rect,
                row,
            });
        }
    }
    out
}

/// The divider under `(x, y)`, with `slop` of air along the axis it is dragged
/// on -- a gap is a few pixels wide, and a hand does not hunt for it.
pub fn divider_at(placed: &[Placed], x: f64, y: f64, slop: f32) -> Option<Divider> {
    dividers(placed).into_iter().rev().find(|d| {
        let grown = if d.row {
            Rect::new(d.rect.x - slop, d.rect.y, d.rect.w + 2.0 * slop, d.rect.h)
        } else {
            Rect::new(d.rect.x, d.rect.y - slop, d.rect.w, d.rect.h + 2.0 * slop)
        };
        grown.contains(x, y) && placed[d.container].widget.live
    })
}

/// The line a divider is drawn as: a hairline down the middle of its gap.
pub fn divider_line(d: &Divider, m: &Metrics) -> Rect {
    if d.row {
        Rect::new(
            d.rect.x + (d.rect.w - m.divider_w) * 0.5,
            d.rect.y,
            m.divider_w,
            d.rect.h,
        )
    } else {
        Rect::new(
            d.rect.x,
            d.rect.y + (d.rect.h - m.divider_w) * 0.5,
            d.rect.w,
            m.divider_w,
        )
    }
}

/// **Where a moved divider leaves its two neighbours**: `a` and `b` are their
/// extents along the strip at the press, `travel` how far the pointer has gone
/// since, and neither is taken under `least`. The pair keeps its sum, so what
/// one gains the other gives.
pub fn split(a: f32, b: f32, travel: f32, least: f32) -> (f32, f32) {
    let total = a + b;
    let least = least.min(total * 0.5).max(0.0);
    let to = (a + travel).clamp(least, total - least);
    (to, total - to)
}

/// One scroll bar of a plane: **the host's one bar**
/// ([`ScrollBar`](super::graphics::controls::ScrollBar)), over the plane's
/// content in its own units.
pub type Bar = super::graphics::controls::ScrollBar;

/// **A bar where its widget shows it**: the area scrolled, and how far the
/// view stands along it, in the bar's own units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub bar: Bar,
    pub area: Rect,
    pub at: f32,
}

/// The scroll bars of placement `p`: a plane's, one along each axis it pans
/// on which the content is larger than the view (none without `bars`), and
/// **a view's over its vertical**, when that holds more than it shows
/// ([`vertical_bar`]).
pub fn bars(placed: &[Placed], p: &Placed, metrics: &Metrics) -> Vec<Shown> {
    let WidgetKind::Scroll { view, .. } = &p.widget.kind else {
        return vertical_bar(placed, p).into_iter().collect();
    };
    if !view.bars {
        return Vec::new();
    }
    let area = p.rect;
    let zoom = view.zoom(metrics);
    let (content_w, content_h) = layout::scroll_content(p.widget, area, metrics);
    let (vx, vy) = view.settled(
        (view.view_x, view.view_y),
        area,
        zoom,
        (content_w, content_h),
    );
    let thick = metrics.scrollbar_w.min(area.w).min(area.h);
    let (seen_w, seen_h) = (area.w as f64 / zoom, area.h as f64 / zoom);
    let wants_x = !matches!(view.axis, Axis::Y) && content_w as f64 > seen_w + 0.5;
    let wants_y = !matches!(view.axis, Axis::X) && content_h as f64 > seen_h + 0.5;
    // the view's offset and how far it goes, in the content's units
    let bar = |vertical: bool, track: Rect, seen: f64, content: f32, at: f64| {
        let span = (f64::from(content) - seen).max(0.0);
        Bar::new(
            vertical,
            track,
            seen as f32,
            span as f32,
            at as f32,
            metrics,
        )
        .map(|bar| Shown {
            bar,
            area,
            at: at as f32,
        })
    };
    let mut out = Vec::new();
    if wants_y {
        // The corner both bars would meet in is left to neither.
        let len = area.h - if wants_x { thick } else { 0.0 };
        let track = Rect::new(area.x + area.w - thick, area.y, thick, len);
        out.extend(bar(true, track, seen_h, content_h, vy));
    }
    if wants_x {
        let len = area.w - if wants_y { thick } else { 0.0 };
        let track = Rect::new(area.x, area.y + area.h - thick, len, thick);
        out.extend(bar(false, track, seen_w, content_w, vx));
    }
    out
}

/// **The bar over the vertical of a view on a time axis**, at its right
/// edge, over what it scrolls: the tracks of a multitrack, the channel rows
/// of a take ([`Element::stack_seen`](super::widget::Element::stack_seen)),
/// or the pitches of a roll, whose vertical is a window over all of them.
/// It is what the wheel scrolls over the view's strip, so a view whose
/// vertical is only zoomed (an amplitude) has none. Of a pane's bodies, the
/// one that stacks rows shows its bar whichever is in hand, since the rows
/// are what is out of sight under an envelope being drawn too, and the
/// pitches are the ones of the body that rules the vertical.
fn vertical_bar(placed: &[Placed], p: &Placed) -> Option<Shown> {
    let el = p.widget.kind.as_element()?;
    let m = &p.metrics;
    let seen = el.stack_seen(p.rect, p.indent, m).or_else(|| {
        if p.pane(placed)
            .is_some_and(|(owner, index)| !super::layers::child_rules_y(owner, index))
        {
            return None;
        }
        let axis = el.on_axis().filter(|axis| axis.wheel_pans_y())?;
        let (body, _) = axis.axis_body(p.rect, p.indent, m)?;
        let (start, len) = axis.editor()?.y_view();
        let content = body.h / len.max(f64::EPSILON) as f32;
        Some(StackSeen {
            body,
            span: Span::new(content, body.h),
            at: (1.0 - start - len).max(0.0) as f32 * content,
        })
    })?;
    let area = seen.body;
    let thick = m.scrollbar_w.min(area.w);
    let track = Rect::new(area.x + area.w - thick, area.y, thick, area.h);
    let bar = Bar::new(true, track, area.h, seen.span.most(), seen.at, m)?;
    Some(Shown {
        bar,
        area,
        at: seen.at,
    })
}

/// The scroll bar under `(x, y)`, with the id of the widget that shows it.
pub fn bar_at(placed: &[Placed], metrics: &Metrics, x: f64, y: f64) -> Option<(i32, Shown)> {
    placed.iter().rev().find_map(|p| {
        if !p.widget.live || !p.clip.is_none_or(|c| c.contains(x, y)) {
            return None;
        }
        let shown = bars(placed, p, metrics)
            .into_iter()
            .find(|b| b.bar.track.contains(x, y))?;
        Some((p.widget.id?, shown))
    })
}

/// Where the **dialogs** begin in a window's placements: the index of the
/// first placement of a `layout` that carries `modal`. Everything from there
/// on is drawn over the window, since the layout places its dialogs last.
pub fn modals_start(placed: &[Placed]) -> Option<usize> {
    placed.iter().position(|p| p.widget.kind.is_modal())
}

/// Where the dialog **in reach** begins: the window's, or the one that stands
/// over it, a dialog of its own tree (a question a file dialog asks). It is
/// [`dialog_of`](super::actions::dialog_of) on the placements; everything
/// from there on is that dialog.
pub fn modal_start(placed: &[Placed]) -> Option<usize> {
    let mut at = modals_start(placed)?;
    let inside = |mut i: usize, of: usize| {
        while let Some(parent) = placed[i].parent {
            if parent == of {
                return true;
            }
            i = parent;
        }
        false
    };
    while let Some(next) =
        (at + 1..placed.len()).find(|&i| placed[i].widget.kind.is_modal() && inside(i, at))
    {
        at = next;
    }
    Some(at)
}

/// The rectangle of the window's dialog, when one is up.
pub fn modal_rect(placed: &[Placed]) -> Option<Rect> {
    modal_start(placed).map(|i| placed[i].rect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::guidef::GuiNode;
    use crate::host::widget::Widget;

    fn tree(json: &str) -> Widget {
        let node: GuiNode = serde_json::from_str(json).unwrap();
        Widget::from_node(1, &node, &[]).unwrap()
    }

    fn area() -> Rect {
        Rect::new(0.0, 0.0, 400.0, 300.0)
    }

    #[test]
    fn a_split_row_has_a_divider_in_each_gap_and_a_plain_row_has_none() {
        let m = Metrics::default();
        let split = tree(
            r#"{"type":"window","margin":0,"gap":6,"flow":"row","split":true,"children":[
                {"id":2,"type":"label","text":"a"},
                {"id":3,"type":"label","text":"b"},
                {"id":4,"type":"label","text":"c"}]}"#,
        );
        let placed = layout::layout(area(), &split, &m);
        let d = dividers(&placed);
        assert_eq!(d.len(), 2);
        assert!(d[0].row && d[0].rect.w == 6.0 && d[0].rect.h == 300.0);
        assert_eq!(d[0].before, 0);
        let mid = (d[1].rect.x + 3.0) as f64;
        assert_eq!(divider_at(&placed, mid, 100.0, 0.0), Some(d[1]));
        // A hand a little off the gap still takes it, along the drag's axis.
        assert_eq!(
            divider_at(&placed, (d[1].rect.x - 3.0) as f64, 100.0, m.hit_slop),
            Some(d[1])
        );
        let plain = tree(
            r#"{"type":"window","flow":"row","children":[
                {"id":2,"type":"label","text":"a"},{"id":3,"type":"label","text":"b"}]}"#,
        );
        assert!(dividers(&layout::layout(area(), &plain, &m)).is_empty());
    }

    #[test]
    fn a_moved_divider_trades_room_and_takes_neither_side_under_the_least() {
        assert_eq!(split(100.0, 100.0, 30.0, 20.0), (130.0, 70.0));
        assert_eq!(split(100.0, 100.0, -500.0, 20.0), (20.0, 180.0));
        assert_eq!(split(100.0, 100.0, 500.0, 20.0), (180.0, 20.0));
        // Two cells too small for the least still split what they have.
        assert_eq!(split(10.0, 10.0, 0.0, 20.0), (10.0, 10.0));
    }

    #[test]
    fn a_titled_group_reserves_its_strip_and_a_folded_one_places_nothing() {
        let m = Metrics::default();
        let open = tree(
            r#"{"type":"window","margin":0,"flow":"col","children":[
                {"id":2,"type":"layout","title":"Filter","collapsed":false,"margin":0,
                 "children":[{"id":3,"type":"label","text":"inside"}]}]}"#,
        );
        let placed = layout::layout(area(), &open, &m);
        let group = placed.iter().find(|p| p.widget.id == Some(2)).unwrap();
        let strip = title_strip(group).expect("it has a title");
        assert_eq!(strip.h, m.control_h);
        let child = placed.iter().find(|p| p.widget.id == Some(3)).unwrap();
        assert_eq!(
            child.rect.y,
            strip.y + strip.h,
            "the content starts under it"
        );
        assert_eq!(fold_at(&placed, 10.0, 4.0), Some((2, false)));
        assert_eq!(fold_at(&placed, 10.0, 200.0), None, "under the strip");

        let folded = tree(
            r#"{"type":"window","margin":0,"flow":"col","children":[
                {"id":2,"type":"layout","title":"Filter","collapsed":true,
                 "children":[{"id":3,"type":"label","text":"inside"}]},
                {"id":4,"type":"label","text":"after"}]}"#,
        );
        let placed = layout::layout(area(), &folded, &m);
        assert!(placed.iter().all(|p| p.widget.id != Some(3)));
        let group = placed.iter().find(|p| p.widget.id == Some(2)).unwrap();
        assert_eq!(
            group.rect.h, m.control_h,
            "it is its strip and nothing else"
        );
    }

    /// **A section's bar is the configured bar**: its title and its fold
    /// mark, and a line along its top only where it stands joined to others
    /// (no frame); a plain titled group has its title alone.
    #[test]
    fn a_titled_groups_strip_is_the_configured_bar() {
        let group = |collapsed: Option<bool>, frame: bool| Group {
            title: Some("Display".into()),
            collapsed,
            frame,
            ..Group::default()
        };
        let framed = strip_bar(&group(Some(true), true), "Display");
        assert_eq!(
            framed.fold,
            Some(bar::Fold {
                folded: true,
                enabled: true
            })
        );
        assert!(!framed.line_top && !framed.grip && !framed.menu && !framed.close);
        assert!(strip_bar(&group(Some(false), false), "Display").line_top);
        let plain = strip_bar(&group(None, false), "Display");
        assert_eq!(plain, bar::Bar::titled("Display"));
    }

    #[test]
    fn a_plain_title_does_not_fold() {
        let m = Metrics::default();
        let t = tree(
            r#"{"type":"window","margin":0,"children":[
                {"id":2,"type":"layout","title":"Group","children":[]}]}"#,
        );
        assert_eq!(fold_at(&layout::layout(area(), &t, &m), 10.0, 4.0), None);
    }

    #[test]
    fn a_plane_shows_a_bar_only_where_its_content_is_larger_than_the_view() {
        let m = Metrics::default();
        let t = tree(
            r#"{"type":"window","margin":0,"children":[
                {"id":2,"type":"plane","bars":true,"zoom":false,
                 "content_w":300,"content_h":1200,"children":[]}]}"#,
        );
        let placed = layout::layout(area(), &t, &m);
        let plane = placed.iter().find(|p| p.widget.id == Some(2)).unwrap();
        let b = bars(&placed, plane, &m);
        assert_eq!(b.len(), 1, "only the axis that overflows");
        assert!(b[0].bar.vertical);
        assert_eq!(
            b[0].bar.thumb.y, b[0].bar.track.y,
            "the view starts at the top"
        );
        assert!((b[0].bar.thumb.h - 300.0 * 300.0 / 1200.0).abs() < 1.0);
        // The thumb's whole travel is the content the view cannot see.
        let travel = f64::from(b[0].bar.track.h - b[0].bar.thumb.h);
        let x = f64::from(b[0].bar.track.x + 1.0);
        let top = f64::from(b[0].bar.thumb.y + 1.0);
        let (grip, _) = b[0].bar.press((x, top), 0.0).expect("on the thumb");
        assert!((b[0].bar.drag(grip, (x, top + travel)) - 900.0).abs() < 1.0);
        assert!(bar_at(&placed, &m, 398.0, 100.0).is_some());
        assert!(bar_at(&placed, &m, 200.0, 100.0).is_none());
    }

    #[test]
    fn a_dialog_is_placed_last_centred_and_out_of_its_parents_flow() {
        let m = Metrics::default();
        let t = tree(
            r#"{"type":"window","margin":0,"flow":"col","children":[
                {"id":2,"type":"label","text":"work","weight":1},
                {"id":3,"type":"layout","modal":true,"w":200,"h":100,"children":[
                    {"id":4,"type":"button","label":"OK"}]},
                {"id":5,"type":"label","text":"more work","weight":1}]}"#,
        );
        let placed = layout::layout(area(), &t, &m);
        let start = modal_start(&placed).expect("there is a dialog");
        assert_eq!(placed[start].widget.id, Some(3));
        assert!(
            placed[start..]
                .iter()
                .all(|p| matches!(p.widget.id, Some(3 | 4))),
            "everything after it is the dialog"
        );
        assert_eq!(
            modal_rect(&placed),
            Some(Rect::new(100.0, 100.0, 200.0, 100.0))
        );
        // The two labels share the window as if the dialog were not there.
        let work = placed.iter().find(|p| p.widget.id == Some(2)).unwrap();
        let more = placed.iter().find(|p| p.widget.id == Some(5)).unwrap();
        assert_eq!(work.rect.h + more.rect.h + m.gap, 300.0);
    }

    /// **A dialog a window holds closed is not there** until its `open` is
    /// set -- a `/gui_set`, with no node defined or freed -- and then stands
    /// over the window, centred, as one defined there is. Open or closed, it
    /// takes no room in the window's flow: the work keeps all of it.
    #[test]
    fn a_dialog_held_closed_is_up_only_while_it_is_open() {
        let m = Metrics::default();
        let window = |open: bool| {
            tree(&format!(
                r#"{{"type":"window","margin":0,"flow":"col","children":[
                    {{"id":2,"type":"label","text":"work","weight":1}},
                    {{"id":3,"type":"layout","modal":true,"open":{open},"w":200,"h":100,
                      "children":[{{"id":4,"type":"button","label":"OK"}}]}}]}}"#
            ))
        };
        for open in [false, true] {
            let t = window(open);
            let placed = layout::layout(area(), &t, &m);
            let work = placed.iter().find(|p| p.widget.id == Some(2)).unwrap();
            assert_eq!(work.rect.h, 300.0, "no room and no gap for it");
            if !open {
                assert!(modal_start(&placed).is_none(), "closed, it is not up");
                assert!(placed.iter().all(|p| p.widget.id != Some(4)));
                continue;
            }
            let start = modal_start(&placed).expect("open, the dialog is up");
            assert_eq!(placed[start].widget.id, Some(3));
            assert_eq!(
                modal_rect(&placed),
                Some(Rect::new(100.0, 100.0, 200.0, 100.0)),
                "centred over the window"
            );
        }
    }
}
