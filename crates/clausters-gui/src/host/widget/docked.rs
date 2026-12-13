//! **What a window's layout asks of a dock inside it** (`dock` in a
//! GuiDef): where each of its leaves stands in the area the layout gave
//! it. The dock itself (its layout, its measures, the hand, the bar, the
//! fold) is one implementation, `host::dock`, a layer above the tree; the
//! tree holds it through this trait, as it holds an element through
//! [`Element`](super::Element).

use std::any::Any;
use std::fmt;

use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

/// **A dock as a window's tree holds it.**
pub trait Docked: fmt::Debug {
    /// **Where each shown leaf stands**, the dock laid out in `area` with
    /// `metrics`: a leaf's key with its rectangle and what it is clipped to,
    /// in the order they are drawn (a band over the work last, the work
    /// clipped to what no band covers). A leaf behind another's tab, or in a
    /// folded panel, is not listed, and is not placed.
    fn placed_in(&self, area: Rect, metrics: &Metrics) -> Vec<(i32, Rect, Option<Rect>)>;

    /// **The arrangement carried over from `was`**, the dock this one's
    /// window held before it was composed again.
    fn carry(&mut self, was: &dyn Docked);

    /// A copy, for the tree a widget is cloned with.
    fn clone_box(&self) -> Box<dyn Docked>;

    /// The dock itself, for the layer that implements it.
    fn as_any(&self) -> &dyn Any;

    /// The dock itself, mutably.
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl Clone for Box<dyn Docked> {
    fn clone(&self) -> Self {
        self.clone_box()
    }
}

/// **The key a dock knows leaf `at` of its children by**: its id, or, for
/// a child with none, a key of its place among them that no id is.
pub fn leaf_key(id: Option<i32>, at: usize) -> i32 {
    id.unwrap_or_else(|| -1 - i32::try_from(at).unwrap_or(i32::MAX - 1))
}
