//! **An editor's working folder**: where its renders are written, on disk,
//! and gone when the session that made it is.
//!
//! An editor writes a file for every edit that makes samples (a reverse, a
//! gain, a stroke), and a take of a day reversed writes tens of gigabytes. The
//! folders were made in the system's temporary directory, which on many
//! machines is a memory filesystem: the renders filled the memory, and a
//! session that did not end through its window's close left them there for
//! good, holding gigabytes of memory after every process had gone.
//!
//! So a folder lives under the user's cache ([`root`]), on disk, and it is
//! held: the session keeps a lock on a file beside it, which the operating
//! system lets go of when the process ends however it ends, on every
//! platform the project builds for. Dropping a
//! [`Workspace`] removes its folder, and making one first removes every folder
//! whose lock nobody holds ([`sweep`]): what a session killed outright left
//! behind goes the next time any editor opens.
//!
//! The lock file also names its process, for whoever looks at the folder.
//!
//! **A sweep takes only what a session made.** Every working folder holds a
//! marker file ([`MARKER`]) from the moment it is made, and a sweep removes
//! no folder without one: a folder somebody put under the root -- a project
//! copied there, a folder of another program -- is not a working folder, and
//! stays whatever it holds (`AGENTS.md`, "Deleting what a reader has").

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::kept::KEPT;

/// Env var naming the folder to keep caches in, in place of the platform's.
pub const CACHE_DIR_ENV: &str = "CLAUSTERS_CACHE_DIR";

/// The extension of the file beside a working folder its session holds
/// locked. Beside it and not inside, since a folder with a file open in it
/// cannot be removed on every platform.
const LOCK: &str = "lock";

/// **The file inside every working folder that says a session made it**,
/// and the one thing a [`sweep`] reads to take a folder at all. The page's
/// working folders carry the same one (`clients/web/src/gui/apps-files.ts`).
pub const MARKER: &str = ".clausters-work";

/// **How old an unheld lock must be before a sweep takes its folder.** A
/// session creates its lock file and locks it a moment later, and a sweep in
/// between must not read that moment as a dead session.
const SETTLED: Duration = Duration::from_secs(60);

/// **Where working folders are made**: `clausters/work` under
/// `$CLAUSTERS_CACHE_DIR` where it is set, else under the platform's cache
/// folder (`folders::cache`: `%LOCALAPPDATA%` on Windows, `~/Library/Caches`
/// on macOS, `$XDG_CACHE_HOME` or `~/.cache` elsewhere), and in the system's
/// temporary directory only where the platform names none.
///
/// **It is a folder nothing else writes in**, whatever the variable names:
/// a [`sweep`] removes every folder of it no session holds, so the folder a
/// user names is never itself the one swept.
pub fn root() -> PathBuf {
    // a test's folders are its process's: what programs left unsaved among
    // the user's is theirs to open
    if cfg!(test) {
        return std::env::temp_dir().join(format!("clausters-work-test-{}", std::process::id()));
    }
    root_under(
        std::env::var_os(CACHE_DIR_ENV)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(clausters_core::platform::folders::cache),
    )
}

/// [`root`] under the folder caches are kept in.
fn root_under(cache: Option<PathBuf>) -> PathBuf {
    match cache {
        Some(cache) => cache.join("clausters").join("work"),
        None => std::env::temp_dir().join("clausters-work"),
    }
}

/// **A working folder, held**: its folder is removed when this is dropped,
/// and by the next [`sweep`] when its process ended without dropping it.
#[derive(Debug)]
pub struct Workspace {
    path: PathBuf,
    /// The file that says the folder is in use, locked as long as this is.
    lock: Option<File>,
}

impl Workspace {
    /// **A new working folder named after `name`** under [`root`], after
    /// removing the folders no session holds any longer.
    pub fn create(name: &str) -> io::Result<Workspace> {
        Workspace::create_in(&root(), name)
    }

    /// [`Workspace::create`] under `root`.
    pub fn create_in(root: &Path, name: &str) -> io::Result<Workspace> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(root)?;
        sweep(root);
        let pid = std::process::id();
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!("{name}-{pid}-{n}"));
            // the lock first, so the folder is never there unheld
            let lock = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path.with_extension(LOCK))
            {
                Ok(lock) => lock,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            };
            lock.try_lock().map_err(io::Error::other)?;
            // who holds it, for whoever looks at the folder
            (&lock).write_all(format!("{pid}\n").as_bytes())?;
            match fs::create_dir(&path) {
                Ok(()) => {
                    // the folder's claim to be a session's, before anything
                    // is written into it
                    File::create(path.join(MARKER))?;
                    return Ok(Workspace {
                        path,
                        lock: Some(lock),
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    drop(lock);
                    let _ = fs::remove_file(path.with_extension(LOCK));
                }
                Err(e) => return Err(e),
            }
        }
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
        let _ = fs::remove_file(self.path.join(KEPT));
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        // **one with something unsaved in it is left as a crash leaves it**:
        // whoever let the work go said so first (`keep_none`), so a program
        // unwinding out of a failure takes none of it along
        if self.path.join(KEPT).exists() {
            return;
        }
        // nothing to report to: what could not go is swept later
        let gone = fs::remove_dir_all(&self.path).is_ok() || !self.path.exists();
        // closed before it is removed, which some platforms require
        drop(self.lock.take());
        // **The lock goes only with its folder.** A render still writing
        // into it can put a file back between the listing and the removal,
        // and a folder left with no lock beside it would read as somebody
        // else's; left with an unheld one, the next sweep takes it.
        if gone {
            let _ = fs::remove_file(self.path.with_extension(LOCK));
        }
    }
}

/// **Removes every working folder under `root` no session holds**: one whose
/// lock file is there, settled, and can be locked, its process having ended,
/// which lets go of a lock however it ends -- and a settled folder with no
/// lock beside it at all, since a session makes its lock before its folder
/// and removes it after, so a folder without one is nobody's. **Only a
/// working folder** ([`MARKER`] inside) is ever taken, and a lock file only
/// with its folder or, the folder gone, when it reads as one of ours (the
/// process it names); anything else under `root` stays, and so does what a
/// program left unsaved, with the folders it names
/// ([`super::kept::spared`]). Answers how many went.
pub fn sweep(root: &Path) -> usize {
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let stays = |folder: &Path| !super::kept::spared(root, vec![folder.into()]).is_empty();
    let mut gone = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if !settled(&entry) {
            continue;
        }
        if path.is_dir() {
            if !path.with_extension(LOCK).exists()
                && is_working_folder(&path)
                && !stays(&path)
                && fs::remove_dir_all(&path).is_ok()
            {
                gone += 1;
            }
            continue;
        }
        let lock_path = path;
        if lock_path.extension().is_none_or(|e| e != LOCK) {
            continue;
        }
        let Ok(lock) = OpenOptions::new().write(true).open(&lock_path) else {
            continue;
        };
        if lock.try_lock().is_err() {
            continue;
        }
        let folder = lock_path.with_extension("");
        let ours = if folder.exists() {
            is_working_folder(&folder)
        } else {
            is_lock_file(&lock_path)
        };
        if !ours || stays(&folder) {
            continue;
        }
        let removed = !folder.exists() || fs::remove_dir_all(&folder).is_ok();
        drop(lock);
        if removed && fs::remove_file(&lock_path).is_ok() {
            gone += 1;
        }
    }
    gone
}

/// **What programs that are gone left unsaved** under `root`: every working
/// folder with something kept in it whose lock can be taken, held from now on
/// and counted as tried once more. One that was tried enough, or does not
/// read, stays where it is and is said in the log.
pub(crate) fn left(root: &Path) -> Vec<(Workspace, serde_json::Value)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let path = entry.path();
        if !path.join(KEPT).is_file() || !is_working_folder(&path) {
            continue;
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension(LOCK));
        let Ok(lock) = lock else { continue };
        if lock.try_lock().is_err() {
            continue;
        }
        let workspace = Workspace {
            path,
            lock: Some(lock),
        };
        let read = fs::read(workspace.path.join(KEPT)).map_err(|e| e.to_string());
        let kept = read
            .and_then(|bytes| super::kept::tried(&bytes))
            .and_then(|kept| {
                workspace
                    .keep(&kept)
                    .map(|()| kept)
                    .map_err(|e| e.to_string())
            });
        match kept {
            Ok(kept) => found.push((workspace, kept)),
            Err(why) => tracing::warn!(
                "what was left unsaved in {} is not opened: {why}",
                workspace.path.display()
            ),
        }
    }
    found
}

/// Whether `path` is a folder a session made ([`MARKER`] inside).
fn is_working_folder(path: &Path) -> bool {
    path.join(MARKER).is_file()
}

/// Whether `path` reads as a lock file a session wrote: the number of the
/// process that held it, or nothing, a session having ended between making
/// it and writing it.
fn is_lock_file(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|text| {
        let text = text.trim();
        text.is_empty() || text.bytes().all(|b| b.is_ascii_digit())
    })
}

/// Whether `entry` was last changed long enough ago to be judged
/// ([`SETTLED`]).
fn settled(entry: &fs::DirEntry) -> bool {
    entry
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|at| at.elapsed().ok())
        .is_some_and(|age| age >= SETTLED)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("clausters-ws-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// **The folder a user names for the caches is not the one swept**: what
    /// it holds, theirs and of other programs, is there after a session.
    #[test]
    fn a_sweep_leaves_the_folder_named_for_the_caches_alone() {
        let named = scratch("named");
        let theirs = named.join("photos");
        fs::create_dir_all(&theirs).unwrap();
        fs::write(theirs.join("a.jpg"), b"theirs").unwrap();
        aged(&theirs);
        let root = root_under(Some(named.clone()));
        assert_eq!(root, named.join("clausters").join("work"));
        drop(Workspace::create_in(&root, "audio").unwrap());
        assert!(theirs.join("a.jpg").exists());
        let _ = fs::remove_dir_all(&named);
    }

    #[test]
    fn a_workspace_goes_when_it_is_dropped() {
        let root = scratch("drop");
        let ws = Workspace::create_in(&root, "audio").unwrap();
        let path = ws.path().to_path_buf();
        fs::write(path.join("take.w64"), b"samples").unwrap();
        assert!(path.is_dir());
        let named = fs::read_to_string(path.with_extension(LOCK)).unwrap();
        assert_eq!(
            named.trim(),
            std::process::id().to_string(),
            "the lock names its process"
        );
        drop(ws);
        assert!(!path.exists());
        assert!(!path.with_extension(LOCK).exists(), "its lock goes too");
        let _ = fs::remove_dir_all(&root);
    }

    /// `path` as old as a sweep needs.
    fn aged(path: &Path) {
        let old = std::time::SystemTime::now() - SETTLED * 2;
        File::open(path).unwrap().set_modified(old).unwrap();
    }

    /// A lock file left by a session that ended, as old as a sweep needs.
    fn left_behind(root: &Path, name: &str) -> PathBuf {
        let dead = root.join(name);
        fs::create_dir_all(&dead).unwrap();
        fs::write(dead.join(MARKER), b"").unwrap();
        fs::write(dead.join("reversed.w64"), b"samples").unwrap();
        let lock = File::create(dead.with_extension(LOCK)).unwrap();
        let old = std::time::SystemTime::now() - SETTLED * 2;
        lock.set_modified(old).unwrap();
        dead
    }

    #[test]
    fn a_sweep_takes_what_no_session_holds_and_leaves_what_one_does() {
        let root = scratch("sweep");
        let held = Workspace::create_in(&root, "audio").unwrap();
        let dead = left_behind(&root, "audio-1-0");
        // a lock just made is a session starting, not one that ended
        let young = root.join("audio-2-0");
        fs::create_dir_all(&young).unwrap();
        File::create(young.with_extension(LOCK)).unwrap();
        // a folder whose lock went before it did, a render having written
        // into it as it was removed: nobody's
        let orphan = root.join("audio-4-0");
        fs::create_dir_all(&orphan).unwrap();
        fs::write(orphan.join(MARKER), b"").unwrap();
        fs::write(orphan.join("reversed-277.w64"), b"samples").unwrap();
        aged(&orphan);
        // and a folder just made
        let other = root.join("audio-5-0");
        fs::create_dir_all(&other).unwrap();
        assert_eq!(sweep(&root), 2);
        assert!(!orphan.exists(), "a settled folder with no lock went");
        assert!(!dead.exists(), "the dead session's folder went");
        assert!(!dead.with_extension(LOCK).exists(), "and its lock");
        assert!(held.path().is_dir(), "the live one stayed");
        assert!(young.is_dir(), "a lock too young to judge stayed");
        assert!(other.is_dir(), "a folder too young to judge stayed");
        // a new workspace sweeps on its way in
        let dead = left_behind(&root, "audio-3-0");
        let second = Workspace::create_in(&root, "audio").unwrap();
        assert!(!dead.exists());
        assert_ne!(second.path(), held.path());
        drop((held, second));
        let _ = fs::remove_dir_all(&root);
    }

    /// **A folder somebody put under the root is not a working folder**:
    /// with no lock, with an unheld lock of its own, settled, whatever it
    /// holds, a sweep leaves it and the lock file beside it.
    #[test]
    fn a_sweep_leaves_what_no_session_made() {
        let root = scratch("foreign");
        let project = root.join("ProjectTest2");
        fs::create_dir_all(project.join("audio")).unwrap();
        fs::write(project.join("audio").join("take.wav"), b"samples").unwrap();
        aged(&project);
        let locked = root.join("notes");
        fs::create_dir_all(&locked).unwrap();
        fs::write(locked.join("a.txt"), b"theirs").unwrap();
        aged(&locked);
        let lock = locked.with_extension(LOCK);
        fs::write(&lock, b"not a process").unwrap();
        File::open(&lock)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - SETTLED * 2)
            .unwrap();
        let stray = root.join("stray.lock");
        fs::write(&stray, b"theirs too").unwrap();
        File::open(&stray)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - SETTLED * 2)
            .unwrap();
        assert_eq!(sweep(&root), 0);
        drop(Workspace::create_in(&root, "audio").unwrap());
        assert!(project.join("audio").join("take.wav").exists());
        assert!(locked.join("a.txt").exists() && lock.exists());
        assert!(stray.exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// **What was left unsaved stays through every sweep**, with the folder it
    /// names, until it is taken; and a folder with something kept in it is
    /// left by whoever drops it without saying it is let go of.
    #[test]
    fn what_is_left_unsaved_is_spared_and_found() {
        use crate::host::kept::{TRIES, record};
        let root = scratch("left");
        let ws = Workspace::create_in(&root, "roll").unwrap();
        let named = left_behind(&root, "audio-7-0");
        let folder = ws.path().to_path_buf();
        let held = serde_json::json!({"path": named.join("reversed.w64")});
        ws.keep(&record("app", held.clone())).unwrap();
        assert!(left(&root).is_empty(), "its program is running");
        drop(ws);
        aged(&folder);
        aged(&folder.with_extension(LOCK));
        assert_eq!(sweep(&root), 0);
        assert!(named.exists() && folder.exists());
        // taken as often as it is tried, and then it stays
        for _ in 0..TRIES {
            let found = left(&root);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].1["app"], held);
        }
        assert!(left(&root).is_empty() && folder.exists());
        // let go of, both go
        fs::remove_file(folder.join(KEPT)).unwrap();
        aged(&folder);
        aged(&folder.with_extension(LOCK));
        assert_eq!(sweep(&root), 2);
        let _ = fs::remove_dir_all(&root);
    }
}
