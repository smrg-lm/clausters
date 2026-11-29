//! **What crosses between processes**: OSC, a server's replies, MIDI, the
//! shared memory's layouts and the id spaces.
//!
//! - [`osc`] -- the OSC seam: the one `decode_packet` door, the encoders,
//!   bundles, timetags and the OSC score file.
//! - [`replies`] -- the server's replies, read once for every client.
//! - [`midi`] -- a MIDI channel-voice message taken apart.
//! - [`shm`] -- the shared-memory segment's layout and the reader every process
//!   uses.
//! - [`plugin_shm`] -- a plugin instance's audio plane, versioned apart from
//!   the server's.
//! - [`registry`] -- the finite-resource id registry (node ids, buses,
//!   buffers).
//! - [`ids`] -- the id spaces a client allocates from, sized from the server.
//! - [`widgetids`] -- the GUI widget ids: a named id for what a view draws, a
//!   lease for a hand-built tree.

pub mod ids;
pub mod midi;
pub mod osc;
pub mod plugin_shm;
pub mod registry;
pub mod replies;
pub mod shm;
pub mod widgetids;
