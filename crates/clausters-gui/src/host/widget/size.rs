//! A widget's **natural size**: how big it wants to be, per axis.
//!
//! The layout is one pass with no measurement and no constraint solver, so a
//! natural size is a **pure function of the metrics table** ([`Metrics`]) and
//! of the widget's own *presentation* props (its `text_size`, whether it
//! carries a label, whether it wraps) -- never of its **data**. A scope's
//! height must not follow its sample count and a label's width must not follow
//! its string: a size that reads the data turns a `/gui_set` into a relayout of
//! the window, which is both a visible jump and a per-message cost. A widget
//! with more content than room clips or scrolls; it does not grow.
//!
//! The split is **content vs surface**. Content whose extent the widget itself
//! knows is intrinsic: a label's line, a button's box, a toggle, a number, a
//! menu, a single-line field, a control's label strip. A surface whose extent
//! is the caller's stays elastic -- a panel, a scroll, a patch canvas, a track,
//! the heavy views, a plot, a node tree, a canvas -- and takes what the layout
//! gives it. Mixed is the ordinary case rather than the exception: a slider has
//! a natural thickness across its track and is elastic along it; a ruler strip
//! has a natural height and spans its axis.
//!
//! **What a size may read, stated once.** The line is not "never the data", it
//! is **where the value is resolved**: a prop that settles at a *mutation
//! point* -- a `/gui_def`, a `/gui_set` -- may size, exactly where the theme
//! already resolves, while a value that *streams* (a scope's samples, a meter's
//! level, a bound number's turn) never can. So a `/gui_set` of a value still
//! cannot relayout a window. The two are kept apart by which function answers:
//! [`WidgetKind::natural_size`] reads no content at all, and only
//! [`Element::hug`](super::Element::hug) -- asked of a leaf inside a container
//! that carries `hug`, and nowhere else -- reads the content props a widget
//! draws (a label's text, a menu's options). A container that hugs has *asked*
//! for its size to follow what it holds; nothing else pays for it.
//!
//! It is also a pure function of the placement's **scale** -- the zoom a widget
//! is seen through inside a `scroll` workspace, which is what its own text draws
//! at (`text_size * scale`). A natural size that ignored it would promise a box
//! for a 14-pixel line and then draw a 28-pixel one: the text spills into the
//! next row, and a control that reserves strips for its label and its read-out
//! (a knob) has nothing left for the part that matters -- its disc collapses to a
//! dot. Outside a workspace the scale is 1 and this is the identity.
//!
//! [`super::super::layout`] consumes this on a `row`/`col` main axis, in one
//! resolution order: explicit `w`/`h` -> explicit `weight` -> natural size -> a
//! share of the leftover. The cross axis keeps filling. It asks
//! [`Widget::natural_size`], not the kind's, because a **container** may be
//! sized by what it holds -- see [`Widget::hug_size`], which is still one
//! bottom-up walk over these same pure functions and not a measurement pass.
//!
//! **A wanted size has a floor, and that is the other direction.** A strip
//! shorter than what its children asked for used to place them at full size
//! anyway, so the last of them was drawn off the edge -- the container had no
//! way to ask for room back and no way to know what asking would cost. So a
//! widget answers at both ends: [`Widget::floor_size`] is the smallest it
//! still says what it is at, the layout takes the deficit out of the
//! difference in proportion to what each offered, and a widget that offers
//! nothing keeps what it asked for even though the strip still overflows.
//! What is given up is the widget's own choice and never the container's
//! guess -- a labelled control drops its **label strip** and keeps its body,
//! which is the same term the drawing stops reserving
//! (`graphics::controls::label_height`), so the two cannot disagree about how
//! much room the strip took. Still one pass and still no solver: the floor is
//! as pure over the metrics as the wanted size, and an elastic child needs no
//! floor because sharing the leftover already takes it to nothing.

use super::{Flow, Group, Layout, Length, Widget, WidgetKind};
use clausters_gui_draw::metrics::Metrics;

/// A widget's wanted extent per axis, `None` on an axis meaning elastic.
pub type Natural = (Option<f32>, Option<f32>);

pub(crate) use clausters_gui_draw::metrics::{
    body_inset, control_box, ellipsis_w, label_strip, line_box, text_box,
};

impl WidgetKind {
    /// How big this widget wants to be, per axis -- `None` meaning elastic (the
    /// layout decides). Pure over the metrics, the widget's presentation props
    /// and the placement `scale` its text draws at (1.0 outside a workspace);
    /// see the module documentation for the content/surface split.
    pub fn natural_size(&self, m: &Metrics, scale: f32) -> Natural {
        match self {
            // -- Mixed: a thickness across the control's axis, elastic along it --
            // A ruler is a strip: it spans its axis and knows its thickness.
            WidgetKind::TimeRuler { editor } => (
                None,
                Some(crate::host::ruler::lanes::thickness(&editor.lanes(), m)),
            ),

            // A section folded to its title is exactly its title strip tall,
            // and as wide as it is given.
            WidgetKind::Panel { group, .. } if group.folded() => (None, Some(group.strip_h(m))),

            // A registered element declares its own, under the same rule the
            // arms above follow: pure over the metrics, its presentation props
            // and the scale -- never over its data.
            WidgetKind::Custom(el) => el.natural(m, scale),

            // -- Surfaces: the extent is the caller's --
            _ => (None, None),
        }
    }

    /// The smallest extent this widget still says what it is at -- the floor of
    /// [`natural_size`](WidgetKind::natural_size), and the other end of the
    /// range the layout resolves a squeezed strip over.
    ///
    /// A container is a surface and floors at nothing, which is what it always
    /// answered. A **ruler** floors at its own thickness: the strip is one row
    /// of labels over a row of ticks, and there is no shorter form of it. A
    /// registered element answers for itself
    /// ([`Element::floor`](super::Element::floor)), and answering the natural
    /// size -- the default -- means "nothing to give", which is the answer that
    /// keeps today's behavior for a widget that never thought about it.
    pub fn floor_size(&self, m: &Metrics, scale: f32) -> Natural {
        match self {
            WidgetKind::TimeRuler { editor } => (
                None,
                Some(crate::host::ruler::lanes::thickness(&editor.lanes(), m)),
            ),
            WidgetKind::Panel { group, .. } if group.folded() => (None, Some(group.strip_h(m))),
            WidgetKind::Custom(el) => el.floor(m, scale),
            _ => (None, None),
        }
    }
}

impl Widget {
    /// **The tallest this widget stands in a strip taller than it**, where it
    /// is one line ([`Element::one_line`](super::Element::one_line)): its
    /// natural height, or the one it was given where that is more.
    pub fn line_h(&self, m: &Metrics, scale: f32, declared: Option<f32>) -> Option<f32> {
        match &self.kind {
            WidgetKind::Custom(el) if el.one_line() => {
                let natural = self.natural_size(m, scale).1?;
                Some(declared.map_or(natural, |h| h.max(natural)))
            }
            _ => None,
        }
    }

    /// How big this widget wants to be in the layout that places it -- what
    /// [`super::super::layout`] resolves after an explicit size and an explicit
    /// weight.
    ///
    /// It is its kind's own [`natural_size`](WidgetKind::natural_size), except
    /// for a container that carries **`hug`**: that one wants its content, so
    /// it answers the composition of what its children want
    /// ([`Widget::hug_size`]). A container is elastic without the prop, so no
    /// existing def moves.
    pub fn natural_size(&self, m: &Metrics, scale: f32) -> Natural {
        if self.hugs() {
            return self.hug_size(m, scale);
        }
        let pass = PASS.get();
        let kept = self.measured.now.get().of(pass, scale);
        if pass != 0
            && let Some(size) = kept.natural
        {
            return size;
        }
        let size = self.kind.natural_size(m, scale);
        if pass != 0 {
            self.measured.now.set(Measure {
                natural: Some(size),
                ..kept
            });
        }
        size
    }

    /// The smallest size this widget still says what it is at, in the layout
    /// that places it -- the floor of [`Widget::natural_size`], and the second
    /// half of the range [`super::super::layout`] resolves a **squeezed** strip
    /// over.
    ///
    /// The answer is normalized here so no caller has to defend against a
    /// widget's own arithmetic: an axis the widget left unanswered floors at
    /// what it wanted (nothing to give, which is what an element that never
    /// overrode the door is saying), and a floor above the wanted size is
    /// clamped down to it. So `floor_size <= natural_size` on every axis, by
    /// construction, and the difference between them is exactly what the
    /// layout may take back.
    ///
    /// A hugging container floors at the composition of its children's floors,
    /// the same bottom-up walk `hug` already makes: a hugging panel gives up
    /// what the controls inside it are willing to give up and not a pixel
    /// more.
    pub fn floor_size(&self, m: &Metrics, scale: f32) -> Natural {
        let wanted = self.natural_size(m, scale);
        let floor = if self.hugs() {
            self.fitted(m, scale, Want::Floor)
        } else {
            self.kind.floor_size(m, scale)
        };
        (settle(floor.0, wanted.0), settle(floor.1, wanted.1))
    }

    /// **The smallest size this widget is ever placed at**, per axis, in the
    /// space it is measured in -- its floor, which no container goes under
    /// and no declared size overrides.
    ///
    /// A leaf answers its own ([`Element::floor`](super::Element::floor),
    /// settled against its natural size: an axis it said nothing about floors
    /// at what it wanted there, and a surface at nothing). A **container's
    /// floor is derived from its children's**, whether it hugs or not: across
    /// its axis the largest child floor, along it the sum of them and the
    /// gaps, plus its margin on both sides and its title strip -- so a row
    /// declared shorter than its tallest control is as tall as that control,
    /// and the window's root floor is the window's own minimum
    /// ([`Host::window_min_px`](crate::host::Host::window_min_px)). A child
    /// adds what it takes along the axis it is strung on: its floor, or its
    /// declared size there when that is larger. Across the axis it fills, so
    /// it adds its floor.
    ///
    /// A `scroll` floors at nothing: what it holds is on its own plane, and
    /// scrolling is how a pane shorter than its content shows it. A dialog
    /// adds nothing to the container it hangs off, since it takes no room in
    /// its flow.
    ///
    /// `min_w`/`min_h` raise it, and nothing lowers it.
    pub fn min_size(&self, m: &Metrics, scale: f32) -> (f32, f32) {
        let pass = PASS.get();
        let kept = self.measured.now.get();
        if pass != 0
            && kept.pass == pass
            && kept.scale == scale
            && let Some(min) = kept.min
        {
            return min;
        }
        let min = self.min_size_now(m, scale);
        if pass != 0 {
            let mut kept = kept.of(pass, scale);
            kept.min = Some(min);
            self.measured.now.set(kept);
        }
        min
    }

    /// [`min_size`](Self::min_size), measured.
    fn min_size_now(&self, m: &Metrics, scale: f32) -> (f32, f32) {
        let own = match &self.kind {
            WidgetKind::Window { layout, flow, .. } => {
                compose_min(&self.flow_children(), *layout, *flow, m, scale)
            }
            WidgetKind::Panel {
                layout,
                flow,
                group,
                ..
            } => {
                let strip = group.strip_h(m);
                if group.folded() {
                    (0.0, strip)
                } else {
                    let (w, h) = compose_min(&self.flow_children(), *layout, *flow, m, scale);
                    // a dialog's header is part of what it cannot do without,
                    // as short as it stands in the widest card: its height at
                    // the card's own width is the card's ([`Widget::card_h`])
                    let head = if group.modal {
                        card_head(group, flow, card_w(group, flow, None, m, scale), m, scale)
                    } else {
                        0.0
                    };
                    (w, h + strip + head)
                }
            }
            WidgetKind::Stack { margin, .. } => {
                let pad = 2.0 * margin.map_or(m.margin, |v| v.px(m, scale)).max(0.0);
                let (w, h) = self
                    .children
                    .iter()
                    .map(|c| c.min_size(m, scale))
                    .fold((0.0f32, 0.0f32), |(aw, ah), (w, h)| (aw.max(w), ah.max(h)));
                (w + pad, h + pad)
            }
            // **A plane that scrolls one way keeps what it flows the other
            // way**, whole: nothing past that edge could be reached, so a
            // strip scrolled along x is never shorter than its row as it
            // wants to be drawn, nor a column scrolled along y narrower than
            // its widest child. **A plane given its size across keeps it**
            // instead, down to what its children cannot do without: a column
            // of palettes 204 wide lays its grids out inside that width,
            // where one as wide as its widest grid wanted stood far wider
            // than it was given. A maximum there says the same: it fills
            // what it is given up to that, and asks for no more.
            WidgetKind::Scroll {
                layout, flow, view, ..
            } if view.axis != super::Axis::Both => {
                let given = match view.axis {
                    super::Axis::X => self.place.h.or(self.place.max_h),
                    _ => self.place.w.or(self.place.max_w),
                };
                let flows = matches!(layout, Layout::Row | Layout::Col);
                let (w, h) = if given.is_some() && flows {
                    compose_min(&self.flow_children(), *layout, *flow, m, scale)
                } else {
                    let (w, h) = self.flowed_content(m, scale);
                    (w.unwrap_or(0.0), h.unwrap_or(0.0))
                };
                match view.axis {
                    super::Axis::X => (0.0, h),
                    _ => (w, 0.0),
                }
            }
            WidgetKind::Scroll { .. } => (0.0, 0.0),
            kind => {
                let wanted = kind.natural_size(m, scale);
                let floor = kind.floor_size(m, scale);
                let floor = (
                    settle(floor.0, wanted.0).unwrap_or(0.0),
                    settle(floor.1, wanted.1).unwrap_or(0.0),
                );
                // **A floor is never more than the content**: a caption
                // narrower than an ellipsis -- a tool's one symbol, a
                // segment's mark -- floors at itself.
                match kind {
                    WidgetKind::Custom(el) => {
                        let (w, h) = el.hug(m, scale);
                        (
                            w.map_or(floor.0, |w| floor.0.min(w)),
                            h.map_or(floor.1, |h| floor.1.min(h)),
                        )
                    }
                    _ => floor,
                }
            }
        };
        let declared = |v: Option<Length>| v.map_or(0.0, |v| v.px(m, scale).max(0.0));
        (
            own.0.max(declared(self.place.min_w)),
            own.1.max(declared(self.place.min_h)),
        )
    }

    /// **The size this widget is given on one axis out of `room`**: its
    /// declared size there if it has one, else `room`, kept under its
    /// maximum and never under `floor` (its [`min_size`](Self::min_size) on
    /// that axis, which the caller already has) -- the floor wins over both,
    /// so a `max_w` under it is no maximum at all.
    pub fn sized(&self, horizontal: bool, room: f32, floor: f32, m: &Metrics, scale: f32) -> f32 {
        let p = self.place;
        let (declared, max) = if horizontal {
            (p.w, p.max_w)
        } else {
            (p.h, p.max_h)
        };
        let px = |v: Length| v.px(m, scale).max(0.0);
        let size = declared.map_or(room, px);
        max.map_or(size, |max| size.min(px(max))).max(floor)
    }

    /// What this widget takes at least along an axis it is strung on, given
    /// its `floor` there: its declared size when it names one (kept under its
    /// maximum), else the floor -- never under the floor.
    fn least_along(&self, horizontal: bool, floor: f32, m: &Metrics, scale: f32) -> f32 {
        let declared = if horizontal {
            self.place.w
        } else {
            self.place.h
        };
        match declared {
            Some(_) => self.sized(horizontal, 0.0, floor, m, scale),
            None => floor,
        }
    }

    /// The children this container's flow arranges -- every one but its
    /// dialogs, which stand over the window and take no room in it, and
    /// those not `shown`, which take none at all.
    fn flow_children(&self) -> Vec<&Widget> {
        self.children
            .iter()
            .filter(|c| !c.kind.is_modal() && c.place.shown)
            .collect()
    }

    /// Whether this container carries the `hug` prop.
    fn hugs(&self) -> bool {
        matches!(
            self.kind,
            WidgetKind::Window { hug: true, .. }
                | WidgetKind::Panel { hug: true, .. }
                | WidgetKind::Stack { hug: true, .. }
                | WidgetKind::Scroll {
                    view: super::ScrollView { hug: true, .. },
                    ..
                }
        )
    }

    /// How big this widget wants to be **when it is being fitted to its
    /// content** -- the question a hugging container asks, and the one it asks
    /// its own children in turn, so `hug` on the outermost container fits the
    /// whole subtree under it rather than one level of it.
    ///
    /// Two things separate it from [`Widget::natural_size`], and both are the
    /// point of the milestone. A **container** composes here instead of being
    /// the elastic surface it is by default: a `row` sums along its axis and
    /// takes the largest across it, a `col` the other way round, a `grid`
    /// counts its cells, a `free` container reaches its children's placements,
    /// and a `stack` takes the largest of **every** page (not the shown one, so
    /// flipping a pager does not resize it). And a **leaf** may answer from the
    /// props that describe its content ([`Element::hug`](super::Element::hug))
    /// -- a label's text, a menu's options -- which its ordinary natural size may
    /// not.
    ///
    /// `None` on an axis still means elastic, and it **propagates**: a
    /// container holding one surface whose extent is the caller's (a plane, a
    /// lane, a heavy view) cannot know its own, so it hands the axis back to
    /// the layout rather than guessing at it.
    pub fn hug_size(&self, m: &Metrics, scale: f32) -> Natural {
        self.fitted(m, scale, Want::Content)
    }

    /// **What the children a `scroll` flows want, strung together**: the
    /// content of a plane that arranges its children in a row or a column,
    /// composed as a hugging container's is -- `None` on an axis a child
    /// leaves to the layout, and on both for a plane that places its children
    /// freely or arranges none. It is what lets a plane scroll a list (a
    /// column of sections taller than its pane) where its `content_h` names
    /// no number, since how long a list is depends on what is folded.
    pub(crate) fn flowed_content(&self, m: &Metrics, scale: f32) -> Natural {
        match &self.kind {
            WidgetKind::Scroll { layout, flow, .. }
                if matches!(layout, Layout::Row | Layout::Col) =>
            {
                compose(
                    &self.flow_children(),
                    *layout,
                    *flow,
                    m,
                    scale,
                    Want::Content,
                )
            }
            _ => (None, None),
        }
    }

    /// **The least the children a `scroll` flows stand in**, for the way
    /// across the flow of a strip whose content leaves it to the layout
    /// ([`Self::flowed_content`] is `None`): a strip of faders is as tall as
    /// it is given, and never under this.
    pub(crate) fn flowed_floor(&self, m: &Metrics, scale: f32) -> (f32, f32) {
        match &self.kind {
            WidgetKind::Scroll { layout, flow, .. }
                if matches!(layout, Layout::Row | Layout::Col) =>
            {
                compose_min(&self.flow_children(), *layout, *flow, m, scale)
            }
            _ => (0.0, 0.0),
        }
    }

    /// How tall the column a `scroll` flows is at width `w`, its texts
    /// wrapped to it; `None` for any other.
    pub(crate) fn column_h(&self, w: f32, m: &Metrics, scale: f32) -> Option<f32> {
        match &self.kind {
            WidgetKind::Scroll { layout, flow, .. } if *layout == Layout::Col => {
                column_for(&self.flow_children(), *layout, flow, w, 0.0, m, scale)
            }
            _ => None,
        }
    }

    /// The one walk both fitted questions take, told apart by `want`: the
    /// composition is the same arrangement arithmetic either way, and only what
    /// a **leaf** is asked differs -- what its content wants, or the floor it
    /// keeps of it.
    fn fitted(&self, m: &Metrics, scale: f32, want: Want) -> Natural {
        let pass = PASS.get();
        let kept = self.measured.now.get();
        let had = match want {
            Want::Content => kept.content,
            Want::Floor => kept.floor,
        };
        if pass != 0
            && kept.pass == pass
            && kept.scale == scale
            && let Some(size) = had
        {
            return size;
        }
        let size = self.fitted_now(m, scale, want);
        if pass != 0 {
            let mut kept = kept.of(pass, scale);
            match want {
                Want::Content => kept.content = Some(size),
                Want::Floor => kept.floor = Some(size),
            }
            self.measured.now.set(kept);
        }
        size
    }

    /// [`fitted`](Self::fitted), measured.
    fn fitted_now(&self, m: &Metrics, scale: f32, want: Want) -> Natural {
        match &self.kind {
            WidgetKind::Window { layout, flow, .. } => {
                compose(&self.flow_children(), *layout, *flow, m, scale, want)
            }
            // A group is its content under its title strip -- or, folded, the
            // strip alone, as wide as the content still is: folding a section
            // must not also narrow the column it stands in.
            WidgetKind::Panel {
                layout,
                flow,
                group,
                ..
            } => {
                let (w, h) = compose(&self.flow_children(), *layout, *flow, m, scale, want);
                if group.modal {
                    let card_w = card_w(group, flow, w, m, scale);
                    return (
                        Some(card_w),
                        h.map(|h| h + card_head(group, flow, card_w, m, scale)),
                    );
                }
                let strip = group.strip_h(m);
                if group.folded() {
                    (w, Some(strip))
                } else {
                    (w, h.map(|h| h + strip))
                }
            }
            // A stack arranges nothing: every page fills it, so its content is
            // the largest of them, inset by its own margin.
            WidgetKind::Stack { margin, .. } => {
                let pad = 2.0 * margin.map_or(m.margin, |v| v.px(m, scale)).max(0.0);
                let (w, h) = self
                    .children
                    .iter()
                    .map(|c| c.fitted(m, scale, want))
                    .fold((Some(0.0f32), Some(0.0f32)), |(aw, ah), (w, h)| {
                        (largest(aw, w), largest(ah, h))
                    });
                (w.map(|w| w + pad), h.map(|h| h + pad))
            }
            WidgetKind::Custom(el) => {
                let content = el.hug(m, scale);
                match want {
                    Want::Content => content,
                    // A leaf that declared no floor on an axis gives nothing
                    // there, so its floor is what it wanted -- settled against
                    // the *content* size, since that is what is being composed.
                    Want::Floor => {
                        let floor = el.floor(m, scale);
                        (settle(floor.0, content.0), settle(floor.1, content.1))
                    }
                }
            }
            // **A plane that scrolls along one axis takes the other from what
            // it flows**: nothing past its edge across that axis could be
            // reached, so a strip scrolled along x is as tall as its row and a
            // column scrolled along y as wide as its widest child; along the
            // axis it scrolls it stays the caller's. **Content that fills what
            // it is given is given its floor**: a strip of faders asks for the
            // least they stand at, and grows where the plane is made taller.
            WidgetKind::Scroll {
                view, layout, flow, ..
            } if view.axis != super::Axis::Both => {
                let (w, h) = self.flowed_content(m, scale);
                let least = || compose_min(&self.flow_children(), *layout, *flow, m, scale);
                let (w, h) = match view.axis {
                    super::Axis::X => (w, h.or_else(|| Some(least().1))),
                    _ => (w.or_else(|| Some(least().0)), h),
                };
                // hugging, it wants all of it there too, and keeps none
                let along = |content: Option<f32>| match want {
                    _ if !view.hug => None,
                    Want::Content => content,
                    Want::Floor => content.map(|_| 0.0),
                };
                match view.axis {
                    super::Axis::X => (along(w), h),
                    _ => (w, along(h)),
                }
            }
            // Everything else wants what it always wanted: a `scroll` is a
            // viewport onto a content area of its own (`content_w`/`content_h`
            // is where a plane's extent is named), a time container's span is
            // its axis', and a built-in leaf has no content prop to read.
            _ => match want {
                Want::Content => self.kind.natural_size(m, scale),
                Want::Floor => {
                    let wanted = self.kind.natural_size(m, scale);
                    let floor = self.kind.floor_size(m, scale);
                    (settle(floor.0, wanted.0), settle(floor.1, wanted.1))
                }
            },
        }
    }
}

/// **How wide a dialog's card is**: the width a dialog takes -- an alert
/// dialog's own, or a wide one's -- as the specification's card fills it
/// whatever it holds, or what its content wants (`content`, its inset
/// included) or its title with room for the close button, where either is
/// wider. A popover takes its own width (`popover_w`), narrower than a
/// dialog's, and has no close button. The window it stands over narrows it
/// still ([`layout`]).
///
/// [`layout`]: crate::host::layout
pub(crate) fn card_w(
    group: &Group,
    flow: &Flow,
    content: Option<f32>,
    m: &Metrics,
    scale: f32,
) -> f32 {
    let widest = if group.alert {
        m.alert_w
    } else if group.popover {
        m.popover_w
    } else if group.wide {
        m.dialog_wide_w
    } else {
        m.dialog_w
    };
    let inset = crate::host::chrome::card_inset(flow, m, scale);
    let close = if group.alert || group.popover {
        inset
    } else {
        m.dialog_close + m.button_sm_h
    };
    let titled = crate::host::chrome::title_w(group, m) + inset + close;
    content.map_or(widest, |w| w.max(titled).max(widest))
}

/// How tall a dialog's header stands in a card `card_w` wide.
fn card_head(group: &Group, flow: &Flow, card_w: f32, m: &Metrics, scale: f32) -> f32 {
    let inset = crate::host::chrome::card_inset(flow, m, scale);
    let card = clausters_gui_draw::rect::Rect::new(0.0, 0.0, card_w, 0.0);
    crate::host::chrome::head_of(group, card, inset, m).h
}

impl Widget {
    /// **How tall a dialog's card is at width `w`**: what its content wants
    /// at that width and its header, whose description wraps to it. `None`
    /// for anything but a dialog, and for a dialog whose content leaves its
    /// height to the layout.
    pub(crate) fn card_h(&self, w: f32, m: &Metrics, scale: f32) -> Option<f32> {
        if !self.kind.is_modal() {
            return None;
        }
        self.height_for(w, m, scale)
    }

    /// **How tall this widget wants to be at width `w`**: what a column
    /// fitted to its content asks once its width is known, so a wrapped
    /// label stands as tall as its lines. A leaf answers from what it holds
    /// ([`Element::height_for`](super::Element::height_for)), else from its
    /// content; a column adds up its children at its inner width, its gaps
    /// and its margin, and a dialog its header; a row takes its tallest child
    /// as that child wants to be. `None` where the height is the layout's.
    pub(crate) fn height_for(&self, w: f32, m: &Metrics, scale: f32) -> Option<f32> {
        if let Some(h) = self.place.h {
            return Some(h.px(m, scale));
        }
        match &self.kind {
            WidgetKind::Window { layout, flow, .. } => {
                column_for(&self.flow_children(), *layout, flow, w, 0.0, m, scale)
            }
            WidgetKind::Panel {
                layout,
                flow,
                group,
                ..
            } if !group.folded() => {
                let head = if group.modal {
                    card_head(group, flow, w, m, scale)
                } else {
                    group.strip_h(m)
                };
                column_for(&self.flow_children(), *layout, flow, w, head, m, scale)
            }
            WidgetKind::Scroll { view, .. } if view.hug => self.column_h(w, m, scale),
            WidgetKind::Custom(el) => el
                .height_for(w, m, scale)
                .or_else(|| self.hug_size(m, scale).1),
            _ => self.hug_size(m, scale).1,
        }
    }
}

impl Widget {
    /// **Whether this widget's height follows its width**: an element that
    /// says so (a wrapped label), or a column holding one -- what a column
    /// asks [`Widget::height_for`] of, and nothing else, so a surface keeps
    /// sharing what is left.
    pub(crate) fn follows_width(&self, m: &Metrics, scale: f32) -> bool {
        if self.place.h.is_some() || self.place.weight.is_some() {
            return false;
        }
        match &self.kind {
            WidgetKind::Custom(el) => el.height_for(1000.0, m, scale).is_some(),
            WidgetKind::Window { layout, .. } | WidgetKind::Panel { layout, .. } => {
                *layout == Layout::Col
                    && self
                        .flow_children()
                        .iter()
                        .any(|c| c.follows_width(m, scale))
            }
            WidgetKind::Scroll { layout, view, .. } => {
                view.hug
                    && *layout == Layout::Col
                    && self
                        .flow_children()
                        .iter()
                        .any(|c| c.follows_width(m, scale))
            }
            _ => false,
        }
    }
}

/// [`Widget::height_for`] of a container's `children` strung by `layout` in
/// a box `w` wide that takes `head` off its top: a column at its inner
/// width, a row by its tallest child, anything else by what it wants.
fn column_for(
    children: &[&Widget],
    layout: Layout,
    flow: &Flow,
    w: f32,
    head: f32,
    m: &Metrics,
    scale: f32,
) -> Option<f32> {
    let pad = flow
        .margin
        .map_or(flow.default_margin(m), |v| v.px(m, scale))
        .max(0.0);
    let gap = flow
        .gap
        .map_or(flow.default_gap(m), |v| v.px(m, scale))
        .max(0.0);
    let inner = (w - 2.0 * pad).max(0.0);
    let least = flow.least_row(layout, m);
    let body = match layout {
        Layout::Col => {
            let mut sum = gap * (children.len().max(1) - 1) as f32;
            for c in children {
                sum += c.height_for(inner, m, scale)?.max(least);
            }
            sum
        }
        Layout::Row => {
            let mut most = 0.0f32;
            for c in children {
                let h = c
                    .place
                    .h
                    .map(|h| h.px(m, scale))
                    .or_else(|| c.hug_size(m, scale).1)?;
                most = most.max(h);
            }
            most
        }
        _ => return None,
    };
    Some(body + 2.0 * pad + head)
}

/// **What a widget measured of itself in the layout pass running now**: a
/// container that hugs asks its whole subtree how big it is, and each child
/// container asks its own again as it is placed, so in a nest of them (a
/// mixer's strips) the same text was measured once a level. Within one pass
/// nothing a size reads can change, so each widget measures each question
/// once and answers the rest from here ([`measuring`]).
///
/// **The root of a window's tree keeps its last pass** ([`Trees`]), and the
/// next layout enters it again while nothing a size reads has changed: a
/// pointer that moves asks where everything is several times an event, and
/// each of those measured the whole window again.
///
/// [`Trees`]: crate::host::trees::Trees
#[derive(Debug, Default)]
pub struct Measured {
    now: std::cell::Cell<Measure>,
    /// The last pass over the tree this widget is the root of, for a tree
    /// whose every change is told ([`keep`](Self::keep)).
    laid: Option<Box<std::cell::Cell<Option<Laid>>>>,
}

/// A copy of a widget is changed with nobody told, so it keeps no pass.
impl Clone for Measured {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl Measured {
    /// **Keeps the passes over this root's tree** from one layout to the
    /// next: whoever changes the tree says so ([`forget`](Self::forget)).
    pub(crate) fn keep(&mut self) {
        self.laid = Some(Box::default());
    }

    /// The tree changed: its sizes are measured again.
    pub(crate) fn forget(&self) {
        if let Some(laid) = &self.laid {
            laid.set(None);
        }
    }
}

/// **A pass, and what its sizes were read from** beside the tree: the size
/// table and the faces.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Laid {
    pass: Pass,
    metrics: Metrics,
    faces: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Measure {
    /// The pass it was measured in, `0` for none.
    pass: u64,
    scale: f32,
    natural: Option<Natural>,
    content: Option<Natural>,
    floor: Option<Natural>,
    min: Option<(f32, f32)>,
}

impl Measure {
    /// It, or nothing, for pass `pass` at `scale`.
    fn of(self, pass: u64, scale: f32) -> Self {
        if self.pass == pass && self.scale == scale {
            self
        } else {
            Self {
                pass,
                scale,
                ..Self::default()
            }
        }
    }
}

thread_local! {
    /// The layout pass running now, `0` outside one.
    static PASS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// How many passes have measured.
    static PASSES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The pass the last layout ran as.
    static LAST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// What [`measured`] answers.
    #[cfg(test)]
    static MEASURED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// **`lay_out` run as one layout pass over `root`'s tree with `metrics`**:
/// within it each widget measures each of its sizes once ([`Measured`]).
/// Outside one, every question measures. Where the root keeps its passes and
/// nothing a size reads has changed since the last, it is that one again.
pub(crate) fn measuring<R>(root: &Widget, metrics: &Metrics, lay_out: impl FnOnce() -> R) -> R {
    let faces = clausters_gui_draw::font::generation();
    let laid = root.measured.laid.as_deref();
    let kept = laid
        .and_then(std::cell::Cell::get)
        .filter(|kept| kept.faces == faces && kept.metrics == *metrics);
    let pass = kept.map_or_else(
        || {
            let pass = Pass(PASSES.get() + 1);
            PASSES.set(pass.0);
            pass
        },
        |kept| kept.pass,
    );
    if let Some(laid) = laid {
        #[cfg(test)]
        if laid.get().is_none_or(|last| last.metrics != *metrics) {
            MEASURED.set(MEASURED.get() + 1);
        }
        laid.set(Some(Laid {
            pass,
            metrics: *metrics,
            faces,
        }));
    }
    LAST.set(pass.0);
    let _in = Again::enter(pass);
    lay_out()
}

/// How many layouts of a tree that keeps its passes measured it on this
/// thread for a change of the tree or of its size table: a test counts what
/// an event costs by it. A face is the process's, so one that another test
/// loads meanwhile is not counted.
#[cfg(test)]
pub(crate) fn measured() -> u64 {
    MEASURED.get()
}

/// **A layout pass, named to be entered again** ([`Again`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pass(u64);

/// The pass the last layout ran as.
pub(crate) fn last_pass() -> Pass {
    Pass(LAST.get())
}

/// The pass the last layout ran as, put back by a test that laid out beside
/// it.
#[cfg(test)]
pub(crate) fn set_last(pass: Pass) {
    LAST.set(pass.0);
}

/// **A layout pass entered again** while it lives: a frame drawn over the
/// layout it was placed in asks the sizes that layout measured (a scroll's
/// content, under its bars) and measures none of them again, since nothing
/// a size reads changes between the two ([`Measured`]).
pub(crate) struct Again(u64);

impl Again {
    pub(crate) fn enter(pass: Pass) -> Self {
        Self(PASS.replace(pass.0))
    }
}

impl Drop for Again {
    fn drop(&mut self) {
        PASS.set(self.0);
    }
}

/// Which end of a widget's range a fitting walk is asking for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Want {
    /// How big the content is -- what a `hug` fits itself to.
    Content,
    /// The smallest the content still says what it is at -- what a squeezed
    /// strip may take a widget down to.
    Floor,
}

/// One axis of a floor, settled against what the widget wanted on it: an axis
/// left unanswered floors at the wanted size (nothing to give), and a floor
/// above it is clamped down. An elastic axis keeps the floor it declared --
/// a slider takes whatever length it is given, but never less than its grip
/// and a least travel -- and is elastic all the way down where it declared
/// none.
fn settle(floor: Option<f32>, wanted: Option<f32>) -> Option<f32> {
    match (floor, wanted) {
        (Some(f), None) => Some(f.max(0.0)),
        (None, w) => w,
        (Some(f), Some(w)) => Some(f.clamp(0.0, w)),
    }
}

/// The composition of `children`'s content sizes under one arrangement -- the
/// whole of what a hugging container adds, and one bottom-up walk over
/// functions that were already pure.
fn compose(
    children: &[&Widget],
    layout: Layout,
    flow: Flow,
    m: &Metrics,
    scale: f32,
    want: Want,
) -> Natural {
    let pad = 2.0
        * flow
            .margin
            .map_or(flow.default_margin(m), |v| v.px(m, scale))
            .max(0.0);
    let gap = flow
        .gap
        .map_or(flow.default_gap(m), |v| v.px(m, scale))
        .max(0.0);
    let gaps = gap * (children.len().max(1) - 1) as f32;
    // **A size a child declares is the size it takes**, on either axis, so it
    // is what it adds to the container. Asking only for what its content
    // wants left a heavy view of `h: 160` elastic -- a spectrogram wants no
    // height of its own -- and that made the whole content elastic: a dialog
    // holding one fell back to half the window and left its last rows outside
    // the frame, where a press on them was a press behind the dialog.
    let least = flow.least_row(layout, m);
    let sizes: Vec<Natural> = children
        .iter()
        .map(|c| {
            let (w, h) = c.fitted(m, scale, want);
            (
                c.place.w.map(|v| v.px(m, scale)).or(w),
                c.place
                    .h
                    .map(|v| v.px(m, scale))
                    .or(h)
                    .map(|h| h.max(least)),
            )
        })
        .collect();
    let (w, h) = match layout {
        // Along the axis the children are strung on, the container is their
        // sum plus the gaps between them; across it, the largest of them.
        Layout::Row => (
            total(sizes.iter().map(|s| s.0)).map(|w| w + gaps),
            sizes.iter().map(|s| s.1).fold(Some(0.0), largest),
        ),
        Layout::Col => (
            sizes.iter().map(|s| s.0).fold(Some(0.0), largest),
            total(sizes.iter().map(|s| s.1)).map(|h| h + gaps),
        ),
        // Equal cells, so the grid is its widest cell times its column count.
        Layout::Grid => {
            let n = sizes.len();
            let cols = match flow.cols {
                Some(c) => (c as usize).clamp(1, n.max(1)),
                None => (n as f64).sqrt().ceil() as usize,
            };
            let rows = n.div_ceil(cols.max(1));
            let cell_w = sizes.iter().map(|s| s.0).fold(Some(0.0), largest);
            let cell_h = sizes.iter().map(|s| s.1).fold(Some(0.0), largest);
            (
                cell_w.map(|w| w * cols as f32 + gap * (cols.max(1) - 1) as f32),
                cell_h.map(|h| h * rows as f32 + gap * (rows.max(1) - 1) as f32),
            )
        }
        // Absolute placement: the container reaches as far as its children are
        // put, each one's declared position plus the size it declared or wants.
        Layout::Free => {
            let reach = |pos: fn(&Widget) -> Option<Length>,
                         size: fn(&Widget) -> Option<Length>,
                         want: fn(&Natural) -> Option<f32>| {
                children
                    .iter()
                    .zip(&sizes)
                    .map(|(c, natural)| {
                        let extent = size(c).map(|s| s.px(m, scale)).or_else(|| want(natural))?;
                        Some(pos(c).map_or(0.0, |p| p.px(m, scale)) + extent)
                    })
                    .fold(Some(0.0f32), largest)
            };
            (
                reach(|c| c.place.x, |c| c.place.w, |n| n.0),
                reach(|c| c.place.y, |c| c.place.h, |n| n.1),
            )
        }
    };
    (w.map(|w| w + pad), h.map(|h| h + pad))
}

/// The floor of a container that arranges `children` by `layout`: along the
/// axis they are strung on, what each takes at least and the gaps between
/// them; across it, the largest child floor; in a grid, its widest and its
/// tallest cell times the columns and the rows; in `free`, as far as its
/// children reach. Plus the margin on both sides -- and nothing at all for a
/// container that arranges no child.
fn compose_min(
    children: &[&Widget],
    layout: Layout,
    flow: Flow,
    m: &Metrics,
    scale: f32,
) -> (f32, f32) {
    // A container that arranges nothing reads nothing, and its margin is
    // room around children it does not have: a stack of dialog pages held
    // at `h: 0` takes no room in its flow.
    if children.is_empty() {
        return (0.0, 0.0);
    }
    let pad = 2.0
        * flow
            .margin
            .map_or(flow.default_margin(m), |v| v.px(m, scale))
            .max(0.0);
    let gap = flow
        .gap
        .map_or(flow.default_gap(m), |v| v.px(m, scale))
        .max(0.0);
    let gaps = gap * (children.len() - 1) as f32;
    let least = flow.least_row(layout, m);
    let floors: Vec<(f32, f32)> = children
        .iter()
        .map(|c| {
            let (w, h) = c.min_size(m, scale);
            (w, h.max(least))
        })
        .collect();
    let widest = floors.iter().map(|f| f.0).fold(0.0f32, f32::max);
    let tallest = floors.iter().map(|f| f.1).fold(0.0f32, f32::max);
    let along = |horizontal: bool| -> f32 {
        children
            .iter()
            .zip(&floors)
            .map(|(c, f)| c.least_along(horizontal, if horizontal { f.0 } else { f.1 }, m, scale))
            .sum::<f32>()
            + gaps
    };
    let (w, h) = match layout {
        Layout::Row => (along(true), tallest),
        Layout::Col => (widest, along(false)),
        Layout::Grid => {
            let n = children.len();
            let cols = match flow.cols {
                Some(c) => (c as usize).clamp(1, n),
                None => (n as f64).sqrt().ceil() as usize,
            };
            let rows = n.div_ceil(cols.max(1));
            (
                widest * cols as f32 + gap * (cols - 1) as f32,
                tallest * rows as f32 + gap * (rows.max(1) - 1) as f32,
            )
        }
        // A positioned child reaches from its position by what it takes; an
        // overlay (no position, no size) covers the container from its
        // origin, so it needs its floor there.
        Layout::Free => {
            let reach = |horizontal: bool| {
                children
                    .iter()
                    .zip(&floors)
                    .map(|(c, f)| {
                        let at = if horizontal { c.place.x } else { c.place.y };
                        let floor = if horizontal { f.0 } else { f.1 };
                        at.map_or(0.0, |v| v.px(m, scale))
                            + c.least_along(horizontal, floor, m, scale)
                    })
                    .fold(0.0f32, f32::max)
            };
            (reach(true), reach(false))
        }
    };
    (w + pad, h + pad)
}

/// The sum of the children's extents along one axis -- elastic as a whole the
/// moment one of them is, since a container cannot know what a surface next to
/// it will take.
fn total(mut sizes: impl Iterator<Item = Option<f32>>) -> Option<f32> {
    sizes.try_fold(0.0, |acc, s| Some(acc + s?.max(0.0)))
}

/// The larger of two extents, elastic if either is.
fn largest(acc: Option<f32>, s: Option<f32>) -> Option<f32> {
    Some(acc?.max(s?.max(0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::graphics::controls;
    use crate::host::guidef::GuiNode;
    use crate::host::widget::Widget;
    use clausters_gui_draw::font;
    use clausters_gui_draw::rect::Rect;

    fn tree(json: &str) -> Widget {
        Widget::from_node(1, &GuiNode::parse(json.as_bytes()).unwrap(), &[]).unwrap()
    }

    fn kind(json: &str) -> WidgetKind {
        tree(json).kind
    }

    /// The size a widget wants in the layout that places it, at the default
    /// density and outside any workspace.
    fn wants(json: &str) -> Natural {
        tree(json).natural_size(&Metrics::default(), 1.0)
    }

    /// The smallest size it still says what it is at, same conditions.
    fn keeps(json: &str) -> Natural {
        tree(json).floor_size(&Metrics::default(), 1.0)
    }

    /// **A pass entered again is the pass it names**, while it lives, and
    /// the pass that ran before it after: a frame drawn over a layout asks
    /// what that layout measured.
    #[test]
    fn a_pass_entered_again_is_the_one_it_names() {
        let laid = measuring(
            &tree(r#"{"type":"window"}"#),
            &Metrics::default(),
            last_pass,
        );
        assert_eq!(PASS.get(), 0, "outside a pass");
        {
            let _again = Again::enter(laid);
            assert_eq!(Pass(PASS.get()), laid);
        }
        assert_eq!(PASS.get(), 0, "left as it was");
    }

    /// **A floor is settled against what was wanted**, so no caller has to
    /// defend against a widget's own arithmetic: an unanswered axis floors at
    /// the wanted size, and elastic stays elastic.
    #[test]
    fn a_floor_never_passes_the_size_it_is_the_floor_of() {
        assert_eq!(
            settle(None, Some(30.0)),
            Some(30.0),
            "unanswered gives none"
        );
        assert_eq!(settle(Some(10.0), Some(30.0)), Some(10.0));
        assert_eq!(settle(Some(40.0), Some(30.0)), Some(30.0), "clamped down");
        assert_eq!(settle(Some(-5.0), Some(30.0)), Some(0.0), "never negative");
        assert_eq!(
            settle(Some(10.0), None),
            Some(10.0),
            "an elastic axis keeps the floor it declared"
        );
        assert_eq!(
            settle(None, None),
            None,
            "and is elastic where it declared none"
        );
    }

    /// A widget with nothing to give floors where it stands on the axis it
    /// wants a size on, which is what keeps a squeeze from touching anything
    /// that did not consent to it. On the axis it takes what it is given, a
    /// control still keeps what it reads at: a caption cut to an ellipsis, a
    /// knob's disc.
    #[test]
    fn a_widget_with_nothing_to_give_floors_at_its_natural_size() {
        for json in [
            r#"{"id":1,"type":"button","label":"go"}"#,
            r#"{"id":1,"type":"label","text":"hello"}"#,
            r#"{"id":1,"type":"knob"}"#,
            r#"{"id":1,"type":"timeruler"}"#,
            r#"{"id":1,"type":"panel"}"#,
        ] {
            assert_eq!(keeps(json).1, wants(json).1, "{json}");
        }
        let m = Metrics::default();
        // in the button's own size, an em of the type scale
        let em = font::em_scale(font::Family::Ui, m.type_sm);
        let cut = ellipsis_w(font::quantize_size(em));
        assert_eq!(
            keeps(r#"{"id":1,"type":"button","label":"go"}"#).0,
            Some(cut)
        );
        assert_eq!(
            keeps(r#"{"id":1,"type":"label","text":"hello"}"#).0,
            Some(ellipsis_w(m.text_scale))
        );
        assert!(keeps(r#"{"id":1,"type":"knob"}"#).0.unwrap() >= m.knob_d);
        assert_eq!(keeps(r#"{"id":1,"type":"panel"}"#), (None, None));
    }

    /// A labelled control gives up exactly its label strip -- the term the
    /// drawing stops reserving -- and nothing else.
    #[test]
    fn a_labelled_control_gives_up_its_label_strip() {
        let m = Metrics::default();
        for json in [
            r#"{"id":1,"type":"knob","label":"cutoff"}"#,
            r#"{"id":1,"type":"number","label":"gain"}"#,
            r#"{"id":1,"type":"slider","label":"mix"}"#,
            r#"{"id":1,"type":"choice","label":"wave","options":["a","b"]}"#,
            r#"{"id":1,"type":"text","label":"name"}"#,
        ] {
            let size = crate::host::widget::Range::parse(&Default::default())
                .text_size
                .declared();
            let strip = label_strip(true, size, &m);
            let (want, floor) = (wants(json).1.unwrap(), keeps(json).1.unwrap());
            assert!(
                (want - floor - strip).abs() < 1e-3,
                "{json}: gives {} where the strip is {strip}",
                want - floor
            );
        }
    }

    /// **A caption beside its field takes no strip over it**: the field is as
    /// tall as one with no caption, and a column told by a role is as wide as
    /// the role, where one as wide as its caption follows the text.
    #[test]
    fn a_caption_beside_its_field_adds_no_height() {
        use crate::host::graphics::controls::CaptionPlace;
        let m = Metrics::default();
        for (kind, rest) in [
            ("number", ""),
            ("choice", r#","options":["a","b"]"#),
            ("text", ""),
        ] {
            let of = |more: &str| wants(&format!(r#"{{"id":1,"type":"{kind}"{rest}{more}}}"#)).1;
            let bare = of("");
            assert_eq!(
                of(r#","label":"gain","label_w":"caption_w""#),
                bare,
                "{kind}"
            );
            assert_eq!(of(r#","label":"gain","label_w":"fit""#), bare, "{kind}");
            assert!(of(r#","label":"gain""#) > bare, "{kind}");
            assert!(of(r#","label":"gain","label_w":0"#) > bare, "{kind}");
        }
        let rect = Rect::new(10.0, 0.0, 400.0, 18.0);
        let cell = |json: &str, text: &str| {
            let props = serde_json::from_str(json).unwrap();
            CaptionPlace::of(&props).cell(rect, Some(text), m.text_scale, &m, 1.0)
        };
        let column = cell(r#"{"label_w":"caption_w"}"#, "gain");
        assert_eq!(column.x, rect.x + m.caption_w);
        assert_eq!(
            column.x + column.w,
            rect.x + rect.w,
            "the field ends where it did"
        );
        assert_eq!(
            cell("{}", "gain"),
            rect,
            "over the field, the cell is whole"
        );
        let fit = |text: &str| cell(r#"{"label_w":"fit"}"#, text).x;
        assert!(fit("a longer caption") > fit("gain"));
    }

    /// A hugging container floors at the composition of its children's floors:
    /// it gives up what the controls inside it are willing to give up, and a
    /// panel of controls that offer nothing offers nothing.
    #[test]
    fn a_hugging_container_floors_at_what_it_holds() {
        let labelled = r#"{"id":9,"type":"layout","hug":1,"flow":"col","margin":0,"gap":0,
            "children":[{"id":1,"type":"knob","label":"a"},{"id":2,"type":"knob","label":"b"}]}"#;
        let (want, floor) = (wants(labelled).1.unwrap(), keeps(labelled).1.unwrap());
        let one = wants(r#"{"id":1,"type":"knob","label":"a"}"#).1.unwrap()
            - keeps(r#"{"id":1,"type":"knob","label":"a"}"#).1.unwrap();
        assert!(
            (want - floor - 2.0 * one).abs() < 1e-3,
            "the panel offers both strips"
        );

        let bare = r#"{"id":9,"type":"layout","hug":1,"flow":"col","margin":0,"gap":0,
            "children":[{"id":1,"type":"knob"},{"id":2,"type":"knob"}]}"#;
        assert_eq!(keeps(bare), wants(bare), "nothing inside it to give");
    }

    /// The size a widget wants when a container is being fitted to it.
    fn content(json: &str) -> Natural {
        tree(json).hug_size(&Metrics::default(), 1.0)
    }

    /// A container is the elastic surface it always was until it asks not to
    /// be: this is what "no existing def moves" means, tested rather than
    /// promised.
    #[test]
    fn a_container_is_elastic_until_it_hugs() {
        let of = |hug: &str| {
            format!(
                r#"{{"type":"layout","flow":"row"{hug},"children":[{{"type":"button","label":"go"}}]}}"#
            )
        };
        assert_eq!(wants(&of("")), (None, None));
        let (w, h) = wants(&of(r#","hug":1"#));
        assert!(w.is_some() && h.is_some(), "a hugging row wants its button");
    }

    /// The composition itself: along the axis the children are strung on, the
    /// container is their sum plus the gaps; across it, the largest of them.
    #[test]
    fn a_hugging_row_sums_along_its_axis_and_takes_the_largest_across() {
        let m = Metrics::default();
        let children = r#"{"type":"button","label":"one"},{"type":"toggle","label":"two"}"#;
        let (row_w, row_h) = wants(&format!(
            r#"{{"type":"layout","flow":"row","hug":1,"children":[{children}]}}"#
        ));
        let (col_w, col_h) = wants(&format!(
            r#"{{"type":"layout","flow":"col","hug":1,"children":[{children}]}}"#
        ));

        let button = content(r#"{"type":"button","label":"one"}"#);
        let toggle = content(r#"{"type":"toggle","label":"two"}"#);
        let pad = 2.0 * m.margin;
        assert_eq!(
            row_w,
            Some(button.0.unwrap() + toggle.0.unwrap() + m.gap + pad)
        );
        assert_eq!(row_h, Some(button.1.unwrap().max(toggle.1.unwrap()) + pad));
        // A column says the same thing the other way round.
        assert_eq!(col_w, Some(button.0.unwrap().max(toggle.0.unwrap()) + pad));
        assert_eq!(
            col_h,
            Some(button.1.unwrap() + toggle.1.unwrap() + m.gap + pad)
        );
    }

    /// Elastic propagates: a container holding a surface whose extent is the
    /// caller's cannot know its own, and hands the axis back rather than
    /// guessing. A `plane` is elastic on both, a horizontal `slider` only
    /// along its track.
    #[test]
    fn a_surface_inside_a_hug_hands_the_axis_back() {
        assert_eq!(
            wants(r#"{"type":"layout","flow":"row","hug":1,"children":[{"type":"plane"}]}"#),
            (None, None)
        );
        let (w, h) =
            wants(r#"{"type":"layout","flow":"row","hug":1,"children":[{"type":"slider"}]}"#);
        assert_eq!(w, None, "the slider spans its track, so the row does too");
        assert!(h.is_some(), "and it still knows how thick it is");
    }

    /// **A plane that scrolls one way takes the other from its content**: a
    /// row scrolled along x is as tall as the row and elastic along it, a
    /// column scrolled along y as wide as its widest child; a plane free on
    /// both stays elastic on both.
    #[test]
    fn a_plane_scrolled_one_way_is_its_content_the_other() {
        let (w, h) = wants(
            r#"{"type":"layout","flow":"col","hug":1,"margin":0,"children":[{"type":"plane","flow":"row",
                "axis":"x","margin":3,"children":[{"type":"label","text":"a","w":40,"h":50}]}]}"#,
        );
        assert_eq!((w, h), (None, Some(56.0)));
        // and never shorter than its row, nor narrower than nothing along it
        let strip = tree(
            r#"{"type":"plane","flow":"row","axis":"x","margin":3,
                "children":[{"type":"label","text":"a","w":40,"h":50}]}"#,
        );
        let m = Metrics::default();
        let (w, h) = strip.min_size(&m, 1.0);
        assert_eq!(w, 0.0);
        assert!(h >= 56.0, "{h}");
        // **a column given a width keeps it**: its floor across is what its
        // children cannot do without, not what they want -- a grid of
        // buttons whose captions want more is laid out inside it
        let column = tree(
            r#"{"type":"plane","flow":"col","axis":"y","margin":0,"w":120,
                "children":[{"type":"layout","flow":"grid","cols":4,"margin":0,"hug":true,"children":[
                    {"type":"button","label":"A rather long caption"},
                    {"type":"button","label":"Another long caption"},
                    {"type":"button","label":"x"},{"type":"button","label":"y"}]}]}"#,
        );
        let (floor, _) = column.min_size(&m, 1.0);
        let (want, _) = column.children[0].natural_size(&m, 1.0);
        assert!(
            floor <= 120.0 && want.is_some_and(|w| w > 120.0),
            "{floor} {want:?}"
        );
        // and so does one given a most, which fills what it is given
        let mut most = column.clone();
        most.place.max_w = most.place.w.take();
        assert_eq!(most.min_size(&m, 1.0).0, floor);
        let (w, h) = wants(
            r#"{"type":"layout","flow":"row","hug":1,"margin":0,"children":[{"type":"plane","flow":"col",
                "axis":"y","margin":0,"children":[{"type":"label","text":"a","w":40,"h":50}]}]}"#,
        );
        assert_eq!((w, h), (Some(40.0), None));
        assert_eq!(
            wants(
                r#"{"type":"layout","flow":"row","hug":1,"margin":0,"children":[{"type":"plane","flow":"row",
                "children":[{"type":"label","text":"a","w":40,"h":50}]}]}"#
            ),
            (None, None)
        );
    }

    /// `hug` is asked of the **subtree**, not of one level: a plain panel
    /// nested in a hugging one is measured too, so a toolbar of grouped
    /// buttons needs the prop once.
    #[test]
    fn a_hug_reaches_through_a_plain_container() {
        let nested = wants(
            r#"{"type":"layout","flow":"row","hug":1,"children":[
                 {"type":"layout","flow":"row","children":[{"type":"button","label":"go"}]}]}"#,
        );
        assert!(nested.0.is_some() && nested.1.is_some());
    }

    /// A stack shows one page at a time and must not resize when it flips, so
    /// it hugs the largest of **every** page.
    #[test]
    fn a_stack_hugs_its_largest_page_and_not_the_shown_one() {
        let of = |index: i32| {
            format!(
                r#"{{"type":"layout","flow":"stack","hug":1,"index":{index},"children":[
                     {{"type":"button","label":"x"}},
                     {{"type":"button","label":"a much longer caption"}}]}}"#
            )
        };
        assert_eq!(wants(&of(0)), wants(&of(1)));
        assert_eq!(
            wants(&of(0)).0,
            wants(
                r#"{"type":"layout","flow":"stack","hug":1,"children":[
                     {"type":"button","label":"a much longer caption"}]}"#
            )
            .0
        );
    }

    /// Equal cells, so a hugged grid is its widest cell times its column count.
    #[test]
    fn a_hugging_grid_counts_its_cells() {
        let m = Metrics::default();
        let (w, h) = wants(
            r#"{"type":"layout","flow":"grid","cols":2,"hug":1,"children":[
                 {"type":"button","label":"a"},{"type":"button","label":"b"},
                 {"type":"button","label":"c"}]}"#,
        );
        let cell = content(r#"{"type":"button","label":"a"}"#);
        assert_eq!(w, Some(2.0 * cell.0.unwrap() + m.gap + 2.0 * m.margin));
        // Three children in two columns is two rows.
        assert_eq!(h, Some(2.0 * cell.1.unwrap() + m.gap + 2.0 * m.margin));
    }

    /// A `free` container reaches as far as its children are placed: each one's
    /// declared position plus the size it declared, or the size it wants.
    #[test]
    fn a_hugging_free_container_reaches_its_placements() {
        let m = Metrics::default();
        let (w, h) = wants(
            r#"{"type":"layout","flow":"free","hug":1,"children":[
                 {"type":"button","label":"a","x":10,"y":20,"w":100,"h":30},
                 {"type":"button","label":"b","x":5,"y":5}]}"#,
        );
        assert_eq!(w, Some(110.0 + 2.0 * m.margin));
        assert_eq!(h, Some(50.0 + 2.0 * m.margin));
    }

    /// The rule the milestone states out loud: a prop that settles at a
    /// mutation point may size, a **value** may not -- or a widget would resize
    /// under the gesture writing it. A menu is the case that has both.
    #[test]
    fn a_prop_may_size_a_hug_and_a_value_may_not() {
        let hug = |json: &str| {
            wants(&format!(
                r#"{{"type":"layout","flow":"row","hug":1,"children":[{json}]}}"#
            ))
            .0
        };

        // The options are a prop: a longer one makes the menu wider.
        let short = hug(r#"{"type":"choice","options":["a"]}"#);
        let long = hug(r#"{"type":"choice","options":["a much longer option"]}"#);
        assert!(long > short, "{long:?} > {short:?}");
        // The choice among them is a value: picking one changes nothing.
        assert_eq!(
            hug(r#"{"type":"choice","options":["a","bbbbbbbbbb"],"index":0}"#),
            hug(r#"{"type":"choice","options":["a","bbbbbbbbbb"],"index":1}"#)
        );
        // And neither does what a field holds, or what a number reads.
        assert_eq!(
            hug(r#"{"type":"text","value":"x"}"#),
            hug(r#"{"type":"text","value":"a much longer string"}"#)
        );
        assert_eq!(
            hug(r#"{"type":"number","value":1}"#),
            hug(r#"{"type":"number","value":123456789}"#)
        );
    }

    /// A hugged control is fitted to **its whole composition**, not to the one
    /// part that suggested a number: a knob is a label strip over a disc over a
    /// value read-out, one element drawing three things into one cell, and a
    /// width that fitted the disc alone ellipsized the name and clipped the
    /// number -- parts of the widget cut to fit the widget. Found by eye on
    /// `gui_standalone`, which is why the assertion is over the *drawing's* own
    /// available widths and not over the terms of the sum.
    #[test]
    fn a_hugged_control_fits_every_part_it_draws() {
        use clausters_gui_draw::font;
        for scale in [1.0f32, 1.5, 2.0] {
            let m = Metrics::default().resolved(scale);
            let json = r#"{"type":"knob","label":"freq","min":80.0,"max":400.0,"value":160.0}"#;
            let el = tree(json);
            let (w, _) = el.hug_size(&m, scale);
            let w = w.expect("a hugged knob knows its width");
            let size = font::DEFAULT_SIZE * scale;
            // The label strip draws at `x + pad` with the rest of the cell.
            assert!(
                w - 2.0 * m.pad >= font::width("freq", size),
                "at {scale} the label is cut: {w}"
            );
            // The read-out is right-aligned inside the body, one pad in.
            assert!(
                w - 3.0 * m.pad >= font::width("400", size),
                "at {scale} the read-out is cut: {w}"
            );
            // And the disc still gets its whole diameter.
            assert!(w - 2.0 * m.pad >= m.knob_d, "at {scale} the disc shrank");
        }
    }

    /// The bounds are props and the value is not: a control fitted to its
    /// content keeps one width while it is turned, which is the same rule the
    /// menu states and the one that keeps a hug from resizing under the hand.
    #[test]
    fn a_read_out_is_measured_from_the_range_and_not_from_the_value() {
        let m = Metrics::default();
        let of = |v: f32| {
            tree(&format!(
                r#"{{"type":"knob","min":0.0,"max":20000.0,"value":{v}}}"#
            ))
            .hug_size(&m, 1.0)
            .0
        };
        assert_eq!(of(0.0), of(19999.5));
        // ...and it is wide enough for the widest number it can reach.
        assert!(
            of(0.0).unwrap()
                > tree(r#"{"type":"knob","min":0.0,"max":1.0}"#)
                    .hug_size(&m, 1.0)
                    .0
                    .unwrap()
        );
    }

    /// A widget's own natural size never reads its content, hug or no hug: the
    /// two questions are separate functions, and only the hugging container
    /// asks the second one.
    #[test]
    fn the_ordinary_pass_still_reads_nothing() {
        let m = Metrics::default();
        let short = kind(r#"{"type":"button","label":"a"}"#).natural_size(&m, 1.0);
        let long =
            kind(r#"{"type":"button","label":"a much longer caption"}"#).natural_size(&m, 1.0);
        assert_eq!(short, long);
        assert_eq!(short.0, None, "and it spans its axis, as it always did");
    }

    #[test]
    fn a_surface_is_elastic_on_both_axes() {
        let m = Metrics::default();
        for json in [
            r#"{"type":"layout"}"#,
            r#"{"type":"plane"}"#,
            r#"{"type":"signal","view":"trace","data":[]}"#,
            r#"{"type":"signal","navigable":0,"data":[]}"#,
            r#"{"type":"nodes"}"#,
            r#"{"type":"plane"}"#,
        ] {
            assert_eq!(kind(json).natural_size(&m, 1.0), (None, None), "{json}");
        }
    }

    /// The regression a natural size made visible: a slider's read-out used to
    /// be drawn at the bottom-right of its whole body, which was fine while the
    /// body was as tall as the window and put the number **on the groove** once
    /// the body was only as tall as the control asked for. The reservation is
    /// now one thing, shared by the drawing, the hit math and this size.
    #[test]
    fn a_slider_keeps_its_groove_and_its_number_apart() {
        let m = Metrics::default();
        let size = clausters_gui_draw::font::DEFAULT_SIZE;
        for (json, labelled) in [
            (r#"{"type":"slider","label":"amp"}"#, true),
            (r#"{"type":"slider"}"#, false),
        ] {
            let k = kind(json);
            let h = k
                .natural_size(&m, 1.0)
                .1
                .expect("a horizontal slider knows it");
            let cell = Rect::new(0.0, 0.0, 200.0, h);
            let body = controls::body_rect_at(cell, labelled, size, &m);
            let track = controls::slider_track(cell, labelled, true, size, &m);
            assert!(
                track.h >= m.handle_grip - 1e-3,
                "{json}: the groove lost its grip: {} < {}",
                track.h,
                m.handle_grip
            );
            assert!(
                (track.y + track.h + controls::readout_h(size, &m) - (body.y + body.h)).abs()
                    < 1e-3,
                "{json}: the read-out strip is not the rest of the body"
            );
        }
    }

    /// A widget seen through a workspace's zoom draws its text at
    /// `text_size * scale`, so its natural box has to be measured there too. The
    /// failure this pins is not subtle: a knob whose strips were measured at 1.0
    /// and drawn at 2.0 had nothing left for its disc, which collapsed to a dot.
    #[test]
    fn a_natural_size_is_measured_at_the_scale_its_text_draws_at() {
        let size = clausters_gui_draw::font::DEFAULT_SIZE;
        for scale in [1.0, 2.0, 4.0] {
            // the table of a placement at that scale, as the layout gives it
            let m = Metrics::default().resolved(scale);
            let drawn = size * scale;
            let label = kind(r#"{"type":"label","text":"a"}"#)
                .natural_size(&m, scale)
                .1
                .unwrap();
            assert!(
                label >= clausters_gui_draw::font::height(drawn),
                "at {scale} a label's box is smaller than its own line"
            );

            let cell = Rect::new(
                0.0,
                0.0,
                400.0,
                kind(r#"{"type":"knob","label":"amount"}"#)
                    .natural_size(&m, scale)
                    .1
                    .unwrap(),
            );
            // What the knob's drawing does with that height: its body, minus the
            // strip it reserves for the read-out, must still be the disc.
            let body = controls::body_rect_at(cell, true, drawn, &m);
            let disc = body.h - controls::readout_h(drawn, &m);
            assert!(
                (disc - m.knob_d).abs() < 1e-3,
                "at {scale} the disc got {disc} of the {} it asked for",
                m.knob_d
            );
        }
    }

    #[test]
    fn content_widgets_know_their_height_and_not_their_width() {
        let m = Metrics::default();
        for json in [
            r#"{"type":"label","text":"hello"}"#,
            r#"{"type":"button","label":"go"}"#,
            r#"{"type":"toggle"}"#,
            r#"{"type":"number"}"#,
            r#"{"type":"choice","options":["a","b"]}"#,
            r#"{"type":"text","value":"x"}"#,
        ] {
            let (w, h) = kind(json).natural_size(&m, 1.0);
            assert_eq!(w, None, "{json} spans its axis");
            let h = h.unwrap_or_else(|| panic!("{json} knows its height"));
            assert!(h >= m.control_h, "{json} fits a line of control: {h}");
        }
    }

    #[test]
    fn a_natural_size_never_reads_the_data() {
        // The same widget with a longer string, more options, more samples: the
        // size is the same, so a `/gui_set` never relayouts the window.
        let m = Metrics::default();
        let short = kind(r#"{"type":"label","text":"a"}"#).natural_size(&m, 1.0);
        let long = kind(r#"{"type":"label","text":"a much longer caption"}"#).natural_size(&m, 1.0);
        assert_eq!(short, long);
        let one = kind(r#"{"type":"choice","options":["a"]}"#).natural_size(&m, 1.0);
        let many = kind(r#"{"type":"choice","options":["a","b","c","d"]}"#).natural_size(&m, 1.0);
        assert_eq!(one, many);
    }

    #[test]
    fn a_wrapped_label_and_a_multiline_field_stay_elastic() {
        let m = Metrics::default();
        assert_eq!(
            kind(r#"{"type":"label","text":"a b c","wrap":1}"#).natural_size(&m, 1.0),
            (None, None)
        );
        assert_eq!(
            kind(r#"{"type":"text","value":"a","multiline":1}"#).natural_size(&m, 1.0),
            (None, None)
        );
    }

    #[test]
    fn a_label_strip_makes_a_control_taller() {
        let m = Metrics::default();
        let bare = kind(r#"{"type":"number"}"#)
            .natural_size(&m, 1.0)
            .1
            .unwrap();
        let titled = kind(r#"{"type":"number","label":"cutoff"}"#)
            .natural_size(&m, 1.0)
            .1
            .unwrap();
        assert!(
            titled > bare,
            "the label strip is reserved: {titled} > {bare}"
        );
        // The pad rides above the line and the descent below it, so the strip
        // clears a `y` by the same distance it clears a `T`.
        let strip = font::height(font::DEFAULT_SIZE) + font::descent(font::DEFAULT_SIZE) + m.pad;
        assert!((titled - bare - strip).abs() < 1e-3, "{titled} - {bare}");
    }

    #[test]
    fn a_bigger_text_size_makes_a_control_taller() {
        let m = Metrics::default();
        let small = kind(r#"{"type":"button","label":"go"}"#)
            .natural_size(&m, 1.0)
            .1
            .unwrap();
        let big = kind(r#"{"type":"button","label":"go","text_size":8}"#)
            .natural_size(&m, 1.0)
            .1
            .unwrap();
        assert!(big > small);
    }

    #[test]
    fn a_slider_is_thick_across_its_axis_and_elastic_along_it() {
        let m = Metrics::default();
        let (w, h) = kind(r#"{"type":"slider"}"#).natural_size(&m, 1.0);
        assert_eq!(w, None, "a horizontal slider spans its track");
        assert!(h.unwrap() >= m.handle_grip);
        let (w, h) = kind(r#"{"type":"slider","vertical":1}"#).natural_size(&m, 1.0);
        assert!(w.unwrap() >= m.handle_grip);
        assert_eq!(h, None, "a vertical slider spans its track");
    }

    #[test]
    fn a_knob_is_as_tall_as_its_disc_and_spreads_across() {
        let m = Metrics::default();
        let (w, h) = kind(r#"{"type":"knob"}"#).natural_size(&m, 1.0);
        assert_eq!(w, None, "a row of knobs still spreads");
        assert!(h.unwrap() > m.knob_d, "the disc plus its read-out");
    }

    #[test]
    fn a_ruler_strip_is_as_thick_as_the_role() {
        let m = Metrics::default();
        assert_eq!(
            kind(r#"{"type":"field","h":20.0}"#).natural_size(&m, 1.0),
            (None, Some(m.ruler_h))
        );
    }

    #[test]
    fn density_scales_every_natural_size() {
        let compact = Metrics::generated(0.75);
        let comfortable = Metrics::generated(1.5);
        for json in [
            r#"{"type":"label","text":"a"}"#,
            r#"{"type":"button","label":"go"}"#,
            r#"{"type":"knob","label":"amp"}"#,
            r#"{"type":"slider"}"#,
        ] {
            let a = kind(json).natural_size(&compact, 1.0);
            let b = kind(json).natural_size(&comfortable, 1.0);
            assert!(
                b.1.unwrap() > a.1.unwrap(),
                "{json} follows the density: {a:?} {b:?}"
            );
        }
    }

    /// **A band whose content fills it asks for that content's floor**, so a
    /// strip that grows with its panel still opens tall enough to use.
    #[test]
    fn a_band_of_elastic_content_wants_its_floor() {
        let (_, h) = tree(
            r#"{"type":"plane","flow":"row","axis":"x","margin":0,"children":[
                {"type":"layout","flow":"col","margin":0,"gap":0,"children":[
                    {"type":"layout","flow":"row","margin":0,"weight":1,"min_h":150,
                     "children":[{"type":"slider","vertical":1}]}]}]}"#,
        )
        .hug_size(&Metrics::default(), 1.0);
        assert_eq!(h, Some(150.0));
    }
}
