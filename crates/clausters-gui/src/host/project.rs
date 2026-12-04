//! **The project a host is in** (`clausters_core::formats::project`): the one
//! it was started in, or the one a client told it since
//! ([`GUI_PROJECT`]) -- an editor opens a project after it started, and so
//! does a page.
//!
//! One project at a time, and the applications are in it: they share an
//! engine, so they share the project's defs. Changing it therefore closes
//! their windows, and with work unsaved in them it is asked as a quit is
//! ([`quit`](super::quit)), over what the applications hold. What a client
//! holds -- its own windows, and its documents -- is the client's, and stays.

use std::path::PathBuf;

use clausters_core::formats::project::Project;
use serde_json::json;

use super::apps::app_reply;
use super::protocol::{int_arg, string_arg};
use super::*;

/// **A change of project waiting for the question over it**: the project it
/// goes to, none for leaving the one there is, and who is answered.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Turning {
    to: Option<Project>,
    from: ClientId,
    seq: i32,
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
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        for window in self.audio_windows() {
            self.closed_by_user(window);
        }
        self.project = turning.to;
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
