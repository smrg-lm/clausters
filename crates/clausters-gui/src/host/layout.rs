//! The layout engine: place a typed widget tree into pixel rectangles.
//!
//! Pure geometry, no GPU: given the window's content area and a [`Widget`] tree,
//! it assigns every widget a [`Rect`] in **physical pixels** (top-left origin, the
//! same space `wgpu::RenderPass::set_viewport` wants), so the renderer just sets
//! each widget's viewport and draws into its own clip space. A container splits
//! its area among its children by its [`Layout`]: `col` stacks them vertically,
//! `row` side by side, `grid` into a grid (near-square, or `cols` columns),
//! `free` overlays or positions them. **One pass, no measurement, no constraint
//! solver** -- a deliberate boundary: when a layout needs negotiation, the
//! answer is explicit sizes.
//!
//! Along a `row`/`col` main axis the size resolves in **one order**: an
//! explicit ([`Place::w`] / [`Place::h`]) size takes exactly that; else an
//! explicit [`Place::weight`] takes that share of the leftover (the escape
//! hatch that still stretches a button); else the widget's **natural size**
//! ([`Widget::natural_size`] -- a pure function of the metrics, and of the
//! widget's content only where a container asked to be fitted to it) takes
//! exactly what it wants; else the child shares the
//! leftover at weight 1. So a `col` of controls is a stack of control-high rows
//! with the leftover under them, and a `col` of surfaces still splits evenly.
//! A container is one of those surfaces unless it carries **`hug`**, in which
//! case it wants its content ([`Widget::hug_size`]).
//! The cross axis fills. In `free`,
//! a child with any of `x`/`y`/`w`/`h` positions absolutely inside the
//! container (missing size = the rest of the area); a child with none keeps
//! the full-area overlay. A container's [`Flow`] tunes the inner `margin`, the
//! `gap` between children, and the `grid` column count.
//!
//! **Two pixel spaces, and this pass knows which is which.** The window's
//! chrome is **logical**: the wire's `w`/`h`/`x`/`y`/`margin`/`gap` are the
//! numbers a script wrote, and they reach physical pixels through the placement
//! [`Space`]'s scale -- the window's `ui_scale`, carried by the resolved
//! [`Metrics`] the pass is handed. Inside a `scroll` **workspace** that scale
//! drops to 1: a navigable plane keeps its own units, like the heavy views'
//! `render_width_px`, because it has a zoom of its own and its pan is written
//! in the pixels the pointer moves. So a strip declared `h: 28` is 28 logical
//! pixels of chrome on any display, while a box placed at `x: 400` on a
//! patcher's plane sits at content coordinate 400 and reaches pixels through
//! the plane's zoom -- which *defaults* to the window's scale
//! ([`ScrollView::zoom`]), since a plane's content unit is a display unit.
//!
//! [`ScrollView::zoom`]: super::widget::ScrollView::zoom

use std::collections::HashMap;

use super::timeline::{self, GroupKey, group_key};
use super::widget::{Anchor, Axis, Flow, Layout, Length, Place, RulerDir, Widget, WidgetKind};
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

/// The space a widget is placed in: how the wire's own lengths become this
/// space's coordinates, the scale everything in it is drawn at, and the size
/// table resolved there.
///
/// Three spaces exist, and every widget is in exactly one:
///
/// - **The window.** `unit` is the window's `ui_scale`, so a declared `h: 28` is
///   28 logical pixels; `scale` is the same, so the metrics and the text are the
///   window's own.
/// - **A workspace's content plane**, used to place a `scroll`'s direct children:
///   `unit` and `scale` are 1, because those placements are *content units* and
///   the whole rectangle is scaled by the plane's zoom afterwards. The table
///   there is the logical one, so a metric default (a `margin`, a `gap`) and a
///   natural size come out in content units too.
/// - **Inside a scrolled child**, whose rectangle is already scaled: `unit` and
///   `scale` are the product of the zooms over it. So its own children's declared
///   lengths, its metrics and its text all carry that zoom together -- a zoomed
///   box is an enlargement of itself, not a box with oversized text in it.
#[derive(Debug, Clone, Copy)]
struct Space {
    /// A declared length, into this space's coordinates -- and the scale the
    /// space is drawn at, since the two are the same number: text draws at
    /// `text_size * unit` and [`Space::metrics`] is resolved there.
    unit: f32,
    /// The accumulated zoom of the workspaces over this space (1.0 in the
    /// window). Carried so a nested plane composes with the one around it.
    zooms: f32,
    /// The size table at [`Space::unit`].
    metrics: Metrics,
    /// **Where a panel shown over the work begins under this space**, in the
    /// window's pixels: past every rectangle where none is, and inside a
    /// workspace, which moves what it holds from under it.
    foot: f32,
}

impl Space {
    /// The window's own space.
    fn window(metrics: &Metrics) -> Self {
        Self {
            unit: metrics.ui_scale,
            zooms: 1.0,
            metrics: *metrics,
            foot: f32::INFINITY,
        }
    }

    /// The content plane of a `scroll`, for placing its direct children:
    /// **content units**, measured with the logical table, so what the plane's
    /// zoom multiplies afterwards is one coherent set of numbers.
    fn plane(self) -> Self {
        Self {
            unit: 1.0,
            zooms: self.zooms,
            metrics: self.metrics.at(1.0),
            foot: f32::INFINITY,
        }
    }

    /// Inside a scrolled child, whose rectangle the plane's zoom has already
    /// scaled: an ordinary space again, at the accumulated zoom instead of the
    /// window's scale.
    fn scrolled(self, zoom: f32) -> Self {
        let zooms = self.zooms * zoom;
        Self {
            unit: zooms,
            zooms,
            metrics: self.metrics.at(zooms),
            foot: f32::INFINITY,
        }
    }

    /// One declared length in this space's coordinates.
    fn px(self, declared: Length) -> f32 {
        declared.px(&self.metrics, self.unit)
    }
}

/// One widget as the layout resolved it: where it is, what it is clipped to,
/// and the scale and size table it is drawn and hit-tested with.
///
/// `clip` is the rectangle the widget must stay visually inside -- `None` for
/// the window itself, the enclosing `scroll`'s area for anything scrolled (the
/// renderer clips its geometry to it, and hit-testing ignores the part outside
/// it).
#[derive(Debug, Clone, Copy)]
pub struct Placed<'a> {
    pub rect: Rect,
    pub clip: Option<Rect>,
    /// The scale this widget is seen at: the window's `ui_scale` outside any
    /// workspace, the accumulated `scroll` zoom inside one (nested workspaces
    /// compose). Text draws at `text_size * scale` and
    /// [`metrics`](Self::metrics) is resolved there, so a logical `text_size` is
    /// the same apparent size on any display and a zoomed box is an
    /// **enlargement of itself** -- padding, parts and text together -- rather
    /// than a box with oversized text in it.
    pub scale: f32,
    /// The size table this widget is drawn and hit-tested with: the host's,
    /// resolved at [`Placed::scale`] (see [`Metrics::at`]). The same table the
    /// layout measured it with, so a zoomed widget's parts keep their
    /// proportions instead of growing only where text is involved.
    pub metrics: Metrics,
    /// Where this widget's navigation group starts its bodies inside a
    /// member's rect -- the shared gutter of the axis it is on, `0` for anything
    /// that is not on one. Resolved once per window here, because the renderer
    /// and the hit-test must agree on it and both read this vector.
    pub indent: f32,
    /// The index of this widget's container in the returned vector, `None` for
    /// the root. The pass emits parent-before-child, so an ancestry is walked
    /// back from any placement without searching the tree for it: it is the
    /// containment the layout already knows, kept instead of thrown away.
    pub parent: Option<usize>,
    /// **The fit its container found for the lone symbols it holds**, `1.0`
    /// for every other placement ([`symbol_fit`]): what a lone symbol's text
    /// size is multiplied by, so a fixed grid of them shrinks together.
    pub text_fit: f32,
    /// **How much of its foot a panel shown over the work covers**, in pixels:
    /// a band takes no room from what it stands over, and what scrolls down
    /// scrolls on by this much, so its last row is seen beside it.
    pub covered: f32,
    pub widget: &'a Widget,
}

impl Placed<'_> {
    /// The layered parent and this body's declaration index, when it has one.
    pub(crate) fn pane<'a>(&self, placed: &'a [Placed<'a>]) -> Option<(&'a Widget, usize)> {
        let owner = placed.get(self.parent?)?.widget;
        if !matches!(owner.kind, WidgetKind::Pane { .. }) {
            return None;
        }
        let index = owner
            .children
            .iter()
            .position(|c| std::ptr::eq(c, self.widget))?;
        Some((owner, index))
    }
}

/// Lays out `root` into `area` (physical pixels), returning every widget with
/// its rectangle. The spacing a container does not name itself comes from the
/// host's metrics (`margin`/`gap`), so one table sizes every window; what the
/// wire *does* name is logical and reaches physical pixels through that table's
/// `ui_scale` -- pass the window's resolved table
/// ([`Host::metrics_for`](super::Host::metrics_for)), not the logical one.
pub fn layout<'a>(area: Rect, root: &'a Widget, metrics: &Metrics) -> Vec<Placed<'a>> {
    layout_on(area, root, metrics)
}

/// [`layout`] with the navigation windows its time containers place on -- the
/// form the renderer and the hit-test call, so a clip lands on the same pixels
/// for drawing and for dragging.
pub fn layout_on<'a>(area: Rect, root: &'a Widget, metrics: &Metrics) -> Vec<Placed<'a>> {
    layout_over(area, None, root, metrics)
}

/// [`layout_on`] with the area its dialogs stand over, when that is not the
/// window's own: a pane of a dock puts its dialog over the whole dock.
pub fn layout_over<'a>(
    area: Rect,
    over: Option<Rect>,
    root: &'a Widget,
    metrics: &Metrics,
) -> Vec<Placed<'a>> {
    // **One pass.** Every gutter is a role's width, never its labels': a
    // strip that grew with the digits a zoom wrote moved the picture beside
    // it, so the labels shrink to fit the strip instead (`font::fit_scale`).
    let placed = super::widget::size::measuring(root, metrics, || {
        place_all(area, over, root, metrics, group_indents(root, metrics))
    });
    // **Every layout a test makes checks the sizes kept from the last one**:
    // a copy keeps none, so a door that changed the tree and said nothing
    // (`host::trees`) places it elsewhere.
    #[cfg(test)]
    {
        let copy = root.clone();
        let last = super::widget::size::last_pass();
        let fresh = super::widget::size::measuring(&copy, metrics, || {
            place_all(area, over, &copy, metrics, group_indents(&copy, metrics))
        });
        super::widget::size::set_last(last);
        let at = |p: &[Placed]| -> Vec<_> { p.iter().map(|p| (p.widget.id, p.rect)).collect() };
        assert_eq!(at(&placed), at(&fresh), "sizes kept over a change");
    }
    placed
}

/// **The free-standing value ruler of placement `i`**, when one rules it --
/// its rectangle and the way it faces the view -- or `None`, where the view
/// rules its own vertical. A body of a pane is ruled by the ruler that names
/// its pane, which is how the body in hand gets it.
///
/// The one lookup the drawing and the hit-test both read, so what is grabbed
/// on the ruler is what was drawn there.
pub(crate) fn value_ruler_of(placed: &[Placed<'_>], i: usize) -> Option<(Rect, RulerDir)> {
    let p = placed.get(i)?;
    let own = p.widget.id;
    let owner = p.pane(placed).and_then(|(owner, _)| owner.id);
    placed.iter().find_map(|q| {
        let WidgetKind::Custom(el) = &q.widget.kind else {
            return None;
        };
        let (id, dir) = el.rules_y()?;
        (Some(id) == own || Some(id) == owner).then_some((q.rect, dir))
    })
}

/// **The body the samples of a placed timeline view map onto**, and whether
/// its axis has a vertical gesture surface beside it: `None` where the widget
/// is on no time axis. What stands over a view and lines up with it (its
/// overview) reads the same body its gestures do.
pub(crate) fn axis_body(p: &Placed<'_>, indent: f32, metrics: &Metrics) -> Option<(Rect, bool)> {
    let editor = p.widget.kind.editor()?;
    Some(match &p.widget.kind {
        WidgetKind::TimeRuler { .. } => (ruler_strip_body(p.rect, indent), false),
        WidgetKind::Pane { label, .. } => (
            timeline_body(p.rect, editor, label.is_some(), indent, metrics),
            false,
        ),
        // Every other member answers for itself: where the axis lies inside
        // its rect and whether it offers a vertical surface beside it. Only a
        // leaf whose picture is not "the rect minus its chrome" overrides the
        // generic body -- a roll's grid, with its strips stacked under it.
        kind => kind.axis_body(p.rect, indent, metrics).unwrap_or((
            timeline_body(p.rect, editor, false, indent, metrics),
            editor.y_strip(),
        )),
    })
}

/// **The view the overview at placement `i` shows**, as a placement, and the
/// window over its axis: `None` where `i` is no overview, or its view is not
/// in the window or on no axis yet.
///
/// The axis is what the view's group holds, or as far as the view reaches
/// where it was opened past that (into the empty time after a multitrack's
/// last box), so the window is always on the strip; while a hand is on it
/// its scale stays ([`Reach`](super::timeline::Reach)). **The strip is as wide as
/// the view's body and stands over it**, as a scroll bar does: nothing of it
/// is over the headers of the tracks or a roll's keys, and with all of the
/// axis in view what it draws is over what the view draws. The drawing and
/// the hit-test both read it.
pub(crate) fn overview_at(
    placed: &[Placed<'_>],
    timelines: &super::timeline::TimelineGroups,
    i: usize,
) -> Option<(usize, crate::host::graphics::overview::Overview)> {
    let WidgetKind::Custom(el) = &placed[i].widget.kind else {
        return None;
    };
    let shows = el.overviews()?;
    let view = placed.iter().position(|p| p.widget.id == Some(shows))?;
    let link = placed[view].widget.kind.editor()?.link;
    let key = group_key(shows, link);
    let state = timelines.state(key)?;
    let (body, _) = axis_body(&placed[view], placed[view].indent, &placed[view].metrics)?;
    let own = placed[i].rect;
    Some((
        view,
        crate::host::graphics::overview::Overview {
            strip: Rect::new(body.x, own.y, body.w, own.h),
            total: timelines.whole(key)?,
            start: state.nav.start,
            len: state.nav.len,
        },
    ))
}

/// One layout pass with a settled gutter table.
fn place_all<'a>(
    area: Rect,
    over: Option<Rect>,
    root: &'a Widget,
    metrics: &Metrics,
    indents: HashMap<GroupKey, f32>,
) -> Vec<Placed<'a>> {
    let mut out = Vec::new();
    let mut modals = Vec::new();
    let ctx = Ctx { metrics, indents };
    let space = Space::window(metrics);
    // **The window is never smaller than its root's floor**: the platform is
    // told so ([`Host::window_min_px`](super::Host::window_min_px)), and a
    // window it made smaller anyway is laid out at the floor and cut by its
    // edge rather than squeezing a control under what it reads at.
    let (floor_w, floor_h) = root.min_size(&space.metrics, space.unit);
    let area = Rect::new(area.x, area.y, area.w.max(floor_w), area.h.max(floor_h));
    place(
        area,
        root,
        None,
        space,
        &ctx,
        None,
        &mut out,
        None,
        &mut modals,
    );
    // **The dialogs, after everything else.** A `layout` carrying `modal` is
    // not placed by its parent's flow: it stands over the window -- or over
    // the whole dock, for a pane of one (`over`) -- centred in it, and it is
    // placed last so that it is the last thing drawn and the first thing hit.
    // Its size is the one it declares, else what its content wants up to the
    // widest a dialog grows ([`Widget::card_h`]), else half the area; a
    // `large` one takes the window less a margin, up to its most. **A
    // popover stands where it was asked for** ([`Group::anchor`]), its
    // corner there as a context menu's is, turned to the other side where
    // it would leave the area ([`place_at`]).
    //
    // [`Group::anchor`]: super::widget::Group::anchor
    let over = over.unwrap_or(area);
    let mut next = 0;
    while next < modals.len() {
        let (widget, parent): (&Widget, usize) = modals[next];
        next += 1;
        let (want_w, _) = widget.hug_size(&space.metrics, space.unit);
        let (floor_w, floor_h) = widget.min_size(&space.metrics, space.unit);
        // a large dialog (a file dialog) takes what the window gives it, up
        // to its most, and its content shares that
        let large = matches!(&widget.kind, WidgetKind::Panel { group, .. } if group.large);
        let (w, h) = if large {
            let m = &space.metrics;
            let edge = 2.0 * m.dialog_margin;
            (
                (over.w - edge).min(m.dialog_large_w).max(floor_w),
                (over.h - edge).min(m.dialog_large_h).max(floor_h),
            )
        } else {
            modal_size(widget, over, space, want_w, (floor_w, floor_h))
        };
        let anchor = match &widget.kind {
            WidgetKind::Panel { group, .. } if group.popover => group.anchor,
            _ => None,
        };
        let rect = match anchor {
            Some(at) => {
                let r = place_at(at, (w, h), over);
                Rect::new(r.x.round(), r.y.round(), r.w.round(), r.h.round())
            }
            None => Rect::new(
                (over.x + (over.w - w) * 0.5).round(),
                (over.y + (over.h - h) * 0.5).round(),
                w.round(),
                h.round(),
            ),
        };
        place(
            rect,
            widget,
            None,
            space,
            &ctx,
            Some(parent),
            &mut out,
            None,
            &mut modals,
        );
    }
    out
}

/// **A card of `size` opening at the point `at`**, inside `work`: its corner
/// on the point, turned to the other side of it where it would leave the
/// area -- a context menu's place, and a popover's. The popup layer places
/// its lists by it too.
pub fn place_at(at: (f32, f32), size: (f32, f32), work: Rect) -> Rect {
    let w = size.0.min(work.w);
    let h = size.1.min(work.h);
    let x = if at.0 + w <= work.x + work.w {
        at.0
    } else {
        at.0 - w
    };
    let y = if at.1 + h <= work.y + work.h {
        at.1
    } else {
        at.1 - h
    };
    Rect::new(hold_x(x, w, work), hold_y(y, h, work), w, h)
}

/// `x`, moved so a card `w` wide starting there stays inside `work`.
pub(crate) fn hold_x(x: f32, w: f32, work: Rect) -> f32 {
    x.min(work.x + work.w - w).max(work.x)
}

/// `y`, moved so a card `h` tall starting there stays inside `work`.
pub(crate) fn hold_y(y: f32, h: f32, work: Rect) -> f32 {
    y.min(work.y + work.h - h).max(work.y)
}

/// **How large a dialog is** over `over`: the size it declares, else what
/// its content wants (its height at the width it gets, since its
/// description wraps), else half the area; never more than the area, never
/// less than its floor.
fn modal_size(
    widget: &Widget,
    over: Rect,
    space: Space,
    want_w: Option<f32>,
    (floor_w, floor_h): (f32, f32),
) -> (f32, f32) {
    let w = widget
        .place
        .w
        .map(|w| space.px(w))
        .or(want_w)
        .unwrap_or(over.w * 0.5)
        .min(over.w)
        .max(floor_w);
    let h = widget
        .place
        .h
        .map(|h| space.px(h))
        .or_else(|| widget.card_h(w, &space.metrics, space.unit))
        .unwrap_or(over.h * 0.5)
        .min(over.h)
        .max(floor_h);
    (w, h)
}

/// The children a container's flow arranges: every one but its dialogs, which
/// stand over the window instead ([`place_all`]). The dialogs are handed to
/// `modals` with the placement they hang off.
fn flow_children<'a>(
    widget: &'a Widget,
    me: usize,
    modals: &mut Vec<(&'a Widget, usize)>,
) -> Vec<&'a Widget> {
    let (dialogs, kids): (Vec<&Widget>, Vec<&Widget>) =
        widget.children.iter().partition(|c| c.kind.is_modal());
    // a dialog that is not up is placed nowhere
    modals.extend(
        dialogs
            .into_iter()
            .filter(|d| !d.kind.is_closed_dialog())
            .map(|d| (d, me)),
    );
    // a child not `shown` takes no room, and its gap goes with it
    kids.into_iter().filter(|c| c.place.shown).collect()
}

/// What one layout pass carries besides its recursion state: the window's size
/// table, where each navigation group starts its bodies, and the axis those
/// groups currently stand at.
struct Ctx<'x> {
    metrics: &'x Metrics,
    indents: HashMap<GroupKey, f32>,
}

impl Ctx<'_> {
    /// The shared gutter of the group `widget` is on (0 when it is on none).
    fn indent(&self, widget: &Widget) -> f32 {
        let Some((id, editor)) = widget.id.zip(widget.kind.editor()) else {
            return 0.0;
        };
        self.indents
            .get(&group_key(id, editor.link))
            .copied()
            .unwrap_or(0.0)
    }
}

/// Places `widget` at `area` and recurses into its children.
///
/// `indent` overrides the gutter stamped on the placement: `None` asks the
/// group table (the ordinary case), `Some(0.0)` says the container already took
/// the gutter out of the rectangle it is handing down, so its contents draw
/// from the rectangle's own left edge.
#[allow(clippy::too_many_arguments)] // one recursion's state, all by value
fn place<'a>(
    area: Rect,
    widget: &'a Widget,
    clip: Option<Rect>,
    space: Space,
    ctx: &Ctx,
    parent: Option<usize>,
    out: &mut Vec<Placed<'a>>,
    indent: Option<f32>,
    modals: &mut Vec<(&'a Widget, usize)>,
) {
    let me = out.len();
    out.push(Placed {
        rect: area,
        clip,
        scale: space.unit,
        metrics: space.metrics,
        indent: indent.unwrap_or_else(|| ctx.indent(widget)),
        parent,
        text_fit: 1.0,
        covered: (area.y + area.h - space.foot).clamp(0.0, area.h.max(0.0)),
        widget,
    });
    let (layout, flow, strip) = match &widget.kind {
        WidgetKind::Window { layout, flow, .. } => (*layout, *flow, 0.0),
        // A group's title strip comes off the top of its rectangle before its
        // children are placed -- and a folded one places none: no rectangle, so
        // nothing draws them and nothing hits them, the way a stack's hidden
        // pages are.
        WidgetKind::Panel {
            layout,
            flow,
            group,
            ..
        } => {
            if group.folded() {
                return;
            }
            (*layout, *flow, group.strip_h(&space.metrics))
        }
        WidgetKind::Pane { editor, label } => {
            let body =
                super::layout::timeline_body(area, editor, label.is_some(), 0.0, &space.metrics);
            let clip = Some(clip.map_or(body, |c| c.intersect(body)));
            for child in widget.children.iter().filter(|c| c.visible) {
                place(body, child, clip, space, ctx, Some(me), out, None, modals);
            }
            return;
        }
        WidgetKind::Scroll { .. } => {
            return place_scrolled(area, widget, clip, space, ctx, me, out, modals);
        }
        // **A dock places each shown leaf in the rectangle it measures for
        // it**; a leaf behind another's tab, or in a folded panel, is not
        // placed, as a stack's hidden pages are not.
        WidgetKind::Dock { dock } => {
            // in the dock's order: a band over the work after it
            for (key, rect, within) in dock.placed_in(area, &space.metrics) {
                let child = widget
                    .children
                    .iter()
                    .enumerate()
                    .find(|(at, c)| super::widget::docked::leaf_key(c.id, *at) == key);
                if let Some((_, child)) = child {
                    let mut space = space;
                    if let Some(w) = within.filter(|w| w.y + w.h < rect.y + rect.h) {
                        space.foot = space.foot.min(w.y + w.h);
                    }
                    let clip = match (clip, within) {
                        (Some(c), Some(w)) => Some(c.intersect(w)),
                        (c, w) => c.or(w),
                    };
                    place(rect, child, clip, space, ctx, Some(me), out, None, modals);
                }
            }
            return;
        }
        // One child at a time: the shown page fills the container, and the
        // hidden ones are not placed at all -- no rectangle, so nothing draws
        // them and nothing hits them. They keep their place in the *tree*
        // (their GPU slots and bus watches are collected from there), which is
        // what makes flipping back free.
        WidgetKind::Stack { index, margin, .. } => {
            let inner = area.inset(
                margin
                    .map_or(space.metrics.margin, |m| space.px(m))
                    .max(0.0),
            );
            if let Some(child) = usize::try_from(*index)
                .ok()
                .and_then(|i| widget.children.get(i))
            {
                place(inner, child, clip, space, ctx, Some(me), out, None, modals);
            }
            return;
        }
        _ => return, // leaves have no children to place
    };
    let under = Rect::new(area.x, area.y + strip, area.w, (area.h - strip).max(0.0));
    let mut inner = under.inset(margin(flow, space));
    // A dialog's header stands at the top of its card, inside its inset.
    if let Some(head) = super::chrome::head(&out[me]).filter(|h| h.h > 0.0) {
        inner = Rect::new(
            inner.x,
            inner.y + head.h,
            inner.w,
            (inner.h - head.h).max(0.0),
        );
    }
    let kids = flow_children(widget, me, modals);
    let rects = child_rects(inner, &kids, layout, flow, space);
    let fit = symbol_fit(&kids, &rects, space);
    for (child, rect) in kids.iter().zip(rects) {
        let at = out.len();
        place(rect, child, clip, space, ctx, Some(me), out, None, modals);
        out[at].text_fit = fit(child);
    }
}

/// **One fit for the lone symbols a container holds**: the factor at which
/// the widest of them, at its own text size, fits its box inside the box's
/// padding -- the same for all of them, so they keep their sizes against each
/// other when a fixed grid is narrower than they are -- and `1.0` for every
/// child that is no lone symbol ([`Element::lone_symbol`](super::widget::Element::lone_symbol)).
/// A symbol is never drawn under the host's text size whatever the fit
/// (`graphics::controls::symbol_size`).
fn symbol_fit<'w>(
    kids: &[&'w Widget],
    rects: &[Rect],
    space: Space,
) -> impl Fn(&Widget) -> f32 + use<'w> {
    let symbol = |c: &Widget| match &c.kind {
        WidgetKind::Custom(el) => el.lone_symbol(),
        _ => None,
    };
    let mut fit = 1.0f32;
    for (c, r) in kids.iter().zip(rects) {
        if let Some((caption, text_size)) = symbol(c) {
            let need =
                clausters_gui_draw::font::width(&caption, text_size.at(&space.metrics, space.unit));
            let room = (r.w - 2.0 * space.metrics.pad).max(0.0);
            if need > room && need > 0.0 {
                fit = fit.min(room / need);
            }
        }
    }
    move |c: &Widget| if symbol(c).is_some() { fit } else { 1.0 }
}

/// A container's inner margin in its space's coordinates: its own declared
/// `margin` when it names one, else the space's resolved role.
fn margin(flow: Flow, space: Space) -> f32 {
    flow.margin
        .map_or(flow.default_margin(&space.metrics), |m| space.px(m))
        .max(0.0)
}

/// Places a `scroll` container's children: they lay out into the **virtual
/// content area** (content units, origin at the content's top-left) by the
/// container's ordinary layout, then each rectangle is transformed through the
/// view -- offset by the pan, scaled by the zoom -- into the window's pixels, and the
/// whole subtree is clipped to the container's area. The transform applies to
/// the direct children's rectangles; their own subtrees then lay out in an
/// ordinary space at the accumulated zoom ([`Space::scrolled`]), so everything
/// inside a scrolled box -- its declared lengths, its metric roles, its text --
/// carries that one factor.
///
/// The plane's own coordinates are **content units** ([`Space::plane`]): its
/// content extent, its pan and its children's declared positions are the units
/// the gesture machine pans in, not the window's logical ones.
#[allow(clippy::too_many_arguments)] // one recursion's state, all by value
fn place_scrolled<'a>(
    area: Rect,
    widget: &'a Widget,
    clip: Option<Rect>,
    space: Space,
    ctx: &Ctx,
    me: usize,
    out: &mut Vec<Placed<'a>>,
    modals: &mut Vec<(&'a Widget, usize)>,
) {
    let WidgetKind::Scroll { layout, flow, view } = widget.kind else {
        return;
    };
    let metrics = ctx.metrics;
    let zoom = view.zoom(metrics);
    let (content_w, content_h) = scroll_content(widget, area, metrics);
    let (vx, vy) = view.settled(
        (view.view_x, view.view_y),
        area,
        zoom,
        (content_w, content_h),
    );
    // Two spaces: the children are placed in the plane's content units, and
    // each one's subtree then lives in an ordinary space at the accumulated zoom.
    let plane = space.plane();
    let inside = space.scrolled(zoom as f32);
    let clip = Some(clip.map_or(area, |c| c.intersect(area)));
    let kids = flow_children(widget, me, modals);
    // **A plane that flows its children lays them out at the scale they are
    // drawn at**: a row or a column is measured child by child, and a
    // caption's width or a snapped margin does not grow in proportion to the
    // scale, so children measured at unit scale and scaled up came out short
    // of what they ask (a strip of sections at 1.25 cut its captions and let
    // its last strip spill over the next section). Placed children keep the
    // plane's content units, where their positions are stated.
    let flows = matches!(layout, Layout::Row | Layout::Col);
    let (laid, unit) = if flows { (inside, zoom) } else { (plane, 1.0) };
    let inner = Rect::new(
        0.0,
        0.0,
        (content_w as f64 * unit) as f32,
        (content_h as f64 * unit) as f32,
    )
    .inset(margin(flow, laid));
    let rects = child_rects(inner, &kids, layout, flow, laid);
    let fit = symbol_fit(&kids, &rects, laid);
    // a rectangle of the laid space, onto the pane: scaled by what is left of
    // the zoom, and panned
    let rest = zoom / unit;
    for (child, r) in kids.iter().zip(rects) {
        let rect = Rect::new(
            area.x + ((r.x as f64 * rest) - vx * zoom) as f32,
            area.y + ((r.y as f64 * rest) - vy * zoom) as f32,
            (r.w as f64 * rest) as f32,
            (r.h as f64 * rest) as f32,
        );
        let at = out.len();
        place(rect, child, clip, inside, ctx, Some(me), out, None, modals);
        out[at].text_fit = fit(child);
    }
}

/// A `scroll` container's virtual content size in content units: the explicit
/// `content_w`/`content_h` when given; else, for the `free` layout, the
/// children's placement extents (`x + w` / `y + h`, plus the margin all
/// around); else the **viewport itself** (the workspace degenerates to a plain
/// panel). Pure, so the gesture layer clamps against the same size the layout
/// renders.
///
/// Every number here is a **content unit**, the viewport included: the pane's
/// pixels divided by `zoom`. Comparing a content extent against a pixel width
/// would place a plane's contents off by exactly that zoom -- the bug that pushed
/// a centred patch graph into the corner once the zoom stopped defaulting to 1.
///
/// The conversion uses the plane's **natural** scale (its default zoom, the
/// window's density), never the zoom it is currently at -- the content extent has
/// to be *constant under zooming*. A content that shrinks as the zoom grows
/// slides everything measured against it, so a wheel zoom stops holding the point
/// under the cursor: the pivot math is exact, but the plane it pivots in moves.
pub fn scroll_content(widget: &Widget, area: Rect, metrics: &Metrics) -> (f32, f32) {
    let WidgetKind::Scroll { layout, flow, view } = widget.kind else {
        return (area.w, area.h);
    };
    let margin = flow
        .margin
        .map_or(metrics.margin, |v| v.logical(metrics))
        .max(0.0);
    // The pane, in the plane's own units.
    let natural = metrics.ui_scale.max(0.01);
    let (visible_w, visible_h) = (area.w / natural, area.h / natural);
    let extent = |pos: fn(Place) -> Option<Length>, size: fn(Place) -> Option<Length>| {
        let of = |v: Option<Length>| v.map_or(0.0, |v| v.logical(metrics));
        widget
            .children
            .iter()
            .map(|c| c.place)
            .filter(|p| pos(*p).is_some() || size(*p).is_some())
            .map(|p| of(pos(p)) + of(size(p)))
            .fold(None, |acc: Option<f32>, e| {
                Some(acc.map_or(e, |a| a.max(e)))
            })
            .map(|e| e + 2.0 * margin)
    };
    // A child with an **intrinsic size** (a patcher, whose graph the host lays
    // out) drives the content: the workspace sizes to the graph but never below
    // the viewport, so a small graph centres in the window and a large one fills
    // the content and pans. An explicit `content_w`/`content_h` still overrides.
    if let Some((nw, nh)) = widget.children.iter().find_map(child_intrinsic_size) {
        return (
            view.content_w.unwrap_or(nw.max(visible_w)).max(1.0),
            view.content_h.unwrap_or(nh.max(visible_h)).max(1.0),
        );
    }
    let free = layout == Layout::Free;
    // **A plane that flows its children is as long as they are, along the
    // flow**: a column of sections scrolls when it is taller than its pane,
    // and is the pane's width across. Measured at the scale the children are
    // drawn at, the plane's natural one, and brought back to content units
    // by it: a text's width and a snapped margin do not grow in proportion
    // to the scale, so a content measured at unit scale and scaled up fell
    // short of what the children ask, and a strip of sections at 1.25 cut
    // its captions. Constant under zooming still, since the natural scale is
    // the plane's own and never the zoom it is at; and never under the
    // viewport, so a short list still fills its pane.
    let (flow_w, flow_h) = widget.flowed_content(metrics, natural);
    // a column's text wraps at the pane's width, and is as tall as its lines:
    // it wants no height until its width is known, so the column has one from
    // here where the content alone gives none. Beside a bar the lines are as
    // much shorter as the bar takes
    let wrapped = |w: f32| widget.column_h(w, metrics, natural);
    let bar = (metrics.scrollbar_w - margin * natural).max(0.0);
    let tall = wrapped(area.w).map(|h| match h > area.h + 0.5 && view.bars {
        true => wrapped(area.w - bar).unwrap_or(h),
        false => h,
    });
    let flow_h = match (flow_h, tall) {
        (Some(h), Some(tall)) => Some(h.max(tall)),
        (h, tall) => h.or(tall),
    };
    let strip = layout == Layout::Row && view.axis == Axis::X && view.row;
    let flow_h = match strip {
        true => {
            let least = widget.flowed_floor(metrics, natural).1;
            Some(flow_h.map_or(least, |h| h.max(least)))
        }
        false => flow_h,
    };
    let (flow_w, flow_h) = (flow_w.map(|w| w / natural), flow_h.map(|h| h / natural));
    let along = |wanted: Option<f32>, visible: f32, flows: bool| {
        wanted.filter(|_| flows).map(|w| w.max(visible))
    };
    let along_w = along(flow_w, visible_w, layout == Layout::Row);
    // a strip held shorter than its row scrolls down to its foot
    // ([`ScrollView::moves`]), and one as tall as it has nothing below
    let along_h = along(
        flow_h.filter(|h| layout == Layout::Col || *h > visible_h + 0.5),
        visible_h,
        layout == Layout::Col || (view.axis == Axis::X && view.row),
    );
    // **What it flows is never under its bar**: where one shows, the children
    // leave it the room their margin does not, across the flow.
    let beside = |content: Option<f32>, visible: f32| {
        let barred = view.bars && content.is_some_and(|c| c > visible + 0.5);
        if barred {
            (metrics.scrollbar_w / natural - margin).max(0.0)
        } else {
            0.0
        }
    };
    let (under_y, under_x) = (beside(along_h, visible_h), beside(along_w, visible_w));
    (
        view.content_w
            .or_else(|| free.then(|| extent(|p| p.x, |p| p.w)).flatten())
            // the bar down a strip that fits across leaves it no room to go
            .or(along_w.map(|w| match (layout, flow_w) {
                (Layout::Row, Some(flowed)) => (flowed + under_y).max(visible_w),
                _ => w,
            }))
            .unwrap_or(visible_w - under_y)
            .max(1.0),
        view.content_h
            .or_else(|| free.then(|| extent(|p| p.y, |p| p.h)).flatten())
            .or(along_h.map(|h| h + if layout == Layout::Row { under_x } else { 0.0 }))
            .unwrap_or(visible_h - under_x)
            .max(1.0),
    )
}

/// A child's intrinsic content size, if it has one the host computes rather than
/// the wire declaring -- today a patcher, whose graph the host lays out. Drives a
/// scroll workspace's content extent, asked of the element itself
/// ([`Element::content_size`](super::widget::Element::content_size)) rather than
/// derived from what it is.
fn child_intrinsic_size(widget: &Widget) -> Option<(f32, f32)> {
    match &widget.kind {
        WidgetKind::Custom(el) => el.content_size(),
        _ => None,
    }
}

/// The child rectangles for `children` laid out in `inner` by `layout`.
fn child_rects(
    inner: Rect,
    children: &[&Widget],
    layout: Layout,
    flow: Flow,
    space: Space,
) -> Vec<Rect> {
    if children.is_empty() {
        return Vec::new();
    }
    let gap = flow
        .gap
        .map_or(flow.default_gap(&space.metrics), |g| space.px(g))
        .max(0.0);
    match layout {
        Layout::Free => children
            .iter()
            .map(|c| free_rect(inner, c, space))
            .collect(),
        Layout::Row => strip(inner, children, gap, true, flow.pack, 0.0, space),
        Layout::Col => strip(
            inner,
            children,
            gap,
            false,
            flow.pack,
            flow.least_row(layout, &space.metrics),
            space,
        ),
        Layout::Grid => grid(inner, children, gap, flow.cols, space),
    }
}

/// A `free` child's rectangle: absolute `x`/`y`/`w`/`h` inside `inner` when
/// any is given (missing position = the container's origin, missing size = the
/// rest of the area), the full-area overlay when none is -- and either way
/// fitted to the child's floor and its maximum ([`fit`]).
fn free_rect(inner: Rect, c: &Widget, space: Space) -> Rect {
    let p = c.place;
    if p.x.is_none() && p.y.is_none() && p.w.is_none() && p.h.is_none() {
        return fit(inner, c, true, true, space);
    }
    let (x, y) = (
        p.x.map_or(0.0, |x| space.px(x)),
        p.y.map_or(0.0, |y| space.px(y)),
    );
    let (floor_w, floor_h) = c.min_size(&space.metrics, space.unit);
    Rect::new(
        inner.x + x,
        inner.y + y,
        c.sized(
            true,
            (inner.w - x).max(0.0),
            floor_w,
            &space.metrics,
            space.unit,
        ),
        c.sized(
            false,
            (inner.h - y).max(0.0),
            floor_h,
            &space.metrics,
            space.unit,
        ),
    )
}

/// **A child in a cell**: on each axis named (`across_w`, `across_h`) it
/// takes the cell's extent kept under its maximum and never under its floor,
/// and stands where its `anchor` puts it when that leaves it smaller than the
/// cell. A widget of one line, a field, is no taller than its line
/// ([`Widget::line_h`]). An axis not named is the cell's as given.
fn fit(cell: Rect, c: &Widget, across_w: bool, across_h: bool, space: Space) -> Rect {
    let (floor_w, floor_h) = c.min_size(&space.metrics, space.unit);
    let anchor = c.place.anchor;
    let mut rect = cell;
    if across_w {
        let max = c.place.max_w.map(|v| space.px(v));
        rect.w = max.map_or(cell.w, |max| cell.w.min(max)).max(floor_w);
        rect.x = Anchor::offset(anchor.x, cell.x, cell.w, rect.w);
    }
    if across_h {
        let declared = c.place.h.map(|h| space.px(h));
        let line = c.line_h(&space.metrics, space.unit, declared);
        let max = [c.place.max_h.map(|v| space.px(v)), line];
        let h = max.into_iter().flatten().fold(cell.h, f32::min);
        rect.h = h.max(floor_h);
        rect.y = Anchor::offset(anchor.y, cell.y, cell.h, rect.h);
    }
    rect
}

/// Cells along one axis (`horizontal` = a row, else a column), resolved in the
/// one order: an explicit main-axis size (`w` in a row, `h` in a column) is
/// taken as given; an explicit `weight` takes that share of the leftover; a
/// widget with a natural size on this axis takes exactly that; everything else
/// shares the leftover at weight 1. In a **packed** strip (`pack`) a child with
/// no natural size on the axis takes what its content wants instead of a
/// share, so only an explicit `weight` stretches. Across, a child fills the
/// strip ([`fit`]: unless a maximum keeps it smaller, and never under its
/// floor).
///
/// **Every size is kept between the child's floor and its maximum**
/// ([`Widget::min_size`], `max_w`/`max_h`), and the floor wins: an explicit
/// size under it resolves to it, and a share of the leftover is never smaller
/// than it -- a child whose share would be is given its floor and the rest is
/// shared again among the others, as a share that would pass a maximum is
/// held at it.
///
/// **When the strip is shorter than what its children asked for**, the
/// naturally-sized ones are squeezed toward their floors in proportion to what
/// each offered to give, which is the widget's own answer and never the
/// container's guess -- a labelled control gives up its label strip and keeps
/// its body. A container is never shorter than its children's floors, since
/// its own floor is made of them and no container places a child under its
/// floor; only a window the platform made smaller than its minimum can be,
/// and then the strip runs past its end rather than cut into a floor.
#[allow(clippy::too_many_arguments)] // a strip: its room, its children and how they are strung
fn strip(
    inner: Rect,
    children: &[&Widget],
    gap: f32,
    horizontal: bool,
    pack: bool,
    least: f32,
    space: Space,
) -> Vec<Rect> {
    let (m, unit) = (&space.metrics, space.unit);
    let gaps = gap * (children.len() as f32 - 1.0);
    let main = if horizontal { inner.w } else { inner.h };
    let axis = |(w, h): (Option<f32>, Option<f32>)| if horizontal { w } else { h };

    /// How a child claims room along the strip.
    #[derive(Clone, Copy)]
    enum Claim {
        /// A size of its own: explicit, or what its nature or its content
        /// wants -- and the most of it it gives back when the strip is short.
        Sized { want: f32, give: f32 },
        /// A share of the leftover, at this weight.
        Share(f32),
    }
    // a divided list's rows stand at least a row tall (`least`)
    let floors: Vec<f32> = children
        .iter()
        .map(|c| {
            let (w, h) = c.min_size(m, unit);
            if horizontal { w } else { h.max(least) }
        })
        .collect();
    let maxes: Vec<Option<f32>> = children
        .iter()
        .map(|c| {
            let max = if horizontal {
                c.place.max_w
            } else {
                c.place.max_h
            };
            max.map(|v| space.px(v))
        })
        .collect();
    let claims: Vec<Claim> = children
        .iter()
        .zip(&floors)
        .map(|(c, &floor)| {
            let p = c.place;
            // A size the script wrote stays given -- inside the floor and the
            // maximum -- and gives nothing back.
            if (if horizontal { p.w } else { p.h }).is_some() {
                let size = c.sized(horizontal, 0.0, floor, &space.metrics, unit);
                return Claim::Sized {
                    want: size,
                    give: 0.0,
                };
            }
            // An explicit weight overrides the natural size -- "stretch this
            // button" stays expressible.
            if let Some(weight) = p.weight {
                return Claim::Share(weight.max(0.0));
            }
            // Measured in this space's own coordinates, at the scale its text
            // will draw at -- one table, one scale. A **packed** strip asks a
            // child with no natural size what its content wants, the question
            // a hugging container asks: a button as wide as what it says.
            // And a column asks one whose height follows its width (a
            // wrapped label, a column of them) how tall it is that wide.
            let wanted = axis(c.natural_size(m, unit))
                .or_else(|| pack.then(|| axis(c.hug_size(m, unit))).flatten())
                .or_else(|| {
                    (!horizontal && c.follows_width(m, unit))
                        .then(|| c.height_for(inner.w, m, unit))
                        .flatten()
                });
            match wanted {
                Some(want) => {
                    let want = c.sized(horizontal, want.max(0.0), floor, &space.metrics, unit);
                    Claim::Sized {
                        want,
                        give: want - floor,
                    }
                }
                None => Claim::Share(1.0),
            }
        })
        .collect();

    let mut sizes = vec![0.0f32; children.len()];
    let sized: f32 = claims
        .iter()
        .map(|c| match c {
            Claim::Sized { want, .. } => *want,
            Claim::Share(_) => 0.0,
        })
        .sum();
    let share_floors: f32 = claims
        .iter()
        .zip(&floors)
        .filter(|(c, _)| matches!(c, Claim::Share(_)))
        .map(|(_, f)| *f)
        .sum();
    // The room the sized children are over by, once every sharing child has
    // its floor, and what they offered to give: whichever is smaller is what
    // comes back.
    let deficit = (gaps + sized + share_floors - main).max(0.0);
    let offered: f32 = claims
        .iter()
        .map(|c| match c {
            Claim::Sized { give, .. } => *give,
            Claim::Share(_) => 0.0,
        })
        .sum();
    let taken = deficit.min(offered);
    for (i, claim) in claims.iter().enumerate() {
        if let Claim::Sized { want, give } = *claim {
            sizes[i] = if taken > 0.0 && offered > 0.0 {
                want - taken * give / offered
            } else {
                want
            };
        }
    }
    // **The leftover, shared by weight between floors and maximums**: a child
    // whose share falls under its floor, or past its maximum, is held there
    // and the rest is shared again among the others, until no share moves.
    let mut room = (main - gaps - sizes.iter().sum::<f32>()).max(0.0);
    let mut open: Vec<usize> = (0..children.len())
        .filter(|&i| matches!(claims[i], Claim::Share(_)))
        .collect();
    let weight = |i: usize| match claims[i] {
        Claim::Share(w) => w,
        Claim::Sized { .. } => 0.0,
    };
    while !open.is_empty() {
        let total: f32 = open.iter().map(|&i| weight(i)).sum();
        let share = |i: usize| {
            if total > 0.0 {
                room * weight(i) / total
            } else {
                0.0
            }
        };
        let held: Vec<(usize, f32)> = open
            .iter()
            .filter_map(|&i| {
                let s = share(i);
                if s < floors[i] {
                    Some((i, floors[i]))
                } else {
                    maxes[i]
                        .map(|max| max.max(floors[i]))
                        .filter(|&max| s > max)
                        .map(|max| (i, max))
                }
            })
            .collect();
        if held.is_empty() {
            for &i in &open {
                sizes[i] = share(i);
            }
            break;
        }
        for (i, size) in held {
            sizes[i] = size;
            room = (room - size).max(0.0);
            open.retain(|&o| o != i);
        }
    }

    let mut at = if horizontal { inner.x } else { inner.y };
    children
        .iter()
        .zip(sizes)
        .map(|(c, size)| {
            let cell = if horizontal {
                Rect::new(at, inner.y, size, inner.h)
            } else {
                Rect::new(inner.x, at, inner.w, size)
            };
            at += size + gap;
            fit(cell, c, !horizontal, horizontal, space)
        })
        .collect()
}

/// The grid's cells (row-major, left-to-right, top-down): `cols` columns when
/// given, else near-square. Cells are equal, and each child is fitted to its
/// own ([`fit`]): it fills it unless a maximum keeps it smaller, and stands
/// where its `anchor` puts it. A cell is never narrower or shorter than the
/// widest or tallest floor among the children, which the grid's own floor
/// already guarantees inside any container.
fn grid(inner: Rect, children: &[&Widget], gap: f32, cols: Option<u32>, space: Space) -> Vec<Rect> {
    let n = children.len();
    let cols = match cols {
        Some(c) => (c as usize).clamp(1, n.max(1)),
        None => (n as f64).sqrt().ceil() as usize,
    };
    let rows = n.div_ceil(cols);
    let (floor_w, floor_h) = children
        .iter()
        .map(|c| c.min_size(&space.metrics, space.unit))
        .fold((0.0f32, 0.0f32), |(aw, ah), (w, h)| (aw.max(w), ah.max(h)));
    let cw = ((inner.w - gap * (cols as f32 - 1.0)) / cols as f32).max(floor_w);
    let ch = ((inner.h - gap * (rows as f32 - 1.0)) / rows as f32).max(floor_h);
    children
        .iter()
        .enumerate()
        .map(|(i, child)| {
            let (c, r) = (i % cols, i / cols);
            let cell = Rect::new(
                inner.x + c as f32 * (cw + gap),
                inner.y + r as f32 * (ch + gap),
                cw,
                ch,
            );
            fit(cell, child, true, true, space)
        })
        .collect()
}

/// The x offset, inside a member's own rect, where the shared time axis begins
/// -- and therefore where every member of the group draws its body.
///
/// It is the **widest** gutter any member of the group asks for, because the
/// alternative is what the catalog did until now: each widget indented by its
/// own idea of a gutter, so a lane, a roll and a ruler stacked on one axis
/// started that axis at three different x and the same sample sat at three
/// different pixels. The indent is a property of the axis, not of the widget
/// beside it. A member whose own chrome is narrower than the shared indent
/// simply draws it into the wider band.
///
/// A group with one member is its own gutter, which is why a solo view is
/// exactly where it always was.
/// The shared indent of every navigation group in one window's tree.
///
/// It is read from the **tree** rather than from the placements because it is a
/// fact about the *kinds* on an axis -- which of them wants a header, a keyboard
/// or a value ruler -- so it is known before a single rectangle is, which is
/// what lets the layout pass place a lane's clips with it. The layout stamps
/// the answer on every placement ([`Placed::indent`]), and the
/// renderer and the hit-test read it from there, so a clip is dragged on the
/// pixels it was drawn on.
pub(crate) fn group_indents(tree: &Widget, metrics: &Metrics) -> HashMap<timeline::GroupKey, f32> {
    let mut out: HashMap<timeline::GroupKey, f32> = HashMap::new();
    for widget in tree.descendants() {
        if let (Some(id), Some(editor)) = (widget.id, widget.kind.editor()) {
            let slot = out
                .entry(timeline::group_key(id, editor.link))
                .or_insert(0.0f32);
            *slot = slot.max(widget.kind.gutter(metrics));
        }
    }
    out
}

/// The body a timeline view draws into: its rect minus the time-ruler strip
/// under it (when the x ruler is on) and the gutter band to its left -- each
/// ruler gets its own space instead of overlaying the view.
/// `indent` is the **group's** gutter, not this view's own `ruler_w`: a
/// waveform sharing an axis with a lane or a roll starts its trace where they
/// start their body, and draws its value ruler into the whole band.
pub(crate) fn timeline_body(
    rect: Rect,
    editor: &super::widget::EditorProps,
    has_label: bool,
    indent: f32,
    metrics: &Metrics,
) -> Rect {
    let (mut x, mut y, mut w, mut h) = (rect.x, rect.y, rect.w, rect.h);
    // The label strip comes off the top, the same one every other view
    // reserves ([`crate::host::widget::size::label_strip`]) -- a heavy view is
    // not a different kind of widget just because its picture is a texture.
    //
    // **Plus the gap under the caption**, which is the one part of the strip a
    // heavy view has to reserve for itself: everywhere else it arrives with
    // [`crate::host::graphics::controls::body_rect`]'s inset, and a timeline
    // body has none on purpose -- the picture runs edge to edge, so a take's
    // samples fill the box it is given. Without it the caption sits on the
    // samples. The formula is `body_rect`'s vertical half, spelled out.
    let strip = crate::host::widget::size::label_strip(has_label, metrics.text_scale, metrics);
    let strip = if has_label {
        strip + metrics.pad
    } else {
        strip
    };
    let strip = strip.min(h);
    y += strip;
    h -= strip;
    h = (h - editor.strip_h(metrics)).max(0.0);
    let indent = indent.min(w);
    x += indent;
    w = (w - indent).max(0.0);
    Rect::new(x, y, w, h)
}

/// The pixel domain a free-standing `timeruler` labels: its own rect, indented
/// on the left by its **group's** gutter so the ticks line up with the bodies
/// of whatever it is stacked with -- a lane's clips, a roll's grid, a heavy
/// view's trace. Zero height, so `frame::draw_time_ruler` lays the strip over the
/// widget's whole box.
pub(crate) fn ruler_strip_body(rect: Rect, indent: f32) -> Rect {
    let hw = indent.min(rect.w);
    Rect::new(rect.x + hw, rect.y, (rect.w - hw).max(0.0), 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::guidef::GuiNode;
    use crate::host::widget::Widget;

    fn tree(json: &str) -> Widget {
        Widget::from_node(1, &GuiNode::parse(json.as_bytes()).unwrap(), &[]).unwrap()
    }

    fn area() -> Rect {
        Rect::new(0.0, 0.0, 600.0, 400.0)
    }

    /// The application shell, without the number: a strip of controls under a
    /// work surface used to need an `h` nobody could derive, because a
    /// container did not measure what it held. With `hug` it takes exactly its
    /// content and the view keeps the rest -- and the resolution order is
    /// unchanged, this is just another natural size.
    /// **The real curve window**: its chooser's row is as tall as the chooser
    /// asks, and a script's tool beside it does not stretch.
    #[test]
    fn a_curve_window_gives_its_chooser_all_it_asks_for() {
        use clausters_apps::points::{self, Ids, editor};
        let curve =
            points::shared_of(&serde_json::json!({"points": [0.0, 0.0, 1, 0.0, 1.0, 1.0, 1, 0.0]}));
        let mut e = editor::new_json(curve, r#"{"rate": 100.0, "w": 600, "h": 400}"#);
        let mut def = e.window(Ids {
            curve: 2,
            shape: Some(3),
        });
        def["children"][1]["children"][0]["children"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"id": 4, "type": "button", "label": "x", "flat": true}));
        let w = tree(&def.to_string());
        let m = Metrics::default();
        let placed = layout(area(), &w, &m);
        let rect = |id: i32| {
            placed
                .iter()
                .find(|p| p.widget.id == Some(id))
                .unwrap()
                .rect
        };

        let wanted = placed
            .iter()
            .find(|p| p.widget.id == Some(3))
            .unwrap()
            .widget
            .natural_size(&m, 1.0)
            .1
            .unwrap();
        assert_eq!(rect(3).h, wanted);
        assert!(rect(4).w < 60.0, "{:?}", rect(4));
    }

    /// A packed row is a row of tools: each as wide as what it says, and the
    /// one child that names a weight takes what is left -- the spring.
    #[test]
    fn a_packed_row_sizes_its_children_by_their_content_and_a_weight_takes_the_rest() {
        let m = Metrics::default();
        let build = |pack: &str| {
            tree(&format!(
                r#"{{"type":"window","margin":0,"gap":0,"flow":"row"{pack},"children":[
                    {{"id":2,"type":"button","label":"a"}},
                    {{"id":3,"type":"button","label":"a much longer label"}},
                    {{"id":4,"type":"separator","weight":1,"line":0}},
                    {{"id":5,"type":"button","label":"z"}}]}}"#
            ))
        };
        let area = Rect::new(0.0, 0.0, 600.0, 40.0);
        let packed_tree = build(r#","pack":true"#);
        let packed = layout(area, &packed_tree, &m);
        let w = |placed: &[Placed], id: i32| {
            placed
                .iter()
                .find(|p| p.widget.id == Some(id))
                .unwrap()
                .rect
        };
        assert!(
            w(&packed, 3).w > w(&packed, 2).w,
            "each follows its own label"
        );
        assert!(w(&packed, 2).w < 60.0, "a one-letter tool is narrow");
        let last = w(&packed, 5);
        assert_eq!(
            last.x + last.w,
            600.0,
            "the spring pushed it to the far edge"
        );
        // Without it the three buttons and the spring split the row evenly.
        let even_tree = build("");
        let even = layout(area, &even_tree, &m);
        assert_eq!(w(&even, 2).w, w(&even, 3).w);
    }

    #[test]
    fn a_hugging_strip_takes_its_content_and_the_view_keeps_the_rest() {
        let w = tree(
            r#"{"type":"window","children":[
            {"id":5,"type":"signal","view":"trace","data":[]},
            {"id":6,"type":"layout","flow":"row","hug":1,"children":[
                {"id":7,"type":"choice","options":["time","samples","beats"],"label":"time axis"},
                {"id":8,"type":"toggle","label":"rulers"}]}]}"#,
        );
        let m = Metrics::default();
        let placed = layout(area(), &w, &m);
        let rect = |id: i32| {
            placed
                .iter()
                .find(|p| p.widget.id == Some(id))
                .unwrap()
                .rect
        };

        let strip = rect(6);
        let menu = w.children[1].children[0].hug_size(&m, 1.0).1.unwrap();
        assert_eq!(strip.h, menu + 2.0 * m.margin, "the strip is its content");
        // The view takes everything the strip did not.
        let view = rect(5);
        assert_eq!(view.h + m.gap + strip.h, area().h - 2.0 * m.margin);
        assert!(
            view.h > strip.h * 3.0,
            "and it dominates: {view:?} {strip:?}"
        );
        // Each control still lands inside the strip it sized.
        for id in [7, 8] {
            let c = rect(id);
            assert!(c.y >= strip.y && c.y + c.h <= strip.y + strip.h + 1e-3);
        }
    }

    /// **A meter beside a take keeps the width it asks for**, and the take
    /// yields it: the audio editor's row of its picture (weighted) and its
    /// level, as narrow a window as the editor opens in.
    #[test]
    fn a_meter_beside_a_take_keeps_its_natural_width() {
        let w = tree(
            r#"{"type":"window","children":[
            {"type":"layout","flow":"row","margin":0,"weight":1,"children":[
                {"id":5,"type":"signal","view":"trace","data":[],"weight":1},
                {"id":6,"type":"meter","bus":0,"rate":"control","scale":"db","channels":2}]}]}"#,
        );
        let m = Metrics::default();
        let placed = layout(Rect::new(0.0, 0.0, 480.0, 300.0), &w, &m);
        let meter = placed.iter().find(|p| p.widget.id == Some(6)).unwrap();
        let natural = meter.widget.natural_size(&m, 1.0).0.unwrap();
        assert_eq!(meter.rect.w, natural, "the meter is not cut");
    }

    /// **The effects panel with a control in it is as tall as what it holds**,
    /// so a pane too short for it scrolls: a row of it with no height would
    /// leave the whole column without one.
    #[test]
    fn a_panel_of_an_effect_s_controls_has_a_height_to_scroll() {
        use clausters_apps::effects::{Effects, View, names};
        let controls: Vec<serde_json::Value> = (0..4)
            .map(|n| {
                serde_json::json!({"name": format!("c{n}"), "default": 0.5,
                                   "min": 0.0, "max": 1.0})
            })
            .collect();
        let fx = Effects {
            catalog: vec![serde_json::json!({"name": "verb", "family": "synth",
                "kind": "effect", "tags": [], "channels": "stereo",
                "inputs": 2, "outputs": 2, "controls": controls})],
            ..Effects::default()
        };
        let ids = names().into_iter().zip(100..).collect();
        let effect = serde_json::from_value(serde_json::json!({"id": 1, "def": "verb"})).unwrap();
        let shown = fx.sections(&ids, "Track 1", &[effect], &[], &|_, _| View::default());
        let rows = &shown[2].1;
        // a line for each control's name and one for what sets it
        assert_eq!(rows.len(), 8);
        let w = tree(
            &serde_json::json!({"type": "window", "children": [
                {"id": 2, "type": "layout", "flow": "col", "children": rows}]})
            .to_string(),
        );
        let m = Metrics::default();
        let tall = w.children[0].hug_size(&m, 1.0).1.expect("a height");
        assert!(tall > 4.0 * m.control_h, "{tall}");
        // and a row is as wide as its panel, its control with it
        let placed = layout(Rect::new(0.0, 0.0, 300.0, 400.0), &w, &m);
        let control = placed
            .iter()
            .find(|p| p.widget.id == ids.get("fx:ctl:0").copied())
            .unwrap();
        assert!(control.rect.w > 60.0, "{:?}", control.rect);
    }

    /// **A dialog taller than its window keeps its title and its buttons**:
    /// its fields scroll between them, and with room it is as tall as what
    /// it holds.
    #[test]
    fn a_dialog_s_fields_scroll_where_the_window_is_short() {
        let fields: Vec<String> = (0..8)
            .map(|n| format!(r#"{{"id":{},"type":"text","value":"x"}}"#, 20 + n))
            .collect();
        let w = tree(&format!(
            r#"{{"type":"window","children":[
            {{"id":3,"type":"layout","modal":true,"open":true,"hug":true,"title":"Page text",
              "flow":"col","children":[
                {{"id":4,"type":"plane","flow":"col","axis":"y","zoom":false,"bars":true,
                  "hug":true,"margin":0,"children":[{}]}},
                {{"id":5,"type":"button","label":"OK"}}]}}]}}"#,
            fields.join(",")
        ));
        let m = Metrics::default();
        let rects = |h: f32| {
            let placed = layout(Rect::new(0.0, 0.0, 700.0, h), &w, &m);
            [3, 4, 5, 27].map(|id| {
                placed
                    .iter()
                    .find(|p| p.widget.id == Some(id))
                    .unwrap()
                    .rect
            })
        };
        let bottom = |r: Rect| r.y + r.h;
        let [card, body, ok, last] = rects(1000.0);
        assert!(card.h < 900.0, "no taller than what it holds: {card:?}");
        assert!(bottom(last) <= bottom(body) + 0.5, "{last:?} {body:?}");
        let [card, body, ok_short, last] = rects(260.0);
        assert!(card.y >= 0.0 && bottom(card) <= 260.0, "{card:?}");
        assert!(bottom(ok_short) <= bottom(card), "{ok_short:?} {card:?}");
        assert_eq!(ok_short.h, ok.h, "the button keeps its height");
        assert!(body.h > m.control_h, "{body:?}");
        assert!(bottom(last) > bottom(body), "the rest is scrolled to");
    }

    /// **A column that scrolls counts a text of several lines**: with a wrapped
    /// label among rows taller than the pane its contents are taller than the
    /// pane, by the lines the label takes at the pane's width, and one that
    /// holds a surface with no height of its own still fills the pane.
    #[test]
    fn a_column_with_a_wrapped_label_scrolls() {
        let m = Metrics::default();
        let pane = Rect::new(0.0, 0.0, 160.0, 100.0);
        let column = |more: &str| {
            tree(&format!(
                r#"{{"type":"window","margin":0,"children":[
                    {{"id":2,"type":"plane","flow":"col","axis":"y","bars":true,"children":[
                        {{"id":3,"type":"label","wrap":true,
                          "text":"It has more channels than the track, and it is not heard"}},
                        {{"id":4,"type":"button","label":"Bypass"}},
                        {{"id":5,"type":"button","label":"Remove"}},
                        {{"id":6,"type":"button","label":"Move up"}}{more}]}}]}}"#
            ))
        };
        let plain = column("");
        let scroll = &plain.children[0];
        assert!(
            scroll.flowed_content(&m, 1.0).1.is_none(),
            "until its width"
        );
        let content = scroll_content(scroll, pane, &m);
        let label = scroll.children[0].height_for(pane.w, &m, 1.0).unwrap();
        assert!(label > 1.5 * m.control_h, "several lines: {label}");
        let tall = label + 3.0 * m.control_h;
        assert!(content.1 >= tall, "{content:?} of {tall}");
        let elastic = column(r#",{"id":7,"type":"scope"}"#);
        assert_eq!(scroll_content(&elastic.children[0], pane, &m).1, pane.h);
    }

    /// **A chooser's caption is as wide as its text**, and the chooser
    /// takes the rest of a row whose width is stated: the shape a form's
    /// file field has (`clausters_apps::forms`), in a dialog that hugs.
    #[test]
    fn a_chooser_takes_what_its_caption_leaves_of_its_row() {
        let w = tree(
            r#"{"type":"window","children":[
            {"id":2,"type":"layout","flow":"col","hug":true,"children":[
                {"id":3,"type":"layout","flow":"row","hug":true,"pack":true,"margin":0,"w":590,"children":[
                    {"id":4,"type":"label","text":"Files"},
                    {"id":5,"type":"files","path":".","weight":1,"h":300}]}]}]}"#,
        );
        let m = Metrics::default();
        let placed = layout(Rect::new(0.0, 0.0, 1200.0, 800.0), &w, &m);
        let rect = |id: i32| {
            placed
                .iter()
                .find(|p| p.widget.id == Some(id))
                .unwrap()
                .rect
        };
        let (row, caption, files) = (rect(3), rect(4), rect(5));
        // A dialog is placed at its fitted size, which the row's width sets.
        let dialog = w.children[0].hug_size(&m, 1.0).0.unwrap();
        assert_eq!(
            dialog,
            590.0 + 2.0 * m.margin,
            "the row's width is the dialog's"
        );
        assert!(caption.w < 100.0, "the caption hugs its text: {caption:?}");
        assert_eq!(
            caption.w + m.gap + files.w,
            row.w,
            "the chooser takes the rest"
        );
        assert_eq!(files.h, 300.0);
    }

    #[test]
    fn a_stack_places_only_the_page_its_index_names() {
        // Three pages, one shown: the hidden ones get no rectangle at all, so
        // nothing draws them and nothing hits them -- while staying in the tree,
        // which is where a heavy view's GPU slot is collected from.
        let w = tree(
            r#"{"type":"window","children":[
            {"id":5,"type":"layout","flow":"stack","index":1,"children":[
                {"id":10,"type":"label","text":"one"},
                {"id":11,"type":"label","text":"two"},
                {"id":12,"type":"label","text":"three"}]}]}"#,
        );
        let m = Metrics::default();
        let placed = layout(area(), &w, &m);
        let shown: Vec<i32> = placed.iter().filter_map(|p| p.widget.id).collect();
        assert_eq!(
            shown,
            vec![1, 5, 11],
            "the window, the stack and its page 1, nothing else"
        );

        // The page fills the stack, inset by the container's margin -- a stack
        // has no arrangement to make, only a page to show.
        let stack = placed.iter().find(|p| p.widget.id == Some(5)).unwrap();
        let page = placed.iter().find(|p| p.widget.id == Some(11)).unwrap();
        assert_eq!(page.rect, stack.rect.inset(m.margin));
        let si = placed.iter().position(|p| p.widget.id == Some(5)).unwrap();
        assert_eq!(page.parent, Some(si), "the page hangs off the stack");
    }

    #[test]
    fn a_stack_index_outside_its_children_shows_nothing() {
        // A blank page, not a clamped one: a pager that runs off the end shows
        // nothing rather than silently showing the wrong child.
        let w = tree(
            r#"{"type":"window","children":[
            {"id":5,"type":"layout","flow":"stack","index":7,"children":[
                {"id":10,"type":"label","text":"one"}]}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        let shown: Vec<i32> = placed.iter().filter_map(|p| p.widget.id).collect();
        assert_eq!(shown, vec![1, 5], "the window and an empty stack");
        // A negative index is the same blank page.
        let w = tree(
            r#"{"type":"window","children":[
            {"id":5,"type":"layout","flow":"stack","index":-1,"children":[
                {"id":10,"type":"label","text":"one"}]}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        assert_eq!(placed.iter().filter_map(|p| p.widget.id).count(), 2);
    }

    /// **A plane that flows its children scrolls its list.** A column of
    /// sections taller than its pane is as long as they are -- which no
    /// `content_h` could say, since how long it is depends on what is folded
    /// -- and a short one still fills the pane; across the flow it is the
    /// pane's width either way.
    #[test]
    fn a_plane_that_flows_its_children_is_as_long_as_they_are() {
        let m = Metrics::default();
        let column = |heights: &[u32]| {
            let rows: Vec<String> = heights
                .iter()
                .enumerate()
                .map(|(i, h)| format!(r#"{{"id":{},"type":"label","text":"x","h":{h}}}"#, 10 + i))
                .collect();
            tree(&format!(
                r#"{{"type":"window","margin":0,"children":[
                    {{"id":2,"type":"plane","flow":"col","axis":"y","zoom":0,"margin":0,
                      "gap":0,"pack":1,"children":[{}]}}]}}"#,
                rows.join(",")
            ))
        };
        let pane = Rect::new(0.0, 0.0, 200.0, 300.0);
        let long = column(&[200, 200, 200]);
        let plane = &long.children[0];
        assert_eq!(scroll_content(plane, pane, &m), (200.0, 600.0));
        // its rows are placed one under another, each as high as it asked
        let placed = layout(pane, &long, &m);
        let last = placed.iter().find(|p| p.widget.id == Some(12)).unwrap();
        assert_eq!((last.rect.y, last.rect.h), (400.0, 200.0));
        // a list shorter than the pane fills it
        let short = column(&[100]);
        assert_eq!(scroll_content(&short.children[0], pane, &m), (200.0, 300.0));
        // and a free plane is the surface it always was
        let free = tree(
            r#"{"type":"window","margin":0,"children":[
                {"id":2,"type":"plane","children":[{"id":3,"type":"label","text":"x","h":900}]}]}"#,
        );
        assert_eq!(scroll_content(&free.children[0], pane, &m).0, 200.0);
    }

    #[test]
    fn col_splits_height_evenly() {
        // Two elastic surfaces: nothing knows its own height, so they share.
        let w = tree(
            r#"{"type":"window","flow":"col","children":[
            {"id":1,"type":"layout"},{"id":2,"type":"layout"}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        // [window, child a, child b]
        assert_eq!(placed.len(), 3);
        let (a, b) = (placed[1].rect, placed[2].rect);
        assert!((a.w - b.w).abs() < 1e-3 && (a.h - b.h).abs() < 1e-3);
        assert!(a.y < b.y, "col stacks vertically");
        assert!((a.x - b.x).abs() < 1e-3, "same x in a column");
    }

    #[test]
    fn row_splits_width_evenly() {
        let w = tree(
            r#"{"type":"window","flow":"row","children":[
            {"id":1,"type":"label","text":"a"},{"id":2,"type":"label","text":"b"}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        let (a, b) = (placed[1].rect, placed[2].rect);
        assert!(a.x < b.x, "row places side by side");
        assert!((a.y - b.y).abs() < 1e-3, "same y in a row");
    }

    #[test]
    fn single_child_fills_inset_area() {
        let w = tree(
            r#"{"type":"window","children":[{"id":12,"type":"signal","view":"trace","data":[]}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        assert_eq!(placed.len(), 2);
        let r = placed[1].rect;
        // Inset by the margin role on each side.
        let margin = Metrics::default().margin;
        assert!((r.x - margin).abs() < 1e-3 && (r.y - margin).abs() < 1e-3);
        assert!((r.w - (600.0 - 2.0 * margin)).abs() < 1e-3);
    }

    #[test]
    fn grid_of_four_is_two_by_two() {
        let w = tree(
            r#"{"type":"window","flow":"grid","children":[
            {"id":1,"type":"label","text":"a"},{"id":2,"type":"label","text":"b"},
            {"id":3,"type":"label","text":"c"},{"id":4,"type":"label","text":"d"}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        let cells: Vec<Rect> = placed[1..].iter().map(|p| p.rect).collect();
        // 2x2: cell 0 and 1 share a row (same y), 0 and 2 share a column (same x).
        assert!((cells[0].y - cells[1].y).abs() < 1e-3);
        assert!((cells[0].x - cells[2].x).abs() < 1e-3);
        assert!(cells[1].x > cells[0].x && cells[2].y > cells[0].y);
    }

    #[test]
    fn fixed_size_and_weight_split_a_row() {
        let w = tree(
            r#"{"type":"window","flow":"row","margin":0,"gap":0,"children":[
            {"id":1,"type":"label","text":"a","w":100},
            {"id":2,"type":"label","text":"b","weight":3},
            {"id":3,"type":"label","text":"c"}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        let (a, b, c) = (placed[1].rect, placed[2].rect, placed[3].rect);
        assert_eq!(a.w, 100.0, "fixed child takes exactly its w");
        // Leftover 500 split 3:1.
        assert!((b.w - 375.0).abs() < 1e-3, "weight 3 takes 3/4 of the rest");
        assert!((c.w - 125.0).abs() < 1e-3, "weight defaults to 1");
        assert_eq!(c.x + c.w, 600.0, "the row fills the area");
    }

    /// The one resolution order, branch by branch: explicit size, explicit
    /// weight, natural size, then a share of the leftover.
    #[test]
    fn the_main_axis_resolves_in_one_order() {
        let m = Metrics::default();
        let w = tree(
            r#"{"type":"window","flow":"col","margin":0,"gap":0,"children":[
            {"id":1,"type":"button","label":"fixed","h":50},
            {"id":2,"type":"button","label":"stretched","weight":2},
            {"id":3,"type":"button","label":"natural"},
            {"id":4,"type":"layout"}]}"#,
        );
        let placed = layout(area(), &w, &m);
        let (fixed, weighted, natural, elastic) = (
            placed[1].rect,
            placed[2].rect,
            placed[3].rect,
            placed[4].rect,
        );
        assert_eq!(fixed.h, 50.0, "an explicit size is taken as given");
        let control_h = placed[3]
            .widget
            .kind
            .natural_size(&m, 1.0)
            .1
            .expect("a button knows its height");
        assert_eq!(natural.h, control_h, "the natural size is taken as wanted");
        // The leftover (400 - 50 - the natural row) splits 2:1 between the
        // weighted button -- its weight beats its own natural size, the escape
        // hatch that still stretches a control -- and the elastic panel.
        let leftover = 400.0 - 50.0 - control_h;
        assert!((weighted.h - leftover * 2.0 / 3.0).abs() < 1e-3);
        assert!((elastic.h - leftover / 3.0).abs() < 1e-3);
        assert!(
            (elastic.y + elastic.h - 400.0).abs() < 1e-3,
            "the column still fills"
        );
        // The cross axis fills regardless.
        assert!(placed[1..].iter().all(|p| p.rect.w == 600.0));
    }

    /// **A strip short of room asks its children for it back.** Four labelled
    /// knobs want more than the column has, so each gives up its label strip --
    /// what it offered and no more -- instead of the last of them being placed
    /// off the bottom edge.
    #[test]
    fn a_squeezed_strip_takes_back_what_its_children_offered() {
        let m = Metrics::default();
        let json = r#"{"type":"window","flow":"col","margin":0,"gap":0,"children":[
            {"id":1,"type":"knob","label":"a"},
            {"id":2,"type":"knob","label":"b"},
            {"id":3,"type":"knob","label":"c"},
            {"id":4,"type":"knob","label":"d"}]}"#;
        let w = tree(json);
        let want = w.children[0]
            .natural_size(&m, 1.0)
            .1
            .expect("a knob knows its height");
        let floor = w.children[0]
            .floor_size(&m, 1.0)
            .1
            .expect("and what it keeps of it");
        assert!(floor < want, "a labelled knob has a strip to give");

        // Roomy: everyone gets what they asked for.
        let roomy = layout(Rect::new(0.0, 0.0, 600.0, 4.0 * want), &w, &m);
        assert!(roomy[1..].iter().all(|p| (p.rect.h - want).abs() < 1e-3));

        // Short by exactly one strip: the four split it evenly, since they
        // offered the same.
        let deficit = want - floor;
        let placed = layout(Rect::new(0.0, 0.0, 600.0, 4.0 * want - deficit), &w, &m);
        for p in &placed[1..] {
            assert!(
                (p.rect.h - (want - deficit / 4.0)).abs() < 1e-3,
                "each gives a quarter of the deficit"
            );
        }
        let last = placed[4].rect;
        assert!(
            (last.y + last.h - (4.0 * want - deficit)).abs() < 1e-3,
            "and the column ends where the area does"
        );
    }

    /// The floor is a floor: past it the strip overflows rather than cutting
    /// into what a widget said it keeps, and a widget with nothing to give
    /// (an unlabelled knob) is not squeezed at all.
    #[test]
    fn a_squeeze_stops_at_the_floor_and_skips_what_offered_nothing() {
        let m = Metrics::default();
        let w = tree(
            r#"{"type":"window","flow":"col","margin":0,"gap":0,"children":[
            {"id":1,"type":"knob","label":"a"},
            {"id":2,"type":"knob"}]}"#,
        );
        let (labelled, bare) = (&w.children[0], &w.children[1]);
        let want = labelled.natural_size(&m, 1.0).1.unwrap();
        let floor = labelled.floor_size(&m, 1.0).1.unwrap();
        let bare_h = bare.natural_size(&m, 1.0).1.unwrap();
        assert_eq!(
            bare.floor_size(&m, 1.0).1,
            Some(bare_h),
            "no label, nothing to give"
        );

        // Half the room the two want: the give runs out and the rest overflows.
        let placed = layout(Rect::new(0.0, 0.0, 600.0, (want + bare_h) * 0.5), &w, &m);
        assert!(
            (placed[1].rect.h - floor).abs() < 1e-3,
            "the labelled one lands on its floor and stops"
        );
        assert!(
            (placed[2].rect.h - bare_h).abs() < 1e-3,
            "the bare one keeps what it asked for"
        );
    }

    /// An explicit `h` is a number the script wrote: it is never squeezed, or
    /// the one way to pin a size would stop pinning it.
    #[test]
    fn an_explicit_size_is_not_squeezed() {
        let m = Metrics::default();
        let w = tree(
            r#"{"type":"window","flow":"col","margin":0,"gap":0,"children":[
            {"id":1,"type":"knob","label":"a","h":200},
            {"id":2,"type":"knob","label":"b"}]}"#,
        );
        let floor = w.children[1].floor_size(&m, 1.0).1.unwrap();
        let placed = layout(Rect::new(0.0, 0.0, 600.0, 120.0), &w, &m);
        assert_eq!(placed[1].rect.h, 200.0, "the pinned one keeps its 200");
        assert!(
            (placed[2].rect.h - floor).abs() < 1e-3,
            "the whole deficit comes out of the one that offered"
        );
    }

    #[test]
    fn an_all_natural_strip_leaves_the_leftover_empty() {
        // Nothing elastic to absorb it: the controls stack at their own size
        // and the rest of the column stays empty, rather than everyone growing.
        let w = tree(
            r#"{"type":"window","flow":"col","margin":0,"gap":0,"children":[
            {"id":1,"type":"button","label":"a"},{"id":2,"type":"button","label":"b"}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        let (a, b) = (placed[1].rect, placed[2].rect);
        assert_eq!(a.h, b.h);
        assert!(b.y + b.h < 400.0 * 0.5, "the column is not filled");
    }

    /// The placed rectangle of widget `id`.
    fn rect_of(placed: &[Placed], id: i32) -> Rect {
        placed
            .iter()
            .find(|p| p.widget.id == Some(id))
            .unwrap()
            .rect
    }

    /// **A row declared shorter than its tallest control is as tall as that
    /// control's floor**, and the row under it starts after it: nothing is
    /// drawn into its neighbour (the palette's row of `h: 28`).
    #[test]
    fn a_short_row_is_as_tall_as_its_tallest_floor() {
        let m = Metrics::default();
        let w = tree(
            r#"{"type":"window","flow":"col","margin":0,"gap":0,"children":[
            {"id":2,"type":"layout","flow":"row","h":28,"children":[
                {"id":3,"type":"button","label":"b"},
                {"id":4,"type":"knob","label":"k"},
                {"id":5,"type":"slider","label":"s"}]},
            {"id":6,"type":"layout","flow":"row","children":[
                {"id":7,"type":"label","text":"under"}]}]}"#,
        );
        let placed = layout(area(), &w, &m);
        let row = rect_of(&placed, 2);
        let knob = placed.iter().find(|p| p.widget.id == Some(4)).unwrap();
        let floor = knob.widget.min_size(&m, 1.0).1;
        assert!(row.h >= floor + 2.0 * m.margin, "{row:?} against {floor}");
        for id in [3, 4, 5] {
            let r = rect_of(&placed, id);
            let f = placed
                .iter()
                .find(|p| p.widget.id == Some(id))
                .unwrap()
                .widget
                .min_size(&m, 1.0);
            assert!(r.h >= f.1 && r.w >= f.0, "{id}: {r:?} under {f:?}");
            assert!(r.y + r.h <= row.y + row.h + 1e-3, "{id} stays in its row");
        }
        assert!(
            rect_of(&placed, 6).y >= row.y + row.h,
            "the next row starts after it"
        );
        // and the row's own floor is that: the tallest floor, and its margins
        assert_eq!(w.children[0].min_size(&m, 1.0).1, floor + 2.0 * m.margin);
    }

    /// **A declared size is the outer size, and it is never under the floor**:
    /// a row of 40 inside a row keeps its margins and still gives its control
    /// the line it reads at.
    #[test]
    fn a_declared_size_counts_the_margins_and_keeps_the_floor() {
        let m = Metrics::default();
        let w = tree(
            r#"{"type":"window","flow":"col","margin":0,"gap":0,"children":[
            {"id":2,"type":"layout","flow":"row","h":40,"children":[
                {"id":3,"type":"layout","flow":"row","children":[
                    {"id":4,"type":"number","label":"n"}]}]},
            {"id":5,"type":"layout"}]}"#,
        );
        let placed = layout(area(), &w, &m);
        let number = placed.iter().find(|p| p.widget.id == Some(4)).unwrap();
        let floor = number.widget.min_size(&m, 1.0);
        assert!(
            number.rect.h >= floor.1,
            "{:?} under {floor:?}",
            number.rect
        );
        let outer = rect_of(&placed, 2);
        assert_eq!(outer.h, 40.0f32.max(floor.1 + 4.0 * m.margin));
    }

    /// **Controls with geometry keep a width**: a knob its disc, a slider its
    /// grip and travel, a number its widest value -- in a window narrower than
    /// all three, which is laid out at its floor rather than cutting them.
    #[test]
    fn a_narrow_row_keeps_the_widths_of_controls_with_geometry() {
        let m = Metrics::default();
        let w = tree(
            r#"{"type":"window","flow":"row","margin":0,"gap":0,"children":[
            {"id":2,"type":"knob"},
            {"id":3,"type":"slider"},
            {"id":4,"type":"number","min":-1000,"max":1000},
            {"id":5,"type":"label","text":"a label far too long for the room"}]}"#,
        );
        let placed = layout(Rect::new(0.0, 0.0, 60.0, 200.0), &w, &m);
        assert!(rect_of(&placed, 2).w >= m.knob_d, "the knob keeps its disc");
        assert!(
            rect_of(&placed, 3).w >= crate::host::graphics::controls::slider_travel(&m),
            "the slider keeps a travel"
        );
        let number = placed.iter().find(|p| p.widget.id == Some(4)).unwrap();
        assert_eq!(number.rect.w, number.widget.min_size(&m, 1.0).0);
        let label = rect_of(&placed, 5);
        assert!(
            label.w < 40.0,
            "a label is cut, and keeps no width: {label:?}"
        );
        // the window's floor is what they add up to
        let floor = w.min_size(&m, 1.0).0;
        let last = rect_of(&placed, 5);
        assert!((last.x + last.w - floor).abs() < 1e-3);
    }

    /// **A share of the leftover is never under a floor**: a slider whose
    /// even share would be shorter than its travel keeps it, and the others
    /// share what is left.
    #[test]
    fn a_share_under_a_floor_is_held_at_it() {
        let m = Metrics::default();
        let w = tree(
            r#"{"type":"window","flow":"row","margin":0,"gap":0,"children":[
            {"id":2,"type":"slider"},
            {"id":3,"type":"layout"},
            {"id":4,"type":"layout"},
            {"id":5,"type":"layout"}]}"#,
        );
        let wide = w.children[0].min_size(&m, 1.0).0;
        let placed = layout(Rect::new(0.0, 0.0, wide * 2.0, 100.0), &w, &m);
        assert_eq!(rect_of(&placed, 2).w, wide);
        let rest: Vec<f32> = [3, 4, 5].iter().map(|&id| rect_of(&placed, id).w).collect();
        assert!(
            rest.iter().all(|r| (r - wide / 3.0).abs() < 1e-3),
            "{rest:?}"
        );
    }

    /// **A maximum keeps a filling control smaller, and its anchor places
    /// it**; a maximum under the floor is no maximum, and `min_w` raises the
    /// floor.
    #[test]
    fn a_maximum_and_an_anchor_place_a_control_in_its_cell() {
        let m = Metrics::default();
        let w = tree(
            r#"{"type":"window","flow":"grid","cols":3,"margin":0,"gap":0,"children":[
            {"id":2,"type":"button","label":"a","max_w":60,"max_h":40},
            {"id":3,"type":"button","label":"b","max_w":60,"max_h":40,"anchor":"bottom_right"},
            {"id":4,"type":"button","label":"c","max_h":1,"min_w":190}]}"#,
        );
        let placed = layout(area(), &w, &m);
        let cell = (200.0, 400.0);
        let a = rect_of(&placed, 2);
        assert_eq!((a.w, a.h), (60.0, 40.0));
        assert_eq!(
            (a.x, a.y),
            (
                ((cell.0 - 60.0) * 0.5f32).round(),
                ((cell.1 - 40.0) * 0.5f32).round()
            )
        );
        let b = rect_of(&placed, 3);
        assert_eq!(
            (b.x + b.w, b.y + b.h),
            (2.0 * cell.0, cell.1),
            "bottom right"
        );
        let c = rect_of(&placed, 4);
        let floor = w.children[2].min_size(&m, 1.0);
        assert_eq!(c.h, floor.1, "a maximum under the floor is the floor");
        assert_eq!(floor.0, 190.0, "min_w raises the floor");
        assert_eq!(c.w, 200.0, "and it still fills a cell wider than that");
    }

    /// **The lone symbols of a fixed grid shrink together**: one fit for all
    /// of them, the one at which the widest fits its cell, so a narrow symbol
    /// beside a wide one keeps its size against it; a word beside them keeps
    /// its own size, and the floor keeps a symbol at the host's text size.
    /// A symbol is an outline only where a build fills one (`notation`).
    #[cfg(feature = "notation")]
    #[test]
    fn the_symbols_of_a_grid_share_one_fit() {
        let glyphs: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(r#"{"F4C0":"M0 0h500v500h-500z","F4C1":"M0 0h1600v500h-1600z"}"#)
                .unwrap();
        clausters_gui_draw::font::outline::set(&glyphs);
        let m = Metrics::default();
        let w = tree(
            r#"{"type":"window","flow":"grid","cols":3,"margin":0,"gap":0,"children":[
            {"id":2,"type":"button","label":"\uf4c0","text_size":3},
            {"id":3,"type":"button","label":"\uf4c1","text_size":3},
            {"id":4,"type":"button","label":"word","text_size":3}]}"#,
        );
        let placed = layout(Rect::new(0.0, 0.0, 120.0, 40.0), &w, &m);
        let fit = |id: i32| {
            placed
                .iter()
                .find(|p| p.widget.id == Some(id))
                .unwrap()
                .text_fit
        };
        assert!(fit(3) < 1.0, "the wide symbol does not fit at its size");
        assert_eq!(fit(2), fit(3), "the narrow one shrinks with it");
        assert_eq!(fit(4), 1.0, "a word is cut, never shrunk");
        let cell = rect_of(&placed, 3);
        let wide = clausters_gui_draw::font::width("\u{F4C1}", 3.0 * fit(3));
        assert!(wide <= cell.w - 2.0 * m.pad + 0.01, "{wide} in {cell:?}");
        // and drawn, the fit never takes a symbol under the host's text size
        let drawn = crate::host::graphics::controls::symbol_size("\u{F4C1}", 3.0, 0.01, &m);
        assert_eq!(drawn, m.text_scale.min(3.0));
    }

    #[test]
    fn a_natural_size_only_binds_its_own_axis() {
        // A row of controls: a button knows its height, not its width, so the
        // row's main axis (x) still splits evenly and the cross axis fills.
        let w = tree(
            r#"{"type":"window","flow":"row","margin":0,"gap":0,"children":[
            {"id":1,"type":"button","label":"a"},{"id":2,"type":"button","label":"b"}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        let (a, b) = (placed[1].rect, placed[2].rect);
        assert_eq!((a.w, b.w), (300.0, 300.0));
        assert_eq!(a.h, 400.0, "the cross axis fills");
    }

    #[test]
    fn the_density_moves_a_natural_row() {
        let json = r#"{"type":"window","flow":"col","margin":0,"gap":0,"children":[
            {"id":1,"type":"button","label":"a"},{"id":2,"type":"layout"}]}"#;
        let (small, big) = (tree(json), tree(json));
        let compact = layout(area(), &small, &Metrics::generated(0.75));
        let comfortable = layout(area(), &big, &Metrics::generated(1.5));
        assert!(
            comfortable[1].rect.h > compact[1].rect.h,
            "one table sizes the strip"
        );
    }

    /// The wire is logical: the same tree on a 2x window is the same shell at
    /// twice the size -- the declared strips, the declared gap and the natural
    /// row all double, and the work surface still takes the rest.
    #[test]
    fn a_scaled_window_doubles_the_declared_chrome() {
        let json = r#"{"type":"window","flow":"col","margin":0,"gap":10,"children":[
            {"id":11,"type":"layout","h":28},
            {"id":12,"type":"button","label":"natural"},
            {"id":13,"type":"layout"}]}"#;
        let m = Metrics::default();
        let (one, two) = (tree(json), tree(json));
        let plain = layout(area(), &one, &m);
        let hidpi = layout(Rect::new(0.0, 0.0, 1200.0, 800.0), &two, &m.resolved(2.0));
        assert_eq!(plain[1].rect.h, 28.0);
        assert_eq!(hidpi[1].rect.h, 56.0, "a declared strip is logical");
        assert_eq!(
            hidpi[2].rect.h,
            plain[2].rect.h * 2.0,
            "the natural row follows the resolved table"
        );
        assert_eq!(
            hidpi[2].rect.y,
            plain[2].rect.y * 2.0,
            "the gap doubles too"
        );
        assert_eq!(
            hidpi[3].rect.y + hidpi[3].rect.h,
            800.0,
            "the surface still fills the window"
        );
        // Text is logical as well: the placement scale carries the window's.
        assert_eq!(plain[2].scale, 1.0);
        assert_eq!(hidpi[2].scale, 2.0);
    }

    /// A child not `shown` is not placed, and the gap beside it goes with
    /// it: what follows stands where it would with the child not there, and
    /// a hugging container is as tall as what it shows.
    #[test]
    fn a_child_not_shown_takes_no_room_and_no_gap() {
        let with = |shown: u8| {
            format!(
                r#"{{"type":"window","flow":"col","margin":0,"gap":10,"children":[
                {{"id":11,"type":"layout","h":28}},
                {{"id":12,"type":"label","text":"status","shown":{shown}}},
                {{"id":13,"type":"layout","h":28}}]}}"#
            )
        };
        let m = Metrics::default();
        let hidden = tree(&with(0));
        let placed = layout(area(), &hidden, &m);
        assert!(placed.iter().all(|p| p.widget.id != Some(12)));
        let last = placed.iter().find(|p| p.widget.id == Some(13)).unwrap();
        assert_eq!(last.rect.y, 28.0 + 10.0);
        let shown = tree(&with(1));
        let placed = layout(area(), &shown, &m);
        let last = placed.iter().find(|p| p.widget.id == Some(13)).unwrap();
        assert!(last.rect.y > 28.0 + 10.0 + 10.0, "the label and its gap");
        // and a hugging column measures only what it shows
        let col = |shown: u8| {
            format!(
                r#"{{"type":"window","children":[{{"type":"layout","flow":"col","hug":1,
                "margin":0,"gap":10,"children":[
                {{"type":"layout","h":28}},
                {{"type":"label","text":"status","shown":{shown}}}]}}]}}"#
            )
        };
        let h = |t: &Widget| t.children[0].hug_size(&m, 1.0).1.unwrap();
        assert_eq!(h(&tree(&col(0))), 28.0);
        assert!(h(&tree(&col(1))) > 38.0);
    }

    #[test]
    fn a_scaled_free_placement_scales_position_and_size() {
        let json = r#"{"type":"window","flow":"free","margin":4,"children":[
            {"id":1,"type":"label","text":"a","x":50,"y":30,"w":120,"h":40}]}"#;
        let w = tree(json);
        let placed = layout(area(), &w, &Metrics::default().resolved(2.0));
        let r = placed[1].rect;
        assert_eq!((r.x, r.y), (8.0 + 100.0, 8.0 + 60.0), "margin and position");
        assert_eq!((r.w, r.h), (240.0, 80.0));
    }

    /// A `scroll` workspace's plane keeps its **own units**: the wire's lengths
    /// there are content units, and what turns them into pixels is the plane's
    /// zoom -- which *defaults* to the window's scale, because a plane's content
    /// unit is a display unit (a patcher's box is 96 units wide because that is
    /// how wide a box should look).
    #[test]
    fn a_workspace_plane_scales_by_its_zoom_and_defaults_to_the_density() {
        let json = r#"{"type":"window","margin":0,"children":[
            {"id":9,"type":"plane","margin":0,"content_w":2000,"content_h":2000,
             "children":[{"id":7,"type":"label","text":"a","x":100,"y":50,"w":80,"h":40}]}]}"#;
        let w = tree(json);
        let placed = layout(area(), &w, &Metrics::default().resolved(2.0));
        let child = placed.iter().find(|p| p.widget.id == Some(7)).unwrap();
        assert_eq!((child.rect.x, child.rect.y), (200.0, 100.0));
        assert_eq!((child.rect.w, child.rect.h), (160.0, 80.0));
        assert_eq!(child.scale, 2.0, "the plane's text rides its zoom");
    }

    /// A zoom is an **enlargement**: inside a scrolled box the declared lengths,
    /// the metric roles and the text all carry the same factor. The failure this
    /// pins is what a knob in a zoomed patcher looked like when only the text
    /// did -- proportions inside the box came apart as soon as the zoom moved.
    #[test]
    fn a_scrolled_box_enlarges_whole() {
        let json = r#"{"type":"window","margin":0,"children":[
            {"id":9,"type":"plane","margin":0,"content_w":2000,"content_h":2000,
             "view_zoom":ZOOM,"children":[
               {"id":10,"type":"layout","flow":"col","x":0,"y":0,"w":300,"h":220,
                "children":[{"id":11,"type":"label","text":"node"},
                            {"id":12,"type":"knob","label":"amount"}]}]}]}"#;
        let m = Metrics::default();
        let at = |zoom: f32| {
            let w = tree(&json.replace("ZOOM", &zoom.to_string()));
            let placed = layout(area(), &w, &m);
            let of = |id: i32| {
                let p = placed.iter().find(|p| p.widget.id == Some(id)).unwrap();
                (p.rect, p.scale, p.metrics)
            };
            (of(10), of(11), of(12))
        };
        let (one, two) = (at(1.0), at(2.0));
        for (a, b) in [(one.0, two.0), (one.1, two.1), (one.2, two.2)] {
            let (ra, sa, ma) = a;
            let (rb, sb, mb) = b;
            assert_eq!(rb.w, ra.w * 2.0, "the box doubles");
            assert_eq!(rb.h, ra.h * 2.0);
            assert_eq!(sb, sa * 2.0, "and so does its text");
            assert_eq!(mb.pad, ma.pad * 2.0, "and its padding");
            assert_eq!(mb.knob_d, ma.knob_d * 2.0, "and its parts");
        }
        // The proportion that broke: the knob's box against the disc inside it.
        assert_eq!(two.2.0.h / one.2.0.h, two.2.2.knob_d / one.2.2.knob_d);
    }

    #[test]
    fn a_named_plane_zoom_is_literal_at_any_density() {
        // The script said one physical pixel per content unit, so that is what
        // it gets on a doubled display too -- the default is the density, a
        // named number is the number.
        let json = r#"{"type":"window","margin":0,"children":[
            {"id":9,"type":"plane","margin":0,"view_zoom":1,
             "content_w":2000,"content_h":2000,
             "children":[{"id":7,"type":"label","text":"a","x":100,"y":50,"w":80,"h":40}]}]}"#;
        let w = tree(json);
        let placed = layout(area(), &w, &Metrics::default().resolved(2.0));
        let child = placed.iter().find(|p| p.widget.id == Some(7)).unwrap();
        assert_eq!((child.rect.x, child.rect.y), (100.0, 50.0));
        assert_eq!((child.rect.w, child.rect.h), (80.0, 40.0));
        assert_eq!(child.scale, 1.0);
    }

    /// The plane's content extent is measured in **content units**, the
    /// viewport included. Mixing in the pane's pixels put a graph that should
    /// centre itself into the corner instead, by exactly the zoom.
    #[test]
    fn a_small_graph_centres_at_any_density() {
        let json = r#"{"type":"window","margin":0,"children":[
            {"id":9,"type":"plane","margin":0,"children":[
              {"id":7,"type":"plane","boxes":[{"def":"src","outlets":["out"]}]}]}]}"#;
        let w = tree(json);
        let area = Rect::new(0.0, 0.0, 600.0, 400.0);
        for scale in [1.0, 2.0] {
            let m = Metrics::default().resolved(scale);
            let placed = layout(area, &w, &m);
            let scroll = placed.iter().find(|p| p.widget.id == Some(9)).unwrap();
            let content = scroll_content(scroll.widget, scroll.rect, &m);
            // The content is never smaller than the pane *in its own units*.
            assert_eq!(content, (area.w / scale, area.h / scale), "at {scale}");
            // So the graph's own rect is the pane: it centres in the window
            // rather than starting off the right edge.
            let patch = placed.iter().find(|p| p.widget.id == Some(7)).unwrap();
            assert_eq!(patch.rect.w, area.w, "at {scale}");
            assert_eq!(patch.rect.h, area.h, "at {scale}");
        }
    }

    #[test]
    fn the_application_shell_lays_out() {
        // The acceptance shape: a col window with a fixed menu bar, a weighted
        // content area and a fixed status bar.
        let w = tree(
            r#"{"type":"window","flow":"col","margin":0,"gap":0,"children":[
            {"id":11,"type":"layout","flow":"row","h":28},
            {"id":12,"type":"layout"},
            {"id":13,"type":"label","text":"ready","h":20}]}"#,
        );
        let m = Metrics::default();
        let placed = layout(area(), &w, &m);
        let bars: Vec<Rect> = placed
            .iter()
            .filter(|p| matches!(p.widget.id, Some(11) | Some(12) | Some(13)))
            .map(|p| p.rect)
            .collect();
        assert_eq!(bars[0].h, 28.0, "menu bar is fixed");
        // a status line declared under the line its text needs is that line
        let status = 20.0f32.max(w.children[2].min_size(&m, 1.0).1);
        assert_eq!(bars[2].h, status, "status bar is fixed, at its floor");
        assert!(
            (bars[1].h - (400.0 - 28.0 - status)).abs() < 1e-3,
            "content takes the rest"
        );
        assert_eq!(bars[2].y + bars[2].h, 400.0, "the shell fills the window");
    }

    #[test]
    fn margin_and_gap_props_override_the_defaults() {
        let w = tree(
            r#"{"type":"window","flow":"col","margin":10,"gap":2,"children":[
            {"id":1,"type":"label","text":"a"},{"id":2,"type":"label","text":"b"}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        let (a, b) = (placed[1].rect, placed[2].rect);
        assert_eq!((a.x, a.y), (10.0, 10.0), "margin insets the content");
        assert!(
            (b.y - (a.y + a.h + 2.0)).abs() < 1e-3,
            "gap separates the children"
        );
    }

    #[test]
    fn grid_cols_prop_fixes_the_column_count() {
        let w = tree(
            r#"{"type":"window","flow":"grid","cols":4,"children":[
            {"id":1,"type":"label","text":"a"},{"id":2,"type":"label","text":"b"},
            {"id":3,"type":"label","text":"c"},{"id":4,"type":"label","text":"d"},
            {"id":5,"type":"label","text":"e"}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        let cells: Vec<Rect> = placed[1..].iter().map(|p| p.rect).collect();
        // 4 columns: the first four share a row, the fifth starts the next.
        assert!((cells[0].y - cells[3].y).abs() < 1e-3);
        assert!(cells[4].y > cells[0].y);
        assert!((cells[4].x - cells[0].x).abs() < 1e-3, "row-major wrap");
    }

    #[test]
    fn free_children_position_absolutely_or_overlay() {
        let w = tree(
            r#"{"type":"window","flow":"free","margin":0,"children":[
            {"id":1,"type":"label","text":"a","x":50,"y":30,"w":120,"h":40},
            {"id":2,"type":"label","text":"b","w":200},
            {"id":3,"type":"label","text":"c"}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        let (a, b, c) = (placed[1].rect, placed[2].rect, placed[3].rect);
        assert_eq!((a.x, a.y, a.w, a.h), (50.0, 30.0, 120.0, 40.0));
        assert_eq!((b.x, b.w), (0.0, 200.0), "position defaults to the origin");
        assert_eq!(b.h, 400.0, "missing size takes the rest of the area");
        assert_eq!(
            (c.x, c.y, c.w, c.h),
            (0.0, 0.0, 600.0, 400.0),
            "no props = overlay"
        );
    }

    #[test]
    fn oversized_fixed_children_never_go_negative() {
        let w = tree(
            r#"{"type":"window","flow":"row","margin":0,"gap":0,"children":[
            {"id":1,"type":"label","text":"a","w":900},
            {"id":2,"type":"label","text":"b"}]}"#,
        );
        let m = Metrics::default();
        let placed = layout(area(), &w, &m);
        let (w, floor) = (placed[2].rect.w, w.children[1].min_size(&m, 1.0).0);
        assert!(
            (w - floor).abs() < 1e-3,
            "no leftover: the flexible child keeps its floor, {w} of {floor}"
        );
        assert!(placed[2].rect.w > 0.0);
    }

    /// The `scroll` container's own placed entry, and its children's.
    fn scrolled(w: &Widget) -> (Rect, Vec<(Rect, Option<Rect>)>) {
        let placed = layout(area(), w, &Metrics::default());
        let scroll = placed
            .iter()
            .find(|p| matches!(p.widget.kind, WidgetKind::Scroll { .. }))
            .expect("a scroll in the tree");
        let children = placed
            .iter()
            .filter(|p| p.clip.is_some())
            .map(|p| (p.rect, p.clip))
            .collect();
        (scroll.rect, children)
    }

    #[test]
    fn scroll_content_extents_come_from_the_free_placement() {
        let w = tree(
            r#"{"type":"window","margin":0,"children":[
            {"id":9,"type":"plane","margin":10,"children":[
              {"id":1,"type":"label","text":"a","x":0,"y":0,"w":100,"h":40},
              {"id":2,"type":"label","text":"b","x":300,"y":500,"w":120,"h":60}]}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        let scroll = &placed[1];
        // The extent is the far child's `x+w` / `y+h`, plus the margin both sides.
        assert_eq!(
            scroll_content(scroll.widget, scroll.rect, &Metrics::default()),
            (300.0 + 120.0 + 20.0, 500.0 + 60.0 + 20.0)
        );
    }

    #[test]
    fn explicit_content_size_wins_and_a_non_free_scroll_falls_back_to_its_area() {
        let w = tree(
            r#"{"type":"window","margin":0,"children":[
            {"id":9,"type":"plane","content_w":2000,"content_h":1500,"children":[
              {"id":1,"type":"label","text":"a","x":0,"y":0,"w":10,"h":10}]}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        assert_eq!(
            scroll_content(placed[1].widget, placed[1].rect, &Metrics::default()),
            (2000.0, 1500.0)
        );
        // A `col` scroll has no placement extents: the content is its own area
        // (the workspace degenerates to a plain panel).
        let w = tree(
            r#"{"type":"window","margin":0,"children":[
            {"id":9,"type":"plane","flow":"col","children":[
              {"id":1,"type":"label","text":"a"}]}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        let s = &placed[1];
        assert_eq!(
            scroll_content(s.widget, s.rect, &Metrics::default()),
            (s.rect.w, s.rect.h)
        );
    }

    /// **What a plane flows is never under its bar**: with a margin narrower
    /// than the bar, the fields end where it begins, and take the whole width
    /// where nothing scrolls.
    #[test]
    fn a_flowed_plane_leaves_its_bar_room() {
        let m = Metrics::default();
        let right = |fields: usize| {
            let rows: Vec<String> = (0..fields)
                .map(|i| format!(r#"{{"id":{},"type":"number","h":60}}"#, i + 1))
                .collect();
            let w = tree(&format!(
                r#"{{"type":"window","margin":0,"children":[
                {{"id":99,"type":"plane","flow":"col","axis":"y","zoom":false,"bars":true,
                 "margin":0,"children":[{}]}}]}}"#,
                rows.join(",")
            ));
            let (area, children) = scrolled(&w);
            let field = children[0].0;
            assert_eq!(field.x, area.x);
            area.x + area.w - (field.x + field.w)
        };
        assert_eq!(right(1), 0.0);
        assert_eq!(right(40), m.scrollbar_w);
    }

    #[test]
    fn the_view_transform_offsets_and_scales_the_children() {
        let w = tree(
            r#"{"type":"window","margin":0,"children":[
            {"id":9,"type":"plane","margin":0,"content_w":2000,"content_h":2000,
             "view_x":100,"view_y":50,"view_zoom":2,"children":[
              {"id":1,"type":"label","text":"a","x":100,"y":50,"w":80,"h":40}]}]}"#,
        );
        let (area, children) = scrolled(&w);
        let (rect, clip) = children[0];
        // The child sits exactly at the view origin, so it lands at the
        // container's top-left, scaled by the zoom.
        assert_eq!((rect.x, rect.y), (area.x, area.y));
        assert_eq!((rect.w, rect.h), (160.0, 80.0));
        assert_eq!(clip, Some(area), "the subtree clips to the container");
    }

    #[test]
    fn the_workspace_zoom_reaches_the_placement_scale() {
        // A scrolled subtree carries the zoom in `Placed::scale` (so its text
        // draws proportionally); nested workspaces compose, and everything
        // outside a workspace stays at 1.0.
        let w = tree(
            r#"{"type":"window","margin":0,"children":[
            {"id":15,"type":"label","text":"outside"},
            {"id":19,"type":"plane","margin":0,"view_zoom":2,"content_w":1000,"content_h":1000,
             "children":[
              {"id":11,"type":"label","text":"a","x":0,"y":0,"w":80,"h":40},
              {"id":12,"type":"plane","margin":0,"view_zoom":0.5,"x":100,"y":0,"w":200,"h":200,
               "content_w":400,"content_h":400,"children":[
                {"id":13,"type":"label","text":"b","x":0,"y":0,"w":80,"h":40}]}]}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        let scale_of = |id: i32| {
            placed
                .iter()
                .find(|p| p.widget.id == Some(id))
                .unwrap()
                .scale
        };
        assert_eq!(scale_of(15), 1.0, "outside any workspace");
        assert_eq!(scale_of(11), 2.0, "the workspace zoom");
        assert_eq!(scale_of(13), 1.0, "nested zooms compose (2 * 0.5)");
    }

    #[test]
    fn a_bounded_axis_pans_no_further_than_its_content() {
        // A constrained scroll view (`axis: "x"`, so no slack) whose content is
        // only as tall as the viewport: x clamps at content - visible =
        // 2000 - 600 = 1400, and y -- not a pannable axis here -- stays put.
        let w = tree(
            r#"{"type":"window","margin":0,"children":[
            {"id":9,"type":"plane","margin":0,"axis":"x","zoom":0,
             "content_w":2000,"content_h":100,
             "view_x":9999,"view_y":9999,"children":[
              {"id":1,"type":"label","text":"a","x":0,"y":0,"w":10,"h":10}]}]}"#,
        );
        let (area, children) = scrolled(&w);
        let (rect, _) = children[0];
        assert_eq!(rect.x, area.x - 1400.0);
        assert_eq!(rect.y, area.y);
    }

    #[test]
    fn the_free_plane_pans_half_a_viewport_past_its_content() {
        // The same content on the *free* plane: it is unbounded, so it
        // overscrolls by half the visible size on each axis -- 1400 + 300 in x,
        // and in y (where the content is shorter than the pane) it can still
        // be pushed by half a viewport instead of pinning at the corner.
        let w = tree(
            r#"{"type":"window","margin":0,"children":[
            {"id":9,"type":"plane","margin":0,"content_w":2000,"content_h":100,
             "view_x":9999,"view_y":9999,"children":[
              {"id":1,"type":"label","text":"a","x":0,"y":0,"w":10,"h":10}]}]}"#,
        );
        let (area, children) = scrolled(&w);
        let (rect, _) = children[0];
        assert_eq!(rect.x, area.x - (1400.0 + area.w * 0.5));
        assert_eq!(rect.y, area.y - area.h * 0.5);
    }

    #[test]
    fn a_scrolled_child_keeps_its_own_layout_inside_the_transformed_rect() {
        let w = tree(
            r#"{"type":"window","margin":0,"children":[
            {"id":9,"type":"plane","margin":0,"content_w":1000,"content_h":1000,"children":[
              {"id":5,"type":"layout","flow":"row","margin":0,"gap":0,
               "x":0,"y":0,"w":200,"h":100,"children":[
                 {"id":2,"type":"label","text":"a"},{"id":3,"type":"label","text":"b"}]}]}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        let inner: Vec<Rect> = placed
            .iter()
            .filter(|p| matches!(p.widget.id, Some(2) | Some(3)))
            .map(|p| p.rect)
            .collect();
        assert_eq!(inner[0].w, 100.0, "the panel splits its transformed rect");
        assert!(inner[1].x > inner[0].x);
        assert!(
            placed
                .iter()
                .filter(|p| matches!(p.widget.id, Some(5) | Some(2) | Some(3)))
                .all(|p| p.clip.is_some()),
            "the whole subtree inherits the container's clip"
        );
    }

    #[test]
    fn nested_panel_recurses() {
        let w = tree(
            r#"{"type":"window","children":[
            {"id":5,"type":"layout","children":[{"id":12,"type":"signal","view":"trace","data":[]}]}]}"#,
        );
        let placed = layout(area(), &w, &Metrics::default());
        // [window, panel, waveform]
        assert_eq!(placed.len(), 3);
        assert!(placed[2].widget.is_nav_signal());
        // The waveform sits inside the panel's rect.
        let (panel, wave) = (placed[1].rect, placed[2].rect);
        assert!(wave.x >= panel.x && wave.y >= panel.y);
    }
}

#[cfg(test)]
mod group_indent_tests {
    use crate::host::guidef::GuiNode;
    use crate::host::layout;
    use crate::host::widget::Widget;
    use clausters_gui_draw::metrics::Metrics;
    use clausters_gui_draw::rect::Rect;

    fn tree(json: &str) -> Widget {
        Widget::from_node(1, &GuiNode::parse(json.as_bytes()).unwrap(), &[]).unwrap()
    }

    /// **A value ruler's gutter is the role's, zoomed or not**: zoomed onto
    /// a narrow range the axis writes longer numbers, which shrink into the
    /// gutter instead of widening it and moving the picture.
    #[test]
    fn a_zoomed_value_ruler_keeps_its_gutter() {
        let m = Metrics::default();
        let area = Rect::new(0.0, 0.0, 800.0, 400.0);
        let plain = tree(r#"{"id":2,"type":"signal","view":"trace","data":[0.0,1.0]}"#);
        let placed = layout::layout(area, &plain, &m);
        assert_eq!(placed[0].indent, m.ruler_w, "an ordinary axis is untouched");

        // The same view zoomed onto a thousandth of its amplitude axis.
        let zoomed = tree(
            r#"{"id":2,"type":"signal","view":"trace","data":[0.0,1.0],
                "y_start":0.4995,"y_len":0.001}"#,
        );
        let placed = layout::layout(area, &zoomed, &m);
        assert_eq!(placed[0].indent, m.ruler_w, "the picture does not move");
    }

    /// The group keeps reconciling: two linked views, one zoomed onto longer
    /// labels, share **one** gutter, so the same sample still sits at the
    /// same pixel in both -- the role's, since labels never widen it.
    #[test]
    fn linked_views_share_one_gutter() {
        let root = tree(
            r#"{"type":"window","children":[
                {"id":1,"type":"signal","view":"trace","data":[0.0,1.0],"link":7},
                {"id":2,"type":"signal","view":"trace","data":[0.0,1.0],"link":7,
                 "y_start":0.4995,"y_len":0.001}
            ]}"#,
        );
        let m = Metrics::default();
        let placed = layout::layout(Rect::new(0.0, 0.0, 800.0, 400.0), &root, &m);
        let members: Vec<f32> = placed
            .iter()
            .filter(|p| p.widget.is_nav_signal())
            .map(|p| p.indent)
            .collect();
        assert_eq!(members.len(), 2);
        assert_eq!(members[0], members[1], "one axis, one gutter");
        assert_eq!(members[0], m.ruler_w, "and it is the role's");
    }

    /// A hertz axis stays on the role: its labels are short and bounded, and
    /// the frequency they run to belongs to the analysis, not to the tree.
    #[test]
    fn a_hertz_axis_keeps_the_role() {
        let root = tree(
            r#"{"id":2,"type":"signal","view":"spectrogram","data":[0.0,1.0],
                "ruler_y":"hz","y_start":0.9,"y_len":0.01}"#,
        );
        let m = Metrics::default();
        let placed = layout::layout(Rect::new(0.0, 0.0, 800.0, 400.0), &root, &m);
        assert_eq!(placed[0].indent, m.ruler_w);
    }
}
