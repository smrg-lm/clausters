//! What one frame *collects*: the per-widget snapshots the draw passes work
//! from, and the single tree walk that fills them.
//!
//! A frame reads the host tree exactly once. Every data-driven widget is copied
//! out of it into one of the item structs below, so the meshes and the GPU
//! uploads that follow never hold the tree borrow -- which is what lets a heavy
//! view upload while the chrome is still being built. The flat widgets (labels,
//! controls, panels, the patcher, the score, the piano) never become items:
//! they draw straight into the mesh during the same walk, having nothing to
//! defer.

use super::super::widget::element::{Samples, Scrolls, SlotKey, TextureLook};
use super::*;
use crate::host::graphics::bar;
use crate::host::graphics::controls;
use crate::host::graphics::signal::gain::Gain;
use crate::host::graphics::signal::sum::SumDef;
use crate::host::timeline::GroupKey;

/// A placed `track` lane and its clips, copied out of the host tree so the
/// graphic-unit overlay is drawn after the tree borrow is released. The clips'
/// shared time axis is computed once over all the window's tracks.
/// A placed free-standing `timeruler`: the strip and the group it labels.
pub(super) struct RulerItem {
    pub(super) id: i32,
    pub(super) rect: Rect,
    /// Where this member's group starts its body inside `rect`
    /// ([`layout::Placed::indent`]).
    pub(super) indent: f32,
    pub(super) clip: Option<Rect>,
    /// The opacity and corner radius this widget draws with
    /// ([`super::ink_of`]).
    pub(super) ink: Ink,
    pub(super) theme: Option<Arc<Theme>>,
    pub(super) editor: EditorProps,
    pub(super) body: Option<Rect>,
}

/// **What a placed editor-grade signal view draws**, as the element stated it:
/// its layer stack and everything the layers are mapped through.
///
/// One struct rather than a variant per picture: a view is a *stack*, and the
/// question "is this a waveform or a spectrogram" stopped being the frame's the
/// moment one body could carry both.
pub(super) struct TimelineLook {
    /// The layers, back to front.
    pub(super) layers: crate::host::graphics::signal::layers::Stack,
    /// What the body's vertical measures, as the element resolved it.
    pub(super) axis: crate::host::graphics::signal::layers::Domain,
    /// The value domain the traces are mapped through --
    /// [`crate::waveform::DEFAULT_DOMAIN`] is the amplitude axis, and anything
    /// else is a plain value axis (dBFS, bits and percent are full-scale
    /// amplitude units).
    pub(super) domain: (f32, f32),
    /// The vertical window, as the element stated it: amplitude or frequency,
    /// whichever the stack put on the axis.
    pub(super) y: (f64, f64),
    pub(super) overlay: bool,
    /// How the stacked rows are laid out, as the element stated it.
    pub(super) lanes: crate::host::bands::Lanes,
    /// The loudness layer, as the element stated it: the curve it measured,
    /// the scale it is read on and what its span measures.
    pub(super) loudness: crate::host::elements::signal::LoudnessFrame,
    /// How a texture layer is coloured and scaled.
    pub(super) look: TextureLook,
}

/// A placed timeline view (waveform/spectrogram), copied out of the host tree.
///
/// Half of it is the **element's** answer -- the body its picture is drawn in
/// and the vertical window, which arrived as a
/// [`SlotFrame`] -- and half is the
/// **axis'**: the placement, the group gutter and the editor chrome, which the
/// frame draws around every member of a navigation group alike, a lane and a
/// roll included.
pub(super) struct TimelineItem {
    pub(super) id: i32,
    /// Which of the widget's pictures this is: `(id, key)` addresses a slot.
    pub(super) key: SlotKey,
    pub(super) rect: Rect,
    /// Where the picture goes, as the element resolved it out of `rect`.
    pub(super) body: Rect,
    pub(super) clip: Option<Rect>,
    /// The opacity and corner radius this widget draws with
    /// ([`super::ink_of`]).
    pub(super) ink: Ink,
    pub(super) theme: Option<Arc<Theme>>,
    pub(super) look: TimelineLook,
    pub(super) editor: EditorProps,
    /// The sample the hand is holding on this view, copied out with the rest --
    /// the overlay pass draws it *over* the picture, since the samples under
    /// it has not changed and must not be re-summarized to show an edit that
    /// nobody has applied yet.
    pub(super) pending: Option<crate::host::widget::element::PendingEdit>,
    /// How wide the brush in hand over it is ([`Widget::brush_in_hand`]).
    pub(super) brush: Option<f64>,
    pub(super) axis_owned: bool,
    /// How much of the samples exists, for a take being written into as it is
    /// drawn (`fills`); `None` when all of it does.
    pub(super) written: Option<u64>,
    /// Whether this view draws its vertical ruler: always on its own, and in
    /// a pane only while it is the body the gutter is ruled for
    /// ([`crate::host::layers::child_rules_y`]).
    pub(super) rules_y: bool,
    /// The free-standing value ruler this view's vertical is drawn in, and
    /// the way it faces the view; `None` draws it in the view's own strip
    /// ([`layout::value_ruler_of`]).
    pub(super) y_ruler: Option<(Rect, crate::host::widget::RulerDir)>,
    /// The span of the samples a container placed this picture over, in its
    /// own frames ([`SlotFrame::Signal`]'s `placed`); `None` draws at the
    /// group's window, with the view's chrome.
    pub(super) placed: Option<View>,
    /// Whether the picture is drawn mirrored ([`SlotFrame::Signal`]'s
    /// `mirrored`): a box read backwards.
    pub(super) mirrored: bool,
    /// The channel each row draws ([`SlotFrame::Signal`]'s `route`).
    pub(super) route: Option<Vec<i32>>,
    /// Whether its traces are drawn greyed ([`SlotFrame::Signal`]'s
    /// `greyed`).
    pub(super) greyed: bool,
    /// The level its samples sound at ([`SlotFrame::Signal`]'s `gain`).
    pub(super) gain: Option<Gain>,
    /// What it sums, for a group's row ([`SlotFrame::Signal`]'s `sum`).
    pub(super) sum: Option<Arc<SumDef>>,
}

impl TimelineItem {
    /// The rows this picture is drawn in and the channel each draws
    /// ([`routed`]).
    pub(super) fn routed(&self, channels: usize) -> (usize, Vec<(usize, usize)>) {
        routed(self.route.as_deref(), channels)
    }
}

/// **The rows a picture of `channels` channels is drawn in, and which
/// channel each row draws**, as `(row, channel)` pairs: one row per channel,
/// or, for a routed picture (a box whose matrix swaps or picks its take's
/// channels), the route's rows, a row naming no channel drawn empty. The one
/// reading of a route, for the traces and the textures alike.
pub(super) fn routed(route: Option<&[i32]>, channels: usize) -> (usize, Vec<(usize, usize)>) {
    match route {
        Some(route) => (
            route.len(),
            route
                .iter()
                .enumerate()
                .filter_map(|(row, &c)| {
                    usize::try_from(c)
                        .ok()
                        .filter(|&c| c < channels)
                        .map(|c| (row, c))
                })
                .collect(),
        ),
        None => (channels, (0..channels).map(|c| (c, c)).collect()),
    }
}

#[cfg(test)]
mod routed_tests {
    /// **A route says which channel each row draws**: a swap crosses them,
    /// a channel alone is one row, a silent row and a channel the picture
    /// lacks draw nothing, and no route draws each channel in its own row.
    #[test]
    fn a_route_draws_each_row_from_its_channel() {
        use super::routed;
        assert_eq!(routed(Some(&[1, 0]), 2), (2, vec![(0, 1), (1, 0)]));
        assert_eq!(routed(Some(&[1]), 2), (1, vec![(0, 1)]));
        assert_eq!(routed(Some(&[0, -1, 5]), 2), (3, vec![(0, 0)]));
        assert_eq!(routed(Some(&[0, 0]), 1), (2, vec![(0, 0), (1, 0)]));
        assert_eq!(routed(None, 2), (2, vec![(0, 0), (1, 1)]));
    }
}

/// A placed `canvas` widget, copied out of the host tree: its viewport body, the
/// shader source (for an in-place recompile when it changed) and the param
/// vector, with the bus-mapped slots already resolved from shared memory.
pub(super) struct CanvasFrame {
    pub(super) id: i32,
    pub(super) body: Rect,
    pub(super) clip: Option<Rect>,
    pub(super) shader: String,
    pub(super) params: [f32; canvas::PARAM_COUNT],
}

/// The data-driven widgets copied out of the host tree by [`collect_widgets`],
/// grouped by kind. Each group is drawn in its own pass once the tree borrow is
/// released, so the meshes and GPU uploads never touch the host tree.
pub(crate) struct Collected {
    pub(super) timeline_items: Vec<TimelineItem>,
    pub(super) ruler_items: Vec<RulerItem>,
    pub(super) canvas_frames: Vec<CanvasFrame>,
    /// **What a scroll of each navigation group moves**: every member placed
    /// in the window with what its element said ([`Element::scrolls`]),
    /// `None` for one that could not say.
    ///
    /// [`Element::scrolls`]: crate::host::widget::Element::scrolls
    pub(super) moving: Vec<(GroupKey, Option<Scrolls>)>,
    /// **Where what a hand holds is drawn**, by element: what each one
    /// placed answered ([`Element::in_hand`]), for the ones that hold
    /// something.
    ///
    /// [`Element::in_hand`]: crate::host::widget::Element::in_hand
    pub(super) held: Vec<(i32, Vec<Rect>)>,
}

impl Collected {
    /// **Where the timelines' playheads are drawn**
    /// ([`super::draw_timeline_heads`]): each body, and what cuts it.
    pub(super) fn head_regions(&self) -> Vec<(Rect, Option<Rect>)> {
        let views = self.timeline_items.iter().filter(|i| i.axis_owned);
        let rulers = self.ruler_items.iter();
        views
            .map(|i| (i.body, i.clip))
            .chain(rulers.filter_map(|i| Some((i.body?, i.clip))))
            .collect()
    }
}

/// **How much of the window a picture is**: all of it, which the frames
/// after it keep and read, or a part of it, a rect a frame draws again over
/// the picture kept ([`super::rects`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Portion {
    Whole,
    Part,
}

/// One immutable pass over the placed widgets: the flat widgets (labels,
/// controls, panels, the patcher, the score, the piano) draw straight into
/// `mesh`; every data-driven widget is copied out of the host tree into the
/// returned [`Collected`], so the heavier meshes and the GPU uploads are built
/// after the tree borrow is released.
///
/// **A part only draws.** What the frames after a whole one read of it
/// (what a scroll of each axis moves, [`Collected::moving`], and where what
/// a hand holds is drawn, [`Collected::held`]) is asked of each element
/// for a whole picture alone: a rect's picture is copied into the one kept
/// and read for nothing else, so a part costs what it draws.
pub(super) fn collect_widgets(
    placed: &[layout::Placed<'_>],
    mesh: &mut Mesh,
    inputs: &FrameInputs,
    theme: &Theme,
    portion: Portion,
) -> Collected {
    let mut timeline_items: Vec<TimelineItem> = Vec::new();
    let mut ruler_items: Vec<RulerItem> = Vec::new();
    let mut canvas_frames: Vec<CanvasFrame> = Vec::new();
    let mut moving: Vec<(GroupKey, Option<Scrolls>)> = Vec::new();
    let mut moving_at: Vec<usize> = Vec::new();
    let mut held: Vec<(i32, Vec<Rect>)> = Vec::new();
    // a dialog is drawn on its own, its card first: what is in it stands on
    // the card
    let in_card = placed.first().is_some_and(|p| p.widget.kind.is_modal());
    for (i, p) in placed.iter().enumerate() {
        if cut_away(p) {
            continue;
        }
        // Everything a scrolled widget paints clips to its container's area...
        mesh.set_clip(p.clip);
        // ...and everything it paints carries its own opacity and corner
        // radius, set here for the whole run of triangles this widget is about
        // to contribute -- an element draws what it always drew.
        let ink = super::ink_of(p);
        mesh.set_ink(ink);
        // This widget's own size table: the host's, resolved at the scale it is
        // seen through ([`layout::Placed::metrics`]). Identical to the window's
        // outside a workspace; inside a zoomed one it carries the zoom, so a
        // box's padding, parts and text enlarge together.
        let m = &p.metrics;
        // The widget's resolved theme (a theme group's overlay, a `color`
        // accent), resolved at mutation points -- one reference per widget.
        let th = p.widget.theme.as_deref().unwrap_or(theme);
        match &p.widget.kind {
            // **A dock's ground, its dividers and its panels' bars**: what
            // stands beside its leaves, drawn before them
            WidgetKind::Dock { dock } => {
                if let Some(dock) = crate::host::dock::within::of(dock.as_ref()) {
                    let dock = dock.at_area(crate::host::dock::within::pane_rect(p.rect), *m);
                    dock.draw_ground(&mut Draw::new(mesh, m, th));
                    dock.draw_panels(&mut Draw::new(mesh, m, th));
                }
            }
            WidgetKind::Panel { group, .. } => {
                let lit = |of: fn(&crate::host::popup::Popups) -> Option<i32>| {
                    p.widget.id.is_some() && p.widget.id == inputs.popups.and_then(of)
                };
                let lit = Lit {
                    close: lit(|o| o.close_hover),
                    fold: lit(|o| o.fold_hover),
                };
                draw_group(mesh, p, group, in_card, lit, m, th)
            }
            // on a dialog's card they have no wash of their own, as a group
            // has none there
            WidgetKind::Scroll { .. } | WidgetKind::Stack { .. } if in_card => {}
            WidgetKind::Scroll { .. } | WidgetKind::Stack { .. } => mesh.rect(p.rect, th.panel),
            WidgetKind::TimeRuler { editor, .. } | WidgetKind::Pane { editor, .. } => {
                let body = match &p.widget.kind {
                    WidgetKind::Pane { label, .. } => {
                        super::super::graphics::meters::label_strip(
                            &mut Draw::new(mesh, m, th),
                            label.as_deref(),
                            p.rect,
                        );
                        let body =
                            super::timeline_body(p.rect, editor, label.is_some(), p.indent, m);
                        mesh.rect(body, th.view_field);
                        Some(body)
                    }
                    _ => None,
                };
                // a free-standing ruler's strip moves with its axis, and a
                // pane's body with the ruler under it, their labels held
                // inside the strip pinned near its ends
                let key = group_key(p.widget.id.unwrap_or(-1), editor.link);
                let moves = match body {
                    Some(body) => Rect::new(
                        body.x,
                        body.y,
                        body.w,
                        (p.rect.y + p.rect.h - body.y).max(0.0),
                    ),
                    None => ruler_strip(p.rect, layout::ruler_strip_body(p.rect, p.indent)),
                };
                if portion == Portion::Whole {
                    moving.push((
                        key,
                        Some(Scrolls {
                            body: p.clip.map_or(moves, |c| c.intersect(moves)),
                            margin: ruler_pinned(m),
                        }),
                    ));
                    moving_at.push(i);
                }
                ruler_items.push(RulerItem {
                    id: p.widget.id.unwrap_or(-1),
                    rect: if matches!(p.widget.kind, WidgetKind::Pane { .. }) {
                        let h = if editor.ruler == super::Ruler::Off {
                            0.0
                        } else {
                            crate::host::ruler::lanes::thickness(&editor.lanes(), m).min(p.rect.h)
                        };
                        Rect::new(p.rect.x, p.rect.y + p.rect.h - h, p.rect.w, h)
                    } else {
                        p.rect
                    },
                    indent: p.indent,
                    clip: p.clip,
                    ink,
                    theme: p.widget.theme.clone(),
                    editor: editor.clone(),
                    body,
                });
            }
            // A registered element draws straight into the window's one mesh
            // during this walk, with the placement's theme and size table...
            WidgetKind::Custom(el) => {
                #[cfg(test)]
                ASKED.with(|n| n.set(n.get() + 1));
                let ctx = Ctx {
                    world: &inputs.world,
                    metrics: m,
                    rect: p.rect,
                    indent: p.indent,
                    scale: p.scale,
                    clip: p.clip,
                    // The axis this element was **placed on**, when it is a
                    // member of a navigation group: the group's window, its
                    // shared selection and where its playhead stands. A leaf
                    // that draws on that axis reads it here rather than being
                    // handed a picture of it, which is what makes one element
                    // both a standalone view and a lane's content.
                    time: p.widget.id.zip(p.widget.kind.editor()).and_then(|(id, e)| {
                        let mut time = inputs.world.timelines.space_of(
                            id,
                            e.link,
                            Some(inputs.world.clocks.at(Some(id))),
                        )?;
                        if let Some((owner, index)) = p.pane(placed) {
                            time.active = crate::host::layers::child_is_active(owner, index);
                            time.rules_y = crate::host::layers::child_rules_y(owner, index);
                        }
                        time.y_ruler = layout::value_ruler_of(placed, i);
                        Some(time)
                    }),
                    focused: p.widget.id.is_some() && p.widget.id == inputs.focused,
                    hovered: p.widget.id.is_some()
                        && p.widget.id == inputs.popups.and_then(|o| o.hover),
                    clock: inputs.world.clocks.at(p.widget.id),
                    text_fit: p.text_fit,
                    covered: p.covered,
                    header: inputs.header.and_then(|h| h.given(p.widget.id)),
                };
                // Curves above a sampled body draw in the overlay pass, so
                // a texture never paints over the annotation.
                if p.pane(placed).is_none() || el.slotted().is_some() {
                    // A tool draws its verb's state as the window's owner
                    // reads it now, its words greyed when it cannot be taken.
                    let state = el
                        .tool_verb()
                        .zip(inputs.clipboard)
                        .and_then(|(name, clip)| {
                            let tree = placed.first()?.widget;
                            crate::host::actions::resolve(
                                tree,
                                inputs.focused,
                                inputs.selected,
                                name,
                                clip,
                            )
                        })
                        .or_else(|| {
                            let menu = p.widget.menu.as_deref()?;
                            crate::host::actions::chosen(placed.first()?.widget, menu)
                        });
                    let greyed;
                    let th = if state.as_ref().is_some_and(|s| !s.enabled) {
                        greyed = clausters_gui_draw::theme::Theme {
                            text: th.text_disabled,
                            ..th.clone()
                        };
                        &greyed
                    } else {
                        th
                    };
                    el.draw_action(&mut Draw::new(mesh, m, th), &ctx, state.as_ref());
                    if p.widget.has_more() {
                        controls::more_mark(&mut Draw::new(mesh, m, th), ctx.rect);
                    }
                }
                if el.overviews().is_some() {
                    draw_overview(mesh, placed, inputs, i, th);
                }
                // where what a hand holds is drawn
                if let Some(id) = p.widget.id.filter(|_| portion == Portion::Whole) {
                    let rects = el.in_hand(&ctx);
                    if !rects.is_empty() {
                        held.push((id, rects));
                    }
                }
                // what a scroll of its axis moves, for an element on one
                if let Some((id, editor)) = p
                    .widget
                    .id
                    .zip(p.widget.kind.editor())
                    .filter(|_| portion == Portion::Whole)
                {
                    // what it shows of its body: its clip cuts it, as it
                    // cuts what it draws
                    // ...and its bar stands still over what moves
                    let bar = if chrome::bars(placed, p, m).is_empty() {
                        0.0
                    } else {
                        m.scrollbar_w
                    };
                    let scrolls = el.scrolls(&ctx).map(|s| Scrolls {
                        body: p.clip.map_or(s.body, |c| c.intersect(s.body)),
                        margin: s.margin.max(bar),
                    });
                    moving.push((group_key(id, editor.link), scrolls));
                    moving_at.push(i);
                }
                // ...and, for a view the shared mesh cannot carry, what its
                // claimed slot draws this frame. The set of slots is closed and
                // is the frame's, so this match is over pipelines the window
                // already has -- never over what the element is.
                for (key, slot) in p.widget.id.into_iter().flat_map(|id| {
                    el.slotted()
                        .map(|s| s.slots(&ctx))
                        .unwrap_or_default()
                        .into_iter()
                        .map(move |(key, s)| ((id, key), s))
                }) {
                    let (id, slot_key) = key;
                    // A timeline slot is half an item: the element said where
                    // its picture goes and at what vertical window, the axis
                    // says the rest (the chrome every group member shares).
                    let mut timeline =
                        |body: Rect,
                         look: TimelineLook,
                         window: Option<View>,
                         mirrored: bool,
                         route: Option<Vec<i32>>,
                         greyed: bool,
                         gain: Option<Gain>,
                         sum: Option<Arc<SumDef>>| {
                            el.note_width(body.w);
                            if let Some(editor) = p.widget.kind.editor() {
                                let mut editor = editor.clone();
                                if let Some(pane) =
                                    p.pane(placed).and_then(|(owner, _)| owner.kind.editor())
                                {
                                    editor.counts_as(pane);
                                }
                                timeline_items.push(TimelineItem {
                                    id,
                                    key: slot_key,
                                    rect: p.rect,
                                    body,
                                    // A placed picture is cut to its container:
                                    // a box scrolled half off the stack is not
                                    // drawn over what stands beside it.
                                    clip: match window {
                                        Some(_) => {
                                            Some(p.clip.map_or(p.rect, |c| c.intersect(p.rect)))
                                        }
                                        None => p.clip,
                                    },
                                    ink,
                                    theme: p.widget.theme.clone(),
                                    look,
                                    editor,
                                    pending: el.pending_edit().cloned(),
                                    brush: p.widget.brush_in_hand(),
                                    axis_owned: p.pane(placed).is_none() && window.is_none(),
                                    written: match window {
                                        Some(_) => el.picture(slot_key).and_then(Samples::written),
                                        None => el.samples().and_then(Samples::written),
                                    },
                                    rules_y: p.pane(placed).is_none_or(|(owner, index)| {
                                        crate::host::layers::child_rules_y(owner, index)
                                    }),
                                    y_ruler: layout::value_ruler_of(placed, i),
                                    placed: window,
                                    mirrored,
                                    route,
                                    greyed,
                                    gain,
                                    sum,
                                });
                            }
                        };
                    match slot {
                        SlotFrame::Shader {
                            body,
                            source,
                            params,
                        } => canvas_frames.push(CanvasFrame {
                            id,
                            body,
                            clip: p.clip,
                            shader: source,
                            params,
                        }),
                        SlotFrame::Signal {
                            body,
                            layers,
                            axis,
                            domain,
                            y,
                            overlay,
                            lanes,
                            loudness,
                            look,
                            placed: window,
                            mirrored,
                            route,
                            greyed,
                            gain,
                            sum,
                        } => timeline(
                            body,
                            TimelineLook {
                                layers,
                                axis,
                                domain,
                                y,
                                overlay,
                                lanes,
                                loudness,
                                look,
                            },
                            window,
                            mirrored,
                            route,
                            greyed,
                            gain,
                            sum,
                        ),
                    }
                }
            }
            _ => {}
        }
        // The **focus ring**, drawn by the host over whatever the widget drew:
        // one role, one look, and no element painting its own -- the ring says
        // where the keyboard points, which is a window's answer rather than a
        // widget's. What being focused means *inside* an element (a field's
        // caret) is the element's, and reaches it as `Ctx::focused`.
        // It is the design system's: a band of the ring's role at half
        // strength around the widget, outside it, its corner the control's
        // grown by the band.
        if p.widget.id.is_some() && p.widget.id == inputs.ring {
            mesh.set_clip(p.clip);
            focus_ring(mesh, p.widget, p.rect, m, th);
        }
    }

    Collected {
        timeline_items,
        ruler_items,
        canvas_frames,
        moving: uncovered(placed, &moving, &moving_at),
        held,
    }
}

#[cfg(test)]
thread_local! {
    static ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many elements this thread's pictures asked to draw.
#[cfg(test)]
pub(crate) fn elements_asked() -> usize {
    ASKED.with(std::cell::Cell::get)
}

/// **A widget cut away whole**, which draws nothing in any pass: one
/// scrolled out of its container, or out of the strip a scroll draws
/// ([`super::scroll`]). Every pass over the placements skips it, so a strip
/// costs what reaches it.
pub(super) fn cut_away(p: &layout::Placed<'_>) -> bool {
    p.clip.is_some_and(|c| c.w <= 0.0 || c.h <= 0.0)
}

/// **Whether what is drawn over `area` reaches `clip`**, its antialiased
/// fringe included: a picture placed outside the strip a scroll draws is not
/// drawn at all.
pub(super) fn reaches(area: Rect, clip: Option<Rect>) -> bool {
    const FRINGE: f32 = 2.0;
    clip.is_none_or(|c| {
        c.w > 0.0
            && c.h > 0.0
            && area.x - FRINGE < c.x + c.w
            && c.x < area.x + area.w + FRINGE
            && area.y - FRINGE < c.y + c.h
            && c.y < area.y + area.h + FRINGE
    })
}

/// **What a scroll moves, less what other widgets stand over**: each
/// member's body cut into bands across it, a band where a widget off the
/// axis meets the body (a panel docked over it, a widget placed inside it)
/// drawn again on every scroll (an unbounded margin) rather than moved, and
/// the bands between moved. The other members of the group are not in the
/// way: they move with it.
fn uncovered(
    placed: &[layout::Placed<'_>],
    moving: &[(GroupKey, Option<Scrolls>)],
    at: &[usize],
) -> Vec<(GroupKey, Option<Scrolls>)> {
    let ancestor = |of: usize, j: usize| {
        let mut up = placed[of].parent;
        while let Some(p) = up {
            if p == j {
                return true;
            }
            up = placed[p].parent;
        }
        false
    };
    let mut out = Vec::new();
    for (k, &(key, scrolls)) in moving.iter().enumerate() {
        let Some(s) = scrolls else {
            out.push((key, None));
            continue;
        };
        // in whole pixels: a widget that shares a row with the body is over it
        let (i, body) = (at[k], s.body);
        let (top, bottom) = (body.y.floor(), (body.y + body.h).ceil());
        let mut covered: Vec<(f32, f32)> = placed
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != i && !ancestor(i, j))
            .filter(|&(j, _)| {
                !moving
                    .iter()
                    .zip(at)
                    .any(|(&(other, s), &m)| m == j && other == key && s.is_some())
            })
            .filter_map(|(_, p)| {
                let seen = p.clip.map_or(p.rect, |c| c.intersect(p.rect));
                let (y0, y1) = (seen.y.floor(), (seen.y + seen.h).ceil());
                let meets = seen.w > 0.0
                    && seen.h > 0.0
                    && seen.x < body.x + body.w
                    && body.x < seen.x + seen.w
                    && y0 < bottom
                    && top < y1;
                meets.then(|| (y0.max(top), y1.min(bottom)))
            })
            .collect();
        if covered.is_empty() {
            out.push((key, Some(s)));
            continue;
        }
        covered.sort_by(|a, b| a.0.total_cmp(&b.0));
        let band = |y0: f32, y1: f32, margin: f32| Scrolls {
            body: Rect::new(
                body.x,
                y0.max(body.y),
                body.w,
                y1.min(body.y + body.h) - y0.max(body.y),
            ),
            margin,
        };
        let mut y = top;
        for (y0, y1) in covered {
            if y0 > y {
                out.push((key, Some(band(y, y0, s.margin))));
            }
            if y1 > y {
                out.push((key, Some(band(y.max(y0), y1, f32::INFINITY))));
                y = y1;
            }
        }
        if y < bottom {
            out.push((key, Some(band(y, bottom, s.margin))));
        }
    }
    out
}

/// **The focus ring** around `widget` placed at `rect`: a band of the ring's
/// role at half strength, outside what the element says the keys point at
/// ([`Element::focus_area`](crate::host::widget::element::Element::focus_area)),
/// its corner that box's grown by the band. One drawing, for the picture
/// and for a live layer drawn over it.
pub(crate) fn focus_ring(mesh: &mut Mesh, widget: &Widget, rect: Rect, m: &Metrics, th: &Theme) {
    let (area, radius) = match &widget.kind {
        WidgetKind::Custom(el) => el.focus_area(rect, m),
        _ => None,
    }
    .unwrap_or((rect, m.radius_md));
    let w = m.focus_ring;
    let around = Rect::new(area.x - w, area.y - w, area.w + 2.0 * w, area.h + 2.0 * w);
    mesh.round_border(around, w, radius + w, with_alpha(th.focus, 0.5));
}

/// What of a group's own chrome is under the hand: a dialog's close button,
/// a section's fold mark.
#[derive(Clone, Copy)]
struct Lit {
    close: bool,
    fold: bool,
}

/// Draws a `layout`'s own picture: its ground, and what it shows of itself --
/// a title strip with the mark that says whether it is folded, and a frame.
///
/// A dialog is its card ([`draw_card`]), and a group inside one stands on
/// the card with no wash of its own: a framed one is a section, its edge
/// rounded.
fn draw_group(
    mesh: &mut Mesh,
    p: &layout::Placed<'_>,
    group: &crate::host::widget::Group,
    in_card: bool,
    lit: Lit,
    m: &Metrics,
    th: &Theme,
) {
    if group.modal {
        return draw_card(mesh, p, group, lit.close, m, th);
    }
    if in_card {
        if group.frame {
            mesh.round_border(p.rect, m.divider_w, m.radius_md, th.separator);
        }
        if group.title.is_none() {
            return;
        }
    } else if group.ground.is_some() {
        mesh.round_rect(p.rect, m.radius_md, th.panel);
    } else if !group.work {
        mesh.rect(p.rect, th.panel);
    }
    if let (Some(title), Some(strip)) = (&group.title, chrome::title_strip(p)) {
        // **A titled group's strip is a panel's bar**, described with its
        // title alone, and its fold mark when it is a section
        bar::draw(
            mesh,
            &chrome::strip_bar(group, title),
            strip,
            lit.fold.then_some(bar::Part::Fold),
            m,
            th,
        );
    }
    if group.frame && !in_card {
        match group.ground {
            Some(_) => mesh.round_border(p.rect, m.divider_w, m.radius_md, th.separator),
            None => mesh.border(p.rect, m.divider_w, th.separator),
        }
    }
}

/// **A dialog's card**, as the specification draws one: lifted off the
/// window by the large shadow, on the popover's ground with the extra large
/// corner and a faint ring; at its top, inside its inset, the title in the
/// medium weight and the description under it in the quiet text, and the
/// close button's cross at the corner, a little quieter than the text and
/// whole under the hand (`close_lit`).
fn draw_card(
    mesh: &mut Mesh,
    p: &layout::Placed<'_>,
    group: &crate::host::widget::Group,
    close_lit: bool,
    m: &Metrics,
    th: &Theme,
) {
    let rect = p.rect;
    let radius = m.radius_xl;
    Draw::new(mesh, m, th).shadow(rect, radius, clausters_gui_draw::metrics::Elevation::Lg);
    mesh.round_rect(rect, radius, th.popup);
    mesh.round_border(rect, m.divider_w, radius, with_alpha(th.text, 0.1));
    let Some(head) = chrome::head(p) else {
        return;
    };
    if let (Some(title), Some(line)) = (&group.title, head.title) {
        let end = head
            .close
            .map_or(line.x + line.w, |c| c.x.min(line.x + line.w));
        let ty = line.y + (line.h - font::height(head.title_scale)) * 0.5;
        font::text_ellipsis_in(
            mesh,
            font::Family::UiMedium,
            title,
            line.x,
            ty,
            (end - line.x).max(0.0),
            head.title_scale,
            th.text,
        );
    }
    for (text, line) in &head.lines {
        let ty = line.y + (line.h - font::height(head.line_scale)) * 0.5;
        font::text_in(
            mesh,
            font::Family::Ui,
            text,
            line.x,
            ty,
            head.line_scale,
            th.text_dim,
        );
    }
    if let Some(c) = head.close {
        let cross = crate::host::graphics::controls::icon("x", font::symbol::CLOSE).to_string();
        let scale = font::em_scale(font::Family::Ui, m.type_sm);
        // the reference's: seven tenths at rest, whole under the hand
        let ink = if close_lit {
            th.text
        } else {
            with_alpha(th.text, 0.7)
        };
        font::text_centered(mesh, &cross, c, scale, ink);
    }
}
