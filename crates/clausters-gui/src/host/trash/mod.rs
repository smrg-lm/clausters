//! **What a reader deletes on the disk goes to the desktop's trash**: the one
//! way this project takes a file of the reader's away, natively. Linux and
//! macOS are the `trash` crate's (the freedesktop.org trash, `NSFileManager`'s)
//! and Windows the shell's own operation, each in its file here with what it
//! is asked first.
//!
//! **What cannot go there stays where it is.** Nothing here removes a file of
//! the reader's, and there is no delete for good to fall back to: a disk with no trash, or
//! a platform none of these files knows, is an answer that says so. The
//! platforms do not all promise that, so what each one would do without a
//! trash is asked before it is called and never left to it.
//!
//! A page has no trash, and its storage is changed by `host::web::files`.

use std::path::{Path, PathBuf};

use clausters_core::platform::folders;

#[cfg(any(windows, test))]
mod guard;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    pub fn move_there(_entry: &std::path::Path) -> Result<(), String> {
        Err("this platform's trash is not known".into())
    }
}

/// **Moves the file or the folder at `path` to the desktop's trash**, a
/// folder with everything in it and a link without what it leads to (which
/// Windows refuses). `path` is absolute; `Err` says why it did not go.
pub fn to_trash(path: &Path) -> Result<(), String> {
    let said = |why: &str| format!("{}: {why}", path.display());
    let entry = entry_at(path).map_err(|why| said(&why))?;
    let asked = entry.clone();
    // a thread of its own: the Windows shell wants its COM apartment, which
    // the caller's thread may have in another mode, and a panic in there is
    // a failure said and not the end of the program
    let moved = std::thread::spawn(move || platform::move_there(&asked))
        .join()
        .unwrap_or_else(|_| Err("the trash failed".into()));
    // what is said is what is there, whatever the platform answered
    let there = std::fs::symlink_metadata(&entry).is_ok();
    match (moved, there) {
        (Ok(()), false) => Ok(()),
        (Ok(()), true) => Err(said("it did not go to the trash, and is where it was")),
        (Err(why), true) => Err(said(&format!(
            "it could not go to the trash, and is where it was ({why})"
        ))),
        (Err(why), false) => Err(said(&format!("it is no longer there: {why}"))),
    }
}

/// **The entry `path` names**, its folder resolved and the entry itself not,
/// so a link is the link; refused where taking it away would take more than
/// an entry of a folder, or the folders the reader's files and the trash
/// itself are in.
fn entry_at(path: &Path) -> Result<PathBuf, String> {
    let (Some(folder), Some(name), true) = (path.parent(), path.file_name(), path.is_absolute())
    else {
        return Err("it is no entry of a folder".into());
    };
    let folder = folder.canonicalize().map_err(|e| e.to_string())?;
    let entry = folder.join(name);
    let what = std::fs::symlink_metadata(&entry).map_err(|e| e.to_string())?;
    if what.is_dir() {
        let kept = [folders::home(), folders::data()].into_iter().flatten();
        for kept in kept.filter_map(|k| k.canonicalize().ok()) {
            if kept.ancestors().any(|above| same(above, &entry)) {
                return Err(format!("{} is in it", kept.display()));
            }
        }
    }
    Ok(entry)
}

/// **Whether two folders are one**, by what the disk says and not by how they
/// are written: a disk may take `users` for `Users`.
fn same(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |path: &Path| std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()));
        id(a).is_some_and(|a| Some(a) == id(b))
    }
    #[cfg(not(unix))]
    {
        let real = |path: &Path| path.canonicalize().ok();
        real(a).is_some_and(|a| Some(a) == real(b))
    }
}

/// **What the `trash` crate answered**, as a reason.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn reason(e: trash::Error) -> String {
    match e {
        trash::Error::Unknown { description } | trash::Error::Os { description, .. } => description,
        #[cfg(target_os = "linux")]
        trash::Error::FileSystem { path, source } => format!("{}: {source}", path.display()),
        other => other.to_string(),
    }
}
