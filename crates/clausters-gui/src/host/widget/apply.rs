//! Applying a `/gui_set` key/value to a live [`WidgetKind`] -- the incremental
//! wire-to-schema update, one arm per widget type. Split out of the schema
//! ([`super`]) alongside [`crate::host::elements::build`] so the enum reads separately from the
//! two long wire matches; the shared setter helpers live in [`super::parse`].

use serde_json::Value;

use super::*;

/// Applies one `/gui_set` key/value to `widget` -- its kind's own keys.
pub(super) fn apply_widget(widget: &mut Widget, key: &str, v: &Value) -> bool {
    let applied = apply_kind(&mut widget.kind, key, v);
    if applied {
        widget.bind_pane();
    }
    applied
}

/// Applies one `/gui_set` key/value to `kind`, returning whether the key was one
/// this widget accepts (and thus changed it).
pub(super) fn apply_kind(kind: &mut WidgetKind, key: &str, v: &Value) -> bool {
    match kind {
        // The status bar is the window's alone -- a panel has no bottom edge of
        // its own to talk on -- so it is answered before the arm the two share.
        WidgetKind::Window { status, .. } if key == "status" => {
            truthy(v).map(|b| *status = b).is_some()
        }
        WidgetKind::Window { status_items, .. } if key == "status_items" => {
            *status_items = crate::host::widget::sections_of(v);
            true
        }
        WidgetKind::Window { plays, .. } if key == "plays" => {
            truthy(v).map(|b| *plays = b).is_some()
        }
        WidgetKind::Window { activation, .. } if key == "activation" => {
            truthy(v).map(|b| *activation = b).is_some()
        }
        WidgetKind::Window { ask_close, .. } if key == "ask_close" => {
            truthy(v).map(|b| *ask_close = b).is_some()
        }
        WidgetKind::Window { answers, .. } if key == "answers" => {
            truthy(v).map(|b| *answers = b).is_some()
        }
        WidgetKind::Window { progress, .. } if key == "progress" => {
            let label = progress.take().map(|(_, label)| label);
            *progress = super::parse::progress_of(Some(v), label.map(Value::String).as_ref());
            true
        }
        WidgetKind::Window { progress, .. } if key == "progress_label" => {
            if let (Some((_, label)), Some(text)) = (progress.as_mut(), v.as_str()) {
                *label = text.to_string();
            }
            true
        }
        WidgetKind::Window { main, .. } if key == "main" => {
            *main = super::parse::main_of(Some(v));
            true
        }
        WidgetKind::Window { keys, .. } if key == "keys" => {
            *keys = super::parse::scopes(v);
            true
        }
        WidgetKind::Window { metrics, .. } if key == "metrics" => {
            *metrics = super::parse::own_metrics(v);
            true
        }
        // what its owner says of the work it holds (an unsaved mark), and
        // what the front writes in the window's title bar
        WidgetKind::Window { title, .. } if key == "title" => {
            *title = v.as_str().map(str::to_string);
            true
        }
        // what a dock shows of the window on its tab
        WidgetKind::Window { modified, .. } if key == "modified" => {
            super::parse::truthy(v).map(|b| *modified = b).is_some()
        }
        WidgetKind::Window { closable, .. } if key == "closable" => {
            super::parse::truthy(v).map(|b| *closable = b).is_some()
        }
        WidgetKind::Window { dock_tip, .. } if key == "dock_tip" => {
            *dock_tip = v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
            true
        }
        WidgetKind::Window { dock_icon, .. } if key == "dock_icon" => {
            *dock_icon = v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
            true
        }
        // What a `layout` shows of itself -- its title, its frame, whether it
        // is folded or a dialog -- is the layout's alone, answered before the
        // arm it shares with the window.
        WidgetKind::Panel { group, flow, .. }
            if matches!(
                key,
                "title"
                    | "frame"
                    | "ground"
                    | "collapsed"
                    | "modal"
                    | "description"
                    | "alert"
                    | "wide"
                    | "large"
                    | "popover"
                    | "open"
            ) =>
        {
            let applied = group.apply(key, v);
            flow.card = group.modal;
            applied
        }
        WidgetKind::Window {
            layout, flow, hug, ..
        }
        | WidgetKind::Panel {
            layout, flow, hug, ..
        } => match key {
            "flow" => v
                .as_str()
                .and_then(Layout::from_str)
                .map(|l| *layout = l)
                .is_some(),
            "hug" => truthy(v).map(|b| *hug = b).is_some(),
            _ => flow.apply(key, v),
        },
        // The page shown, live: this is the prop a bound toggle or menu drives.
        // A non-number leaves it alone rather than blanking the stack.
        WidgetKind::Stack { index, margin, hug } => match key {
            "index" => v.as_i64().map(|n| *index = n as i32).is_some(),
            "margin" => {
                *margin = Length::parse(v);
                true
            }
            "hug" => truthy(v).map(|b| *hug = b).is_some(),
            _ => false,
        },
        WidgetKind::Scroll { layout, flow, view } => match key {
            "flow" => v
                .as_str()
                .and_then(Layout::from_str)
                .map(|l| (*layout, *view) = (l, view.over(l)))
                .is_some(),
            _ => view.apply(key, v) || flow.apply(key, v),
        },
        // A free-standing ruler is its editor chrome and nothing else: the
        // unit it labels (`ruler`), the rate and the beat grid, the link that
        // joins it to the lanes. Without this arm a `/gui_set` of any of them
        // was recorded in the registry and never reached the drawing -- a
        // script could not change the unit of the strip it had just built.
        WidgetKind::Pane { label, .. } if key == "label" => v
            .as_str()
            .map(|text| {
                *label = (!text.is_empty()).then(|| text.to_string());
            })
            .is_some(),
        WidgetKind::TimeRuler { editor } | WidgetKind::Pane { editor, .. } => editor.apply(key, v),
        WidgetKind::Custom(el) => el.set(key, v),
        _ => false,
    }
}
