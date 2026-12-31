//! The keyboard half of the machine: the focus ring, the key that goes to the
//! focused element, the **verbs** the host's key table names, and the ones the
//! window itself performs (play, the loop, the ends, the clipboard over a view,
//! resetting every view to its full extent).
//!
//! Split from the pointer machine because it shares nothing with it but the
//! `Gestures` state: no hit-test, no drag, no cursor -- a key arrives already
//! addressed to whatever the window has focused or selected.
//!
//! **One dispatch, for both fronts**: [`Gestures::press_key`]. A front only
//! translates its own event into a [`Key`] and calls it; what the key means is
//! decided here, once, in this order -- an open popup (modal), Tab (the
//! ring's), Escape (an open dialog's), the **focused element's raw key** (a
//! field types, a list walks), and only then the key table
//! ([`crate::host::keymap`]): the verb it names goes to the focused element,
//! to the element under the pointer, to the window, and finally -- performed by
//! nobody here -- to the window's owner. That order is what lets a field
//! swallow `q` while a roll behind it still quantizes on the same key when
//! nothing is focused.

use super::super::Host;
use super::super::interact::Hit;
use super::super::protocol::frames_arg;
use crate::host::diag;
use clausters_core::wire::osc::OscType;
use clausters_editing::pass::space;

use super::super::clipboard::Clip;
use super::super::keymap::Verb;
use super::super::status::Line;
use super::super::widget::element::{Key, KeyInput, Mods, SampleBlock, refusal};
use super::effects::{emit, emit_view, redraw_all, tell};
use super::nav::{
    cursor_of, freq_nav_ids, hit, range_of, set_x_view, set_y_view, timeline_ids, wheel_zoom,
    zoom_group, zoom_timeline_y,
};
use super::{CALL_OFF, GestureCtx, GestureEffect, Gestures, element, focus};

impl Gestures {
    /// A key arriving at this window: Tab walks the focus ring, anything else
    /// goes to the focused element's
    /// [`Element::key`](crate::host::widget::Element::key) -- which delivers
    /// whatever it reports exactly as a drag would, bound -> straight to the
    /// audio server, else a `/gui_event`.
    ///
    /// A cut, a copy and a paste read and write the host's clipboard
    /// ([`Host::clipboard`]).
    ///
    /// Returns `Some(effects)` when the key was consumed -- the key table is
    /// then not read -- and `None` when nothing here answered it.
    pub fn key(&self, host: &mut Host, ctx: &GestureCtx, key: Key) -> Option<Vec<GestureEffect>> {
        with_clipboard(host, |host, clip| self.key_with(host, ctx, key, clip))
    }

    /// [`key`](Self::key), with the clipboard taken off the host for the
    /// length of the call (an element borrows the host while it edits).
    fn key_with(
        &self,
        host: &mut Host,
        ctx: &GestureCtx,
        key: Key,
        clipboard: &mut Clip,
    ) -> Option<Vec<GestureEffect>> {
        // **An open list is modal**: it takes every key, the walking ones to
        // walk it and the rest to swallow -- Tab included, since the focus
        // cannot leave a list that is still open.
        if let Some(out) = self.popup_key(host, ctx, &key) {
            return Some(out);
        }
        // **A name typed in place takes every key** until it is given or
        // left ([`super::in_place`]), whoever drew the label under it.
        if let Some(out) = super::in_place::key(host, ctx, &key, clipboard) {
            return Some(out);
        }
        // **Tab is the ring's**, unless the focused element keeps it (code,
        // where it indents): then Ctrl+Tab and Ctrl+Shift+Tab leave it.
        if key == Key::Tab && (ctx.ctrl || !focused_is(host, ctx, |el| el.takes_tab())) {
            return Some(focus::step(host, ctx, ctx.shift));
        }
        // **Escape asks a dialog to go**: with one up it is the dialog's,
        // reported as `"cancel"` from the dialog for whoever defined it to free
        // -- the host does not free a node a client made. It never reaches the
        // front then, whose own Escape would close the whole window behind it.
        // The focused element's first where it has something to give up
        // (a name being typed over an entry).
        if key == Key::Escape && !focused_is(host, ctx, |el| el.takes_escape()) {
            let dialog = host
                .layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h)
                .and_then(|placed| {
                    let at = crate::host::chrome::modal_start(&placed)?;
                    placed[at].widget.id
                });
            // nothing open: the focused element's, then the key table's
            // scopes, and with neither the front's own Escape
            if let Some(dialog) = dialog {
                let mut out = Vec::new();
                emit(
                    host,
                    &mut out,
                    ctx.def_id,
                    dialog,
                    vec![OscType::String(super::chrome::CANCEL.into())],
                );
                return Some(out);
            }
            // **With work running over the window, Escape calls it off**, as
            // the panel's button does: reported to the owner as `"call_off"`
            // from the window, whose work it is.
            if host
                .progress_cancel_rect(ctx.def_id, ctx.fb_w, ctx.fb_h)
                .is_some()
            {
                let mut out = Vec::new();
                emit(
                    host,
                    &mut out,
                    ctx.def_id,
                    ctx.def_id,
                    vec![OscType::String(CALL_OFF.into())],
                );
                return Some(out);
            }
        }
        // Only an element focused in *this* window: a key is delivered by the
        // window it was typed into.
        let (fdef, id) = host.focused()?;
        if fdef != ctx.def_id {
            return None;
        }
        let placed = host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h)?;
        let (rect, scale, indent) = placed
            .iter()
            .find(|p| p.widget.id == Some(id))
            .map(|p| (p.rect, p.scale, p.indent))?;
        let mut input = KeyInput {
            mods: Mods {
                shift: ctx.shift,
                ctrl: ctx.ctrl,
                alt: ctx.alt,
            },
            clipboard,
            cursor: cursor_of(host, ctx, id),
            range: range_of(host, id),
            now_ms: ctx.now_ms,
        };
        let at = element::At::widget(id, rect, scale, indent);
        // The element's own arm first; then, for Space and Enter, the
        // keyboard's press -- do what a click on this control does.
        let pressed = matches!(key, Key::Enter | Key::Char(' '));
        // a fader a hand has let go of shows no focus, so the ends are the
        // window's cursor's
        let ends = matches!(key, Key::Home | Key::End)
            && !host.focus_ring_shown()
            && crate::host::chrome::modal_start(&placed).is_none();
        let (events, selected, submits) = element::with(host, ctx, at, |el, placed| {
            if ends && el.turns() {
                return (None, None, false);
            }
            let events = el
                .key(&key, &mut input)
                .or_else(|| pressed.then(|| el.activate(placed)).flatten());
            (events, el.selected_text(), el.submits())
        })?;
        let events = events?;
        // **What a field has selected is the primary selection**, whichever
        // way it was selected -- Shift and an arrow as much as a drag.
        if let Some(text) = selected {
            input.clipboard.set_primary(&text);
        }
        let mut out = Vec::new();
        // The element consumed it, so the window repaints whether or not
        // anything was reported: a caret that moved is a picture that changed.
        element::report(host, &mut out, ctx, id, events);
        // **Enter in a dialog's field presses its default button**, as a form
        // submits: after the field's own report, so whoever reads the press
        // already has what was typed.
        if key == Key::Enter && submits && !(ctx.shift || ctx.ctrl || ctx.alt) {
            press_default(host, ctx, &mut out);
        }
        // what was typed is committed
        if key == Key::Enter && submits {
            super::effects::let_go(host, &mut out, ctx.def_id, id);
            let gives = host
                .widget_kind(ctx.def_id, id)
                .and_then(|kind| kind.as_element())
                .is_some_and(|el| el.gives_the_keys_back());
            if gives && host.focused_in_dialog(ctx.def_id).is_none() {
                super::focus::set(host, &mut out, ctx, None);
            }
        }
        out.push(GestureEffect::Redraw(ctx.def_id));
        Some(out)
    }

    /// **A key, all the way**: what both fronts call with the key they read and
    /// where the pointer is (`None` when it is unknown -- off the window, or
    /// not yet moved over it).
    ///
    /// First [`key`](Self::key) -- the popup layer, the ring, a dialog's
    /// Escape and the focused element's raw key -- and then the **key table**:
    /// a chord bound to a verb is performed, and is
    /// consumed whether or not anything here acted on it, since the window's
    /// owner is told what nobody performed. Returns `None` for a key that is
    /// neither, which the front may still answer (a desktop window's Escape
    /// closes it).
    pub fn press_key(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        key: Key,
        pointer: Option<(f64, f64)>,
    ) -> Option<Vec<GestureEffect>> {
        // **Escape lets go of what a drag carries**, with nothing done
        if key == Key::Escape && self.carrying() {
            return Some(self.carry_off(host, ctx));
        }
        // a key shows the caret, held still while the hand types
        host.caret_moved(ctx.now_ms);
        let mut out = with_clipboard(host, |host, clip| {
            self.press_key_with(host, ctx, key, pointer, clip)
        })?;
        self.ran(host, ctx, super::hover::KEY_STILL_MS, &mut out);
        super::effects::tell_marks(host, &mut out, ctx.def_id);
        Some(out)
    }

    fn press_key_with(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        key: Key,
        pointer: Option<(f64, f64)>,
        clipboard: &mut Clip,
    ) -> Option<Vec<GestureEffect>> {
        let mods = Mods {
            shift: ctx.shift,
            ctrl: ctx.ctrl,
            alt: ctx.alt,
        };
        // **A command chord goes through an open menu**: the menu closes and
        // the command runs, as a key equivalent does during a platform's menu
        // tracking. Only a chord is -- Ctrl or Alt held, or a function key --
        // since a bare letter, the arrows, Enter and Escape are the open
        // list's to walk, pick and dismiss with.
        // **A hover card that is up hears the key first**: it copies, or it
        // goes, and a key that is no Escape goes on.
        if let Some(out) = self.card_key(host, ctx, &key, mods, clipboard) {
            return Some(out);
        }
        let mut out = Vec::new();
        let command = mods.ctrl || mods.alt || matches!(key, Key::F(_));
        if command
            && host.popup(ctx.def_id).is_some()
            && host.key_verb(ctx.def_id, &key, mods).is_some()
        {
            host.close_popup(ctx.def_id);
            out.push(GestureEffect::Redraw(ctx.def_id));
        }
        if let Some(more) = self.key_with(host, ctx, key.clone(), clipboard) {
            out.extend(more);
            return Some(out);
        }
        // **A dialog's own chord presses its button**, ahead of the table,
        // whose verbs are behind the dialog while it is up.
        if command && press_chord(host, ctx, &key, mods, &mut out) {
            out.push(GestureEffect::Redraw(ctx.def_id));
            return Some(out);
        }
        let Some(verb) = host.key_verb(ctx.def_id, &key, mods) else {
            diag::note!(host, ctx.def_id, "key", "key {key:?}: bound to nothing");
            return None;
        };
        out.extend(self.perform(host, ctx, &verb, pointer, clipboard));
        Some(out)
    }

    /// **Performs the verb `name` for a tool, a menu entry or a client's
    /// `/gui_verb`**: what a key bound to it would do, with no pointer -- the
    /// hand is on the tool, or nowhere on the window, not on what the verb
    /// acts on.
    pub(crate) fn command(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        name: &str,
    ) -> Vec<GestureEffect> {
        let mut out = with_clipboard(host, |host, clip| self.perform(host, ctx, name, None, clip));
        super::effects::tell_marks(host, &mut out, ctx.def_id);
        out
    }

    /// **An entry of element `id`'s own context menu**: its command, or the
    /// host's verb by that name performed on it, or -- when it takes neither
    /// -- the verb performed as a key would.
    pub(super) fn context_command(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        id: i32,
        name: &str,
    ) -> Vec<GestureEffect> {
        with_clipboard(host, |host, clip| {
            let held = host.as_verb(name, |host| {
                if let Some(out) = self.command_to(host, ctx, id, name, clip) {
                    return Some(out);
                }
                let verb = Verb::named(name)?;
                let at = super::popups::at_widget(host, ctx, id)?;
                self.verb_to(host, ctx, verb, id, at, clip)
            });
            held.unwrap_or_else(|| self.perform(host, ctx, name, None, clip))
        })
    }

    /// **Performs the verb `name`**, offered in the order a key reaches the
    /// window: the focused element, the element under the pointer, the window
    /// itself, and -- when the host performs no such verb, or nothing here
    /// took it -- the window's owner. The window's `main` element is asked
    /// after the one under the pointer; a name the key table does not hold
    /// is offered to the focused and the `main` element as a command of
    /// their own. The owner is told as `"menu" <verb>` when the window's bar
    /// has an entry for it (the entry and its key are one command) and as the
    /// bare `<verb>` otherwise.
    fn perform(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        name: &str,
        pointer: Option<(f64, f64)>,
        clipboard: &mut Clip,
    ) -> Vec<GestureEffect> {
        // a verb acts on the selection the arrows made, let go of
        let mut out = Vec::new();
        if !matches!(
            Verb::named(name),
            Some(Verb::SelectBack | Verb::SelectForward)
        ) {
            self.end_walk(host, ctx, &mut out);
        }
        out.extend(host.as_verb(name, |host| {
            self.performed(host, ctx, name, pointer, clipboard)
        }));
        out
    }

    /// [`Self::perform`], its edits named by the verb.
    fn performed(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        name: &str,
        pointer: Option<(f64, f64)>,
        clipboard: &mut Clip,
    ) -> Vec<GestureEffect> {
        // **The look is the host's**: chosen here for every window, from
        // whichever window asked, and no owner hears it
        if crate::host::look::chooses(name) {
            return match host.choose_look(ctx.def_id, name) {
                Ok(windows) => windows.into_iter().map(GestureEffect::Redraw).collect(),
                Err(why) => {
                    host.refuse_verb(ctx.def_id, name, &why);
                    vec![GestureEffect::Redraw(ctx.def_id)]
                }
            };
        }
        // **So are the preferences**, in an application's window: which of
        // them is the window's, and any other window's owner reads the name
        if let Some(effects) = host.preferences_verb(ctx.def_id, name) {
            host.pending_effects.extend(effects);
            return vec![GestureEffect::Redraw(ctx.def_id)];
        }
        if !host.offers(ctx.def_id, name) {
            return Vec::new();
        }
        // **A paste reads the platform's clipboard first**, and where the
        // platform answers that later (a page), the verb waits for it and is
        // performed again once the text is in
        if matches!(name, "paste" | "mix") && clipboard.must_ask() {
            clipboard.ask_read(ctx.def_id, name);
            return Vec::new();
        }
        if matches!(name, "paste" | "mix") {
            clipboard.refresh();
        }
        // **A name typed in place takes the text's verbs**, before anything
        // behind it: its undo, its cut, copy and paste, its select all
        let mut typed = Vec::new();
        if super::in_place::verb(host, &mut typed, ctx, name, clipboard) {
            return typed;
        }
        // **Nothing behind a dialog is reached**, by a verb as by the pointer:
        // while one is up only the element focused inside it performs one --
        // a field's undo is the field's, and never the document's behind it.
        if host.dialog(ctx.def_id).is_some() {
            let Some(id) = host.focused_in_dialog(ctx.def_id) else {
                return Vec::new();
            };
            let done = match Verb::named(name) {
                Some(verb) => self.verb_focused(host, ctx, verb, clipboard),
                None => self.command_to(host, ctx, id, name, clipboard),
            };
            return done.unwrap_or_default();
        }
        // **An action that cannot be taken now is not performed**, whichever
        // way it was asked for -- a key, a tool, a menu entry, a client's
        // `/gui_verb` -- exactly as its disabled entry cannot be picked. A
        // paste is read against the platform's clipboard as it is now. An
        // action refused only for an empty selection goes on: the selection
        // is the host's first, so the owner's reading may predate the sweep,
        // and the owner refuses it again if nothing is selected. The refusal
        // is said on the status line with its reason, since a key or a verb
        // that silently does nothing teaches that it sometimes does not work
        // -- a paste of text another program copied over a take, above all.
        if let Some(state) = host.action_state(ctx.def_id, name, clipboard)
            && !state.enabled
            && !state.unselected
        {
            let why = state
                .reason
                .unwrap_or_else(|| "it is not available now".to_string());
            host.refuse_verb(ctx.def_id, name, &why);
            return vec![GestureEffect::Redraw(ctx.def_id)];
        }
        if let Some(verb) = Verb::named(name) {
            // **A paste reads the platform's clipboard first**: what another
            // program copied since is what is pasted. Here, once, and never
            // per key.
            if matches!(verb, Verb::Paste | Verb::Mix) {
                clipboard.refresh();
            }
            if let Some(out) = self.verb_focused(host, ctx, verb, clipboard) {
                return out;
            }
            if let Some((cx, cy)) = pointer
                && let Some(out) = self.verb_at(host, ctx, verb, cx, cy, clipboard)
            {
                return out;
            }
            if let Some(out) = self.verb_main(host, ctx, verb, clipboard) {
                return out;
            }
            // where the host reads the window's selection itself; where it
            // cannot tell which view that is, the owner is left to
            if host.window_selected(ctx.def_id).is_some()
                && let Some(out) = nothing_held(host, ctx, name, clipboard)
            {
                return out;
            }
            if let Some(out) = self.window_verb(host, ctx, verb, pointer, clipboard) {
                return out;
            }
        } else if let Some(out) = self.command_held(host, ctx, name, clipboard) {
            return out;
        }
        // **A window that keeps its own order walks it here**, after the
        // focused field had its own undo; any other window's owner is told.
        if matches!(name, "undo" | "redo")
            && let Some(writes) = host.panel_walk(ctx.def_id, name == "undo")
        {
            return walk_writes(host, ctx.def_id, writes);
        }
        if let Some(out) = nothing_held(host, ctx, name, clipboard) {
            return out;
        }
        // **a panel behind another is brought to the front**, and hidden by the
        // verb only from there
        if let Some(out) = super::dock::brought(host, ctx, name) {
            return out;
        }
        let mut out = Vec::new();
        if super::popups::pick_verb(host, ctx, &mut out, name).is_none() {
            // **A name the window does not have is said, not passed on**: a
            // window that publishes its actions has one for every verb it
            // answers, so a name with none -- a script's `/gui_verb` that
            // names no verb of the window -- would reach an owner that does
            // nothing with it, and the script would read the silence as
            // done. A window that publishes none (a script's own GuiDef) has
            // its owner read the name, whatever it is.
            if host.has_no_verb(ctx.def_id, name, clipboard) {
                host.say(
                    ctx.def_id,
                    Line::of_reason(None, &format!("{name}: this window has no such verb")),
                );
                return vec![GestureEffect::Redraw(ctx.def_id)];
            }
            emit(
                host,
                &mut out,
                ctx.def_id,
                ctx.def_id,
                vec![OscType::String(name.to_string())],
            );
        }
        out
    }

    /// The verb offered to the element holding this window's focus.
    fn verb_focused(
        &self,
        host: &mut Host,
        ctx: &GestureCtx,
        verb: Verb,
        clipboard: &mut Clip,
    ) -> Option<Vec<GestureEffect>> {
        let id = host.verb_focus(ctx.def_id, verb.name())?;
        let placed = host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h)?;
        let (rect, scale, indent) = placed
            .iter()
            .find(|p| p.widget.id == Some(id))
            .map(|p| (p.rect, p.scale, p.indent))?;
        let at = element::At::widget(id, rect, scale, indent);
        self.verb_to(host, ctx, verb, id, at, clipboard)
    }

    /// The verb offered to the window's **`main` element**, where it is not the
    /// one holding the focus (which was asked already): what a menu entry or a
    /// tool addresses before a hand has been in the window.
    fn verb_main(
        &self,
        host: &mut Host,
        ctx: &GestureCtx,
        verb: Verb,
        clipboard: &mut Clip,
    ) -> Option<Vec<GestureEffect>> {
        let id = self.main_unfocused(host, ctx)?;
        let at = super::popups::at_widget(host, ctx, id)?;
        self.verb_to(host, ctx, verb, id, at, clipboard)
    }

    /// The window's `main` element, unless it holds the focus already.
    fn main_unfocused(&self, host: &Host, ctx: &GestureCtx) -> Option<i32> {
        host.window_main(ctx.def_id)
            .filter(|id| host.focused() != Some((ctx.def_id, *id)))
    }

    /// **A name the key table does not hold**, offered as a command of the
    /// element's own ([`Element::command`](crate::host::widget::Element::command))
    /// to the focused element and then to the window's `main` one.
    fn command_held(
        &self,
        host: &mut Host,
        ctx: &GestureCtx,
        name: &str,
        clipboard: &mut Clip,
    ) -> Option<Vec<GestureEffect>> {
        let focused = host
            .focused()
            .filter(|(d, _)| *d == ctx.def_id)
            .map(|(_, id)| id);
        for id in focused.into_iter().chain(self.main_unfocused(host, ctx)) {
            if let Some(out) = self.command_to(host, ctx, id, name, clipboard) {
                return Some(out);
            }
        }
        None
    }

    /// Element `id` asked to perform its own command `name`; what it reports
    /// is delivered as a verb's is.
    pub(super) fn command_to(
        &self,
        host: &mut Host,
        ctx: &GestureCtx,
        id: i32,
        name: &str,
        clipboard: &mut Clip,
    ) -> Option<Vec<GestureEffect>> {
        let at = super::popups::at_widget(host, ctx, id)?;
        let mut input = KeyInput {
            mods: Mods::default(),
            clipboard,
            cursor: cursor_of(host, ctx, id),
            range: range_of(host, id),
            now_ms: ctx.now_ms,
        };
        let events =
            element::with(host, ctx, at, |el, _| el.command(name, &mut input)).flatten()?;
        let mut out = Vec::new();
        if events.is_performed()
            && let Some(verb) = host.performing()
        {
            let none = serde_json::Map::new();
            let props = host.registry.get(ctx.def_id).map_or(&none, |w| &w.props);
            let line = crate::host::status::Line::of_verb(id, &verb, props);
            host.say(ctx.def_id, line);
        }
        element::report(host, &mut out, ctx, id, events);
        host.sync_track_totals_keeping_view();
        out.push(GestureEffect::Redraw(ctx.def_id));
        Some(out)
    }

    /// The verb offered to the **element under the pointer** -- the other
    /// addressee, and the reason a block operation lands where the pointer
    /// already is: a selection is made there.
    fn verb_at(
        &self,
        host: &mut Host,
        ctx: &GestureCtx,
        verb: Verb,
        cx: f64,
        cy: f64,
        clipboard: &mut Clip,
    ) -> Option<Vec<GestureEffect>> {
        let Hit {
            id,
            rect,
            scale,
            indent,
            ..
        } = hit(host, ctx, cx, cy)?;
        let at = element::At::widget(id, rect, scale, indent);
        let out = self.verb_to(host, ctx, verb, id, at, clipboard);
        if out.is_none() {
            // **A verb nothing claimed is the quietest failure there is**, and
            // it is the shape of the defect reported twice on 2026-09-12: a
            // verb refused correctly by an element that had nothing to act on
            // and a key no element answers to are indistinguishable at the
            // window. The element's own refusals are said out loud; this is
            // the other case, and it is the machine's business rather than the
            // hand's -- so it is a note, and only a debug build carries it.
            diag::note!(
                host,
                ctx.def_id,
                "key",
                "{}: widget {id} did not take it",
                verb.name()
            );
        }
        out
    }

    /// Element `id`, placed at `at`, asked to perform `verb`; what it reports
    /// is delivered as a drag's is, and the window repaints whether or not
    /// anything was.
    fn verb_to(
        &self,
        host: &mut Host,
        ctx: &GestureCtx,
        verb: Verb,
        id: i32,
        at: element::At,
        clipboard: &mut Clip,
    ) -> Option<Vec<GestureEffect>> {
        let mut input = KeyInput {
            mods: Mods {
                shift: ctx.shift,
                ctrl: ctx.ctrl,
                alt: ctx.alt,
            },
            clipboard,
            cursor: cursor_of(host, ctx, id),
            range: range_of(host, id),
            now_ms: ctx.now_ms,
        };
        let events = element::with(host, ctx, at, |el, _| el.verb(verb, &mut input)).flatten()?;
        let mut out = Vec::new();
        // A verb is a gesture of its own.
        element::report(host, &mut out, ctx, id, events.at_once());
        // A content edit moves the extent the shared axis spans.
        host.sync_track_totals_keeping_view();
        out.push(GestureEffect::Redraw(ctx.def_id));
        Some(out)
    }

    /// The verbs the **window** performs, when no element took them: the
    /// transport, the loop, the ends of what is under the pointer, the
    /// clipboard over a view, and resetting every view.
    fn window_verb(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        verb: Verb,
        pointer: Option<(f64, f64)>,
        clipboard: &mut Clip,
    ) -> Option<Vec<GestureEffect>> {
        // An unknown pointer is off the window: a verb addressed by it then
        // means the window's one take, if it has exactly one.
        let (cx, cy) = pointer.unwrap_or((-1.0, -1.0));
        match verb {
            Verb::ViewAll => Some(self.reset_timelines(host, ctx)),
            Verb::ViewSelection => Some(self.view_selections(host, ctx)),
            Verb::ZoomTimeIn => Some(zoom_time(host, ctx, ZOOM_NOTCHES)),
            Verb::ZoomTimeOut => Some(zoom_time(host, ctx, -ZOOM_NOTCHES)),
            Verb::ZoomHeightIn => Some(zoom_height(host, ctx, ZOOM_NOTCHES)),
            Verb::ZoomHeightOut => Some(zoom_height(host, ctx, -ZOOM_NOTCHES)),
            // **A multitrack is the window's, not the pointer's.** Its readers
            // are resident and follow the transport, so with no take to play
            // the window is told, and whoever edits the multitrack answers:
            // this host's own editor, or a script's.
            Verb::Play => Some(self.play_key(host, ctx, cx, cy).unwrap_or_else(|| {
                let mut out = Vec::new();
                tell(host, &mut out, ctx.def_id, host.play_verb(ctx.def_id));
                out
            })),
            // The window is told the loop changed too, so whoever plays it
            // changes the pass in progress.
            Verb::Loop => {
                let mut out = self.loop_key(host, ctx);
                // the switch as the key left it, flipped from the window's
                tell(host, &mut out, ctx.def_id, host.loop_verb());
                Some(out)
            }
            Verb::ToStart | Verb::ToEnd => self.ends_key(host, ctx, verb == Verb::ToEnd, cx, cy),
            Verb::CursorBack | Verb::CursorForward | Verb::SelectBack | Verb::SelectForward => {
                self.walk(host, ctx, verb, cx, cy)
            }
            Verb::Copy | Verb::Cut | Verb::Paste | Verb::Mix => {
                let clip = match verb {
                    Verb::Copy => ClipVerb::Copy,
                    Verb::Cut => ClipVerb::Cut,
                    Verb::Mix => ClipVerb::Mix,
                    _ => ClipVerb::Paste,
                };
                self.clipboard_key(host, ctx, clip, cx, cy, clipboard)
            }
            Verb::Keys => Some(super::popups::open_keys(host, ctx)),
            Verb::Opfs => {
                let mut effects = Vec::new();
                host.open_storage(ctx.def_id, &mut effects);
                host.pending_effects.extend(effects);
                Some(vec![GestureEffect::Redraw(ctx.def_id)])
            }
            Verb::SelectAll => self.take_span_key(host, ctx, cx, cy, None),
            Verb::Delete => self.take_span_key(host, ctx, cx, cy, Some("delete")),
            Verb::Quantize | Verb::Split | Verb::Join => None,
        }
    }

    /// **The verbs a view of samples answers over its whole extent or its
    /// selection**: *select all* sweeps the whole take, and *delete* asks its
    /// owner to take the selected span out -- a cut that puts nothing on the
    /// clipboard, as a cut is a copy and a delete. Addressed as the clipboard's
    /// verbs are: the view under the pointer, else the window's last
    /// selection, else its one take. `tag` is what the owner is asked; `None`
    /// is the sweep.
    pub(super) fn take_span_key(
        &self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
        tag: Option<&str>,
    ) -> Option<Vec<GestureEffect>> {
        let id = match hit(host, ctx, cx, cy).filter(|h| host.timeline_key(h.id).is_some()) {
            Some(Hit { id, .. }) => id,
            None => host
                .selection_addressee(ctx.def_id)
                .or_else(|| sole_take(host, ctx.def_id))?,
        };
        let mut out = Vec::new();
        match tag {
            None => {
                let frames = host.buffer_frames(ctx.def_id, id)?;
                super::nav::set_selection(host, &mut out, ctx.def_id, id, 0.0, frames as f64, None);
                // a selection made whole at once, as one let go is
                super::nav::let_go_selection(host, &mut out, ctx.def_id, id);
            }
            Some(tag) => {
                let key = host.timeline_key(id)?;
                let state = host.timelines().state(key)?;
                let (start, len) = state.selection()?;
                if len <= 0.0 {
                    return None;
                }
                emit(
                    host,
                    &mut out,
                    ctx.def_id,
                    id,
                    vec![
                        OscType::String(tag.into()),
                        frames_arg(start),
                        frames_arg(len),
                    ],
                );
            }
        }
        Some(out)
    }

    /// **Plays the contents under the cursor, or stops what is playing** -- the
    /// editor's monitor, on the space bar.
    ///
    /// Addressed by the pointer for the same reason a copy is: a window may
    /// hold several takes, and what the hand is over is the one it means. It is
    /// the host's own action and not an intent -- sounding a take changes
    /// nothing, so there is nobody to report it to (a host driven by a script
    /// plays through that script's own transport).
    ///
    /// Returns `None` when there is nothing under the cursor to play, so the
    /// key falls through to whatever else the window does with it.
    ///
    /// **Where it starts and whether it repeats are read off the view**, not
    /// asked for: a selection plays as a loop over exactly the span it covers,
    /// and with no selection the take plays from the position cursor. The transport is
    /// what carries both -- a locate and a loop span -- so nothing here computes
    /// a time or keeps one in step.
    pub fn play_key(
        &self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
    ) -> Option<Vec<GestureEffect>> {
        // **Space is play/stop, and a stop goes back to the position cursor.**
        // A monitor already sounding is stopped and the transport is located
        // at the mark the reader put down -- not left wherever the pass ended
        // -- so the next press plays from the same place, as a multitrack's
        // does.
        //
        // The one thing still addressed by the pointer is *which* take to load:
        // space over a take the monitor is not holding plays that one instead,
        // so a window of several takes is driven by pointing at them. Over
        // nothing at all it is the transport that is meant, and there is one.
        // **A window whose owner plays it is the owner's**: an application
        // plays its take through its own playback, so the key is the window's
        // verb and the monitor stays out.
        if host.window_plays(ctx.def_id) {
            return None;
        }
        let over = hit(host, ctx, cx, cy).map(|Hit { id, .. }| id);
        if let Some(loaded) = host.monitor()
            && over.is_none_or(|id| host.monitor_holds(id))
        {
            let mark =
                position_cursor(host, loaded.widget).unwrap_or(start_of(host, loaded.widget).0);
            host.stop_playback();
            host.locate(mark);
            return Some(vec![GestureEffect::Redraw(ctx.def_id)]);
        }
        // **With no pointer, the window's one take.** A window that holds a
        // single view of samples means that one whether or not the pointer
        // has been over it -- the first press after a window opens has no
        // pointer at all, since it is unknown until it moves. A window of
        // several views (a multitrack, its ruler, its take panes) is still
        // addressed by pointing, and over nothing it is the window's own verb.
        let id = over.or_else(|| sole_take(host, ctx.def_id))?;
        let (from, span) = start_of(host, id);
        let frames = host.monitor_frames(ctx.def_id, id)?;
        // **Where it starts and how it ends are the crate's rule**, the one an
        // audio editor's application reads too: a selection plays its span, no
        // selection plays from the position cursor, and the loop switch (`L`)
        // decides whether it repeats or stops and goes back to the cursor.
        let (start, pass) = space(
            host.monitor_loops(),
            span,
            // a view no cursor was placed on goes back to where it started
            position_cursor(host, id).unwrap_or(from),
            Some(frames),
        );
        host.play_buffer(ctx.def_id, id, start, pass)
            .then(|| vec![GestureEffect::Redraw(ctx.def_id)])
    }

    /// **`L` switches the loop**, and the status bar says which way it went --
    /// the one place the state is shown, since the applications have no
    /// transport row. A take the monitor is playing follows it at once, as a
    /// pass read off the view the way the space bar reads one; the window's
    /// owner is told beside it (`Host::loop_verb`), by the front.
    pub fn loop_key(&self, host: &mut Host, ctx: &GestureCtx) -> Vec<GestureEffect> {
        // **the switch flips from where this window has it**: a window whose
        // owner reads its own loop flips that, never the last window's -- a
        // press that set the host's switch to what the window already had
        // did nothing, and the next one worked
        let own = host.window_loops(ctx.def_id);
        host.set_monitor_loop(own);
        let looping = host.toggle_monitor_loop();
        if let Some(loaded) = host.monitor()
            && loaded.rolling
            && let Some(frames) = host.monitor_frames(ctx.def_id, loaded.widget)
        {
            let (from, span) = start_of(host, loaded.widget);
            let (_, pass) = space(
                looping,
                span,
                position_cursor(host, loaded.widget).unwrap_or(from),
                Some(frames),
            );
            host.repass_monitor(pass);
        }
        host.say(
            ctx.def_id,
            crate::host::status::Line {
                kind: crate::host::status::Kind::Did,
                widget: None,
                verb: "loop".into(),
                text: if looping { "loop on" } else { "loop off" }.into(),
            },
        );
        vec![GestureEffect::Redraw(ctx.def_id)]
    }

    /// **Home and End: the position cursor to the start or the end of what
    /// is under the pointer** -- the samples of a take, the notes of a roll,
    /// the regions of a multitrack -- the same placing a click on the ruler
    /// makes, so the owner is told where the mark went and a play that follows
    /// starts there.
    ///
    /// Over anything that is on no axis it is the window's one take, or else
    /// its first view on an axis, and `None` when there is neither, so the key
    /// falls through to whatever else the window does with it.
    pub fn ends_key(
        &self,
        host: &mut Host,
        ctx: &GestureCtx,
        to_end: bool,
        cx: f64,
        cy: f64,
    ) -> Option<Vec<GestureEffect>> {
        let (id, end) = Self::addressed(host, ctx, cx, cy)?;
        let pos = if to_end { end } else { 0.0 };
        let mut out = Vec::new();
        super::nav::locate_at(host, &mut out, ctx, id, pos);
        super::nav::show_place(host, &mut out, ctx.def_id, id, pos);
        Some(out)
    }

    /// **The view a key over the time axis is for, and where what it shows
    /// ends**: see [`Self::ends_key`].
    pub(super) fn addressed(host: &Host, ctx: &GestureCtx, cx: f64, cy: f64) -> Option<(i32, f64)> {
        // Over something that draws no samples -- a meter beside the take --
        // the key still means the window's one take.
        let take = hit(host, ctx, cx, cy)
            .map(|Hit { id, .. }| id)
            .filter(|id| host.buffer_frames(ctx.def_id, *id).is_some())
            .or_else(|| sole_take(host, ctx.def_id));
        Some(match take {
            Some(id) => {
                let frames = host.buffer_frames(ctx.def_id, id)?;
                // **The end is past the last frame**, where the take has
                // played out -- as the start is before the first, which is
                // played too -- so a paste there goes after all of it.
                (id, frames as f64)
            }
            // **A view with no samples of its own** -- a roll, a multitrack --
            // goes to where its contents end: the last note's, the last
            // region's. The view under the pointer, or the window's first on
            // an axis when the pointer is over neither.
            None => {
                let id = hit(host, ctx, cx, cy)
                    .map(|Hit { id, .. }| id)
                    .filter(|id| host.timeline_key(*id).is_some())
                    .or_else(|| {
                        timeline_ids(host.window_def(ctx.def_id)?)
                            .into_iter()
                            .next()
                    })?;
                (id, host.timeline_content(host.timeline_key(id)?) as f64)
            }
        })
    }

    /// **Copy, cut and paste over the selection**, addressed to the view under
    /// the cursor -- the window's own verbs, reached only when nothing focused
    /// and nothing under the cursor performed them first (a field's Ctrl+C is
    /// still the field's).
    ///
    /// The three verbs split exactly where the host's authority does. A **copy**
    /// is a read, and the host may honestly do it: it takes the selected span
    /// out of the contents it has *mapped* and puts it on the clipboard. A
    /// source it cannot read -- a mapped pyramid is an overview, a live view has
    /// no addressable past -- **declines, visibly**, because putting silence on
    /// the clipboard is the one answer worse than saying no. A **cut** and a
    /// **paste** change data, which the host does not own, so they leave as
    /// intents and the owner answers with what the document now is.
    ///
    /// A paste carries the clipboard **with** it (`"paste" position kind json
    /// [blob...]`), rather than the owner keeping a clipboard of its own: the
    /// clipboard is the host's precisely so that a block copied in one window
    /// pastes in another, against a different owner or none.
    pub fn clipboard_key(
        &self,
        host: &mut Host,
        ctx: &GestureCtx,
        verb: ClipVerb,
        cx: f64,
        cy: f64,
        clip: &mut Clip,
    ) -> Option<Vec<GestureEffect>> {
        // The pointer names the addressee whenever it is over a view; when it
        // is over the window's margin -- or off the window, which is where a
        // sweep to the first or last sample leaves it -- the window's most
        // recent selection does (`Host::selection_addressee`).
        let id = match hit(host, ctx, cx, cy).filter(|h| host.timeline_key(h.id).is_some()) {
            // a view on the axis that holds no samples (its ruler, its pane)
            // names the one that does, as a selection put on it would
            Some(Hit { id, .. }) if matches!(verb, ClipVerb::Copy | ClipVerb::Cut) => {
                host.holding_samples(ctx.def_id, id)
            }
            Some(Hit { id, .. }) => id,
            None if matches!(verb, ClipVerb::Paste | ClipVerb::Mix) => host
                .paste_addressee(ctx.def_id)
                .or_else(|| sole_take(host, ctx.def_id))?,
            None => host.selection_addressee(ctx.def_id)?,
        };
        let key = host.timeline_key(id)?;
        let state = host.timelines().state(key)?;
        let (start, len) = state.selection().unzip();
        // **Where a paste lands is the position cursor, span or no span**:
        // the line a click puts down, never the start of a selection swept
        // elsewhere. With no cursor placed, a click's selection of zero length
        // still names where the reader is; `selection()`, which answers spans
        // only, does not, and a paste read that way landed at frame 0.
        let cursor = state.cursor().unwrap_or(state.sel_start).max(0.0);
        let mut out = Vec::new();
        match verb {
            ClipVerb::Copy => {
                let (start, len) = (start?, len?);
                copy_selection(host, ctx, id, start, len, clip, &mut out, "copy")?;
            }
            // **A cut is a copy and a removal**, and the copy half is the
            // host's to make, as a copy is: the block goes on the clipboard
            // first, and only a cut whose block is on it asks the owner to take
            // the span out. One the host cannot read declines, like a copy --
            // taking something out that nothing holds any more would be the
            // one cut worse than none.
            ClipVerb::Cut => {
                let (start, len) = (start?, len?);
                if element_owner_copies(host, ctx, id) {
                    emit(
                        host,
                        &mut out,
                        ctx.def_id,
                        id,
                        vec![
                            OscType::String("cut".into()),
                            frames_arg(start),
                            frames_arg(len),
                        ],
                    );
                    out.push(GestureEffect::Redraw(ctx.def_id));
                    return Some(out);
                }
                if !copy_selection(host, ctx, id, start, len, clip, &mut out, "cut")? {
                    out.push(GestureEffect::Redraw(ctx.def_id));
                    return Some(out);
                }
                emit(
                    host,
                    &mut out,
                    ctx.def_id,
                    id,
                    vec![
                        OscType::String("cut".into()),
                        frames_arg(start),
                        frames_arg(len),
                    ],
                );
            }
            ClipVerb::Paste | ClipVerb::Mix => {
                let tag = if verb == ClipVerb::Mix {
                    "mix"
                } else {
                    "paste"
                };
                let doc = clip.doc()?;
                if !clip.is_whole() {
                    // A header whose payload did not travel: declining is the
                    // whole reason `blobs()` is on the clipboard at all.
                    emit(
                        host,
                        &mut out,
                        ctx.def_id,
                        id,
                        refusal(tag, "the clipboard's payload did not travel with it"),
                    );
                    return Some(out);
                }
                let mut args = vec![
                    OscType::String(tag.into()),
                    // Where: the position cursor. A paste has no pointer of
                    // its own, and the cursor is where the reader put it.
                    OscType::Double(cursor),
                    OscType::String(doc.kind().into()),
                    OscType::String(doc.to_json()),
                ];
                for i in 0..doc.blobs() {
                    if let Some(bytes) = clip.blob_bytes(i) {
                        args.push(OscType::Blob(bytes));
                    }
                }
                emit(host, &mut out, ctx.def_id, id, args);
            }
        }
        out.push(GestureEffect::Redraw(ctx.def_id));
        Some(out)
    }

    /// `R` over a window: reset every navigable view's axes -- a timeline's
    /// navigation (the whole group, linked members in other windows too) and
    /// its vertical window, and a navigable spectrum's frequency window. The
    /// views are found by walking the window's tree, so no front slot list is
    /// needed.
    /// **Every view with a time selection zoomed to it**: its group's
    /// window made the selection, and reported as a pan's is. A window with
    /// none says so.
    fn view_selections(&mut self, host: &mut Host, ctx: &GestureCtx) -> Vec<GestureEffect> {
        let mut out = Vec::new();
        let def_id = ctx.def_id;
        let ids = host
            .window_def(def_id)
            .map(timeline_ids)
            .unwrap_or_default();
        let mut zoomed = false;
        for id in ids {
            let Some((start, len)) = host
                .timeline_key(id)
                .and_then(|key| host.timelines().state(key))
                .filter(|state| state.sel_len > 0.0)
                .map(|state| (state.sel_start, state.sel_len))
            else {
                continue;
            };
            let roots = host.set_timeline_view(id, Some(start), Some(len));
            redraw_all(&mut out, &roots);
            emit_view(host, &mut out, def_id, id);
            zoomed = true;
        }
        if !zoomed {
            host.say(
                def_id,
                Line::of_reason(None, "no time is selected to zoom to"),
            );
        }
        out.push(GestureEffect::Redraw(def_id));
        out
    }

    pub fn reset_timelines(&mut self, host: &mut Host, ctx: &GestureCtx) -> Vec<GestureEffect> {
        let mut out = Vec::new();
        let def_id = ctx.def_id;
        let ids = host
            .window_def(def_id)
            .map(timeline_ids)
            .unwrap_or_default();
        for id in ids {
            // The whole group resets (linked members in other windows too).
            let roots = host.reset_timeline(id);
            redraw_all(&mut out, &roots);
            emit_view(host, &mut out, def_id, id);
            // The reset also restores the vertical (and reports it): all of
            // it, or what shows the contents where the element says which.
            let (start, len) = host
                .widget_kind(def_id, id)
                .and_then(crate::host::widget::WidgetKind::as_element)
                .and_then(|element| element.fitted_y())
                .unwrap_or((0.0, 1.0));
            set_y_view(host, &mut out, def_id, id, start, len);
        }
        // **and a view's stacked rows fit the height it is drawn in**: the
        // vertical of a multitrack is its tracks, not an amplitude
        if let Some(tree) = host.window_def_mut(def_id) {
            tree.walk_mut(&mut |widget| {
                if let crate::host::widget::WidgetKind::Custom(element) = &mut widget.kind {
                    element.fit_rows();
                }
            });
        }
        self.clear_of_the_bar(host, ctx, &mut out);
        // A spectrum is in no group, so its frequency window resets on its own
        // -- the same key, since to a reader it is the same "show me all of it".
        let spectra = host
            .window_def(def_id)
            .map(freq_nav_ids)
            .unwrap_or_default();
        for id in spectra {
            set_x_view(host, &mut out, def_id, id, 0.0, 1.0, ctx.sample_rate);
            set_y_view(host, &mut out, def_id, id, 0.0, 1.0);
        }
        out.push(GestureEffect::Redraw(def_id));
        out
    }
}

impl Gestures {
    /// **The last box of a multitrack shown whole stands clear of the bar**
    /// at its right edge, which a press reaches first: the axis goes on past
    /// its contents, so as much of it is shown as the bar covers. A take ends
    /// at its last sample, and keeps its whole width.
    fn clear_of_the_bar(&self, host: &mut Host, ctx: &GestureCtx, out: &mut Vec<GestureEffect>) {
        let Some(placed) = host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h) else {
            return;
        };
        let covered: Vec<(i32, f64)> = placed
            .iter()
            .filter(|p| p.widget.kind.unbounded_axis())
            .filter_map(|p| {
                let bar = crate::host::chrome::bars(&placed, p, &p.metrics).pop()?;
                let axis = f64::from(bar.area.w - p.indent);
                let thick = f64::from(bar.bar.track.w);
                (axis > 2.0 * thick).then(|| (p.widget.id.unwrap_or(0), axis / (axis - thick)))
            })
            .collect();
        for (id, more) in covered {
            let Some((nav, _)) = host.timeline_nav(id) else {
                continue;
            };
            let roots = host.set_timeline_view(id, Some(nav.start), Some(nav.len * more));
            redraw_all(out, &roots);
            emit_view(host, out, ctx.def_id, id);
        }
    }
}

/// **How many notches of the wheel a zoom's verb is**: a step seen at once,
/// about twice as close in time.
const ZOOM_NOTCHES: f64 = 4.0;

/// **Every navigable view `notches` closer in time**, one zoom a group: about
/// the position cursor where the view shows it, which is where the work is,
/// and about its middle otherwise. One that follows the playing cursor keeps
/// it where it stands, as under the wheel.
fn zoom_time(host: &mut Host, ctx: &GestureCtx, notches: f64) -> Vec<GestureEffect> {
    let mut out = Vec::new();
    let mut done = Vec::new();
    let ids = host.window_def(ctx.def_id).map(timeline_ids);
    for id in ids.unwrap_or_default() {
        let Some(key) = host.timeline_key(id).filter(|key| !done.contains(key)) else {
            continue;
        };
        done.push(key);
        let anchor = host
            .timelines()
            .state(key)
            .map(|state| (state.cursor - state.nav.start) / state.nav.len.max(1.0))
            .filter(|at| (0.0..=1.0).contains(at))
            .unwrap_or(0.5);
        zoom_group(host, &mut out, ctx.def_id, id, wheel_zoom(notches), anchor);
    }
    out
}

/// **Every view's vertical `notches` closer**: the rows of one that stacks
/// them taller ([`Element::zoom_rows`]), and the window over the range of any
/// other about what it is worked on at ([`Element::zoom_about`]). Of a pane's
/// bodies, the one that rules its vertical.
///
/// [`Element::zoom_about`]: crate::host::widget::Element::zoom_about
/// [`Element::zoom_rows`]: crate::host::widget::Element::zoom_rows
fn zoom_height(host: &mut Host, ctx: &GestureCtx, notches: f64) -> Vec<GestureEffect> {
    /// The views under `widget` with a vertical of their own.
    fn views(widget: &crate::host::widget::Widget, out: &mut Vec<i32>) {
        let pane = matches!(widget.kind, crate::host::widget::WidgetKind::Pane { .. });
        if widget.is_timeline() && widget.kind.as_element().is_some() {
            out.extend(widget.id);
        }
        for (i, child) in widget.children.iter().enumerate() {
            if !pane || crate::host::layers::child_rules_y(widget, i) {
                views(child, out);
            }
        }
    }
    let mut out = Vec::new();
    let def_id = ctx.def_id;
    let mut ids = Vec::new();
    if let Some(tree) = host.window_def(def_id) {
        views(tree, &mut ids);
    }
    let m = *host.metrics_for(def_id);
    for id in ids {
        let Some(el) = host
            .window_def_mut(def_id)
            .and_then(|tree| tree.find_mut(id))
            .and_then(|w| w.kind.as_element_mut())
        else {
            continue;
        };
        if !el.zoom_rows(crate::host::scroll::ROW_ZOOM.powf(notches as f32), &m) {
            let about = el.zoom_about();
            zoom_timeline_y(host, &mut out, def_id, id, wheel_zoom(notches), about);
        }
    }
    out.push(GestureEffect::Redraw(def_id));
    out
}

/// Which of the clipboard verbs a key asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipVerb {
    Copy,
    Cut,
    Paste,
    /// A paste that **adds** the block onto what is there rather than putting
    /// it in -- the same payload, answered by the owner as a mix.
    Mix,
}

/// **The selected span onto the clipboard**, or the refusal said to the owner
/// under `verb` when the host cannot read it. Answers whether it copied.
#[allow(clippy::too_many_arguments)] // the gesture's own context, spelled out
fn copy_selection(
    host: &mut Host,
    ctx: &GestureCtx,
    id: i32,
    start: f64,
    len: f64,
    clip: &mut Clip,
    out: &mut Vec<GestureEffect>,
    verb: &str,
) -> Option<bool> {
    let offset = host.widget_kind(ctx.def_id, id)?.editor()?.offset;
    // The selection is in **timeline** samples and an element reads its own
    // frames: a clip placed late holds sample 0 at its offset, which is the
    // one conversion between the axis and the contents on it.
    let from = (start - offset).max(0.0) as u64;
    // **An owner that copies is asked to**, whatever the host could read:
    // it copies the span where its samples are (on the server, for a take)
    // and puts the copy's name on the clipboard (`/gui_clipboard`), so a cut
    // of minutes sends no samples across the wire.
    if element_owner_copies(host, ctx, id) {
        emit(
            host,
            out,
            ctx.def_id,
            id,
            vec![
                OscType::String("copy".into()),
                frames_arg(start),
                frames_arg(len),
            ],
        );
        return Some(true);
    }
    // a list's samples are in its files, read a stretch at a time
    let rate = ctx.sample_rate;
    let list = (host.widget_kind(ctx.def_id, id))
        .and_then(|w| w.as_element()?.samples()?.list_to_copy(rate));
    if let Some((list, rate)) = list {
        return Some(match host.copy_from_list(&list, (from, len as u64), rate) {
            Ok(()) => true,
            Err(why) => {
                emit(host, out, ctx.def_id, id, refusal(verb, &why));
                false
            }
        });
    }
    match element_block(host, ctx, id, from, len as u64) {
        Some(block) => {
            clip.put_samples(block.samples.into(), block.channels, block.sample_rate);
            Some(true)
        }
        // Said out loud, in the one direction the host has: the owner learns
        // the reader could not read, which is what a refusal is for.
        None => {
            emit(
                host,
                out,
                ctx.def_id,
                id,
                refusal(verb, "this source has no samples the host can read"),
            );
            Some(false)
        }
    }
}

/// Whether widget `id`'s owner copies what the host cannot read.
fn element_owner_copies(host: &mut Host, ctx: &GestureCtx, id: i32) -> bool {
    host.widget_kind(ctx.def_id, id)
        .and_then(|w| w.as_element())
        .and_then(|e| e.samples())
        .is_some_and(|s| s.owner_copies())
}

/// The contents behind widget `id` over `frames` of its own frames from
/// `start` -- the element's own answer ([`crate::host::widget::element::Samples::sample_block`]), since only
/// it knows what it holds and whether it may be read.
fn element_block(
    host: &mut Host,
    ctx: &GestureCtx,
    id: i32,
    start: u64,
    frames: u64,
) -> Option<SampleBlock> {
    host.widget_kind(ctx.def_id, id)?
        .as_element()?
        .samples()?
        .sample_block(start, frames, ctx.sample_rate)
}

/// The window's **only** timeline view, when there is exactly one and it
/// draws samples -- what a key with no pointer is addressed to.
pub(crate) fn sole_take(host: &Host, def_id: i32) -> Option<i32> {
    // **The views that hold samples themselves**, not every member of the
    // axis: a pane answers for its take's samples, and a curve drawn over the
    // take is on the axis too, so counting members found three where there is
    // one take.
    let tree = host.window_def(def_id)?;
    let takes: Vec<i32> = timeline_ids(tree)
        .into_iter()
        .filter(|id| tree.find(*id).is_some_and(|w| w.kind.holds_samples()))
        .collect();
    match takes.as_slice() {
        [id] => Some(*id),
        _ => None,
    }
}

/// The position cursor of view `id`, when one is placed.
fn position_cursor(host: &Host, id: i32) -> Option<u64> {
    let key = host.timeline_key(id)?;
    let cursor = host.timelines().state(key)?.cursor()?;
    Some(cursor.max(0.0) as u64)
}

/// **Where a play over view `id` starts, and the span it loops** -- read off
/// the view, never asked for. A selection plays as a loop over exactly the
/// span it covers, from its start; with none it plays from the position
/// cursor, and from frame 0 where no cursor has been placed.
fn start_of(host: &Host, id: i32) -> (u64, Option<(u64, u64)>) {
    let state = host
        .timeline_key(id)
        .and_then(|key| host.timelines().state(key));
    let span = state
        .and_then(|s| s.selection())
        .map(|(from, len)| (from.max(0.0) as u64, (from + len).max(0.0) as u64));
    let start = match span {
        Some((from, _)) => from,
        None => state.and_then(|s| s.cursor()).unwrap_or(0.0).max(0.0) as u64,
    };
    (start, span)
}

/// Runs `f` with the host's clipboard taken off it for the length of the call
/// and put back after -- an element edits while it borrows the host, and it
/// is handed the clipboard beside it.
pub(super) fn with_clipboard<R>(host: &mut Host, f: impl FnOnce(&mut Host, &mut Clip) -> R) -> R {
    let mut clip = std::mem::take(&mut host.clipboard);
    let out = f(host, &mut clip);
    host.clipboard = clip;
    out
}

/// **Writes what a walk of a window's own order handed back**: a widget that
/// writes the target shows the value and delivers it -- its binding, or the
/// event a hand would have sent -- recording nothing; the other views of the
/// target follow it, as they do a hand's.
fn walk_writes(
    host: &mut Host,
    def_id: i32,
    writes: Vec<crate::host::panel::Write>,
) -> Vec<GestureEffect> {
    let mut out = Vec::new();
    for write in writes {
        let mut effects = Vec::new();
        if let Some(prop) = host.read_back_prop(write.writer, &write.value) {
            host.set_props(write.writer, vec![prop], &mut effects);
        }
        super::effects::redraws(&mut out, effects);
        super::effects::route(host, &mut out, def_id, write.writer, write.value);
    }
    out.push(GestureEffect::Redraw(def_id));
    out
}

/// Whether the element focused in this window `says` a key is its own: Tab
/// ([`Element::takes_tab`](crate::host::widget::Element::takes_tab)) or Escape
/// ([`Element::takes_escape`](crate::host::widget::Element::takes_escape)).
fn focused_is(
    host: &Host,
    ctx: &GestureCtx,
    says: impl Fn(&dyn crate::host::widget::Element) -> bool,
) -> bool {
    let Some((fdef, id)) = host.focused() else {
        return false;
    };
    fdef == ctx.def_id
        && matches!(
            host.widget_kind(ctx.def_id, id),
            Some(crate::host::widget::WidgetKind::Custom(el)) if says(el.as_ref())
        )
}

/// **The default button of the dialog up in the window, pressed** -- what a
/// click on it does -- when the focus is inside that dialog.
fn press_default(host: &mut Host, ctx: &GestureCtx, out: &mut Vec<GestureEffect>) {
    if host.focused_in_dialog(ctx.def_id).is_none() {
        return;
    }
    let Some(button) = host
        .dialog(ctx.def_id)
        .and_then(crate::host::widget::Widget::default_button)
    else {
        return;
    };
    press_button(host, ctx, button, out);
}

/// **The button of the dialog up in the window that `key` is the chord of,
/// pressed**: `true` when there was one.
fn press_chord(
    host: &mut Host,
    ctx: &GestureCtx,
    key: &Key,
    mods: Mods,
    out: &mut Vec<GestureEffect>,
) -> bool {
    let chord = super::super::keymap::Chord::of(key, mods);
    let Some(button) = host.dialog(ctx.def_id).and_then(|d| d.chord_button(&chord)) else {
        return false;
    };
    press_button(host, ctx, button, out);
    true
}

/// Button `button` of the window pressed, as a click on it is.
fn press_button(host: &mut Host, ctx: &GestureCtx, button: i32, out: &mut Vec<GestureEffect>) {
    let Some(at) = host
        .layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h)
        .and_then(|placed| {
            let p = placed.iter().find(|p| p.widget.id == Some(button))?;
            Some(element::At::widget(button, p.rect, p.scale, p.indent))
        })
    else {
        return;
    };
    if let Some(events) = element::with(host, ctx, at, |el, placed| el.activate(placed)).flatten() {
        element::report(host, out, ctx, button, events);
    }
}

/// **A verb with nothing held for it to act on, once every element it was
/// offered to left it**: said with the reason its reading gives, as any other
/// that cannot be taken is. Passed on, the bar said it as done and nobody did
/// it.
fn nothing_held(
    host: &mut Host,
    ctx: &GestureCtx,
    name: &str,
    clipboard: &Clip,
) -> Option<Vec<GestureEffect>> {
    let state = host.action_state(ctx.def_id, name, clipboard)?;
    if state.enabled || !state.unselected {
        return None;
    }
    let why = state.reason.unwrap_or_default();
    host.refuse_verb(ctx.def_id, name, &why);
    Some(vec![GestureEffect::Redraw(ctx.def_id)])
}
