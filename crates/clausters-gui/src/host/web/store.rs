//! **The named GuiDefs of a page, kept in its storage**: the
//! [`DefStore`](crate::host::DefStore) of the browser front, so a page's
//! `/gui_load` finds what it saved, and a standalone page reopens an
//! application by name, as a native host does from its data directory.
//!
//! A page has a filesystem: the origin's private storage (OPFS), whose root
//! is the page's data directory, under the folder of the project its host is
//! in. The records are the native store's (`host::guistore`), under the same
//! `defs/guidefs`. What stands between the two is time: the trait answers at
//! once and the page's storage answers with promises. So the store is held
//! **in memory and written through** -- a save is in memory at once and
//! written to the storage on the page's own turn -- and read from the storage
//! when it opens. A load that comes before it was read waits for it.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::host::guistore::{self, GUIDEFS};

use super::files::{list_opfs, read_opfs, write_opfs};
use super::{HostEvent, HostId, WebEvent, web_proxy};

/// The GuiDefs held, and whether the storage has been read.
#[derive(Default)]
struct Held {
    /// By name: their id and tree JSON, or why the record cannot be read. One
    /// that cannot hides the ones under it all the same, as on the disk.
    defs: HashMap<String, Result<(i32, Vec<u8>), String>>,
    read: bool,
}

/// **The page's GuiDef store**: what it holds, filled from the storage as
/// it opens and written through on every save.
pub struct PageStore {
    held: Arc<Mutex<Held>>,
    /// The folder written, `/`-terminated.
    written: String,
}

/// The folder GuiDefs are kept in, under a data folder.
fn guidefs(folder: &std::path::Path) -> String {
    let folder = folder.to_string_lossy();
    format!("{}/{GUIDEFS}/", folder.trim_end_matches('/'))
}

impl PageStore {
    /// A store over `folders`, the first one written and the rest read under
    /// it, and the read of what the page's storage already keeps started: a
    /// save made before it lands is not overwritten by it. Host `id` is told
    /// when it has.
    pub fn open(folders: &[PathBuf], id: HostId) -> Self {
        let store = Self {
            held: Arc::default(),
            written: folders.first().map(|f| guidefs(f)).unwrap_or_default(),
        };
        let held = store.held.clone();
        let folders: Vec<String> = folders.iter().map(|f| guidefs(f)).collect();
        wasm_bindgen_futures::spawn_local(async move {
            for dir in folders {
                read_folder(&dir, &held).await;
            }
            held.lock().unwrap_or_else(|e| e.into_inner()).read = true;
            if let Some(proxy) = web_proxy() {
                let _ = proxy.send_event(HostEvent::To(id, WebEvent::StoreRead));
            }
        });
        store
    }
}

/// The GuiDefs of one folder, under the ones already held.
async fn read_folder(dir: &str, held: &Mutex<Held>) {
    let Ok(listing) = list_opfs(dir).await else {
        return;
    };
    for entry in listing.entries.iter().filter(|e| !e.dir) {
        let Some(stem) = entry.name.strip_suffix(".json") else {
            continue;
        };
        let Ok(bytes) = read_opfs(&format!("{dir}{}", entry.name)).await else {
            continue;
        };
        let record = guistore::read_record(&bytes).map_err(|e| e.to_string());
        // the name is what the file's stem says, its escapes undone
        held.lock()
            .unwrap_or_else(|e| e.into_inner())
            .defs
            .entry(unescape(stem))
            .or_insert(record);
    }
}

impl crate::host::DefStore for PageStore {
    fn save(&self, name: &str, id: i32, tree_json: &[u8]) -> io::Result<()> {
        let bytes = guistore::record(id, tree_json)?;
        self.held
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .defs
            .insert(name.to_string(), Ok((id, tree_json.to_vec())));
        let path = format!("{}{}", self.written, guistore::file_name(name));
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = write_opfs(&path, &bytes).await {
                crate::host::diag::warn!("{path}: not kept in the page's storage: {e}");
            }
        });
        Ok(())
    }

    fn load(&self, name: &str) -> io::Result<(i32, Vec<u8>)> {
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        match held.defs.get(name) {
            Some(Ok(def)) => Ok(def.clone()),
            Some(Err(why)) => Err(io::Error::new(io::ErrorKind::InvalidData, why.as_str())),
            None if !held.read => Err(io::ErrorKind::WouldBlock.into()),
            None => Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no GuiDef named {name:?}"),
            )),
        }
    }
}

/// A file stem back to the name [`guistore::sanitize_name`] escaped.
fn unescape(stem: &str) -> String {
    let bytes = stem.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(b) = stem
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
