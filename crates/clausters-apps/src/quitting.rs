//! **Quitting an application: one act, asked once over all its unsaved
//! work.**
//!
//! A window is closed by the rule of [`crate::closing`], each with its own
//! form. Quitting is not a run of closes: the application's window (a dock's,
//! or a host's last) goes with everything in it, so what would be lost is
//! everything unsaved at once, and it is asked about **once**, by the GUI
//! host, over whatever page is shown: one question naming every document,
//! answered Don't save, Cancel or Save all.
//!
//! - **Only the work's only holder is asked about.** A document whose window
//!   a client holds loses nothing by a quit (the client keeps it), so only
//!   windows that say they ask before closing
//!   ([`Converse::asks_to_close`](crate::turn::Converse::asks_to_close)) and
//!   hold work their file does not are gathered ([`Editing::unsaved_work`]).
//! - **Every holder adds its own**: an application that holds documents of
//!   its own beside the host's applications (the code editor's files) is
//!   asked about in the same question, and saves its own in a Save all.
//! - **Save all goes over the documents one at a time** ([`SaveAll`]): each
//!   is brought into view and saved through its own Save, and the next waits
//!   for it. A document with no file yet asks where in its own window, so the
//!   question is seen over the work it is about. One that is not saved calls
//!   the quit off, and the application ends once nothing is left to lose.
//! - **Cancel keeps everything**, the windows and the work in them.
//!
//! [`says`] words the question and [`dialog`] draws it.
//!
//! [`Editing::unsaved_work`]: crate::editing::Editing::unsaved_work

use serde_json::Value;

use crate::closing;

/// **One document a quit would lose work in**: its window and the title it
/// is named by in the question, without the unsaved mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsaved {
    /// The window that holds it.
    pub window: i32,
    /// What it is called.
    pub title: String,
}

/// **One document a Save all saves**: its window, and which of its files for
/// a window that holds several.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Document {
    /// The window that holds it.
    pub window: i32,
    /// The file of the window's list, `None` where the window is one document.
    pub file: Option<i64>,
}

/// **How a window stands** while a Save all is at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// Something of it is being written.
    Busy,
    /// One of its forms is up, waiting for the hand.
    Asking,
    /// Neither: whatever was asked of it ended.
    Still,
}

/// **What a Save all does next.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saving {
    /// Nothing yet: the document it is at is still being saved.
    Wait,
    /// This document is brought into view and saved.
    Save(Document),
    /// It ended: every document saved, or one that was not.
    Over(bool),
}

/// **A Save all under way**: the windows it goes over, and the document it is
/// at. It is asked what is next after every turn, so it holds no clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveAll {
    windows: Vec<i32>,
    at: Option<Document>,
}

impl SaveAll {
    /// A Save all over `work`, at none of it yet.
    #[must_use]
    pub fn over(work: &[Document]) -> SaveAll {
        SaveAll {
            windows: work.iter().map(|d| d.window).collect(),
            at: None,
        }
    }

    /// **What is next**, with `work` the documents unsaved now and `stands`
    /// how a window stands. A document still unsaved once its window is still
    /// was not saved -- its form cancelled, its write refused, or changed
    /// while it was written -- and the rest is left as it is. Work in a window
    /// it does not go over is whoever asked's to ask about again.
    pub fn next(&mut self, work: &[Document], stands: impl Fn(i32) -> Stands) -> Saving {
        if let Some(at) = self.at.filter(|at| work.contains(at)) {
            return match stands(at.window) {
                Stands::Still => Saving::Over(false),
                Stands::Busy | Stands::Asking => Saving::Wait,
            };
        }
        let Some(&next) = work.iter().find(|d| self.windows.contains(&d.window)) else {
            return Saving::Over(true);
        };
        // a window with something being written takes no Save yet
        if stands(next.window) == Stands::Busy {
            return Saving::Wait;
        }
        self.at = Some(next);
        Saving::Save(next)
    }
}

/// **What the question asks**: its title.
pub const TITLE: &str = "Save changes before quitting?";

/// **What the question says of the work**: the documents by name, each in
/// quotes, and that their changes are not saved. Empty for none.
#[must_use]
pub fn says<S: AsRef<str>>(titles: &[S]) -> String {
    let quoted: Vec<String> = titles
        .iter()
        .map(|t| format!("\"{}\"", t.as_ref()))
        .collect();
    match quoted.len() {
        0 => String::new(),
        1 => format!("{} has changes that are not saved.", quoted[0]),
        _ => format!("{} have changes that are not saved.", quoted.join(", ")),
    }
}

/// **The question, as an alert dialog**: [`closing::asking`] titled
/// [`TITLE`], saying `says`, its saving button `Save` for one document and
/// `Save all` for several. `id` numbers a button by its name
/// ([`closing::SAVE`], [`closing::DISCARD`], [`closing::CANCEL`]), and the
/// answer is read as the close form's ([`closing::choice`]).
#[must_use]
pub fn dialog(
    dialog_id: Option<i32>,
    says: &str,
    documents: usize,
    id: impl Fn(&str) -> Option<i32>,
) -> Value {
    let save = if documents > 1 { "Save all" } else { "Save" };
    closing::asking(dialog_id, TITLE, says, save, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn doc(window: i32, file: Option<i64>) -> Document {
        Document { window, file }
    }

    /// **One document at a time**: the next is shown only once the one before
    /// is written, its form answered and its write landed, the files of one
    /// window in turn.
    #[test]
    fn a_save_all_waits_at_each_document() {
        let (a, b, c) = (doc(1, Some(1)), doc(1, Some(2)), doc(2, None));
        let mut walk = SaveAll::over(&[a, b, c]);
        let still = |_| Stands::Still;
        assert_eq!(walk.next(&[a, b, c], still), Saving::Save(a));
        assert_eq!(walk.next(&[a, b, c], |_| Stands::Asking), Saving::Wait);
        assert_eq!(walk.next(&[a, b, c], |_| Stands::Busy), Saving::Wait);
        assert_eq!(walk.next(&[b, c], |_| Stands::Busy), Saving::Wait);
        assert_eq!(walk.next(&[b, c], still), Saving::Save(b));
        assert_eq!(walk.next(&[c], still), Saving::Save(c));
        // work elsewhere is not its own
        assert_eq!(walk.next(&[doc(3, None)], still), Saving::Over(true));
    }

    /// **A document not saved ends it**, the ones after it left alone.
    #[test]
    fn a_document_not_saved_calls_the_rest_off() {
        let (a, b) = (doc(1, None), doc(2, None));
        let mut walk = SaveAll::over(&[a, b]);
        assert_eq!(walk.next(&[a, b], |_| Stands::Still), Saving::Save(a));
        assert_eq!(walk.next(&[a, b], |_| Stands::Asking), Saving::Wait);
        assert_eq!(walk.next(&[a, b], |_| Stands::Still), Saving::Over(false));
    }

    /// One document is named alone; several are listed, in their order.
    #[test]
    fn the_question_names_every_document() {
        assert_eq!(says::<&str>(&[]), "");
        assert_eq!(says(&["a.py"]), "\"a.py\" has changes that are not saved.");
        assert_eq!(
            says(&["a.py", "Session"]),
            "\"a.py\", \"Session\" have changes that are not saved."
        );
    }

    /// The question is the close form's dialog, titled for a quit, whose
    /// saving button says how many it saves.
    #[test]
    fn the_question_is_the_close_forms_dialog() {
        let id = |name: &str| match name {
            closing::SAVE => Some(3),
            closing::DISCARD => Some(4),
            closing::CANCEL => Some(5),
            _ => None,
        };
        let one = dialog(Some(2), "x", 1, id);
        assert_eq!(one["title"], TITLE);
        assert_eq!(one["alert"], true);
        let buttons = &one["children"][0]["children"];
        assert_eq!(buttons[3]["label"], "Save");
        assert_eq!(buttons[3]["id"], 3);
        let two = dialog(Some(2), "x", 2, id);
        assert_eq!(two["children"][0]["children"][3]["label"], "Save all");
    }
}
