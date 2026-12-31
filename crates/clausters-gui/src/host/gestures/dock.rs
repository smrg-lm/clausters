//! **The hand on a dock inside a window** (`dock` in a GuiDef): a press on
//! its chrome (a divider, a panel's grip, a tab, a fold or close mark,
//! the menu button) is the dock's own hand ([`crate::host::dock`]), the
//! one the host's dock answers with; everything over a leaf is the leaf's,
//! as everywhere in the window. What the hand asks that the dock cannot do
//! by itself is carried out here: a panel closed is hidden and reported, and
//! a panel's menu opens in the window's popup layer.

use clausters_core::wire::osc::OscType;
use clausters_gui_draw::metrics::Metrics;
use serde_json::Value;

use super::super::Host;
use super::super::dock::within::{self, pane_rect};
use super::super::dock::{Dirty, Dock, MenuAt, MenuTarget, PaneRect};
use super::super::popup::{self, Anchor, Owner, Stack};
use super::super::widget::WidgetKind;
use super::super::widget::docked::leaf_key;
use super::effects::emit;
use super::{GestureCtx, GestureEffect};

/// The tag a panel a hand closed reports from its leaf: `"shown" 0`, as a
/// `/gui_set` of its `shown` would say.
pub const SHOWN: &str = "shown";

/// **The docks of window `ctx`**, each with its area and its metrics as the
/// window lays it out now, last placed first.
fn docks(host: &Host, ctx: &GestureCtx) -> Vec<(i32, PaneRect, Metrics)> {
    let Some(placed) = host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h) else {
        return Vec::new();
    };
    let mut out: Vec<(i32, PaneRect, Metrics)> = placed
        .iter()
        .filter(|p| matches!(p.widget.kind, WidgetKind::Dock { .. }))
        .filter_map(|p| Some((p.widget.id?, pane_rect(p.rect), p.metrics)))
        .collect();
    out.reverse();
    out
}

/// **The dock whose chrome is at `(x, y)`**, and what of it: a divider with
/// whether it stands upright, or a part of a bar.
pub(super) fn chrome_at(
    host: &Host,
    ctx: &GestureCtx,
    x: f64,
    y: f64,
) -> Option<(i32, Option<bool>)> {
    docks(host, ctx).into_iter().find_map(|(id, area, m)| {
        if !area.contains(x, y) {
            return None;
        }
        let dock = of(host, ctx.def_id, id)?;
        let part = dock.at_area(area, m).chrome_at(x, y)?;
        Some((id, part))
    })
}

/// The dock widget `id` of window `def_id` holds.
fn of(host: &Host, def_id: i32, id: i32) -> Option<&Dock> {
    match host.widget_kind(def_id, id)? {
        WidgetKind::Dock { dock } => within::of(dock.as_ref()),
        _ => None,
    }
}

/// **`f` over dock widget `id`**, laid out where the window places it: what
/// changed carried out after.
fn with<R>(
    host: &mut Host,
    ctx: &GestureCtx,
    id: i32,
    out: &mut Vec<GestureEffect>,
    f: impl FnOnce(&mut Dock) -> R,
) -> Option<R> {
    let (area, m) = docks(host, ctx)
        .into_iter()
        .find(|(d, ..)| *d == id)
        .map(|(_, a, m)| (a, m))?;
    let (result, dirty) = {
        let dock = match host.widget_kind_mut(ctx.def_id, id)? {
            WidgetKind::Dock { dock } => within::of_mut(dock.as_mut())?,
            _ => return None,
        };
        let moved = dock.fit(area, m);
        let result = f(dock);
        let mut dirty = dock.take_dirty();
        dirty.layout |= moved;
        (result, dirty)
    };
    settle(host, ctx, id, dirty, out);
    Some(result)
}

/// **What a dock's hand asked, carried out**: a picture drawn again for a
/// layout or chrome that moved; each panel closed hidden, its leaf's
/// `shown` written and reported as a hand's; a panel's menu opened in the
/// window's popup layer.
fn settle(host: &mut Host, ctx: &GestureCtx, id: i32, dirty: Dirty, out: &mut Vec<GestureEffect>) {
    if dirty.layout || dirty.chrome {
        out.push(GestureEffect::Redraw(ctx.def_id));
    }
    for pane in dirty.close {
        close(host, ctx, id, pane, out);
    }
    if let Some((pane, at)) = dirty.menu {
        open_menu(host, ctx, id, pane, at, out);
    }
}

/// **Panel `pane` of dock `id` closed by a hand**: hidden, and reported from
/// its leaf as its `shown` turned off, for the window's owner to know.
fn close(host: &mut Host, ctx: &GestureCtx, id: i32, pane: i32, out: &mut Vec<GestureEffect>) {
    let leaf = host
        .window_def(ctx.def_id)
        .and_then(|tree| tree.find(id))
        .and_then(|dock| {
            dock.children
                .iter()
                .enumerate()
                .find(|(at, c)| leaf_key(c.id, *at) == pane)
                .and_then(|(_, c)| c.id)
        });
    match leaf {
        Some(leaf) => {
            let mut effects = Vec::new();
            host.set_props(leaf, vec![(SHOWN.into(), Value::from(false))], &mut effects);
            emit(
                host,
                out,
                ctx.def_id,
                leaf,
                vec![OscType::String(SHOWN.into()), OscType::Int(0)],
            );
        }
        None => {
            if let Some(WidgetKind::Dock { dock }) = host.widget_kind_mut(ctx.def_id, id)
                && let Some(dock) = within::of_mut(dock.as_mut())
            {
                dock.hide_leaf(pane);
            }
        }
    }
    out.push(GestureEffect::Redraw(ctx.def_id));
}

/// **A panel's verb over one that stands behind another**: `toggle_panel:` and
/// `show_panel:` bring its tab to the front, and are done. Which tab is in
/// front is the host's, so its owner, for whom the panel is shown, hears of
/// neither. `None` for any other verb, and for a panel hidden or in front.
pub(super) fn brought(host: &mut Host, ctx: &GestureCtx, verb: &str) -> Option<Vec<GestureEffect>> {
    let asked = clausters_apps::panels::asked(verb).filter(|a| a.shown != Some(false))?;
    let (id, key) = host.window_def(ctx.def_id)?.descendants().find_map(|w| {
        let WidgetKind::Dock { dock } = &w.kind else {
            return None;
        };
        Some((w.id?, within::of(dock.as_ref())?.behind(asked.name)?))
    })?;
    let mut out = Vec::new();
    with(host, ctx, id, &mut out, |dock| dock.select(key));
    out.push(GestureEffect::Redraw(ctx.def_id));
    Some(out)
}

/// **The menu of panel `pane` of dock `id`**, in the window's popup layer. A
/// panel is a subtree of this window and has no header, so the menu is the
/// dock's alone.
fn open_menu(
    host: &mut Host,
    ctx: &GestureCtx,
    id: i32,
    pane: i32,
    at: MenuAt,
    out: &mut Vec<GestureEffect>,
) {
    let Some(entries) = of(host, ctx.def_id, id).and_then(|d| d.pane_menu(pane, Vec::new())) else {
        return;
    };
    let anchor = match at {
        MenuAt::Below(r) => Anchor::Below(r),
        MenuAt::Point(x, y) => Anchor::At(x, y),
    };
    let size = popup::list_size(host.metrics_for(ctx.def_id));
    let others = host.open_popup(
        ctx.def_id,
        Stack::new(Owner::Panel { dock: id, pane }, entries, anchor, size),
    );
    out.push(GestureEffect::Redraw(ctx.def_id));
    out.extend(others.into_iter().map(GestureEffect::Redraw));
}

/// **A pick of a panel's menu**: the dock's move, or a panel closed.
pub(super) fn picked(
    host: &mut Host,
    ctx: &GestureCtx,
    out: &mut Vec<GestureEffect>,
    id: i32,
    pane: i32,
    verb: &str,
) {
    with(host, ctx, id, out, |dock| {
        dock.picked(MenuTarget::Pane(pane), verb)
    });
}

/// **A press on dock `id`'s chrome at `at`**: its hand takes it. Answers
/// whether it holds it until the release.
pub(super) fn press(
    host: &mut Host,
    ctx: &GestureCtx,
    id: i32,
    at: (f64, f64),
    out: &mut Vec<GestureEffect>,
) -> bool {
    with(host, ctx, id, out, |dock| {
        dock.moved(at.0, at.1);
        dock.pressed();
        dock.holding()
    })
    .unwrap_or(false)
}

/// **The pointer moved to `at` with dock `id`'s chrome in hand.**
pub(super) fn drag(
    host: &mut Host,
    ctx: &GestureCtx,
    id: i32,
    at: (f64, f64),
    out: &mut Vec<GestureEffect>,
) {
    with(host, ctx, id, out, |dock| {
        dock.moved(at.0, at.1);
    });
}

/// **The button came up** with dock `id`'s chrome in hand: a panel dragged
/// lands where it was let go.
pub(super) fn release(
    host: &mut Host,
    ctx: &GestureCtx,
    id: i32,
    at: (f64, f64),
    out: &mut Vec<GestureEffect>,
) {
    with(host, ctx, id, out, |dock| {
        dock.moved(at.0, at.1);
        dock.released();
    });
}

/// **The pointer is at `at` with no button held**, or left the window: the
/// dock under it lights what is under the pointer, and one it left hears
/// it left.
pub(super) fn hover(
    host: &mut Host,
    ctx: &GestureCtx,
    at: Option<(f64, f64)>,
    out: &mut Vec<GestureEffect>,
) {
    for (id, area, _) in docks(host, ctx) {
        let inside = at.filter(|&(x, y)| area.contains(x, y));
        let was = of(host, ctx.def_id, id).is_some_and(Dock::hovered);
        match inside {
            Some((x, y)) => {
                with(host, ctx, id, out, |dock| {
                    dock.moved(x, y);
                });
            }
            None if was => {
                with(host, ctx, id, out, |dock| {
                    dock.left();
                });
            }
            None => {}
        }
    }
}

/// **The secondary button on a dock's bar** opens that panel's menu.
/// Answers whether a dock took it.
pub(super) fn context(
    host: &mut Host,
    ctx: &GestureCtx,
    at: (f64, f64),
    out: &mut Vec<GestureEffect>,
) -> bool {
    let Some((id, None)) = chrome_at(host, ctx, at.0, at.1) else {
        return false;
    };
    with(host, ctx, id, out, |dock| {
        dock.moved(at.0, at.1);
        dock.context_pressed()
    })
    .unwrap_or(false)
}

/// **The middle button on a dock's tab** closes that panel. Answers
/// whether a dock took it.
pub(super) fn middle(
    host: &mut Host,
    ctx: &GestureCtx,
    at: (f64, f64),
    out: &mut Vec<GestureEffect>,
) -> bool {
    let Some((id, None)) = chrome_at(host, ctx, at.0, at.1) else {
        return false;
    };
    with(host, ctx, id, out, |dock| {
        dock.moved(at.0, at.1);
        dock.middle_pressed()
    })
    .unwrap_or(false)
}
