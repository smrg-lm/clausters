//! **The time ruler's context menu**: what the secondary button opens over a
//! ruler's strip, in every window that has one -- the multitrack's, the
//! roll's, the audio editor's -- written once.
//!
//! Its own entries are what it was opened over (`docs/app-behavior.md`, "A
//! context menu is its item's"): over a marker's tag, its card, its removal
//! and the position cursor taken to it; over a span, its card, its time
//! selected and the cursor at its start, then the owner's list over a span
//! (`span_menu`), each acting on that span; anywhere else on the strip, a
//! marker added and the cursor placed where it was pressed. The owner's
//! list for the ruler follows (`ruler_menu`), the bar's View > Ruler, which
//! the window performs as from the bar.
//!
//! The markers and the spans are the ruler's, so the host is the owner of
//! what is done to them here, through the one report a hand's edit of them
//! makes. An entry's verb carries its subject (`marker_remove:2`,
//! `locate:48000`), so a pick needs nothing remembered of where the menu was
//! opened, but the span the owner's list acts on, which the menu's owner
//! keeps ([`Owner::Ruler`]).

use clausters_core::wire::osc::OscType;

use super::super::Host;
use super::super::interact::{self, Coords};
use super::super::menu::Entry;
use super::super::popup::Owner;
use super::super::widget::Marker;
use super::effects::emit;
use super::{GestureCtx, GestureEffect};

/// Opens a marker's card: `marker_edit:<index>`.
const MARKER_EDIT: &str = "marker_edit";
/// Removes a marker: `marker_remove:<index>`.
const MARKER_REMOVE: &str = "marker_remove";
/// Adds a marker: `marker_add:<time>`, in the axis' samples.
const MARKER_ADD: &str = "marker_add";
/// Places the position cursor: `locate:<time>`.
const LOCATE: &str = "locate";
/// Opens a span's card: `span_edit:<index>`.
const SPAN_EDIT: &str = "span_edit";
/// Selects a span's time: `span_select:<index>`.
const SPAN_SELECT: &str = "span_select";

/// **The ruler strip under `(cx, cy)`**: its widget and the time the press
/// points at, and the marker or the span it is on.
struct Under {
    id: i32,
    time: f64,
    marker: Option<usize>,
    span: Option<usize>,
}

fn under(host: &Host, ctx: &GestureCtx, cx: f64, cy: f64) -> Option<Under> {
    let found = interact::hit(host, ctx.def_id, ctx.fb_w, ctx.fb_h, cx, cy, &|_, _| 1)?;
    let (id, strip, axis) = found
        .chain
        .iter()
        .rev()
        .find_map(|f| match (f.id, &f.coords) {
            (Some(id), Coords::Time(axis)) if f.ruler => Some((
                id,
                crate::host::frame::ruler_strip(f.rect, axis.body),
                *axis,
            )),
            _ => None,
        })?;
    if !strip.contains(cx, cy) {
        return None;
    }
    let time = interact::sample_at(
        axis.nav.start,
        axis.nav.len,
        f64::from(axis.body.x),
        f64::from(axis.body.w),
        cx,
    )
    .max(0.0);
    let marker = super::nav::marker_under(host, ctx.def_id, id, strip, (cx, cy));
    let span = marker
        .is_none()
        .then(|| super::nav::span_under(host, ctx.def_id, id, strip, (cx, cy)))
        .flatten()
        .map(|(i, _)| i);
    Some(Under {
        id,
        time,
        marker,
        span,
    })
}

/// **The menu over a ruler's strip at `(cx, cy)`**, or `None` off every
/// strip: its own entries, then the owner's lists.
pub(super) fn context(
    host: &Host,
    ctx: &GestureCtx,
    cx: f64,
    cy: f64,
) -> Option<(Owner, Vec<Entry>)> {
    let at = under(host, ctx, cx, cy)?;
    let editor = host.widget_kind(ctx.def_id, at.id)?.editor()?;
    let mut entries = Vec::new();
    let mut owners: Vec<Entry> = Vec::new();
    if let Some(i) = at.marker {
        let time = editor.marks().get(i).map_or(at.time, |m| m.time);
        entries.push(Entry::action(
            "Edit Marker...",
            &format!("{MARKER_EDIT}:{i}"),
        ));
        entries.push(Entry::action(
            "Remove Marker",
            &format!("{MARKER_REMOVE}:{i}"),
        ));
        entries.push(Entry::action(
            "Move the Cursor to the Marker",
            &format!("{LOCATE}:{time}"),
        ));
    } else if let Some(i) = at.span {
        let start = editor
            .spans
            .as_ref()
            .and_then(|s| s.get(i))
            .map_or(at.time, |s| s.start);
        entries.push(Entry::action(
            "Edit Section...",
            &format!("{SPAN_EDIT}:{i}"),
        ));
        entries.push(Entry::action(
            "Select the Section",
            &format!("{SPAN_SELECT}:{i}"),
        ));
        entries.push(Entry::action(
            "Move the Cursor to Its Start",
            &format!("{LOCATE}:{start}"),
        ));
        owners.clone_from(&editor.span_menu);
    } else {
        if editor.markers.is_some() {
            entries.push(Entry::action(
                "Add a Marker Here",
                &format!("{MARKER_ADD}:{}", at.time),
            ));
        }
        entries.push(Entry::action(
            "Move the Cursor Here",
            &format!("{LOCATE}:{}", at.time),
        ));
    }
    for list in [owners, editor.ruler_menu.clone()] {
        if list.is_empty() {
            continue;
        }
        entries.push(Entry::separator());
        entries.extend(list);
    }
    Some((
        Owner::Ruler {
            id: at.id,
            span: at.span,
        },
        entries,
    ))
}

/// **A pick in a ruler's menu**: the ruler's own entries done here, the
/// owner's performed as from the bar, and one of the owner's list over a
/// span reported to the window's owner with that span, `"menu" <verb>
/// {"span": <index>}`.
pub(super) fn picked(
    host: &mut Host,
    ctx: &GestureCtx,
    out: &mut Vec<GestureEffect>,
    (id, span): (i32, Option<usize>),
    verb: &str,
) {
    let def_id = ctx.def_id;
    let (word, subject) = verb.split_once(':').unwrap_or((verb, ""));
    let index = subject.parse::<usize>().ok();
    let time = subject.parse::<f64>().ok();
    match (word, index, time) {
        (MARKER_EDIT, Some(i), _) => {
            super::in_place::open_marker(host, def_id, id, i);
            out.push(GestureEffect::Redraw(def_id));
        }
        (SPAN_EDIT, Some(i), _) => {
            super::in_place::open_span(host, def_id, id, i);
            out.push(GestureEffect::Redraw(def_id));
        }
        (MARKER_REMOVE, Some(i), _) => {
            let Some(mut markers) = marks(host, def_id, id) else {
                return;
            };
            if i < markers.len() {
                markers.remove(i);
                super::nav::set_markers(host, out, def_id, id, markers);
            }
        }
        (MARKER_ADD, _, Some(time)) => {
            let Some(markers) = marks(host, def_id, id) else {
                return;
            };
            super::nav::set_markers(host, out, def_id, id, added(markers, time));
        }
        (LOCATE, _, Some(time)) => super::nav::locate_at(host, out, ctx, id, time),
        (SPAN_SELECT, Some(i), _) => {
            let Some(s) = host
                .widget_kind(def_id, id)
                .and_then(|k| k.editor())
                .and_then(|e| e.spans.as_ref()?.get(i).cloned())
            else {
                return;
            };
            super::nav::set_selection(host, out, def_id, id, s.start, s.end, None);
            super::nav::let_go_selection(host, out, def_id, id);
        }
        _ => match span {
            // **the owner's list over a span acts on that span**, said to
            // the window's owner beside the verb
            Some(i) => {
                let window = super::super::menubar::owner_of(host.window_def(def_id), def_id);
                let args = vec![
                    OscType::String(super::popups::MENU.into()),
                    OscType::String(verb.to_string()),
                    OscType::String(serde_json::json!({ "span": i }).to_string()),
                ];
                emit(host, out, window, window, args);
                out.push(GestureEffect::Redraw(def_id));
            }
            None => out.extend(super::Gestures::default().command(host, ctx, verb)),
        },
    }
}

/// The markers of ruler `id`, where its axis states them.
fn marks(host: &Host, def_id: i32, id: i32) -> Option<Vec<Marker>> {
    host.widget_kind(def_id, id)?.editor()?.markers.clone()
}

/// **`markers` with one more at `time`**, with no text and in order: the
/// ruler numbers it, as a Ctrl+click's.
pub(super) fn added(mut markers: Vec<Marker>, time: f64) -> Vec<Marker> {
    markers.push(Marker {
        time,
        label: String::new(),
        color: None,
    });
    markers.sort_by(|a, b| a.time.total_cmp(&b.time));
    markers
}
