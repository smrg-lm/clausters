//! **Formats kept in files**: sound files, the component bundle, the
//! configuration, the project's and the caches' bytes.
//!
//! - [`pcm`] -- a PCM sound file (WAV, RF64, W64), read and written.
//! - [`bundle`] -- the component bundle: its manifest, its holes and the
//!   resolver.
//! - [`config`] -- the shared TOML configuration, its layers and (with `cli`)
//!   the command line.
//! - [`project`] -- a project, a work folder: what makes one, which one a
//!   program is in, and the folders its data is read from.
//! - [`theme`] -- a theme's file: the host's colors and sizes under a name.
//! - [`bytes`] -- the little-endian layout the analysis caches share.

pub mod bundle;
pub mod bytes;
pub mod config;
pub mod pcm;
pub mod project;
pub mod theme;
