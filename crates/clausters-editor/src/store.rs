//! **Where the editor keeps its configuration and its preferences**, by a
//! file's name: the configuration folder on the desktop, the page's local
//! storage in a page. Both answer at once, so what is kept is read and
//! written on the application's turn.

/// The text kept under `name`, if any.
pub fn read(name: &str) -> Option<String> {
    imp::read(name)
}

/// **What is kept under `name`, read as a `T`**: `None` when there is none.
/// One that does not read (a hand's slip, another version's) is copied aside,
/// under its name and `.unreadable`, since the next change writes over it.
pub fn kept_parsed<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    let text = read(name)?;
    match serde_json::from_str(&text) {
        Ok(value) => Some(value),
        Err(e) => {
            let aside = format!("{name}.unreadable");
            tracing::warn!("{name} does not read ({e}); it is kept as {aside}");
            if let Err(e) = write(&aside, &text) {
                tracing::warn!("{aside} was not written: {e}");
            }
            None
        }
    }
}

/// Keeps `text` under `name`. A unit test keeps nothing: the preferences in
/// that folder are the user's.
pub fn write(name: &str, text: &str) -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    imp::write(name, text)
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    pub fn read(name: &str) -> Option<String> {
        std::fs::read_to_string(crate::native::paths::config_dir().join(name)).ok()
    }

    pub fn write(name: &str, text: &str) -> Result<(), String> {
        let path = crate::native::paths::config_dir().join(name);
        clausters_core::platform::records::atomic_write(&path, text.as_bytes())
            .map_err(|e| e.to_string())
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    /// What a page's keys start with, so the editor's are its own.
    const PREFIX: &str = "clausters-editor:";

    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok().flatten()
    }

    pub fn read(name: &str) -> Option<String> {
        storage()?
            .get_item(&format!("{PREFIX}{name}"))
            .ok()
            .flatten()
    }

    pub fn write(name: &str, text: &str) -> Result<(), String> {
        let storage = storage().ok_or("The page keeps no local storage.")?;
        storage
            .set_item(&format!("{PREFIX}{name}"), text)
            .map_err(|_| "The page's local storage is full or refused.".to_string())
    }
}
