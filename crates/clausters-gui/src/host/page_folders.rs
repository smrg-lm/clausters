//! **What a page's working folders are named by**: where they are made, the
//! file that marks one and the lock that holds it. The applications' thread
//! makes its own through its file worker (`host::workspace`) and the page's
//! thread through promises (`web::work`), and each sees the other's as held.

use std::path::PathBuf;

/// **The file inside every working folder that says a tab made it**, the
/// one thing a sweep reads to take a folder at all; the file worker
/// (`clients/web/src/gui/apps-files.ts`) writes and reads it.
pub const MARKER: &str = ".clausters-work";

/// **What the lock a working folder is held by is named**, before the
/// folder's own name; the file worker holds its folders by the same.
pub(crate) const TAB_LOCK: &str = "clausters-work:";

/// **Where working folders are made in a page**: `clausters/work` in the
/// cache folder, as on a desktop, which in a page is `/.cache` in its
/// storage.
pub fn root() -> PathBuf {
    clausters_core::platform::folders::cache()
        .unwrap_or_default()
        .join("clausters")
        .join("work")
}
