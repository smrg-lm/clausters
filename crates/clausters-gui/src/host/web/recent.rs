//! **What was used recently, kept in a page's storage**: the
//! [`Keep`](crate::host::recent::Keep) of the browser front, the same
//! `recent.json` a native host keeps in its data directory, at the root of
//! the page's.
//!
//! As the page's GuiDef store (`web::store`), it is held **in memory and
//! written through**: the trait answers at once and the page's storage with
//! promises. What the storage kept is read as the page's host starts, each
//! path checked against the storage then -- what is gone leaves -- and put
//! after whatever was used before it landed.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::host::recent::{self, Keep, Used};

use super::files::{list_opfs, read_opfs, write_opfs};

/// The list held, filled from the storage as the page starts.
type Held = Arc<Mutex<Vec<Used>>>;

/// **The page's list**: what it holds, written through on every change.
#[derive(Clone, Default)]
pub struct PageKeep {
    held: Held,
}

/// The file's path in the page's storage.
fn path() -> String {
    format!("/{}", recent::FILE)
}

/// The folder `path` is in and its name.
fn split(path: &str) -> (String, String) {
    match path.rsplit_once('/') {
        Some(("", name)) => ("/".into(), name.into()),
        Some((dir, name)) => (dir.into(), name.into()),
        None => ("/".into(), path.into()),
    }
}

impl PageKeep {
    /// A list, and the read of what the page's storage keeps started.
    pub fn open() -> Self {
        let keep = Self::default();
        let held = keep.held.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let Ok(bytes) = read_opfs(&path()).await else {
                return;
            };
            let mut listed: HashMap<String, Vec<String>> = HashMap::new();
            let mut kept = Vec::new();
            for used in recent::from_bytes(&bytes) {
                let (dir, name) = split(&used.path);
                if !listed.contains_key(&dir) {
                    let names = list_opfs(&dir)
                        .await
                        .map(|l| l.entries.into_iter().map(|e| e.name).collect())
                        .unwrap_or_default();
                    listed.insert(dir.clone(), names);
                }
                let here = used.path == "/" || listed[&dir].contains(&name);
                if here {
                    kept.push(used);
                }
            }
            let mut held = held.lock().unwrap_or_else(|e| e.into_inner());
            for used in kept {
                if !held.iter().any(|u| u.path == used.path) {
                    held.push(used);
                }
            }
            held.truncate(recent::KEPT);
        });
        keep
    }
}

impl Keep for PageKeep {
    fn read(&self) -> Option<Vec<Used>> {
        Some(self.held.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    fn write(&self, list: &[Used]) {
        *self.held.lock().unwrap_or_else(|e| e.into_inner()) = list.to_vec();
        let bytes = recent::to_bytes(list);
        wasm_bindgen_futures::spawn_local(async move {
            let path = path();
            if let Err(e) = write_opfs(&path, &bytes).await {
                crate::host::diag::warn!("{path}: not kept in the page's storage: {e}");
            }
        });
    }
}
