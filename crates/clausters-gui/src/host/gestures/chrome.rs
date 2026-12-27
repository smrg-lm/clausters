//! The gestures of what a container shows of itself ([`crate::host::chrome`]):
//! folding a section by its title strip, moving a divider of a split strip,
//! dragging a plane's scroll bar -- and the one rule a dialog adds, that nothing
//! behind it can be reached. And the window's own close, which a window whose
//! owner asks first reports rather than performs ([`Gestures::close`]).
//!
//! They run before the tree's own hit test for the reason the status bar does:
//! a title strip, a gap and a scroll bar are not widgets, so no widget is under
//! the pointer there and the press would otherwise fall through to whatever
//! the container's plan does with empty space.

use clausters_core::wire::osc::OscType;

use super::super::Host;
use super::super::chrome;
use super::super::graphics::overview::Part;
use super::super::pointer::Pointer;
use super::super::widget::Length;
use super::effects::{emit, redraws};
use super::nav::{scroll_vertical, scroll_view, set_scroll_view};
use super::{Drag, GestureCtx, GestureEffect, Gestures};
use clausters_gui_draw::rect::Rect;

/// The tag a folded or unfolded section reports: `"collapsed" <1|0>`.
pub const COLLAPSED: &str = "collapsed";

/// The tag a dialog reports when it is asked to go -- its close mark, or
/// Escape.
pub const CANCEL: &str = "cancel";

/// The verb a window whose owner asks before it closes (`ask_close`) reports
/// when it is asked to close: the File menu's Close, whose entry it is picked
/// as when the window's bar has one.
pub const CLOSE: &str = "close";

/// The verb a window that asks for it (`activation`) reports when it is
/// activated or put away.
pub const ACTIVATED: &str = "activated";

/// The tag a moved divider reports: `"split"` and the size of each child of
/// the strip along it, in logical pixels.
pub const SPLIT: &str = "split";

/// What a divider drag holds from its press.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Split {
    /// The container whose strip it is.
    pub container: i32,
    /// The child before the divider, counted among the strip's flow children.
    pub before: usize,
    pub row: bool,
    /// Where the pointer was at the press, along the strip.
    pub origin: f64,
    /// Every flow child's extent along the strip at the press, in pixels.
    pub sizes: Vec<f32>,
    /// Pixels per logical unit in the strip, so a size can be written back as
    /// the prop it is.
    pub unit: f32,
    /// The least a neighbour is left with.
    pub least: f32,
}

/// What a scroll-bar drag holds from its press: the widget, its area, and
/// the bar with its thumb in hand, as every bar is held
/// ([`ScrollBar::press`](crate::host::graphics::controls::ScrollBar::press)).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BarDrag {
    pub id: i32,
    pub area: Rect,
    pub bar: chrome::Bar,
    pub grip: crate::host::graphics::controls::ThumbGrip,
}

/// What a hand on an overview holds from its press: the view it shows, and
/// the part of the window taken.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct OverviewDrag {
    pub view: i32,
    pub grip: crate::host::graphics::overview::Grip,
}

/// **The overview under `(x, y)`** of the placements from `from` on: the view
/// it shows and the window over its axis.
pub(super) fn overview_under(
    host: &Host,
    placed: &[crate::host::layout::Placed],
    from: usize,
    (x, y): (f64, f64),
) -> Option<(i32, crate::host::graphics::overview::Overview)> {
    (from..placed.len()).rev().find_map(|i| {
        let p = &placed[i];
        let on =
            p.widget.live && p.rect.contains(x, y) && p.clip.is_none_or(|clip| clip.contains(x, y));
        let (view, over) = on
            .then(|| crate::host::layout::overview_at(placed, host.timelines(), i))
            .flatten()
            .filter(|(_, over)| over.strip.contains(x, y))?;
        Some((placed[view].widget.id?, over))
    })
}

/// **The overview of `view` keeps reaching as far as `whole`** while the hand
/// that moved the view is on it, so what is under the pointer stays there.
pub(super) fn hold_reach(host: &mut Host, view: i32, whole: f64) {
    host.timelines.reach = host.timeline_key(view).and_then(|key| {
        let nav = host.timelines.nav(key)?;
        Some(crate::host::timeline::Reach { key, nav, whole })
    });
}

/// **The hand is at `at`, or off the window**: an overview it is no longer
/// on goes back to showing what there is.
pub(super) fn let_go_reach(
    host: &mut Host,
    ctx: &GestureCtx,
    at: Option<(f64, f64)>,
    out: &mut Vec<GestureEffect>,
) {
    let Some(reach) = host.timelines.reach else {
        return;
    };
    let on = at.and_then(|at| {
        let placed = host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h)?;
        let from = chrome::modal_start(&placed).unwrap_or(0);
        overview_under(host, &placed, from, at)
    });
    if on.is_none_or(|(view, _)| host.timeline_key(view) != Some(reach.key)) {
        host.timelines.reach = None;
        out.push(GestureEffect::Redraw(ctx.def_id));
    }
}

/// **What a container shows of itself, under the pointer**: with everything a
/// press on it holds.
pub(super) enum Found {
    /// A dialog's close mark.
    Close(i32),
    /// A title strip that folds, and whether the section is folded.
    Fold(i32, bool),
    Bar(BarDrag),
    /// The window of an overview ([`crate::host::layout::overview_at`]).
    Overview(OverviewDrag),
    Split(Split),
    /// A dock's chrome: a divider, with whether it stands upright, or a
    /// part of a panel's bar.
    Dock {
        id: i32,
        divider: Option<bool>,
    },
}

impl Found {
    /// The pointer over it: a divider is dragged across its flow, and the
    /// rest are buttons and bars, which keep the arrow.
    pub(super) fn pointer(&self) -> Pointer {
        match self {
            Found::Overview(held) if held.grip.part != Part::Window => Pointer::ColResize,
            Found::Overview(_) => Pointer::Default,
            Found::Split(split) if split.row => Pointer::ColResize,
            Found::Split(_) => Pointer::RowResize,
            Found::Dock {
                divider: Some(true),
                ..
            } => Pointer::ColResize,
            Found::Dock {
                divider: Some(false),
                ..
            } => Pointer::RowResize,
            Found::Dock { .. } => Pointer::Default,
            Found::Close(_) | Found::Fold(..) | Found::Bar(_) => Pointer::Default,
        }
    }
}

/// The container chrome at `(x, y)`. With a dialog up, only the dialog's own
/// is in reach.
pub(super) fn found_at(host: &Host, ctx: &GestureCtx, x: f64, y: f64) -> Option<Found> {
    let metrics = *host.metrics_for(ctx.def_id);
    let placed = host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h)?;
    let from = chrome::modal_start(&placed).unwrap_or(0);
    let mine = &placed[from..];
    let overview = overview_under(host, &placed, from, (x, y)).map(|(view, over)| {
        let grip = over.press(x, &metrics);
        Found::Overview(OverviewDrag { view, grip })
    });
    // a dock's chrome, unless a dialog is up over it. An upright divider
    // reaches a slop into what stands beside it, and over an overview that is
    // where the window's edge is held: the strip keeps what is inside it, and
    // the divider is held along the rest of its height
    if from == 0
        && let Some((id, divider)) = super::dock::chrome_at(host, ctx, x, y)
        && !(divider == Some(true) && overview.is_some())
    {
        return Some(Found::Dock { id, divider });
    }
    if let Some(id) = chrome::close_at(mine, x, y) {
        return Some(Found::Close(id));
    }
    if let Some((id, folded)) = chrome::fold_at(mine, x, y) {
        return Some(Found::Fold(id, folded));
    }
    if overview.is_some() {
        return overview;
    }
    if let Some((id, chrome::Shown { bar, area, at })) = chrome::bar_at(mine, &metrics, x, y) {
        let (grip, _) = bar.press((x, y), at)?;
        return Some(Found::Bar(BarDrag {
            id,
            area,
            bar,
            grip,
        }));
    }
    let d = chrome::divider_at(&placed, x, y, metrics.hit_slop).filter(|d| d.container >= from)?;
    let kids = chrome::flow_children(&placed, d.container);
    let sizes = kids
        .iter()
        .map(|&k| {
            let r = placed[k].rect;
            if d.row { r.w } else { r.h }
        })
        .collect();
    Some(Found::Split(Split {
        container: placed[d.container].widget.id?,
        before: d.before,
        row: d.row,
        origin: if d.row { x } else { y },
        sizes,
        // The children's own scale: what a declared length is multiplied by
        // where they stand.
        unit: placed[*kids.first()?].scale,
        least: metrics.control_h,
    }))
}

/// The sizes a split strip's children have after the divider travelled
/// `travel` pixels from where it was pressed.
fn moved(split: &Split, travel: f32) -> Vec<f32> {
    let mut sizes = split.sizes.clone();
    let (a, b) = chrome::split(
        sizes[split.before],
        sizes[split.before + 1],
        travel,
        split.least,
    );
    sizes[split.before] = a;
    sizes[split.before + 1] = b;
    sizes
}

/// Writes `sizes` into the strip's children as the props they are: a child
/// with a fixed size along the strip keeps a fixed size, and every other one
/// takes its extent as its `weight` -- so the shares the layout hands out are
/// exactly these, and they stay proportional when the window is resized.
///
/// Only the two neighbours of the divider, and the children that were already
/// sharing the leftover, are written: a child sized by its own nature (a
/// button, a label) beside a divider nobody dragged keeps its nature.
fn write(host: &mut Host, def_id: i32, split: &Split, sizes: &[f32]) {
    let metrics = *host.metrics_for(def_id);
    let Some(container) = host
        .window_def_mut(def_id)
        .and_then(|tree| tree.find_mut(split.container))
    else {
        return;
    };
    let unit = split.unit.max(0.01);
    let kids = container.children.iter_mut().filter(|c| !c.kind.is_modal());
    for (i, (child, size)) in kids.zip(sizes).enumerate() {
        let neighbour = i == split.before || i == split.before + 1;
        let fixed = if split.row {
            &mut child.place.w
        } else {
            &mut child.place.h
        };
        if fixed.is_some() {
            if neighbour {
                *fixed = Some(Length::Px(size / unit));
                child.place.split_moved = true;
            }
            continue;
        }
        let natural = child.natural_size(&metrics, unit);
        let elastic =
            child.place.weight.is_some() || if split.row { natural.0 } else { natural.1 }.is_none();
        if neighbour || elastic {
            child.place.weight = Some(*size);
            child.place.split_moved |= neighbour;
        }
    }
}

impl Gestures {
    /// **The window was asked to close** -- the close mark on its frame, or a
    /// desktop window's Escape with nothing open. `None` when it closes now,
    /// which the front does. With `ask_close` its owner is asked instead: the
    /// window reports [`CLOSE`] -- as its bar's entry for it, when the bar has
    /// one, so the mark and the menu are one command -- and stays up until
    /// the owner frees it ([`Host::close_request`]).
    pub fn close(&mut self, host: &mut Host, ctx: &GestureCtx) -> Option<Vec<GestureEffect>> {
        if host.close_request(ctx.def_id) {
            return None;
        }
        let mut out = vec![GestureEffect::Redraw(ctx.def_id)];
        host.close_popup(ctx.def_id);
        if super::popups::pick_verb(host, ctx, &mut out, CLOSE).is_none() {
            emit(
                host,
                &mut out,
                ctx.def_id,
                ctx.def_id,
                vec![OscType::String(CLOSE.into())],
            );
        }
        Some(out)
    }

    /// **The window was activated, or put away** (`active` false): its owner
    /// is told, as the `"activated"` verb with `1` or `0`, when the window
    /// asks to be (the `activation` prop), and nothing is said on its status
    /// bar -- it is no edit. `None` for a window that did not ask.
    pub fn activated(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        active: bool,
    ) -> Option<Vec<GestureEffect>> {
        if !host.window_activation(ctx.def_id) {
            return None;
        }
        let mut out = Vec::new();
        super::effects::tell(
            host,
            &mut out,
            ctx.def_id,
            vec![
                OscType::String(ACTIVATED.into()),
                OscType::Int(active as i32),
            ],
        );
        if let Some(GestureEffect::Emit { seq, .. }) = out.last() {
            host.outbox.borrow_mut().note_news(*seq);
        }
        Some(out)
    }

    /// Whether a dialog is up and `(cx, cy)` is **behind** it: a press there
    /// reaches nothing, since nothing behind a dialog can be reached.
    pub(super) fn behind_dialog(&self, host: &Host, ctx: &GestureCtx, cx: f64, cy: f64) -> bool {
        host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h)
            .and_then(|placed| chrome::modal_rect(&placed))
            .is_some_and(|dialog| !dialog.contains(cx, cy))
    }

    /// **A press on the scrim** behind window `ctx`'s dialog: reported from
    /// the dialog as `"cancel"`, for whoever defined it to take it down,
    /// unless it is an alert dialog.
    pub(super) fn press_on_scrim(
        &mut self,
        host: &Host,
        ctx: &GestureCtx,
        out: &mut Vec<GestureEffect>,
    ) {
        let Some(dialog) = host.dialog(ctx.def_id) else {
            return;
        };
        let alert = matches!(
            &dialog.kind,
            super::super::widget::WidgetKind::Panel { group, .. } if group.alert
        );
        if let (false, Some(id)) = (alert, dialog.id) {
            emit(
                host,
                out,
                ctx.def_id,
                id,
                vec![OscType::String(CANCEL.into())],
            );
            out.push(GestureEffect::Redraw(ctx.def_id));
        }
    }

    /// A press on a container's own chrome: a title strip that folds, a scroll
    /// bar, a divider. The tree never sees it.
    pub(super) fn chrome_press(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        found: Found,
        at: (f64, f64),
        out: &mut Vec<GestureEffect>,
    ) {
        let def_id = ctx.def_id;
        match found {
            // The close mark asks the dialog to go, as Escape does: reported
            // for whoever defined it to free.
            Found::Close(id) => {
                emit(host, out, def_id, id, vec![OscType::String(CANCEL.into())]);
                out.push(GestureEffect::Redraw(def_id));
            }
            Found::Fold(id, folded) => {
                // The state is a prop, written where a `/gui_set` writes it, and
                // reported so whoever keeps the session knows it moved.
                let mut effects = Vec::new();
                host.set_props(
                    id,
                    vec![(COLLAPSED.into(), serde_json::Value::from(!folded))],
                    &mut effects,
                );
                redraws(out, effects);
                emit(
                    host,
                    out,
                    def_id,
                    id,
                    vec![
                        OscType::String(COLLAPSED.into()),
                        OscType::Int(i32::from(!folded)),
                    ],
                );
                out.push(GestureEffect::Redraw(def_id));
            }
            // On the groove, off the thumb: the thumb comes to the pointer,
            // and the drag carries on from there.
            Found::Bar(held) => {
                self.bar_to(host, ctx, &held, at, out);
                self.drag = Some(Drag::Bar(held));
                out.push(GestureEffect::Redraw(def_id));
            }
            // Off the window, the window comes to the pointer first.
            Found::Overview(held) => {
                host.hold_follow_under(held.view);
                self.overview_to(host, ctx, &held, at.0, out);
                self.drag = Some(Drag::Overview(held));
            }
            Found::Split(split) => self.drag = Some(Drag::Split(split)),
            Found::Dock { id, .. } => {
                if super::dock::press(host, ctx, id, at, out) {
                    self.drag = Some(Drag::Dock(id));
                }
            }
        }
    }

    /// One step of a drag on an overview: the group's window is where the
    /// hand has the rectangle, measured from the press.
    pub(super) fn overview_to(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        held: &OverviewDrag,
        x: f64,
        out: &mut Vec<GestureEffect>,
    ) {
        let (start, len) = held.grip.drag(x, 1.0);
        super::nav::set_timeline(host, out, ctx.def_id, held.view, start, len);
        hold_reach(host, held.view, held.grip.from.total);
    }

    /// One step of a scroll-bar drag: the view follows the pointer absolutely
    /// from the press, on the bar's axis alone.
    pub(super) fn bar_to(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        bar: &BarDrag,
        at: (f64, f64),
        out: &mut Vec<GestureEffect>,
    ) {
        let to = f64::from(bar.bar.drag(bar.grip, at));
        let Some(view) = scroll_view(host, ctx.def_id, bar.id) else {
            scroll_vertical(host, out, ctx.def_id, bar.id, bar.area, to);
            return;
        };
        let zoom = view.zoom(host.metrics_for(ctx.def_id));
        let next = if bar.bar.vertical {
            (view.view_x, to, zoom)
        } else {
            (to, view.view_y, zoom)
        };
        set_scroll_view(host, out, ctx.def_id, bar.id, bar.area, next);
    }

    /// One step of a divider drag: the two neighbours trade room, live.
    pub(super) fn split_to(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        split: &Split,
        at: f64,
        out: &mut Vec<GestureEffect>,
    ) {
        let sizes = moved(split, (at - split.origin) as f32);
        write(host, ctx.def_id, split, &sizes);
        out.push(GestureEffect::Redraw(ctx.def_id));
    }

    /// The divider was let go of: the strip reports where it left its
    /// children, each one's extent along it in logical pixels.
    pub(super) fn split_done(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        split: &Split,
        at: f64,
        out: &mut Vec<GestureEffect>,
    ) {
        let sizes = moved(split, (at - split.origin) as f32);
        write(host, ctx.def_id, split, &sizes);
        let unit = split.unit.max(0.01);
        let mut args = vec![OscType::String(SPLIT.into())];
        args.extend(sizes.iter().map(|s| OscType::Float(s / unit)));
        emit(host, out, ctx.def_id, split.container, args);
        out.push(GestureEffect::Redraw(ctx.def_id));
    }
}
