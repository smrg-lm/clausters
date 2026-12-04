//! **The places a file dialog lists beside its chooser**: the folder of the
//! project the host is in, the root of the storage, the user's folder where there is one, and the folders used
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

/// What a folder is called: its last name.
fn named(folder: String) -> Place {
    let name = std::path::Path::new(&folder)
        .file_name()
        .map_or_else(|| folder.clone(), |n| n.to_string_lossy().into_owned());
    Place { name, path: folder }
}

/// **The places listed**: the project's folder, the root, the user's folder,
/// then the folders used recently that are none of them.
#[must_use]
pub fn places(recent: &Shared) -> Vec<Place> {
    let (project, list) = recent
        .lock()
        .map(|mut l| (l.project().map(str::to_string), l.folders()))
        .unwrap_or_default();
    let mut out: Vec<Place> = project.map(named).into_iter().collect();
    out.push(Place {
        name: root_name().into(),
        path: "/".into(),
    });
    if let Some(home) = recent::users_folder() {
        out.push(Place {
            name: "Home".into(),
            path: home,
        });
    }
    for folder in list {
        if out.iter().any(|p| p.path == folder) {
            continue;
        }
        out.push(named(folder));
    }
    out
}

/// **Where a dialog with nowhere else to start starts** ([`Recent::start`]).
///
/// [`Recent::start`]: crate::host::recent::Recent::start
#[must_use]
pub fn start(recent: &Shared) -> Option<String> {
    recent.lock().ok()?.start()
}

/// [`start`], where the host is in a project.
#[must_use]
pub fn in_project(recent: &Shared) -> Option<String> {
    let mut held = recent.lock().ok()?;
    held.project()?;
    held.start()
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

    /// **The project is the first place, and where a dialog starts** until the
    /// hand uses another folder; with none the places are as they were.
    #[test]
    fn the_project_is_the_first_place_and_the_start() {
        let recent = Shared::default();
        recent.lock().unwrap().used("/takes/drums/kick.wav", false);
        assert_eq!(start(&recent).as_deref(), Some("/takes/drums"));
        recent
            .lock()
            .unwrap()
            .set_project(Some("/work/piece/".into()));
        let first = &places(&recent)[0];
        assert_eq!((&*first.name, &*first.path), ("piece", "/work/piece"));
        assert_eq!(start(&recent).as_deref(), Some("/work/piece"));
        recent
            .lock()
            .unwrap()
            .used("/work/piece/audio/a.wav", false);
        assert_eq!(start(&recent).as_deref(), Some("/work/piece/audio"));
        recent.lock().unwrap().set_project(None);
        assert_eq!(places(&recent)[0].path, "/");
    }
}
