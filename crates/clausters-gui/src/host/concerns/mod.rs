//! **The root's concerns**: the methods of [`Host`](super::Host) over each
//! model the layers below it hold, one file per model, named after it.
//!
//! A model -- the navigation groups, an action's reading, a panel's history
//! -- is written in its own module at the layer of what it knows, and names
//! no `Host`. What the host does with it when a tree is defined, a prop set,
//! a reply read or a window freed is here, in the fronts' layer, so the
//! model stays testable without a host and the host stays the one place
//! that holds them all.

mod actions;
mod activity;
mod bind;
mod diag;
pub(super) mod disk;
mod dock;
mod files;
mod follow;
mod kept;
mod lamps;
mod look;
mod panel;
pub(super) mod parameters;
mod popup;
mod status;
mod timeline;
mod times;

pub(super) use timeline::is_timeline_key;
pub(super) use times::ShownTime;
