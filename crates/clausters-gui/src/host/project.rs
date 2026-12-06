//! **The project a host is in** (`clausters_core::formats::project`): the one
//! it was started in, or the one a client told it since
//! ([`GUI_PROJECT`]) -- an editor opens a project after it started, and so
//! does a page.
//!
//! One project at a time, and the applications are in it: they share an
//! engine, so they share the project's defs. Changing it therefore closes
//! their windows, and with work unsaved in them it is asked as a quit is
//! ([`quit`]), over what the applications hold. What a client
//! holds -- its own windows, and its documents -- is the client's, and stays.

use std::io;
use std::path::PathBuf;

use clausters_core::formats::project::{Data, Project};
use serde_json::{Map, json};

use super::apps::app_reply;
use super::protocol::{int_arg, string_arg};
use super::remember::{HOST_ENTRY, Projects};
use super::*;

/// **A change of project waiting for the question over it**: the project it
/// goes to, none for leaving the one there is, and who is answered.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Turning {
    to: Option<Project>,
    from: ClientId,
    seq: i32,
}

/// **What opens the store of the named GuiDefs** over some data folders, the
/// first one written: the disk's (`native::store`), or the page's
/// (`web::store`).
pub type OpenStore = Box<dyn Fn(&[PathBuf]) -> io::Result<Box<dyn DefStore>> + Send>;

/// Where a host keeps its defs: what its program was told of its data folders,
/// and what opens the GuiDefs' store over them ([`Host::keep_defs`]).
pub(super) struct Kept {
    data: Data,
    open: OpenStore,
}

impl Host {
    /// The project this host is in.
    pub fn project(&self) -> Option<&Project> {
        self.project.as_ref()
    }

    /// **Starts the host in `project`**, or in none: what its program found
    /// before anything opened.
    pub fn set_project(&mut self, project: Option<Project>) {
        self.project = project;
        self.place_project();
    }

    /// **Keeps what each project was left as in `projects`**, and, with
    /// `reopen`, opens again the applications' windows that were open over
    /// the project the host is in: what its program does once, as it starts.
    pub fn keep_projects(&mut self, projects: Projects, reopen: bool) {
        self.projects = projects;
        if reopen {
            self.open_project_windows();
        }
    }

    /// The folder of the project the host is in, as the projects' entries
    /// name it.
    fn project_folder(&self) -> Option<String> {
        let project = self.project.as_ref()?;
        Some(project.root().to_string_lossy().into_owned())
    }

    /// `/gui_keep <seq> <key> [json]` ([`GUI_KEEP`]).
    pub(super) fn on_keep(
        &mut self,
        args: &[OscType],
        from: ClientId,
        effects: &mut Vec<HostEffect>,
    ) {
        let (Some(seq), Some(key)) = (int_arg(args, 0), string_arg(args, 1)) else {
            return diag::warn!("{from}: {GUI_KEEP} needs a seq and a key");
        };
        let answer = match self.project_folder() {
            None => Err(("command".into(), "the host is in no project".into())),
            Some(folder) => match string_arg(args, 2).map(serde_json::from_str::<Value>) {
                None => Ok(json!({"entry": self.projects.entry(&folder, key)})),
                Some(Ok(entry)) => {
                    let entry = (!entry.is_null()).then_some(entry);
                    self.projects.keep(&folder, key, entry, true);
                    Ok(json!({}))
                }
                Some(Err(e)) => Err(("value".into(), format!("the entry is no JSON: {e}"))),
            },
        };
        effects.push(HostEffect::Reply(app_reply(seq, answer)));
    }

    /// **The applications' windows open over the project now**, in the order
    /// they opened, kept as the host's own entry of it with what their
    /// documents kept where the files have no room for it, by path. A window
    /// over no file is not kept, nor one closing as the host leaves the
    /// project. `save` writes it now; without, it is written with the next
    /// that does (a window closed, the project left, the host ended).
    pub(crate) fn keep_project_windows(&mut self) {
        self.note_project_windows(true);
    }

    /// [`Host::keep_project_windows`], written now or with the next.
    pub(crate) fn note_project_windows(&mut self, save: bool) {
        let Some(folder) = self.project_folder() else {
            return;
        };
        let before = self.projects.entry(&folder, HOST_ENTRY);
        #[cfg_attr(
            not(any(not(target_arch = "wasm32"), feature = "apps")),
            allow(unused_mut) // a page with no application adds no document
        )]
        let mut documents = before
            .as_ref()
            .and_then(|entry| entry["documents"].as_object().cloned())
            .unwrap_or_default();
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        let windows: Vec<Value> = self
            .project_windows()
            .into_iter()
            .filter(|window| !self.leaving.contains(window))
            .filter_map(|window| {
                let app = self.app_of(window)?;
                let path = self.held_path(window)?;
                if let Some(state) = self.told_kept.get(&window).filter(|s| !s.is_empty()) {
                    documents.insert(path.clone(), Value::Object(state.clone()));
                }
                Some(json!({"app": app, "path": path}))
            })
            .collect();
        #[cfg(not(any(not(target_arch = "wasm32"), feature = "apps")))]
        let windows: Vec<Value> = Vec::new();
        let mut entry = Map::new();
        if !windows.is_empty() {
            entry.insert("windows".into(), Value::Array(windows));
        }
        if !documents.is_empty() {
            entry.insert("documents".into(), Value::Object(documents));
        }
        let entry = (!entry.is_empty()).then_some(Value::Object(entry));
        self.projects.keep(&folder, HOST_ENTRY, entry, save);
    }

    /// The file window `window` holds, as its page's tab says it.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    fn held_path(&self, window: i32) -> Option<String> {
        let path = self.registry.get(window)?.props.get("dock_tip")?.as_str()?;
        (!path.is_empty()).then(|| path.to_string())
    }

    /// **What the document at `path` kept in the project**, where its file
    /// has no room for it: handed to a window drawn over it the first time.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(crate) fn kept_by_path(&mut self, path: &str) -> Option<Value> {
        let folder = self.project_folder()?;
        let entry = self.projects.entry(&folder, HOST_ENTRY)?;
        entry["documents"].get(path).cloned()
    }

    /// **The applications' windows that were open over the project, open
    /// again**, each over its file; what its document kept comes by its path
    /// as it is drawn. A file that is gone is left out, and said.
    pub(super) fn open_project_windows(&mut self) {
        let Some(folder) = self.project_folder() else {
            return;
        };
        let Some(entry) = self.projects.entry(&folder, HOST_ENTRY) else {
            return;
        };
        let windows = entry["windows"].as_array().cloned().unwrap_or_default();
        // a page's host with no application has none to open again
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        for window in windows {
            let (Some(app), Some(path)) = (window["app"].as_str(), window["path"].as_str()) else {
                continue;
            };
            #[cfg(not(target_arch = "wasm32"))]
            if !std::path::Path::new(path).exists() {
                diag::warn!("{path} is gone: its {app} window is not opened again");
                continue;
            }
            if let Err(why) = self.open_app_at(app, path) {
                diag::warn!("{path} did not open in the {app} application: {why}");
            }
        }
        #[cfg(not(any(not(target_arch = "wasm32"), feature = "apps")))]
        if !windows.is_empty() {
            diag::warn!("this host holds no application: the project's windows are not opened");
        }
    }

    /// **The file dialogs start in the project**, and list it first
    /// ([`recent`]).
    pub(super) fn place_project(&self) {
        if let Ok(mut recent) = self.recent.lock() {
            let root = self.project.as_ref().map(|p| p.root());
            recent.set_project(root.map(|r| r.to_string_lossy().into_owned()));
        }
    }

    /// **Keeps the named GuiDefs, and plays the defs kept beside them**: the
    /// ones in the project's `defs/` over the user's, in the folders `data`
    /// says, from now on and in whatever project the host goes to. The defs are
    /// the applications' engine's, and the GuiDefs the host's, through the store
    /// `open` opens.
    pub fn keep_defs(&mut self, data: Data, open: OpenStore) {
        self.kept = Some(Kept { data, open });
        self.open_stores();
    }

    /// The data folders of the project the host is in, the one written first;
    /// none where it keeps no defs.
    pub(super) fn data_folders(&self) -> Vec<PathBuf> {
        self.kept
            .as_ref()
            .map(|kept| kept.data.layers(self.project.as_ref()))
            .unwrap_or_default()
    }

    /// What the applications have of the project the host is in.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(super) fn in_project(&self) -> super::audio_app::InProject {
        super::audio_app::InProject {
            defs: self.data_folders(),
            root: self.project.as_ref().map(|p| p.root().to_path_buf()),
        }
    }

    /// What is kept in the project's folder, opened over the one it is in now:
    /// the GuiDefs, and the defs of the applications' engine.
    fn open_stores(&mut self) {
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        {
            let project = self.in_project();
            if let Some(audio) = self.audio.as_mut() {
                audio.set_project(project);
            }
        }
        let folders = self.data_folders();
        let Some(kept) = &self.kept else {
            return;
        };
        self.store = match (kept.open)(&folders) {
            Ok(store) => {
                diag::info!("GuiDefs kept in {}", folders[0].display());
                Some(store)
            }
            Err(e) => {
                diag::warn!("no GuiDef is kept: {e}");
                None
            }
        };
    }

    /// `/gui_project <seq> [folder]` ([`GUI_PROJECT`]).
    pub(super) fn on_project(
        &mut self,
        args: &[OscType],
        from: ClientId,
        effects: &mut Vec<HostEffect>,
    ) {
        let Some(seq) = int_arg(args, 0) else {
            return diag::warn!("{from}: {GUI_PROJECT} needs a seq");
        };
        let to = match string_arg(args, 1) {
            None => return self.answer_project(from, seq, effects),
            Some("") => None,
            Some(folder) => match project_at(folder) {
                Ok(project) => Some(project),
                Err(why) => {
                    return effects.push(HostEffect::Reply(app_reply(
                        seq,
                        Err(("value".into(), why)),
                    )));
                }
            },
        };
        if self.quit.is_some() {
            let why = "the host is asking about unsaved work";
            return effects.push(HostEffect::Reply(app_reply(
                seq,
                Err(("command".into(), why.into())),
            )));
        }
        let root = |project: &Option<Project>| project.as_ref().map(|p| p.root().to_path_buf());
        if root(&to) == root(&self.project) {
            return self.answer_project(from, seq, effects);
        }
        self.turning = Some(Turning { to, from, seq });
        self.ask_before_turning(effects);
    }

    /// Nothing is left to lose: the applications' windows close, each told as
    /// when a person closes it, and the host is in the other project.
    pub(super) fn turn_project(&mut self, turning: Turning, effects: &mut Vec<HostEffect>) {
        // what was open over the project is its entry, and none of it is the
        // next project's
        self.keep_project_windows();
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        for window in self.audio_windows() {
            self.leaving.insert(window);
            self.closed_by_user(window);
        }
        self.project = turning.to;
        // one opened by hand is offered by the next run
        if let Some(project) = &self.project {
            self.used(&project.root().to_string_lossy(), true);
        }
        self.place_project();
        self.open_stores();
        self.open_project_windows();
        self.answer_project(turning.from, turning.seq, effects);
    }

    /// The question was called off: the host stays where it is, and says so.
    pub(super) fn stay_in_project(&mut self, effects: &mut Vec<HostEffect>) {
        if let Some(turning) = self.turning.take() {
            self.answer_project(turning.from, turning.seq, effects);
        }
    }

    /// The folder this host is in, told to `to`.
    fn answer_project(&self, to: ClientId, seq: i32, effects: &mut Vec<HostEffect>) {
        let root = self.project.as_ref().map(|p| p.root().to_string_lossy());
        effects.push(HostEffect::Send {
            to,
            msg: app_reply(seq, Ok(json!({ "root": root }))),
        });
    }
}

/// The project at `folder`, or why there is none. A page's own thread cannot
/// wait for its storage, so its client read the folder before naming it.
fn project_at(folder: &str) -> Result<Project, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use clausters_core::formats::project;
        let place =
            project::Place::find_with(&project::Choice::Folder(PathBuf::from(folder)), None, &[])?;
        place
            .project
            .ok_or_else(|| format!("{folder} is no project"))
    }
    #[cfg(target_arch = "wasm32")]
    Ok(Project::told(PathBuf::from(folder)))
}
