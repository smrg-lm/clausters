//! **A panel's bar, and the dock's menus.**
//!
//! Every group of the dock is a **panel** with a bar along its top: a grip to
//! drag the panel by, what it shows, a button that opens its menu and -- for a
//! panel showing no tabs -- a close mark. A panel of one window shows that
//! window's title, as a tool's panel does; tabs appear when the panel holds
//! several, each with its own close mark, or when its one window is a
//! **document** (`dock_tab`), as an editor's group of files shows a single
//! file as its tab. So a tab means a document, or a choice between the
//! windows of one panel.
//!
//! A panel's **menu** (its button, or the secondary button on its bar or on a
//! tab) is a list of the popup
//! layer ([`popup::Stack`]), placed by its one [`popup::layout`] and drawn by
//! the frame's own list painter, over the dock's surface rather than over a
//! window's. It is about one window, the one shown or the one whose tab was
//! pressed, and leads with what that window does: the dock asks for it
//! ([`super::Dirty::menu`]), and whoever holds the dock opens it with those
//! entries. A pick is a move the dock makes, or -- closing a window, taking
//! it out, putting it back, a verb of its own -- one it hands its front
//! ([`super::Dirty`]).
//!
//! A window taken out of the dock keeps its bar, as a **floating panel**
//! ([`Dock::floating`]): its title, its menu and its close mark, with no
//! grip, and a menu whose first entry puts it back into the dock.

use crate::host::graphics::bar;
use clausters_gui_draw::rect::Rect;

use super::{BarPart, Dock, Grip, GroupPlace, Landing, Leaves, Side};
use crate::host::menu::{Entry, EntryKind};
use crate::host::popup::{self, Anchor, Owner, Stack};

/// Where a menu opens: under a button, or at the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuAt {
    Below(Rect),
    Point(f32, f32),
}

/// What leads a verb of a panel's menu that is the pane's own rather than
/// the dock's.
const OWN: &str = "own:";

/// What a menu is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// A pane: its panel's menu, about that pane.
    Pane(i32),
}

/// The menu open over the dock.
#[derive(Clone, Debug, PartialEq)]
pub struct DockMenu {
    pub stack: Stack,
    pub target: Target,
}

impl Dock {
    /// **A panel's bar, described** ([`bar::Bar`]): what its windows say
    /// it shows. A floating panel is a window of its own: its title and its
    /// buttons, no grip, no fold. A panel of several windows or of a
    /// document shows a tab each; of one that is not, its title, or nothing
    /// where the pane fills the middle with its tools.
    pub(crate) fn bar_of(&self, group: &GroupPlace) -> bar::Bar {
        let shown = group.panes.get(group.active).copied();
        let single = !self.is_tabbed(group);
        let middle = if !single {
            bar::Middle::Tabs {
                tabs: group
                    .panes
                    .iter()
                    .map(|&p| bar::Tab {
                        name: self.title(p),
                        closable: self.closable(p),
                        modified: self.is_modified(p),
                    })
                    .collect(),
                active: group.active,
            }
        } else if shown.is_some_and(|p| self.fills_bar(group, p)) {
            bar::Middle::Pane
        } else {
            bar::Middle::Title(shown.map(|p| self.title(p)).unwrap_or_default())
        };
        bar::Bar {
            // a floating panel has nowhere to be dragged to, so no grip
            grip: !self.floating,
            fold: self.shows_fold(group).then(|| bar::Fold {
                folded: group.folded,
                enabled: self.foldable_at(&group.path),
            }),
            middle,
            menu: true,
            // with tabs, each has its own close mark
            close: single && shown.is_some_and(|p| self.closable(p)),
            // inside a window, the keyboard is the window's to show
            focused: self.leaves == Leaves::Windows
                && self.focus().is_some_and(|f| shown == Some(f)),
            // the dock's divider parts a panel from the one above
            line_top: false,
        }
    }

    /// **The parts of a panel's bar**, each with the rectangle it is drawn
    /// in, as [`bar::parts`] places the bar [`bar_of`](Self::bar_of)
    /// describes. Tabs past the bar's end are left out -- the menu lists
    /// them all.
    pub fn bar_parts(&self, group: &GroupPlace) -> Vec<(BarPart, Rect)> {
        bar::parts(&self.bar_of(group), group.strip, self.metrics())
    }

    /// Where pane `pane`'s tab is, when its panel shows tabs.
    pub(crate) fn tab_rect(&self, pane: i32) -> Option<Rect> {
        let group = self.groups.iter().find(|g| g.panes.contains(&pane))?;
        let i = group.panes.iter().position(|&p| p == pane)?;
        self.bar_parts(group)
            .into_iter()
            .find(|(p, _)| *p == BarPart::Tab(i))
            .map(|(_, r)| r)
    }

    /// **The middle of `group`'s bar**, as x: what a pane filling the
    /// header draws its tools in ([`bar::slot`]).
    pub(crate) fn slot(&self, group: &GroupPlace) -> (f32, f32) {
        bar::slot(&self.bar_parts(group), group.strip)
    }

    /// The panel whose bar holds `(x, y)`, and the part of it there.
    pub(crate) fn bar_at(&self, x: f64, y: f64) -> Option<(usize, BarPart)> {
        let at = self.groups.iter().position(|g| g.strip.contains(x, y))?;
        self.bar_parts(&self.groups[at])
            .into_iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|(part, _)| (at, part))
    }

    /// **A press on a panel's bar**: the grip or the title takes the panel
    /// in hand, the fold mark folds it to its bar or opens it, a tab shows
    /// its window (opening a folded panel) and takes it in hand, a close
    /// mark closes its window, the menu button opens the panel's menu.
    pub(crate) fn press_bar(&mut self, group: usize, part: BarPart, at: (f64, f64)) {
        let g = &self.groups[group];
        let shown = g.panes[g.active];
        match part {
            BarPart::Grip | BarPart::Title if self.floating => self.focus = Some(shown),
            BarPart::Grip | BarPart::Title => {
                self.focus = Some(shown);
                self.grip = Some(Grip::Tab {
                    pane: shown,
                    group: true,
                    from: at,
                    dragging: false,
                    landing: None,
                });
            }
            BarPart::Tab(i) => {
                let pane = g.panes[i];
                if self.select_leaf(pane) {
                    self.arrange();
                }
                self.focus = Some(pane);
                self.grip = Some(Grip::Tab {
                    pane,
                    group: false,
                    from: at,
                    dragging: false,
                    landing: None,
                });
            }
            BarPart::Fold => {
                let (path, folded) = (g.path.clone(), g.folded);
                if self.fold_at(&path, !folded) {
                    self.arrange();
                }
            }
            BarPart::TabClose(i) => self.dirty.close.push(g.panes[i]),
            BarPart::Close => self.dirty.close.push(shown),
            BarPart::Menu => {
                let button = self
                    .bar_parts(g)
                    .into_iter()
                    .find(|(p, _)| *p == BarPart::Menu)
                    .map(|(_, r)| r)
                    .unwrap_or(g.strip);
                self.dirty.menu = Some((shown, MenuAt::Below(button)));
            }
        }
    }

    /// The menu open over the dock, if one is.
    pub fn menu(&self) -> Option<&DockMenu> {
        self.menu.as_ref()
    }

    /// **The menu's lists, placed** over the whole surface: what draws them
    /// and what a press hits, one call.
    pub fn menu_placed(&self) -> Vec<popup::Placed> {
        let Some(menu) = &self.menu else {
            return Vec::new();
        };
        popup::layout(&menu.stack, None, self.area(), self.metrics())
    }

    /// **The menu a hand asked for** since this was last called: the pane it
    /// is about and where it opens. Whoever holds the dock reads what that
    /// pane does ([`crate::host::Host::header_entries`]) and opens it with
    /// [`open_pane_menu`](Self::open_pane_menu).
    pub fn take_menu_asked(&mut self) -> Option<(i32, MenuAt)> {
        self.dirty.menu.take()
    }

    /// **Opens the menu of pane `pane`'s panel**, about that pane, whose own
    /// entries are `own`.
    pub fn open_pane_menu(&mut self, pane: i32, at: MenuAt, own: Vec<Entry>) {
        if let Some(entries) = self.pane_menu(pane, own) {
            self.open_menu(entries, at, Target::Pane(pane));
        }
    }

    /// **The entries of the menu of pane `pane`'s panel**: what the pane
    /// itself does (`own`, its verbs marked so that a pick hands them back),
    /// then its tabs, its splits, the pages and its own window for a window
    /// of the host's dock, and its close. `None` for a pane no panel shows.
    pub fn pane_menu(&self, pane: i32, own: Vec<Entry>) -> Option<Vec<Entry>> {
        let panels = self.panel_entries(pane)?;
        let mut entries: Vec<Entry> = own
            .into_iter()
            .map(|e| Entry {
                verb: e.verb.map(|verb| format!("{OWN}{verb}")),
                ..e
            })
            .collect();
        if !entries.is_empty() {
            entries.push(Entry::separator());
        }
        entries.extend(panels);
        Some(entries)
    }

    /// The entries of a panel's menu that are the dock's.
    fn panel_entries(&self, pane: i32) -> Option<Vec<Entry>> {
        let g = self.groups.iter().find(|g| g.panes.contains(&pane))?;
        if self.floating {
            let mut entries = vec![Entry::action("Back into the Dock", "dock")];
            if self.closable(pane) {
                entries.push(Entry::separator());
                entries.push(Entry::action("Close", "close"));
            }
            return Some(entries);
        }
        let several = g.panes.len() > 1;
        let mut entries = Vec::new();
        if several {
            let tabs = g
                .panes
                .iter()
                .map(|&p| {
                    Entry::check(&self.title(p), &format!("show:{p}"), p == g.panes[g.active])
                })
                .collect();
            entries.push(submenu("Tabs", tabs));
            entries.push(Entry::separator());
        }
        let split = |label: &str, verb: &str| {
            let e = Entry::action(label, verb);
            if several { e } else { e.disabled() }
        };
        entries.push(split("Split Right", "split:right"));
        entries.push(split("Split Down", "split:bottom"));
        // a panel belongs to its dock: no page and no window of its own;
        // nor does a window that says it stays
        if self.leaves == Leaves::Windows && !self.stays(pane) {
            entries.extend(self.away_entries());
        }
        entries.push(Entry::separator());
        let others = Entry::action("Close Other Tabs", "close_others");
        let any = g.panes.iter().any(|&p| p != pane && self.closable(p));
        entries.push(if any { others } else { others.disabled() });
        if self.closable(pane) {
            entries.push(Entry::action("Close", "close"));
        }
        Some(entries)
    }

    /// The entries that take a window elsewhere: to another page, a new
    /// one, or a window of its own.
    fn away_entries(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        let mut pages: Vec<Entry> = self
            .page_names()
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != self.page_index() && self.page_app(*i).is_none())
            .map(|(i, name)| Entry::action(name, &format!("page:{i}")))
            .collect();
        if !pages.is_empty() {
            pages.push(Entry::separator());
        }
        pages.push(Entry::action("New Page", "page:new"));
        entries.push(submenu("Move to Page", pages));
        entries.push(Entry::action("Move to Its Own Window", "undock"));
        entries
    }

    fn open_menu(&mut self, entries: Vec<Entry>, at: MenuAt, target: Target) {
        let anchor = match at {
            MenuAt::Below(r) => Anchor::Below(r),
            MenuAt::Point(x, y) => Anchor::At(x, y),
        };
        self.grip = None;
        self.hot = None;
        self.menu = Some(DockMenu {
            stack: Stack::new(Owner::Dock, entries, anchor, self.text_size()),
            target,
        });
        self.rest = None;
        self.tip = None;
        self.dirty.chrome = true;
        self.dirty.floated = true;
    }

    /// Closes the menu, answering whether one was open.
    pub fn close_menu(&mut self) -> bool {
        let open = self.menu.take().is_some();
        if open {
            self.dirty.chrome = true;
        }
        open
    }

    /// The pointer over the menu at `(x, y)`: the row under it lit, a
    /// submenu's opened. Answers whether the picture changed.
    pub(crate) fn menu_moved(&mut self, x: f64, y: f64) -> bool {
        let placed = self.menu_placed();
        let Some(menu) = self.menu.as_mut() else {
            return false;
        };
        match popup::hit(&menu.stack, &placed, x, y) {
            Some((level, row)) => menu.stack.point(level, row),
            None => false,
        }
    }

    /// **A press with the menu open**: a row is picked and the menu closes;
    /// a submenu's row opens it; a press off every list closes the menu.
    pub(crate) fn menu_pressed(&mut self, x: f64, y: f64) {
        let placed = self.menu_placed();
        let Some(menu) = self.menu.as_mut() else {
            return;
        };
        let target = menu.target;
        match popup::hit(&menu.stack, &placed, x, y) {
            Some((level, Some(row))) => {
                let entry = menu.stack.levels[level].entries[row].clone();
                if entry.submenu().is_some() {
                    menu.stack.open_child(level, row);
                    self.dirty.chrome = true;
                    return;
                }
                if !entry.pickable() {
                    return;
                }
                self.close_menu();
                if let Some(verb) = entry.verb {
                    self.picked(target, &verb);
                }
            }
            Some((_, None)) => {}
            None => {
                self.close_menu();
            }
        }
    }

    /// **What a menu's pick does**: a move of the layout or a page, made
    /// here, or a window closed or taken out, handed to the front, as a verb
    /// of the pane's own is, its tab shown.
    pub fn picked(&mut self, target: Target, verb: &str) {
        match target {
            Target::Pane(pane) => {
                let group = self
                    .groups
                    .iter()
                    .find(|g| g.panes.contains(&pane))
                    .map(|g| g.panes.clone())
                    .unwrap_or_default();
                let other = group.iter().copied().find(|&p| p != pane);
                match verb {
                    "close" if self.closable(pane) => self.dirty.close.push(pane),
                    "close_others" => {
                        let others: Vec<i32> = group
                            .iter()
                            .copied()
                            .filter(|&p| p != pane && self.closable(p))
                            .collect();
                        self.dirty.close.extend(others);
                    }
                    "undock" if !self.stays(pane) => self.dirty.out.push(pane),
                    "dock" => self.dirty.back.push(pane),
                    "split:right" | "split:bottom" => {
                        let side = if verb == "split:right" {
                            Side::Right
                        } else {
                            Side::Bottom
                        };
                        if let Some(of) = other {
                            let _ = self.land(pane, Landing::Split { of, side });
                        }
                    }
                    "page:new" => {
                        let to = self.page_names().len();
                        self.move_to_page(pane, to);
                    }
                    _ => {
                        if let Some(to) = verb.strip_prefix("page:").and_then(|i| i.parse().ok()) {
                            self.move_to_page(pane, to);
                        } else if let Some(own) = verb.strip_prefix(OWN) {
                            let _ = self.select(pane);
                            self.dirty.own.push((pane, own.to_string()));
                        } else if let Some(p) =
                            verb.strip_prefix("show:").and_then(|i| i.parse().ok())
                        {
                            let _ = self.select(p);
                        }
                    }
                }
            }
        }
        self.dirty.chrome = true;
    }
}

/// An entry that opens `entries` as a list of its own.
fn submenu(label: &str, entries: Vec<Entry>) -> Entry {
    Entry {
        label: label.to_string(),
        verb: None,
        kind: EntryKind::Submenu(entries),
        enabled: true,
        icon: None,
        key: None,
        aside: None,
        short: None,
    }
}
