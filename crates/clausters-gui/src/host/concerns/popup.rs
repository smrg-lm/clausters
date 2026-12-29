//! The host's methods over a window's popups ([`crate::host::popup`]).

use crate::host::Host;
use crate::host::menu::{self, Entry};
use crate::host::menubar::{self, Title};
use crate::host::popup::*;
use crate::host::widget;
use clausters_gui_draw::rect::Rect;

impl Host {
    /// What is open over window `def_id`, for a front about to draw it.
    pub(crate) fn popups(&self, def_id: i32) -> Option<&Popups> {
        self.popups.get(&def_id)
    }

    /// The open stack of window `def_id`.
    pub(crate) fn popup(&self, def_id: i32) -> Option<&Stack> {
        self.popups.get(&def_id)?.stack.as_ref()
    }

    pub(crate) fn popup_mut(&mut self, def_id: i32) -> Option<&mut Stack> {
        self.popups.get_mut(&def_id)?.stack.as_mut()
    }

    /// **Whether a menu is open** over any of the host's windows (the panes
    /// of a dock among them): a menu, a context menu or a chooser's list,
    /// which hold the keys and the pointer until they go. While one is,
    /// nothing passive opens: no tip shows and no rest is told, so no card
    /// is asked for. An element's own list (a code editor's completions)
    /// holds neither, and a card the hand asks for replaces it.
    pub(crate) fn menu_open(&self) -> bool {
        self.popups.values().any(|p| p.stack.is_some())
    }

    /// **A list opened, and the last one opened wins**: everything else
    /// floating over the host's windows goes, whichever window it is over.
    /// That is every tip and hover card, every list but the stack of window
    /// `over` (the one opening, which takes its place itself), and what the
    /// elements float of their own accord but the element `keep` that opened
    /// it. Answers the windows whose picture changed.
    pub(crate) fn floated(&mut self, over: Option<i32>, keep: Option<i32>) -> Vec<i32> {
        let mut changed = Vec::new();
        for (&id, popups) in &mut self.popups {
            let mut had = popups.tip.take().is_some();
            had |= popups.card.take().is_some();
            if Some(id) != over {
                had |= popups.stack.take().is_some();
            }
            if had {
                changed.push(id);
            }
        }
        for (&root, tree) in self.window_defs.iter_mut() {
            let mut had = false;
            tree.walk_mut(&mut |w| {
                if w.id != keep
                    && let widget::WidgetKind::Custom(el) = &mut w.kind
                {
                    had |= el.close_own_popups();
                }
            });
            if had && !changed.contains(&root) {
                changed.push(root);
            }
        }
        changed
    }

    /// What element `id` floats of its own accord goes: a later menu won.
    pub(crate) fn close_own_popups_of(&mut self, id: i32) {
        if let Some(root) = self.registry.root_of(id)
            && let Some(widget::WidgetKind::Custom(el)) = self.widget_kind_mut(root, id)
        {
            el.close_own_popups();
        }
    }

    /// Opens `stack` over window `def_id`, in place of whatever was open: one
    /// stack per window, since a list is modal, and whatever else floats over
    /// any window goes ([`Self::floated`]). Answers the other windows whose
    /// picture changed.
    #[must_use]
    pub(crate) fn open_popup(&mut self, def_id: i32, mut stack: Stack) -> Vec<i32> {
        // **A list shows the keys** of the verbs its entries report, read from
        // the table as it opens -- a submenu is opened out of these same
        // entries, so it carries them too.
        // the keys are those of the window whose verbs it lists: a bar may show
        // another's menu
        let of = stack.asked.as_ref().map_or(def_id, |(def, _)| *def);
        let shown = stack.levels.iter_mut().map(|level| &mut level.entries);
        for entries in shown.chain(stack.asked.as_mut().map(|(_, sent)| sent)) {
            // **an Open Recent lists what was used**, as it is now
            if let Ok(mut recent) = self.recent.lock() {
                recent.fill(entries);
            }
            menu::show_keys(entries, &|verb| self.key_label(of, verb));
            // **the look's choices show the one in force**, the host's
            crate::host::look::fill(entries, self.look_pref());
            // **and the themes the reader keeps go after them**
            self.fill_themes(def_id, entries);
        }
        let changed = self.floated(Some(def_id), None);
        let popups = self.popups.entry(def_id).or_default();
        popups.stack = Some(stack);
        changed.into_iter().filter(|&id| id != def_id).collect()
    }

    /// `stack` with its entries as window `def`'s actions read now, and read
    /// again while it is open ([`Self::reread_popups`]).
    pub(crate) fn asking(&self, def: i32, mut stack: Stack) -> Stack {
        let list = &mut stack.levels[0].entries;
        let sent = list.clone();
        self.action_entries(def, list);
        stack.asked = Some((def, sent));
        stack
    }

    /// **The open lists of window `def`'s verbs, as its actions read now.** A
    /// press that opens a menu over something also holds it, and what the hold
    /// makes possible is known only once the owner has answered. Answers the
    /// windows whose picture changed.
    pub(crate) fn reread_popups(&mut self, def: i32) -> Vec<i32> {
        let mut read: Vec<(i32, Vec<menu::Entry>)> = Vec::new();
        for (window, popups) in &self.popups {
            let asked = popups.stack.as_ref().and_then(|s| s.asked.as_ref());
            if let Some((_, sent)) = asked.filter(|(of, _)| *of == def) {
                let mut entries = sent.clone();
                self.action_entries(def, &mut entries);
                read.push((*window, entries));
            }
        }
        read.retain_mut(|(window, entries)| {
            let stack = self.popups.get_mut(window).and_then(|p| p.stack.as_mut());
            stack.is_some_and(|stack| stack.show(std::mem::take(entries)))
        });
        read.into_iter().map(|(window, _)| window).collect()
    }

    /// Closes the stack over window `def_id`, answering whether one was open.
    pub(crate) fn close_popup(&mut self, def_id: i32) -> bool {
        self.popups
            .get_mut(&def_id)
            .is_some_and(|p| p.stack.take().is_some())
    }

    /// The title of window `def_id`'s menu bar the pointer is over, written by
    /// pointer motion. Answers whether it changed.
    pub(crate) fn set_bar_hover(&mut self, def_id: i32, title: Option<Title>) -> bool {
        let popups = self.popups.entry(def_id).or_default();
        if popups.bar_hover == title {
            return false;
        }
        popups.bar_hover = title;
        true
    }

    /// The widget the pointer is over in window `def_id`, written by pointer
    /// motion. Answers whether it changed.
    pub(crate) fn set_hover(&mut self, def_id: i32, widget: Option<(i32, Option<usize>)>) -> bool {
        let popups = self.popups.entry(def_id).or_default();
        let (hover, part) = (widget.map(|(id, _)| id), widget.and_then(|(_, part)| part));
        if (popups.hover, popups.hover_part) == (hover, part) {
            return false;
        }
        popups.hover = hover;
        popups.hover_part = part;
        true
    }

    /// The dialog of window `def_id` whose close button the pointer is
    /// over, written by pointer motion. Answers whether it changed.
    pub(crate) fn set_close_hover(&mut self, def_id: i32, dialog: Option<i32>) -> bool {
        let popups = self.popups.entry(def_id).or_default();
        if popups.close_hover == dialog {
            return false;
        }
        popups.close_hover = dialog;
        true
    }

    /// The section of window `def_id` whose bar the pointer is over,
    /// written by pointer motion. Answers whether it changed.
    pub(crate) fn set_fold_hover(&mut self, def_id: i32, section: Option<i32>) -> bool {
        let popups = self.popups.entry(def_id).or_default();
        if popups.fold_hover == section {
            return false;
        }
        popups.fold_hover = section;
        true
    }

    /// **Whose tip shows at `(x, y)`**: the widget under the point that
    /// carries one, or the nearest ancestor that does -- the rule a context
    /// menu is found by ([`Self::context_at`]).
    pub(crate) fn tip_at(&self, def_id: i32, fb_w: u32, fb_h: u32, x: f64, y: f64) -> Option<Tip> {
        let placed = self.layout_window(def_id, fb_w, fb_h)?;
        let from = crate::host::chrome::modal_start(&placed).unwrap_or(0);
        placed[from..]
            .iter()
            .filter(|p| p.rect.contains(x, y) && p.clip.is_none_or(|c| c.contains(x, y)))
            .rev()
            .find_map(|p| {
                let (id, text) = (p.widget.id?, p.widget.tip.clone()?);
                // **A tool's tip shows its key**: a button that performs a
                // verb is pressed by the chord the key table binds to it, so
                // the tip names that chord as a menu entry does -- read from
                // the table now, and so the one a rebinding left. A widget a
                // key presses that is no tool -- a latch, which reports its
                // state -- names the verb itself (`shortcut`).
                let key = p
                    .widget
                    .kind
                    .as_element()
                    .and_then(|el| el.tool_verb())
                    .or(p.widget.shortcut.as_deref())
                    .and_then(|verb| self.key_label(def_id, verb));
                Some(Tip {
                    widget: id,
                    text,
                    key,
                    anchor: p.clip.map_or(p.rect, |c| c.intersect(p.rect)),
                    fill: None,
                    at_once: false,
                })
            })
    }

    /// The menu bar's band in window `def_id`'s framebuffer, when it has one.
    pub(crate) fn menu_bar_rect(&self, def_id: i32, fb_w: u32, fb_h: u32) -> Option<Rect> {
        let window = Rect::new(0.0, 0.0, fb_w as f32, fb_h as f32);
        // under the window's header, when it has one
        let header = self.header_place(def_id, fb_w, fb_h);
        let window = crate::host::header::content(header.as_ref(), window);
        menubar::bar(self.window_def(def_id)?, window, self.metrics_for(def_id))
    }

    /// **Who answers a context request at `(x, y)`**: the widget under the
    /// point that carries a `context`, or the nearest ancestor that does --
    /// with its id and its menu. `None` where nothing under the point has one.
    ///
    /// The placements are in the order the layout made them, a container
    /// before what it holds, so walked from the end the first one over the
    /// point that carries a menu is the nearest.
    pub(crate) fn context_at(
        &self,
        def_id: i32,
        fb_w: u32,
        fb_h: u32,
        x: f64,
        y: f64,
    ) -> Option<(Owner, Vec<Entry>)> {
        let placed = self.layout_window(def_id, fb_w, fb_h)?;
        let from = crate::host::chrome::modal_start(&placed).unwrap_or(0);
        placed[from..]
            .iter()
            .filter(|p| p.rect.contains(x, y) && p.clip.is_none_or(|c| c.contains(x, y)))
            .filter(|p| p.widget.live)
            .rev()
            .find_map(|p| {
                let id = p.widget.id?;
                if let Some(menu) = p.widget.context.as_ref().filter(|m| !m.is_empty()) {
                    return Some((Owner::Context(id), menu.clone()));
                }
                // **A field's own edit menu**, where it carries no `context`:
                // the innermost answer, so it is the field's and not the page's
                // around it -- the standard menu of every text field.
                let el = p.widget.kind.as_element().filter(|el| el.takes_text())?;
                let has_text = matches!(el.value(), Some(clausters_core::wire::osc::OscType::String(ref s)) if !s.is_empty());
                Some((
                    Owner::Edit(id),
                    menu::edit_entries(el.selected_text().is_some(), has_text),
                ))
            })
    }

    /// **Shows what a drag carries** beside the pointer over window `def_id`,
    /// or takes it away.
    pub(crate) fn set_carried(&mut self, def_id: i32, carried: Option<Carried>) {
        let popups = self.popups.entry(def_id).or_default();
        popups.tip = None;
        popups.carried = carried;
    }

    /// **Marks widget `id` of window `def_id`** as where a carry would be
    /// let go, by what it declares it takes, or takes the mark away.
    pub(crate) fn set_taking(&mut self, def_id: i32, id: Option<i32>) {
        self.popups.entry(def_id).or_default().taking = id;
    }

    /// Shows `tip` over window `def_id` (or hides the one showing), answering
    /// whether the picture changed.
    pub(crate) fn set_tip(&mut self, def_id: i32, tip: Option<Tip>) -> bool {
        let popups = self.popups.entry(def_id).or_default();
        if popups.tip == tip {
            return false;
        }
        popups.tip = tip;
        true
    }

    /// **The hover card over window `def_id`**, as it stands on screen: the
    /// element whose note it is, the note, and where it is placed, by the
    /// function the frame draws it with.
    pub(crate) fn card_place(
        &self,
        def_id: i32,
        fb_w: u32,
        fb_h: u32,
    ) -> Option<(i32, Note, NotePlace)> {
        let work = self.popup_area(def_id, fb_w, fb_h);
        let m = *self.metrics_for(def_id);
        let placed = self.layout_window(def_id, fb_w, fb_h)?;
        placed.iter().find_map(|p| {
            let id = p.widget.id?;
            let note = p
                .widget
                .kind
                .as_element()?
                .own_popups(p.rect, p.scale, &p.metrics)?
                .note
                .filter(|n| n.card)?;
            let place = place_note(&note, work, &m);
            Some((id, note, place))
        })
    }

    /// The hover card's state over window `def_id`, for `owner`'s note: a
    /// note of another element's starts with none.
    pub(crate) fn card_mut(&mut self, def_id: i32, owner: i32) -> &mut Card {
        let popups = self.popups.entry(def_id).or_default();
        let card = popups.card.get_or_insert_with(Card::default);
        if card.owner != owner {
            *card = Card {
                owner,
                ..Card::default()
            };
        }
        card
    }

    /// The hover card's state goes with its note. Answers whether there was
    /// one.
    pub(crate) fn drop_card(&mut self, def_id: i32) -> bool {
        self.popups
            .get_mut(&def_id)
            .is_some_and(|p| p.card.take().is_some())
    }

    /// The open stack of window `def_id` as it stands on screen: every list
    /// placed, by the function the frame draws them with.
    pub(crate) fn popup_placed(&self, def_id: i32, fb_w: u32, fb_h: u32) -> Option<Vec<Placed>> {
        let stack = self.popup(def_id)?;
        let tree = self.window_def(def_id)?;
        let m = self.metrics_for(def_id);
        let work = self.popup_area(def_id, fb_w, fb_h);
        let window = Rect::new(0.0, 0.0, fb_w as f32, fb_h as f32);
        let placed = self.layout_window(def_id, fb_w, fb_h)?;
        let owner = owner_rect(stack, tree, &placed, window, m);
        Some(layout(stack, owner, work, m))
    }
}
