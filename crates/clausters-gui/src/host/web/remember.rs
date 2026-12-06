//! **What windows were left as, kept in a page's storage**: the
//! [`Record`](crate::host::remember::Record) of the browser front, the same
//! `windows.json` a native host keeps beside its configuration, at the root
//! of the page's storage.
//!
//! As the page's recent list (`web::recent`), it is held **in memory and
//! written through**: the trait answers at once and the page's storage with
//! promises. What the storage kept is read as the page's host starts, and
//! the memory reads it in under what this run already holds once it lands.

use std::sync::{Arc, Mutex};

use crate::host::remember::{FILE, Record};

use super::files::{read_opfs, write_opfs};

/// **The page's memory**: what its storage kept, once read.
#[derive(Clone, Default)]
pub struct PageRecord {
    held: Arc<Mutex<Option<Vec<u8>>>>,
}

/// The file's path in the page's storage.
fn path() -> String {
    format!("/{FILE}")
}

impl PageRecord {
    /// A record, and the read of what the page's storage keeps started.
    pub fn open() -> Self {
        let record = Self::default();
        let held = record.held.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let bytes = read_opfs(&path()).await.unwrap_or_else(|_| b"{}".to_vec());
            let mut held = held.lock().unwrap_or_else(|e| e.into_inner());
            held.get_or_insert(bytes);
        });
        record
    }
}

impl Record for PageRecord {
    fn read(&self) -> Option<Vec<u8>> {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn write(&self, bytes: Vec<u8>) -> Result<(), String> {
        *self.held.lock().unwrap_or_else(|e| e.into_inner()) = Some(bytes.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let path = path();
            if let Err(e) = write_opfs(&path, &bytes).await {
                crate::host::diag::warn!("{path}: not kept in the page's storage: {e}");
            }
        });
        Ok(())
    }
}
