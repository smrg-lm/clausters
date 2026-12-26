//! **What windows and projects were left as, kept in a page's storage**:
//! the [`Record`](crate::host::remember::Record) of the browser front, the
//! same `windows.json` a native host keeps beside its configuration and the
//! same `projects.json` it keeps in its data directory, at the root of the
//! page's storage.
//!
//! As the page's recent list (`web::recent`), it is held **in memory and
//! written through**: the trait answers at once and the page's storage with
//! promises. What the storage kept is read as the page's host starts, and
//! the memory reads it in under what this run already holds once it lands.
//! A change is laid over the copy held at once, and over what the storage
//! holds when the write reaches it, so what another tab wrote since stays;
//! and each read starts the copy's read again, so what another tab wrote
//! is seen from the read after it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::host::remember::{Merge, Record};

use super::files::{read_opfs, write_opfs};
use super::{HostId, WebEvent};

/// **The page's memory**: what its storage kept, once read.
#[derive(Clone)]
pub struct PageRecord {
    held: Arc<Mutex<Option<Vec<u8>>>>,
    /// The changes not written to the storage yet, the first one being
    /// written; the one write under way takes the rest after it.
    waiting: Arc<Mutex<Vec<Merge>>>,
    /// **How many changes this run has made to the copy held**: a read of
    /// the storage started before one of them is older than the copy, even
    /// where the change's write has already landed by the time the read
    /// does, and is not taken.
    changed: Arc<AtomicU64>,
    /// The file's path in the page's storage.
    path: String,
}

impl PageRecord {
    /// A record of the file `name` at the root of the page's storage, and
    /// the read of what it keeps started. Host `id` is told when it has
    /// landed.
    pub fn open(name: &str, id: HostId) -> Self {
        let record = Self {
            held: Arc::default(),
            waiting: Arc::default(),
            changed: Arc::default(),
            path: format!("/{name}"),
        };
        let held = record.held.clone();
        let path = record.path.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let bytes = read_opfs(&path).await.unwrap_or_else(|_| b"{}".to_vec());
            let mut held = held.lock().unwrap_or_else(|e| e.into_inner());
            held.get_or_insert(bytes);
            drop(held);
            super::tell(id, WebEvent::MemoryRead);
        });
        record
    }
}

impl Record for PageRecord {
    /// The copy held, and its read again from the storage started: the
    /// storage cannot be waited for, so what another tab wrote is read by
    /// the next read after it lands.
    fn read(&self) -> Option<Vec<u8>> {
        let (held, waiting, path) = (self.held.clone(), self.waiting.clone(), self.path.clone());
        let changed = self.changed.clone();
        let since = changed.load(Ordering::SeqCst);
        wasm_bindgen_futures::spawn_local(async move {
            let Ok(bytes) = read_opfs(&path).await else {
                return;
            };
            // a write under way, or a change made since the read started,
            // is newer than what was read
            if waiting.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
                && changed.load(Ordering::SeqCst) == since
            {
                *held.lock().unwrap_or_else(|e| e.into_inner()) = Some(bytes);
            }
        });
        self.held.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn write(&self, bytes: Vec<u8>) -> Result<(), String> {
        self.changed.fetch_add(1, Ordering::SeqCst);
        *self.held.lock().unwrap_or_else(|e| e.into_inner()) = Some(bytes.clone());
        let path = self.path.clone();
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = write_opfs(&path, &bytes).await {
                crate::host::diag::warn!("{path}: not kept in the page's storage: {e}");
            }
        });
        Ok(())
    }

    fn update(&self, merge: Merge) -> Result<(), String> {
        self.changed.fetch_add(1, Ordering::SeqCst);
        {
            let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
            let bytes = merge(held.as_deref());
            *held = Some(bytes);
        }
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        waiting.push(merge);
        if waiting.len() > 1 {
            // the write under way takes it with the next read
            return Ok(());
        }
        drop(waiting);
        let (held, waiting, path) = (self.held.clone(), self.waiting.clone(), self.path.clone());
        // one write at a time, each over what the storage holds then, so
        // a change is never laid over a read older than the last write
        wasm_bindgen_futures::spawn_local(async move {
            loop {
                let count = waiting.lock().unwrap_or_else(|e| e.into_inner()).len();
                if count == 0 {
                    return;
                }
                let kept = read_opfs(&path).await.ok();
                let mut bytes = kept;
                for merge in waiting.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                    bytes = Some(merge(bytes.as_deref()));
                }
                let bytes = bytes.unwrap_or_default();
                if let Err(e) = write_opfs(&path, &bytes).await {
                    crate::host::diag::warn!("{path}: not kept in the page's storage: {e}");
                } else if waiting.lock().unwrap_or_else(|e| e.into_inner()).len() == count {
                    // the copy is what the storage holds now, another tab's
                    // changes and all -- unless a change came while it was
                    // written, which the copy already holds and this does not
                    *held.lock().unwrap_or_else(|e| e.into_inner()) = Some(bytes);
                }
                // what came while it was written goes with the next round
                waiting
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .drain(..count);
            }
        });
        Ok(())
    }
}
