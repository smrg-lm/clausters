//! **The record of what is unsaved in a working folder** ([`KEPT`]): its form,
//! its write, and which folders a sweep spares for it. Who writes one and when
//! is [`super::recovery`]'s; the folders are [`super::workspace`]'s.

use std::path::{Path, PathBuf};

use clausters_core::platform::{files, records};
use serde_json::{Value, json};

/// **The file of a working folder that says what was left unsaved in it.**
pub const KEPT: &str = "kept.json";

/// How many times what was left is opened before it is left alone.
pub const TRIES: u64 = 2;

/// **The record that keeps `held`** under `what` (`"app"`, a window's
/// document; `"client"`, what a client handed over), not tried yet.
#[must_use]
pub fn record(what: &str, held: Value) -> Value {
    json!({ "tries": 0, what: held })
}

/// **The record read as what was left**, counted as tried once more, or why it
/// is left alone. The count is the caller's to write before anything opens.
///
/// # Errors
/// When it does not read, or was tried as often as it is.
pub fn tried(record: &[u8]) -> Result<Value, String> {
    let mut kept: Value = serde_json::from_slice(record).map_err(|e| e.to_string())?;
    let tries = kept["tries"].as_u64().unwrap_or(0);
    if tries >= TRIES {
        return Err(format!("it was opened {tries} times, and none held"));
    }
    kept["tries"] = json!(tries + 1);
    Ok(kept)
}

/// Writes `kept` in the working folder `folder`, whole or not at all.
///
/// # Errors
/// When the storage refuses it.
pub(crate) fn write(folder: &Path, kept: &Value) -> std::io::Result<()> {
    records::atomic_write(&folder.join(KEPT), kept.to_string().as_bytes())
}

/// **What of `folders`, which no program holds, a sweep of `root` leaves**:
/// a folder something unsaved is kept in, and one such a record names -- a
/// render pasted from a window that had gone. By its name, which is this
/// project's own making and unlike any other's.
#[must_use]
pub fn spared(root: &Path, folders: Vec<PathBuf>) -> Vec<PathBuf> {
    let records: Vec<String> = files::read_dir(root)
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry.is_dir)
        .filter_map(|entry| files::read(root.join(&entry.name).join(KEPT)).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect();
    folders
        .into_iter()
        .filter(|folder| {
            let name = folder.file_name().map(|n| n.to_string_lossy());
            files::exists(folder.join(KEPT))
                || name.is_some_and(|name| records.iter().any(|r| r.contains(&*name)))
        })
        .collect()
}
