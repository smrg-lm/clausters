//! **The themes a reader keeps in a page's storage**: the
//! [`Shelf`](crate::host::themes::Shelf) of the browser front, over the folder
//! `/themes`, where a native host reads the one beside its configuration.
//!
//! The storage answers with promises, so the files are held: read as the
//! page's host starts, which is told when they land, and again after every
//! time the list is asked for, so a file put there is in the list after the
//! next.

use std::sync::{Arc, Mutex};

use clausters_core::formats::theme::{FOLDER, SUFFIX};

use super::files::{list_opfs, read_opfs};
use super::{HostId, WebEvent};
use crate::host::themes::Shelf;

/// Each file's name and text.
type Files = Vec<(String, String)>;

/// **The page's themes**, as last read.
pub struct PageShelf {
    held: Arc<Mutex<Files>>,
    id: HostId,
}

impl PageShelf {
    /// The folder's files, and the read of them started.
    pub fn open(id: HostId) -> Self {
        let shelf = Self {
            held: Arc::default(),
            id,
        };
        shelf.refresh();
        shelf
    }

    /// Reads the folder, and tells the host where it holds something else
    /// than what was held.
    fn refresh(&self) {
        let (held, id) = (self.held.clone(), self.id);
        wasm_bindgen_futures::spawn_local(async move {
            let files = stored_files().await;
            let mut held = held.lock().unwrap_or_else(|e| e.into_inner());
            if *held != files {
                *held = files;
                drop(held);
                super::tell(id, WebEvent::MemoryRead);
            }
        });
    }
}

/// The themes' files in the page's storage; none where there is no folder.
async fn stored_files() -> Files {
    let mut files = Files::new();
    let Ok(listing) = list_opfs(&format!("/{FOLDER}")).await else {
        return files;
    };
    for entry in listing.entries.into_iter().filter(|entry| !entry.dir) {
        if !entry.name.ends_with(SUFFIX) {
            continue;
        }
        if let Ok(bytes) = read_opfs(&format!("/{FOLDER}/{}", entry.name)).await {
            files.push((entry.name, String::from_utf8_lossy(&bytes).into_owned()));
        }
    }
    files
}

impl Shelf for PageShelf {
    fn read(&self) -> Files {
        self.refresh();
        self.held.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}
