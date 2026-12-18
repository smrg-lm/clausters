//! **Time**: where a beat, a second, a sample and a timetag stand to each
//! other.
//!
//! - [`time`] -- a time on an axis as a type, an `i64` of NTP ticks.
//! - [`tempomap`] -- the beat <-> second map under a tempo that changes along
//!   it.
//! - [`tempoclock`] -- beat, second and sample arithmetic, quantization and a
//!   beat-ordered queue.
//! - [`clocksync`] -- the least-squares model that locks a client's clock to a
//!   server's samples.
//! - [`transport_pass`] -- the pass a transport is on (rolling, its loop, its
//!   end mark) beside its position.
//! - [`timeline`] -- a timeline's plan and the line it draws.
//! - [`timecode`] -- hours, minutes, seconds and frames of a frame rate.

pub mod clocksync;
pub mod tempoclock;
pub mod tempomap;
pub mod time;
pub mod timecode;
pub mod timeline;
pub mod transport_pass;
