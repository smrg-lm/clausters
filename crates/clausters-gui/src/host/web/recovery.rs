//! **What is unsaved, kept in a page's storage**: the
//! [`Recovery`](crate::host::recovery::Recovery) of the browser front, over
//! the same working folders and the same records as the disk's.
//!
//! The host runs on the page's own thread, where the storage answers with
//! promises, so what is kept is written later, the last said over the ones
//! before it, and what was left is found later. A folder is held by the lock
//! the applications' file worker holds its own by
//! ([`TAB_LOCK`](crate::host::workspace::TAB_LOCK)), so a sweep and another
//! tab see it as they see that worker's.

use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;

use super::files::{list_opfs, read_opfs, remove_opfs, write_opfs};
use super::{HostId, WebEvent, locks};
use crate::host::kept::{KEPT, tried};
use crate::host::recovery::{Left, Recovery};
use crate::host::workspace::{MARKER, TAB_LOCK, Workspace, root};

/// How long after the first look a folder still held is looked at again: a
/// page reloaded starts while the one before it is letting go of its locks.
const AGAIN_MS: i32 = 2000;

/// What is asked of the storage, one thing at a time.
#[derive(Default)]
struct Asked {
    /// What to keep of the client's, or nothing of it, when it changed.
    keep: Option<Option<Value>>,
    /// The folders whose record goes, once what is kept is written.
    gone: Vec<String>,
    /// The client's folder, made when it first keeps something.
    own: Option<String>,
    /// A write is under way, which takes what is asked meanwhile.
    writing: bool,
}

/// **What is kept in the page's storage**, for one host.
pub struct PageRecovery {
    host: HostId,
    found: Arc<Mutex<Vec<Left>>>,
    asked: Arc<Mutex<Asked>>,
}

impl PageRecovery {
    /// The recovery of host `host`.
    pub(super) fn new(host: HostId) -> Self {
        Self {
            host,
            found: Arc::default(),
            asked: Arc::default(),
        }
    }

    /// Carries out what is asked, unless it is being carried out.
    fn write(&self) {
        let asked = self.asked.clone();
        if std::mem::replace(&mut lock(&asked).writing, true) {
            return;
        }
        wasm_bindgen_futures::spawn_local(async move {
            loop {
                let (keep, gone, own) = {
                    let mut asked = lock(&asked);
                    if asked.keep.is_none() && asked.gone.is_empty() {
                        asked.writing = false;
                        return;
                    }
                    let gone = std::mem::take(&mut asked.gone);
                    (asked.keep.take(), gone, asked.own.clone())
                };
                match (keep, own) {
                    (Some(Some(kept)), own) => {
                        let done = async {
                            let own = match own {
                                Some(own) => own,
                                None => folder().await?,
                            };
                            lock(&asked).own = Some(own.clone());
                            write_opfs(&record(&own), kept.to_string().as_bytes()).await
                        };
                        if let Err(why) = done.await {
                            crate::host::diag::warn!("the unsaved work is not kept: {why}");
                        }
                    }
                    (Some(None), Some(own)) => {
                        let _ = remove_opfs(&record(&own)).await;
                    }
                    _ => {}
                }
                for folder in gone {
                    let _ = remove_opfs(&record(&folder)).await;
                    locks::release(&lock_of(&folder));
                }
            }
        });
    }
}

fn lock<T>(held: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The record of the working folder `folder`.
fn record(folder: &str) -> String {
    format!("{folder}/{KEPT}")
}

/// The lock the working folder `folder` is held by.
fn lock_of(folder: &str) -> String {
    let name = folder.rsplit('/').next().unwrap_or(folder);
    format!("{TAB_LOCK}{name}")
}

/// **A working folder of the client's, held**, with the marker that says a tab
/// made it.
async fn folder() -> Result<String, String> {
    let name = format!(
        "client-{:012x}",
        (js_sys::Math::random() * 2f64.powi(48)) as u64
    );
    let folder = format!("{}/{name}", root().to_string_lossy());
    if !locks::taken(&lock_of(&folder)).await {
        return Err("the browser gave no lock".into());
    }
    write_opfs(&format!("{folder}/{MARKER}"), &[]).await?;
    Ok(folder)
}

/// **The working folders something was left in**, each taken where no tab
/// holds it, and whether one is held still.
async fn left() -> (Vec<Left>, bool) {
    let (mut found, mut held) = (Vec::new(), false);
    let root = root().to_string_lossy().into_owned();
    let Ok(listing) = list_opfs(&root).await else {
        return (found, held);
    };
    for entry in listing.entries.iter().filter(|entry| entry.dir) {
        let folder = format!("{root}/{}", entry.name);
        let (record, name) = (record(&folder), lock_of(&folder));
        if locks::holds(&name) || read_opfs(&record).await.is_err() {
            continue;
        }
        if !locks::taken(&name).await {
            held = true;
            continue;
        }
        // read once it is held: whoever held it may have let it go
        let kept = async {
            let kept = tried(&read_opfs(&record).await?)?;
            write_opfs(&record, kept.to_string().as_bytes()).await?;
            Ok::<Value, String>(kept)
        };
        match kept.await {
            Ok(kept) => found.push(Left {
                workspace: Workspace::taken(folder.into()),
                kept,
            }),
            Err(why) => {
                locks::release(&name);
                crate::host::diag::warn!("what was left unsaved in {folder} is not opened: {why}");
            }
        }
    }
    (found, held)
}

/// `ms` milliseconds waited for.
async fn wait(ms: i32) {
    let waited = js_sys::Promise::new(&mut |resolve, _reject| {
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(waited).await;
}

impl Recovery for PageRecovery {
    fn look(&mut self) {
        let (host, found) = (self.host, self.found.clone());
        wasm_bindgen_futures::spawn_local(async move {
            for again in [false, true] {
                if again {
                    wait(AGAIN_MS).await;
                }
                let (left, held) = left().await;
                if !left.is_empty() {
                    lock(&found).extend(left);
                    super::tell(host, WebEvent::HostEffects);
                }
                if !held {
                    return;
                }
            }
        });
    }

    fn found(&mut self) -> Vec<Left> {
        std::mem::take(&mut *lock(&self.found))
    }

    fn keep(&mut self, kept: Option<Value>) -> Result<(), String> {
        lock(&self.asked).keep = Some(kept);
        self.write();
        Ok(())
    }

    fn let_go(&mut self, workspace: Workspace) {
        let folder = workspace.path().to_string_lossy().into_owned();
        // its own drop is the applications' thread's, which can wait for the
        // storage; this one's folder goes with the next sweep
        std::mem::forget(workspace);
        lock(&self.asked).gone.push(folder);
        self.write();
    }
}
