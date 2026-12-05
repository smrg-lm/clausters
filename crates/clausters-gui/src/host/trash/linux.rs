//! **The freedesktop.org trash**, through the `trash` crate: the user's for
//! what is on the disk the user's data is on, and the one at the top of its
//! own disk for the rest.
//!
//! **The crate is called only where it renames.** For a disk with no trash of
//! its own it copies to the user's and then removes, which is slow for a large
//! folder and, where the removal fails half way, leaves it in pieces. The
//! standard lets an implementation refuse there, and this one does.

use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use clausters_core::platform::folders;

pub fn move_there(entry: &Path) -> Result<(), String> {
    renames(entry)?;
    trash::TrashContext::new()
        .delete(entry)
        .map_err(super::reason)
}

/// **Whether `entry` reaches a trash by a rename**: one on the same disk and
/// under the same mount, which the user can write in.
fn renames(entry: &Path) -> Result<(), String> {
    let mounts = mounts()?;
    let disk = |path: &Path| std::fs::symlink_metadata(path).ok().map(|m| m.dev());
    let folder = entry.parent().ok_or("it is no entry of a folder")?;
    if mounts.iter().any(|m| m.starts_with(entry)) {
        return Err("a disk is mounted in it".into());
    }
    let top = mount_of(folder, &mounts).ok_or("its disk is not known")?;
    let here = disk(folder);
    if here.is_none() || disk(entry) != here {
        return Err("it is a disk of its own".into());
    }
    // the user's trash is made where it is missing: its nearest folder counts
    let data = folders::data().ok_or("the user's data folder is not known")?;
    let user = data.join("Trash");
    let nearest = user
        .ancestors()
        .find_map(|a| a.canonicalize().ok())
        .ok_or("the user's data folder is not known")?;
    if mount_of(&nearest, &mounts) == Some(top) {
        return if disk(&nearest) == here {
            Ok(())
        } else {
            Err("it is on another disk than the trash".into())
        };
    }
    let none = || format!("its disk, {}, has no trash", top.display());
    if disk(top) != here {
        return Err(none());
    }
    // SAFETY: it takes nothing and cannot fail
    let id = unsafe { libc::getuid() };
    let shared = top.join(".Trash").join(id.to_string());
    let own = top.join(format!(".Trash-{id}"));
    let mut has = false;
    for trash in [shared, own.clone()] {
        let Ok(there) = std::fs::symlink_metadata(&trash) else {
            continue;
        };
        // another's, or a link to somewhere else, is no trash of this user's
        if !there.is_dir() || there.uid() != id || there.dev() != top_disk(top) {
            return Err(none());
        }
        let inside = [trash.join("files"), trash.join("info")];
        if !writable(&trash) || inside.iter().any(|d| d.exists() && !writable(d)) {
            return Err(none());
        }
        has = true;
    }
    // the crate makes the disk's own where there is none
    if has || writable(top) {
        Ok(())
    } else {
        Err(none())
    }
}

fn top_disk(top: &Path) -> u64 {
    std::fs::metadata(top).map_or(0, |m| m.dev())
}

fn writable(path: &Path) -> bool {
    std::ffi::CString::new(path.as_os_str().as_bytes()).is_ok_and(|p| {
        // SAFETY: a path that ends in a zero, read during the call alone
        unsafe { libc::access(p.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
    })
}

/// The mount `path` is under: the longest one above it.
fn mount_of<'a>(path: &Path, mounts: &'a [PathBuf]) -> Option<&'a Path> {
    let above = mounts.iter().filter(|m| path.starts_with(m));
    above
        .max_by_key(|m| m.components().count())
        .map(PathBuf::as_path)
}

/// Where something is mounted, as the kernel lists it.
fn mounts() -> Result<Vec<PathBuf>, String> {
    let listed =
        std::fs::read("/proc/self/mounts").map_err(|e| format!("/proc/self/mounts: {e}"))?;
    Ok(listed
        .split(|b| *b == b'\n')
        .filter_map(|line| line.split(|b| *b == b' ').nth(1))
        .map(|field| PathBuf::from(std::ffi::OsString::from_vec(unescaped(field))))
        .collect())
}

/// A field of the list, whose spaces, tabs, newlines and backslashes are
/// written in octal (`\040`).
fn unescaped(field: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((&first, after)) = rest.split_first() {
        let octal = (first == b'\\')
            .then(|| after.get(..3))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        out.push(octal.unwrap_or(first));
        rest = if octal.is_some() { &after[3..] } else { after };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mount_is_the_longest_one_above_and_is_read_unescaped() {
        assert_eq!(
            unescaped(br"/media/my\040disk\134"),
            br"/media/my disk\".to_vec()
        );
        let mounts = ["/", "/media/disk", "/media"].map(PathBuf::from);
        let of = |path: &str| mount_of(Path::new(path), &mounts).unwrap().to_path_buf();
        assert_eq!(of("/media/disk/a"), Path::new("/media/disk"));
        assert_eq!(of("/media/disks/a"), Path::new("/media"));
        assert_eq!(of("/home/a"), Path::new("/"));
    }
}
