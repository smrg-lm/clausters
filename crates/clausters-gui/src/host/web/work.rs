//! **The working folders a page's host makes in the browser's storage**: each
//! held by a lock named after it for as long as the tab lives, with the
//! marker that says a tab made it, so another tab sees it held and a sweep
//! takes only what a tab that went left.
//!
//! The page's own thread asks the storage with promises. The applications'
//! thread makes its folders through its file worker (`host::workspace`), by
//! the same names (`host::page_folders`).

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use js_sys::Promise;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::{JsFuture, future_to_promise};

use super::files::{list_opfs, read_opfs, remove_opfs, write_opfs};
use super::locks;
use crate::host::disk::long::Folder;
use crate::host::page_folders::{MARKER, TAB_LOCK, root};

/// What the folder of long plots is named, before a number of its own.
const PLOTS: &str = "plot-";

/// The lock the working folder `folder` is held by.
pub(super) fn lock_of(folder: &str) -> String {
    let name = folder.rsplit('/').next().unwrap_or(folder);
    format!("{TAB_LOCK}{name}")
}

/// A working folder's path, `prefix` and a number no other has.
fn named(prefix: &str) -> String {
    let n = (js_sys::Math::random() * 2f64.powi(48)) as u64;
    format!("{}/{prefix}{n:012x}", root().to_string_lossy())
}

/// Holds the working folder `folder` and makes it.
async fn hold(folder: &str) -> Result<(), String> {
    if !locks::taken(&lock_of(folder)).await {
        return Err("the browser gave no lock".into());
    }
    write_opfs(&format!("{folder}/{MARKER}"), &[]).await
}

/// **A working folder named after `prefix`, held**.
#[cfg(feature = "apps")]
pub(super) async fn folder(prefix: &str) -> Result<String, String> {
    let folder = named(prefix);
    hold(&folder).await?;
    Ok(folder)
}

thread_local! {
    /// The page's folder for long plots, and its being made: the first who
    /// writes in it makes it and the others wait for that.
    static PLOT: RefCell<Option<(String, Promise)>> = const { RefCell::new(None) };
    /// The folders made in it.
    static MADE: Cell<u64> = const { Cell::new(0) };
}

/// The page's folder for long plots and the promise of its being there.
fn plots() -> (String, Promise) {
    PLOT.with(|plot| {
        plot.borrow_mut()
            .get_or_insert_with(|| {
                let folder = named(PLOTS);
                let made = folder.clone();
                let ready = future_to_promise(async move {
                    sweep().await;
                    hold(&made).await.map_err(|why| JsValue::from_str(&why))?;
                    Ok(JsValue::UNDEFINED)
                });
                (folder, ready)
            })
            .clone()
    })
}

/// **A folder of the page's own for what it writes of one signal**, removed
/// when it is let go of. It is there once [`ready`] says so.
pub(super) fn plot_folder() -> Arc<Folder> {
    let n = MADE.replace(MADE.get() + 1);
    let path = format!("{}/{n}", plots().0);
    Folder::new(path.into(), |path| {
        let path = path.to_string_lossy().into_owned();
        wasm_bindgen_futures::spawn_local(async move {
            // what could not go goes with the tab's folder
            let _ = remove_opfs(&path).await;
        });
    })
}

/// Waits until files can be written in the page's folder for long plots.
pub(super) async fn ready() -> Result<(), String> {
    JsFuture::from(plots().1)
        .await
        .map(|_| ())
        .map_err(|why| why.as_string().unwrap_or_else(|| "no folder".into()))
}

/// **Removes the folders of long plots that tabs that went left**: only one
/// so named, with the marker in it, whose lock nobody holds.
async fn sweep() {
    let root = root().to_string_lossy().into_owned();
    let Ok(listing) = list_opfs(&root).await else {
        return;
    };
    for entry in listing.entries.iter().filter(|entry| entry.dir) {
        let folder = format!("{root}/{}", entry.name);
        let lock = lock_of(&folder);
        if !entry.name.starts_with(PLOTS)
            || locks::holds(&lock)
            || read_opfs(&format!("{folder}/{MARKER}")).await.is_err()
            || !locks::taken(&lock).await
        {
            continue;
        }
        let _ = remove_opfs(&folder).await;
        locks::release(&lock);
    }
}
