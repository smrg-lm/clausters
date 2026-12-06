//! **A carry from outside the host's windows**: files dragged in from the
//! desktop's file manager onto a window, or from the browser's onto a page.
//!
//! The platform says four things of it, each in its own terms: what it
//! carries ([`Outsider::outside_items`]; natively the paths, which arrive
//! after the drag entered), where it is ([`Outsider::outside_at`]), that it
//! was let go ([`Outsider::outside_dropped`]) and that it left
//! ([`Outsider::outside_left`]). This is where those become the one carry
//! the gesture machine moves ([`Gestures::carry_in`]): held by the hand of
//! the window under the pointer, and handed to the next window's hand when
//! the pointer crosses into it -- a pane of the dock is a window here, as it
//! is for the pointer. What a target does with it is what it does with a
//! carry from one of its own elements.
//!
//! [`Gestures::carry_in`]: crate::host::gestures::Gestures::carry_in

use super::Front;
use crate::host::widget::element::{Carry, Proxy};

/// What a carry from outside is called by, as its kind: files of the
/// platform's filesystem, paths the items.
pub(crate) const FILES: &str = "files";

/// **A carry from outside, as far as the platform has said.**
#[derive(Debug, Default)]
pub(crate) struct Outside {
    /// What is carried, once the platform said.
    carry: Option<Carry>,
    /// The window under the pointer and the point in its pixels, and the
    /// gap among the tabs of the panel showing it when it is over them.
    at: Option<(i32, (f64, f64), Option<usize>)>,
    /// The window whose hand holds the carry.
    holder: Option<i32>,
    /// Let go before the platform said what it carried: dropped when it
    /// does.
    dropping: bool,
}

impl Outside {
    /// Whether the platform has said what is carried.
    pub(crate) fn knows(&self) -> bool {
        self.carry.is_some()
    }
}

/// **The carry of `paths`** brought in from outside: files. The platform
/// draws what follows the pointer, so its proxy is only named.
pub(crate) fn files(paths: Vec<String>) -> Carry {
    let proxy = Proxy {
        icon: None,
        label: paths
            .first()
            .map(|p| crate::host::files::name(p).to_string())
            .unwrap_or_default(),
        count: paths.len(),
    };
    Carry::new(FILES, serde_json::json!(paths), proxy)
}

/// The front's half of a carry from outside, written once over [`Front`].
pub(crate) trait Outsider: Front {
    /// **Something is dragged in**: whatever an earlier one left is let go.
    fn outside_entered(&mut self) {
        self.outside_left();
    }

    /// **The platform said what is carried**, or said it again more
    /// exactly (a page knows a file's type during the drag and its name only
    /// once it is let go): the carry from here on, offered again where it
    /// is, and the drop it waited for if it was let go already. Answers
    /// whether an element where it is takes it.
    fn outside_items(&mut self, carry: Carry) -> bool {
        if let Some(def) = self.outside().holder.take() {
            self.outside_off(def);
        }
        self.outside().carry = Some(carry);
        let dropping = std::mem::take(&mut self.outside().dropping);
        let taken = self.outside_step(dropping);
        if dropping {
            *self.outside() = Outside::default();
        }
        taken
    }

    /// **The pointer is over window `def`** at `(x, y)`, as the platform
    /// reports it -- over the tabs of the panel showing it, at a gap among
    /// them, when it says one ([`Dock::carried_at`]) -- or over none of the
    /// host's windows (`None`). Answers whether an element there takes what
    /// is carried.
    ///
    /// [`Dock::carried_at`]: crate::host::dock::Dock::carried_at
    fn outside_at(&mut self, at: Option<(i32, (f64, f64), Option<usize>)>) -> bool {
        let at = at.map(|(def, (x, y), tab)| (def, self.place(def, x, y), tab));
        self.outside().at = at;
        self.outside_step(false)
    }

    /// **It was let go** where the pointer was last.
    fn outside_dropped(&mut self) {
        if self.outside().carry.is_none() {
            self.outside().dropping = true;
            return;
        }
        self.outside_step(true);
        *self.outside() = Outside::default();
    }

    /// **It left**, or was given up: the window that held it lets go.
    fn outside_left(&mut self) {
        let was = std::mem::take(self.outside());
        if let Some(def) = was.holder {
            self.outside_off(def);
        }
    }

    /// The hand of window `def` lets go of what it carries from outside.
    fn outside_off(&mut self, def: i32) {
        let Some(ctx) = self.window_ctx(def) else {
            return;
        };
        let Some((hand, host)) = self.hand_and_host(def) else {
            return;
        };
        if hand.gestures.carrying() {
            let effects = hand.gestures.carry_off(host, &ctx);
            self.apply_gesture_effects(effects);
        }
    }

    /// **One step of the carry**: handed to the window under the pointer
    /// when it is another than the one holding it, moved, or let go
    /// (`drop`). Answers whether an element takes it there.
    fn outside_step(&mut self, drop: bool) -> bool {
        let Some(carry) = self.outside().carry.clone() else {
            return false;
        };
        let at = self.outside().at;
        let holder = self.outside().holder;
        if holder.is_some() && holder != at.map(|(def, _, _)| def) {
            self.outside_off(holder.unwrap_or_default());
            self.outside().holder = None;
        }
        let Some((def, point, tab)) = at else {
            return false;
        };
        let Some(ctx) = self.window_ctx(def) else {
            return false;
        };
        let Some((hand, host)) = self.hand_and_host(def) else {
            return false;
        };
        let mut effects = Vec::new();
        hand.gestures.aim_tab(tab);
        if holder != Some(def) {
            effects = hand.gestures.carry_in(host, &ctx, carry, point);
        }
        if holder == Some(def) || drop {
            hand.gestures.aim_tab(tab);
            effects.extend(hand.gestures.carry_in_to(host, &ctx, point, drop));
        }
        let taken = hand.gestures.carry_taken();
        self.outside().holder = Some(def);
        self.apply_gesture_effects(effects);
        self.redraw(def);
        taken
    }
}

impl<F: Front + ?Sized> Outsider for F {}
