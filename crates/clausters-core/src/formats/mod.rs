//! **Formats kept in files**: sound files, the component bundle, the
//! configuration and the caches' bytes.
//!
//! - [`pcm`] -- a PCM sound file (WAV, RF64, W64), read and written.
//! - [`bundle`] -- the component bundle: its manifest, its holes and the
//!   resolver.
//! - [`config`] -- the shared TOML configuration, its layers and (with `cli`)
//!   the command line.
//! - [`bytes`] -- the little-endian layout the analysis caches share.

pub mod bundle;
pub mod bytes;
pub mod config;
pub mod pcm;
