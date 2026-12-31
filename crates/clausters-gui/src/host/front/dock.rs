//! **The dock under the one front**: a shell's routing and its door on the
//! wire, written once over what each platform's shell is.
//!
//! A shell is the dock's window, or a floating panel's: one surface of the
//! platform holding panes ([`crate::host::dock`]). What a shell keeps on
//! every platform is a [`Shell`] -- its layout, its scale, the panes behind
//! another's tab, the pointer's shape it shows and the modifiers held over
//! it -- with the platform's own part beside it (a desktop's window and
//! device, a page's canvas and the device once it resolved). The
//! [`Docked`] trait holds the two apart as [`Front`] does: its required
//! methods are what a platform does to a shell or a pane, and its provided
//! ones are the routing of an event to the pane it reaches or to the dock's
//! chrome, what a pane is told when the layout moves, what a hand asks of
//! the windows and the answers to `/gui_dock`.
//!
//! What stays each platform's: how a shell's surface comes up and is
//! drawn, what its size and its density are told by, and what closing the
//! dock means (a desktop's application quits with it, a page's has no
//! window of its own).

use std::collections::{HashMap, HashSet};

use serde_json::Value;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::keyboard::{Key, NamedKey};

use super::{Front, Mods};
use crate::host::dock::call::{self, Call};
use crate::host::dock::{Dock, Handed, Overlay, PaneFloat, PaneRect, Which};
use crate::host::frame::Batches;
use crate::host::pointer::Pointer;
use crate::host::{ClientId, Host, PointerKind, PointerMods};

/// **A shell**: the layout of its panes and what its window keeps of them,
/// with the platform's own part (`own`).
pub(crate) struct Shell<P> {
    pub(crate) layout: Dock,
    /// The window's density, which every pane is laid out at.
    pub(crate) scale: f32,
    /// The panes behind another's tab, told they are not seen.
    pub(crate) hidden: HashSet<i32>,
    /// The pointer's shape the window shows ([`Dock::pointer_shape`]).
    pub(crate) cursor: Pointer,
    /// The modifiers held over the window, as the platform last said them
    /// (`told`): a pane made while a key is held (Ctrl+N's new file) was
    /// not there to be told, so each is told again before a button or a
    /// key reaches it.
    pub(crate) mods: Mods,
    told: bool,
    /// The platform's part: the window, its surface, its device.
    pub(crate) own: P,
}

impl<P> Shell<P> {
    pub(crate) fn new(layout: Dock, scale: f32, own: P) -> Self {
        Self {
            layout,
            scale,
            hidden: HashSet::new(),
            cursor: Pointer::Default,
            mods: Mods::default(),
            told: false,
            own,
        }
    }
}

/// **Every shell of a front**: the dock's, once it opened, and natively a
/// floating panel for each window taken out of it. A page has no floating
/// panel: there a window taken out is a page of the dock of its own, which
/// the dock keeps ([`Dock::own_page`](crate::host::dock::Dock::own_page)).
pub(crate) struct Shells<P> {
    pub(crate) main: Option<Shell<P>>,
    pub(crate) floats: HashMap<i32, Shell<P>>,
    /// The windows taken out of the dock into windows of their own
    /// (natively), which stay out until they are put back.
    pub(crate) undocked: HashSet<i32>,
}

impl<P> Default for Shells<P> {
    fn default() -> Self {
        Self {
            main: None,
            floats: HashMap::new(),
            undocked: HashSet::new(),
        }
    }
}

impl<P> Shells<P> {
    pub(crate) fn get(&self, which: Which) -> Option<&Shell<P>> {
        match which {
            Which::Main => self.main.as_ref(),
            Which::Float(def) => self.floats.get(&def),
        }
    }

    pub(crate) fn get_mut(&mut self, which: Which) -> Option<&mut Shell<P>> {
        match which {
            Which::Main => self.main.as_mut(),
            Which::Float(def) => self.floats.get_mut(&def),
        }
    }

    /// Every shell, the dock's first.
    // read by the page's tick and its paste, which a desktop has no
    // counterpart of
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Shell<P>> {
        self.main.iter().chain(self.floats.values())
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Shell<P>> {
        self.main.iter_mut().chain(self.floats.values_mut())
    }

    /// Which shells there are, the dock's first.
    pub(crate) fn which(&self) -> Vec<Which> {
        let floats = self.floats.keys().map(|&def| Which::Float(def));
        self.main
            .iter()
            .map(|_| Which::Main)
            .chain(floats)
            .collect()
    }

    /// The shell `is` picks out (the one whose window an event came for).
    pub(crate) fn find(&self, is: impl Fn(&Shell<P>) -> bool) -> Option<Which> {
        if self.main.as_ref().is_some_and(&is) {
            return Some(Which::Main);
        }
        self.floats
            .iter()
            .find(|(_, s)| is(s))
            .map(|(&def, _)| Which::Float(def))
    }

    /// Whether window `def` is a pane of the dock.
    pub(crate) fn is_pane(&self, def: i32) -> bool {
        self.main.as_ref().is_some_and(|s| s.layout.holds(def))
    }

    /// The pane shell `which` has the keyboard going to.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn focus(&self, which: Which) -> Option<i32> {
        self.get(which).and_then(|s| s.layout.focus())
    }

    /// Whether a tab's tip is waiting for its time in some shell.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn waiting(&self) -> bool {
        self.iter().any(|s| s.layout.waiting())
    }
}

/// **A front with a dock**: what its platform does to a shell and to a
/// pane, and the dock's routing over it.
pub(crate) trait Docked: Front {
    /// The platform's part of a shell.
    type Own;

    /// Why a call that needs the dock is refused before it opened.
    const NO_DOCK: &'static str;

    /// Whether the dock's window closes with its last pane (a desktop's
    /// does; a page's canvas is the page's).
    const EMPTY_DOCK_CLOSES: bool;

    fn shells(&self) -> &Shells<Self::Own>;

    fn shells_mut(&mut self) -> &mut Shells<Self::Own>;

    /// The shells and the host at once, for what reads the one and writes
    /// the other.
    fn shells_and_host(&mut self) -> (&mut Shells<Self::Own>, &mut Host);

    /// Pane `def`'s texture at `w` x `h`, made again (and drawn whole) if
    /// it was not.
    fn pane_fit(&mut self, def: i32, w: u32, h: u32);

    /// Pane `def` shown (`seen`) or behind another's tab: a hidden tab is a
    /// covered window, with no tick and no frame, and drawn whole when it
    /// is seen again.
    fn pane_seen(&mut self, def: i32, seen: bool);

    /// Pane `def`'s frame drawn into its texture, if it asked for one.
    fn pane_frame(&mut self, def: i32);

    /// **What every picture of shell `which` is composed over**, the
    /// screen's and a capture's alike: each shown pane that asked for a frame
    /// draws it, and one that did not stands as it was drawn last. So a pane
    /// the screen would leave undrawn is undrawn in a capture too.
    fn draw_panes(&mut self, which: Which) {
        let shown: Vec<i32> = self
            .shells()
            .get(which)
            .map(|s| s.layout.placed().map(|(def, _)| def).collect())
            .unwrap_or_default();
        for def in shown {
            self.pane_frame(def);
        }
    }

    /// Shell `which`'s window comes forward, with the keyboard.
    fn shell_raise(&self, which: Which);

    /// Asks shell `which` for a frame.
    fn shell_redraw(&self, which: Which);

    /// Shows `pointer` over shell `which`'s window.
    fn shell_pointer(&mut self, which: Which, pointer: Pointer);

    /// **An event handed to pane `def`**, in its own pixels: what the
    /// platform's window would have said to it.
    fn pane_event(&mut self, lp: Self::Loop<'_>, def: i32, event: WindowEvent);

    /// **Window `def` moves into the dock (`into`) or out of it** into a
    /// floating panel, carrying what it keeps.
    fn move_window(&mut self, lp: Self::Loop<'_>, def: i32, into: bool) -> Result<(), String>;

    /// **Window `def` closed by a hand**, as its own close mark closes it:
    /// its owner asked first where it asks.
    fn close_by_hand(&mut self, lp: Self::Loop<'_>, def: i32);

    /// **Shell `which`'s picture at `path`**: the answer to send now, or
    /// none where the platform answers once the picture is written.
    fn shell_capture(
        &mut self,
        which: Which,
        seq: i32,
        path: String,
        from: ClientId,
    ) -> Result<Option<Value>, String>;

    /// A shell let go of: its window goes with it.
    fn shell_dropped(&mut self, _shell: Shell<Self::Own>) {}

    /// A floating panel's window says the title of the window in it.
    fn float_titled(&self, _def: i32, _title: &str) {}

    /// Where the dock's window is on the screen, where the platform says.
    fn dock_position(&self) -> Option<(i32, i32)> {
        None
    }

    /// The pointer moved over a shell, which may have a tab waiting for its
    /// tip.
    fn dock_hovered(&mut self) {}

    /// **Window `def` placed in shell `which`**: along an edge if it is the
    /// application's bar or footer, on a page of its own if it is an
    /// application, as a panel otherwise, at the shell's scale. A floating
    /// panel holds its one window.
    fn place_pane(&mut self, which: Which, def: i32) {
        let host = self.host();
        let (page, edge) = match which {
            Which::Main => (host.window_dock_page(def), host.window_dock_edge(def)),
            Which::Float(_) => (None, None),
        };
        let look = host.pane_look(def);
        let (shells, host) = self.shells_and_host();
        let Some(shell) = shells.get_mut(which) else {
            return;
        };
        match edge {
            Some((edge, h)) => {
                shell.layout.add_edge(def, edge, px(h, shell.scale));
            }
            None => {
                shell.layout.add_on(def, page.as_deref());
            }
        }
        shell.layout.describe(def, look);
        host.set_ui_scale(def, shell.scale);
    }

    /// **What the dock shows of pane `def` changed** (its title, whether it
    /// may be closed, its changes not kept, its tab's tip -- or anything a
    /// redefinition moved): its panel says it, and a floating panel's
    /// window its title too.
    fn retitle_pane(&mut self, def: i32) {
        let look = self.host().pane_look(def);
        let shells = self.shells_mut();
        if let Some(shell) = shells.floats.get_mut(&def) {
            let title = look.title.clone();
            shell.layout.describe(def, look);
            if let Some(title) = title {
                self.float_titled(def, &title);
            }
        } else if let Some(shell) = shells.main.as_mut()
            && shell.layout.holds(def)
        {
            shell.layout.describe(def, look);
        }
        self.settle_dock();
    }

    /// **Window `def` is no longer a pane**: the others share its room; a
    /// floating panel goes with it.
    fn unplace_pane(&mut self, def: i32) {
        let (shells, host) = self.shells_and_host();
        if let Some(float) = shells.floats.remove(&def) {
            return self.shell_dropped(float);
        }
        let Some(shell) = shells.main.as_mut() else {
            return;
        };
        if !shell.layout.remove(def) {
            return;
        }
        shell.hidden.remove(&def);
        host.set_popup_area(def, None);
        host.set_header_docked(def, None);
        // out of the dock, a window carves its own bar and speaks for itself
        host.set_status_away(def, false);
        host.set_status_voice(def, None);
        if Self::EMPTY_DOCK_CLOSES
            && shell.layout.panes().is_empty()
            && let Some(dock) = shells.main.take()
        {
            return self.shell_dropped(dock);
        }
        self.settle_dock();
    }

    /// **Shell `which` at the density `scale`**: its chrome measured
    /// again, an edge's pane at its height in the new pixels, each pane laid
    /// out at it.
    fn rescale_shell(&mut self, which: Which, scale: f32) {
        let (shells, host) = self.shells_and_host();
        let Some(shell) = shells.get_mut(which) else {
            return;
        };
        shell.scale = scale;
        shell.layout.set_metrics(host.metrics.resolved(scale));
        for def in shell.layout.panes() {
            if let Some((edge, h)) = host.window_dock_edge(def) {
                shell.layout.add_edge(def, edge, px(h, scale));
            }
            host.set_ui_scale(def, scale);
        }
    }

    /// **The pointer over shell `which`**, set on its window when it changed:
    /// the chrome under it, or the pane, says what a press does.
    fn point_shell(&mut self, which: Which) {
        let Some(shell) = self.shells().get(which) else {
            return;
        };
        let cursor = shell.layout.pointer_shape(|def| {
            self.hand(def)
                .map_or(Pointer::Default, |h| h.gestures.pointer())
        });
        if let Some(shell) = self.shells_mut().get_mut(which)
            && cursor != shell.cursor
        {
            shell.cursor = cursor;
            self.shell_pointer(which, cursor);
        }
    }

    /// **Pane `def` brought forward**: its page and its tab shown, and the
    /// window of the shell that holds it raised. Answers whether it is in
    /// one; a window that is not is the platform's to raise.
    fn raise_pane(&mut self, def: i32) -> bool {
        let Some(which) = self.shells().find(|s| s.layout.holds(def)) else {
            return false;
        };
        if let Some(shell) = self.shells_mut().get_mut(which) {
            // it is held, so there is nothing to refuse
            let _ = shell.layout.select(def);
        }
        self.settle_dock();
        self.shell_raise(which);
        true
    }

    /// The pointer of the shell window `def` is drawn in; answers whether it
    /// is in one ([`Front::shell_shows_pointer`]).
    /// **The pane under the pointer of pane `def`**, `at` in `def`'s own
    /// pixels: what a carry held by `def` is over, in that pane's pixels.
    /// `None` for a window in no shell, and over the shell's own chrome.
    fn pane_under(&self, def: i32, (x, y): (f64, f64)) -> Option<(i32, (f64, f64), Option<usize>)> {
        let shell = self.shells().find(|s| s.layout.holds(def))?;
        let layout = &self.shells().get(shell)?.layout;
        let r = layout.rect(def)?;
        layout.carried_at(x + f64::from(r.x), y + f64::from(r.y))
    }

    /// **What a carry from outside at `(x, y)` of shell `which` is over**
    /// ([`Dock::carried_at`]): a pane, or the tabs of the panel showing one.
    fn shell_carried_at(
        &self,
        which: Which,
        (x, y): (f64, f64),
    ) -> Option<(i32, (f64, f64), Option<usize>)> {
        self.shells().get(which)?.layout.carried_at(x, y)
    }

    /// **Marks the gap among the tabs where a carry would open one**, in the
    /// shell holding the pane it names, and takes any other mark away: one
    /// carry is under one pointer.
    fn show_carry_gap(&mut self, gap: Option<(i32, usize)>) {
        for which in self.shells().which() {
            let Some(shell) = self.shells_mut().get_mut(which) else {
                continue;
            };
            let here = gap.filter(|(pane, _)| shell.layout.holds(*pane));
            if shell.layout.set_carry_gap(here) {
                self.shell_redraw(which);
            }
        }
    }

    fn show_shell_pointer(&mut self, def: i32) -> bool {
        let shell = self.shells().find(|s| s.layout.holds(def));
        if let Some(which) = shell {
            self.point_shell(which);
        }
        shell.is_some()
    }

    /// **Every shell brought up to what changed in it**: every pane at the
    /// size of its place (a pane whose rectangle changed is resized and
    /// draws again whole), a pane behind another's tab told it is not seen
    /// and one shown again told it is, and a shell drawn if anything of it
    /// moved.
    ///
    /// Answers what a hand asked of the windows themselves -- the panes
    /// taken out of the dock, those closed, those put back -- for the caller
    /// to carry out ([`Docked::hand_over`]).
    fn settle_dock(&mut self) -> Handed {
        let mut handed = Handed::default();
        // what the bars show, carried out once the shells are let go
        let mut told = Vec::new();
        let mut fronted = Vec::new();
        let mut moved = false;
        for which in self.shells().which() {
            let (shells, host) = self.shells_and_host();
            let Some(shell) = shells.get_mut(which) else {
                continue;
            };
            // a panel's menu leads with what the window it is about does
            if let Some((def, at)) = shell.layout.take_menu_asked() {
                let own = host.header_entries(def);
                shell.layout.open_pane_menu(def, at, own);
            }
            let dirty = shell.layout.take_dirty();
            fronted.extend(shell.layout.fronted());
            let panes = shell.layout.panes();
            if dirty.floated {
                for def in self.host_mut().floated(None, None) {
                    if self.window_open(def) {
                        self.redraw(def);
                    }
                }
            }
            if dirty.layout {
                moved = true;
                for def in panes.iter().copied() {
                    let (shells, host) = self.shells_and_host();
                    let Some(shell) = shells.get_mut(which) else {
                        break;
                    };
                    // its popups go anywhere over the shell
                    host.set_popup_area(def, shell.layout.popup_area(def));
                    let shown = shell.layout.shown(def);
                    let rect = shell.layout.rect(def);
                    let flips = shown == shell.hidden.contains(&def);
                    if !self.window_open(def) {
                        continue;
                    }
                    if let Some(rect) = rect {
                        self.pane_fit(def, rect.w, rect.h);
                    }
                    if flips {
                        self.pane_seen(def, shown);
                        if let Some(shell) = self.shells_mut().get_mut(which) {
                            if shown {
                                shell.hidden.remove(&def);
                            } else {
                                shell.hidden.insert(def);
                            }
                        }
                    }
                }
            }
            if dirty.layout || dirty.chrome {
                // a pane with a header is told where its panel has it, in
                // the bar or under the tabs, which its neighbours move
                for def in panes {
                    let (shells, host) = self.shells_and_host();
                    let at = shells.get(which).and_then(|s| s.layout.docked(def));
                    if host.set_header_docked(def, at) && self.window_open(def) {
                        self.redraw(def);
                    }
                }
                self.shell_redraw(which);
            }
            let (shells, host) = self.shells_and_host();
            let Some(shell) = shells.get(which) else {
                continue;
            };
            if which == Which::Main {
                host.note_dock(&shell.layout, dirty.layout);
            }
            // the bar shows the menu of the application on the page shown
            told.extend(host.show_menus(&shell.layout));
            self.point_shell(which);
            handed.take(dirty);
        }
        self.apply_gesture_effects(told);
        // a pane that came forward is a window that did
        for (def, active) in fronted {
            if self.window_open(def) {
                self.activate(def, active);
            }
        }
        self.settle_status();
        if moved {
            self.tree_changed();
        }
        handed
    }

    /// **One bar for the dock**: a window along its bottom edge that carries
    /// a status bar is the dock's footer, and its bar is the dock's -- it
    /// speaks for the pane with the keyboard, and no other pane carves a
    /// band of its own ([`crate::host::status`]). A dock with no footer
    /// leaves each pane its own bar.
    fn settle_status(&mut self) {
        let (shells, host) = self.shells_and_host();
        let Some(shell) = shells.main.as_ref() else {
            return;
        };
        let panes = shell.layout.panes();
        let footer = panes.iter().copied().find(|&p| {
            shell.layout.edge_of(p) == Some(crate::host::dock::Edge::Bottom)
                && host.window_def(p).is_some_and(crate::host::status::shown)
        });
        // the pane with the keyboard, never an edge: a press on the bar or
        // the footer leaves the keyboard where the work is
        let voice = shell
            .layout
            .focused()
            .filter(|&p| shell.layout.edge_of(p).is_none() && shell.layout.holds(p));
        let mut moved = Vec::new();
        for pane in panes {
            let away = footer.is_some_and(|f| f != pane);
            if host.set_status_away(pane, away) {
                moved.push(pane);
            }
        }
        if let Some(footer) = footer
            && host.set_status_voice(footer, voice)
        {
            moved.push(footer);
        }
        for def in moved {
            if self.window_open(def) {
                self.redraw(def);
            }
        }
    }

    /// **What a hand asked of the windows of a shell**: each pane taken out
    /// gets a floating panel of its own, each one put back is a pane again,
    /// and each one closed closes as a window's own close mark would close
    /// it (its owner asked first where it asks); one asked to do something of
    /// its own does it, its tab shown by then.
    fn hand_over(&mut self, lp: Self::Loop<'_>, handed: Handed) {
        for def in handed.dismiss {
            if self.host_mut().close_popup(def) && self.window_open(def) {
                self.redraw(def);
            }
        }
        for (defs, into) in [(handed.out, false), (handed.back, true)] {
            for def in defs {
                if let Err(e) = self.move_window(lp, def, into) {
                    self.warn(&format!("dock: {e}"));
                }
            }
        }
        for (def, verb) in handed.own {
            self.perform_header(def, &verb);
        }
        for def in handed.close {
            self.close_by_hand(lp, def);
        }
    }

    /// **The pointer moved over a shell's window** to `position`: the pane
    /// it left told so, the pane it is over told where it is, in its own
    /// pixels.
    fn dock_moved(
        &mut self,
        lp: Self::Loop<'_>,
        which: Which,
        device_id: Option<winit::event::DeviceId>,
        position: winit::dpi::PhysicalPosition<f64>,
    ) {
        let Some(shell) = self.shells_mut().get_mut(which) else {
            return;
        };
        let motion = shell.layout.moved(position.x, position.y);
        if let Some(left) = motion.left {
            self.pane_event(lp, left, left_pane(device_id));
        }
        if let Some((def, (x, y))) = motion.to {
            let position = winit::dpi::PhysicalPosition::new(x, y);
            self.pane_event(
                lp,
                def,
                WindowEvent::PointerMoved {
                    device_id,
                    position,
                    primary: true,
                    source: winit::event::PointerSource::Mouse,
                },
            );
        }
        self.settle_dock();
        // a tab rested on waits for its tip
        self.dock_hovered();
    }

    /// **What the platform said of a shell's window**, handed to the pane
    /// it is about: the motion and the buttons to the pane under the
    /// pointer (or the one a press holds), the keys to the pane last pressed
    /// in, the modifiers to every pane. Answers whether it was one of
    /// these; what is the whole window's -- its size, its density, its
    /// frame -- is the platform's.
    fn dock_input(&mut self, lp: Self::Loop<'_>, which: Which, event: &WindowEvent) -> bool {
        let mac = self.on_mac();
        let Some(shell) = self.shells_mut().get_mut(which) else {
            return false;
        };
        let panes = shell.layout.panes();
        match event {
            WindowEvent::ModifiersChanged(mods) => {
                shell.mods.set(Mods::of(mods, mac));
                shell.told = true;
                for def in panes {
                    self.pane_event(lp, def, event.clone());
                }
            }
            // the pointers after the first are not followed, in a pane as in
            // a window of its own
            WindowEvent::PointerMoved { primary: false, .. }
            | WindowEvent::PointerEntered { primary: false, .. }
            | WindowEvent::PointerLeft { primary: false, .. }
            | WindowEvent::PointerButton { primary: false, .. } => {}
            WindowEvent::PointerMoved {
                device_id,
                position,
                ..
            }
            | WindowEvent::PointerEntered {
                device_id,
                position,
                ..
            } => self.dock_moved(lp, which, *device_id, *position),
            WindowEvent::PointerLeft { device_id, .. } => {
                if let Some(def) = shell.layout.left() {
                    let device_id = *device_id;
                    self.pane_event(lp, def, left_pane(device_id));
                }
                self.settle_dock();
            }
            WindowEvent::PointerButton {
                device_id,
                state,
                button,
                position,
                ..
            } => {
                // **A press is where it lands**: the platform need not have
                // said the pointer moved there first
                if *state == ElementState::Pressed {
                    self.dock_moved(lp, which, *device_id, *position);
                }
                let Some(shell) = self.shells_mut().get_mut(which) else {
                    return true;
                };
                // the primary button's press holds its pane until it comes up
                let pane = match (state, button.clone().mouse_button()) {
                    (ElementState::Pressed, Some(MouseButton::Left)) => shell.layout.pressed(),
                    (ElementState::Released, Some(MouseButton::Left)) => shell.layout.released(),
                    // a panel's bar or a page's tab opens its menu
                    (ElementState::Pressed, Some(MouseButton::Right))
                        if shell.layout.context_pressed() =>
                    {
                        None
                    }
                    // the middle button on a tab closes its window
                    (ElementState::Pressed, Some(MouseButton::Middle))
                        if shell.layout.middle_pressed() =>
                    {
                        None
                    }
                    _ => shell.layout.pointer(),
                };
                if let Some(def) = pane {
                    // in the pane's own pixels, as its motion is
                    let mut event = event.clone();
                    if let WindowEvent::PointerButton { position, .. } = &mut event
                        && let Some((x, y)) = shell.layout.local(def, position.x, position.y)
                    {
                        *position = winit::dpi::PhysicalPosition::new(x, y);
                    }
                    self.input_event(lp, which, def, event);
                }
                let handed = self.settle_dock();
                self.hand_over(lp, handed);
            }
            WindowEvent::MouseWheel { .. } => {
                if let Some(def) = shell.layout.pointer() {
                    self.input_event(lp, which, def, event.clone());
                }
            }
            // Escape takes down the dock's open menu before any pane hears it
            WindowEvent::KeyboardInput {
                event:
                    winit::event::KeyEvent {
                        logical_key: Key::Named(NamedKey::Escape),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } if shell.layout.menu().is_some() => {
                shell.layout.escape();
                self.settle_dock();
            }
            WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_) => {
                if let Some(def) = shell.layout.focus() {
                    self.input_event(lp, which, def, event.clone());
                }
            }
            _ => return false,
        }
        true
    }

    /// **A button or a key handed to pane `def`**, after the modifiers held
    /// now: whichever pane it reaches reads them as they are, though it was
    /// made, or shown, after they were pressed.
    fn input_event(&mut self, lp: Self::Loop<'_>, which: Which, def: i32, event: WindowEvent) {
        let told = self
            .shells()
            .get(which)
            .filter(|s| s.told)
            .map(|s| s.mods.get());
        if let (Some(bits), Some(hand)) = (told, self.hand(def)) {
            hand.mods.set(bits);
        }
        self.pane_event(lp, def, event);
    }

    /// **A call to the dock** (`/gui_dock`), carried out and answered to
    /// `from`: a move of the layout, a hand on the surface, the picture.
    fn dock_call(&mut self, lp: Self::Loop<'_>, from: ClientId, seq: i32, call: Call) {
        let refused = |e: String| ("command".to_string(), e);
        let captured = |answer: Result<Option<Value>, String>| match answer {
            Ok(Some(answer)) => Some(Ok(answer)),
            Ok(None) => None,
            Err(e) => Some(Err(("runtime".to_string(), e))),
        };
        let answer = match (self.shells().main.is_some(), call) {
            (_, Call::Undock(def))
                if self
                    .shells()
                    .main
                    .as_ref()
                    .is_some_and(|s| s.layout.stays(def)) =>
            {
                Err(refused(format!(
                    "window {def} stays in the dock: its window says dock_stay"
                )))
            }
            (_, Call::Undock(def)) => self
                .move_window(lp, def, false)
                .map(|()| self.dock_state())
                .map_err(refused),
            (_, Call::Dock(def)) => self
                .move_window(lp, def, true)
                .map(|()| self.dock_state())
                .map_err(refused),
            (
                _,
                Call::Pointer {
                    panel: Some(def), ..
                }
                | Call::Capture {
                    panel: Some(def), ..
                },
            ) if !self.shells().floats.contains_key(&def) => {
                Err(refused(format!("window {def} is not a floating panel")))
            }
            (
                _,
                Call::Pointer {
                    kind,
                    x,
                    y,
                    panel: Some(def),
                },
            ) => {
                let handed = self.dock_pointer(Which::Float(def), kind, x, y);
                self.hand_over(lp, handed);
                Ok(self.dock_state())
            }
            (
                _,
                Call::Capture {
                    path,
                    panel: Some(def),
                },
            ) => match captured(self.shell_capture(Which::Float(def), seq, path, from)) {
                Some(answer) => answer,
                None => return,
            },
            (false, _) => Err(("runtime".to_string(), Self::NO_DOCK.to_string())),
            (true, Call::Pointer { kind, x, y, .. }) => {
                let handed = self.dock_pointer(Which::Main, kind, x, y);
                self.hand_over(lp, handed);
                Ok(self.dock_state())
            }
            (true, Call::Capture { path, .. }) => {
                match captured(self.shell_capture(Which::Main, seq, path, from)) {
                    Some(answer) => answer,
                    None => return,
                }
            }
            (true, call) => {
                let answer = match self.shells_mut().main.as_mut() {
                    Some(shell) => shell.layout.apply(&call),
                    None => Ok(Value::Null),
                };
                self.settle_dock();
                answer.map(|_| self.dock_state())
            }
        };
        self.send(from, call::reply(seq, answer));
    }

    /// The dock as it stands, with the windows taken out of it.
    fn dock_state(&self) -> Value {
        let shells = self.shells();
        let state = shells
            .main
            .as_ref()
            .map_or_else(call::closed_state, |s| s.layout.state());
        // out: natively a window of its own, in a page a page of its own
        let mut out: Vec<i32> = shells.undocked.iter().copied().collect();
        if let Some(main) = shells.main.as_ref() {
            out.extend(main.layout.own_pages.keys().copied());
        }
        out.sort_unstable();
        let mut state = call::with_out(state, &out);
        // where the window is on the screen, on a desktop that says it
        if let Some((x, y)) = self.dock_position() {
            state["position"] = serde_json::json!([x, y]);
        }
        state
    }

    /// **A scripted hand on a shell's surface**, at `(x, y)` of it: the
    /// chrome takes what lands on it, and a pane what lands in it, at its own
    /// pixels, through the window's scripted pointer -- the hand the
    /// platform's pointer is.
    ///
    /// Answers what the hand asked of the windows ([`Docked::hand_over`]).
    fn dock_pointer(&mut self, which: Which, kind: PointerKind, x: f64, y: f64) -> Handed {
        let Some(shell) = self.shells_mut().get_mut(which) else {
            return Handed::default();
        };
        let layout = &mut shell.layout;
        let motion = layout.moved(x, y);
        let to = match kind {
            // a panel's bar opens its menu
            PointerKind::Context if layout.context_pressed() => None,
            PointerKind::Move | PointerKind::Context => motion.to.map(|(def, _)| def),
            PointerKind::Press => layout.pressed(),
            PointerKind::Release => layout.released(),
        };
        let local = to.and_then(|def| layout.local(def, x, y).map(|p| (def, p)));
        if let Some((def, (lx, ly))) = local {
            self.pointer(def, kind, lx, ly, PointerMods::default());
        }
        self.settle_dock()
    }
}

/// **What a shell draws over its panes**: its chrome, then the popups of
/// each shown pane, which float over the whole shell. `batches` is what
/// each pane drew its frame with.
pub(crate) fn picture<'a>(
    layout: &mut Dock,
    batches: impl Fn(i32) -> Option<&'a Batches>,
    host: &Host,
    clock: Option<f64>,
) -> Overlay {
    let shown: Vec<i32> = layout.placed().map(|(def, _)| def).collect();
    let floats: Vec<PaneFloat<'_>> = shown
        .into_iter()
        .filter_map(|def| {
            let batches = batches(def)?;
            Some(PaneFloat {
                pane: def,
                layers: &batches.float,
                keys: host.popup(def).is_some(),
                dialog: host.dialog(def).is_some(),
                views: batches.dialog_copy().map(|c| (c.card, c.rects)),
            })
        })
        .collect();
    layout.picture(&host.theme, &floats, clock)
}

/// Every shown pane's texture with its place; `view` is the texture each
/// pane draws into.
pub(crate) fn pane_views<'a>(
    layout: &Dock,
    view: impl Fn(i32) -> Option<&'a wgpu::TextureView>,
) -> Vec<(PaneRect, &'a wgpu::TextureView)> {
    layout
        .placed()
        .filter_map(|(def, rect)| view(def).map(|view| (rect, view)))
        .collect()
}

/// The dialog layer of every shown pane whose dialog holds heavy views, by
/// pane ([`crate::host::frame::Batches::dialog_copy`]).
pub(crate) fn dialog_views<'a>(
    layout: &Dock,
    batches: impl Fn(i32) -> Option<&'a Batches>,
) -> Vec<(i32, &'a wgpu::TextureView)> {
    layout
        .placed()
        .filter_map(|(def, _)| Some((def, batches(def)?.dialog_copy()?.view)))
        .collect()
}

/// A window's declared height, in logical pixels, at the shell's scale.
pub(crate) fn px(logical: u32, scale: f32) -> u32 {
    (logical as f32 * scale).round().max(1.0) as u32
}

/// **What a pane hears when the pointer leaves it** for another pane or
/// the dock's own chrome: the pointer left, from nowhere in particular.
fn left_pane(device_id: Option<winit::event::DeviceId>) -> WindowEvent {
    WindowEvent::PointerLeft {
        device_id,
        position: None,
        primary: true,
        kind: winit::event::PointerKind::Mouse,
    }
}
