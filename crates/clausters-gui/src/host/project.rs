//! **The project a host is in** (`clausters_core::formats::project`): the one
//! it was started in, or the one a client told it since
//! ([`GUI_PROJECT`]) -- an editor opens a project after it started, and so
//! does a page.
//!
//! One project at a time, and the applications are in it: they share an
//! engine, so they share the project's defs. Changing it therefore closes
//! their windows, and with work unsaved in them it is asked as a quit is
//! ([`quit`]), over what the applications hold and what the client that
//! quits the application declared, whose documents go with the project too
//! (an editor's files: it closes them when it is told where the host went).
//! What another client holds -- its own windows, and its documents -- is
//! the client's, and stays.
//!
//! **A project is held by one program at a time** ([`holder`]): a host that
//! holds projects asks to hold one before it starts or goes there, and one
//! another program holds is not gone to, that program being asked to the
//! front.

use std::io;
use std::path::PathBuf;

use clausters_core::formats::project::{Data, Project};
use serde_json::{Map, json};

use super::apps::app_reply;
use super::holder::{Answer, Holders};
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
    /// before anything opened. A project another program holds is not
    /// started in: that program is asked to the front, the host is in none,
    /// and why is answered.
    pub fn set_project(&mut self, project: Option<Project>) -> Result<(), String> {
        if let Some(folder) = self.project_folder()
            && let Some(holders) = self.holders.as_mut()
        {
            holders.release(&folder);
        }
        let held = match (&project, self.holders.as_mut()) {
            (Some(project), Some(holders)) => holders.hold(&folder_of(project)),
            _ => Answer::Held,
        };
        let refused = match held {
            Answer::Elsewhere(why) => Some(why),
            Answer::Held | Answer::Waiting => None,
        };
        self.project = project.filter(|_| refused.is_none());
        self.place_project();
        refused.map_or(Ok(()), Err)
    }

    /// **Holds the projects this host is in where `holders` keeps them**,
    /// from now on: what a program that keeps what a project was left as
    /// does before it starts in one ([`holder`]).
    pub fn hold_projects(&mut self, holders: Box<dyn Holders>) {
        self.holders = Some(holders);
    }

    /// **What wakes this host's loop** when a hold is answered or another
    /// program asks it to the front: its front's.
    pub fn wake_holders(&mut self, wake: super::holder::Wake) {
        if let Some(holders) = self.holders.as_mut() {
            holders.wake_with(wake);
        }
    }

    /// Window `def` came to the front: the one brought forward again when
    /// another program asks.
    pub(crate) fn came_forward(&mut self, def: i32) {
        self.last_active = Some(def);
    }

    /// **What the holds said since the loop last asked**: a change of
    /// project waiting for its hold goes on or is refused, and a program that
    /// tried to open the project brings this one's window to the front.
    pub(super) fn poll_holders(&mut self) {
        let Some(holders) = self.holders.as_mut() else {
            return;
        };
        let forward = holders.asked_forward();
        let answered = holders.answered();
        if forward {
            let window = self
                .dock_tour
                .0
                .or(self.last_active)
                .filter(|w| self.window_defs.contains_key(w))
                .or_else(|| self.window_defs.keys().next().copied());
            if let Some(window) = window {
                self.pending_effects.push(HostEffect::Raise(window));
            }
        }
        for (folder, answer) in answered {
            let wanted = self
                .holding
                .as_ref()
                .is_some_and(|t| t.to.as_ref().map(folder_of).as_deref() == Some(&folder));
            if !wanted {
                // a hold nobody waits for any more is let go of
                if answer == Answer::Held
                    && let Some(holders) = self.holders.as_mut()
                {
                    holders.release(&folder);
                }
                continue;
            }
            let Some(turning) = self.holding.take() else {
                continue;
            };
            let mut effects = Vec::new();
            self.held_then_turn(turning, answer, &mut effects);
            self.pending_effects.extend(effects);
        }
    }

    /// **A change of project, its hold answered**: asked about as a quit is
    /// and then made, or refused, or waiting for the answer.
    fn held_then_turn(&mut self, turning: Turning, held: Answer, effects: &mut Vec<HostEffect>) {
        match held {
            Answer::Held => {
                self.turning = Some(turning);
                self.ask_before_turning(effects);
            }
            Answer::Waiting => self.holding = Some(turning),
            Answer::Elsewhere(why) => effects.push(HostEffect::Send {
                to: turning.from,
                msg: app_reply(turning.seq, Err(("command".into(), why))),
            }),
        }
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
        #[cfg_attr(
            not(any(not(target_arch = "wasm32"), feature = "apps")),
            allow(unused_mut) // a page with no application has no panel
        )]
        let mut panels = before
            .as_ref()
            .and_then(|entry| entry["panels"].as_object().cloned())
            .unwrap_or_default();
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        for window in self.audio_windows() {
            if let Some((app, kept)) = self.panels_of(window) {
                panels.insert(app.into(), kept);
            }
        }
        let mut entry = Map::new();
        if !windows.is_empty() {
            entry.insert("windows".into(), Value::Array(windows));
        }
        if !panels.is_empty() {
            entry.insert("panels".into(), Value::Object(panels));
        }
        if !documents.is_empty() {
            entry.insert("documents".into(), Value::Object(documents));
        }
        let entry = (!entry.is_empty()).then_some(Value::Object(entry));
        self.projects.keep(&folder, HOST_ENTRY, entry, save);
    }

    /// **How the panels of application window `window` stand**, by their
    /// names ([`crate::host::dock::Dock::kept`]), with the application's
    /// name: what the project keeps for the next window of it. `None` for a
    /// window with no dock.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(crate) fn panels_of(&self, window: i32) -> Option<(&'static str, Value)> {
        let app = self.app_of(window)?;
        let dock = self
            .window_def(window)?
            .descendants()
            .find_map(|w| match &w.kind {
                WidgetKind::Dock { dock } => crate::host::dock::within::of(dock.as_ref()),
                _ => None,
            })?;
        Some((app, dock.kept()))
    }

    /// **Application window `window` is going**: how its panels stand is
    /// kept in the project's entry for the next window of its application,
    /// written with the next save of the entry.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(crate) fn note_panels(&mut self, window: i32) {
        let (Some(folder), Some((app, kept))) = (self.project_folder(), self.panels_of(window))
        else {
            return;
        };
        let mut entry = self
            .projects
            .entry(&folder, HOST_ENTRY)
            .and_then(|entry| entry.as_object().cloned())
            .unwrap_or_default();
        let panels = entry
            .entry("panels")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(panels) = panels.as_object_mut() {
            panels.insert(app.into(), kept);
        }
        self.projects
            .keep(&folder, HOST_ENTRY, Some(Value::Object(entry)), false);
    }

    /// **Application window `window`, drawn the first time, finds its panels
    /// as the last window of its application in the project left them**.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(crate) fn lay_panels(&mut self, window: i32) {
        let Some(app) = self.app_of(window) else {
            return;
        };
        let Some(folder) = self.project_folder() else {
            return;
        };
        let Some(kept) = self
            .projects
            .entry(&folder, HOST_ENTRY)
            .and_then(|entry| entry["panels"].get(app).cloned())
        else {
            return;
        };
        let Some(tree) = self.window_defs.get_mut(&window) else {
            return;
        };
        /// The dock inside `widget`'s subtree.
        fn dock_in(widget: &mut Widget) -> Option<&mut crate::host::dock::Dock> {
            if let WidgetKind::Dock { dock } = &mut widget.kind {
                return crate::host::dock::within::of_mut(dock.as_mut());
            }
            widget.children.iter_mut().find_map(dock_in)
        }
        if let Some(dock) = dock_in(tree) {
            dock.lay(&kept);
        }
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
        if self.quit.is_some() || self.holding.is_some() {
            let why = if self.quit.is_some() {
                "the host is asking about unsaved work"
            } else {
                "the host is going to another project"
            };
            return effects.push(HostEffect::Reply(app_reply(
                seq,
                Err(("command".into(), why.into())),
            )));
        }
        let root = |project: &Option<Project>| project.as_ref().map(|p| p.root().to_path_buf());
        if root(&to) == root(&self.project) {
            return self.answer_project(from, seq, effects);
        }
        let held = match (&to, self.holders.as_mut()) {
            (Some(project), Some(holders)) => holders.hold(&folder_of(project)),
            _ => Answer::Held,
        };
        self.held_then_turn(Turning { to, from, seq }, held, effects);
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
        // the project left is another program's to hold
        if let Some(folder) = self.project_folder()
            && let Some(holders) = self.holders.as_mut()
        {
            holders.release(&folder);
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
    /// The project it was going to, held for it, is let go of.
    pub(super) fn stay_in_project(&mut self, effects: &mut Vec<HostEffect>) {
        if let Some(turning) = self.turning.take() {
            if let Some(to) = &turning.to
                && let Some(holders) = self.holders.as_mut()
            {
                holders.release(&folder_of(to));
            }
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

/// The folder of `project`, as holds and the projects' entries name it.
fn folder_of(project: &Project) -> String {
    project.root().to_string_lossy().into_owned()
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
