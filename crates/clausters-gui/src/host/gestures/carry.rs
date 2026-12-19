//! **A carry**: what a drag takes from one element to another, or to
//! another place of the same one ([`Carry`]).
//!
//! An element starts it from its own drag ([`Events::and_carry`]); from
//! then on the machine holds it. At every step it finds the element under
//! the pointer and asks whether it takes the carry there
//! ([`Element::carry_over`]), shows the carry's proxy beside the pointer on
//! the popup layer, and on the release hands it to the element that took it
//! ([`Element::carry_dropped`]), which says to its own owner what the drop
//! means. Where the element under the pointer takes nothing, the innermost
//! widget there that declares the carry in its `takes` is the target, marked
//! by the host and reported as `"dropped" kind items null`
//! ([`crate::host::widget::takes`]). Escape, or a release over nothing that
//! takes it, ends it with nothing done.
//!
//! **A carry from outside** the host's windows -- files dragged in from the
//! desktop's file manager, or into a page from the browser -- has no press:
//! the front starts it where it enters ([`Gestures::carry_in`]), moves it
//! and lets it go ([`Gestures::carry_in_to`]), and ends it when it leaves
//! ([`Gestures::carry_off`]). It is offered to the elements exactly as one
//! from inside is; only what follows the pointer is the platform's.
//!
//! The pointer may be over another window than the one that holds the
//! press: a pane of the dock holds the press wherever the pointer goes, and
//! the element under it is in another pane. The front says so before each
//! step ([`Gestures::aim`]), and the target is asked in that pane's own
//! context and pixels.
//!
//! [`Events::and_carry`]: crate::host::widget::element::Events::and_carry
//! [`Element::carry_over`]: crate::host::widget::Element::carry_over
//! [`Element::carry_dropped`]: crate::host::widget::Element::carry_dropped

use super::super::Host;
use super::super::interact;
use super::super::pointer::Pointer;
use super::super::popup::Carried;
use super::super::widget::WidgetKind;
use super::super::widget::element::{Carry, Events};
use super::under::Under;
use super::{Drag, GestureCtx, GestureEffect, Gestures, element};
use clausters_gui_draw::rect::Rect;

/// **The element that takes a carry where the pointer is**: in which window,
/// and where.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Over {
    pub def_id: i32,
    pub at: element::At,
    /// Taken by what the widget declares ([`crate::host::widget::takes`])
    /// rather than by its element's own answer: the host marks it.
    pub declared: bool,
    /// Over the tabs of the panel showing the window, at this gap: the
    /// window's root takes it, and the dock marks the gap.
    pub tab: Option<usize>,
}

impl Over {
    /// Whether two are the same place-taker: the same widget, taking the
    /// same way, at the same gap.
    fn same(&self, other: &Over) -> bool {
        (self.def_id, self.at.id, self.declared, self.tab)
            == (other.def_id, other.at.id, other.declared, other.tab)
    }
}

impl Gestures {
    /// **Whether a drag carries something** now: the front then says where
    /// it is aimed before each step ([`Self::aim`]).
    pub fn carrying(&self) -> bool {
        matches!(self.drag, Some(Drag::Carry { .. }))
    }

    /// **Aims the next step of a carry** at another window: its context and
    /// the pointer in its pixels. `None`, the default, aims it at the window
    /// holding the press, at the pointer the step is given.
    pub fn aim(&mut self, aim: Option<(GestureCtx, (f64, f64))>) {
        self.aim = aim;
    }

    /// **Says the carry is over the tabs** of the panel showing the window
    /// it is aimed at, at gap `tab` among them, or over none (`None`). The
    /// front says it with every step: a window whose `takes` accepts the
    /// carry is the target there, and its drop is reported with the gap.
    pub fn aim_tab(&mut self, tab: Option<usize>) {
        self.tab = tab;
    }

    /// **A held element's drag asked for a carry**: the element's hold ends
    /// as an abandoned press's does -- it hears the button come up off it --
    /// and the machine carries `carry` from here, its first step taken at
    /// once.
    pub(super) fn start_carry(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        from: element::At,
        mut carry: Carry,
        (cx, cy): (f64, f64),
        out: &mut Vec<GestureEffect>,
    ) {
        if let Some(events) = element::with(host, ctx, from, |el, input| {
            el.release((cx, cy), false, input)
        }) {
            element::report(host, out, ctx, from.id, events);
        }
        super::effects::let_go(host, out, ctx.def_id, from.id);
        self.click = None;
        self.range_click = None;
        carry.from = from.id;
        self.drag = Some(Drag::Carry {
            carry,
            over: None,
            outside: false,
        });
        self.carry_step(host, ctx, (cx, cy), false, out);
    }

    /// **A carry from outside enters** at `(cx, cy)`: carried from here as
    /// one from an element is, with no element it came from. Nothing when
    /// the hand already holds a drag of its own.
    pub fn carry_in(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        carry: Carry,
        (cx, cy): (f64, f64),
    ) -> Vec<GestureEffect> {
        let mut out = Vec::new();
        if self.drag.is_some() {
            return out;
        }
        self.drag = Some(Drag::Carry {
            carry,
            over: None,
            outside: true,
        });
        self.carry_step(host, ctx, (cx, cy), false, &mut out);
        out
    }

    /// **The carry from outside moved to `(cx, cy)`**, or was let go there
    /// (`drop`).
    pub fn carry_in_to(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        (cx, cy): (f64, f64),
        drop: bool,
    ) -> Vec<GestureEffect> {
        let mut out = Vec::new();
        if matches!(self.drag, Some(Drag::Carry { outside: true, .. })) {
            self.carry_step(host, ctx, (cx, cy), drop, &mut out);
        }
        out
    }

    /// **Whether an element takes what is carried** where the pointer is
    /// now: what a platform is told, so it shows a drop is possible there.
    pub fn carry_taken(&self) -> bool {
        matches!(self.drag, Some(Drag::Carry { over: Some(_), .. }))
    }

    /// **One step of a carry**, or its drop: the element under the pointer
    /// asked whether it takes it, the one it left told, the proxy moved with
    /// the pointer. A drop hands it to the element that takes it, and ends
    /// the carry.
    pub(super) fn carry_step(
        &mut self,
        host: &mut Host,
        ctx: &GestureCtx,
        (cx, cy): (f64, f64),
        drop: bool,
        out: &mut Vec<GestureEffect>,
    ) {
        let Some(Drag::Carry {
            carry,
            over,
            outside,
        }) = self.drag.take()
        else {
            return;
        };
        let aim = self.aim.take();
        let (tctx, (tx, ty)) = match &aim {
            Some((tctx, point)) => (tctx, *point),
            None => (ctx, (cx, cy)),
        };
        let tab = self.tab;
        let under = match self.under(host, tctx, tx, ty) {
            Under::Tree(hit) if tab.is_none() => Some(Over {
                def_id: tctx.def_id,
                at: element::At::widget(hit.id, hit.rect, hit.scale, hit.indent),
                declared: false,
                tab: None,
            }),
            _ => None,
        };
        // **the element under answers first**, with a place of its own
        let answered = under.filter(|u| {
            element::with(host, tctx, u.at, |el, input| {
                el.carry_over(&carry, (tx, ty), input)
            })
            .unwrap_or(false)
        });
        // ...and else the innermost widget that declares it takes it; over
        // the tabs, the window itself
        let taken = answered.or_else(|| match tab {
            Some(gap) => tab_taker(host, tctx.def_id, &carry).map(|id| Over {
                def_id: tctx.def_id,
                at: element::At::widget(id, Rect::new(0.0, 0.0, 0.0, 0.0), 1.0, 0.0),
                declared: true,
                tab: Some(gap),
            }),
            None => interact::taker(host, tctx.def_id, tctx.fb_w, tctx.fb_h, (tx, ty), &carry).map(
                |(id, rect, scale)| Over {
                    def_id: tctx.def_id,
                    at: element::At::widget(id, rect, scale, 0.0),
                    declared: true,
                    tab: None,
                },
            ),
        });
        // the one it left lets go of the place it showed
        if let Some(was) = over
            && taken.is_none_or(|t| !t.same(&was))
        {
            gone(host, was, out);
        }
        if answered.is_none()
            && let Some(u) = under
        {
            // asked and refused: it shows no place
            gone(host, u, out);
        }
        if let Some(t) = taken {
            match t.tab {
                Some(gap) => out.push(GestureEffect::TabGap(Some((t.def_id, gap)))),
                None if t.declared => host.set_taking(t.def_id, Some(t.at.id)),
                None => {}
            }
            out.push(GestureEffect::Redraw(t.def_id));
        }
        if drop {
            if let Some(u) = taken {
                let events = if u.declared {
                    let place = u.tab.map_or(
                        serde_json::Value::Null,
                        |gap| serde_json::json!({"tab": gap}),
                    );
                    Events::dropped(&carry, place)
                } else {
                    element::with(host, tctx, u.at, |el, input| {
                        el.carry_dropped(&carry, (tx, ty), input)
                    })
                    .unwrap_or_else(Events::none)
                };
                element::report(host, out, tctx, u.at.id, events);
                gone(host, u, out);
            }
            host.set_carried(ctx.def_id, None);
            self.tab = None;
            out.push(GestureEffect::Redraw(ctx.def_id));
            return;
        }
        // from outside, the platform shows what follows the pointer
        if !outside {
            self.pointer = if taken.is_some() {
                Pointer::Grabbing
            } else {
                Pointer::NoDrop
            };
            host.set_carried(
                ctx.def_id,
                Some(Carried {
                    proxy: carry.proxy.clone(),
                    at: (cx as f32, cy as f32),
                }),
            );
            out.push(GestureEffect::Redraw(ctx.def_id));
        }
        self.drag = Some(Drag::Carry {
            carry,
            over: taken,
            outside,
        });
    }

    /// **The carry ends with nothing done**: Escape while the button is
    /// still down, or a carry from outside that left. The element that
    /// showed a place lets go of it.
    pub fn carry_off(&mut self, host: &mut Host, ctx: &GestureCtx) -> Vec<GestureEffect> {
        let mut out = Vec::new();
        if let Some(Drag::Carry { over, .. }) = self.drag.take() {
            if let Some(was) = over {
                gone(host, was, &mut out);
            }
            host.set_carried(ctx.def_id, None);
            self.tab = None;
            self.pointer = Pointer::Default;
            out.push(GestureEffect::Redraw(ctx.def_id));
        }
        out
    }
}

/// **The root of window `def_id`, where its `takes` accepts `carry`**:
/// what takes a carry over the tabs of the panel showing it.
fn tab_taker(host: &Host, def_id: i32, carry: &Carry) -> Option<i32> {
    let root = host.window_def(def_id)?;
    crate::host::widget::takes::any(&root.takes, carry).then(|| root.id.unwrap_or(def_id))
}

/// **Tells the element `over` addresses that the carry left it**, or takes
/// the host's mark off a widget that declared it, and draws its window
/// again.
fn gone(host: &mut Host, over: Over, out: &mut Vec<GestureEffect>) {
    if over.tab.is_some() {
        out.push(GestureEffect::TabGap(None));
        return;
    }
    if over.declared {
        host.set_taking(over.def_id, None);
        out.push(GestureEffect::Redraw(over.def_id));
        return;
    }
    let Some(widget) = host
        .window_def_mut(over.def_id)
        .and_then(|tree| tree.find_mut(over.at.id))
    else {
        return;
    };
    let kind = match over.at.layer {
        Some(layer) => widget.layer_body_mut(layer),
        None => Some(&mut widget.kind),
    };
    if let Some(WidgetKind::Custom(el)) = kind {
        el.carry_gone();
    }
    out.push(GestureEffect::Redraw(over.def_id));
}
