//! The host's methods over an action's reading ([`crate::host::actions`]):
//! which window's tree, focus and selection it is read against.

use clausters_editing::verbs::{self, ActionKind, ActionState};

use crate::host::Host;
use crate::host::actions::{dialog_of, resolve};
use crate::host::clipboard::Clip;
use crate::host::keymap::Verb;
use crate::host::menu::{self, Entry, EntryKind};
use crate::host::widget::Widget;
use crate::host::widget::element::Holding;

impl Host {
    /// **Whether window `def` publishes its actions and none is `name`**: a
    /// window that publishes none (a script's own GuiDef) has its owner read
    /// the name, whatever it is.
    pub(crate) fn has_no_verb(&self, def: i32, name: &str, clip: &Clip) -> bool {
        self.window_def(def)
            .is_some_and(|tree| !tree.actions.is_empty())
            && self.action_state(def, name, clip).is_none()
    }

    /// **Action `name` in window `def`, as it reads now**, or `None` when
    /// nothing in the window describes it.
    pub(crate) fn action_state(&self, def: i32, name: &str, clip: &Clip) -> Option<ActionState> {
        resolve(
            self.window_def(def)?,
            self.verb_focus(def, name),
            self.window_selected(def),
            name,
            clip,
        )
    }

    /// **The focused element that verb `name` is offered to** in window `def`:
    /// the one with the focus, but for a copy and a paste the window offers
    /// where a press alone left it the focus and it
    /// [leaves them](crate::host::widget::Element::leaves_clipboard).
    pub(crate) fn verb_focus(&self, def: i32, name: &str) -> Option<i32> {
        let (_, id) = self.focused().filter(|(window, _)| *window == def)?;
        let tree = self.window_def(def)?;
        let left = matches!(name, "copy" | "paste")
            && !self.focus_ring_shown()
            && tree.actions.contains_key(name)
            && dialog_of(tree).is_none()
            && (tree.find(id).and_then(|w| w.kind.as_element()))
                .is_some_and(|el| el.leaves_clipboard());
        (!left).then_some(id)
    }

    /// **Whether the view window `def`'s actions address holds a
    /// selection**: its `main` element, else its one take -- what the element
    /// says it holds (notes, clips), else the span of its navigation group.
    /// `None` when the window names neither, and the owner's reading stands.
    pub(crate) fn window_selected(&self, def: i32) -> Option<Holding> {
        let view = self
            .window_main(def)
            .or_else(|| crate::host::gestures::sole_take(self, def))?;
        let held = self
            .window_def(def)?
            .find(view)
            .and_then(|w| w.kind.as_element())
            .and_then(|el| el.holds_selection());
        let range = self
            .timeline_key(view)
            .and_then(|key| self.timelines().state(key))
            .map(|group| group.selection().is_some());
        match held {
            Some(held) => Some(Holding {
                area: held.area && range == Some(true),
                ..held
            }),
            None => range.map(Holding::things),
        }
    }

    /// **Whether window `def` offers verb `name`** of the host's own table.
    /// A window whose owner publishes readings describes its actions whole,
    /// so a verb of the table it gives none is not that window's: its key
    /// does nothing and the key sheet leaves it out (the audio editor's has no
    /// `split`, `join`, `quantize` or `snap`). A window with no readings
    /// offers every one, a verb the focused element answers itself is
    /// offered, and a verb outside the table is its owner's. The storage a
    /// page manages is offered by a page alone.
    pub(crate) fn offers(&self, def: i32, name: &str) -> bool {
        if name == Verb::Opfs.name() && clausters_core::platform::files::STORAGE_IS_THE_DISK {
            return false;
        }
        // the look is the host's, in every window, whatever its owner reads
        if crate::host::look::chooses(name) {
            return true;
        }
        self.window_def(def).is_none_or(|tree| {
            tree.actions.is_empty()
                || verbs::find(verbs::WINDOW, name).is_none()
                || self.action_state(def, name, &self.clipboard).is_some()
        })
    }

    /// **Whether a key sheet lists verb `name` for window `def`**: what it offers,
    /// but for what its owner reads as not the window's at all, which a key
    /// still explains and a list of what the window does leaves out.
    pub(crate) fn lists(&self, def: i32, name: &str) -> bool {
        self.offers(def, name)
            && !self
                .action_state(def, name, &self.clipboard)
                .is_some_and(|state| state.absent)
    }

    /// **The dialog up in window `def`**, if one is: the modal panel a
    /// reader sees -- not one in a hidden page of a stack, nor in an invisible
    /// subtree.
    pub(crate) fn dialog(&self, def: i32) -> Option<&Widget> {
        dialog_of(self.window_def(def)?)
    }

    /// The element holding window `def`'s focus, when it is inside the
    /// dialog up there -- the only one a verb reaches while it is up.
    pub(crate) fn focused_in_dialog(&self, def: i32) -> Option<i32> {
        let dialog = self.dialog(def)?;
        self.focused()
            .filter(|(window, id)| *window == def && dialog.find(*id).is_some())
            .map(|(_, id)| id)
    }

    /// **Marks a menu's entries with their actions' state**, at every depth: an
    /// action that cannot be taken is disabled, a switch is a check and a
    /// choice is one of a group. What a list shows when it opens -- the
    /// window's own menu is left as its owner sent it.
    pub(crate) fn action_entries(&self, def: i32, entries: &mut [Entry]) {
        let dialog = self.dialog(def).is_some();
        for entry in entries {
            if let EntryKind::Submenu(children) = &mut entry.kind {
                self.action_entries(def, children);
                continue;
            }
            if dialog && entry.verb.is_some() {
                // what a menu does is behind the dialog
                entry.enabled = false;
                continue;
            }
            let Some(state) = entry
                .verb
                .as_deref()
                .and_then(|name| self.action_state(def, name, &self.clipboard))
            else {
                continue;
            };
            entry.enabled &= state.enabled;
            if let EntryKind::MidiPorts(way) = &entry.kind {
                let verb = entry.verb.as_deref().unwrap_or_default();
                let ports = match way {
                    menu::MidiWay::Inputs => self.midi.inputs(),
                    menu::MidiWay::Outputs(_) => self.midi.outputs(),
                };
                let chosen = state.value.as_deref();
                entry.kind = EntryKind::Submenu(menu::midi_ports(verb, way, ports, chosen));
                continue;
            }
            if let Some(on) = state.checked {
                entry.kind = match (state.kind, state.group) {
                    (ActionKind::Choice, Some(group)) => EntryKind::Radio { group, on },
                    _ => EntryKind::Check(on),
                };
            }
        }
    }
}
