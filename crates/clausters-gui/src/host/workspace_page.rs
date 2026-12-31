//! **An editor's working folder in a page**: the native module's surface
//! (`workspace.rs`), over the origin's storage.
//!
//! Natively a folder is held by a file lock beside it, which the operating
//! system lets go of however the process ends. A page has no file lock; it
//! has Web Locks, which the browser lets go of however the tab goes. So a
//! folder here is held by one, named after the folder, and a sweep removes
//! every folder no tab holds or waits for. Both are calls of the file layer
//! (`clausters_core::platform::files`), made from the application's thread, and the page's file
//! worker holds the locks for as long as the tab lives.
//!
//! **A sweep takes only what a tab made**: every working folder holds the
//! marker file ([`MARKER`]) the file worker puts in it as it makes it, and a
//! sweep removes no folder without one, so a folder somebody put under the
//! root stays (`AGENTS.md`, "Deleting what a reader has"). The root is the
//! one a desktop has, `clausters/work` in the cache folder, which a page
//! keeps at `/.cache` (`clausters_core::platform::folders::cache`).

use std::io;
use std::path::{Path, PathBuf};

use clausters_core::platform::files;

use super::kept::KEPT;

/// **The file inside every working folder that says a tab made it**, the
/// one thing a [`sweep`] reads to take a folder at all; the file worker
/// (`clients/web/src/gui/apps-files.ts`) writes and reads it.
pub const MARKER: &str = ".clausters-work";

/// **What the lock a working folder is held by is named**, before the
/// folder's own name; the file worker holds its folders by the same.
pub(super) const TAB_LOCK: &str = "clausters-work:";

/// **Where working folders are made in a page**: `clausters/work` in the
/// cache folder, as on a desktop, which in a page is `/.cache` in its
/// storage.
pub fn root() -> PathBuf {
    clausters_core::platform::folders::cache()
        .unwrap_or_default()
        .join("clausters")
        .join("work")
}

/// **A working folder, held**: its folder is removed when this is dropped,
/// and by the next [`sweep`] when its tab went without dropping it.
#[derive(Debug)]
pub struct Workspace {
    path: PathBuf,
}

impl Workspace {
    /// **A new working folder named after `name`** under [`root`], after
    /// removing the folders no tab holds any longer.
    pub fn create(name: &str) -> io::Result<Workspace> {
        Workspace::create_in(&root(), name)
    }

    /// [`Workspace::create`] under `root`.
    pub fn create_in(root: &Path, name: &str) -> io::Result<Workspace> {
        files::create_dir_all(root)?;
        sweep(root);
        let path = files::hold_new(root, name)?;
        Ok(Workspace {
            path: PathBuf::from(path),
        })
    }

    /// **The working folder at `path`, held by the page itself**: what a tab
    /// that went left, whose lock the page's own thread took and keeps for as
    /// long as the tab lives.
    pub(super) fn taken(path: PathBuf) -> Workspace {
        Workspace { path }
    }

    /// The folder.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// **Keeps `kept` as what is unsaved in it** ([`super::kept`]), in
    /// place of what it kept.
    pub fn keep(&self, kept: &serde_json::Value) -> io::Result<()> {
        super::kept::write(&self.path, kept)
    }

    /// **Nothing in it is unsaved any longer.**
    pub fn keep_none(&self) {
        let _ = files::remove_file(self.path.join(KEPT));
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        // one with something unsaved in it is left as a tab that went leaves it
        if files::exists(self.path.join(KEPT)) {
            return;
        }
        // nothing to report to: what could not go is swept later, once the
        // tab is gone and its lock with it
        if files::remove_dir_all(&self.path).is_ok() || !files::exists(&self.path) {
            let _ = files::release(&self.path);
        }
    }
}

/// **Removes every working folder under `root` no tab holds**, and only a
/// working folder ([`MARKER`] inside), sparing what a tab left unsaved and
/// the folders it names ([`super::kept::spared`]); answers how many went.
pub fn sweep(root: &Path) -> usize {
    let unheld: Vec<PathBuf> = files::unheld(root)
        .unwrap_or_default()
        .iter()
        .map(|name| root.join(name))
        .collect();
    let stays = super::kept::spared(root, unheld.clone());
    unheld
        .iter()
        .filter(|folder| !stays.contains(folder))
        .filter(|folder| files::remove_dir_all(folder).is_ok())
        .count()
}
