//! **The dock**: several windows drawn into one surface, each in a
//! rectangle of it -- one window of the platform holding every window the
//! host opens, natively and in a page alike.
//!
//! A window in a dock is a **pane**. It keeps everything a window of its
//! own has -- its def, its instance, its history, its gesture machine, its
//! replies -- and loses only the surface: its frames are drawn into a texture
//! of its own on the dock's device ([`Gpu::pane`](crate::gpu::Gpu)),
//! through the very passes a window's frame takes, and the dock copies
//! each texture into its place in the surface it presents ([`Composer`]).
//! So a pane's picture is the picture the same window would show on its own,
//! at the same size, by construction.
//!
//! What is shared by the fronts:
//!
//! - [`tree`] is the layout as data: splits whose leaves are groups of
//!   tabs, the moves over it, and the JSON it is saved as.
//! - [`Dock`] measures that layout and holds the hand: where each pane
//!   and each tab strip is, which pane the pointer is over, what a press
//!   holds until its release (a pane, a divider, a tab being dragged) and
//!   which pane the keyboard goes to. Pure logic, with no device and no
//!   window; it also draws its own chrome (`chrome`).
//! - [`call`] is the wire's door to it (`/gui_dock`): the layout read and
//!   restored, the moves a hand makes, by name.
//! - [`Composer`] is the copy of every shown pane into the surface with the
//!   chrome over it, and a picture of the whole read back (the dock's
//!   capture).
//!
//! A pane behind another's tab is not drawn and is told it is not seen, as a
//! covered window is; it keeps its def, its state and whatever it plays.
//!
//! **One dock, two kinds of leaf** ([`Leaves`]). Nothing above names a
//! window: what ties a dock to whole windows is only that its leaves are
//! windows, each drawn into a texture and composed. The same dock stands
//! inside one window as a container (`dock` in a GuiDef), its leaves the
//! subtrees of that window (an application's work and its panels),
//! laid out in the rectangles it measures and drawn by the window's own
//! frame. The host's `--dock` is this element at the root, over windows.

use std::collections::{BTreeMap, HashMap, HashSet};

use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::{Theme, over};

use crate::gpu::Gpu;
use crate::host::frame::{Copier, Shifts};
use crate::host::frame::{Readback, read_back, read_target};
use crate::host::widget::size::control_box;
use crate::painter::Painter;
use crate::view::Target;

mod bar;
pub mod call;
mod chrome;
mod edges;
mod pages;
pub mod tree;
pub mod within;

pub use crate::host::graphics::bar::Part as BarPart;
pub use bar::{MenuAt, Target as MenuTarget};
pub use edges::{DialogPlace, Edge, Overlay, PaneFloat};
pub use pages::PagePart;
pub use tree::{Group, Node, Path, Side};

/// **The color between two panes**: the theme's `separator` role over its
/// `background`, what the dock clears its surface to before it copies the
/// panes in. A clear does not blend, so a translucent separator is laid
/// over the ground it is meant to be seen on first.
pub(crate) fn divider_color(theme: &Theme) -> wgpu::Color {
    let [r, g, b, a] = over(theme.separator, theme.background);
    wgpu::Color {
        r: f64::from(r),
        g: f64::from(g),
        b: f64::from(b),
        a: f64::from(a),
    }
}

/// A pane's rectangle in the dock's surface, in device pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl PaneRect {
    /// Whether the point `(x, y)` of the surface is inside.
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= f64::from(self.x)
            && y >= f64::from(self.y)
            && x < f64::from(self.x + self.w)
            && y < f64::from(self.y + self.h)
    }

    /// The same rectangle, as the drawing base measures one.
    pub fn rect(&self) -> Rect {
        Rect::new(self.x as f32, self.y as f32, self.w as f32, self.h as f32)
    }
}

/// Where a pointer's motion goes: the pane it reaches, with the point in the
/// pane's own pixels, and the pane it left on the way, if it left one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub to: Option<(i32, (f64, f64))>,
    pub left: Option<i32>,
}

/// What changed in the dock since a front last asked ([`Dock::take_dirty`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dirty {
    /// Where the panes are, or which of them are shown: every pane is put at
    /// its place again, and the dock is drawn.
    pub layout: bool,
    /// Only the dock's own chrome (a tab lit under the pointer, where a
    /// dragged tab would land): the dock is drawn, and no pane.
    pub chrome: bool,
    /// Panes dragged out of the dock and let go there: the front gives each
    /// a window of its own ([`Landing::Out`]), or picked out of it in a
    /// panel's menu.
    pub out: Vec<i32>,
    /// Panes a hand closed (a tab's close mark, the panel's, its menu): the
    /// front closes each window as its own close mark would.
    pub close: Vec<i32>,
    /// Panes a floating panel's menu asked back into the dock
    /// ([`Dock::floating`]): the front moves each back.
    pub back: Vec<i32>,
    /// Panes whose open list a press elsewhere took down: the front closes
    /// each one's popups, as a press beside a list does in a window.
    pub dismiss: Vec<i32>,
    /// The dock's own menu opened: the last floating thing opened wins, so
    /// the front takes down what the panes float.
    pub floated: bool,
    /// **A panel's menu asked for**: the pane it is about and where it
    /// opens. The host's dock shows it itself ([`Dock::open_pane_menu`]), a
    /// dock inside a window in the window's popup layer
    /// ([`Dock::pane_menu`]).
    pub menu: Option<(i32, bar::MenuAt)>,
    /// **Verbs picked that are a pane's own** ([`Dock::pane_menu`]), each
    /// with its pane: the front has the pane's header element perform it.
    pub own: Vec<(i32, String)>,
}

/// **Which shell** a front means: the dock's, or the floating panel of a
/// window taken out of it ([`Dock::floating`]), named by that window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Main,
    Float(i32),
}

/// What a hand asked of the windows of the shells, gathered from each one's
/// [`Dirty`] for the front to carry out: the panes taken out, those closed,
/// those put back, and what one was asked to do itself.
#[derive(Debug, Default)]
pub struct Handed {
    pub out: Vec<i32>,
    pub close: Vec<i32>,
    pub back: Vec<i32>,
    pub dismiss: Vec<i32>,
    pub own: Vec<(i32, String)>,
}

impl Handed {
    /// Adds what one shell's hand asked.
    pub fn take(&mut self, dirty: Dirty) {
        self.out.extend(dirty.out);
        self.close.extend(dirty.close);
        self.back.extend(dirty.back);
        self.dismiss.extend(dirty.dismiss);
        self.own.extend(dirty.own);
    }
}

/// A group of tabs as measured: its tab strip and the body its shown pane
/// fills.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupPlace {
    pub path: Path,
    pub strip: Rect,
    pub body: PaneRect,
    /// The strip and the body together: where a pane that fills its
    /// panel's bar with its own tools ([`Dock::fills_bar`]) is drawn.
    pub whole: PaneRect,
    pub panes: Vec<i32>,
    pub active: usize,
    /// Whether it is folded to its bar: its panes are not shown.
    pub folded: bool,
}

/// **What a dock shows of a window on its panel**: its title, whether it is
/// a document (a tab even alone), whether it fills its panel's header with
/// tools of its own, whether it may be closed, whether its work has changes
/// not kept, its tab's tip, and whether its panel may fold. A front reads it of the window
/// ([`crate::host::Host::pane_look`]) as the pane opens and whenever the
/// window says any of it changed, and hands it over whole
/// ([`Dock::describe`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaneLook {
    pub title: Option<String>,
    pub tab: bool,
    pub header: bool,
    pub closable: bool,
    pub modified: bool,
    pub tip: Option<String>,
    /// The icon its application's page tab leads with (`dock_icon`).
    pub icon: Option<String>,
    /// Whether its panel may fold to its bar (`dock_fold`).
    pub fold: bool,
    /// Whether its panel stays in this dock (`dock_stay`): no other page,
    /// no window of its own.
    pub stay: bool,
    /// **Whether its window is a dock of its own** (a `dock` element): its
    /// panels have their bars, and the pane, a panel of the host's dock, has
    /// none, so a panel has one header.
    pub docked: bool,
}

pub use super::header::{Band, Docked};

/// A divider as measured: the gap between part `before` and the next of the
/// split at `split`, and what the parts of that split measure along it.
#[derive(Clone, Debug, PartialEq)]
pub struct DividerPlace {
    pub split: Path,
    pub before: usize,
    pub rect: Rect,
    /// Whether the split is a row: the divider stands upright and is dragged
    /// sideways.
    pub row: bool,
    /// Every part's length along the split, in device pixels.
    pub lengths: Vec<f32>,
}

/// Where a dragged tab would land ([`Dock`]'s hand), and what it would do
/// there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Landing {
    /// Among the tabs of the group holding `of`, before the tab at `at`.
    Join { of: i32, at: Option<usize> },
    /// On `side` of the group holding `of`, a group of its own.
    Split { of: i32, side: Side },
    /// Out of the dock: a window of its own, which only a front can open, so
    /// the dock says so ([`Dirty::out`]) rather than moving anything.
    Out,
    /// Onto the page at this index, leaving the page shown: a column of its
    /// own there. One past the last page is a new page holding it alone.
    Page(usize),
}

/// What a press is holding.
#[derive(Clone, Debug, PartialEq)]
enum Grip {
    /// A pane: every motion and the release go to it.
    Pane(i32),
    /// A divider, pressed at `from` (along its axis) with the parts it
    /// stands between that long.
    Divider { place: DividerPlace, from: f64 },
    /// A tab, pressed at `from`; dragged once it has moved past a few
    /// pixels, with where it would land. `group` when the panel's grip (or
    /// its title) was pressed: the whole group moves, `pane` its shown one.
    Tab {
        pane: i32,
        group: bool,
        from: (f64, f64),
        dragging: bool,
        landing: Option<(Landing, Rect)>,
    },
}

/// What the pointer is over that the chrome lights.
#[derive(Clone, Debug, PartialEq)]
enum Hot {
    /// A part of a panel's bar.
    Bar(Path, BarPart),
    Divider(usize),
    /// A part of the page strip.
    Page(PagePart),
}

/// How far a pressed tab moves before it is dragged rather than chosen.
const DRAG_PX: f64 = 6.0;

/// How long the pointer rests on a tab before its tip shows: a pane's own
/// tips' wait.
const TIP_MS: f64 = 600.0;

/// The share of a group's body, from each edge, where a dragged tab splits it
/// rather than joining it.
const EDGE: f32 = 0.25;

/// **What a dock's leaves are.**
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Leaves {
    /// Whole windows, each drawn into a texture of its own and composed:
    /// the host's dock (`--dock`), with its pages, its edges and windows
    /// taken out of it.
    #[default]
    Windows,
    /// Subtrees of one window, laid out in the rectangles the dock measures
    /// inside that window's own frame: an application's work and its
    /// panels. A panel belongs to its dock, so there is no page, no edge
    /// and no way out of it.
    Subtrees,
}

/// **The arrangement of the panes, and where the hand is among them.**
#[derive(Clone, Debug)]
pub struct Dock {
    /// What its leaves are.
    leaves: Leaves,
    /// Where its area starts in the surface it is drawn on: the window's
    /// corner for the host's dock, the container's corner for a dock inside
    /// a window.
    origin: (u32, u32),
    /// **The leaves drawn with no bar**: the work of a dock inside a window,
    /// which is no panel: it neither folds nor closes, is never dragged,
    /// and nothing joins its group.
    bare: HashSet<i32>,
    /// What a dock inside a window keeps of its leaves beside the layout
    /// ([`within`]).
    within: within::Within,
    /// The shown page's layout: splits and groups of tabs ([`tree`]).
    tree: Node,
    /// **The pages**: each a name and its layout. The shown one's layout is
    /// `tree`, and its entry here holds an empty one meanwhile.
    pages: Vec<(String, Node)>,
    /// Which page is shown.
    page: usize,
    /// **The panes that are applications** (their window names a
    /// `dock_page`), each with that name: each on a page of its own, which
    /// holds it alone.
    apps: HashMap<i32, String>,
    /// Every pane the dock holds, in the order they came: on the shown page,
    /// on another, or on none -- a pane no page names is kept, and shown
    /// again by putting it on one.
    members: Vec<i32>,
    /// What the layout measures to at this size.
    groups: Vec<GroupPlace>,
    dividers: Vec<DividerPlace>,
    /// The surface's size, in device pixels.
    size: (u32, u32),
    /// The size roles at the dock's density: the divider, the tab strip, the
    /// text of the tabs.
    metrics: Metrics,
    /// Each pane's tab title.
    titles: HashMap<i32, String>,
    /// The icon each application's page tab leads with (`dock_icon`).
    icons: HashMap<i32, String>,
    /// The panes that are documents, shown as a tab even alone
    /// ([`Dock::set_tab`]).
    tabbed: HashSet<i32>,
    /// **Where a panel opens** (`panel_home`): among the tabs of this pane's
    /// group, when it is on the page the panel lands on; a column of its own
    /// otherwise, or with none.
    pub(crate) panel_home: Option<i32>,
    /// The panes that fill their panel's header with tools of their own
    /// ([`Dock::set_header`]).
    headed: HashSet<i32>,
    /// The panes their owner says may not be closed ([`Dock::set_closable`]).
    fixed: HashSet<i32>,
    /// The panes whose panel may fold to its bar ([`PaneLook::fold`]).
    folds: HashSet<i32>,
    /// The panes whose panels stay in this dock (`dock_stay`).
    stays: HashSet<i32>,
    /// **The page each pane taken out of the dock is on** ([`Dock::own_page`]),
    /// by its name: gone with the pane when nothing else is on it.
    pub(crate) own_pages: HashMap<i32, String>,
    /// The panes whose work has changes not kept: a dot on the tab.
    modified: HashSet<i32>,
    /// Each pane's tab tip.
    tips: HashMap<i32, String>,
    /// The tab the pointer rests on, and since when (the front's clock,
    /// unread until its first tick): its tip shows once it has rested.
    rest: Option<(i32, Option<f64>)>,
    /// The tab whose tip shows.
    tip: Option<i32>,
    /// **Where a carry would open a tab**: the gap among the tabs of the
    /// panel showing this pane, marked while it is there
    /// ([`Dock::set_carry_gap`]).
    carry_gap: Option<(i32, usize)>,
    /// Where the pointer is, in the surface's pixels.
    at: Option<(f64, f64)>,
    /// The pane the pointer is over, with no button held.
    pointer: Option<i32>,
    /// What a press holds until its release -- a drag owns the pointer, in a
    /// pane as in a window, and on the dock's chrome too.
    grip: Option<Grip>,
    /// What the chrome lights under the pointer.
    hot: Option<Hot>,
    /// The pane the keyboard goes to: the one last pressed in.
    focus: Option<i32>,
    /// Whether each pane was shown when their owners were last told
    /// ([`Dock::fronted`]), and which had the keyboard.
    told: BTreeMap<i32, bool>,
    told_focus: Option<i32>,
    /// **The menu open over the dock**: a panel's or a page's.
    menu: Option<bar::DockMenu>,
    /// A floating panel's: one window taken out of the dock, with its bar
    /// and no pages ([`Dock::floating`]).
    floating: bool,
    /// **The panes along the dock's edges** ([`Edge`]), in the order they
    /// came, each with its height in device pixels: on every page, outside
    /// the panels, no bar of their own.
    edges: Vec<(i32, Edge, u32)>,
    /// Where the edge panes are, as measured.
    edge_places: Vec<(i32, PaneRect)>,
    /// **What the panes draw over the dock** past their own rectangles --
    /// their open lists, their tips -- as the last picture placed it
    /// ([`edges::Float`]).
    overlays: Vec<edges::Float>,
    /// Where the dock's own menu and tab tips came in
    /// ([`crate::host::motion`]).
    entrance: crate::host::motion::Entrance,
    dirty: Dirty,
}

impl Dock {
    /// An empty dock of `size`, laid out with `metrics` (already resolved at
    /// the dock's density).
    pub fn new(size: (u32, u32), metrics: Metrics) -> Self {
        Self {
            leaves: Leaves::Windows,
            origin: (0, 0),
            bare: HashSet::new(),
            within: Default::default(),
            tree: Node::default(),
            pages: vec![(FIRST_PAGE.to_string(), Node::default())],
            page: 0,
            apps: HashMap::new(),
            members: Vec::new(),
            groups: Vec::new(),
            dividers: Vec::new(),
            size,
            metrics,
            titles: HashMap::new(),
            icons: HashMap::new(),
            tabbed: HashSet::new(),
            panel_home: None,
            headed: HashSet::new(),
            fixed: HashSet::new(),
            folds: HashSet::new(),
            stays: HashSet::new(),
            own_pages: HashMap::new(),
            modified: HashSet::new(),
            tips: HashMap::new(),
            rest: None,
            tip: None,
            carry_gap: None,
            at: None,
            pointer: None,
            told: BTreeMap::new(),
            told_focus: None,
            grip: None,
            hot: None,
            focus: None,
            menu: None,
            floating: false,
            edges: Vec::new(),
            edge_places: Vec::new(),
            overlays: Vec::new(),
            entrance: Default::default(),
            dirty: Dirty::default(),
        }
    }

    /// **A floating panel**: the window of a pane taken out of the dock,
    /// which keeps the bar it had as a panel -- its title, its menu, its
    /// close mark -- so it still reads as one, and its menu is the way back
    /// into the dock. It has no pages and no grip: there is nothing in it
    /// to drag a panel to.
    pub fn floating(size: (u32, u32), metrics: Metrics) -> Self {
        Self {
            floating: true,
            ..Self::new(size, metrics)
        }
    }

    /// **A dock inside a window**, over subtrees of it ([`Leaves::Subtrees`]),
    /// laid out with `metrics`; its area is given as the window places it
    /// ([`Dock::set_area`]).
    pub fn within(metrics: Metrics) -> Self {
        Self {
            leaves: Leaves::Subtrees,
            ..Self::new((0, 0), metrics)
        }
    }

    /// What its leaves are.
    pub fn leaves(&self) -> Leaves {
        self.leaves
    }

    /// **The dock's area**, in the surface's pixels: where it starts and its
    /// size. Answers whether either changed, and measures the layout again
    /// when one did.
    pub fn set_area(&mut self, area: PaneRect) -> bool {
        let (origin, size) = ((area.x, area.y), (area.w, area.h));
        if self.origin == origin && self.size == size {
            return false;
        }
        self.origin = origin;
        self.size = size;
        self.arrange();
        true
    }

    /// The dock's area as a rectangle of the surface.
    pub fn area(&self) -> Rect {
        Rect::new(
            self.origin.0 as f32,
            self.origin.1 as f32,
            self.size.0 as f32,
            self.size.1 as f32,
        )
    }

    /// **Says whether leaf `def_id` is drawn with no bar** (the work of a
    /// dock inside a window).
    pub fn set_bare(&mut self, def_id: i32, bare: bool) {
        let changed = if bare {
            self.bare.insert(def_id)
        } else {
            self.bare.remove(&def_id)
        };
        if changed {
            self.arrange();
        }
    }

    /// Whether leaf `def_id` is drawn with no bar ([`Dock::set_bare`]).
    pub fn is_bare(&self, def_id: i32) -> bool {
        self.bare.contains(&def_id)
    }

    /// Whether this is a floating panel's ([`Dock::floating`]).
    pub fn is_floating(&self) -> bool {
        self.floating
    }

    /// **The height of a panel's bar**, in device pixels: what a floating
    /// panel's window adds to its window's own height.
    pub fn bar_height(&self) -> u32 {
        self.strip_h()
    }

    /// Every pane the dock holds, in the order they came: shown, behind a
    /// tab, or on another page.
    pub fn panes(&self) -> Vec<i32> {
        let edges = self.edges.iter().map(|&(id, ..)| id);
        self.members.iter().copied().chain(edges).collect()
    }

    /// Whether `def_id` is a pane here.
    pub fn holds(&self, def_id: i32) -> bool {
        self.members.contains(&def_id) || self.edge_of(def_id).is_some()
    }

    /// Whether pane `def_id` is shown: the chosen tab of its group, or a
    /// pane along an edge.
    pub fn shown(&self, def_id: i32) -> bool {
        self.edge_of(def_id).is_some()
            || self
                .groups
                .iter()
                .any(|g| !g.folded && g.panes.get(g.active) == Some(&def_id))
    }

    /// **The panes that came to the front since the last call, or went from
    /// it** (`false`): shown or put behind another tab or page, and the one
    /// the keyboard went to. It is what a window of its own would be told by
    /// the desktop as a hand goes from one to another. A pane new here is
    /// not one that came back.
    pub(crate) fn fronted(&mut self) -> Vec<(i32, bool)> {
        let now: BTreeMap<i32, bool> = (self.panes().into_iter())
            .map(|pane| (pane, self.shown(pane)))
            .collect();
        if now == self.told && self.focus == self.told_focus {
            return Vec::new();
        }
        let told = std::mem::replace(&mut self.told, now);
        let mut out: Vec<(i32, bool)> = (self.told.iter())
            .filter(|&(pane, shown)| told.get(pane).is_some_and(|was| was != shown))
            .map(|(&pane, &shown)| (pane, shown))
            .collect();
        // what went is told before what came
        out.sort_by_key(|&(_, shown)| shown);
        let was = std::mem::replace(&mut self.told_focus, self.focus);
        if let Some(pane) = self.focus.filter(|_| was != self.focus)
            && told.get(&pane) == Some(&true)
            && self.told.get(&pane) == Some(&true)
        {
            out.push((pane, true));
        }
        out
    }

    /// The surface's size.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The size roles the dock is laid out with.
    pub fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    /// The layout.
    pub fn tree(&self) -> &Node {
        &self.tree
    }

    /// The groups as measured.
    pub fn groups(&self) -> &[GroupPlace] {
        &self.groups
    }

    /// The dividers as measured.
    pub fn dividers(&self) -> &[DividerPlace] {
        &self.dividers
    }

    /// Pane `def_id`'s tab title: what it was given, or its id.
    pub fn title(&self, def_id: i32) -> String {
        self.titles
            .get(&def_id)
            .cloned()
            .unwrap_or_else(|| def_id.to_string())
    }

    /// Names pane `def_id`'s tab.
    pub fn set_title(&mut self, def_id: i32, title: String) {
        if self.titles.get(&def_id) != Some(&title) {
            self.titles.insert(def_id, title);
            self.dirty.chrome = true;
        }
    }

    /// **Says whether pane `def_id` is a document** (`tab`): its panel shows
    /// it as a tab even when it is the panel's only window, where a panel
    /// of one window that is not shows a bar with its title.
    pub fn set_tab(&mut self, def_id: i32, tab: bool) {
        let changed = if tab {
            self.tabbed.insert(def_id)
        } else {
            self.tabbed.remove(&def_id)
        };
        if changed {
            // a pane with tools of its own fills the bar or stands under it
            self.dirty.layout |= self.headed.contains(&def_id);
            self.dirty.chrome = true;
        }
    }

    /// **Says whether pane `def_id` has a strip of tools for its panel's
    /// header** (`header`): alone in its panel it is drawn over the panel's
    /// whole rectangle, its header band under the bar, and the bar leaves it
    /// the middle -- the dock draws the grip and its buttons, and the pane
    /// its tools between them ([`Dock::docked`]). Where the panel shows tabs
    /// the pane is under the bar, and its tools in a row of its own.
    pub fn set_header(&mut self, def_id: i32, header: bool) {
        let changed = if header {
            self.headed.insert(def_id)
        } else {
            self.headed.remove(&def_id)
        };
        if changed {
            self.dirty.layout = true;
        }
    }

    /// **Hands over what the dock shows of pane `def_id`** ([`PaneLook`]).
    pub fn describe(&mut self, def_id: i32, look: PaneLook) {
        if let Some(title) = look.title {
            self.set_title(def_id, title);
        }
        self.set_tab(def_id, look.tab);
        self.set_header(def_id, look.header);
        self.set_closable(def_id, look.closable);
        self.set_fold(def_id, look.fold);
        if look.stay {
            self.stays.insert(def_id);
        } else {
            self.stays.remove(&def_id);
        }
        let modified = if look.modified {
            self.modified.insert(def_id)
        } else {
            self.modified.remove(&def_id)
        };
        let tip = match look.tip {
            Some(t) => self.tips.insert(def_id, t.clone()).as_ref() != Some(&t),
            None => self.tips.remove(&def_id).is_some(),
        };
        let icon = match look.icon {
            Some(i) => self.icons.insert(def_id, i.clone()).as_ref() != Some(&i),
            None => self.icons.remove(&def_id).is_some(),
        };
        if modified || tip || icon {
            self.dirty.chrome = true;
        }
        if self.leaves == Leaves::Windows {
            self.set_bare(def_id, look.docked);
        }
    }

    /// Whether pane `def_id`'s work has changes not kept.
    pub(crate) fn is_modified(&self, def_id: i32) -> bool {
        self.modified.contains(&def_id)
    }

    /// **Says whether pane `def_id` may be closed** (`closable`): its owner's
    /// say. One that may not has no close mark on its tab or its bar, no
    /// Close in its panel's menu, and is left open by Close the other tabs
    /// -- the post window of an editor, which nothing could open again.
    pub fn set_closable(&mut self, def_id: i32, closable: bool) {
        let changed = if closable {
            self.fixed.remove(&def_id)
        } else {
            self.fixed.insert(def_id)
        };
        if changed {
            self.dirty.chrome = true;
        }
    }

    /// **Says whether pane `def_id`'s panel may fold to its bar**
    /// (`dock_fold`): its owner's say. Off by default, and a panel whose
    /// pane stops saying so opens.
    pub fn set_fold(&mut self, def_id: i32, fold: bool) {
        let changed = if fold {
            self.folds.insert(def_id)
        } else {
            self.folds.remove(&def_id)
        };
        if !changed {
            return;
        }
        self.dirty.chrome = true;
        if !fold
            && let Some(path) = self.group_path(def_id)
            && self.fold_at(&path, false)
        {
            self.arrange();
        }
    }

    /// **Whether `group`'s bar shows the fold mark**: its shown pane says
    /// it may fold (`dock_fold`) and it stands in a column.
    pub(crate) fn shows_fold(&self, group: &GroupPlace) -> bool {
        !self.floating
            && group
                .panes
                .get(group.active)
                .is_some_and(|p| self.folds.contains(p))
            && self.in_column_at(&group.path)
    }

    /// Whether pane `def_id` may be closed ([`Dock::set_closable`]).
    pub fn closable(&self, def_id: i32) -> bool {
        !self.fixed.contains(&def_id)
    }

    /// **Whether pane `def_id`'s panel stays in this dock** (`dock_stay`): it
    /// is moved to no other page and into no window of its own.
    pub fn stays(&self, def_id: i32) -> bool {
        self.stays.contains(&def_id)
    }

    /// **Whether pane `def_id` fills the bar of its panel `group`**: it has
    /// a strip of tools ([`Dock::set_header`]) and the bar shows no tabs.
    /// The one answer to where the pane is drawn, what the bar shows and
    /// where the tools go.
    pub(crate) fn fills_bar(&self, group: &GroupPlace, def_id: i32) -> bool {
        self.headed.contains(&def_id) && !self.is_tabbed(group)
    }

    /// Whether the bar of `group` shows tabs: a floating panel, a window of
    /// its own, never does.
    pub(crate) fn is_tabbed(&self, group: &GroupPlace) -> bool {
        !self.floating && self.shows_tabs(&group.panes)
    }

    /// **Where the header of pane `def_id` is** ([`Docked`]): in its panel's
    /// bar -- the bar's height and, in the pane's pixels, the room it keeps at
    /// its start (the grip) and at its end (the buttons) -- or in a row under
    /// its tabs, which it is behind another's tab too, so a tab brought to the
    /// front moves nothing. `None` for a pane with no strip of tools, or in no
    /// panel of the page shown.
    pub fn docked(&self, def_id: i32) -> Option<Docked> {
        let group = self.groups.iter().find(|g| g.panes.contains(&def_id))?;
        if !self.headed.contains(&def_id) {
            return None;
        }
        if !self.fills_bar(group, def_id) {
            return Some(Docked::UnderTabs);
        }
        let (from, to) = self.slot(group);
        Some(Docked::Bar(Band {
            h: group.strip.h,
            left: from - group.strip.x,
            right: group.strip.x + group.strip.w - to,
        }))
    }

    /// Whether a panel holding `panes` shows them as tabs: several, or one
    /// that is a document.
    pub(crate) fn shows_tabs(&self, panes: &[i32]) -> bool {
        panes.len() > 1 || panes.iter().any(|p| self.tabbed.contains(p))
    }

    /// The pane whose tab is under `(x, y)`, its close mark included.
    fn tab_at(&self, x: f64, y: f64) -> Option<i32> {
        match self.bar_at(x, y)? {
            (g, BarPart::Tab(i) | BarPart::TabClose(i)) => self.groups[g].panes.get(i).copied(),
            _ => None,
        }
    }

    /// **The pointer rests on `pane`'s tab, or on none**: a tab moved onto
    /// starts its wait, and the tip shown goes as the pointer leaves it.
    fn rest_on(&mut self, pane: Option<i32>) {
        if self.rest.map(|(p, _)| p) == pane {
            return;
        }
        self.rest = pane.map(|p| (p, None));
        if self.tip.take().is_some() {
            self.dirty.chrome = true;
        }
    }

    /// **Whether a tab's tip is waiting for its time** -- what keeps a
    /// front's clock coming back ([`Dock::elapsed`]).
    ///
    /// **Not while a menu is open**, the dock's own or one a pane floats
    /// over it: nothing passive opens over a menu.
    pub fn waiting(&self) -> bool {
        self.tip.is_none()
            && self.menu.is_none()
            && !self.overlays.iter().any(|o| o.keys)
            && self
                .rest
                .is_some_and(|(p, _)| self.tips.get(&p).is_some_and(|t| !t.is_empty()))
    }

    /// **The front's clock, at `now_ms`**: a tab rested on long enough shows
    /// its tip -- the wait a pane's own tips have. Answers whether it showed
    /// one now, for the front to draw.
    pub fn elapsed(&mut self, now_ms: f64) -> bool {
        if !self.waiting() {
            return false;
        }
        let Some((pane, since)) = self.rest else {
            return false;
        };
        match since {
            None => {
                self.rest = Some((pane, Some(now_ms)));
                false
            }
            Some(t) if now_ms - t >= TIP_MS => {
                self.tip = Some(pane);
                true
            }
            Some(_) => false,
        }
    }

    /// **Whether the dock's menu or a tab's tip is coming in at `now_ms`**:
    /// what keeps a front drawing the dock's frames, and nothing else does
    /// ([`crate::host::motion`]).
    pub fn entering(&self, now_ms: f64) -> bool {
        self.entrance.moving(now_ms)
    }

    /// The tab whose tip shows, and what it says: an application's, on its
    /// page's tab, says the application and its file's path.
    pub(crate) fn shown_tip(&self) -> Option<(i32, String)> {
        let pane = self.tip?;
        let tip = self.tips.get(&pane).filter(|t| !t.is_empty())?;
        Some(match self.apps.get(&pane) {
            Some(app) => (pane, format!("{app}: {tip}")),
            None => (pane, tip.clone()),
        })
    }

    /// **The middle button went down**: on a tab it closes that tab's
    /// window, as its close mark would, and answers `true`; anywhere else
    /// the press is a pane's.
    pub fn middle_pressed(&mut self) -> bool {
        let Some((x, y)) = self.at else {
            return false;
        };
        if self.menu.is_some() || self.grip.is_some() || self.overlay_at(x, y).is_some() {
            return false;
        }
        match self.tab_at(x, y) {
            Some(pane) => {
                if self.closable(pane) {
                    self.dirty.close.push(pane);
                }
                true
            }
            None => false,
        }
    }

    /// **What changed since the last time**, and nothing from then on.
    pub fn take_dirty(&mut self) -> Dirty {
        std::mem::take(&mut self.dirty)
    }

    /// Adds `def_id` as a column of its own at the right of the page shown,
    /// and gives it the keyboard. Answers whether it was not one already.
    pub fn add(&mut self, def_id: i32) -> bool {
        self.add_on(def_id, None)
    }

    /// **Adds `def_id`**, and gives it the keyboard. With a `page`, it is an
    /// **application**: it opens on a new page of its own, named `page` (or
    /// `page 2`, and on, when that name is taken), which holds it alone and
    /// is shown -- the dock's one page when that is empty. With none, it is a
    /// panel, on the page shown, or on the first page that is not an
    /// application's when the page shown is one: a column of its own at its
    /// right, or a tab of the [`panel_home`](Self::panel_home)'s group when
    /// that pane is on the page. Answers whether it was not a pane already.
    pub fn add_on(&mut self, def_id: i32, page: Option<&str>) -> bool {
        if self.holds(def_id) {
            return false;
        }
        self.members.push(def_id);
        match page {
            Some(name) => {
                self.apps.insert(def_id, name.to_string());
                self.open_app_page(name);
            }
            None => self.leave_app_page(),
        }
        self.tree.add(def_id);
        if page.is_none()
            && let Some(home) = self.panel_home.filter(|&home| home != def_id)
            && self.tree.group_of(home).is_some()
        {
            // a tab of the home's group, rather than a column
            let _ = self.tree.join(def_id, home, None);
        }
        self.focus = Some(def_id);
        self.arrange();
        true
    }

    /// Takes `def_id` out, off every page; the panes left share its room.
    /// Answers whether it was one.
    pub fn remove(&mut self, def_id: i32) -> bool {
        if !self.holds(def_id) {
            return false;
        }
        // an application's page goes with it
        if self.apps.remove(&def_id).is_some()
            && let Some(at) = self.page_of(def_id)
        {
            self.drop_page(at);
        }
        // a page of its own goes with it, when nothing else is on it
        if let Some(name) = self.own_pages.remove(&def_id)
            && let Some(at) = self.pages.iter().position(|(n, _)| *n == name)
            && self
                .page_tree(at)
                .is_some_and(|t| t.panes().iter().all(|&p| p == def_id))
        {
            self.drop_page(at);
        }
        self.members.retain(|&p| p != def_id);
        self.edges.retain(|&(p, ..)| p != def_id);
        self.overlays.retain(|o| o.pane != def_id);
        self.tree.remove(def_id);
        self.drop_from_bands(def_id);
        for (_, tree) in &mut self.pages {
            tree.remove(def_id);
        }
        self.titles.remove(&def_id);
        self.tabbed.remove(&def_id);
        if self.panel_home == Some(def_id) {
            self.panel_home = None;
        }
        self.headed.remove(&def_id);
        self.fixed.remove(&def_id);
        self.folds.remove(&def_id);
        self.stays.remove(&def_id);
        self.bare.remove(&def_id);
        self.modified.remove(&def_id);
        self.tips.remove(&def_id);
        if self.tip == Some(def_id) {
            self.tip = None;
        }
        if self.pointer == Some(def_id) {
            self.pointer = None;
        }
        if matches!(&self.grip, Some(Grip::Pane(p) | Grip::Tab { pane: p, .. }) if *p == def_id) {
            self.grip = None;
        }
        if self.focus == Some(def_id) || self.focus.is_none() {
            self.focus = self.panes().into_iter().rfind(|&p| self.tree_shows(p));
        }
        self.hot = None;
        self.arrange();
        true
    }

    /// Whether the layout shows `pane`, measured or not.
    fn tree_shows(&self, pane: i32) -> bool {
        self.group_path(pane)
            .and_then(|path| self.group_at(&path))
            .filter(|g| !g.folded)
            .and_then(Group::shown)
            == Some(pane)
    }

    /// The surface's size changed. Answers whether it did.
    pub fn set_size(&mut self, size: (u32, u32)) -> bool {
        if self.size == size {
            return false;
        }
        self.size = size;
        self.arrange();
        true
    }

    /// The size roles changed (a display of another density). Answers
    /// whether they did.
    pub fn set_metrics(&mut self, metrics: Metrics) -> bool {
        if self.metrics == metrics {
            return false;
        }
        self.metrics = metrics;
        self.arrange();
        true
    }

    /// Pane `def_id`'s rectangle: its group's body, shown or not.
    pub fn rect(&self, def_id: i32) -> Option<PaneRect> {
        self.groups
            .iter()
            .find(|g| g.panes.contains(&def_id))
            .map(|g| self.pane_rect(g, def_id))
            .or_else(|| self.edge_rect(def_id))
    }

    /// Where pane `def_id` of `group` is drawn: its panel's body, or the
    /// whole panel for one that fills its bar.
    fn pane_rect(&self, group: &GroupPlace, def_id: i32) -> PaneRect {
        if self.fills_bar(group, def_id) {
            group.whole
        } else {
            group.body
        }
    }

    /// Every shown pane with its rectangle: the panels' in layout order,
    /// then those along the edges.
    pub fn placed(&self) -> impl Iterator<Item = (i32, PaneRect)> + '_ {
        self.groups
            .iter()
            .filter(|g| !g.folded)
            .filter_map(|g| g.panes.get(g.active).map(|&p| (p, self.pane_rect(g, p))))
            .chain(self.edge_places.iter().copied())
    }

    /// The shown pane under the point `(x, y)` of the surface, and the point
    /// in its own pixels. A divider and a tab strip are in no pane; what a
    /// pane draws over the dock past its rectangle (an open list) is that
    /// pane's, wherever it lies.
    pub fn at(&self, x: f64, y: f64) -> Option<(i32, (f64, f64))> {
        let over = self.overlay_at(x, y);
        over.and_then(|id| self.rect(id).map(|r| (id, r)))
            .or_else(|| {
                // the bar's own parts are the dock's, over a pane drawn
                // under its panel's header
                if self.bar_at(x, y).is_some() {
                    return None;
                }
                self.placed().find(|(_, r)| r.contains(x, y))
            })
            .map(|(id, r)| (id, (x - f64::from(r.x), y - f64::from(r.y))))
    }

    /// **What a carry at `(x, y)` is over**: a pane, and the point in its
    /// pixels, as [`Dock::at`] answers; or, over a panel's tabs, the pane
    /// that panel shows, the point in its pixels and the gap among the tabs
    /// where a new one would go ([`Dock::tab_gap`]).
    pub fn carried_at(&self, x: f64, y: f64) -> Option<(i32, (f64, f64), Option<usize>)> {
        if let Some((def, at)) = self.at(x, y) {
            return Some((def, at, None));
        }
        let (def, gap) = self.tab_gap(x, y)?;
        Some((def, self.local(def, x, y)?, Some(gap)))
    }

    /// **The gap among a panel's tabs nearest `(x, y)`**, on its bar: before
    /// the first tab whose middle is past it, or after the last; with the
    /// pane the panel shows. `None` off every bar, and on a bar that shows
    /// no tabs.
    pub fn tab_gap(&self, x: f64, y: f64) -> Option<(i32, usize)> {
        let group = self
            .groups
            .iter()
            .find(|g| g.strip.h > 0.0 && g.strip.contains(x, y))?;
        let tabs: Vec<Rect> = self
            .bar_parts(group)
            .into_iter()
            .filter(|(part, _)| matches!(part, BarPart::Tab(_)))
            .map(|(_, r)| r)
            .collect();
        if tabs.is_empty() {
            return None;
        }
        let gap = tabs
            .iter()
            .position(|r| x < f64::from(r.x + r.w * 0.5))
            .unwrap_or(tabs.len());
        Some((group.panes[group.active], gap))
    }

    /// **Marks where a carry would open a tab**, or takes the mark away
    /// (`None`): the gap `.1` among the tabs of the panel showing pane `.0`.
    /// Answers whether the chrome changed.
    pub fn set_carry_gap(&mut self, gap: Option<(i32, usize)>) -> bool {
        if self.carry_gap == gap {
            return false;
        }
        self.carry_gap = gap;
        self.dirty.chrome = true;
        true
    }

    /// **Where the mark of a carry's gap is drawn**: a bar across the
    /// panel's strip at the gap, at the edge of the tab after it or of the
    /// last.
    pub(crate) fn carry_gap_rect(&self) -> Option<Rect> {
        let (pane, gap) = self.carry_gap?;
        let group = self.groups.iter().find(|g| g.panes.contains(&pane))?;
        let tabs: Vec<Rect> = self
            .bar_parts(group)
            .into_iter()
            .filter(|(part, _)| matches!(part, BarPart::Tab(_)))
            .map(|(_, r)| r)
            .collect();
        let x = match tabs.get(gap) {
            Some(r) => r.x,
            None => tabs.last().map(|r| r.x + r.w)?,
        };
        let w = 2.0 * self.metrics.divider_w;
        Some(Rect::new(x - w * 0.5, group.strip.y, w, group.strip.h))
    }

    /// The point `(x, y)` of the surface in pane `def_id`'s own pixels,
    /// wherever it is -- a drag that left the pane still reads it there.
    pub fn local(&self, def_id: i32, x: f64, y: f64) -> Option<(f64, f64)> {
        self.rect(def_id)
            .map(|r| (x - f64::from(r.x), y - f64::from(r.y)))
    }

    /// The pane the keyboard goes to: one whose list is open over the dock,
    /// which its keys walk, else the one last pressed in.
    pub fn focus(&self) -> Option<i32> {
        self.overlays
            .iter()
            .find(|o| o.keys)
            .or_else(|| self.overlays.iter().find(|o| o.dialog))
            .map(|o| o.pane)
            .or(self.focus)
    }

    /// The pane the pointer is over, or the one a press holds.
    pub fn pointer(&self) -> Option<i32> {
        match &self.grip {
            Some(Grip::Pane(p)) => Some(*p),
            Some(_) => None,
            None => self.pointer,
        }
    }

    /// The pane a press holds.
    pub fn held(&self) -> Option<i32> {
        match &self.grip {
            Some(Grip::Pane(p)) => Some(*p),
            _ => None,
        }
    }

    /// Where a dragged tab would land, and the rectangle that shows it.
    pub fn landing(&self) -> Option<(Landing, Rect)> {
        match &self.grip {
            Some(Grip::Tab {
                landing, dragging, ..
            }) if *dragging => *landing,
            _ => None,
        }
    }

    /// The divider lit: under the pointer, or dragged -- where it is now,
    /// which a drag moves.
    pub fn lit_divider(&self) -> Option<&DividerPlace> {
        match (&self.grip, &self.hot) {
            (Some(Grip::Divider { place, .. }), _) => self
                .dividers
                .iter()
                .find(|d| d.split == place.split && d.before == place.before),
            (None, Some(Hot::Divider(i))) => self.dividers.get(*i),
            _ => None,
        }
    }

    /// **The resize cursor the pointer wants**, over a divider or dragging
    /// one: `Some(true)` for a divider standing upright (dragged sideways),
    /// `Some(false)` for one lying across; `None` anywhere else, where the
    /// pointer is the platform's arrow.
    pub fn resize_cursor(&self) -> Option<bool> {
        if self.menu.is_some() {
            return None;
        }
        self.lit_divider().map(|d| d.row)
    }

    /// **The pointer's shape over the dock**: its chrome answers over its
    /// own parts -- a divider's resize arrow, the arrow over a bar, a tab and
    /// an open menu -- and the pane under the pointer, or the one a press
    /// holds, everywhere else, by what that pane's gestures say (`pane`).
    pub fn pointer_shape(
        &self,
        pane: impl Fn(i32) -> crate::host::pointer::Pointer,
    ) -> crate::host::pointer::Pointer {
        use crate::host::pointer::Pointer;
        if self.menu.is_some() {
            return Pointer::Default;
        }
        match self.resize_cursor() {
            Some(true) => Pointer::ColResize,
            Some(false) => Pointer::RowResize,
            None => self.pointer().map_or(Pointer::Default, pane),
        }
    }

    /// The part of group `path`'s bar lit under the pointer.
    pub fn lit_bar(&self, path: &[usize]) -> Option<BarPart> {
        match (&self.grip, &self.hot, &self.menu) {
            (None, Some(Hot::Bar(at, part)), None) if at == path => Some(*part),
            _ => None,
        }
    }

    /// The text size of the bars and the tabs: the interface's size of the
    /// type scale.
    pub fn text_size(&self) -> f32 {
        crate::host::graphics::bar::text_size(&self.metrics)
    }

    /// **The pointer moved to `(x, y)`**: the pane a press holds, if one
    /// does, else the pane under it -- and the pane it left, which hears it
    /// left, as a window hears the pointer leave it. A divider or a tab the
    /// press holds moves instead, and an open menu lights its rows; no pane
    /// hears either.
    pub fn moved(&mut self, x: f64, y: f64) -> Motion {
        self.at = Some((x, y));
        if self.menu.is_some() {
            if self.menu_moved(x, y) {
                self.dirty.chrome = true;
            }
            return Motion {
                to: None,
                left: self.pointer.take(),
            };
        }
        match self.grip.clone() {
            Some(Grip::Pane(held)) => {
                return Motion {
                    to: self.local(held, x, y).map(|p| (held, p)),
                    left: None,
                };
            }
            Some(Grip::Divider { place, from }) => {
                self.drag_divider(&place, from, x, y);
                return Motion {
                    to: None,
                    left: None,
                };
            }
            Some(Grip::Tab {
                pane,
                group,
                from,
                dragging,
                landing,
            }) => {
                let dragging = dragging || (x - from.0).hypot(y - from.1) > DRAG_PX;
                let now = if dragging {
                    self.landing_at(pane, group, x, y)
                } else {
                    None
                };
                if now != landing {
                    self.dirty.chrome = true;
                }
                self.grip = Some(Grip::Tab {
                    pane,
                    group,
                    from,
                    dragging,
                    landing: now,
                });
                return Motion {
                    to: None,
                    left: None,
                };
            }
            None => {}
        }
        let hot = self.hot_at(x, y);
        if hot != self.hot {
            self.hot = hot;
            self.dirty.chrome = true;
        }
        let tab = self
            .tab_at(x, y)
            .or_else(|| match self.page_at(x, y) {
                // an application's page's tab says its file
                Some(PagePart::Tab(i)) => self.page_app(i),
                _ => None,
            })
            .filter(|_| self.overlay_at(x, y).is_none());
        self.rest_on(tab);
        let to = self.at(x, y);
        let now = to.map(|(id, _)| id);
        let left = self.pointer.filter(|&was| Some(was) != now);
        self.pointer = now;
        Motion { to, left }
    }

    /// **A button went down** where the pointer is: a pane under it takes it
    /// and the keyboard with it, and the answer is that pane. Everything
    /// else is the dock's and no pane hears it: an open menu takes the press
    /// (a row is picked, a press off it closes the menu), a page's tab shows
    /// its page, a divider is dragged, and a panel's bar is pressed -- its
    /// grip or its title to drag the panel, a tab to show its pane and drag
    /// it, a close mark, the menu button.
    pub fn pressed(&mut self) -> Option<i32> {
        if let Some(Grip::Pane(p)) = self.grip {
            return Some(p);
        }
        // a press is not a rest: a tab's tip goes, and waits again
        self.rest = None;
        if self.tip.take().is_some() {
            self.dirty.chrome = true;
        }
        let (x, y) = self.at?;
        if self.menu.is_some() {
            self.menu_pressed(x, y);
            return None;
        }
        // what a pane floats over the dock (an open list, a dialog) is over
        // the dock's own chrome too: a menu's row over a panel's bar is the
        // row's
        if self.overlay_at(x, y).is_some() {
            return self.press_pane();
        }
        if let Some(part) = self.page_at(x, y) {
            self.dismiss_lists(None);
            self.press_page(part);
            return None;
        }
        if let Some(i) = self.divider_at(x, y) {
            self.dismiss_lists(None);
            let place = self.dividers[i].clone();
            let from = if place.row { x } else { y };
            self.grip = Some(Grip::Divider { place, from });
            self.dirty.chrome = true;
            return None;
        }
        if let Some((group, part)) = self.bar_at(x, y) {
            self.dismiss_lists(None);
            self.press_bar(group, part, (x, y));
            self.dirty.chrome = true;
            return None;
        }
        self.press_pane()
    }

    /// The press is the pane's under the pointer: it holds the press and,
    /// unless it is along an edge, takes the keyboard.
    fn press_pane(&mut self) -> Option<i32> {
        let pane = self.pointer;
        self.dismiss_lists(pane);
        let pane = pane?;
        self.grip = Some(Grip::Pane(pane));
        // a pane along an edge is the application's bar or footer: a press
        // on it leaves the keyboard where the work is
        if self.edge_of(pane).is_none() {
            self.focus = Some(pane);
        }
        Some(pane)
    }

    /// **The secondary button went down**: on a panel's bar or a page's tab
    /// it opens that one's menu at the pointer, and answers `true` -- the
    /// dock took it; anywhere else it is a pane's, and the answer is `false`.
    pub fn context_pressed(&mut self) -> bool {
        let Some((x, y)) = self.at else {
            return false;
        };
        if self.menu.is_some() {
            self.close_menu();
            return true;
        }
        if self.grip.is_some() || self.overlay_at(x, y).is_some() {
            return false;
        }
        // a page's tab has no menu: it is shown by a click and closed by its
        // cross
        if self.page_at(x, y).is_some() {
            return true;
        }
        if let Some((group, part)) = self.bar_at(x, y) {
            let pane = match part {
                BarPart::Tab(i) | BarPart::TabClose(i) => self.groups[group].panes[i],
                _ => self.groups[group].panes[self.groups[group].active],
            };
            self.dirty.menu = Some((pane, bar::MenuAt::Point(x as f32, y as f32)));
            return true;
        }
        false
    }

    /// **Escape**: an open menu closes, and the answer says the dock took
    /// the key; otherwise it is the focused pane's.
    pub fn escape(&mut self) -> bool {
        self.close_menu()
    }

    /// **The button came up**: answers the pane the press held, which hears
    /// the release wherever the pointer is. A tab or a panel dragged
    /// somewhere lands there; a divider stays where it was left.
    pub fn released(&mut self) -> Option<i32> {
        match self.grip.take() {
            Some(Grip::Pane(p)) => Some(p),
            Some(Grip::Tab {
                pane,
                group,
                landing: Some((landing, _)),
                dragging: true,
                ..
            }) => {
                let panes = if group {
                    self.groups
                        .iter()
                        .find(|g| g.panes.contains(&pane))
                        .map(|g| g.panes.clone())
                        .unwrap_or_else(|| vec![pane])
                } else {
                    vec![pane]
                };
                if landing == Landing::Out {
                    self.dirty.out.extend(panes);
                } else {
                    let _ = self.land_all(&panes, pane, landing);
                }
                self.dirty.chrome = true;
                None
            }
            Some(_) => {
                self.dirty.chrome = true;
                None
            }
            None if self.menu.is_some() => None,
            None => self.pointer,
        }
    }

    /// **The pointer left the surface**: answers the pane it was over, unless
    /// a press holds something -- motion keeps reaching that until the
    /// release.
    pub fn left(&mut self) -> Option<i32> {
        if self.grip.is_some() {
            return None;
        }
        self.at = None;
        if self.hot.take().is_some() {
            self.dirty.chrome = true;
        }
        self.pointer.take()
    }

    /// **Folds the group holding pane `def_id` to its bar, or opens it.**
    /// Refused for a pane the layout does not hold, for folding a panel
    /// whose window does not say it folds (`dock_fold`), and for folding a
    /// group with nobody to give its room to (alone, side by side with
    /// others, or the last open part of its column).
    pub fn fold(&mut self, def_id: i32, folded: bool) -> Result<(), String> {
        let path = self
            .group_path(def_id)
            .ok_or_else(|| format!("no pane {def_id} on the page shown"))?;
        if folded && !self.folds.contains(&def_id) {
            return Err("this panel does not fold: its window does not say dock_fold".into());
        }
        if folded && !self.foldable_at(&path) {
            return Err("this panel has nothing to give its room to".into());
        }
        if self.fold_at(&path, folded) {
            self.arrange();
        }
        Ok(())
    }

    /// The pane a hand last pressed in or brought forward, whatever is open
    /// over the dock.
    pub fn focused(&self) -> Option<i32> {
        self.focus
    }

    /// **Every pane on a page, in the order a hand goes over them from what
    /// is on screen**: the page shown, and in it the panel with the keyboard
    /// from its chosen tab on, coming round to the tabs before it; then the
    /// panels after it, each so too; then the pages after this one, coming
    /// round to the ones before, each in its own order.
    pub fn tour(&self) -> Vec<i32> {
        let mut out: Vec<i32> = Vec::with_capacity(self.members.len());
        for n in 0..self.pages.len() {
            let Some(tree) = self.page_tree((self.page + n) % self.pages.len()) else {
                continue;
            };
            let mut groups: Vec<Vec<i32>> = Vec::new();
            let mut first = 0;
            tree.walk(&mut |_, group| {
                let mut panes = group.panes.clone();
                if n == 0 {
                    if self.focus.is_some_and(|f| panes.contains(&f)) {
                        first = groups.len();
                    }
                    let chosen = group.active.min(panes.len());
                    panes.rotate_left(chosen);
                }
                groups.push(panes);
            });
            groups.rotate_left(first);
            for pane in groups.into_iter().flatten() {
                // a panel on several pages is gone over once
                if !out.contains(&pane) {
                    out.push(pane);
                }
            }
        }
        out
    }

    /// **Shows pane `def_id`** in its group, and gives it the keyboard: on
    /// another page, that page is shown first, since a pane selected where
    /// nobody sees it is not shown.
    pub fn select(&mut self, def_id: i32) -> Result<(), String> {
        if !self.holds(def_id) {
            return Err(format!("no pane {def_id}"));
        }
        if self.group_path(def_id).is_none()
            && let Some(page) = self.page_of(def_id)
        {
            self.switch_to(page);
        }
        if self.select_leaf(def_id) {
            self.arrange();
        }
        self.focus = Some(def_id);
        Ok(())
    }

    /// **Moves `panes` -- a panel's, `shown` the one it shows -- where its
    /// grip would land**: the first goes there and the others join it, in
    /// their order, `shown` shown.
    pub fn land_all(&mut self, panes: &[i32], shown: i32, landing: Landing) -> Result<(), String> {
        let Some((&first, rest)) = panes.split_first() else {
            return Ok(());
        };
        if let Landing::Page(to) = landing {
            for &p in panes {
                self.move_to_page(p, to);
            }
            return Ok(());
        }
        self.land(first, landing)?;
        for &p in rest {
            match landing {
                Landing::Join { of, .. } => self.join_leaf(p, of, None)?,
                _ => self.join_leaf(p, first, None)?,
            }
        }
        self.select_leaf(shown);
        self.focus = Some(shown);
        self.arrange();
        Ok(())
    }

    /// **Moves pane `pane`** where a dragged tab would land.
    pub fn land(&mut self, pane: i32, landing: Landing) -> Result<(), String> {
        let app = |p: i32| self.apps.contains_key(&p);
        if let Landing::Join { of, .. } | Landing::Split { of, .. } = landing
            && (app(pane) || app(of))
        {
            return Err("an application is alone on its page".into());
        }
        self.within.leave_column(pane);
        match landing {
            Landing::Join { of, at } => self.join_leaf(pane, of, at)?,
            Landing::Split { of, side } => self.tree.split(pane, side, of)?,
            Landing::Out => return Err("a pane is taken out by the front that holds it".into()),
            Landing::Page(to) => {
                if self.apps.contains_key(&pane) || self.page_app(to).is_some() {
                    return Err("an application is alone on its page".into());
                }
                self.move_to_page(pane, to);
                return Ok(());
            }
        }
        self.focus = Some(pane);
        self.arrange();
        Ok(())
    }

    /// **A layout put in place of this one**: every page, from
    /// `{"pages": [{"name", "layout"}...], "page": name}`, or the page shown
    /// from a layout alone ([`Node::read`]). A pane no page names after it
    /// goes on the page shown, as a column of its own, so no pane is lost.
    pub fn restore(&mut self, layout: &serde_json::Value) -> Result<(), String> {
        self.restore_pages(layout)?;
        // a fold read back stands only where the panel's window folds
        let folds = |g: &Group| g.shown().is_some_and(|p| self.folds.contains(&p));
        let mut tree = std::mem::take(&mut self.tree);
        tree.open_unless(&folds);
        let mut pages = std::mem::take(&mut self.pages);
        for (_, page) in &mut pages {
            page.open_unless(&folds);
        }
        self.tree = tree;
        self.pages = pages;
        self.grip = None;
        self.hot = None;
        if self.focus.is_none_or(|f| !self.tree_shows(f)) {
            self.focus = self.panes().into_iter().find(|&p| self.tree_shows(p));
        }
        self.arrange();
        Ok(())
    }

    /// **What of the dock's own chrome is at `(x, y)`**: a divider, with
    /// whether it stands upright (`Some(Some(row))`), or a part of a panel's
    /// bar (`Some(None)`); `None` over a leaf, where the press is the leaf's.
    pub fn chrome_at(&self, x: f64, y: f64) -> Option<Option<bool>> {
        if let Some(i) = self.divider_at(x, y) {
            return Some(Some(self.dividers[i].row));
        }
        self.bar_at(x, y).map(|_| None)
    }

    /// Whether a press on the dock's chrome is held: a divider, a panel's
    /// grip or a tab.
    pub fn holding(&self) -> bool {
        matches!(self.grip, Some(Grip::Divider { .. } | Grip::Tab { .. }))
    }

    /// Whether the pointer is over the dock, as it last moved.
    pub fn hovered(&self) -> bool {
        self.at.is_some()
    }

    /// The divider whose gap, with the hit slop around it, holds `(x, y)`.
    fn divider_at(&self, x: f64, y: f64) -> Option<usize> {
        let slop = self.metrics.hit_slop;
        self.dividers.iter().position(|d| {
            let grown = if d.row {
                Rect::new(d.rect.x - slop, d.rect.y, d.rect.w + 2.0 * slop, d.rect.h)
            } else {
                Rect::new(d.rect.x, d.rect.y - slop, d.rect.w, d.rect.h + 2.0 * slop)
            };
            grown.contains(x, y)
        })
    }

    /// What the chrome lights at `(x, y)`.
    fn hot_at(&self, x: f64, y: f64) -> Option<Hot> {
        // under what a pane floats over the dock, nothing of the dock's is
        if self.overlay_at(x, y).is_some() {
            return None;
        }
        if let Some(part) = self.page_at(x, y) {
            return Some(Hot::Page(part));
        }
        if let Some(i) = self.divider_at(x, y) {
            return Some(Hot::Divider(i));
        }
        self.bar_at(x, y)
            .map(|(g, part)| Hot::Bar(self.groups[g].path.clone(), part))
    }

    /// **The divider pressed at `from` moved to `(x, y)`**: the two parts
    /// beside it trade the distance, as a divider of a split strip in a
    /// window does ([`crate::host::chrome::split`]), neither taken under a
    /// tab strip and a little.
    fn drag_divider(&mut self, place: &DividerPlace, from: f64, x: f64, y: f64) {
        let travel = (if place.row { x } else { y }) - from;
        // a band's inner edge sizes the band
        if self.drag_band(place, travel) {
            return;
        }
        let i = place.before;
        let (a, b) = (place.lengths[i], place.lengths[i + 1]);
        let least = least_open(self.strip_h()) as f32;
        let (a, b) = crate::host::chrome::split(a, b, travel as f32, least);
        // the two parts trade their shares and no other's moves, so a
        // folded part beside them keeps the share it opens to
        if let Some(mut shares) = self.tree.shares(&place.split) {
            let pair = shares[i] + shares[i + 1];
            let sum = (a + b).max(f32::EPSILON);
            shares[i] = pair * a / sum;
            shares[i + 1] = pair * b / sum;
            self.tree.set_shares(&place.split, &shares);
            self.arrange();
        }
    }

    /// **Where a tab dragged to `(x, y)` would land**: among the tabs of the
    /// strip under it, before the tab whose middle is past it; in a group's
    /// body, on the side whose edge is near (a new group there) or among its
    /// tabs from the middle; past the dock's edge, out of it, the pane it
    /// leaves lit. Nowhere when the move would change nothing.
    fn landing_at(&self, pane: i32, group: bool, x: f64, y: f64) -> Option<(Landing, Rect)> {
        // a band lands only among a band's tabs
        if self.is_band(pane) {
            return self.band_landing(pane, group, x, y);
        }
        let source = self.groups.iter().find(|g| g.panes.contains(&pane))?;
        // nothing lands through a band: it covers what is under it
        if self
            .groups
            .iter()
            .any(|g| within::band_index(&g.path).is_some() && g.whole.contains(x, y))
        {
            return None;
        }
        let area = self.area();
        if !area.contains(x, y) {
            // a panel belongs to its dock: only a window leaves it
            return (self.leaves == Leaves::Windows).then(|| (Landing::Out, source.body.rect()));
        }
        if self.page_strip().contains(x, y) {
            return self.page_landing(x, y);
        }
        // a whole panel dragged by its grip leaves nothing behind
        let alone = group || source.panes.len() == 1;
        let group = self
            .groups
            .iter()
            .filter(|g| within::band_index(&g.path).is_none())
            .find(|g| g.strip.contains(x, y) || g.body.contains(x, y))?;
        let of = group.panes[group.active];
        let same = group.path == source.path;
        // nothing joins a leaf with no bar: a panel stands beside it
        let bare = self.is_bare(of);
        if group.strip.contains(x, y) {
            let at = self
                .bar_parts(group)
                .iter()
                .filter(|(part, _)| matches!(part, BarPart::Tab(_)))
                .position(|(_, r)| x < f64::from(r.x + r.w * 0.5));
            if same && alone {
                return None;
            }
            return Some((Landing::Join { of, at }, group.body.rect()));
        }
        let body = group.body.rect();
        let fx = ((x as f32 - body.x) / body.w.max(1.0)).clamp(0.0, 1.0);
        let fy = ((y as f32 - body.y) / body.h.max(1.0)).clamp(0.0, 1.0);
        let edges = [
            (fx, Side::Left),
            (1.0 - fx, Side::Right),
            (fy, Side::Top),
            (1.0 - fy, Side::Bottom),
        ];
        let (near, side) = edges
            .into_iter()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or((1.0, Side::Left));
        if near < EDGE || bare {
            if same && alone {
                return None;
            }
            let half = match side {
                Side::Left => Rect::new(body.x, body.y, body.w * 0.5, body.h),
                Side::Right => Rect::new(body.x + body.w * 0.5, body.y, body.w * 0.5, body.h),
                Side::Top => Rect::new(body.x, body.y, body.w, body.h * 0.5),
                Side::Bottom => Rect::new(body.x, body.y + body.h * 0.5, body.w, body.h * 0.5),
            };
            return Some((Landing::Split { of, side }, half));
        }
        if same {
            return None;
        }
        Some((Landing::Join { of, at: None }, body))
    }

    /// The height of a panel's bar: the panel header's role, never less
    /// than a line of control.
    fn strip_h(&self) -> u32 {
        self.metrics
            .panel_h
            .max(control_box(self.text_size(), &self.metrics))
            .round() as u32
    }

    /// **The height of the page strip**: a panel's bar, so its tabs are the
    /// size of a panel's, and none while there is one page to show -- a
    /// strip that offers no choice is a band of dead room -- or in a
    /// floating panel. A second page comes with an application, or from a
    /// panel's menu, and the strip appears with it.
    pub(crate) fn page_strip_h(&self) -> u32 {
        if self.floating || self.pages.len() <= 1 {
            0
        } else {
            self.strip_h()
        }
    }

    /// **The layout measured at this size**: every group's strip and body,
    /// every divider; and what that changed marked for the fronts.
    fn arrange(&mut self) {
        let divider = (self.metrics.divider_w.round() as u32).max(1);
        // the panes along the edges first, then the page's layout between
        // them, over the page strip
        let (top, bottom) = self.place_edges(divider);
        let (groups, dividers) = self.measured(top, bottom);
        if groups != self.groups || dividers != self.dividers {
            self.dirty.layout = true;
        }
        self.groups = groups;
        self.dividers = dividers;
        if let Some(Hot::Divider(i)) = self.hot
            && i >= self.dividers.len()
        {
            self.hot = None;
        }
    }

    /// **The page's layout measured in the dock's area**, between `top` and
    /// `bottom` taken by the edges: every group's strip and body, every
    /// divider. What [`arrange`](Self::arrange) keeps, and what a window
    /// places a dock's leaves by
    /// ([`Docked::placed_in`](crate::host::widget::docked::Docked::placed_in)).
    fn measured(&self, top: u32, bottom: u32) -> (Vec<GroupPlace>, Vec<DividerPlace>) {
        let mut groups = Vec::new();
        let mut dividers = Vec::new();
        let (w, h) = self.size;
        let divider = (self.metrics.divider_w.round() as u32).max(1);
        let strip = self.page_strip_h().min(h.saturating_sub(1 + top + bottom));
        let whole = PaneRect {
            x: self.origin.0,
            y: self.origin.1 + top,
            w,
            h: h.saturating_sub(top + bottom + strip),
        };
        // an application's page shows it with no panel's bar over it: its
        // menu is the dock's bar
        let bar = if self.page_app(self.page).is_some() {
            0
        } else {
            self.strip_h()
        };
        // and a leaf with no bar has none
        let bar_of = |g: &Group| {
            if g.panes.iter().any(|p| self.bare.contains(p)) {
                0
            } else {
                bar
            }
        };
        measure(
            &self.tree,
            whole,
            divider,
            &bar_of,
            &mut Vec::new(),
            &mut groups,
            &mut dividers,
        );
        if self.leaves == Leaves::Subtrees {
            self.measure_bands(&mut groups, &mut dividers);
        }
        (groups, dividers)
    }

    /// **This dock laid out in `area`** with `metrics`: itself when it is
    /// already, else a copy measured there: what a frame draws a dock
    /// inside a window with, before any hand reached it at that size.
    pub fn at_area(&self, area: PaneRect, metrics: Metrics) -> std::borrow::Cow<'_, Dock> {
        if (self.origin, self.size) == ((area.x, area.y), (area.w, area.h))
            && self.metrics == metrics
            && !self.sizes_owed()
        {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut at = self.clone();
        at.fit(area, metrics);
        std::borrow::Cow::Owned(at)
    }
}

/// The name of the page a dock opens with.
pub const FIRST_PAGE: &str = "Main";

/// **The least an open panel is tall**, for a bar `strip` tall: the bar and as
/// much again under it. What a divider leaves the panels beside it, and what
/// a layout short of room gives each.
fn least_open(strip: u32) -> u32 {
    2 * strip
}

/// The least height `node` stands in: its open panels', one under the other,
/// and its folded ones' bars.
fn least_h(node: &Node, divider: u32, bar_of: &dyn Fn(&Group) -> u32) -> u32 {
    match node {
        Node::Tabs(g) if g.folded => bar_of(g),
        Node::Tabs(g) => least_open(bar_of(g)),
        Node::Split { row, parts } => {
            let leasts = parts.iter().map(|(_, p)| least_h(p, divider, bar_of));
            if *row {
                leasts.max().unwrap_or(0)
            } else {
                leasts.sum::<u32>() + divider * (parts.len() as u32).saturating_sub(1)
            }
        }
    }
}

/// **`shares` of `room`, none under its least**: those that would be take
/// theirs and the rest share what is left by their own. In a room short of
/// every least they share it by those.
fn held_open(shares: Vec<f32>, leasts: &[u32], room: u32) -> Vec<f32> {
    let wanted: u32 = leasts.iter().sum();
    if wanted >= room {
        return if wanted == 0 {
            shares
        } else {
            leasts.iter().map(|&l| l as f32).collect()
        };
    }
    let mut held = vec![false; shares.len()];
    loop {
        let left = |held: &[bool]| {
            let mut left = (room as f32, 0.0f32);
            for (i, share) in shares.iter().enumerate() {
                if held[i] {
                    left.0 -= leasts[i] as f32;
                } else {
                    left.1 += share;
                }
            }
            left
        };
        let (free, open) = left(&held);
        let given = |i: usize| free * shares[i] / open.max(f32::EPSILON);
        let short: Vec<usize> = (0..shares.len())
            .filter(|&i| !held[i] && given(i) < leasts[i] as f32)
            .collect();
        if short.is_empty() {
            if !held.contains(&true) {
                return shares;
            }
            return (0..shares.len())
                .map(|i| if held[i] { leasts[i] as f32 } else { given(i) })
                .collect();
        }
        for i in short {
            held[i] = true;
        }
    }
}

/// Measures `node` into `rect`: a group's strip and body, a split's parts
/// along its axis with a divider between each two, the last part taking what
/// rounding left.
fn measure(
    node: &Node,
    rect: PaneRect,
    divider: u32,
    bar_of: &dyn Fn(&Group) -> u32,
    path: &mut Path,
    groups: &mut Vec<GroupPlace>,
    dividers: &mut Vec<DividerPlace>,
) {
    match node {
        // an empty dock (or page) has no panel, and so no bar to draw
        Node::Tabs(g) if g.panes.is_empty() => {}
        Node::Tabs(g) => {
            let strip_h = bar_of(g);
            // a folded group is its bar and nothing under it
            let strip = if g.folded {
                strip_h.min(rect.h)
            } else {
                strip_h.min(rect.h.saturating_sub(1))
            };
            groups.push(GroupPlace {
                path: path.clone(),
                strip: Rect::new(rect.x as f32, rect.y as f32, rect.w as f32, strip as f32),
                body: PaneRect {
                    x: rect.x,
                    y: rect.y + strip,
                    w: rect.w.max(1),
                    h: (rect.h - strip).max(1),
                },
                whole: PaneRect {
                    x: rect.x,
                    y: rect.y,
                    w: rect.w.max(1),
                    h: rect.h.max(1),
                },
                panes: g.panes.clone(),
                active: g.active,
                folded: g.folded,
            });
        }
        Node::Split { row, parts } => {
            let n = parts.len() as u32;
            let along = if *row { rect.w } else { rect.h };
            let room = along.saturating_sub(divider * n.saturating_sub(1));
            // a folded group is its bar tall, and the open parts share the
            // rest by their shares
            let folded = |p: &Node| !*row && p.folded();
            let bar_h = |p: &Node| match p {
                Node::Tabs(g) => bar_of(g),
                Node::Split { .. } => 0,
            };
            let bars: u32 = parts
                .iter()
                .filter(|(_, p)| folded(p))
                .map(|(_, p)| bar_h(p))
                .sum();
            let free = room.saturating_sub(bars);
            // a panel under the least a divider leaves one is given that,
            // and the others share what is left
            let leasts: Vec<u32> = parts
                .iter()
                .filter(|(_, p)| !folded(p))
                .map(|(_, p)| if *row { 0 } else { least_h(p, divider, bar_of) })
                .collect();
            let shares: Vec<f32> = parts
                .iter()
                .filter(|(_, p)| !folded(p))
                .map(|(s, _)| *s)
                .collect();
            let shares = held_open(shares, &leasts, free);
            let open: f32 = shares.iter().sum();
            let mut shares = shares.into_iter();
            // each part starts after the bars folded before it and its
            // open neighbours' shares of the rest, rounded where it starts,
            // so the rounding spreads as it always did
            let mut starts = Vec::with_capacity(parts.len() + 1);
            let (mut bars_before, mut open_before) = (0u32, 0.0f32);
            for (_, p) in parts {
                let at = bars_before
                    + (free as f32 * open_before / open.max(f32::EPSILON)).round() as u32;
                starts.push(at.min(room));
                if folded(p) {
                    bars_before += bar_h(p);
                } else {
                    open_before += shares.next().unwrap_or(0.0);
                }
            }
            starts.push(room);
            let lengths: Vec<u32> = starts.windows(2).map(|s| s[1] - s[0]).collect();
            let lengths: Vec<f32> = lengths.iter().map(|&l| l as f32).collect();
            for (i, (_, part)) in parts.iter().enumerate() {
                let offset = starts[i] + divider * i as u32;
                let len = (starts[i + 1] - starts[i]).max(1);
                let inner = if *row {
                    PaneRect {
                        x: rect.x + offset,
                        y: rect.y,
                        w: len,
                        h: rect.h,
                    }
                } else {
                    PaneRect {
                        x: rect.x,
                        y: rect.y + offset,
                        w: rect.w,
                        h: len,
                    }
                };
                path.push(i);
                measure(part, inner, divider, bar_of, path, groups, dividers);
                path.pop();
                // a folded part's edges are not dragged: it is its bar tall
                let fixed = folded(part) || parts.get(i + 1).is_some_and(|(_, p)| folded(p));
                if i + 1 < parts.len() && !fixed {
                    let end = offset + (starts[i + 1] - starts[i]);
                    let gap = if *row {
                        Rect::new(
                            (rect.x + end) as f32,
                            rect.y as f32,
                            divider as f32,
                            rect.h as f32,
                        )
                    } else {
                        Rect::new(
                            rect.x as f32,
                            (rect.y + end) as f32,
                            rect.w as f32,
                            divider as f32,
                        )
                    };
                    dividers.push(DividerPlace {
                        split: path.clone(),
                        before: i,
                        rect: gap,
                        row: *row,
                        lengths: lengths.clone(),
                    });
                }
            }
        }
    }
}

/// **The copy of every pane into the dock's surface**: each pane's
/// texture into its rectangle, the dividers left in the clear color.
pub(crate) struct Composer {
    copier: Copier,
    /// Where each copy reads its texture and its binding: a slot a pane,
    /// then one a dialog's layer ([`Overlay::dialogs`]), written when one
    /// moved and bound again for another texture.
    shifts: Shifts,
    /// The dock's own chrome, drawn over the panes.
    chrome: Painter,
    /// What the hand is doing over it, drawn over it ([`Overlay::hand`]).
    hand: Painter,
    /// What the panes draw over the dock, drawn over the chrome: a batch a
    /// layer, since a batch draws its glyphs after all of its shapes, and
    /// the chrome's letters must not show through a list, nor a dialog's
    /// through a list opened from it.
    floats: Vec<Painter>,
    target: Target,
}

impl Composer {
    /// A composer drawing into a single-sampled target of `format`.
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let target = Target::new(format);
        let chrome = Painter::new(device, target);
        Self {
            copier: Copier::new(device, target),
            shifts: Shifts::default(),
            floats: Vec::new(),
            hand: Painter::sharing(device, target, &chrome),
            chrome,
            target,
        }
    }

    /// **Encodes the copy of `panes` into `target`**, the dock's
    /// surface or a texture of its size, cleared to `clear` first: each
    /// pane's texture into its rectangle, one texel to one pixel, and the
    /// shell's picture over them ([`Overlay`]), with the heavy views of a
    /// pane's dialog copied out of `dialogs`, its dialog layer by pane, over
    /// the dialog's card. `dock` is the dock's GPU, whose configuration is
    /// the surface's size.
    #[allow(clippy::too_many_arguments)] // the dock's frame, both fronts
    pub(crate) fn compose(
        &mut self,
        dock: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clear: wgpu::Color,
        panes: &[(PaneRect, &wgpu::TextureView)],
        over: &Overlay,
        dialogs: &[(i32, &wgpu::TextureView)],
    ) {
        let (device, queue) = (&dock.device, &dock.queue);
        let size = (dock.config.width, dock.config.height);
        // the chrome and the floats change with the hand, not with the
        // panes: what did not change since the last frame is not uploaded
        self.chrome
            .upload_changed(device, queue, &over.chrome, size.0.max(1), size.1.max(1));
        self.hand
            .upload_changed(device, queue, &over.hand, size.0.max(1), size.1.max(1));
        while self.floats.len() < over.floats.len() {
            let painter = Painter::sharing(device, self.target, &self.chrome);
            self.floats.push(painter);
        }
        for (painter, mesh) in self.floats.iter_mut().zip(&over.floats) {
            painter.upload_changed(device, queue, mesh, size.0.max(1), size.1.max(1));
        }
        // each pane read at its corner, each dialog's layer at its card's
        for (i, (rect, view)) in panes.iter().enumerate() {
            self.bind(device, i, view, (-(rect.x as f32), -(rect.y as f32)));
        }
        let mut copies = Vec::new();
        for (k, place) in over.dialogs.iter().enumerate() {
            let Some((_, view)) = dialogs.iter().find(|(pane, _)| *pane == place.pane) else {
                continue;
            };
            let slot = panes.len() + k;
            self.bind(device, slot, view, (-place.card.x, -place.card.y));
            copies.push((place, slot));
        }
        self.shifts.flush(queue);
        let bound = |slot: usize| self.shifts.group(slot);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("dock pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.copier.single);
        let (sw, sh) = (size.0.max(1), size.1.max(1));
        for (i, (rect, _)) in panes.iter().enumerate() {
            let group = bound(i);
            // a pane is never drawn past the surface, whatever it was sized
            // to before the surface shrank
            let x = rect.x.min(sw);
            let y = rect.y.min(sh);
            let w = rect.w.min(sw - x);
            let h = rect.h.min(sh - y);
            if w == 0 || h == 0 {
                continue;
            }
            pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, w, h);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        // Left over all of the target: a blit WebGL presents through is
        // clipped by the scissor still set. The chrome is drawn across it.
        pass.set_viewport(0.0, 0.0, sw as f32, sh as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, sw, sh);
        self.chrome.draw(&mut pass);
        self.hand.draw(&mut pass);
        let mut floats = self.floats.iter().take(over.floats.len());
        // the first holds the dialogs' cards, and their views go over it
        if let Some(cards) = floats.next() {
            cards.draw(&mut pass);
        }
        if !copies.is_empty() {
            pass.set_pipeline(&self.copier.single);
        }
        for &(place, slot) in &copies {
            let group = bound(slot);
            let (x, y, w, h) = crate::host::frame::clamp_viewport(place.card, sw, sh);
            if w < 1.0 || h < 1.0 {
                continue;
            }
            pass.set_viewport(x, y, w, h, 0.0, 1.0);
            pass.set_bind_group(0, group, &[]);
            for r in &place.rects {
                let (x, y, w, h) = crate::host::frame::clamp_viewport(*r, sw, sh);
                if w < 1.0 || h < 1.0 {
                    continue;
                }
                pass.set_scissor_rect(x as u32, y as u32, w as u32, h as u32);
                pass.draw(0..3, 0..1);
            }
        }
        pass.set_viewport(0.0, 0.0, sw as f32, sh as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, sw, sh);
        for painter in floats {
            painter.draw(&mut pass);
        }
    }

    /// **Slot `slot` copies `view`, read `shift` away** ([`Shifts::bind`]).
    fn bind(
        &mut self,
        device: &wgpu::Device,
        slot: usize,
        view: &wgpu::TextureView,
        shift: (f32, f32),
    ) {
        self.shifts.bind(device, &self.copier, slot, view, shift);
    }

    /// **The dock's picture, read back**: the panes composed into a
    /// texture of the surface's size instead of the surface, as a window's
    /// capture is its frame drawn into a texture -- the same copy, so the
    /// picture is the screen's.
    pub(crate) fn capture(
        &mut self,
        dock: &Gpu,
        clear: wgpu::Color,
        panes: &[(PaneRect, &wgpu::TextureView)],
        over: &Overlay,
        dialogs: &[(i32, &wgpu::TextureView)],
    ) -> Result<Readback, String> {
        let size = (dock.config.width, dock.config.height);
        let texture = read_target(&dock.device, dock.config.format, size)?;
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = dock
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("dock capture"),
            });
        self.compose(dock, &mut encoder, &view, clear, panes, over, dialogs);
        Ok(read_back(&dock.device, &dock.queue, encoder, &texture))
    }
}

#[cfg(test)]
mod tests;
