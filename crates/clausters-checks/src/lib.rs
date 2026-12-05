//! The repository's checks on itself.
//!
//! The crate has no code of its own: its tests read the tree as text and fail
//! on what no compiler looks at. One file under `tests/` per rule:
//!
//! - `ascii` -- a source file is ASCII.
//! - `versions` -- the package version is written in one place.
//! - `levels` -- a crate depends only on crates of a lower level.
//! - `host_layers`, `apps_layers` -- a module of the GUI host, or of the
//!   applications' crate, refers only to modules of its own layer or a lower
//!   one. What they share is [`modules`].
//! - `bindings` -- every symbol of the C ABI and of the wasm core has a row in
//!   `docs/bindings.md`.
//! - `plans` -- an open plan never leaves a replacement's callers for later,
//!   and the archive of closed plans holds no item left open but the ones it
//!   already holds, each with where it was taken.
//! - `tools` -- every tracked script is named by something.
//! - `names` -- no two crates define a free function alike.
//! - `copies` -- no two sources share a run of lines.
//! - `deletes` -- what deletes a file is listed with what it deletes.
//! - `skills` -- the agents' notes cite what exists and state no history.
//!
//! Run them with `cargo test -p clausters-checks`. They link nothing of the
//! project, so they need no audio library, no libfaust and no feature.

pub mod modules;

use std::path::{Path, PathBuf};
use std::process::Command;

/// The repository's root: two directories above this crate's manifest.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository root")
}

/// **Every tracked file**, relative to the root, asked of git so that
/// generated and ignored trees (the `target/`s, `node_modules`, `dist/`) are
/// never walked.
pub fn tracked() -> Vec<PathBuf> {
    let out = Command::new("git")
        .arg("ls-files")
        .arg("-z")
        .current_dir(root())
        .output()
        .expect("git ls-files");
    assert!(out.status.success(), "git ls-files failed");
    String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect()
}
