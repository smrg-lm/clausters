//! Bitcode cache layer over the libfaust factory (the "A" layer of def
//! persistence -- see [`crate::server::defstore`]).
//!
//! A compiled factory is opaque LLVM JIT state and cannot be serialized, but
//! libfaust can write/read its **bitcode** (target-independent LLVM IR,
//! re-JIT'd to the host on read). Persisting that lets a restart skip Faust's
//! front-end (parse, type inference, IR generation) and only pay the LLVM
//! back-end. The cache is **non-authoritative**: any failure here (missing
//! file, version mismatch, corrupt bitcode) returns an error so the caller
//! falls back to a full compile from the stored source.

use std::ffi::{CStr, CString, c_char};
use std::path::{Path, PathBuf};

use crate::faust::compiler::{CompilePayload, ffi_lock, host_target};
use crate::faust::factory::FaustFactory;
use crate::faust::ffi;
use crate::faust::record::{self, sha256_hex};
use crate::server::defstore::sanitize_name;

pub use crate::faust::record::{FaustKind, FaustRecord, load_records, read_records};

/// The linked libfaust version, e.g. `"2.85.5"`. Stored in each cache record
/// and compared on load: a different libfaust/LLVM may emit incompatible
/// bitcode, so a mismatch invalidates the cached `.bc`.
pub fn faust_version() -> String {
    // SAFETY: returns a static C string owned by libfaust; not freed.
    let ptr = unsafe { ffi::getCLibFaustVersion() };
    if ptr.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

/// Writes `factory`'s bitcode to `path` atomically (temp file + rename), so a
/// crash mid-write never leaves a torn `.bc`. Best-effort: returns whether it
/// succeeded; the caller treats failure as "no cache written".
pub fn write_bitcode(factory: &FaustFactory, path: &Path) -> bool {
    // Unique per process, like every other temp here: two servers sharing a data
    // dir recompile the same defs at startup and would otherwise fight over one
    // temp name (see `files::temp_sibling`).
    let tmp = clausters_core::platform::files::temp_sibling(path);
    let Ok(tmp_c) = CString::new(tmp.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    let ok = {
        let _guard = ffi_lock();
        // SAFETY: valid factory pointer; libfaust writes the file itself.
        unsafe { ffi::writeCDSPFactoryToBitcodeFile(factory.as_ptr(), tmp_c.as_ptr()) }
    };
    if !ok {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    let named = std::fs::rename(&tmp, path).is_ok();
    if !named {
        let _ = std::fs::remove_file(&tmp);
    }
    named
}

/// The bitcode file is named `<stem>.<sha16>.bc`, so a stale `.bc` left by an
/// interrupted overwrite (different payload -> different sha) is never paired
/// with a fresher record.
fn bitcode_path(dir: &Path, name: &str, sha: &str) -> PathBuf {
    dir.join(format!("{}.{}.bc", sanitize_name(name), &sha[..16]))
}

/// Removes every `<stem>.*.bc` for a def, so each persist leaves exactly one
/// bitcode file matching the current payload.
fn clear_bitcode(dir: &Path, name: &str) {
    let stem = sanitize_name(name);
    let prefix = format!("{stem}.");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let fname = fname.to_string_lossy();
        if fname.starts_with(&prefix) && fname.ends_with(".bc") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Persists a freshly compiled def: writes the bitcode (best-effort -- a
/// failure just disables the speed cache for this def) and then the
/// authoritative JSON record. Both atomic.
pub fn persist(factory: &FaustFactory, name: &str, payload: &CompilePayload, dir: &Path) {
    let record = FaustRecord::new(name, payload, faust_version());
    // libfaust writes the bitcode itself, into a folder that is there
    if let Err(e) = std::fs::create_dir_all(dir) {
        return tracing::warn!("faust cache: {}: {e}", dir.display());
    }
    clear_bitcode(dir, name);
    write_bitcode(factory, &bitcode_path(dir, name, &record.payload_sha256));
    record.keep(dir);
}

/// Tries to restore a factory straight from the bitcode cache, skipping the
/// Faust front-end. `Err` (version mismatch, missing/corrupt `.bc`) tells the
/// caller to recompile from `record.payload`.
pub fn try_restore(record: &FaustRecord, dir: &Path) -> Result<FaustFactory, String> {
    if record.faust_version != faust_version() {
        return Err(format!(
            "libfaust version changed ({} -> {})",
            record.faust_version,
            faust_version()
        ));
    }
    read_bitcode(&bitcode_path(dir, &record.name, &record.payload_sha256))
}

/// **The key a compile is cached under by its content**: the libfaust version,
/// the front-end, the compiler's arguments and the payload, hashed -- and not
/// the def's name, which nothing compiled carries. An ephemeral def is named
/// afresh every time it is sent (`tmp_<family>_<uuid>`), so a key with the
/// name in it would never be met twice; the same expression evaluated again
/// is the same key.
pub fn content_key(payload: &CompilePayload) -> String {
    let (kind, body) = match payload {
        CompilePayload::Source(s) => ("source", s),
        CompilePayload::Json(s) => ("json", s),
        CompilePayload::Signal(s) => ("signal", s),
    };
    sha256_hex(format!("{}\n{kind}\n-ftz 2\n{body}", faust_version()).as_bytes())
}

/// Where a compile cached by content keeps its bitcode.
fn content_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{}.bc", &key[..32]))
}

/// Restores a factory compiled before from the same content, skipping the
/// Faust front-end. `Err` on a miss, which is the ordinary case for a def
/// never compiled here.
pub fn restore_content(dir: &Path, payload: &CompilePayload) -> Result<FaustFactory, String> {
    let path = content_path(dir, &content_key(payload));
    if !path.exists() {
        return Err("not cached".into());
    }
    read_bitcode(&path)
}

/// Caches a fresh compile under its content key. Best-effort: a write that
/// fails only means the next identical def compiles again.
pub fn persist_content(factory: &FaustFactory, payload: &CompilePayload, dir: &Path) {
    write_bitcode(factory, &content_path(dir, &content_key(payload)));
}

/// Removes a def's record and its bitcode (for `/def_free`).
pub fn remove(dir: &Path, name: &str) {
    record::remove(dir, name);
    clear_bitcode(dir, name);
}

/// Re-creates a factory from a bitcode file, re-JIT'd to the host. `Err` on
/// any failure (missing/corrupt/incompatible), so callers fall back to a
/// fresh compile.
pub fn read_bitcode(path: &Path) -> Result<FaustFactory, String> {
    let path_c = CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| "NUL byte in cache path".to_string())?;
    let target = host_target();
    let mut error_msg = [0 as c_char; ffi::ERROR_MSG_SIZE];

    let _guard = ffi_lock();
    // SAFETY: paths are valid C strings; error_msg is a 4096-byte buffer as
    // libfaust expects.
    let ptr = unsafe {
        ffi::readCDSPFactoryFromBitcodeFile(
            path_c.as_ptr(),
            target.as_ptr(),
            error_msg.as_mut_ptr(),
            -1,
        )
    };
    match unsafe { FaustFactory::from_raw(ptr) } {
        Some(factory) => Ok(factory),
        None => {
            let msg = unsafe { CStr::from_ptr(error_msg.as_ptr()) };
            let msg = msg.to_string_lossy();
            let msg = msg.trim();
            Err(if msg.is_empty() {
                "bitcode read failed".to_string()
            } else {
                msg.to_string()
            })
        }
    }
}
