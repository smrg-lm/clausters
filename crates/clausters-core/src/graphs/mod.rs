//! **Programs as nodes and defs**: the node systems the applications run on the
//! server, and the defs the host builds.
//!
//! - [`audio_editor`] -- the audio editor's node system.
//! - [`bands`] -- an equalizer's bands among a def's controls, and its
//!   response.
//! - [`metronome`] -- the click an editor's metronome plays.
//! - [`mixer`] -- the multitrack's node system, and the def that reads a take.
//! - [`node_editor`] -- a node's generic editor, generated as a GuiDef.
//! - [`patch`] -- the patcher's cord -> bus pass.
//! - [`plugin_catalog`] -- a native plugin as data, and the recipe a plugin def
//!   is built from.
//! - [`recorder`] -- a device's inputs into a file, and to be heard.

pub mod audio_editor;
pub mod bands;
pub mod metronome;
pub mod mixer;
pub mod node_editor;
pub mod patch;
pub mod plugin_catalog;
pub mod recorder;
