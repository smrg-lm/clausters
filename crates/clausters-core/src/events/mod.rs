//! **Events**: what a note's keys mean, and the lanes and graphs they play in.
//!
//! - [`event`] -- what an event's keys mean (pitch, level, length) and the
//!   coherence between them.
//! - [`event_lane`] -- an event lane's data, what `/lane_set` carries.
//! - [`event_graph`] -- the graphs a sequence's notes play in when curves shape
//!   them.

pub mod event;
pub mod event_graph;
pub mod event_lane;
