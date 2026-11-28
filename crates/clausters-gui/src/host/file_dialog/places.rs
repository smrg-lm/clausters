//! **The places a file dialog lists beside its chooser**: the root of the
//! storage, the user's folder where there is one, and the folders used
//! recently, each a press away.
//!
//! The folders used recently are the host's, not a dialog's: every dialog
//! the host presents shares one list ([`Recent`]), so a folder an
//! application saved in is offered by the next dialog any application
//! opens. A folder is used when something is chosen in it -- the folder of
//! the file opened or saved, or the folder chosen -- and the list keeps the
//! last few, the latest first. It lasts as long as the host does.

use std::sync::{Arc, Mutex};

use super::root_name;
use crate::host::files;

/// How many folders used recently a dialog lists.
pub const MOST_RECENT: usize = 6;

/// **The folders used recently**, the latest first, shared by every dialog
/// of one host.
pub type Recent = Arc<Mutex<Vec<String>>>;

/// **One place**: what it is called and the folder it goes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub path: String,
}

/// **Folder `folder` used**: first in the list, once, the oldest let go
/// past the most it keeps.
pub fn used(recent: &Recent, folder: &str) {
    let folder = folder.trim_end_matches(['/', '\\']);
    let folder = if folder.is_empty() { "/" } else { folder };
    let Ok(mut list) = recent.lock() else {
        return;
    };
    list.retain(|f| f != folder);
    list.insert(0, folder.to_string());
    list.truncate(MOST_RECENT);
}

/// **The user's folder**, natively: what the platform names home. A page's
/// storage has none.
fn home() -> Option<String> {
    if !files::STORAGE_IS_THE_DISK {
        return None;
    }
    ["HOME", "USERPROFILE"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|home| !home.is_empty())
}

/// **The places listed**: the root, the user's folder, then the folders
/// used recently that are neither, each called by its last name.
#[must_use]
pub fn places(recent: &Recent) -> Vec<Place> {
    let mut out = vec![Place {
        name: root_name().into(),
        path: "/".into(),
    }];
    if let Some(home) = home() {
        out.push(Place {
            name: "Home".into(),
            path: home,
        });
    }
    let list = recent.lock().map(|l| l.clone()).unwrap_or_default();
    for folder in list {
        if out.iter().any(|p| p.path == folder) {
            continue;
        }
        let name = std::path::Path::new(&folder)
            .file_name()
            .map_or_else(|| folder.clone(), |n| n.to_string_lossy().into_owned());
        out.push(Place { name, path: folder });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_used_goes_first_once_and_the_oldest_go() {
        let recent = Recent::default();
        for k in 0..MOST_RECENT + 2 {
            used(&recent, &format!("/takes/{k}"));
        }
        used(&recent, "/takes/3/");
        let list = recent.lock().unwrap().clone();
        assert_eq!(list.len(), MOST_RECENT);
        assert_eq!(list[0], "/takes/3", "first, once, without its slash");
        assert_eq!(list.iter().filter(|f| *f == "/takes/3").count(), 1);
        assert!(!list.contains(&"/takes/0".to_string()), "the oldest let go");
    }

    #[test]
    fn the_places_are_the_root_home_and_the_recent_folders_by_name() {
        let recent = Recent::default();
        used(&recent, "/takes/drums");
        used(&recent, "/");
        let places = places(&recent);
        assert_eq!(places[0].path, "/");
        let named: Vec<&str> = places.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(named.last(), Some(&"drums"));
        assert_eq!(
            places.iter().filter(|p| p.path == "/").count(),
            1,
            "the root once"
        );
    }
}
