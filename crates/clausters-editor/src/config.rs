//! **The application's persistent configuration** (`config.json`, kept by
//! [`store`](crate::store)): the active environment, the pip install source,
//! the documentation folder.

use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    /// Name of the virtual environment the session uses; `None` = the system Python.
    pub active_env: Option<String>,
    /// The global install source of earlier versions; each environment now keeps
    /// its own (envs.rs). Only used for environments created before that change.
    pub install_source: String,
    /// Markdown documentation folder; `None` = the one that comes with the editor.
    pub docs_dir: Option<String>,
    /// **The startup code as it was kept before it was a file of its own**
    /// (`startup.py`, `startup.mjs`): read once, written to that file and
    /// dropped (`App::migrate_startup`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_code: Option<String>,
}

static CONFIG: Mutex<Option<Config>> = Mutex::new(None);

const NAME: &str = "config.json";

fn load() -> Config {
    crate::store::kept_parsed(NAME).unwrap_or_default()
}

fn save(config: &Config) -> Result<(), String> {
    let json = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    crate::store::write(NAME, &json)
}

/// A copy of the current configuration.
pub fn get() -> Config {
    CONFIG
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(load)
        .clone()
}

/// Changes the configuration and saves it to disk.
pub fn update(change: impl FnOnce(&mut Config)) -> Result<Config, String> {
    let mut guard = CONFIG.lock().unwrap_or_else(PoisonError::into_inner);
    let config = guard.get_or_insert_with(load);
    change(config);
    save(config)?;
    Ok(config.clone())
}
