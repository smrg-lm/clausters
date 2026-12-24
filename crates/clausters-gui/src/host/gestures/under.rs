//! **What is under the pointer, found once for whoever asks.**
//!
//! A press acts on it and the pointer's shape says it before the press, so
//! the two read one answer: the window's layers in the order a press meets
//! them (a dialog's scrim, an open list, the host's own bands, a container's
//! chrome, the tree), and then, over a view of an axis, the strips that are
//! grabbed ahead of any plan. Only what lies past that -- the containers'
//! plans and the element's own parts -- is walked by each
//! ([`Gestures::press`], [`Gestures::pointer_at`]).

use super::super::Host;
use super::super::graphics::signal::trace;
use super::super::interact::{self, Hit};
use super::super::layers::{self, Layer};
use super::super::pointer::Pointer;
use super::super::popup;
use super::super::widget::WidgetKind;
use super::chrome::Found;
use super::nav::{freq_axis, hit};
use super::{GestureCtx, Gestures, element, popups};
use clausters_gui_draw::rect::Rect;

/// **What a press at a point reaches**, a hover card aside.
pub(super) enum Under {
    /// Off the dialog that is up: nothing behind it can be reached.
    Scrim,
    /// An open list, which is modal, or the menu bar.
    Popup,
    /// The list an element shows of its own accord: where the element is,
    /// its id, and the list as placed.
    List(element::At, i32, popup::Placed),
    /// The work panel's button.
    CallOff,
    StatusBar,
    /// What a container shows of itself.
    Chrome(Found),
    /// A widget of the tree.
    Tree(Box<Hit>),
    /// Empty space.
    Nothing,
}

impl Gestures {
    /// What is under `(x, y)` in window `ctx`.
    pub(super) fn under(&self, host: &Host, ctx: &GestureCtx, x: f64, y: f64) -> Under {
        let def_id = ctx.def_id;
        let on = |r: Option<Rect>| r.is_some_and(|r| r.contains(x, y));
        // **A list is modal**, and one open over a dialog is asked before it
        let listed = host.popup(def_id).is_some();
        if !listed && self.behind_dialog(host, ctx, x, y) {
            return Under::Scrim;
        }
        if listed || on(host.menu_bar_rect(def_id, ctx.fb_w, ctx.fb_h)) {
            return Under::Popup;
        }
        if let Some((at, id, list)) =
            popups::own_list(host, ctx, |_, list| list.rect.contains(x, y))
        {
            return Under::List(at, id, list);
        }
        if on(host.progress_cancel_rect(def_id, ctx.fb_w, ctx.fb_h)) {
            return Under::CallOff;
        }
        if on(host.status_bar_rect(def_id, ctx.fb_w, ctx.fb_h)) {
            return Under::StatusBar;
        }
        // A container's chrome is no widget, so the hit test finds none there.
        if let Some(found) = super::chrome::found_at(host, ctx, x, y) {
            return Under::Chrome(found);
        }
        hit(host, ctx, x, y).map_or(Under::Nothing, |h| Under::Tree(Box::new(h)))
    }
}

/// **An axis grabbed on its own strip**, ahead of any modifier and any plan:
/// a press there means that axis, whatever the container maps the drag to.
pub(super) enum Strip {
    /// A folded row's strip, which is its name: a press asks to unfold it,
    /// since there is no axis there to grab.
    Folded { id: i32, row: usize },
    /// The vertical axis beside a view -- a y-ruler, a roll's keyboard: where
    /// it starts, how tall the row under the pointer is, and which channel's
    /// that row is where several are stacked.
    Vertical {
        id: i32,
        start: f64,
        row_h: f64,
        channel: Option<usize>,
    },
    /// A spectrum's frequency axis, which is grabbed on the axis itself: the
    /// element is nobody's container, so no plan offers a pan over it.
    Frequency { start: f64, body_w: f64 },
}

/// The strip of `hit`'s axes under `(x, y)`.
pub(super) fn strip_at(host: &Host, ctx: &GestureCtx, hit: &Hit, x: f64, y: f64) -> Option<Strip> {
    if let Some((id, axis)) = interact::time_of(&hit.chain)
        && let Some(v) = axis.y
        && v.strip.contains(x, y)
    {
        let bands = v.bands();
        let row = bands.index_at(v.local(y, axis.body.y as f64));
        if let Some(row) = row.filter(|r| v.lanes.is_folded(*r)) {
            return Some(Strip::Folded { id, row });
        }
        return Some(Strip::Vertical {
            id,
            start: v.start,
            row_h: row.map_or(v.row_h, |r| f64::from(bands.band(r).1).max(1.0)),
            channel: row.filter(|_| v.rows > 1),
        });
    }
    let axis = freq_axis(host, ctx, hit)?;
    // A spectrum's decibel strip is a vertical axis like a trace's value
    // strip, and grabbed the same way.
    if axis.db_strip.is_some_and(|s| s.contains(x, y)) {
        return Some(Strip::Vertical {
            id: hit.id,
            start: axis.db_view.0,
            row_h: f64::from(super::nav::db_row(&axis, y).h).max(1.0),
            channel: None,
        });
    }
    if !axis.surface.contains(x, y) {
        return None;
    }
    Some(Strip::Frequency {
        start: axis.start,
        body_w: axis.body.w.max(1.0) as f64,
    })
}

/// **How dense a view's samples are**: the samples a pixel holds and the
/// radius of the dot each is drawn with, which together say whether the
/// trace marks them one by one -- and so whether there is a sample to grab
/// or to draw over.
#[derive(Clone, Copy)]
pub(super) struct Density {
    pub per_px: f64,
    pub radius: f32,
}

impl Density {
    pub(super) fn of(host: &Host, ctx: &GestureCtx, axis: &interact::TimeAxis) -> Density {
        Density {
            per_px: axis.nav.len / axis.body.w.max(1.0) as f64,
            radius: host.metrics_for(ctx.def_id).point_radius,
        }
    }

    /// Read from the drawing's own rule, so a press never offers a grab on a
    /// picture that shows no dots.
    pub(super) fn drawn(self) -> bool {
        trace::samples_are_drawn(self.per_px, self.radius)
    }
}

/// **The body of a pane whose contents are under `(x, y)`**, while the pane
/// has none in hand: the layer a press there takes up, and the shape of what
/// that body's press would do. `None` for any other widget, and for a pane
/// with a body already in hand, which takes its own presses.
pub(super) fn pane_body(
    host: &Host,
    ctx: &GestureCtx,
    hit: &Hit,
    x: f64,
    y: f64,
) -> Option<(Layer, Pointer)> {
    let WidgetKind::Pane { editor, label } = &hit.kind else {
        return None;
    };
    let pane = host
        .window_def(ctx.def_id)?
        .find(hit.id)
        .filter(|w| layers::active(w) == Layer::Placement)?;
    let metrics = host.metrics_for(ctx.def_id).at(hit.scale);
    let rect = crate::host::layout::timeline_body(hit.rect, editor, label.is_some(), 0.0, &metrics);
    let at = element::At::widget(hit.id, rect, hit.scale, hit.indent);
    let time = host.timelines().space_of(hit.id, editor.link, None);
    let input = element::input(&metrics, ctx, at, time);
    let layer = layers::under_pointer(pane, (x, y), &input);
    (layer != Layer::Placement).then(|| {
        let shape = layers::pointer_of(pane, layer, (x, y), &input);
        (layer, shape.unwrap_or_default())
    })
}
