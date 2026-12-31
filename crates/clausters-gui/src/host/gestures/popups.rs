//! The gestures of the **popup layer**: what a press, a pointer motion, the
//! wheel and a key do while something is open over the window, and how a menu
//! is opened in the first place.
//!
//! A popup is modal, so this phase runs **before** the tree in every one of
//! them: an open list takes the press (a row picks, anywhere else closes), the
//! wheel (it scrolls), the walking keys, and the pointer's motion (which is
//! what lights the row under it and opens a submenu). Before the popup layer
//! existed only the press was routed, to an element that held its own list --
//! so the wheel reached whatever lay under an open list, no key closed it and
//! a static window never repainted the row under the pointer.
//!
//! It is also where a **menu** is opened, since a menu has no element: a title
//! of the window's bar, a button that carries a `menu`, and the request for a
//! context menu -- the secondary button, or a press held still.

use clausters_core::wire::osc::OscType;

use super::super::Host;
use super::super::header;
use super::super::menu::{self, Entry, EntryKind};
use super::super::menubar::{self, Title};
use super::super::popup::{self, Anchor, Keyed, Owner, Stack, Walk};
use super::super::recent;
use super::super::status::{self, SHOW};
use super::super::widget::element::{Key, KeyInput, Mods};
use super::effects::emit;
use super::{GestureCtx, GestureEffect, Gestures, element};
use clausters_gui_draw::rect::Rect;

/// The tag a picked entry is reported under: `/gui_event <owner> "menu" <verb>`
/// and, for an entry that holds a state, the new state after it.
pub const MENU: &str = "menu";

/// The walking key a host key is, or `None` for one a list does not answer.
fn walk(key: &Key) -> Option<Walk> {
    Some(match key {
        Key::Up => Walk::Up,
        Key::Down => Walk::Down,
        Key::Left => Walk::Left,
        Key::Right => Walk::Right,
        Key::Home => Walk::Home,
        Key::End => Walk::End,
        Key::Enter | Key::Char(' ') => Walk::Enter,
        Key::Escape => Walk::Escape,
        _ => return None,
    })
}

/// The placement of widget `id` in this window, as an address the machine can
/// hand an element.
pub(super) fn at_widget(host: &Host, ctx: &GestureCtx, id: i32) -> Option<element::At> {
    host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h)?
        .iter()
        .find(|p| p.widget.id == Some(id))
        .map(|p| element::At::widget(id, p.rect, p.scale, p.indent))
}

/// The menu bar's titles as they stand in this window.
fn bar_titles(host: &Host, ctx: &GestureCtx) -> Vec<(Title, Rect)> {
    let Some(tree) = host.window_def(ctx.def_id) else {
        return Vec::new();
    };
    let (Some(entries), Some(band)) = (
        menubar::entries(tree),
        host.menu_bar_rect(ctx.def_id, ctx.fb_w, ctx.fb_h),
    ) else {
        return Vec::new();
    };
    menubar::titles(entries, band, host.metrics_for(ctx.def_id))
}

/// Opens the list of bar title `title` -- or, for a title that is a plain
/// entry, picks it. `walked` puts the hover on the first row, which is what a
/// list opened from the keyboard wants.
fn open_title(
    host: &mut Host,
    ctx: &GestureCtx,
    out: &mut Vec<GestureEffect>,
    title: Title,
    rect: Rect,
    walked: bool,
) {
    // A list shows its actions as they read when it opens: a paste against
    // whatever another program copied since.
    host.clipboard.refresh();
    let Some(sent) = host
        .window_def(ctx.def_id)
        .and_then(menubar::entries)
        .map(<[Entry]>::to_vec)
    else {
        return;
    };
    let owner = menubar::owner_of(host.window_def(ctx.def_id), ctx.def_id);
    let mut entries = sent.clone();
    host.action_entries(owner, &mut entries);
    if !menubar::live(&entries, title) {
        return;
    }
    match menubar::list(&sent, title) {
        Some(list) => {
            let size = popup::list_size(host.metrics_for(ctx.def_id));
            let stack = Stack::new(Owner::Bar(title), list, Anchor::Below(rect), size);
            let mut stack = host.asking(owner, stack);
            if walked {
                stack.key(Walk::Down);
            }
            let others = host.open_popup(ctx.def_id, stack);
            out.extend(others.into_iter().map(GestureEffect::Redraw));
        }
        // A title with no list of its own is an entry like any other.
        None => {
            host.close_popup(ctx.def_id);
            report_pick(
                host,
                ctx,
                out,
                Owner::Bar(title),
                &menubar::path(title, &[]),
            );
        }
    }
    out.push(GestureEffect::Redraw(ctx.def_id));
}

/// Whether bar title `title` opens a list of its own, as against being a plain
/// entry a press picks.
fn has_list(host: &Host, ctx: &GestureCtx, title: Title) -> bool {
    host.window_def(ctx.def_id)
        .and_then(menubar::entries)
        .is_some_and(|entries| menubar::list(entries, title).is_some())
}

/// **Reports a pick in a menu**: writes the state the entry holds into the
/// tree it came from, and emits `"menu" <verb> [<state>]` from the widget that
/// carries the menu -- the window itself, for its bar.
fn report_pick(
    host: &mut Host,
    ctx: &GestureCtx,
    out: &mut Vec<GestureEffect>,
    owner: Owner,
    path: &[usize],
) {
    let mut def_id = ctx.def_id;
    if let Owner::Bar(_) = owner {
        // a bar showing another window's menu: the pick is that window's,
        // its state flipped in its own menu (which the bar then shows)
        def_id = menubar::owner_of(host.window_def(def_id), def_id);
    }
    report_in(host, ctx, out, def_id, owner, path);
}

/// [`report_pick`] in the menu of window `def_id`, whose entry `path` names.
fn report_in(
    host: &mut Host,
    ctx: &GestureCtx,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    owner: Owner,
    path: &[usize],
) {
    let Some(tree) = host.window_def_mut(def_id) else {
        return;
    };
    let (widget_id, picked) = match owner {
        Owner::Bar(_) => (def_id, tree.menu.as_mut().and_then(|m| menu::pick(m, path))),
        Owner::Button(id) => (
            id,
            tree.find_mut(id)
                .and_then(|w| w.menu.as_mut())
                .and_then(|m| menu::pick(m, path)),
        ),
        Owner::Context(id) => (
            id,
            tree.find_mut(id)
                .and_then(|w| w.context.as_mut())
                .and_then(|m| menu::pick(m, path)),
        ),
        Owner::Element(_)
        | Owner::Edit(_)
        | Owner::Own(_)
        | Owner::Ruler { .. }
        | Owner::Keys
        | Owner::Dock
        | Owner::Panel { .. }
        | Owner::Status
        | Owner::Server
        | Owner::StatusSections => return,
    };
    let Some(picked) = picked else {
        return;
    };
    let mut args = vec![OscType::String(MENU.into()), OscType::String(picked.verb)];
    if let Some(state) = picked.state {
        args.push(OscType::Int(i32::from(state)));
    }
    if def_id != ctx.def_id
        && let Some(bar) = host.menu_changed(def_id)
    {
        out.push(GestureEffect::Redraw(bar));
    }
    emit(host, out, def_id, widget_id, args);
}

/// **A key bound to a verb the window's bar names is that entry's pick**: it
/// reports exactly what a pick would, a check flipping included. `Some(true)`
/// when it picked, `Some(false)` for an entry that cannot be picked (the key
/// then does nothing, as a disabled entry does), and `None` when the bar names
/// no such verb.
pub(super) fn pick_verb(
    host: &mut Host,
    ctx: &GestureCtx,
    out: &mut Vec<GestureEffect>,
    verb: &str,
) -> Option<bool> {
    let entries = host.window_def(ctx.def_id).and_then(menubar::own_entries)?;
    let (path, live) = menu::find_verb(entries, verb)?;
    if live {
        // the path is in the window's own menu, so the pick is reported from
        // the window itself, even while its bar shows another window's menu
        // (where the same path names another entry)
        let owner = Owner::Bar(Title::Entry(path[0]));
        report_in(host, ctx, out, ctx.def_id, owner, &path);
        out.push(GestureEffect::Redraw(ctx.def_id));
    }
    Some(live)
}

/// A row was picked: the stack closes and whoever owns it answers -- the
/// element that opened the list, or the host for a menu.
fn pick(host: &mut Host, ctx: &GestureCtx, out: &mut Vec<GestureEffect>, path: Vec<usize>) {
    let Some(owner) = host.popup(ctx.def_id).map(|s| s.owner.clone()) else {
        return;
    };
    // The verb, read before the list closes: an edit menu's pick is performed
    // by its name.
    let entry_at = |path: &[usize]| {
        let (last, parents) = path.split_last()?;
        let entries = &host.popup(ctx.def_id)?.levels[0].entries;
        menu::list_at(entries, parents)?.get(*last).cloned()
    };
    let picked = entry_at(&path);
    // An entry of a list inside the list is said after what opened it: a
    // group's name alone does not say what was done with it.
    let label = (1..=path.len())
        .filter_map(|n| entry_at(&path[..n]))
        .map(|entry| entry.label.trim_end_matches("...").to_string())
        .collect::<Vec<_>>()
        .join(": ");
    let verb = picked.as_ref().and_then(|e| e.verb.clone());
    host.close_popup(ctx.def_id);
    out.push(GestureEffect::Redraw(ctx.def_id));
    // **What was used recently is the host's**: a file of an Open Recent is
    // reported with its path to the window's owner, which opens it as its
    // Open would, and the clear is the host's own
    match picked.map(|e| e.kind) {
        Some(EntryKind::RecentFile(file)) => {
            // a project is used as the host goes to it
            let verb = verb.unwrap_or_else(|| recent::OPEN.to_string());
            if verb == recent::OPEN {
                host.used(&file, false);
            }
            let window = menubar::owner_of(host.window_def(ctx.def_id), ctx.def_id);
            let args = vec![
                OscType::String(MENU.into()),
                OscType::String(verb),
                OscType::String(file),
            ];
            emit(host, out, window, window, args);
            return;
        }
        // **one value of a verb's** goes to the window's owner with it
        Some(EntryKind::Value { value, .. }) => {
            let window = menubar::owner_of(host.window_def(ctx.def_id), ctx.def_id);
            let args = [MENU.to_string(), verb.unwrap_or_default(), value];
            emit(host, out, window, window, args.map(OscType::String).into());
            return;
        }
        Some(EntryKind::ClearRecent(listed)) => {
            if let Ok(mut held) = host.recent.lock() {
                held.clear(&listed);
            }
            return;
        }
        _ => {}
    }
    match owner {
        Owner::Element(id) => {
            let Some(at) = at_widget(host, ctx, id) else {
                return;
            };
            if let Some(events) = element::with(host, ctx, at, |el, input| el.picked(&path, input))
            {
                element::report(host, out, ctx, id, events);
            }
        }
        // **An entry of the bar is its verb performed**, as the key bound to
        // it would perform it: on the focused element, the window's `main`,
        // the window -- and only what none of them takes is reported. An
        // entry that holds a state (a check, one of a group) is the owner's,
        // reported with the state it flipped to.
        // **the look's entries are the host's**, whichever menu lists them:
        // performed, and never reported as an owner's group
        Owner::Bar(_) | Owner::Button(_) | Owner::Context(_)
            if verb.as_deref().is_some_and(crate::host::look::chooses) =>
        {
            let verb = verb.unwrap_or_default();
            out.extend(super::Gestures::default().command(host, ctx, &verb));
        }
        Owner::Bar(title) => {
            let full = menubar::path(title, &path);
            let window = menubar::owner_of(host.window_def(ctx.def_id), ctx.def_id);
            match verb.filter(|_| !holds_state(host, ctx, &full)) {
                // the menu of the application on the page shown, in the
                // dock's bar: performed on the application's window, as
                // from its own bar
                Some(verb) if window != ctx.def_id => {
                    out.push(GestureEffect::Perform { window, verb });
                }
                Some(verb) => out.extend(super::Gestures::default().command(host, ctx, &verb)),
                None => report_pick(host, ctx, out, owner, &full),
            }
        }
        Owner::Own(id) => {
            if let Some(verb) = verb {
                out.extend(own_picked(host, ctx, id, &verb, label));
            }
        }
        Owner::Ruler { id, span } => {
            if let Some(verb) = verb {
                host.as_picked(&verb, label, |host| {
                    super::ruler_menu::picked(host, ctx, out, (id, span), &verb);
                });
            }
        }
        // **An action of the window's in a widget's list is performed**, as
        // from the bar; what the window reads no action for is reported
        Owner::Button(_) | Owner::Context(_)
            if verb.as_deref().is_some_and(|verb| {
                host.action_state(ctx.def_id, verb, &host.clipboard)
                    .is_some()
            }) =>
        {
            let verb = verb.unwrap_or_default();
            out.extend(super::Gestures::default().command(host, ctx, &verb));
        }
        Owner::Button(_) | Owner::Context(_) => report_pick(host, ctx, out, owner, &path),
        Owner::Edit(id) => {
            if let Some(verb) = verb {
                edit_pick(host, ctx, out, id, &verb);
            }
        }
        // **a section of the status bar is shown or hidden**, on every bar:
        // the host's own choice, which no owner hears
        Owner::StatusSections => {
            if let Some(key) = verb.as_deref().and_then(|v| v.strip_prefix(SHOW)) {
                host.toggle_status_section(key);
            }
        }
        // a sheet is read, and nothing on it is picked; the dock's menu is
        // never a window's
        // **a panel's menu is its dock's**: a move of its layout, or a
        // panel closed
        Owner::Panel { dock, pane } => {
            if let Some(verb) = verb {
                super::dock::picked(host, ctx, out, dock, pane, &verb);
            }
        }
        Owner::Keys | Owner::Dock | Owner::Status | Owner::Server => {}
    }
}

/// **A pick of an entry that is element `id`'s own**, `label` being what the
/// entry says: its context menu's, or its panel's menu's.
fn own_picked(
    host: &mut Host,
    ctx: &GestureCtx,
    id: i32,
    verb: &str,
    label: String,
) -> Vec<GestureEffect> {
    host.as_picked(verb, label, |host| {
        super::Gestures::default().context_command(host, ctx, id, verb)
    })
}

/// **`verb` picked of what the header of window `ctx` does**
/// ([`Host::header_entries`](crate::host::Host::header_entries)), performed
/// by the element whose strip it is.
pub fn header_command(host: &mut Host, ctx: &GestureCtx, verb: &str) -> Vec<GestureEffect> {
    let found = host.window_def(ctx.def_id).and_then(header::entries);
    let Some((id, entries)) = found else {
        return Vec::new();
    };
    let entry = entries
        .into_iter()
        .find(|e| e.verb.as_deref() == Some(verb));
    entry.map_or_else(Vec::new, |e| own_picked(host, ctx, id, verb, e.label))
}

/// **The element under `(cx, cy)` answering with a context menu of its own**
/// ([`Element::context_menu`](crate::host::widget::Element::context_menu)),
/// where the widget carries no `context` -- an author's menu on the widget
/// itself is the one that opens. What the element selected under the menu is
/// reported into `out`. **A value ruler answers with its own**, though every
/// other press on it is its view's.
fn own_context(
    host: &mut Host,
    ctx: &GestureCtx,
    out: &mut Vec<GestureEffect>,
    cx: f64,
    cy: f64,
) -> Option<(Owner, Vec<Entry>)> {
    let found = super::nav::hit(host, ctx, cx, cy)?;
    let (id, rect) = found.ruler.unwrap_or((found.id, found.rect));
    let widget = host.window_def(ctx.def_id)?.find(id)?;
    if !widget.live || widget.context.as_ref().is_some_and(|m| !m.is_empty()) {
        return None;
    }
    let at = element::At::widget(id, rect, found.scale, found.indent);
    let (entries, events) =
        element::with(host, ctx, at, |el, input| el.context_menu((cx, cy), input)).flatten()?;
    element::report(host, out, ctx, id, events);
    (!entries.is_empty()).then_some((Owner::Own(id), entries))
}

/// Whether the bar entry at `path` holds a state a pick flips -- a check, or
/// one of a group.
fn holds_state(host: &Host, ctx: &GestureCtx, path: &[usize]) -> bool {
    let Some((last, parents)) = path.split_last() else {
        return false;
    };
    host.window_def(ctx.def_id)
        .and_then(menubar::entries)
        .and_then(|entries| menu::list_at(entries, parents))
        .and_then(|list| list.get(*last))
        .is_some_and(Entry::can_mark)
}

/// **Opens the window's key sheet** (the `keys` verb): what each key does in
/// it, a section per scope in force and one for the table's own rows, in the
/// middle of the window ([`popup::Owner::Keys`]).
pub(super) fn open_keys(host: &mut Host, ctx: &GestureCtx) -> Vec<GestureEffect> {
    let scopes = host.window_keys(ctx.def_id);
    let mut entries = Vec::new();
    let sheet = host
        .window_keymap(ctx.def_id)
        .sheet_offered(&scopes, &|verb| host.lists(ctx.def_id, verb));
    for section in sheet {
        if !entries.is_empty() {
            entries.push(Entry::separator());
        }
        entries.push(Entry::heading(&section.title));
        entries.extend(
            section
                .rows
                .iter()
                .map(|(what, keys)| Entry::note(what, keys)),
        );
    }
    let size = popup::list_size(host.metrics_for(ctx.def_id));
    let others = host.open_popup(
        ctx.def_id,
        Stack::new(Owner::Keys, entries, Anchor::Centre, size),
    );
    let mut out = vec![GestureEffect::Redraw(ctx.def_id)];
    out.extend(others.into_iter().map(GestureEffect::Redraw));
    out
}

/// **A pick in a field's edit menu is the edit itself**, done the way its key
/// does it -- Cut is Ctrl+X on the field, Delete is Delete -- so the menu and
/// the keyboard cannot disagree about what a cut is.
fn edit_pick(host: &mut Host, ctx: &GestureCtx, out: &mut Vec<GestureEffect>, id: i32, verb: &str) {
    let (key, ctrl) = match verb {
        "cut" => (Key::Char('x'), true),
        "copy" => (Key::Char('c'), true),
        "paste" => (Key::Char('v'), true),
        "delete" => (Key::Delete, false),
        "select_all" => (Key::Char('a'), true),
        _ => return,
    };
    let Some(at) = at_widget(host, ctx, id) else {
        return;
    };
    super::keys::with_clipboard(host, |host, clipboard| {
        let mut input = KeyInput {
            mods: Mods {
                ctrl,
                ..Mods::default()
            },
            clipboard,
            cursor: None,
            range: None,
            now_ms: ctx.now_ms,
        };
        let Some((events, selected)) = element::with(host, ctx, at, |el, _| {
            (el.key(&key, &mut input), el.selected_text())
        }) else {
            return;
        };
        if let Some(text) = selected {
            input.clipboard.set_primary(&text);
        }
        if let Some(events) = events {
            element::report(host, out, ctx, id, events);
        }
    });
    out.push(GestureEffect::Redraw(ctx.def_id));
}

impl Gestures {
    /// A press while a stack is open, or on the menu bar: the popup layer's,
    /// which the tree never sees.
    ///
    /// **A list is modal**: a row picks, a row with a list of its own opens
    /// it, and a press anywhere else closes the stack and is swallowed, so the
    /// click that dismisses a menu does not also land on what was under it.
    /// The one exception is the bar itself, where a press on another title is
    /// a move to that title rather than a dismissal.
    pub(super) fn popup_press(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
        out: &mut Vec<GestureEffect>,
    ) {
        let def_id = ctx.def_id;
        let title = bar_titles(host, ctx)
            .into_iter()
            .find(|(_, r)| r.contains(cx, cy));
        let open = host.popup(def_id).map(|s| s.owner.clone());
        if let Some(open) = open {
            out.push(GestureEffect::Redraw(def_id));
            let placed = host
                .popup_placed(def_id, ctx.fb_w, ctx.fb_h)
                .unwrap_or_default();
            // **a list's scroll bar**: its thumb in hand, the deepest list
            // first, as the press finds rows
            let m = *host.metrics_for(def_id);
            if let Some((level, grip, to)) = placed.iter().enumerate().rev().find_map(|(i, p)| {
                let (grip, to) = p.bar(&m)?.press((cx, cy), p.scroll)?;
                Some((i, grip, to))
            }) {
                let stack = host.popup_mut(def_id).expect("the stack is open");
                stack.levels[level].scroll = to;
                stack.levels[level].reveal = false;
                self.drag = Some(super::Drag::ListBar {
                    level,
                    own: None,
                    grip,
                });
                return;
            }
            // **The key sheet goes by its close mark alone**: a press
            // anywhere else is swallowed, on it or off it.
            if open == Owner::Keys {
                if placed
                    .first()
                    .and_then(popup::Placed::close)
                    .is_some_and(|mark| mark.contains(cx, cy))
                {
                    host.close_popup(def_id);
                }
                return;
            }
            let target = host
                .popup(def_id)
                .and_then(|stack| popup::hit(stack, &placed, cx, cy));
            match target {
                Some((level, Some(row))) => {
                    let stack = host.popup_mut(def_id).expect("the stack is open");
                    stack.settle(&placed);
                    if stack.levels[level].entries[row].submenu().is_some() {
                        stack.point(level, Some(row));
                    } else {
                        let path = stack.path_of(level, row);
                        pick(host, ctx, out, path);
                    }
                }
                // On a list, on nothing that can be picked: it stays.
                Some((_, None)) => {}
                None => {
                    host.close_popup(def_id);
                    // Another title of the bar is a move, not a dismissal; the
                    // title already open closes and that is all.
                    if let Some((title, rect)) = title
                        && open != Owner::Bar(title)
                    {
                        open_title(host, ctx, out, title, rect, false);
                    }
                }
            }
            return;
        }
        // The bar's own band, off every title, is chrome: nothing under it.
        if let Some((title, rect)) = title {
            open_title(host, ctx, out, title, rect, false);
        }
    }

    /// **A press on a list an element shows of its own accord** (a code
    /// editor's completions): a row is picked by the element; a press on the
    /// list off its rows is swallowed. The focus stays where it was, since the list is the focused
    /// element's and the keys go on to it.
    pub(super) fn own_press(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        (at, id, list): (element::At, i32, popup::Placed),
        (cx, cy): (f64, f64),
        out: &mut Vec<GestureEffect>,
    ) {
        let m = *host.metrics_for(ctx.def_id);
        out.push(GestureEffect::Redraw(ctx.def_id));
        // its scroll bar: its thumb in hand, the list kept where it goes
        if let Some((grip, to)) = list.bar(&m).and_then(|b| b.press((cx, cy), list.scroll)) {
            element::with(host, ctx, at, |el, _| el.scroll_own(to));
            self.drag = Some(super::Drag::ListBar {
                level: 0,
                own: Some(id),
                grip,
            });
            return;
        }
        // the row under the press, one scrolled out of the list aside
        let body = list.body();
        let row = list
            .rows
            .iter()
            .position(|r| r.contains(cx, cy) && body.contains(cx, cy));
        if let Some(row) = row
            && let Some(Some(events)) = element::with(host, ctx, at, |el, _| el.pick_own(row))
        {
            element::report(host, out, ctx, id, events);
        }
    }

    /// **The pointer moved with no button held.** The popup layer's half of
    /// it: the row under the pointer lights up and a submenu's row opens its
    /// list, and with a bar's list open, the pointer crossing another title
    /// moves the list there -- the way a menu bar is read.
    ///
    /// Returns `None` when nothing is open and the pointer is not on the bar,
    /// which is where the tree's own hover takes over.
    pub(super) fn popup_motion(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
    ) -> Option<Vec<GestureEffect>> {
        let def_id = ctx.def_id;
        let mut out = Vec::new();
        let title = bar_titles(host, ctx)
            .into_iter()
            .find(|(_, r)| r.contains(cx, cy));
        // The title under the pointer is lit whether or not a list is open:
        // one left lit while a list moved to another title read as two open.
        if host.set_bar_hover(def_id, title.map(|(t, _)| t)) {
            out.push(GestureEffect::Redraw(def_id));
        }
        let Some(owner) = host.popup(def_id).map(|s| s.owner.clone()) else {
            return title.is_some().then_some(out);
        };
        let placed = host
            .popup_placed(def_id, ctx.fb_w, ctx.fb_h)
            .unwrap_or_default();
        let target = host
            .popup(def_id)
            .and_then(|stack| popup::hit(stack, &placed, cx, cy));
        let was = self.menu_path.0.replace((cx, cy));
        match target {
            Some((level, row)) => {
                let stack = host.popup_mut(def_id).expect("the stack is open");
                // on its way to an open submenu, the rows it crosses wait
                let aiming = popup::aiming(stack, &placed, level, row, was, (cx, cy));
                let hold = if aiming {
                    let since = *self.menu_path.1.get_or_insert(ctx.now_ms);
                    ctx.now_ms - since < popup::AIM_MS
                } else {
                    self.menu_path.1 = None;
                    false
                };
                if !hold {
                    stack.settle(&placed);
                }
                if !hold && stack.point(level, row) {
                    out.push(GestureEffect::Redraw(def_id));
                }
            }
            None => {
                if let (Owner::Bar(open), Some((title, rect))) = (owner, title)
                    && open != title
                {
                    // Crossing a title moves the open list there; a title that
                    // is a plain entry has none, so the list closes and the
                    // title only lights up. Passing over an action is never
                    // taking it -- that is the press's.
                    if has_list(host, ctx, title) {
                        open_title(host, ctx, &mut out, title, rect, false);
                    } else {
                        host.close_popup(def_id);
                        host.set_bar_hover(def_id, Some(title));
                        out.push(GestureEffect::Redraw(def_id));
                    }
                }
            }
        }
        Some(out)
    }

    /// **The pointer moved with no button held**: the front's one call for
    /// it, on both fronts. The popup layer answers first; with nothing open,
    /// the tree's own hover does ([`Self::hover`]).
    pub fn motion(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
    ) -> Vec<GestureEffect> {
        // Behind a dialog nothing lights up: it cannot be reached.
        if host.popup(ctx.def_id).is_none() && self.behind_dialog(host, ctx, cx, cy) {
            return self.hover(host, ctx, None);
        }
        if let Some(out) = self.popup_motion(host, ctx, cx, cy) {
            self.pointer = crate::host::pointer::Pointer::Default;
            return out;
        }
        self.hover(host, ctx, Some((cx, cy)))
    }

    /// The wheel over an open stack: the list under the pointer scrolls (the
    /// deepest one, off them all), a notch a row. `None` when nothing is open.
    /// **A list's scroll bar dragged to `at`**: the list follows its thumb,
    /// as every bar's view does.
    pub(super) fn list_bar_drag(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        level: usize,
        own: Option<i32>,
        grip: crate::host::graphics::controls::ThumbGrip,
        at: (f64, f64),
    ) -> Vec<GestureEffect> {
        let def_id = ctx.def_id;
        let m = *host.metrics_for(def_id);
        if let Some(id) = own {
            let Some((spot, _, list)) = own_list(host, ctx, |found, _| found == id) else {
                return Vec::new();
            };
            let Some(bar) = list.bar(&m) else {
                return Vec::new();
            };
            let to = bar.drag(grip, at);
            element::with(host, ctx, spot, |el, _| el.scroll_own(to));
            return vec![GestureEffect::Redraw(def_id)];
        }
        let placed = host
            .popup_placed(def_id, ctx.fb_w, ctx.fb_h)
            .unwrap_or_default();
        let Some(bar) = placed.get(level).and_then(|p| p.bar(&m)) else {
            return Vec::new();
        };
        let to = bar.drag(grip, at);
        if let Some(stack) = host.popup_mut(def_id)
            && let Some(l) = stack.levels.get_mut(level)
        {
            l.scroll = to;
            l.reveal = false;
        }
        vec![GestureEffect::Redraw(def_id)]
    }

    /// **The wheel over a list an element shows of its own accord** (the
    /// completions) scrolls it, as over a menu; `None` off every such list.
    pub(super) fn own_wheel(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
        steps: f64,
    ) -> Option<Vec<GestureEffect>> {
        let (spot, _, list) = own_list(host, ctx, |_, list| list.rect.contains(cx, cy))?;
        // Ctrl and the wheel is no scroll; the list still keeps it from what
        // is under it.
        if ctx.ctrl {
            return Some(Vec::new());
        }
        let row = list.rows.first().map_or(1.0, |r| r.h);
        let to = list.span().wheeled(list.scroll, steps, row);
        let moved = element::with(host, ctx, spot, |el, _| el.scroll_own(to)).unwrap_or(false);
        Some(if moved {
            vec![GestureEffect::Redraw(ctx.def_id)]
        } else {
            Vec::new()
        })
    }

    pub(super) fn popup_wheel(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
        steps: f64,
    ) -> Option<Vec<GestureEffect>> {
        let def_id = ctx.def_id;
        // a list open over another window (a dock's menu bar) keeps the wheel
        // from this one as well, and scrolls only under the pointer
        if host.popup(def_id).is_none() {
            return host.menu_open().then(Vec::new);
        }
        // Ctrl and the wheel is no scroll; the open list still keeps it from
        // what is under it.
        if ctx.ctrl {
            return Some(Vec::new());
        }
        let placed = host
            .popup_placed(def_id, ctx.fb_w, ctx.fb_h)
            .unwrap_or_default();
        let row = popup::row_h(host.popup(def_id)?.text_size, host.metrics_for(def_id));
        let stack = host.popup_mut(def_id)?;
        let level =
            popup::hit(stack, &placed, cx, cy).map_or(stack.levels.len() - 1, |(level, _)| level);
        let Some(at) = placed.get(level) else {
            return Some(Vec::new());
        };
        let to = at.span().wheeled(at.scroll, steps, row);
        if (to - at.scroll).abs() <= f32::EPSILON {
            return Some(Vec::new());
        }
        stack.levels[level].scroll = to;
        stack.levels[level].reveal = false;
        // The rows moved under a still pointer, so the hover is read again
        // against where they are now.
        let placed = host
            .popup_placed(def_id, ctx.fb_w, ctx.fb_h)
            .unwrap_or_default();
        let stack = host.popup_mut(def_id)?;
        if let Some((level, row)) = popup::hit(stack, &placed, cx, cy) {
            stack.point(level, row);
        }
        Some(vec![GestureEffect::Redraw(def_id)])
    }

    /// A key while a stack is open: the walking keys walk it, and every other
    /// key is swallowed -- a list is modal. `None` when nothing is open.
    pub(super) fn popup_key(
        &self,
        host: &mut Host,
        ctx: &GestureCtx,
        key: &Key,
    ) -> Option<Vec<GestureEffect>> {
        let def_id = ctx.def_id;
        let row = popup::row_h(host.popup(def_id)?.text_size, host.metrics_for(def_id));
        let most = host
            .popup_placed(def_id, ctx.fb_w, ctx.fb_h)
            .and_then(|placed| placed.first().map(|p| p.max_scroll))
            .unwrap_or(0.0);
        let stack = host.popup_mut(def_id)?;
        let mut out = vec![GestureEffect::Redraw(def_id)];
        // a letter finds the entry its label starts with
        if let Key::Char(c) = key
            && !c.is_whitespace()
            && stack.owner != Owner::Keys
        {
            return Some(if stack.type_ahead(*c, ctx.now_ms) {
                out
            } else {
                Vec::new()
            });
        }
        let Some(key) = walk(key) else {
            return Some(Vec::new());
        };
        // **The key sheet has no row to land on**, so the walking keys scroll
        // it -- a row at a time, or to an end -- and the layout clamps.
        if stack.owner == Owner::Keys && key != Walk::Escape {
            let level = &mut stack.levels[0];
            level.reveal = false;
            level.scroll = match key {
                Walk::Up => level.scroll - row,
                Walk::Down => level.scroll + row,
                Walk::Home => 0.0,
                Walk::End => most,
                _ => return Some(Vec::new()),
            }
            .clamp(0.0, most);
            return Some(out);
        }
        match stack.key(key) {
            Keyed::Moved | Keyed::Ignored => {}
            Keyed::Closed => {
                host.close_popup(def_id);
            }
            Keyed::Pick(path) => pick(host, ctx, &mut out, path),
            Keyed::Step(dir) => {
                let Owner::Bar(open) = stack.owner else {
                    return Some(out);
                };
                let titles = bar_titles(host, ctx);
                let n = titles.len() as i32;
                if let Some(i) = titles.iter().position(|(t, _)| *t == open) {
                    let (title, rect) = titles[(i as i32 + dir).rem_euclid(n) as usize];
                    host.close_popup(def_id);
                    open_title(host, ctx, &mut out, title, rect, true);
                }
            }
        }
        Some(out)
    }

    /// **The request for a context menu**, at `(cx, cy)`: the secondary
    /// button's press, or a press held still. The widget under the point
    /// answers with its `context`, or the nearest ancestor that carries one.
    ///
    /// Returns the effects when a menu opened, and `None` where nothing under
    /// the point carries one -- so a front can let the platform's own menu
    /// through there.
    pub fn context(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        cy: f64,
    ) -> Option<Vec<GestureEffect>> {
        let def_id = ctx.def_id;
        // One pointer, one gesture: with a drag in hand the other button is
        // not a new request.
        if self.dragging() {
            return None;
        }
        // where a popover the menu's entries ask for stands
        host.pressed(def_id, (cx, cy));
        // A list already open is dismissed by any press, this one included.
        let closed = host.close_popup(def_id);
        let mut out = Vec::new();
        // **a panel's bar opens its menu**
        if super::dock::context(host, ctx, (cx, cy), &mut out) {
            out.push(GestureEffect::Redraw(def_id));
            return Some(out);
        }
        // **the status bar lists its sections**, each with its check
        let on_bar = host
            .status_bar_rect(def_id, ctx.fb_w, ctx.fb_h)
            .is_some_and(|band| band.contains(cx, cy));
        let found = if on_bar {
            Some((Owner::StatusSections, host.status_menu(def_id)))
        } else {
            super::ruler_menu::context(host, ctx, cx, cy)
                .or_else(|| own_context(host, ctx, &mut out, cx, cy))
                .or_else(|| host.context_at(def_id, ctx.fb_w, ctx.fb_h, cx, cy))
        };
        // **what the press held under the menu is told**, as a click's
        // hold is, before a pick reaches the owner
        super::effects::tell_marks(host, &mut out, def_id);
        let Some((owner, entries)) = found else {
            if closed || !out.is_empty() {
                out.push(GestureEffect::Redraw(def_id));
                return Some(out);
            }
            return None;
        };
        // **a menu that lists the window's verbs shows them as the bar
        // does**: available or not, checked or not, as they read now; one of
        // a widget in a dialog lists what is the dialog's
        let verbs = matches!(owner, Owner::Own(_) | Owner::Ruler { .. })
            || (matches!(owner, Owner::Context(_)) && host.dialog(def_id).is_none());
        // A field's edit menu edits that field, so the field takes the focus
        // its menu acts on -- the caret and the selection show while it is up.
        if let Owner::Edit(id) = owner {
            super::focus::set(host, &mut out, ctx, Some(id));
        }
        let size = popup::list_size(host.metrics_for(def_id));
        let mut stack = Stack::new(owner, entries, Anchor::At(cx as f32, cy as f32), size);
        if verbs {
            host.clipboard.refresh();
            let of = menubar::owner_of(host.window_def(def_id), def_id);
            stack = host.asking(of, stack);
        }
        let others = host.open_popup(def_id, stack);
        out.push(GestureEffect::Redraw(def_id));
        out.extend(others.into_iter().map(GestureEffect::Redraw));
        Some(out)
    }

    /// **A press on the status bar**: a section that names a verb performs
    /// it, as the window's menu entry naming it would, the last thing done
    /// opens the window's recent lines over the bar, and the server's
    /// section its figures.
    pub(super) fn status_press(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        cx: f64,
        out: &mut Vec<GestureEffect>,
    ) {
        let parts = host.status_parts(ctx.def_id, ctx.fb_w, ctx.fb_h);
        let Some(part) = status::part_at(&parts, cx as f32) else {
            return;
        };
        match part {
            status::Part::Section(i) => {
                let Some((window, section)) = host.status_sections(ctx.def_id).get(i).cloned()
                else {
                    return;
                };
                if section.key == status::SERVER {
                    let Some(rect) = parts.iter().find(|(p, _)| *p == part).map(|(_, r)| *r) else {
                        return;
                    };
                    let rows = host.server_rows(ctx.def_id);
                    let size = popup::list_size(host.metrics_for(ctx.def_id));
                    let stack = Stack::new(Owner::Server, rows, Anchor::Below(rect), size);
                    let others = host.open_popup(ctx.def_id, stack);
                    out.push(GestureEffect::Redraw(ctx.def_id));
                    out.extend(others.into_iter().map(GestureEffect::Redraw));
                    return;
                }
                let Some(verb) = section.verb else {
                    return;
                };
                if window == ctx.def_id {
                    out.extend(Gestures::default().command(host, ctx, &verb));
                } else {
                    // a dock's footer says the pane's: the verb is the pane's
                    out.push(GestureEffect::Perform { window, verb });
                }
            }
            status::Part::History => {
                let Some(rect) = parts
                    .iter()
                    .find(|(p, _)| *p == status::Part::History)
                    .map(|(_, r)| *r)
                else {
                    return;
                };
                let size = popup::list_size(host.metrics_for(ctx.def_id));
                let lines = host.status_lines(ctx.def_id);
                let mut stack = Stack::new(Owner::Status, lines, Anchor::Below(rect), size);
                stack.min_w = rect.w.min(host.metrics_for(ctx.def_id).menu_w * 2.0);
                stack.max_rows = Some(status::OPEN_ROWS);
                // **newest at the bottom, and shown**: the layout clamps the
                // scroll to the list's end
                stack.levels[0].scroll = f32::MAX;
                let others = host.open_popup(ctx.def_id, stack);
                out.push(GestureEffect::Redraw(ctx.def_id));
                out.extend(others.into_iter().map(GestureEffect::Redraw));
            }
            status::Part::Reading | status::Part::Progress => {}
        }
    }

    /// Opens the `menu` of button `id` under `rect`, when it carries one.
    /// Answers whether it did -- the button's own press is then not delivered.
    pub(super) fn button_menu(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        id: i32,
        rect: Rect,
        out: &mut Vec<GestureEffect>,
    ) -> bool {
        let Some(entries) = host
            .window_def(ctx.def_id)
            .and_then(|t| t.find(id))
            .filter(|w| w.live)
            .and_then(|w| w.menu.clone())
            .filter(|m| !m.is_empty())
        else {
            return false;
        };
        // the window's actions as they read now, checked and available as on
        // the bar; a button in a dialog lists what is the dialog's
        let size = popup::list_size(host.metrics_for(ctx.def_id));
        let mut stack = Stack::new(Owner::Button(id), entries, Anchor::Below(rect), size);
        if host.dialog(ctx.def_id).is_none() {
            host.clipboard.refresh();
            stack = host.asking(ctx.def_id, stack);
        }
        stack.origin = Some((rect.x, rect.y));
        let others = host.open_popup(ctx.def_id, stack);
        out.push(GestureEffect::Redraw(ctx.def_id));
        out.extend(others.into_iter().map(GestureEffect::Redraw));
        true
    }
}

/// **The list an element shows of its own accord** (a code editor's
/// completions) that `pick` chooses, by the element's id and the list as
/// placed: where the element is, its id, and the list.
pub(super) fn own_list(
    host: &Host,
    ctx: &GestureCtx,
    pick: impl Fn(i32, &popup::Placed) -> bool,
) -> Option<(element::At, i32, popup::Placed)> {
    let work = host.popup_area(ctx.def_id, ctx.fb_w, ctx.fb_h);
    let m = *host.metrics_for(ctx.def_id);
    let placed = host.layout_window(ctx.def_id, ctx.fb_w, ctx.fb_h)?;
    placed.iter().find_map(|p| {
        let id = p.widget.id?;
        let list = p
            .widget
            .kind
            .as_element()?
            .own_popups(p.rect, p.scale, &p.metrics)?
            .list?;
        let lists = popup::layout(&list.stack(id), None, work, &m);
        let first = lists.into_iter().next()?;
        pick(id, &first).then(|| {
            (
                element::At::widget(id, p.rect, p.scale, p.indent),
                id,
                first,
            )
        })
    })
}
