//! **What an action reads as in a window, and what it addresses**: the one
//! reading a menu entry, a tool, a key and a client's `/gui_verb` all consult
//! before the verb is performed.
//!
//! The owner of a window publishes its actions' readings as the window's
//! `actions` prop ([`clausters_editing::verbs::ActionState`], one per verb),
//! computed from what it holds each time something changes. The host keeps
//! that object as it was sent and resolves two things the owner cannot know:
//!
//! - **the text field holding the focus answers first.** A field's own
//!   editing (its copy, its paste, an undo it keeps no history for) is read
//!   before any document's, so Ctrl+Z while typing never reaches the take
//!   behind the field ([`Element::action_state`]).
//! - **the selection as it is now.** A sweep or a pick is drawn here first
//!   and its owner hears of it after, so an action whose only objection is an
//!   empty selection (`unselected`) reads the selection of the view it
//!   addresses -- the window's `main`, else its one take: the notes or clips
//!   the element holds, or the span of its axis -- and is never refused on
//!   the owner's reading alone, which may predate the gesture.
//! - **the clipboard as it is now.** A paste is offered only where what is on
//!   the clipboard fits the destination the owner named: as many channels, the
//!   same rate for a mix, and a server copy made on the same connection.
//!
//! - **a dialog that is up.** Nothing behind a dialog is reached by the
//!   pointer, and the same holds for an action: while one is up, a verb is
//!   performed only by the element holding the focus inside it (a field's
//!   undo, its paste), and every reading of the window behind it is refused
//!   ([`Host::dialog`](crate::host::Host::dialog)). That holds in every window, with readings or none.
//!
//! A verb with no reading is not an action this window's owner describes, and
//! is performed as it always was. A verb that carries its argument after its
//! name (`show_panel:mixer`) reads as its own entry where the owner published
//! one (a View menu's `toggle_panel:mixer`), else as its name's.
//!
//! [`Element::action_state`]: super::widget::Element::action_state

use clausters_document::clipboard::Content;
use clausters_editing::verbs::{self, ActionKind, ActionState, ActionTarget, PasteTarget};

use super::clipboard::Clip;
use super::menu::Entry;
use super::widget::Widget;
use super::widget::element::Holding;

/// **Action `name` over window `tree`**, with `focused` the widget holding its
/// keyboard focus: the focused element's own reading first, then the one the
/// window's owner published, checked against what the clipboard holds.
/// A verb with what it acts on after a colon (`freeze:12`, of a track's own
/// menu) reads the state the owner gives that form, `freeze:`, where it gives
/// one. `selected` is whether the view the window's actions address holds a
/// selection, where the host can tell.
pub(crate) fn resolve(
    tree: &Widget,
    focused: Option<i32>,
    selected: Option<Holding>,
    name: &str,
    clip: &Clip,
) -> Option<ActionState> {
    // **a name typed in place answers as the text it is**, wherever the
    // focus is: its own undo, its own selection, the clipboard
    if let Some((widget, field)) = tree.in_place()
        && let Some(verb) = verbs::find(verbs::WINDOW, name)
        && let Some(state) = field.action_state(&verb, ActionTarget::Text { widget }, clip)
    {
        return Some(state);
    }
    if let Some(widget) = focused
        && let Some(el) = tree.find(widget).and_then(|w| w.kind.as_element())
        && let Some(verb) = verbs::find(verbs::WINDOW, name)
        && let Some(state) = el.action_state(&verb, ActionTarget::Text { widget }, clip)
    {
        return Some(state);
    }
    let mut state = tree
        .actions
        .get(name)
        .or_else(|| {
            let (verb, _) = name.split_once(':')?;
            // what the verb reads as where it is told what it acts on, else
            // what it reads as over what is held
            tree.actions
                .get(&name[..=verb.len()])
                .or_else(|| tree.actions.get(verb))
        })?
        .clone();
    if dialog_of(tree).is_some() {
        state.refuse("a dialog is open");
        return Some(state);
    }
    if state.unselected && selected.is_some_and(|held| held.serves(name)) {
        state.enabled = true;
        state.unselected = false;
        state.reason = None;
    }
    if let Some(target) = state.paste
        && let Some(why) = unfit(target, name == "mix", clip)
    {
        state.refuse(&why);
    }
    Some(state)
}

/// **What a button that opens `menu` shows**, over window `tree`: where the
/// menu's entries are a choice, the one in force in its short words (its
/// label where it has none), by the owner's readings. `None` where none is in
/// force, and the button shows its own words.
pub(crate) fn chosen(tree: &Widget, menu: &[Entry]) -> Option<ActionState> {
    menu.iter()
        .find_map(|entry| match (entry.submenu(), &entry.verb) {
            (Some(inside), _) => chosen(tree, inside),
            (None, Some(name)) => {
                let state = tree.actions.get(name)?;
                (state.kind == ActionKind::Choice && state.checked == Some(true)).then(|| {
                    ActionState {
                        checked: None,
                        label: Some(entry.short.as_ref().unwrap_or(&entry.label).clone()),
                        ..state.clone()
                    }
                })
            }
            _ => None,
        })
}

/// The dialog up in `widget`'s subtree: a modal panel on the path a layout
/// places -- visible, open, and on the shown page of a stack -- or the one
/// that stands over it, a dialog of its own tree.
pub(crate) fn dialog_of(widget: &Widget) -> Option<&Widget> {
    if !widget.visible || widget.kind.is_closed_dialog() {
        return None;
    }
    if widget.kind.is_modal() {
        let over = widget.children.iter().find_map(dialog_of);
        return Some(over.unwrap_or(widget));
    }
    if let super::widget::WidgetKind::Stack { index, .. } = &widget.kind {
        return usize::try_from(*index)
            .ok()
            .and_then(|i| widget.children.get(i))
            .and_then(dialog_of);
    }
    widget.children.iter().find_map(dialog_of)
}

/// **Why the clipboard does not fit a paste** into `target`, or `None` where it
/// does: nothing on it, another kind of contents, or samples of another shape
/// -- `mix` needing the same rate as well -- or a server copy made on another
/// connection. An action's reading and the view the paste lands in both ask it.
pub(crate) fn unfit(target: PasteTarget, mix: bool, clip: &Clip) -> Option<String> {
    let Some(doc) = clip.doc().filter(|doc| !doc.is_empty()) else {
        return Some("the clipboard is empty".into());
    };
    let (fits, wants) = match target {
        PasteTarget::Samples {
            channels: wanted,
            rate,
            connection,
            generation,
        } => {
            return match &doc.content {
                Content::Buffer { location, .. }
                    if !location.as_ref().is_some_and(|at| {
                        at.connection == connection && at.generation == generation
                    }) =>
                {
                    Some("the clipboard's copy is on another server connection".into())
                }
                Content::Samples {
                    channels,
                    sample_rate,
                    ..
                }
                | Content::Buffer {
                    channels,
                    sample_rate,
                    ..
                }
                | Content::Segments {
                    channels,
                    sample_rate,
                    ..
                } => {
                    if *channels != wanted {
                        Some("the clipboard holds another number of channels".into())
                    } else if mix && *sample_rate != rate {
                        Some("a mix needs the clipboard at the same rate".into())
                    } else {
                        None
                    }
                }
                _ => Some("the clipboard holds no samples".into()),
            };
        }
        PasteTarget::Regions => (
            matches!(doc.content, Content::Regions { .. }),
            "boxes of a multitrack",
        ),
        PasteTarget::Score => (
            matches!(doc.content, Content::Score { .. }),
            "a passage of a score",
        ),
        // a block of notes travels as the text a roll's `notes` prop takes
        PasteTarget::Notes => (
            super::elements::notes::clipboard_notes(clip).is_some(),
            "notes of a piano roll",
        ),
    };
    (!fits).then(|| format!("the clipboard holds {}, not {wants}", doc.kind()))
}
