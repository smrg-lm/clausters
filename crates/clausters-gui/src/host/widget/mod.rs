//! The typed widget schema: a renderer's interpretation of a GuiDef tree.
//!
//! `host::guidef::GuiNode` is the **generic** wire form (any `{id, type, props,
//! children}`), kept deliberately open so the protocol never changes when a
//! widget type is added. This module is the other half of that principle: the
//! *renderer* turns a `GuiNode` into a **typed** [`Widget`] it knows how to lay
//! out and draw. [`WidgetKind`] is the **containers** (what arranges and
//! defines a coordinate system the layout pass places into) and nothing else:
//! a leaf is an object implementing `element::Element`, built by a row of
//! `elements::builtin` or a registration, and held as [`WidgetKind::Custom`].
//! Adding a widget is that object, not a variant and not a protocol change
//! (`docs/architecture.md`, "Adding a widget"). An unrecognized type is not an
//! error: it becomes [`WidgetKind::Unknown`], laid out (it reserves its space)
//! but not painted, so a host built today renders the parts of a newer GuiDef
//! it understands and ignores the rest.
//!
//! **Module layout.** This file is the *schema* and nothing else: the
//! [`WidgetKind`] enum (the closed sum type of the containers), the
//! [`Widget`] node around it and the tree walk over both. That is where a
//! reader looking for the model should land, so everything that is *about* the
//! model rather than *part of* it is a child module.
//!
//! Four of them are one arm per container, beside what each asks of an
//! element: [`build`](crate::host::elements::build) turns a `GuiNode` into a `WidgetKind`
//! (construction), [`apply`] applies a `/gui_set` key to a live one (mutation),
//! [`size`] says how big a kind wants to be ([`WidgetKind::natural_size`]) --
//! the same pass in the other direction -- and [`query`] answers what a widget
//! currently *is*: its event value, the bus it reads, the editor chrome it
//! carries, and which body of a clip owns the data a caller asked the clip for.
//! [`props`] is the fifth child and the only one that is not a pass: the prop
//! bundles several kinds share ([`EditorProps`], [`GestureMap`], [`ScrollView`],
//! [`Place`], [`Flow`], [`Range`]) with the small vocabularies they are built
//! from, which are a detail of a variant's payload rather than part of the
//! model's shape. All of them are descendants, so they share the private
//! prop-reading helpers ([`parse`]) without exposing them.
//!
//! Per-widget *behavior* (drawing, hit-testing, editing) is not here at all --
//! it lives in each widget's own module (`bpf`, `pianoroll`, `track`, `patch`,
//! `textedit`, ...); this module owns only the typed data and its wire mapping.

use crate::host::diag;
use std::sync::Arc;

use serde_json::{Map, Value};

use super::guidef::GuiNode;
// Sibling widget modules the wire matches reach via `super::` -- re-imported here
// so the `build`/`apply` child modules resolve the same paths (a descendant sees
// the parent's private `use` items).

mod apply;
mod axes;
pub mod docked;
pub mod element;
pub mod in_place;
pub mod kept;
pub mod own;
pub(crate) mod parse;
mod props;
mod query;
pub mod reconcile;
mod section;
pub(crate) mod size;
pub mod takes;

#[cfg(test)]
mod tests;

pub use crate::host::values::length::{Length, TextSize};
pub(crate) use axes::{AXES, flatten as flatten_axes, flatten_tree as flatten_tree_axes};
pub use element::{Claim, Element, Held, Needs};
pub(crate) use props::suffix;
pub use props::{
    Align, Anchor, Axis, BRUSH, Change, DockEdge, DrawnLine, EditorProps, Flow, GestureMap,
    GesturePlan, GestureStep, Group, Layout, Marker, MenuShown, Place, Range, Rate, Ruler,
    RulerDir, RulerY, ScrollView, SourceWindow, Span, TimeCount, Warp, YMeasure, markers_json,
};
pub use section::{Section, Side, sections_of};
pub use size::Natural;

use parse::*;

/// The typed kind of a widget, with the fields the renderer needs.
#[derive(Debug, Clone)]
pub enum WidgetKind {
    /// A top-level window (a GuiDef root): title, requested size, child layout.
    Window {
        title: Option<String>,
        width: u32,
        height: u32,
        layout: Layout,
        flow: Flow,
        /// The `hug` prop: the window's size follows its content
        /// ([`Widget::hug_size`]) on the axes where the composition is defined,
        /// falling back to the declared `w`/`h` on the others. Off by default.
        hug: bool,
        /// The `status` prop: whether this window carries the host's **status
        /// bar** along its bottom edge ([`crate::host::status`]). **On by
        /// default** -- the bar is the host's own voice, and the refusals it
        /// exists to show were already being said into nothing. A window that
        /// wants the pixels back turns it off.
        status: bool,
        /// The `status_items` prop: **what the owner says on the bar**, a
        /// list of sections ([`Section`]) -- the
        /// interpreter's state, a file's sample rate, a button that switches
        /// the look. None by default.
        status_items: Vec<Section>,
        /// The `plays` prop: **the window's owner plays it**. The space bar
        /// is then the window's own `play` verb, with the loop switch beside
        /// it, whatever the pointer is over -- an application plays its take
        /// through its own playback, and the host's monitor stays out. Off by
        /// default.
        plays: bool,
        /// The `keys` prop: **the key table's scopes in force in this
        /// window** ([`keymap`](super::keymap)), read before its own rows --
        /// an editor names the mode it is in, and that mode's keys are the
        /// window's. None by default.
        keys: Vec<String>,
        /// The `metrics` prop: **the window's own sizes**, a table of size
        /// roles over the ones its application is drawn with, as `theme` is
        /// over its colors ([`crate::host::style`]). None by default.
        metrics: Option<Map<String, Value>>,
        /// The `ask_close` prop: **the window's owner is asked before it
        /// closes**. The close mark on its frame (and, on the desktop, Escape
        /// with nothing open) reports the window's `close` verb instead of
        /// closing it, and the owner frees the window once nothing is left to
        /// lose ([`Host::close_request`](crate::host::Host::close_request)).
        /// Off by default: a window closes at once.
        ask_close: bool,
        /// The `answers` prop: **the window's owner answers every report**
        /// (`/gui_ack`), so a control keeps the hand's value until the owner
        /// has said what it took. Off, the default, for an owner that only
        /// listens: what the hand leaves is the value.
        answers: bool,
        /// The `main` prop: **the element the window's commands address**
        /// when nothing holds the focus -- a menu entry's verb, a tool's, a
        /// key's. An application names its view (the multitrack, the roll, the
        /// take) so that its menu acts on it before a hand has been in it.
        /// None by default.
        main: Option<i32>,
        /// The `progress` prop, with `progress_label`: **work the owner is
        /// doing for this window**, as a fraction in `0..1` and what it is
        /// called -- an offline render an edit waits on. Drawn at the right
        /// end of the status bar, and as a panel over the window's content,
        /// while it is set; a negative value takes it away. A fact the owner has and the host has not, so it is a prop
        /// like any other, never a line of the status bar's history.
        progress: Option<(f32, String)>,
        /// The `activation` prop: **the owner is told when the window is
        /// activated** -- it gains or loses the platform's focus, or its page
        /// is shown or put away -- as the window's `"activated"` verb. What an
        /// editor over files checks them on, as a desktop program does when
        /// its window comes back. Off by default: a window's owner hears
        /// nothing it did not ask for.
        activation: bool,
        /// The `history` prop: **the window keeps an undo order of its
        /// own** ([`crate::host::panel`]) -- what a hand does to its controls,
        /// bound or not, which `undo` and `redo` walk in the host instead of
        /// being reported to the owner. Read when the window is defined. Off
        /// by default: an ordinary GuiDef holds no history.
        history: bool,
        /// The `dock_page` prop: **the page of the dock the window opens
        /// on** ([`crate::host::dock`]), made if the dock has none of that
        /// name, and shown as the window opens -- how an application gives
        /// its kind of work an arrangement of its own. None by default: the
        /// window opens on the page shown. A host with no dock reads nothing
        /// in it.
        dock_page: Option<String>,
        /// The `dock_edge` prop, `"top"` or `"bottom"`: **the window stands
        /// along that edge of the dock** ([`crate::host::dock::Edge`]), across
        /// its width, on every page and outside the panels, at the height it
        /// declares -- an application's bar or its footer. Its menu then
        /// shares the row with its tree: the titles first, the tree after
        /// them. None by default: the window is a panel.
        dock_edge: Option<DockEdge>,
        /// **Where its bar shows a menu from** in a dock with an
        /// application's bar ([`MenuShown`]): the
        /// host's state, not a prop, so a window is defined showing its own.
        menu_shown: MenuShown,
        /// The `dock_tab` prop: **the window is a document**, shown in its
        /// panel as a tab even when it is the panel's only window, as an
        /// editor's file is. Off by default: a panel of one window shows a
        /// bar with its title, as a tool's panel does, and tabs appear when
        /// it holds several.
        dock_tab: bool,
        /// The `dock_fold` prop: **its panel may fold to its bar** in a dock,
        /// where it stands in a column, by a fold mark after the grip. Off by
        /// default, so a panel's bar is what it always was.
        dock_fold: bool,
        /// The `dock_stay` prop: **its panel stays in the dock it is in**:
        /// its menu offers no other page and no window of its own, and the
        /// dock's `undock` refuses it. Off by default.
        dock_stay: bool,
        /// The `header` prop: **the element whose strip of tools is the
        /// window's header** ([`crate::host::header`]), drawn in a band along
        /// the window's top -- in a dock, in its panel's bar -- rather than
        /// along the element's own top. Only an element that carries a strip
        /// can be named; None by default.
        header: Option<i32>,
        /// The `closable` prop: **whether a hand may close the window** --
        /// in a dock, its tab's close mark, its bar's and its menu's Close.
        /// On by default; an editor's post window is not, since nothing
        /// would open it again.
        closable: bool,
        /// The `modified` prop: **the window's work has changes not kept**,
        /// shown in a dock as a dot on its tab in place of the close mark,
        /// which turns into the mark under the hand. Off by default.
        modified: bool,
        /// The `dock_tip` prop: **what its tab says under a resting
        /// pointer** in a dock -- an editor's file's path. None by default.
        dock_tip: Option<String>,
        /// The `dock_icon` prop: **the icon an application's page tab
        /// leads with** in a dock, a name of the icons the host carries,
        /// so the kind reads at a glance beside the document's name. None
        /// by default.
        dock_icon: Option<String>,
        /// The `remember` prop: **the key the host keeps this window's size
        /// under** ([`remember`](crate::host::remember)). A window that names one
        /// opens at the size it was last left at, wherever its owner opens it
        /// from; one that names none opens at its declared size. None by
        /// default.
        remember: Option<String>,
    },
    /// A nestable container.
    Panel {
        layout: Layout,
        flow: Flow,
        /// The `hug` prop: this panel's **natural size** is the composition of
        /// its children's, instead of the elastic surface a container is by
        /// default (see [`size`]). Off by default, so no existing def moves.
        hug: bool,
        /// What the container shows of itself: a title, a frame, whether it is
        /// folded, whether it is a dialog ([`Group`]).
        group: Group,
    },
    /// A container showing **one child at a time**: the one at `index`, filling
    /// the container's area (its `flow`'s margin inset). The others are hidden
    /// -- skipped by the layout, so they are neither drawn nor hit -- but they
    /// stay in the tree, which is what makes a switch cheap: a hidden heavy
    /// element keeps its GPU slot and its bus watch, since both are collected
    /// from the tree and not from the placements, so flipping back re-uploads
    /// nothing.
    ///
    /// An `index` outside the children shows nothing, deliberately: it is a
    /// blank page, not a clamped one, so a pager cannot silently show the wrong
    /// child. With `index` bound to a `toggle` or a `menu`
    /// ([`bind`](super::bind)) this is the whole of tabs, a pager, and
    /// alternating two views of one signal -- composition, not a widget.
    ///
    /// It carries a `margin` rather than a whole [`Flow`]: a stack makes no
    /// arrangement, so the `gap` between children and a `grid`'s column count
    /// have nothing to mean here.
    Stack {
        index: i32,
        margin: Option<Length>,
        /// The `hug` prop, as a panel's -- composed over **every** page rather
        /// than the shown one, so flipping a pager does not resize it.
        hug: bool,
    },
    /// The 2D workspace: a container whose children live in a **virtual
    /// content area** seen through a scrolling, zooming window ([`ScrollView`]).
    /// General first -- the default pans both axes and zooms at the cursor; the
    /// constrained scroll views (`axis`, `zoom: 0`) degrade from it by
    /// configuration. `layout` arranges the children *inside* the content
    /// area (default `free`), exactly as a panel does inside its rect.
    Scroll {
        layout: Layout,
        flow: Flow,
        view: ScrollView,
    },
    /// A **free-standing time ruler**: the shared axis of a navigation group,
    /// drawn as a strip the *document* places -- the DAW's ruler above its
    /// tracks.
    ///
    /// It exists because a ruler over a multitrack belongs to the **axis**, not
    /// to any one lane. A `track`'s own `ruler` strip is reserved out of that
    /// lane's height, so ruling a stack of lanes meant picking one to carry it
    /// (and to pay for it), and the strip then sat wherever that lane happened
    /// to be -- between two lanes, unless it was the last. This widget owns its
    /// own box instead: put it above the lanes (or below) and no lane loses a
    /// pixel.
    ///
    /// It is a timeline widget like any other (`is_timeline`): it joins the
    /// group named by `editor.link` and reads that group's window, so it labels
    /// exactly what the lanes show and moves with them. A press locates the
    /// transport, as a lane's own ruler strip does. Its thickness is the `h`
    /// place prop, like any other widget's -- the builders default it.
    TimeRuler { editor: EditorProps },
    /// **A dock**: its children are its leaves (the first the work, with
    /// no bar, the others its panels), each placed in the rectangle the
    /// dock measures for it, and shown, folded or behind another's tab as
    /// the dock's hand leaves it ([`docked::Docked`], `host::dock`).
    Dock { dock: Box<dyn docked::Docked> },
    /// A shared time axis with superimposed editable bodies.
    Pane {
        editor: EditorProps,
        label: Option<String>,
    },
    /// A **registered element**: a leaf this build renders through the
    /// [`Element`] trait rather than through an arm of this enum, built by the
    /// constructor a program registered under the wire type it answers to
    /// ([`element::register`]).
    ///
    /// It sits beside the built-ins rather than replacing them: the built-in
    /// names are matched first, so a registration can neither shadow one nor
    /// change what an existing def means, and a name nothing registered stays
    /// [`Unknown`](WidgetKind::Unknown) -- laid out and not painted, the
    /// behavior an older host already has against a newer script.
    Custom(Box<dyn Element>),
    /// A type this build does not render yet. Laid out so it reserves space, but
    /// not painted. Carries the type tag for logs.
    Unknown(String),
}

/// The default window size when a GuiDef omits `w`/`h`.
pub(crate) const DEFAULT_WINDOW: (u32, u32) = (640, 360);

/// A typed widget node: its id (the root's comes from the `/gui_def` argument),
/// its kind, and its children (only containers have any).
#[derive(Debug, Clone)]
pub struct Widget {
    pub id: Option<i32>,
    pub kind: WidgetKind,
    /// What it measured of itself in the layout pass running now
    /// ([`size::Measured`]).
    pub measured: size::Measured,
    /// The generic layout props (`w`/`h`/`weight`/`x`/`y`) this widget carries.
    pub place: Place,
    /// The `theme` prop: a partial role table (`role -> "#rrggbb[aa]"`, the
    /// same shape as the TOML style file) overlaying the parent's theme for
    /// this widget's whole subtree -- a **theme group**.
    pub theme_over: Option<Map<String, Value>>,
    /// The `color` prop: the single-color shorthand -- an overlay of just the
    /// roles that carry this widget's function (see
    /// [`Theme::accent_seeded`](clausters_gui_draw::theme::Theme::accent_seeded)).
    pub color: Option<clausters_gui_draw::theme::Tint>,
    /// The `gestures` prop: the container's own (modifier -> plan) table, replacing
    /// the default its kind carries ([`GestureMap::of_kind`]). `None` on the
    /// overwhelming majority of widgets, which are not containers and whose
    /// press is the element's.
    pub gestures: Option<GestureMap>,
    /// The `opacity` prop: how opaque this widget's **subtree** draws, `1.0`
    /// (fully opaque) when it says nothing. Declared here and resolved into
    /// [`alpha`](Self::alpha) -- a group's opacity multiplies its children's,
    /// the way a theme group's overlay reaches them.
    pub opacity: Option<f32>,
    /// The `radius` prop: the corner radius this widget's own boxes are drawn
    /// with, in **logical** pixels (the placement's scale resolves it, like
    /// every other length on the wire). `None` is a square corner. Unlike
    /// `opacity` it is this widget's alone -- a container's rounding says
    /// nothing about the controls inside it.
    pub radius: Option<f32>,
    /// The resolved theme this widget draws with, produced at mutation points
    /// by [`resolve_style`] (an [`Arc`] clone per widget, so the per-frame
    /// path reads exactly one theme and pays nothing). `None` until the first
    /// resolve -- the renderer falls back to the host theme.
    pub theme: Option<Arc<clausters_gui_draw::theme::Theme>>,
    /// The resolved opacity of this widget, the product of its own `opacity`
    /// and every ancestor's -- written at the same mutation point as
    /// [`theme`](Self::theme), never per frame. The radius is not here because
    /// it does not inherit and because it is logical: the frame resolves it
    /// against the placement's scale.
    pub alpha: f32,
    /// Whether this widget is **drawn**. `true` for everything a container has
    /// not hidden.
    ///
    /// It is the visualization half of the same idea the active layer is the
    /// editing half of: the layered contents of a container are a stack of
    /// pictures, and which of them are shown is a separate question from which
    /// one a hand is editing -- several drawn at once, one edited. A hidden
    /// layer is not placed, so it is neither drawn nor hit nor selectable by
    /// pointing at it, and it keeps its address in the stack
    /// ([`crate::host::layers`]) so showing it again changes nothing else.
    ///
    /// **Only a container writes it**, through its `hidden` prop
    /// ([`layers::Selection::set_hidden`](crate::host::layers::Selection::set_hidden)),
    /// and that is deliberate rather than incidental: a container's contents
    /// share one rectangle, so hiding one costs the others nothing. Hiding a
    /// widget a *layout* gave space to is a question about that space -- does
    /// the gap close, or stay? -- and the answer belongs with the pass that
    /// hands it out, on the day something needs it.
    pub visible: bool,
    /// **Where on its container's time axis this node sits**, when it occupies
    /// a stretch of it rather than the whole: `(at, dur)` in the container's
    /// own units, from the `at`/`dur` props. `None` -- the ordinary case -- fills
    /// whatever the container gives it.
    ///
    /// It is what makes a body a **placement** rather than an overlay: a clip
    /// whose take is three segments of three different files holds three take
    /// bodies, each over its own stretch of the clip, each with its own window
    /// onto its own source. The clip's own `offset`/`dur` are the same idea one
    /// level up, which is why the words are the same one level down.
    pub span: Option<(f64, f64)>,
    /// **What of the samples behind it this node shows**: where its own time
    /// zero reads in the source, whether the window loops, whether the picture
    /// is fitted instead of read frame for sample ([`SourceWindow`]).
    ///
    /// `None` means *the container's* -- a body with no window of its own is
    /// drawn through the clip's, which is every clip written as flat props. A
    /// clip's own `None` is the identity window (from the first frame, once).
    pub window: Option<SourceWindow>,
    /// The **active edit layer** of this widget's layered contents: the
    /// placement (the default), or one of the children that fills a
    /// [`BodyRole`](element::BodyRole).
    ///
    /// It is on the node rather than in a [`WidgetKind`] variant because
    /// layering is not one widget's idea. A `clip` is the first container that
    /// draws several editable things on one rectangle; an audio editor's view
    /// is the next, and a container that grows contents later grows layers
    /// with them. The rules -- one layer acts at a time, and only it offers an
    /// affordance -- are [`crate::host::layers`], and this is where the answer
    /// is kept.
    pub layer: super::layers::Layer,
    /// Whether this widget is in the **hand's selection** -- a clip a marquee
    /// swept over, which a block move, a quantize or a delete then acts on as
    /// one.
    ///
    /// It is here for the reason [`layer`](Self::layer) is: a selection is not
    /// one widget's idea. The roll keeps its selected *notes* as indices,
    /// because a note is a row in a list the element owns; a clip is a node of
    /// the tree, so the only place its mark can live is the node.
    ///
    /// **Native view state, and it does not travel.** A selection is what a
    /// hand is holding, not what the multitrack is -- the document is explicit
    /// that what a view is currently editing is never part of it -- so nothing
    /// on the wire sets or reports this, exactly as nothing reports which notes
    /// a roll has selected.
    pub selected: bool,
    /// The `menu` prop: a tree of entries ([`crate::host::menu`]). On a
    /// **window** it is the menu bar, drawn by the host as a band along the top
    /// edge; on a **button** it is the list a press opens under it.
    pub menu: Option<Vec<super::menu::Entry>>,
    /// The `actions` prop: on a **window**, its owner's actions as they read
    /// now, by verb -- what the bar's entries, the tools and the keys are
    /// enabled, checked and refused by ([`crate::host::actions`]). Replaced
    /// whole each time the owner sends it; empty for a window whose owner
    /// describes none.
    pub actions: std::collections::BTreeMap<String, clausters_editing::verbs::ActionState>,
    /// The `context` prop: the menu the secondary button (or a held press)
    /// opens at the pointer. The nearest ancestor that carries one answers, so
    /// a container's context menu serves everything inside it that has none.
    pub context: Option<Vec<super::menu::Entry>>,
    /// The `enabled` prop, as declared: `false` takes this widget and its
    /// whole subtree out of the hand's reach. Resolved into
    /// [`live`](Self::live).
    pub enabled: bool,
    /// Whether this widget can be acted on: its own `enabled` and every
    /// ancestor's. Written at the mutation point that resolves the theme, like
    /// [`alpha`](Self::alpha) -- never per frame.
    pub live: bool,
    /// The `tip` prop: a short text shown beside the pointer once it rests on
    /// this widget.
    pub tip: Option<String>,
    /// The `shortcut` prop: the verb whose key this widget's tip shows -- for
    /// a widget a key presses that is no tool, a latch above all. A tool's is
    /// the verb it performs and needs no naming.
    pub shortcut: Option<String>,
    /// The `takes` prop: the carries it takes anywhere over it, as a target
    /// with no code of its own ([`takes`]). Empty for nearly every widget.
    pub takes: Vec<takes::Takes>,
    /// The `remember` prop of a widget inside a window: the name its state
    /// is kept under in its window, and with which layer ([`kept`]). `None`
    /// for nearly every widget, which keeps nothing; a window's own
    /// `remember` is its key, on its kind.
    pub remember: Option<kept::Remember>,
    pub children: Vec<Widget>,
}

/// Applies one `/gui_set` key/value to a widget: its kind's own keys, plus --
/// for a `clip` -- the props of the bodies it holds as children. See
/// [`apply::apply_widget`].
pub fn apply_widget(widget: &mut Widget, key: &str, v: &Value) -> bool {
    apply::apply_widget(widget, key, v)
}

/// The `opacity` prop's value: a fraction, clamped to `[0, 1]`.
pub(crate) fn opacity_value(v: &Value) -> Option<f32> {
    let n = v.as_f64()?;
    n.is_finite().then(|| (n as f32).clamp(0.0, 1.0))
}

/// The `radius` prop's value: a **logical** length, so it is left as declared
/// (the frame scales it and each box clamps it to half its shorter side).
pub(crate) fn radius_value(v: &Value) -> Option<f32> {
    let n = v.as_f64()?;
    (n.is_finite() && n >= 0.0).then_some(n as f32)
}

/// Applies one numeric style prop from a `/gui_set`: a negative number clears
/// it back to the default, any other usable one sets it, and anything else is
/// not this key's value at all.
fn set_style_number(
    slot: &mut Option<f32>,
    v: &Value,
    read: impl Fn(&Value) -> Option<f32>,
) -> bool {
    match v.as_f64() {
        Some(n) if n.is_finite() && n < 0.0 => {
            *slot = None;
            true
        }
        Some(_) => match read(v) {
            Some(n) => {
                *slot = Some(n);
                true
            }
            None => false,
        },
        None => false,
    }
}

/// How much of its strength a disabled widget keeps, over the quieter inks it
/// is drawn in: it says it cannot be used and is still read, on either ground.
const DISABLED: f32 = 0.7;

/// Resolves every widget's **style** references: its theme and its opacity.
///
/// Walking from `base` (the host theme), a `theme` prop overlays the inherited
/// table for its subtree, a `color` prop re-seeds the function roles for its
/// one widget, and an `opacity` prop multiplies the opacity its subtree draws
/// at -- all at this **mutation point** (a `/gui_def`, a `/gui_set`), never per
/// frame. Recursive and cheap by construction: a widget with none of them
/// shares its parent's `Arc` and its parent's alpha.
pub fn resolve_style(widget: &mut Widget, base: &Arc<clausters_gui_draw::theme::Theme>) {
    resolve_style_under(widget, base, 1.0, true);
}

fn resolve_style_under(
    widget: &mut Widget,
    base: &Arc<clausters_gui_draw::theme::Theme>,
    alpha: f32,
    live: bool,
) {
    // `enabled` composes the way opacity does: a disabled group disables what
    // is inside it, whatever each child says of itself.
    let live = live && widget.enabled;
    widget.live = live;
    // Opacity **composes**: a control at 0.5 inside a panel at 0.5 draws at
    // 0.25, which is what makes a fade a property of a group rather than of one
    // box. What it is not is layer compositing -- see [`clausters_gui_draw::paint::Ink`].
    // And a disabled widget is drawn fainter ([`DISABLED`]) -- once, where it
    // is disabled, for its whole subtree.
    let disabled = if widget.enabled { 1.0 } else { DISABLED };
    let alpha = (alpha * widget.opacity.unwrap_or(1.0) * disabled).clamp(0.0, 1.0);
    widget.alpha = alpha;
    let group = match &widget.theme_over {
        Some(table) => {
            let mut t = (**base).clone();
            for warning in t.overlay_json(table) {
                diag::warn!("widget {:?}: {warning}", widget.id);
            }
            Arc::new(t)
        }
        None => base.clone(),
    };
    // **A window along a dock's edge is the application's bar or its
    // footer**: a bar stands on its menus' ground, as every application's
    // does, and a footer on the status bar's, the rows inside them with them
    let group = match widget.kind {
        WidgetKind::Window {
            dock_edge: Some(edge),
            ..
        } => {
            let mut t = (*group).clone();
            t.background = match edge {
                DockEdge::Top => t.popup,
                DockEdge::Bottom => t.status_bar,
            };
            t.panel = t.background;
            Arc::new(t)
        }
        // **What a group stands on is the ground of all it holds**: a stack
        // or a plane inside it washes its own area in the panel's role
        WidgetKind::Panel {
            group: Group {
                ground: Some(ground),
                ..
            },
            ..
        } => {
            let mut t = (*group).clone();
            t.panel = ground.on(&t);
            Arc::new(t)
        }
        _ => group,
    };
    let own = match widget.color {
        Some(tint) => Arc::new(clausters_gui_draw::theme::Theme::accent_seeded(
            &group,
            tint.on(&group),
        )),
        None => group.clone(),
    };
    // Out of the hand's reach, it draws the same picture in quieter roles.
    widget.theme = Some(if live { own } else { Arc::new(own.disabled()) });
    for child in &mut widget.children {
        resolve_style_under(child, &group, alpha, live);
    }
}

/// The `actions` prop as the readings it carries: an object, or that object
/// as the JSON string a `/gui_set` carries a structural value in. `None` for
/// anything else, which leaves the readings as they were.
pub(crate) fn actions_of(
    v: &Value,
) -> Option<std::collections::BTreeMap<String, clausters_editing::verbs::ActionState>> {
    match v {
        Value::String(s) => serde_json::from_str(s).ok(),
        other => serde_json::from_value(other.clone()).ok(),
    }
}

impl Widget {
    /// **Every widget of it a reader sees**, in order: visible, and on the
    /// shown page of a stack.
    pub(crate) fn each_read(&self, each: &mut impl FnMut(&Widget)) {
        if !self.visible || self.kind.is_closed_dialog() {
            return;
        }
        each(self);
        if let WidgetKind::Stack { index, .. } = &self.kind {
            if let Some(page) = usize::try_from(*index)
                .ok()
                .and_then(|i| self.children.get(i))
            {
                page.each_read(each);
            }
            return;
        }
        for child in &self.children {
            child.each_read(each);
        }
    }

    /// **The default button of the dialog it is**, the one Enter in a field
    /// presses: the first a reader sees that names itself `default` and can
    /// be pressed.
    pub(crate) fn default_button(&self) -> Option<i32> {
        let mut found = None;
        self.each_read(&mut |w| {
            if found.is_none() && w.enabled && w.kind.as_element().is_some_and(|el| el.is_default())
            {
                found = w.id;
            }
        });
        found
    }

    /// **The button of the dialog it is that `chord` presses**: the first a
    /// reader sees that names it and can be pressed.
    pub(crate) fn chord_button(&self, chord: &crate::host::keymap::Chord) -> Option<i32> {
        let mut found = None;
        self.each_read(&mut |w| {
            if found.is_none()
                && w.enabled
                && w.kind.as_element().and_then(|el| el.chord()) == Some(chord)
            {
                found = w.id;
            }
        });
        found
    }

    pub(crate) fn bind_pane(&mut self) {
        if let WidgetKind::Pane { editor, .. } = &mut self.kind {
            editor.link = editor.link.or(self.id);
            let link = editor.link;
            for child in &mut self.children {
                if let Some(el) = child.kind.as_element_mut() {
                    el.set_body();
                }
                if let Some(axis) = child.kind.editor_mut() {
                    axis.link = link;
                    axis.ruler = Ruler::Off;
                    axis.sample_rate = editor.sample_rate;
                }
            }
        }
    }

    /// Applies a `/gui_set` of the style props (`theme`, `color`, `opacity`,
    /// `radius`) to this widget. A `theme` value rides as a JSON object or its
    /// string carrier (the scalar wire, like `points`); an empty string (or
    /// empty object) clears the group, an empty `color` clears the accent, and
    /// a negative `opacity`/`radius` clears that prop back to the default.
    /// Returns whether the key was a style key that applied -- the caller
    /// re-resolves the window's style.
    pub fn style_apply(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "color" => match v.as_str() {
                Some("") => {
                    self.color = None;
                    true
                }
                Some(hex) => match clausters_gui_draw::theme::Tint::parse(hex) {
                    Some(c) => {
                        self.color = Some(c);
                        true
                    }
                    None => false,
                },
                None => false,
            },
            "theme" => {
                let value = match v {
                    Value::String(s) if s.is_empty() => Value::Object(Default::default()),
                    Value::String(s) => match serde_json::from_str::<Value>(s) {
                        Ok(parsed) => parsed,
                        Err(_) => return false,
                    },
                    other => other.clone(),
                };
                match value.as_object() {
                    Some(table) if table.is_empty() => {
                        self.theme_over = None;
                        true
                    }
                    Some(table) => {
                        self.theme_over = Some(table.clone());
                        true
                    }
                    None => false,
                }
            }
            // Both are plain numbers, and a **negative** one clears the prop --
            // the same escape an empty `color` is, since no number in either
            // range means "say nothing".
            "opacity" => set_style_number(&mut self.opacity, v, opacity_value),
            "radius" => set_style_number(&mut self.radius, v, radius_value),
            _ => false,
        }
    }

    /// Applies a `/gui_set` of the props **every widget carries** beside its
    /// style: `menu`, `context`, `enabled`, `tip` and `takes` -- and a window's
    /// `glyphs`. Returns whether the key was one of them and applied.
    ///
    /// `enabled` composes down the tree, so the caller re-resolves the window
    /// after it -- the same mutation point a theme goes through.
    pub fn common_apply(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "layer" => {
                let Some(mut selection) = super::layers::Selection::of(self) else {
                    return false;
                };
                let Some(layer) = v.as_str().and_then(|name| selection.parse(name)) else {
                    return false;
                };
                selection.set(layer);
                true
            }
            "hidden" => {
                let Some(names) = v.as_str() else {
                    return false;
                };
                let Some(mut selection) = super::layers::Selection::of(self) else {
                    return false;
                };
                selection.set_hidden(names);
                true
            }
            "actions" => match actions_of(v) {
                Some(actions) => {
                    self.actions = actions;
                    true
                }
                None => false,
            },
            "menu" => {
                self.menu = (!v.is_null()).then(|| super::menu::parse(v));
                true
            }
            "context" => {
                self.context = (!v.is_null()).then(|| super::menu::parse(v));
                true
            }
            "enabled" => truthy(v).map(|b| self.enabled = b).is_some(),
            "tip" => {
                self.tip = v.as_str().filter(|t| !t.is_empty()).map(str::to_string);
                true
            }
            "shortcut" => {
                self.shortcut = v.as_str().filter(|v| !v.is_empty()).map(str::to_string);
                true
            }
            "takes" => {
                self.takes = takes::parse(v);
                true
            }
            "remember" if !matches!(self.kind, WidgetKind::Window { .. }) => {
                self.remember = kept::parse(v);
                true
            }
            // a window's own: more outlines for the characters its text uses
            "glyphs" if matches!(self.kind, WidgetKind::Window { .. }) => v
                .as_object()
                .map(clausters_gui_draw::font::outline::set)
                .is_some(),
            _ => false,
        }
    }

    /// Applies a `/gui_set gestures` to this container: the same overlay the
    /// prop takes at build time, on top of the kind's defaults -- so a set names
    /// only the modifiers it changes and an empty table restores the defaults.
    /// Returns whether the value was usable.
    pub fn gestures_apply(&mut self, v: &Value) -> bool {
        let mut map = GestureMap::of_kind(&self.kind);
        if !map.overlay(v) {
            return false;
        }
        self.gestures = Some(map);
        true
    }

    /// **Whether it is an icon with more to choose from**: a tool shown as its
    /// symbol alone, over a menu it opens or a `context` the secondary button
    /// does. The frame marks it so ([`controls::more_mark`]).
    ///
    /// [`controls::more_mark`]: crate::host::graphics::controls::more_mark
    pub(crate) fn has_more(&self) -> bool {
        let listed = |menu: &Option<Vec<super::menu::Entry>>| {
            menu.as_ref().is_some_and(|entries| !entries.is_empty())
        };
        (listed(&self.menu) || listed(&self.context))
            && (self.kind.as_element()).is_some_and(|el| el.lone_symbol().is_some())
    }

    /// **How wide the brush in hand is**, in logical pixels, where a plain
    /// drag over this view is a brush.
    pub(crate) fn brush_in_hand(&self) -> Option<f64> {
        let plain = self.gestures?.plain;
        let brush = plain.steps().any(|step| step == GestureStep::Brush);
        self.kind
            .editor()
            .filter(|_| brush)
            .map(|editor| editor.brush.max(1.0))
    }

    /// Every widget in this subtree, `self` first and each child's subtree in
    /// order -- the tree's one traversal.
    ///
    /// Nearly everything a pass wants from the tree is a filter over this: the
    /// live buses a window reads, the timeline views on an axis, the ids the
    /// server leg must query. Writing each of those as its own recursion is
    /// what the walk-shaped helper functions used to be, and every one of them
    /// had to re-state the same two lines to get the order right.
    ///
    /// Order is **pre-order**, which is the order the layout emits and the
    /// order the drawing depends on: a parent is seen before the children it
    /// contains.
    pub fn descendants(&self) -> Descendants<'_> {
        Descendants { stack: vec![self] }
    }

    /// **The name typed in place in this tree**, while one is open: the
    /// widget whose it is and the field
    /// ([`InPlaceField`](in_place::InPlaceField)). One at most,
    /// since a name is given as anything else is pressed.
    pub(crate) fn in_place(&self) -> Option<(i32, &dyn in_place::InPlaceField)> {
        self.descendants().find_map(|w| {
            let field = w.kind.as_element()?.in_place()?;
            Some((w.id?, field))
        })
    }

    /// The widget with id `id` anywhere in this tree.
    pub fn find(&self, id: i32) -> Option<&Widget> {
        self.descendants().find(|w| w.id == Some(id))
    }

    /// Runs `f` over this widget and every one below it -- the mutable
    /// counterpart of [`descendants`](Self::descendants), for a pass that
    /// writes the same field everywhere (clearing a selection).
    pub fn walk_mut(&mut self, f: &mut impl FnMut(&mut Widget)) {
        f(self);
        for c in &mut self.children {
            c.walk_mut(f);
        }
    }

    /// The widget with id `id` anywhere in this tree, mutably (for `/gui_set`
    /// and interaction).
    pub fn find_mut(&mut self, id: i32) -> Option<&mut Widget> {
        if self.id == Some(id) {
            return Some(self);
        }
        self.children.iter_mut().find_map(|c| c.find_mut(id))
    }

    /// Takes the widget with id `id` -- and its subtree -- out of this tree,
    /// answering whether it was there. The root itself is not this door's to
    /// remove: a window goes by its own road.
    pub fn remove(&mut self, id: i32) -> bool {
        let before = self.children.len();
        self.children.retain(|c| c.id != Some(id));
        self.children.len() != before || self.children.iter_mut().any(|c| c.remove(id))
    }
}

/// The pre-order walk of a widget subtree ([`Widget::descendants`]).
///
/// An explicit stack rather than a recursion, so a caller can `filter`,
/// `find` or `any` over the tree and stop where it likes -- a deep tree costs
/// no call frames.
pub struct Descendants<'a> {
    stack: Vec<&'a Widget>,
}

impl<'a> Iterator for Descendants<'a> {
    type Item = &'a Widget;

    fn next(&mut self) -> Option<&'a Widget> {
        let widget = self.stack.pop()?;
        // Reversed, so the pop order is the children's own order.
        self.stack.extend(widget.children.iter().rev());
        Some(widget)
    }
}

impl WidgetKind {
    pub fn apply(&mut self, key: &str, v: &Value) -> bool {
        apply::apply_kind(self, key, v)
    }
}
