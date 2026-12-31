//! **The suite's check of a page's working folder** (`crate::host::workspace`),
//! on a thread of the applications' build, as an application makes its own.

use wasm_bindgen::prelude::*;

/// What the suite's check of a working folder did: 0 while it runs, 1 while
/// it holds its folder, 3 once it let it go, 2 when a step failed.
static FOLDER_CHECKED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

static FOLDER: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

thread_local! {
    /// The thread the folder check spawned, to wake.
    static FOLDER_CHECK: std::cell::RefCell<Option<clausters_core::platform::threads::Spawned>> =
        const { std::cell::RefCell::new(None) };
}

/// **The suite's check of a page's working folder**: a thread finds a folder
/// no tab holds, makes a working folder (`crate::host::workspace`), which
/// sweeps that one, leaves a folder no tab made and holds its own by a Web
/// Lock, and holds it until [`apps_folder_check_wake`] wakes it to let it go.
#[wasm_bindgen]
pub fn apps_folder_check() -> Result<(), JsError> {
    use std::sync::atomic::Ordering;
    FOLDER_CHECKED.store(0, Ordering::Release);
    let spawned = clausters_core::platform::threads::spawn("folder-check", || {
        let held = (|| -> Result<crate::host::workspace::Workspace, String> {
            use crate::host::kept::KEPT;
            use crate::host::workspace::{MARKER, root};
            use clausters_core::platform::files;
            // one a tab made and left, and one no tab made
            let (left, theirs) = (root().join("check-left"), root().join("check-theirs"));
            let unsaved = root().join("check-unsaved");
            files::create_dir_all(&left)
                .and_then(|()| files::write(left.join(MARKER), []))
                .and_then(|()| files::create_dir_all(&theirs))
                .and_then(|()| files::create_dir_all(&unsaved))
                .and_then(|()| files::write(unsaved.join(MARKER), []))
                .and_then(|()| files::write(unsaved.join(KEPT), b"{}"))
                .map_err(|e| format!("a folder left behind: {e}"))?;
            let held = crate::host::workspace::Workspace::create("check")
                .map_err(|e| format!("the working folder: {e}"))?;
            if files::exists(&left) {
                return Err("the folder no tab holds was not swept".into());
            }
            // nor does a sweep take what a tab left unsaved
            if !files::exists(unsaved.join(KEPT)) {
                return Err("what a tab left unsaved was swept".into());
            }
            files::remove_dir_all(&unsaved).map_err(|e| format!("what was left unsaved: {e}"))?;
            if !files::exists(&theirs) {
                return Err("a folder no tab made was swept".into());
            }
            Ok(held)
        })();
        match held {
            Ok(held) => {
                if let Ok(mut folder) = FOLDER.lock() {
                    *folder = held.path().to_string_lossy().into_owned();
                }
                FOLDER_CHECKED.store(1, Ordering::Release);
                while FOLDER_CHECKED.load(Ordering::Acquire) == 1 {
                    std::thread::park();
                }
                drop(held);
                FOLDER_CHECKED.store(3, Ordering::Release);
            }
            Err(why) => {
                if let Ok(mut folder) = FOLDER.lock() {
                    *folder = why;
                }
                FOLDER_CHECKED.store(2, Ordering::Release);
            }
        }
    })
    .map_err(|e| JsError::new(&e.to_string()))?;
    FOLDER_CHECK.with(|c| *c.borrow_mut() = Some(spawned));
    Ok(())
}

/// Wakes the folder check's thread to let its folder go.
#[wasm_bindgen]
pub fn apps_folder_check_wake() {
    use std::sync::atomic::Ordering;
    let _ = FOLDER_CHECKED.compare_exchange(1, 4, Ordering::AcqRel, Ordering::Acquire);
    FOLDER_CHECK.with(|c| {
        if let Some(spawned) = c.borrow().as_ref() {
            spawned.unpark();
        }
    });
}

/// What the folder check did ([`apps_folder_check`]).
#[wasm_bindgen]
pub fn apps_folder_checked() -> u32 {
    FOLDER_CHECKED.load(std::sync::atomic::Ordering::Acquire)
}

/// The folder the check holds, or why it failed.
#[wasm_bindgen]
pub fn apps_folder() -> String {
    FOLDER.try_lock().map(|f| f.clone()).unwrap_or_default()
}
