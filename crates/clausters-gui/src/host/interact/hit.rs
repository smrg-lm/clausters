//! **What is under a point**: the one layout pass that answers a pointer
//! question, and the per-element hit-tests that read the answer finer.
//!
//! [`hit`] lays the window out once and hands back the deepest interactive
//! widget plus the [`Frame`] chain of containers over it -- the containment the
//! layout already resolved ([`chain_of`]), each container's coordinate system
//! resolved with it ([`time_axis`], [`view_of`]). The second question -- *where
//! on* the element the point landed -- is the element's own, asked through the
//! trait.
//!
//! The rule that keeps these honest is that they reconstruct **the geometry the
//! renderer drew through**, never a parallel derivation of it: a note is grabbed
//! by the pixels it was drawn on.

use super::super::Host;
use super::super::layout;
use super::super::widget::{GestureMap, WidgetKind};
use super::coords::{Coords, Frame, Hit, TimeAxis, YAxis};
use crate::viewport::View;
use clausters_gui_draw::rect::Rect;

/// The [`Hit`] under `(x, y)` in window `def_id`. Containers (`window`/`panel`)
/// are not hit targets -- except `scroll`, whose empty area is the pan gesture's
/// surface (its children, laid out through its view transform, still win over
/// it). A widget scrolled out of its container's window (outside its clip) is
/// not hit. `fb_w`/`fb_h` is the window's framebuffer size in device pixels.
///
/// `lanes` answers how many channel lanes a stacked heavy view draws -- the one
/// datum the host tree does not hold (it lives in the front's GPU slots), and
/// the divisor a vertical axis is panned through.
///
/// [`Placed::scale`]: super::super::layout::Placed::scale
pub(crate) fn hit(
    host: &Host,
    def_id: i32,
    fb_w: u32,
    fb_h: u32,
    x: f64,
    y: f64,
    rows: &dyn Fn(i32, &WidgetKind) -> usize,
) -> Option<Hit> {
    let placed = host.layout_window(def_id, fb_w, fb_h)?;
    let mut found = None;
    // With a dialog up, only the dialog is in reach: it is the tail of the
    // placements, so the walk starts where it does.
    let from = crate::host::chrome::modal_start(&placed).unwrap_or(0);
    // **The header's slot is its element's**: the strip drawn there is the
    // element's own, placed outside its rect -- out of reach behind a dialog
    // as the rest of the window is.
    if from == 0
        && let Some(header) = host.header_place(def_id, fb_w, fb_h)
        && header.slot.contains(x, y)
    {
        let i = placed
            .iter()
            .position(|p| p.widget.id == Some(header.id) && p.widget.live)?;
        let p = placed[i];
        return Some(Hit {
            id: header.id,
            rect: p.rect,
            scale: p.scale,
            indent: p.indent,
            kind: p.widget.kind.clone(),
            chain: chain_of(host, def_id, &placed, i, y, rows, None),
        });
    }
    for (i, p) in placed.iter().enumerate().skip(from) {
        if reached(&placed, i, x, y)
            && p.widget.id.is_some()
            && !matches!(
                p.widget.kind,
                WidgetKind::Window { .. }
                    | WidgetKind::Panel { .. }
                    | WidgetKind::Stack { .. }
                    | WidgetKind::Dock { .. }
            )
        {
            found = Some(i);
        }
    }
    let i = found?;
    // **A value ruler answers as the view it rules**: its rectangle is that
    // view's vertical strip, wherever it stands, so a press, a drag and a
    // wheel on it are the view's -- a pane's through the body in hand.
    let (i, y_strip) = match ruled_by(&placed, i) {
        Some(view) => (view, Some(placed[i].rect)),
        None => (i, None),
    };
    let p = placed[i];
    Some(Hit {
        id: p.widget.id?,
        rect: p.rect,
        scale: p.scale,
        indent: p.indent,
        kind: p.widget.kind.clone(),
        chain: chain_of(host, def_id, &placed, i, y, rows, y_strip),
    })
}

/// **Whether the placement at `i` is under `(x, y)` and in the hand's
/// reach**: inside its rect and its clip, enabled (a disabled widget is out
/// of reach: what is around it is reached, as over empty space), and of a
/// pane's bodies only the active one.
fn reached(placed: &[layout::Placed], i: usize, x: f64, y: f64) -> bool {
    let p = &placed[i];
    p.rect.contains(x, y)
        && p.clip.is_none_or(|c| c.contains(x, y))
        && p.widget.live
        && p.parent.is_none_or(|parent| {
            let owner = placed[parent].widget;
            !matches!(owner.kind, WidgetKind::Pane { .. })
                || owner
                    .children
                    .iter()
                    .position(|c| std::ptr::eq(c, p.widget))
                    .is_some_and(|index| crate::host::layers::child_is_active(owner, index))
        })
}

/// **The widget that takes `carry` by what it declares** under `(x, y)` in
/// window `def_id` ([`crate::host::widget::takes`]): the innermost one the
/// point is over, the window itself among them, whose `takes` accepts it;
/// its id, rect and scale. Behind a dialog only the dialog is in reach, as
/// for a press.
pub(crate) fn taker(
    host: &Host,
    def_id: i32,
    fb_w: u32,
    fb_h: u32,
    (x, y): (f64, f64),
    carry: &crate::host::widget::element::Carry,
) -> Option<(i32, Rect, f32)> {
    let placed = host.layout_window(def_id, fb_w, fb_h)?;
    let from = crate::host::chrome::modal_start(&placed).unwrap_or(0);
    let deepest = (from..placed.len())
        .rev()
        .find(|&i| reached(&placed, i, x, y))?;
    let mut at = Some(deepest);
    while let Some(i) = at {
        let p = &placed[i];
        if let Some(id) = p.widget.id
            && crate::host::widget::takes::any(&p.widget.takes, carry)
        {
            return Some((id, p.rect, p.scale));
        }
        at = p.parent.filter(|&parent| parent >= from || from == 0);
    }
    None
}

/// **The placement a value ruler at `i` rules**: the view it names, or the
/// body in hand of the pane it names ([`crate::host::layers::child_rules_y`]).
/// `None` for anything that is not a value ruler, and for one whose view is
/// not in the window.
fn ruled_by(placed: &[layout::Placed], i: usize) -> Option<usize> {
    let WidgetKind::Custom(el) = &placed[i].widget.kind else {
        return None;
    };
    let (rules, _) = el.rules_y()?;
    let view = placed.iter().position(|p| p.widget.id == Some(rules))?;
    if !matches!(placed[view].widget.kind, WidgetKind::Pane { .. }) {
        return Some(view);
    }
    placed.iter().position(|p| {
        p.parent == Some(view)
            && p.pane(placed)
                .is_some_and(|(owner, index)| crate::host::layers::child_rules_y(owner, index))
    })
}

/// The window's **one** navigation group, when it has exactly one: a member's
/// id and axis (they share the window and the gutter, so any member answers for
/// all of them), plus every **lane** on it.
///
/// It is what a gesture falls back to when the pointer is not over a timeline
/// at all -- the gap between two lanes, the slack under the last one, a
/// container's margin. In a window built around one axis those pixels are not a
/// third thing the user meant: they are the axis with nothing drawn on them.
/// With two groups there is no such answer, so there is no fallback either.
///
/// **Those pixels are the axis' only inside the containers that hold it.** A
/// column beside it (an application's panels, a list and its inspector) is
/// a region of its own, whose gaps, frames and slack are that column's
/// even where it has nothing to scroll: [`SoleAxis::reaches`] says which
/// pixels the fallback may claim.
pub(crate) struct SoleAxis {
    pub id: i32,
    pub axis: TimeAxis,
    /// The placements that hold the axis, its own included: the containers
    /// whose empty pixels are the axis'.
    holders: Vec<usize>,
}

impl SoleAxis {
    /// Whether a point whose containers are `chain` (window first) is the
    /// axis' to claim: the innermost container over it holds the axis. A
    /// label or a gap beside the lanes is, in the container the lanes share;
    /// anything inside a column of its own beside them is not, so a panel's
    /// wheel goes nowhere when it has nothing to scroll rather than across to
    /// the axis. Off every widget (an empty `chain`) is the window's edge,
    /// which is the axis'.
    pub fn reaches(&self, chain: &[Frame]) -> bool {
        chain.last().is_none_or(|f| self.holders.contains(&f.at))
    }
}

pub(crate) fn sole_time_axis(
    host: &Host,
    def_id: i32,
    fb_w: u32,
    fb_h: u32,
    rows: &dyn Fn(i32, &WidgetKind) -> usize,
) -> Option<SoleAxis> {
    let placed = host.layout_window(def_id, fb_w, fb_h)?;
    let mut key = None;
    let mut found: Option<(i32, TimeAxis, Vec<usize>)> = None;
    for (i, p) in placed.iter().enumerate() {
        let (Some(id), true) = (p.widget.id, p.widget.is_timeline()) else {
            continue;
        };
        let Some(editor) = p.widget.kind.editor() else {
            continue;
        };
        let this = super::super::timeline::group_key(id, editor.link);
        match key {
            Some(k) if k != this => return None, // two axes: nothing to fall back to
            Some(_) => {}
            None => key = Some(this),
        }
        if found.is_none() {
            found = time_axis(host, def_id, p, p.indent, rows, None)
                .map(|axis| (id, axis, holders(&placed, i)));
        }
    }
    let (id, axis, holders) = found?;
    Some(SoleAxis { id, axis, holders })
}

/// The placements from `i` out to the window, `i` itself first.
fn holders(placed: &[layout::Placed], i: usize) -> Vec<usize> {
    std::iter::successors(Some(i), |&j| placed[j].parent).collect()
}

/// The containers from the window down to `i`, `i` itself included when it is
/// one -- walked back through [`super::super::layout::Placed::parent`], which is the containment the
/// layout pass already resolved.
fn chain_of(
    host: &Host,
    def_id: i32,
    placed: &[layout::Placed],
    i: usize,
    y: f64,
    rows: &dyn Fn(i32, &WidgetKind) -> usize,
    y_strip: Option<Rect>,
) -> Vec<Frame> {
    let mut chain = Vec::new();
    let mut at = Some(i);
    while let Some(j) = at {
        let p = placed[j];
        let coords = match &p.widget.kind {
            WidgetKind::Window { .. }
            | WidgetKind::Panel { .. }
            | WidgetKind::Stack { .. }
            | WidgetKind::Dock { .. } => Some(Coords::Layout),
            WidgetKind::Scroll { view, .. } => Some(Coords::Plane(*view)),
            // Where the body begins is the **group's** call, not this widget's:
            // every member of one axis starts it at the same x, and the layout
            // already resolved it (`Placed::indent`).
            _ if p.widget.is_timeline() => {
                time_axis(host, def_id, &p, p.indent, rows, y_strip.filter(|_| j == i))
                    .map(Coords::Time)
            }
            _ => None,
        };
        if let Some(coords) = coords {
            chain.push(Frame {
                id: p.widget.id,
                rect: p.rect,
                map: map_for(host, def_id, &p, y),
                ruler: on_ruler(host, def_id, &p, y),
                coords,
                at: j,
            });
        }
        at = p.parent;
    }
    chain.reverse();
    chain
}

/// **A ruler strip answers as a ruler, whoever drew it** -- the widget's own
/// table everywhere else.
///
/// A free-standing `timeruler` is a widget, so its table is its kind's and this
/// changes nothing for it. The ruler a *view* reserves out of its own height --
/// a lane's `ruler` prop, a roll's, a signal's -- is not a widget at all: the
/// press lands on the lane or on the element, and their table is the body's, so
/// without this a drag on the strip sweeps clips or notes and Shift never reaches
/// the time range. Two selections told apart by *where* the gesture began need
/// the where to be asked, and a [`GestureMap`] is asked by modifier alone.
///
/// It is one band, because every view reserves it the same way: the bottom
/// `EditorProps::strip_h` of the widget's rect (the row of its ticks and its
/// lanes), when its editor has a ruler on
/// (`lane_body`, `pianoroll::regions` and `timeline_body` all take it off the
/// bottom). Read from the same numbers the drawing reserves it with, so the
/// picture and the gesture cannot drift.
fn on_ruler(host: &Host, def_id: i32, p: &layout::Placed, y: f64) -> bool {
    if matches!(p.widget.kind, WidgetKind::TimeRuler { .. }) {
        return true;
    }
    let Some(editor) = p.widget.kind.editor() else {
        return false;
    };
    if !editor.strip() {
        return false;
    }
    let rh = editor.strip_h(host.metrics_for(def_id)).min(p.rect.h);
    let top = (p.rect.y + p.rect.h - rh) as f64;
    y >= top && y <= (p.rect.y + p.rect.h) as f64
}

/// The table that press reads, which is the answer above plus the widget's own.
fn map_for(host: &Host, def_id: i32, p: &layout::Placed, y: f64) -> GestureMap {
    match p.widget.kind.editor() {
        Some(editor) if on_ruler(host, def_id, p, y) => {
            GestureMap::of_kind(&WidgetKind::TimeRuler {
                editor: editor.clone(),
            })
        }
        _ => p.widget.gesture_map(),
    }
}

/// The [`TimeAxis`] of a placed timeline view -- the geometry the renderer drew
/// through, resolved once here rather than by each gesture from the kind it
/// happens to have hit. The body is the strip samples map onto; the vertical
/// axis is the band left of it, when the view has one -- or `y_strip`, the
/// value ruler standing beside it that the press landed on.
fn time_axis(
    host: &Host,
    def_id: i32,
    p: &layout::Placed,
    indent: f32,
    rows: &dyn Fn(i32, &WidgetKind) -> usize,
    y_strip: Option<Rect>,
) -> Option<TimeAxis> {
    let metrics = host.metrics_for(def_id);
    let _ruler_on = p.widget.kind.editor()?.ruler != super::super::widget::Ruler::Off;
    // The body samples map onto, and whether the axis has a vertical gesture
    // surface beside it.
    let (body, y_surface) = match &p.widget.kind {
        WidgetKind::TimeRuler { .. } => {
            (super::super::frame::ruler_strip_body(p.rect, indent), false)
        }
        WidgetKind::Pane { editor, label } => (
            super::super::layout::timeline_body(p.rect, editor, label.is_some(), indent, metrics),
            false,
        ),
        // Every other member answers for itself: where the axis lies inside
        // its rect and whether it offers a vertical surface beside it. Only a
        // leaf whose picture is not "the rect minus its chrome" overrides the
        // generic body -- a roll's grid, with its strips stacked under it.
        kind => kind.axis_body(p.rect, indent, metrics).unwrap_or((
            super::super::layout::timeline_body(p.rect, kind.editor()?, false, indent, metrics),
            kind.editor()?.y_strip(),
        )),
    };
    let (start, len) = p.widget.kind.editor()?.y_view();
    Some(TimeAxis {
        body,
        nav: view_of(host, def_id, p, body),
        y: (y_surface || y_strip.is_some()).then(|| YAxis {
            // The whole band left of the body, full height: the strip is where
            // the axis is grabbed, and a press beside it at any height means the
            // same axis. A value ruler standing beside the view is that band,
            // wherever it stands.
            strip: y_strip.unwrap_or_else(|| {
                Rect::new(p.rect.x, p.rect.y, (body.x - p.rect.x).max(0.0), p.rect.h)
            }),
            start,
            len,
            rows: p.widget.id.map_or(1, |id| rows(id, &p.widget.kind)).max(1),
            row_h: (body.h as f64
                / p.widget.id.map_or(1, |id| rows(id, &p.widget.kind)).max(1) as f64)
                .max(1.0),
            lanes: p.widget.kind.lanes(metrics),
            body_h: body.h as f64,
        }),
    })
}

/// The navigation window a placed timeline view is seen through: its group's,
/// or -- while it is in none -- the fallback its own contents imply, so a gesture
/// on an ungrouped view still measures against something the renderer agrees
/// with.
fn view_of(host: &Host, _def_id: i32, p: &layout::Placed, body: Rect) -> View {
    if let Some((nav, _total)) = p.widget.id.and_then(|id| host.timeline_nav(id)) {
        return nav;
    }
    match &p.widget.kind {
        // A surface that is *authored* rather than loaded spans its own
        // content until it joins a group.
        kind if kind.content_span().is_some() => {
            View::full(kind.content_span().unwrap_or(0.0).ceil().max(1.0) as usize)
        }
        _ => View::full(body.w.max(1.0) as usize),
    }
}
