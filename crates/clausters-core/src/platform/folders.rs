//! **The platform's folders**: where the user's home is, and where a program
//! keeps its configuration, its data and its cache, as each platform names
//! them -- `$XDG_CONFIG_HOME` (or `~/.config`), `$XDG_DATA_HOME` (or
//! `~/.local/share`) and `$XDG_CACHE_HOME` (or `~/.cache`) on Linux,
//! `%APPDATA%` and `%LOCALAPPDATA%` on Windows, `~/Library/Application
//! Support` and `~/Library/Caches` on macOS.
//!
//! Every program of the project finds them here (the server's and the GUI
//! host's data directory, the configuration file, the working folders, the
//! code editor's folders, the file dialog's home), over the `dirs` crate, so
//! the platform's rules are written once and by the people who keep them. In
//! a page there is only its origin's storage, whose root is its data folder
//! and stands for the home the other two are in, laid out as on Linux:
//! `/.config` and `/.cache`, so a page keeps a program's files at the paths a
//! desktop does.
//!
//! A program's own name and its environment overrides
//! (`$CLAUSTERS_DATA_DIR`, `$CLAUSTERS_CONFIG`, `$CLAUSTERS_CACHE_DIR`) are
//! its callers'; [`data_dir`] is the one the server and the host share.

use std::path::PathBuf;

/// The user's home folder.
pub fn home() -> Option<PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    return dirs::home_dir();
    #[cfg(target_arch = "wasm32")]
    return None;
}

/// The platform's folder for programs' configuration; in a page,
/// `/.config` in its storage.
pub fn config() -> Option<PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    return dirs::config_dir();
    #[cfg(target_arch = "wasm32")]
    return Some(PathBuf::from("/.config"));
}

/// The platform's folder for programs' data.
pub fn data() -> Option<PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    return dirs::data_dir();
    #[cfg(target_arch = "wasm32")]
    return None;
}

/// The platform's folder for what a program can make again; in a page,
/// `/.cache` in its storage.
pub fn cache() -> Option<PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    return dirs::cache_dir();
    #[cfg(target_arch = "wasm32")]
    return Some(PathBuf::from("/.cache"));
}

/// Env var overriding the data directory (after an explicit path).
pub const DATA_DIR_ENV: &str = "CLAUSTERS_DATA_DIR";

/// **The data directory** the server's def store and the GUI host's store
/// share: an explicit path (`--data-dir`) wins, then `$CLAUSTERS_DATA_DIR`,
/// then `clausters` in the platform's data folder ([`data`]), and in a page the
/// root of its storage. `None` when nothing is given and the platform names no
/// data folder -- persistence is then disabled.
pub fn data_dir(explicit: Option<&str>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return Some(PathBuf::from(path));
    }
    if let Ok(path) = std::env::var(DATA_DIR_ENV)
        && !path.is_empty()
    {
        return Some(PathBuf::from(path));
    }
    if cfg!(target_arch = "wasm32") {
        return Some(PathBuf::from("/"));
    }
    data().map(|dir| dir.join("clausters"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_explicit_data_directory_wins() {
        assert_eq!(
            data_dir(Some("/srv/clausters")),
            Some(PathBuf::from("/srv/clausters"))
        );
    }

    /// The data directory is the platform's: on Windows it is under
    /// `%APPDATA%`, where it was `~/.local/share` on every platform.
    #[cfg(windows)]
    #[test]
    fn on_windows_the_data_directory_is_under_appdata() {
        let appdata = PathBuf::from(std::env::var("APPDATA").unwrap());
        if std::env::var_os(DATA_DIR_ENV).is_none() {
            assert_eq!(data_dir(None), Some(appdata.join("clausters")));
        }
    }

    /// On macOS it is under `~/Library/Application Support`.
    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_data_directory_is_under_application_support() {
        if std::env::var_os(DATA_DIR_ENV).is_none() {
            let home = home().unwrap();
            assert_eq!(
                data_dir(None),
                Some(home.join("Library/Application Support/clausters"))
            );
        }
    }
}
