//! **The record of a persisted Faust def** (see `crate::server::defstore`):
//! what it was sent as, which is what it is compiled from again. It is the
//! same record wherever the def was sent, so a project's defs go between a
//! window and a page; the bitcode a native server caches beside it
//! (`faust::cache`) is that server's alone.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::faust::CompilePayload;
use crate::server::defstore::{atomic_write, file_name, read_json_files};

/// Which of the three Faust front-ends a persisted def came in through.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FaustKind {
    Source,
    Json,
    Signal,
}

/// The transparent, authoritative record of one persisted Faust def. The
/// original `payload` is what gets recompiled on a libfaust upgrade or when
/// the bitcode cache is missing/corrupt; `faust_version` keys cache validity
/// and `payload_sha256` both checksums the record and names the `.bc` file
/// (binding bitcode to the exact source it was built from).
#[derive(Serialize, Deserialize)]
pub struct FaustRecord {
    pub name: String,
    pub kind: FaustKind,
    pub payload: String,
    pub faust_version: String,
    pub payload_sha256: String,
}

impl FaustRecord {
    /// Builds a record from the def name and the payload just compiled,
    /// stamping the payload checksum and the libfaust `version` whose bitcode
    /// is beside it: none where there is none, which a server that keeps
    /// bitcode reads as another version and compiles.
    pub fn new(name: &str, payload: &CompilePayload, version: String) -> Self {
        let (kind, body) = match payload {
            CompilePayload::Source(s) => (FaustKind::Source, s),
            CompilePayload::Json(s) => (FaustKind::Json, s),
            CompilePayload::Signal(s) => (FaustKind::Signal, s),
        };
        Self {
            name: name.to_string(),
            kind,
            payload: body.clone(),
            faust_version: version,
            payload_sha256: sha256_hex(body.as_bytes()),
        }
    }

    /// Writes the record in `dir`, over the one of its name. Best-effort: a
    /// failure is said, and the def plays all the same.
    pub fn keep(&self, dir: &Path) {
        let written = serde_json::to_vec_pretty(self)
            .map_err(std::io::Error::from)
            .and_then(|bytes| atomic_write(&record_path(dir, &self.name), &bytes));
        if let Err(e) = written {
            tracing::warn!("the record of the Faust def {} is not kept: {e}", self.name);
        }
    }

    /// Reconstructs the compile payload to feed the normal front-end on a
    /// cache miss.
    pub fn to_payload(&self) -> CompilePayload {
        match self.kind {
            FaustKind::Source => CompilePayload::Source(self.payload.clone()),
            FaustKind::Json => CompilePayload::Json(self.payload.clone()),
            FaustKind::Signal => CompilePayload::Signal(self.payload.clone()),
        }
    }
}

/// Lowercase hex SHA-256 of `bytes`.
pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn record_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(file_name(name))
}

/// Reads every persisted Faust record in `dir` (skipping unparseable ones).
pub fn load_records(dir: &Path) -> Vec<FaustRecord> {
    read_records(read_json_files(dir))
        .into_iter()
        .map(|(_, record)| record)
        .collect()
}

/// The persisted Faust records among `files` (skipping unparseable ones), each
/// with the folder it and its bitcode are in, for the startup reload.
pub fn read_records(files: Vec<(PathBuf, Vec<u8>)>) -> Vec<(PathBuf, FaustRecord)> {
    files
        .into_iter()
        .filter_map(|(path, bytes)| {
            Some((
                path.parent()?.to_path_buf(),
                serde_json::from_slice(&bytes).ok()?,
            ))
        })
        .collect()
}

/// Removes a def's record.
pub fn remove(dir: &Path, name: &str) {
    let _ = clausters_core::platform::files::remove_file(record_path(dir, name));
}
