//! **A name typed in place, driven**: the one place the host gives the keys,
//! the verbs and the pointer to a name typed over a label
//! ([`crate::host::elements::in_place::InPlace`]), whoever drew the
//! label -- an element (a track's header, an entry of a file list) or the
//! ruler (a marker).
//!
//! While one is open in a window **every key is the name's**: Enter and Tab
//! give it, Escape gives it up, and anything else edits it as a single-line
//! field does, a chord the field does not take swallowed rather than acting
//! behind a name half typed. The window's undo, cut, copy, paste and select
//! all are the field's (`host::actions` reads its state first). A press on
//! the field places the caret and a drag from there selects; a press
//! anywhere else gives the name -- on the element whose name it is, that is
//! all the press does, since what it drew moves under it -- and the focus
//! going gives it too. Nothing the field holds is reported until it is
//! given: the element is told it was given, given up or edited
//! ([`Element::in_place_given`](crate::host::widget::element::Element::in_place_given))
//! and answers what to report.
//!
//! **A marker's name** is the ruler's, so the host is its owner: a Ctrl+click
//! puts a marker down numbered and opens its name, a double click on one
//! opens its name, and given, the markers are reported; given up, a new one
//! goes, unreported, and one renamed keeps the name it had.

use super::super::Host;
use super::super::clipboard::Clip;
use super::super::elements::in_place::{self, InPlace};
use super::super::pointer::Pointer;
use super::super::widget::element::{Input, Key, KeyInput, Mods};
use super::super::widget::in_place::{InPlaceField, Typed};
use super::super::widget::{Naming, WidgetKind};
use super::{GestureCtx, GestureEffect};
use clausters_gui_draw::rect::Rect;

/// **Whose name is typed in a window**: the widget, and whether it is a
/// marker's (the ruler's) rather than its element's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Owner {
    id: i32,
    marker: bool,
}

/// The name typed in window `def`, if one is open.
fn owner(host: &Host, def: i32) -> Option<Owner> {
    let (id, marker, _) = host.window_def(def)?.in_place()?;
    Some(Owner { id, marker })
}

/// The field of `owner`'s name, to edit.
fn field(host: &mut Host, def: i32, owner: Owner) -> Option<&mut dyn InPlaceField> {
    let kind = &mut host.window_def_mut(def)?.find_mut(owner.id)?.kind;
    if owner.marker {
        kind.editor_mut()?
            .naming
            .as_mut()
            .map(|n| &mut *n.field as &mut dyn InPlaceField)
    } else {
        kind.as_element_mut()?.in_place_mut()
    }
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
        now_ms: ctx.now_ms,
    }
}

/// **What the owner makes of `typed`**, reported: an element answers it, a
/// marker's name is given or given up here.
fn answer(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    ctx: &GestureCtx,
    owner: Owner,
    typed: Typed,
) {
    if owner.marker {
        match typed {
            Typed::Given => commit(host, out, ctx.def_id),
            Typed::Left => cancel(host, out, ctx.def_id),
            Typed::Edited | Typed::Taken => {}
        }
    } else {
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
    }
    out.push(GestureEffect::Redraw(ctx.def_id));
}

/// **The name given as the hand leaves it**: a press elsewhere, or the focus
/// going.
fn give_leaving(host: &mut Host, out: &mut Vec<GestureEffect>, ctx: &GestureCtx, owner: Owner) {
    if owner.marker {
        commit(host, out, ctx.def_id);
        out.push(GestureEffect::Redraw(ctx.def_id));
        return;
    }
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
    /// It landed on the element whose name it is, which gave the name and
    /// is all it does.
    Given,
    /// It landed elsewhere and gave the name; it goes on.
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
    let on_owner = !owner.marker
        && super::popups::at_widget(host, ctx, owner.id).is_some_and(|at| at.rect.contains(cx, cy));
    give_leaving(host, out, ctx, owner);
    Some(if on_owner {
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
    let (_, _, field) = host.window_def(ctx.def_id)?.in_place()?;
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
    host.window_def(def)?.in_place()?.2.selected_text()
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
    let Some(owner) = owner(host, def).filter(|o| o.id == id && !o.marker) else {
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

/// **Opens the name of marker `index`** of widget `id`, its label selected
/// whole so the first key replaces it. `added` is a marker the gesture just
/// put down, which an Escape takes away.
pub(super) fn open_marker(
    host: &mut Host,
    def_id: i32,
    id: i32,
    index: usize,
    added: bool,
) -> bool {
    // the size a tab's text is, since the name is typed on the marker's tab
    let size = crate::host::popup::tip_size(host.metrics_for(def_id));
    let Some(editor) = host
        .window_def_mut(def_id)
        .and_then(|t| t.find_mut(id))
        .and_then(|w| w.kind.editor_mut())
    else {
        return false;
    };
    let Some(marker) = editor.marks().get(index) else {
        return false;
    };
    editor.naming = Some(Naming {
        index,
        field: Box::new(InPlace::whole(&marker.label, size)),
        added,
        drawn: Default::default(),
    });
    true
}

/// **Gives the marker being named in window `def_id` its name**, and reports
/// the markers. A name left empty says nothing: a new marker goes, unreported,
/// and one being renamed keeps the name it had.
pub(super) fn commit(host: &mut Host, out: &mut Vec<GestureEffect>, def_id: i32) {
    let Some((id, naming, mut markers)) = take(host, def_id) else {
        return;
    };
    let name = naming.field.typed();
    out.push(GestureEffect::Redraw(def_id));
    if name.is_empty() {
        if naming.added {
            markers.remove(naming.index);
            write(host, def_id, id, markers);
        }
        return;
    }
    if !naming.added && markers[naming.index].label == name {
        return;
    }
    markers[naming.index].label = name.to_string();
    super::nav::set_markers(host, out, def_id, id, markers);
}

/// **Leaves the name unwritten**: a new marker goes, unreported, and one
/// being renamed keeps the name it had.
fn cancel(host: &mut Host, out: &mut Vec<GestureEffect>, def_id: i32) {
    let Some((id, naming, mut markers)) = take(host, def_id) else {
        return;
    };
    if naming.added {
        markers.remove(naming.index);
        write(host, def_id, id, markers);
    }
    out.push(GestureEffect::Redraw(def_id));
}

/// The marker's name open in window `def_id`, closed: the widget, the name as
/// it was typed and the markers it was over -- `None` where none was open, or
/// where the marker it named is no longer there.
fn take(host: &mut Host, def_id: i32) -> Option<(i32, Naming, Vec<crate::host::widget::Marker>)> {
    let owner = owner(host, def_id).filter(|o| o.marker)?;
    let editor = host
        .window_def_mut(def_id)
        .and_then(|t| t.find_mut(owner.id))
        .and_then(|w| w.kind.editor_mut())?;
    let naming = editor.naming.take()?;
    (naming.index < editor.marks().len()).then(|| (owner.id, naming, editor.marks().to_vec()))
}

/// The widget's markers, written without being reported: what its owner
/// never heard of is taken back the same way.
fn write(host: &mut Host, def_id: i32, id: i32, markers: Vec<crate::host::widget::Marker>) {
    if let Some(editor) = host
        .window_def_mut(def_id)
        .and_then(|t| t.find_mut(id))
        .and_then(|w| w.kind.editor_mut())
    {
        editor.markers = Some(markers);
    }
}
