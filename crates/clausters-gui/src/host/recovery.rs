//! **What a program that ended without its end left unsaved**: kept while it
//! runs, and opened again by the next one.
//!
//! A program ends without its end when it crashes, when the machine goes, or
//! when a page is reloaded or closed. The host that quits an application
//! ([`super::quit`]) knows what would be lost then, so while it runs it
//! writes it down: each application's window its document
//! (`clausters_apps::recovery::Kept`), and the client that quits the
//! application whatever it hands over (`{"verb": "own_kept"}`), an editor's
//! files. A host nobody quits that way -- a script's, a headless one --
//! keeps nothing.
//!
//! - **It is a file of the working folder** ([`KEPT`](super::kept::KEPT)), one per window and one
//!   of the client's: the samples an edit made are in that folder already, and
//!   it is held for as long as the program runs, so a folder nobody holds with
//!   that file in it is what a program left ([`super::workspace`]).
//! - **It is written after a change, not at each one** ([`KEEP_AFTER`]), and
//!   nothing is written at rest. What is saved, or closed with its question
//!   answered, is not kept any longer, and a quit that was asked about leaves
//!   nothing.
//! - **What was left opens again as the program starts**, each document in a
//!   window of its own, unsaved, with no question: closing it asks what to do
//!   with it as it always does. The folder it was left in stays for as long as
//!   its window is open, since the document reads what is there.
//! - **What ends the program as it opens is not opened for ever**: a record
//!   counts the times it was tried ([`TRIES`](super::kept::TRIES)), and one that failed as many
//!   stays on the disk and is said in the log.
//! - **A sweep of the working folders spares them**, and every folder one
//!   names ([`spared`](super::kept::spared)).

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};
use web_time::{Duration, Instant};

use super::kept::record;
use super::workspace::Workspace;
use super::{Host, HostEffect, diag};

/// **How long after a change it is written down**: what a crash loses at
/// most, and what a hand that goes on editing costs, one write each.
pub const KEEP_AFTER: Duration = Duration::from_secs(5);

/// **One thing left**: its record, and the folder it was in, held from now on.
#[derive(Debug)]
pub struct Left {
    pub workspace: Workspace,
    pub kept: Value,
}

/// What wakes the host's loop when what was left was found.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// **Where what is unsaved is kept**: the platform's side of it.
pub trait Recovery: Send {
    /// **Looks for what programs that are gone left**, answered through
    /// [`found`](Self::found): at once natively, later in a page.
    fn look(&mut self);
    /// What was found since last asked.
    fn found(&mut self) -> Vec<Left>;
    /// Keeps `kept` of the client that quits the application, in place of what
    /// it kept before; nothing of it with `None`.
    fn keep(&mut self, kept: Option<Value>) -> Result<(), String>;
    /// What was found in `workspace` is somebody's again: nothing of it is
    /// kept there any longer.
    fn let_go(&mut self, workspace: Workspace);
}

/// **What is kept on the disk**, natively, under a folder of working folders.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub struct DiskRecovery {
    root: PathBuf,
    /// The client's folder, made when it first keeps something.
    own: Option<Workspace>,
    found: Vec<Left>,
}

#[cfg(not(target_arch = "wasm32"))]
impl DiskRecovery {
    /// What is kept among the working folders of `root`.
    #[must_use]
    pub fn under(root: PathBuf) -> DiskRecovery {
        DiskRecovery {
            root,
            own: None,
            found: Vec::new(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Recovery for DiskRecovery {
    fn look(&mut self) {
        let left = super::workspace::left(&self.root).into_iter();
        self.found
            .extend(left.map(|(workspace, kept)| Left { workspace, kept }));
    }

    fn found(&mut self) -> Vec<Left> {
        std::mem::take(&mut self.found)
    }

    fn keep(&mut self, kept: Option<Value>) -> Result<(), String> {
        let Some(kept) = kept else {
            if let Some(own) = self.own.take() {
                own.keep_none();
            }
            return Ok(());
        };
        let own = match self.own.take() {
            Some(own) => own,
            None => Workspace::create_in(&self.root, "client").map_err(|e| e.to_string())?,
        };
        self.own.insert(own).keep(&kept).map_err(|e| e.to_string())
    }

    fn let_go(&mut self, workspace: Workspace) {
        workspace.keep_none();
    }
}

/// **What the host keeps of what is unsaved**: where, and when next.
#[derive(Default)]
pub(crate) struct Keeping {
    store: Option<Box<dyn Recovery>>,
    /// The application is quit through this host, so what it would lose is
    /// kept.
    on: bool,
    /// When what changed is written down.
    due: Option<Instant>,
    /// The folders of what was handed back to the client, held until it says
    /// what it keeps of it.
    handed: Vec<Workspace>,
}

impl std::fmt::Debug for Keeping {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keeping")
            .field("on", &self.on)
            .field("due", &self.due)
            .finish_non_exhaustive()
    }
}

impl Host {
    /// **Keeps what is unsaved in `store`** from when a client quits the
    /// application through this host ([`start_keeping`](Self::start_keeping)).
    pub fn keep_unsaved(&mut self, store: Box<dyn Recovery>) {
        self.keeping.store = Some(store);
    }

    /// **The application is quit through this host**: what it would lose is
    /// kept from now on, and what the last program left is looked for.
    pub(super) fn start_keeping(&mut self) {
        let Some(store) = self.keeping.store.as_mut() else {
            return;
        };
        if !std::mem::replace(&mut self.keeping.on, true) {
            store.look();
        }
    }

    /// **The quit was asked about and goes on**: nothing is left to keep.
    pub(super) fn end_keeping(&mut self) {
        if !std::mem::take(&mut self.keeping.on) {
            return;
        }
        self.keeping.due = None;
        self.let_go_handed();
        if let Some(store) = self.keeping.store.as_mut() {
            let _ = store.keep(None);
        }
        self.apps_keep(false);
    }

    /// The client said what it keeps of what it was handed back.
    fn let_go_handed(&mut self) {
        let Some(store) = self.keeping.store.as_mut() else {
            return;
        };
        for workspace in self.keeping.handed.drain(..) {
            store.let_go(workspace);
        }
    }

    /// **`{"verb": "own_kept", "kept"}`**: what the client that quits the
    /// application wants back if the program ends without its end, in place
    /// of what it said before.
    pub(super) fn own_kept(&mut self, kept: &Value) -> Result<Value, String> {
        let on = self.keeping.on;
        if on && let Some(store) = self.keeping.store.as_mut() {
            store.keep((!kept.is_null()).then(|| record("client", kept.clone())))?;
        }
        self.let_go_handed();
        Ok(json!({ "own_kept": on && !kept.is_null() }))
    }

    /// Something an application would lose may have moved.
    pub(super) fn keep_soon(&mut self) {
        if self.keeping.on {
            (self.keeping.due).get_or_insert_with(|| Instant::now() + KEEP_AFTER);
        }
    }

    /// **What changed is written down when it is time**: answers when that
    /// next is, which the front wakes for. A front calls this on every turn
    /// of its loop.
    pub fn keep_due(&mut self, now: Instant) -> Option<Instant> {
        if self.keeping.due.is_some_and(|due| due <= now) {
            self.keeping.due = None;
            self.apps_keep(true);
        }
        self.keeping.due
    }

    /// **What was found is opened again**: each application's document in a
    /// window of its own, and the client's handed back to it.
    pub(super) fn open_left(&mut self) {
        let Some(store) = self.keeping.store.as_mut() else {
            return;
        };
        let mut handed = Vec::new();
        for Left { workspace, kept } in store.found() {
            if let Some(client) = kept.get("client") {
                handed.push(client.clone());
                self.keeping.handed.push(workspace);
            } else if let Err(why) = self.open_kept(kept["app"].clone(), workspace) {
                diag::warn!("what was left unsaved did not open: {why}");
            }
        }
        if !handed.is_empty()
            && let Some(to) = self.quitter
        {
            self.pending_effects.push(HostEffect::Send {
                to,
                msg: super::OscMessage {
                    addr: super::GUI_DOCK_LEFT.into(),
                    args: vec![super::OscType::String(
                        json!({ "kept": handed }).to_string(),
                    )],
                },
            });
        }
    }
}
