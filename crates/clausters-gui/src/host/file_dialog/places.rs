//! **The places a file dialog lists beside its chooser**: the root of the
//! storage, the user's folder where there is one, and the folders used
//! recently, each a press away.
//!
//! The folders used recently are the host's list of what was used
//! (`host::recent`), shared by every dialog and every application's Open
//! Recent, so a folder an application saved in is offered by the next
//! dialog any application opens, in this run or the next. A folder is used
//! when something is chosen in it -- the file opened or saved, or the
//! folder chosen.

use super::root_name;
use crate::host::recent::{self, Shared};

/// **One place**: what it is called and the folder it goes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub path: String,
}

/// **The places listed**: the root, the user's folder, then the folders
/// used recently that are neither, each called by its last name.
#[must_use]
pub fn places(recent: &Shared) -> Vec<Place> {
    let mut out = vec![Place {
        name: root_name().into(),
        path: "/".into(),
    }];
    if let Some(home) = recent::users_folder() {
        out.push(Place {
            name: "Home".into(),
            path: home,
        });
    }
    let list = recent.lock().map(|mut l| l.folders()).unwrap_or_default();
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

/// **The folder used last**, where a dialog with nowhere else to start
/// starts.
#[must_use]
pub fn last(recent: &Shared) -> Option<String> {
    let mut held = recent.lock().ok()?;
    held.folders().into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_places_are_the_root_home_and_the_recent_folders_by_name() {
        let recent = Shared::default();
        recent.lock().unwrap().used("/takes/drums", true);
        recent.lock().unwrap().used("/", true);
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
