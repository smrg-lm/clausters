//! **Quitting is the application's act, asked once, by the host**
//! (`clausters_apps::quitting`).
//!
//! The close of the dock's window is one request, never a close per pane,
//! and it goes one way whoever closes it -- the desktop's close, a page left,
//! a script's `{"verb": "close"}`, an application's File > Quit:
//!
//! - **The host always knows what would be lost.** The applications it holds
//!   say their unsaved documents whenever that changes, and a client that
//!   said it quits the application (`{"verb": "own_quit"}` on [`GUI_DOCK`])
//!   declares its own (`{"verb": "own_unsaved", "unsaved": [...]}`), each by
//!   its title and the window that shows it. That client is told the
//!   applications' list as it changes ([`GUI_DOCK_UNSAVED`]), so a page asked
//!   to unload knows at once.
//! - **With nothing to lose, the application ends.** With something, the
//!   host asks one question over all of it, in a window of its own along the
//!   dock's edge, which stands over whatever page is shown: the documents,
//!   each with a box to tick, and Don't save, Cancel and the save of the
//!   ticked ones ([`asked`]).
//! - **They go in the order of the tabs, from the one on screen**
//!   ([`Dock::tour`](super::dock::Dock::tour)), in the question and in the
//!   saving: one at a time, each shown as it is saved, through its holder's
//!   own Save. One that was not saved -- the place to write it not given, a
//!   disk that refused -- calls the quit off, its document in view.
//! - **It ends with nothing left to lose** but what was left unticked, which
//!   is held until then. Work that appeared meanwhile is asked about again.
//!   The end is the client's `{"do": "quit"}` when there is one -- it
//!   remembers what it keeps and ends the program -- or every window closed
//!   when there is none.
//!
//! What would be lost is also kept while the application runs, against an
//! end nobody asked for ([`super::recovery`]): from `own_quit` on, and until
//! a quit ends.
//!
//! As a window's `ask_close` does, a second close while the first is
//! unanswered ends it anyway: an owner that stopped answering cannot keep
//! the application open. One while the documents are being saved asks again,
//! since the question was answered and what it waits for is the hand.

use serde_json::{Value, json};

use super::*;

#[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
mod asked;
#[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
pub(crate) use asked::Question;

/// **What the close of the dock's window does**, as [`Host::dock_close`]
/// decides it: the front carries it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockClose {
    /// Each pane closes as its own close does: no application asked.
    Panes,
    /// Every window closes, nothing asked: the application quits.
    All,
    /// The application was asked; its answer decides.
    Asked,
}

/// **A quit under way.**
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Quitting {
    /// The question is up, unanswered.
    Asked,
    /// The ticked documents are being saved, one at a time.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    Saving(asked::Saving),
    /// The client that quits the application was told to end, and has not
    /// yet.
    Ending,
}

/// **Who holds a document**, and saves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Holder {
    /// The client that quits the application.
    Client,
    /// An application this host holds.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    Application,
}

/// **One document a quit would lose work in.**
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unsaved {
    /// Who saves it.
    pub holder: Holder,
    /// The window that shows it: every application's, and a client's where
    /// it says one.
    pub window: Option<i32>,
    /// Which of its files, for a window that holds several.
    pub file: Option<i64>,
    /// What it is called.
    pub title: String,
}

impl Unsaved {
    /// A client's document as it declares it: its title, or
    /// `{"window", "title"}` with the window that shows it.
    fn declared(said: &Value) -> Option<Unsaved> {
        let title = said.as_str().or_else(|| said["title"].as_str())?;
        Some(Unsaved {
            holder: Holder::Client,
            window: said["window"].as_i64().and_then(|w| i32::try_from(w).ok()),
            file: None,
            title: title.to_string(),
        })
    }
}

impl Host {
    /// **The dock's window was asked to close** -- by the desktop, or a
    /// script's `{"verb": "close"}`: what to do, by what would be lost.
    pub fn dock_close(&mut self, effects: &mut Vec<HostEffect>) -> DockClose {
        if self.turning.is_some() {
            // the question over a change of project gives way to the quit's
            self.drop_question(effects);
            self.call_off(effects);
        }
        if matches!(self.quit, Some(Quitting::Asked | Quitting::Ending)) {
            // asked once and not answered: it goes anyway
            self.quit = None;
            self.drop_question(effects);
            self.end_keeping();
            return DockClose::All;
        }
        if self.quitter.is_none() && !self.holds_applications() {
            return DockClose::Panes;
        }
        self.drop_question(effects);
        self.ask_or_end(&[], effects)
    }

    /// **The same question over a change of project** ([`project`]),
    /// which the applications' windows alone go by; or the change, with
    /// nothing to lose.
    pub(super) fn ask_before_turning(&mut self, effects: &mut Vec<HostEffect>) {
        self.ask_or_end(&[], effects);
    }

    /// What was asked about is not done, and whoever waits for it is told.
    fn call_off(&mut self, effects: &mut Vec<HostEffect>) {
        self.quit = None;
        self.stay_in_project(effects);
    }

    /// **The question over everything a quit would lose**, ticked but for
    /// `let_go`, or the end with nothing to lose.
    fn ask_or_end(&mut self, let_go: &[Unsaved], effects: &mut Vec<HostEffect>) -> DockClose {
        let work = self.would_lose();
        if work.is_empty() {
            return self.end_quit(effects);
        }
        self.quit = Some(Quitting::Asked);
        self.ask_question(work, let_go, effects);
        DockClose::Asked
    }

    /// **Every document a quit would lose work in**, the client's and the
    /// applications', in the order of the dock's tabs from the one on screen;
    /// what no tab shows goes last.
    fn would_lose(&self) -> Vec<Unsaved> {
        // a change of project closes the applications' windows and the
        // documents of the client that quits the application, which are the
        // project's as the windows are (an editor's files); a script's stay
        let own = self.quitter.map(|_| self.declared.iter());
        let mut work: Vec<Unsaved> = own
            .into_iter()
            .flatten()
            .chain(&self.at_risk)
            .cloned()
            .collect();
        let tour = &self.dock_tour.1;
        work.sort_by_key(|doc| {
            doc.window
                .and_then(|w| tour.iter().position(|&pane| pane == w))
                .unwrap_or(usize::MAX)
        });
        work
    }

    /// **The dock's layout moved, or the keyboard in it**: the order its tabs
    /// are gone over in, kept for a quit to read.
    pub fn note_dock(&mut self, dock: &dock::Dock, moved: bool) {
        if moved || self.dock_tour.0 != dock.focused() {
            self.dock_tour = (dock.focused(), dock.tour());
        }
    }

    /// **The quit ends**: the client that quits the application is told to,
    /// and ends it as its own end needs; with none, every window closes.
    fn end_quit(&mut self, effects: &mut Vec<HostEffect>) -> DockClose {
        if let Some(turning) = self.turning.take() {
            self.quit = None;
            self.turn_project(turning, effects);
            return DockClose::Asked;
        }
        self.end_keeping();
        match self.quitter {
            Some(to) => {
                self.quit = Some(Quitting::Ending);
                effects.push(HostEffect::Send {
                    to,
                    msg: OscMessage {
                        addr: GUI_DOCK_QUIT.into(),
                        args: vec![OscType::String(json!({"do": "quit"}).to_string())],
                    },
                });
                DockClose::Asked
            }
            None => {
                self.quit = None;
                DockClose::All
            }
        }
    }

    /// Whether this host holds an application's window.
    fn holds_applications(&self) -> bool {
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        {
            self.audio.as_ref().is_some_and(|audio| audio.has_windows())
        }
        #[cfg(all(target_arch = "wasm32", not(feature = "apps")))]
        false
    }

    /// **What the applications would lose, as they said it changed**: kept,
    /// and told to the client that quits the application.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(super) fn unsaved_said(&mut self, work: Vec<Unsaved>, effects: &mut Vec<HostEffect>) {
        self.at_risk = work;
        self.tell_unsaved(effects);
    }

    /// Whether an application would lose anything now.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(super) fn apps_would_lose(&self) -> bool {
        !self.at_risk.is_empty()
    }

    /// The applications' unsaved documents told to the client that quits
    /// the application ([`GUI_DOCK_UNSAVED`]).
    fn tell_unsaved(&self, effects: &mut Vec<HostEffect>) {
        if let Some(to) = self.quitter {
            effects.push(HostEffect::Send {
                to,
                msg: OscMessage {
                    addr: GUI_DOCK_UNSAVED.into(),
                    args: vec![OscType::String(
                        json!({"unsaved": self.listed()}).to_string(),
                    )],
                },
            });
        }
    }

    /// The applications' unsaved documents, as the wire lists them.
    fn listed(&self) -> Vec<Value> {
        self.at_risk
            .iter()
            .map(|doc| json!({"window": doc.window, "title": doc.title}))
            .collect()
    }

    /// **A dock call about quitting**, answered here rather than by the
    /// front's dock: `None` for any other verb.
    pub(super) fn quit_call(
        &mut self,
        call: &Value,
        from: ClientId,
        effects: &mut Vec<HostEffect>,
    ) -> Option<Result<Value, (String, String)>> {
        let refused = |why: &str| Err(("value".to_string(), why.to_string()));
        Some(match call["verb"].as_str()? {
            "own_quit" => {
                self.quitter = Some(from);
                self.declared.clear();
                self.tell_unsaved(effects);
                self.start_keeping();
                Ok(json!({"own_quit": true}))
            }
            "own_unsaved" if self.quitter != Some(from) => {
                refused("only the client that quits the application declares its documents")
            }
            "own_unsaved" => match call["unsaved"].as_array() {
                Some(documents) => {
                    self.declared = documents.iter().filter_map(Unsaved::declared).collect();
                    Ok(json!({"own_unsaved": self.declared.len()}))
                }
                None => refused("own_unsaved needs \"unsaved\", a list of documents"),
            },
            "own_kept" if self.quitter != Some(from) => {
                refused("only the client that quits the application keeps what is its own")
            }
            "own_kept" => self
                .own_kept(&call["kept"])
                .map_err(|why| ("runtime".to_string(), why)),
            "saved" if self.quitter != Some(from) => {
                refused("only the client that quits the application saves for it")
            }
            "saved" => {
                let saved = call["saved"].as_bool().unwrap_or(false);
                self.owner_saved(saved, effects);
                Ok(json!({"saved": saved}))
            }
            "close" => {
                let close = self.dock_close(effects);
                effects.push(HostEffect::DockClose(close));
                Ok(json!({"close": format!("{close:?}").to_lowercase()}))
            }
            "unsaved" => Ok(json!({"unsaved": self.listed()})),
            _ => return None,
        })
    }
}

/// A host with no applications has no question to ask in: the page it is in
/// asks the browser's.
#[cfg(all(target_arch = "wasm32", not(feature = "apps")))]
impl Host {
    fn ask_question(&mut self, _: Vec<Unsaved>, _: &[Unsaved], _: &mut Vec<HostEffect>) {}

    pub(super) fn question_event(&mut self, _: i32, _: &OscMessage) -> bool {
        false
    }

    fn drop_question(&mut self, _: &mut Vec<HostEffect>) {}

    fn owner_saved(&mut self, _: bool, _: &mut Vec<HostEffect>) {}

    fn start_keeping(&mut self) {}

    fn end_keeping(&mut self) {}

    fn own_kept(&mut self, _: &Value) -> Result<Value, String> {
        Ok(json!({"own_kept": false}))
    }
}
