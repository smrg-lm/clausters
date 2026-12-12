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
//! **A marker** is the ruler's, so the host is its owner: a double click on
//! one opens its card over its tag, its text and its time each typed in
//! place and its colour chosen from a row. Tab moves the keys between the
//! two fields, Enter or a press off the card gives it and the markers are
//! reported, through the one report a Ctrl+click makes; Escape gives it up.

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
        kind.editor_mut()?.naming.as_mut().map(Naming::focused_mut)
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
    if owner.marker && matches!(key, Key::Tab) {
        if let Some(naming) = naming_mut(host, ctx.def_id, owner.id) {
            naming.focus = (naming.focus + 1) % naming.fields();
        }
        return Some(vec![GestureEffect::Redraw(ctx.def_id)]);
    }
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
    if owner.marker && on_card(host, ctx.def_id, owner.id, (cx, cy)) {
        out.push(GestureEffect::Redraw(ctx.def_id));
    }
    if with_input(host, ctx, owner, clicks, |f, input| {
        f.press((cx, cy), input)
    }) == Some(true)
    {
        out.push(GestureEffect::Redraw(ctx.def_id));
        return Some(Pressed::Field);
    }
    if owner.marker && card_rect(host, ctx.def_id, owner.id).is_some_and(|r| r.contains(cx, cy)) {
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

/// The card open on widget `id` of window `def`, to edit.
fn naming_mut(host: &mut Host, def: i32, id: i32) -> Option<&mut Naming> {
    host.window_def_mut(def)?
        .find_mut(id)?
        .kind
        .editor_mut()?
        .naming
        .as_mut()
}

/// Where the card open on widget `id` was drawn, as a whole.
fn card_rect(host: &Host, def: i32, id: i32) -> Option<Rect> {
    let naming = host
        .window_def(def)?
        .find(id)?
        .kind
        .editor()?
        .naming
        .as_ref()?;
    naming.card()
}

/// **A press on the card that is not on the field the keys go to**: on
/// another field, the keys go there; on a colour, it is the marker's.
/// Whether it changed anything.
fn on_card(host: &mut Host, def: i32, id: i32, at: (f64, f64)) -> bool {
    let Some(naming) = naming_mut(host, def, id) else {
        return false;
    };
    let other = (0..naming.fields())
        .filter(|k| *k != naming.focus)
        .find(|k| naming.field_at(*k).is_some_and(|f| f.contains(at)));
    if let Some(k) = other {
        naming.focus = k;
        return true;
    }
    let Some(k) = naming
        .swatches()
        .iter()
        .position(|r| r.contains(at.0, at.1))
    else {
        return false;
    };
    naming.color = k
        .checked_sub(1)
        .and_then(|k| crate::host::markers::COLORS.get(k))
        .map(|c| (*c).to_string());
    true
}

/// **Opens the card of marker `index`** of widget `id`: its text selected
/// whole so the first key replaces it, its time in seconds beside it, and
/// its colour.
pub(super) fn open_marker(host: &mut Host, def_id: i32, id: i32, index: usize) -> bool {
    // the size a tab's text is, since the card stands where the tab does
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
    let seconds = marker.time / editor.sample_rate.max(1.0);
    let time = format!("{seconds:.3}");
    editor.naming = Some(Naming {
        index,
        span: false,
        field: Box::new(InPlace::whole(&marker.label, size)),
        time: Box::new(InPlace::whole(&time, size)),
        end: None,
        focus: 0,
        color: marker.color.clone(),
        swatches: Default::default(),
        drawn: Default::default(),
    });
    true
}

/// **Opens the card of span `index`** of widget `id`: its name selected
/// whole so the first key replaces it, and its start and its end in
/// seconds under it.
pub(super) fn open_span(host: &mut Host, def_id: i32, id: i32, index: usize) -> bool {
    let size = crate::host::popup::tip_size(host.metrics_for(def_id));
    let Some(editor) = host
        .window_def_mut(def_id)
        .and_then(|t| t.find_mut(id))
        .and_then(|w| w.kind.editor_mut())
    else {
        return false;
    };
    let rate = editor.sample_rate.max(1.0);
    let Some(span) = editor.spans.as_ref().and_then(|s| s.get(index)) else {
        return false;
    };
    let at = |t: f64| format!("{:.3}", t / rate);
    editor.naming = Some(Naming {
        index,
        span: true,
        field: Box::new(InPlace::whole(&span.label, size)),
        time: Box::new(InPlace::whole(&at(span.start), size)),
        end: Some(Box::new(InPlace::whole(&at(span.end), size))),
        focus: 0,
        color: span.color.clone(),
        swatches: Default::default(),
        drawn: Default::default(),
    });
    true
}

/// **A time as the card's field reads it**: seconds (`12.5`), or minutes
/// and seconds (`1:02.5`), from 0; `None` for anything else.
fn seconds(text: &str) -> Option<f64> {
    text.trim()
        .replace(',', ".")
        .split(':')
        .try_fold(0.0_f64, |at, part| {
            part.trim().parse::<f64>().ok().map(|n| at * 60.0 + n)
        })
        .filter(|s| s.is_finite() && *s >= 0.0)
}

/// **Gives the marker or the span being edited in window `def_id` what
/// its card says**, and reports the ruler's list when it changed. A time
/// the field cannot read leaves it where it was, and a span whose end would
/// not be after its start keeps its own.
pub(super) fn commit(host: &mut Host, out: &mut Vec<GestureEffect>, def_id: i32) {
    let Some((id, naming, rate)) = take(host, def_id) else {
        return;
    };
    out.push(GestureEffect::Redraw(def_id));
    let Some(editor) = host.widget_kind(def_id, id).and_then(|k| k.editor()) else {
        return;
    };
    let at = |field: &dyn InPlaceField, was: f64| {
        seconds(field.value()).map_or(was, |s| (s * rate).round())
    };
    let label = naming.field.typed().to_string();
    if naming.span {
        let mut spans = editor.spans.clone().unwrap_or_default();
        let held = spans[naming.index].clone();
        let start = at(&*naming.time, held.start);
        let end = naming.end.as_deref().map_or(held.end, |f| at(f, held.end));
        let (start, end) = if end > start {
            (start, end)
        } else {
            (held.start, held.end)
        };
        if held.start == start && held.end == end && held.label == label {
            return;
        }
        spans[naming.index] = crate::host::widget::Span {
            start,
            end,
            label,
            color: held.color,
        };
        super::nav::set_spans(host, out, def_id, id, spans);
        return;
    }
    let mut markers = editor.marks().to_vec();
    let held = &markers[naming.index];
    let time = at(&*naming.time, held.time);
    if held.time == time && held.label == label && held.color == naming.color {
        return;
    }
    markers[naming.index] = crate::host::widget::Marker {
        time,
        label,
        color: naming.color,
    };
    markers.sort_by(|a, b| a.time.total_cmp(&b.time));
    super::nav::set_markers(host, out, def_id, id, markers);
}

/// **Leaves the card unwritten**: what it edits keeps what it had.
fn cancel(host: &mut Host, out: &mut Vec<GestureEffect>, def_id: i32) {
    take(host, def_id);
    out.push(GestureEffect::Redraw(def_id));
}

/// The card open in window `def_id`, closed: the widget, the card as it was
/// left and the rate of the axis; `None` where none was open, or where what
/// it edits is no longer there.
fn take(host: &mut Host, def_id: i32) -> Option<(i32, Naming, f64)> {
    let owner = owner(host, def_id).filter(|o| o.marker)?;
    let editor = host
        .window_def_mut(def_id)
        .and_then(|t| t.find_mut(owner.id))
        .and_then(|w| w.kind.editor_mut())?;
    let naming = editor.naming.take()?;
    let rate = editor.sample_rate.max(1.0);
    let held = if naming.span {
        editor.spans.as_ref().map_or(0, Vec::len)
    } else {
        editor.marks().len()
    };
    (naming.index < held).then_some((owner.id, naming, rate))
}
