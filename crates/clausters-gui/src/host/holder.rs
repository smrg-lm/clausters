//! **Which program holds a project**: one at a time
//! (`docs/decisions.md`, "A project is open in one program at a time").
//!
//! A host that keeps what a project was left as ([`super::remember::Projects`])
//! holds the project it is in, and a second program asked to open it brings
//! the first to the front and opens nothing. The hold is the platform's
//! ([`Holders`]): natively a file of the data directory the operating system
//! keeps locked for as long as the program runs, so a program that died holds
//! nothing whatever way it ended; in a page a lock of the browser's, which a
//! tab closed lets go of. A host with none (headless, a script's, a test's)
//! holds nothing and refuses nothing.
//!
//! Holding is asked before anything of the project is touched: a program that
//! starts in it is told at once, and one that goes to it from another asks
//! before the question over unsaved work, since a project held elsewhere is
//! not gone to at all. A page's lock answers later, so a change of project
//! waits for it as it waits for that question.

use std::sync::Arc;

/// **What a hold answers.**
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The project is this program's now.
    Held,
    /// Another program holds it, and was asked to come to the front: why
    /// this one does not go there, said to the person.
    Elsewhere(String),
    /// The answer comes later ([`Holders::answered`]): a page's lock.
    Waiting,
}

/// **What wakes the host's loop** when a hold was answered or another
/// program asked this one to come forward.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// **Where projects are held**: the platform's side of it.
pub trait Holders: Send {
    /// **Holds the project at `folder` for this program**, or says that
    /// another holds it and asks that one to the front.
    fn hold(&mut self, folder: &str) -> Answer;
    /// Lets go of the project at `folder`.
    fn release(&mut self, folder: &str);
    /// The holds answered since last asked, each by its folder: a page's.
    fn answered(&mut self) -> Vec<(String, Answer)> {
        Vec::new()
    }
    /// **Whether another program asked this one to the front** since last
    /// asked, having tried to open a project it holds.
    fn asked_forward(&mut self) -> bool;
    /// What wakes the host's loop, set by its front.
    fn wake_with(&mut self, _wake: Wake) {}
}

/// The message a program sends the one that holds a project, to bring it
/// to the front.
pub const FORWARD: &[u8] = b"/forward";

/// **Why a program does not go to the project at `folder`**, held by
/// another that was asked to the front.
#[must_use]
pub fn elsewhere(folder: &str, holder: &str) -> String {
    format!("{folder} is open in {holder}, which was brought to the front")
}

/// **Holds in memory, shared by the hosts of one test** as programs share a
/// data directory.
#[cfg(test)]
pub(crate) mod memory {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Who holds which folder, and who was asked forward, by a number per
    /// host.
    #[derive(Default)]
    pub(crate) struct Machine {
        held: HashMap<String, u32>,
        asked: Vec<u32>,
    }

    /// One host's holds.
    pub(crate) struct Memory {
        pub(crate) machine: Arc<Mutex<Machine>>,
        pub(crate) me: u32,
    }

    impl Holders for Memory {
        fn hold(&mut self, folder: &str) -> Answer {
            let mut machine = self.machine.lock().unwrap();
            match machine.held.get(folder).copied() {
                Some(other) if other != self.me => {
                    machine.asked.push(other);
                    Answer::Elsewhere(elsewhere(folder, &format!("program {other}")))
                }
                _ => {
                    machine.held.insert(folder.to_string(), self.me);
                    Answer::Held
                }
            }
        }
        fn release(&mut self, folder: &str) {
            let mut machine = self.machine.lock().unwrap();
            if machine.held.get(folder) == Some(&self.me) {
                machine.held.remove(folder);
            }
        }
        fn asked_forward(&mut self) -> bool {
            let mut machine = self.machine.lock().unwrap();
            let before = machine.asked.len();
            machine.asked.retain(|&who| who != self.me);
            machine.asked.len() != before
        }
    }
}
