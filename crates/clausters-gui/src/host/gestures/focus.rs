//! **Where the keyboard points**: the window's tab ring, and the one door that
//! moves the focus.
//!
//! Focus is the host's state and not a widget's -- there is one keyboard, so
//! there is one focus per host -- but *which* widgets it can point at is the
//! window's, and it is asked rather than remembered: the ring is the layout's
//! own order over the widgets that answer
//! [`accepts_focus`](crate::host::widget::Element::accepts_focus), recomputed on
//! each step. Nothing to keep in step with a `/gui_def` that replaced the tree,
//! a widget that was freed under it, or a `stack` that turned the page.
//!
//! **Tab past the last stop leaves the tree**, and that is a decision rather
//! than an oversight. A window in a page is *inside a document*: if the ring
//! wrapped, a mounted GuiDef would be a keyboard trap and everything around it
//! unreachable. So the ring runs out, the focus clears, and the front is told
//! ([`GestureEffect::FocusOut`]) -- a page blurs its canvas and the browser's own
//! tab order carries on from there, while a desktop window simply has nothing
//! focused and the next Tab starts the ring again.

use clausters_core::wire::osc::OscType;

use clausters_gui_draw::rect::Rect;

use super::super::Host;
use super::super::layout::Placed;
use super::super::widget::WidgetKind;
use super::effects::emit;
use super::{GestureCtx, GestureEffect};

/// The `/gui_event` a focus change reports: `<widget> "focus" <1|0>`.
///
/// It is a **notification**, not a value, so it goes out as an event even from a
/// bound widget: a binding says where this widget's *value* goes, and where the
/// keyboard is pointing is not it.
fn report(host: &Host, out: &mut Vec<GestureEffect>, def_id: i32, widget_id: i32, gained: bool) {
    // A light control takes the focus and says nothing about it (see
    // `Element::reports_focus`): its event stream is its value.
    if host
        .widget_kind(def_id, widget_id)
        .is_some_and(|kind| !kind.reports_focus())
    {
        return;
    }
    emit(
        host,
        out,
        def_id,
        widget_id,
        vec![
            OscType::String("focus".into()),
            OscType::Int(i32::from(gained)),
        ],
    );
}

/// **Widget `id`, or the `part` of it, brought into view** in every plane that
/// pans it out of its pane: moving each the least, or, with a `lead`, to where
/// that much of the pane is before it.
pub(super) fn reveal(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    id: i32,
    part: impl FnOnce(&Placed<'_>) -> Option<Rect>,
    lead: Option<f32>,
) {
    let mut moves = Vec::new();
    if let Some(placed) = host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h) {
        let Some(at) = placed.iter().position(|p| p.widget.id == Some(id)) else {
            return;
        };
        let Some(mut rect) = part(&placed[at]) else {
            return;
        };
        let mut up = placed[at].parent;
        while let Some(parent) = up.map(|i| &placed[i]) {
            up = parent.parent;
            let (WidgetKind::Scroll { view, .. }, Some(plane)) =
                (&parent.widget.kind, parent.widget.id)
            else {
                continue;
            };
            let zoom = view.zoom(host.metrics_for(ctx.def_id));
            // how far what is past an edge has to come, in pixels
            let past = |start: f32, len: f32, from: f32, seen: f32| {
                if let Some(lead) = lead {
                    let out = start < from || start + len > from + seen;
                    return if out { start - from - lead * seen } else { 0.0 };
                }
                if start < from {
                    start - from
                } else {
                    (start + len - from - seen).clamp(0.0, start - from)
                }
            };
            let area = parent.rect;
            let (across, down) = view.moves();
            let dx = past(rect.x, rect.w, area.x, area.w) * f32::from(u8::from(across));
            let dy = past(rect.y, rect.h, area.y, area.h) * f32::from(u8::from(down));
            if dx != 0.0 || dy != 0.0 {
                let to = (
                    view.view_x + f64::from(dx) / zoom,
                    view.view_y + f64::from(dy) / zoom,
                    zoom,
                );
                moves.push((plane, area, to));
                (rect.x, rect.y) = (rect.x - dx, rect.y - dy);
            }
        }
    }
    for (plane, area, to) in moves {
        super::nav::set_scroll_view(host, out, ctx.def_id, plane, area, to);
    }
}

/// The window's **tab ring**: every widget that takes the focus, in the order
/// the layout placed it -- which is the order a reader's eye takes them in, and
/// the only order the host has that means anything.
pub(super) fn ring(host: &Host, ctx: &GestureCtx) -> Vec<i32> {
    let Some(placed) = host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h) else {
        return Vec::new();
    };
    // With a dialog up the ring is the dialog's: Tab cannot walk behind it.
    let from = crate::host::chrome::modal_start(&placed).unwrap_or(0);
    placed[from..]
        .iter()
        .filter(|p| p.widget.live && p.widget.kind.accepts_focus())
        .filter_map(|p| p.widget.id)
        .collect()
}

/// Moves the focus to `to` -- or clears it entirely (`None`) -- reporting both
/// ends of the move and repainting whatever changed.
///
/// The one door: a press, a Tab and a `/gui_set focus` all come through here, so
/// the events and the repaints cannot depend on which of them moved it.
pub(super) fn set(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    to: Option<i32>,
) {
    let from = host.focused();
    if from.map(|(_, id)| id) == to {
        return; // already there, or already nowhere
    }
    if let Some((def, id)) = from {
        // a name typed in place over it is given as the focus goes
        super::in_place::focus_left(host, out, ctx, def, id);
        // what it was typing is over once it has said the last of it
        let typed = host.parameters.take_typing();
        host.clear_focus();
        // what the element was in the middle of is settled as the focus goes
        let left = host
            .widget_mut(def, id)
            .and_then(|widget| match &mut widget.kind {
                WidgetKind::Custom(element) => Some(element.blur()),
                _ => None,
            });
        if let (Some(events), true) = (left, def == ctx.def_id) {
            super::element::report(host, out, ctx, id, events);
        }
        if let Some(typed) = typed {
            super::effects::let_go(host, out, def, typed);
        }
        report(host, out, def, id, false);
        out.push(GestureEffect::Parts(def));
    }
    if let Some(id) = to {
        host.focus(ctx.def_id, id);
        report(host, out, ctx.def_id, id, true);
        out.push(GestureEffect::Parts(ctx.def_id));
    }
}

/// A press landed on `hit` (or on nothing, `None`): the focus follows it to a
/// widget that takes one, and leaves whatever held it otherwise -- a click away
/// from a field is how a caret disappears.
pub(super) fn on_press(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    hit: Option<(i32, &WidgetKind)>,
) {
    // A press hides the ring, wherever the focus goes or stays.
    let shown = host.focus_ring_shown();
    host.set_focus_visible(false);
    if let Some((def, _)) = host.focused().filter(|_| shown) {
        out.push(GestureEffect::Redraw(def));
    }
    let form = hit.is_some_and(|(id, _)| {
        host.window_def(ctx.def_id)
            .and_then(crate::host::actions::dialog_of)
            .is_some_and(|dialog| dialog.find(id).is_some())
    });
    let to = hit
        .filter(|(_, kind)| {
            kind.accepts_focus()
                && kind
                    .as_element()
                    .is_none_or(|el| el.press_takes_focus(form))
        })
        .map(|(id, _)| id);
    match to {
        // A press on a widget that takes the focus moves it there.
        Some(id) => set(host, out, ctx, Some(id)),
        // **A press on the axis' own ruler is not a press somewhere else.**
        // The position cursor is placed on the ruler and nowhere else, so
        // dropping the focus there would take the multitrack's keys away with every
        // mark a reader puts down: point at the box, place the cursor, split.
        // A ruler takes no focus of its own -- it is chrome, not a sink -- and
        // it takes none away from what it rules.
        None if rules_the_focused(host, ctx, hit) => {}
        // **Nor is a press on a tool**: a tool performs its verb on what the
        // focus is on, so taking the focus away first would leave it nothing.
        None if hit
            .and_then(|(_, kind)| kind.as_element())
            .is_some_and(|el| el.tool_verb().is_some()) => {}
        // Nor on an element that takes the focus by Tab and not by hand. But
        // one that would keep the keys in a form ends what a field was typing
        // before it acts, as it does there.
        None if hit
            .and_then(|(_, kind)| kind.as_element())
            .is_some_and(|el| {
                el.accepts_focus()
                    && !el.press_takes_focus(form)
                    && !(el.press_takes_focus(true) && types_in_field(host, ctx))
            }) => {}
        // A press anywhere else drops it -- but only if it was *this* window's:
        // clicking in one window must not take the focus out of another.
        None if host.focused().is_some_and(|(d, _)| d == ctx.def_id) => set(host, out, ctx, None),
        None => {}
    }
}

/// Whether the keys of the window are a single-line field's, where what is
/// typed is given as the focus goes.
fn types_in_field(host: &Host, ctx: &GestureCtx) -> bool {
    let Some((def, id)) = host.focused() else {
        return false;
    };
    def == ctx.def_id
        && host
            .window_def(def)
            .and_then(|tree| tree.find(id))
            .and_then(|widget| widget.kind.as_element())
            .is_some_and(|el| el.submits())
}

/// Whether the press landed on a **free-standing ruler of the very axis** the
/// focused widget is on -- the one press that leaves the focus alone.
///
/// Asked of the navigation group and not of the tree: what makes the strip this
/// view's chrome is that it rules it, which is exactly membership of one group.
fn rules_the_focused(host: &Host, ctx: &GestureCtx, hit: Option<(i32, &WidgetKind)>) -> bool {
    let Some((id, WidgetKind::TimeRuler { .. })) = hit else {
        return false;
    };
    let Some((_, focused)) = host.focused().filter(|(d, _)| *d == ctx.def_id) else {
        return false;
    };
    match (host.timeline_key(id), host.timeline_key(focused)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Tab (`back` for Shift+Tab): the next stop on the ring, or **out of the
/// tree** when there is none.
///
/// With nothing focused the ring is entered at its end -- its first stop
/// forwards, its last backwards -- which is what makes a Tab into a page's canvas
/// land on the first field rather than on the second.
pub(super) fn step(host: &mut Host, ctx: &GestureCtx, back: bool) -> Vec<GestureEffect> {
    let mut out = Vec::new();
    // The keyboard moved the focus: its ring shows from here on.
    host.set_focus_visible(true);
    let ring = ring(host, ctx);
    if ring.is_empty() {
        // Nothing here reads the keyboard, so Tab was never ours.
        out.push(GestureEffect::FocusOut(ctx.def_id));
        return out;
    }
    let current = host
        .focused()
        .filter(|(d, _)| *d == ctx.def_id)
        .and_then(|(_, id)| ring.iter().position(|r| *r == id));
    // **A dialog keeps the keys**: past its last stop Tab comes round to
    // its first, as the design system's dialog traps the focus -- what is
    // behind it cannot be reached, so there is nothing to leave to.
    let trapped = host.dialog(ctx.def_id).is_some();
    let last = ring.len() - 1;
    let next = match (current, back) {
        (None, false) => Some(0),
        (None, true) => Some(last),
        (Some(0), true) if trapped => Some(last),
        (Some(0), true) => None,
        (Some(i), true) => Some(i - 1),
        (Some(i), false) if i < last => Some(i + 1),
        (Some(_), false) if trapped => Some(0),
        (Some(_), false) => None,
    };
    match next {
        Some(i) => {
            set(host, &mut out, ctx, Some(ring[i]));
            host.focused_by_keys(ctx.def_id, ring[i]);
            reveal(host, &mut out, ctx, ring[i], |p| Some(p.rect), None);
        }
        // Off the end of the ring: the focus leaves the tree, and the front is
        // told so the document around it can take over.
        None => {
            set(host, &mut out, ctx, None);
            out.push(GestureEffect::FocusOut(ctx.def_id));
        }
    }
    out
}
