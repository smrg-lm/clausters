//! **What the audio editor hands on by reference**: the take a window draws
//! and the copy on the clipboard, each a [`FileList`] -- a tree of parts
//! shared with the take it came from -- kept under a number.
//!
//! **Which file a path is** is kept here too (`Shared::id_of`): a save over
//! a file the takes read moves it, and every take of the context goes on
//! reading it where it went.
//!
//! What the editor says to the window and to the clipboard is JSON. A take
//! of thousands of parts written out as JSON for every edit is what made an
//! edit cost the take; so the JSON names the list by number and the list
//! itself crosses as a reference: [`Shared::said`] gives the host the lists
//! the editors named since it last asked, with whatever they answered, and a
//! paste reads a copy back from [`Shared::copy`].
//!
//! **A history entry names its takes the same way** ([`Shared::keep_take`]):
//! the take before an edit and the take after it are kept under numbers the
//! entry carries, shared between every window over the file, and let go of
//! when the history lets go of the entry.
//!
//! **What is kept is the editing context's** ([`crate::editing::Editing`]):
//! one [`Shared`] per context, handed to each audio editor it holds, so a
//! copy pastes into any window of the context and what one context keeps
//! goes with it. An editor outside any context keeps its own.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use clausters_document::SourceId;
use clausters_document::parts::{FileList, Take};

use super::editor::sources::{self, FileSource};

/// How many lists wait for the host, at most: one per picture an answer
/// names, and a caller that never asks loses the oldest.
const SAID: usize = 64;

/// How many copies are kept: the clipboard holds one, and the few before it
/// let a paste that was already on its way still read its copy.
const COPIES: usize = 4;

/// The bit a kept take's number carries, so the history can hold it beside
/// the files a take reads (whose ids carry bit 62) and the server buffers
/// (small numbers) and the three never meet.
const TAKE: u64 = 1 << 61;

/// **What a context's audio editors hand on by reference**, behind one
/// handle each editor holds a clone of.
#[derive(Clone, Debug, Default)]
pub struct Shared(Arc<Mutex<Held>>);

#[derive(Debug, Default)]
struct Held {
    next: u64,
    /// The lists named and not yet asked for by the host.
    waiting: VecDeque<(u64, FileList)>,
    /// The copies kept for a paste.
    kept: VecDeque<(u64, FileList)>,
    /// The takes the histories name, by number.
    takes: HashMap<u64, Take>,
    /// The files whose id is not their path's own: the ones a save moved, and
    /// what was put where each was.
    names: HashMap<String, SourceId>,
    /// Where each file a save moved is now, with its peaks.
    moved: HashMap<SourceId, (String, String)>,
    /// What the next save finds of the other files.
    elsewhere: Elsewhere,
}

/// **What the rest of a context has of the files on disk**, which a save asks
/// before it writes over one.
#[derive(Clone, Debug, Default)]
pub(crate) struct Elsewhere {
    /// The files the other takes read.
    pub read: Vec<(SourceId, FileSource)>,
    /// The files other windows have open, with the application of each, or
    /// the other files of this one, with none.
    pub open: Vec<(String, Option<&'static str>)>,
}

impl Elsewhere {
    /// **Why a save is not written over `path`**, where something else has it
    /// open.
    pub(crate) fn refuses(&self, path: &str) -> Option<String> {
        let (_, app) =
            (self.open.iter()).find(|(open, _)| crate::on_disk::same_file(open, path))?;
        Some(match app {
            Some(app) => crate::on_disk::open_elsewhere(path, app),
            None => crate::on_disk::open_beside(path),
        })
    }
}

impl Held {
    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn keep(
        &mut self,
        list: FileList,
        at_most: usize,
        queue: fn(&mut Held) -> &mut VecDeque<(u64, FileList)>,
    ) -> u64 {
        let id = self.number();
        let queue = queue(self);
        queue.push_back((id, list));
        while queue.len() > at_most {
            queue.pop_front();
        }
        id
    }
}

impl Shared {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A number nothing else of the context has: what tells apart two files
    /// one revision of a take writes.
    pub(crate) fn number(&self) -> u64 {
        self.held().number()
    }

    /// **The id of the file at `path`**: the path's own, unless a save moved
    /// the file that had it, which kept it.
    pub(crate) fn id_of(&self, path: &str) -> SourceId {
        let held = self.held();
        held.names
            .get(path)
            .copied()
            .unwrap_or_else(|| sources::id_of(path))
    }

    /// **A save moved the file `id` from `from`** to where `to` says: the id
    /// is the file's still, and whatever is at `from` from now on is another
    /// file, with an id of its own. The copies kept for a paste read it where
    /// it went.
    pub(crate) fn moved(&self, id: SourceId, from: &str, to: &FileSource) {
        let mut held = self.held();
        let number = held.number();
        let fresh = sources::id_of(&format!("{from}\n{number}"));
        held.names.insert(from.to_string(), fresh);
        held.names.entry(to.path.clone()).or_insert(id);
        held.moved.insert(id, (to.path.clone(), to.peaks.clone()));
        for (_, list) in &mut held.kept {
            if let Some(file) = Arc::make_mut(&mut list.files).get_mut(&id) {
                file.path = to.path.as_str().into();
                file.peaks = Some(to.peaks.as_str().into());
            }
        }
    }

    /// **The file at `path` has the id `id`**, where that is not its path's
    /// own: what a list written down before says of it.
    pub(crate) fn named(&self, path: &str, id: SourceId) {
        if self.id_of(path) != id {
            self.held().names.insert(path.to_string(), id);
        }
    }

    /// Where the file `id` is, with its peaks, when a save moved it.
    pub(crate) fn place(&self, id: SourceId) -> Option<(String, String)> {
        self.held().moved.get(&id).cloned()
    }

    /// The files the copy kept under `id` reads, where they are now.
    pub(crate) fn copy_files(&self, id: u64) -> Vec<String> {
        self.copy(id).map_or_else(Vec::new, |list| {
            list.files.values().map(|f| f.path.to_string()).collect()
        })
    }

    /// What the save about to be prepared finds of the other files.
    pub(crate) fn set_elsewhere(&self, elsewhere: Elsewhere) {
        self.held().elsewhere = elsewhere;
    }

    pub(crate) fn elsewhere(&self) -> Elsewhere {
        self.held().elsewhere.clone()
    }

    /// **A list for the host to draw**, under the number the JSON names it by.
    pub fn say(&self, list: FileList) -> u64 {
        self.held().keep(list, SAID, |h| &mut h.waiting)
    }

    /// **The lists named since the last call**, for the host: it reads the
    /// numbers in what the editor answered against these.
    pub fn said(&self) -> Vec<(u64, FileList)> {
        self.held().waiting.drain(..).collect()
    }

    /// The list named `id` and not yet asked for: what a test reads where the
    /// host would.
    #[cfg(test)]
    pub(crate) fn told(&self, id: &serde_json::Value) -> Option<FileList> {
        let id = id.get("shared")?.as_u64()?;
        self.held()
            .waiting
            .iter()
            .find(|(said, _)| *said == id)
            .map(|(_, list)| list.clone())
    }

    /// **A copy put on the clipboard**, kept under the number its document
    /// names it by.
    pub fn keep_copy(&self, list: FileList) -> u64 {
        self.held().keep(list, COPIES, |h| &mut h.kept)
    }

    /// The copy kept under `id`, while it is.
    pub fn copy(&self, id: u64) -> Option<FileList> {
        self.held()
            .kept
            .iter()
            .find(|(kept, _)| *kept == id)
            .map(|(_, list)| list.clone())
    }

    /// **A take a history entry names**, kept under the number it answers.
    /// Keeping it costs a reference: its parts are shared.
    pub fn keep_take(&self, take: &Take) -> u64 {
        let mut held = self.held();
        let id = TAKE | held.number();
        held.takes.insert(id, take.clone());
        id
    }

    /// The take kept under `id`, while a history names it.
    pub fn take(&self, id: u64) -> Option<Take> {
        self.held().takes.get(&id).cloned()
    }

    /// **No entry names `id` any more**: the take goes. Answers whether `id`
    /// was a kept take's number at all.
    pub fn let_go_take(&self, id: u64) -> bool {
        if id & TAKE == 0 || id & (1 << 62) != 0 {
            return false;
        }
        self.held().takes.remove(&id);
        true
    }

    /// How many takes are kept: what a test reads to see them let go of.
    pub fn takes_kept(&self) -> usize {
        self.held().takes.len()
    }
}
