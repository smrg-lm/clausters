//! **A named record kept as a file**: how the stores of this project name the
//! file a record is kept in, write it so a crash cannot tear it, and read a
//! directory of them back.
//!
//! The server's def store (`server::defstore`, with the Faust cache under it)
//! and the GUI host's store of GuiDefs keep their records the same way, side
//! by side in one data directory, so what they share is written once here: a
//! record named anything is a file whose stem cannot collide or escape its
//! directory ([`sanitize_name`], [`file_name`]), written through a temporary
//! sibling and a rename ([`atomic_write`]), and read back as every `*.json`
//! of its directory ([`read_json_files`]).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Maps an arbitrary record name to a safe file stem by percent-encoding any
/// character outside `[A-Za-z0-9._-]`. Lossy is fine: the real name is stored
/// inside the record; this only has to avoid collisions and illegal path
/// characters.
pub fn sanitize_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The file a JSON record named `name` is kept in: its safe stem, `.json`.
pub fn file_name(name: &str) -> String {
    format!("{}.json", sanitize_name(name))
}

/// A temporary sibling of `path`, for the write-then-rename dance. The name
/// carries this process's pid and a counter, so **two processes sharing a data
/// directory never pick the same one**: with a single `<stem>.tmp` per target,
/// the first to finish renames the file out from under the second, whose own
/// rename then fails with ENOENT. It ends in `.tmp`, which
/// [`read_json_files`] skips.
pub fn temp_sibling(path: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let stem = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    path.with_file_name(format!(".{stem}.{}.{n}.tmp", std::process::id()))
}

/// Writes `bytes` to `path` atomically: a temporary sibling then a rename, so a
/// crash mid-write cannot leave a torn file at `path`.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = temp_sibling(path);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Reads all `*.json` files in `dir` as `(path, bytes)`, skipping unreadable
/// ones and an absent directory.
pub fn read_json_files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "json")
            && let Ok(bytes) = std::fs::read(&path)
        {
            out.push((path, bytes));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_safe_stem() {
        assert_eq!(sanitize_name("My Inst/2"), "My%20Inst%2F2");
        assert_eq!(sanitize_name("a.b-c_1"), "a.b-c_1");
        assert_eq!(file_name("../x"), "..%2Fx.json");
    }

    #[test]
    fn a_record_is_written_whole_and_read_back_with_its_directory() {
        let dir = std::env::temp_dir().join(format!("clausters-records-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        atomic_write(&dir.join("a.json"), b"{}").unwrap();
        std::fs::write(dir.join("b.tmp"), b"half").unwrap();
        let read = read_json_files(&dir);
        assert_eq!(read.len(), 1, "a temporary file is not a record");
        assert_eq!(read[0].1, b"{}");
        assert!(read_json_files(&dir.join("absent")).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn two_writes_take_two_temporaries() {
        let path = Path::new("/data/defs/x.json");
        assert_ne!(temp_sibling(path), temp_sibling(path));
        assert!(temp_sibling(path).to_string_lossy().ends_with(".tmp"));
    }
}
