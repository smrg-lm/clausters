//! **An application's unsaved document, written down**: what a program that
//! ended without its end -- a crash, a machine switched off, a page reloaded
//! -- left of the work a window was the only holder of, and what opens it
//! again.
//!
//! What is written is the document as its window holds it, never a file of
//! its own format: a sequence, a page's MEI, a multitrack with the checkpoint
//! it is compared with, a take's list over the files it reads. The samples
//! those name are on the disk already and are not copied, so whoever keeps
//! one keeps the working folders it names too.
//!
//! **A document opened again is unsaved work from the start**, with the file
//! it had while that file is as it was. One another program has written since
//! is left alone: the document opens with no file, and its first save asks
//! where.

use clausters_core::platform::files;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::editing::{Editing, Member, MemberId};

/// **Which application a document is of**, by the word that opens it
/// (`/gui_app_open`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum App {
    /// The audio editor, over its unsaved files.
    Audio,
    /// The multitrack editor.
    Multitrack,
    /// The notes editor.
    Notes,
    /// The score editor.
    Score,
}

/// **A window's unsaved document**, as it is written down.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// The application that opens it.
    pub app: App,
    /// What it is called.
    pub title: String,
    /// The file it was read from or last saved to, for a document one file
    /// holds whole; an audio editor's files say theirs each.
    #[serde(default)]
    pub path: Option<String>,
    /// Which file was at `path` then (`clausters_core::platform::files::version`).
    #[serde(default)]
    pub stamp: u64,
    /// The document, as its application opens it: `{"files"}`,
    /// `{"snapshot"}`, `{"sequence"}` or `{"mei"}`.
    pub held: Value,
}

impl Kept {
    /// **The file the document still has**: none where another program has
    /// written it since.
    #[must_use]
    pub fn standing(&self) -> Option<&str> {
        self.path
            .as_deref()
            .filter(|path| files::version(path) == self.stamp)
    }
}

impl Editing {
    /// **Member `member`'s document, written down**; `None` for a member with
    /// none of its own (a curve, the roll over a multitrack's box).
    pub fn kept(&mut self, member: MemberId) -> Option<Kept> {
        let (app, title) = match self.member(member)? {
            Member::Audio(editor) => (App::Audio, editor.title().to_string()),
            Member::Multitrack(editor) => (App::Multitrack, editor.title().to_string()),
            Member::Notes(editor) => (App::Notes, editor.title().to_string()),
            #[cfg(feature = "notation")]
            Member::Score(editor) => (App::Score, editor.title().to_string()),
            _ => return None,
        };
        let held = match self.member(member)? {
            Member::Audio(editor) => json!({"files": editor.kept_files()}),
            _ => {
                let mut held = self.read(member);
                // a multitrack's is the snapshot, which has it and more
                for not_kept in ["multitrack", "version", "path"] {
                    held.as_object_mut()?.remove(not_kept);
                }
                held
            }
        };
        let path = (self.document_path(member)).filter(|_| app != App::Audio);
        Some(Kept {
            app,
            title,
            stamp: path.as_deref().map_or(0, files::version),
            path,
            held,
        })
    }
}
