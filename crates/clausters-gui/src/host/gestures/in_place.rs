//! **A name typed in place, driven**: the one place the host gives the keys,
//! the verbs and the pointer to a name typed over a label
//! ([`crate::host::elements::in_place::InPlace`]), whichever element drew
//! the label -- a track's header, an entry of a file list.
//!
//! While one is open in a window **every key is the name's**: Enter and Tab
//! give it, Escape gives it up, and anything else edits it as a single-line
//! field does, a chord the field does not take swallowed rather than acting
//! behind a name half typed. The window's undo, cut, copy, paste and select
//! all are the field's (`host::actions` reads its state first). A press on
//! the field places the caret and a drag from there selects; a press
//! anywhere else gives the name and goes on, another row of the same list
//! included, unless giving it moves what the press was made on
//! ([`Element::in_place_moves`](crate::host::widget::element::Element::in_place_moves)),
//! and the focus going gives it too. Nothing the field holds is reported until it is
//! given: the element is told it was given, given up or edited
//! ([`Element::in_place_given`](crate::host::widget::element::Element::in_place_given))
//! and answers what to report.

use super::super::Host;
use super::super::clipboard::Clip;
use super::super::elements::in_place;
use super::super::pointer::Pointer;
use super::super::widget::WidgetKind;
use super::super::widget::element::{Input, Key, KeyInput, Mods};
use super::super::widget::in_place::{InPlaceField, Typed};
use super::{GestureCtx, GestureEffect};
use clausters_gui_draw::rect::Rect;

/// **Whose name is typed in a window**: the element that drew the label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Owner {
    id: i32,
}

/// The name typed in window `def`, if one is open.
fn owner(host: &Host, def: i32) -> Option<Owner> {
    let (id, _) = host.window_def(def)?.in_place()?;
    Some(Owner { id })
}

/// The field of `owner`'s name, to edit.
fn field(host: &mut Host, def: i32, owner: Owner) -> Option<&mut dyn InPlaceField> {
    host.window_def_mut(def)?
        .find_mut(owner.id)?
        .kind
        .as_element_mut()?
        .in_place_mut()
}

/// The keyboard as a field reads it, with `clipboard` the host's.
fn key_input<'a>(ctx: &GestureCtx, clipboard: &'a mut Clip) -> KeyInput<'a> {
    KeyInput {
        mods: Mods {
            shift: ctx.shift,
            ctrl: ctx.ctrl,
            alt: ctx.alt,
        },
        clipboard,
        cursor: None,
        range: None,
        now_ms: ctx.now_ms,
    }
}

/// **What the owner makes of `typed`**, reported: the element answers it.
fn answer(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    owner: Owner,
    typed: Typed,
) {
    let events = host
        .window_def_mut(ctx.def_id)
        .and_then(|t| t.find_mut(owner.id))
        .and_then(|w| match &mut w.kind {
            WidgetKind::Custom(el) => Some(in_place::answer(&mut **el, typed)),
            _ => None,
        });
    if let Some(events) = events {
        super::element::report(host, out, ctx, owner.id, events);
    }
    out.push(GestureEffect::Redraw(ctx.def_id));
}

/// **The name given as the hand leaves it**: a press elsewhere, or the focus
/// going.
fn give_leaving(host: &mut Host, out: &mut Vec<GestureEffect>, ctx: &GestureCtx, owner: Owner) {
    let events = host
        .window_def_mut(ctx.def_id)
        .and_then(|t| t.find_mut(owner.id))
        .and_then(|w| w.kind.as_element_mut().map(|el| el.in_place_given(true)));
    if let Some(events) = events {
        super::element::report(host, out, ctx, owner.id, events);
    }
    out.push(GestureEffect::Redraw(ctx.def_id));
}

/// **A key while a name is open in this window**: the name's, whatever it
/// is. `None` where none is open.
pub(super) fn key(
    host: &mut Host,
    ctx: &GestureCtx,
    key: &Key,
    clipboard: &mut Clip,
) -> Option<Vec<GestureEffect>> {
    let owner = owner(host, ctx.def_id)?;
    let mut input = key_input(ctx, clipboard);
    let field = field(host, ctx.def_id, owner)?;
    let typed = field.key(key, &mut input);
    // **what is selected in it is the primary selection**, however it was
    // selected
    if let Some(text) = field.selected_text() {
        input.clipboard.set_primary(&text);
    }
    let mut out = Vec::new();
    answer(host, &mut out, ctx, owner, typed);
    Some(out)
}

/// **A verb while a name is open in this window**: the text's, where the
/// field takes it (cut, copy, paste, select all, delete, undo, redo), and
/// `false` for any other, which goes on as it would.
pub(super) fn verb(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    name: &str,
    clipboard: &mut Clip,
) -> bool {
    let Some(owner) = owner(host, ctx.def_id) else {
        return false;
    };
    let mut input = key_input(ctx, clipboard);
    let Some(typed) = field(host, ctx.def_id, owner).and_then(|f| f.verb(name, &mut input)) else {
        return false;
    };
    answer(host, out, ctx, owner, typed);
    true
}

/// `input` for the field of `owner`'s name: the window's table at the scale
/// it was drawn at, with the press's count.
fn with_input<R>(
    host: &mut Host,
    ctx: &GestureCtx,
    owner: Owner,
    clicks: u32,
    f: impl FnOnce(&mut dyn InPlaceField, &Input) -> R,
) -> Option<R> {
    let scale = field(host, ctx.def_id, owner)?.drawn_scale()?;
    let metrics = host.metrics_for(ctx.def_id).at(scale);
    let at = super::element::At {
        clicks,
        ..super::element::At::widget(owner.id, Rect::new(0.0, 0.0, 0.0, 0.0), scale, 0.0)
    };
    let input = super::element::input(&metrics, ctx, at, None);
    let field = field(host, ctx.def_id, owner)?;
    Some(f(field, &input))
}

/// **What a press did to the name open in its window.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pressed {
    /// It landed on the field: the caret is placed, and a drag selects.
    Field,
    /// It landed on the element whose name it is and gave the name, which
    /// moved what was under it: that is all it does.
    Given,
    /// It gave the name and goes on.
    Elsewhere,
}

/// **A press at `(cx, cy)` while a name is open in this window**, `clicks`
/// the press's count. `None` where none is open.
pub(super) fn press(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    (cx, cy): (f64, f64),
    clicks: u32,
) -> Option<Pressed> {
    let owner = owner(host, ctx.def_id)?;
    if with_input(host, ctx, owner, clicks, |f, input| {
        f.press((cx, cy), input)
    }) == Some(true)
    {
        out.push(GestureEffect::Redraw(ctx.def_id));
        return Some(Pressed::Field);
    }
    let on_owner =
        super::popups::at_widget(host, ctx, owner.id).is_some_and(|at| at.rect.contains(cx, cy));
    let moves = on_owner
        && host
            .widget_kind(ctx.def_id, owner.id)
            .and_then(WidgetKind::as_element)
            .is_some_and(|el| el.in_place_moves());
    give_leaving(host, out, ctx, owner);
    Some(if moves {
        Pressed::Given
    } else {
        Pressed::Elsewhere
    })
}

/// A drag from a press on the field: its selection extended.
pub(super) fn drag(host: &mut Host, ctx: &GestureCtx, (cx, cy): (f64, f64)) {
    if let Some(owner) = owner(host, ctx.def_id) {
        with_input(host, ctx, owner, 1, |f, input| f.drag((cx, cy), input));
    }
}

/// The I-beam over the field, where a name is open.
pub(super) fn pointer(host: &Host, ctx: &GestureCtx, at: (f64, f64)) -> Option<Pointer> {
    let (_, field) = host.window_def(ctx.def_id)?.in_place()?;
    field.contains(at).then_some(Pointer::Text)
}

/// **The middle button on the field**: `text` put where it lands. `None`
/// where it did not land on one.
pub(super) fn paste_at(
    host: &mut Host,
    ctx: &GestureCtx,
    at: (f64, f64),
    text: &str,
) -> Option<Vec<GestureEffect>> {
    let owner = owner(host, ctx.def_id)?;
    let typed = with_input(host, ctx, owner, 1, |f, input| f.paste_at(at, input, text))??;
    let mut out = Vec::new();
    answer(host, &mut out, ctx, owner, typed);
    Some(out)
}

/// What is selected in the name open in window `def`, as text.
pub(super) fn selected_text(host: &Host, def: i32) -> Option<String> {
    host.window_def(def)?.in_place()?.1.selected_text()
}

/// **The focus left widget `id` of window `def`**: a name open over it is
/// given, as a press elsewhere gives it.
pub(super) fn focus_left(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    def: i32,
    id: i32,
) {
    let Some(owner) = owner(host, def).filter(|o| o.id == id) else {
        return;
    };
    let events = host
        .window_def_mut(def)
        .and_then(|t| t.find_mut(id))
        .and_then(|w| w.kind.as_element_mut().map(|el| el.in_place_given(true)));
    if let (Some(events), true) = (events, def == ctx.def_id) {
        super::element::report(host, out, ctx, owner.id, events);
    }
    out.push(GestureEffect::Redraw(def));
}
