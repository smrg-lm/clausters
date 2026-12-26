//! **Quitting an application: one act, asked once over all its unsaved
//! work.**
//!
//! A window is closed by the rule of [`crate::closing`], each with its own
//! form. Quitting is not a run of closes: the application's window (a dock's,
//! or a host's last) goes with everything in it, so what would be lost is
//! everything unsaved at once, and it is asked about **once**, by the GUI
//! host, over whatever page is shown: one question listing every document.
//!
//! - **Only the work's only holder is asked about.** A document whose window
//!   a client holds loses nothing by a quit (the client keeps it), so only
//!   windows that say they ask before closing
//!   ([`Converse::asks_to_close`](crate::turn::Converse::asks_to_close)) and
//!   hold work their file does not are gathered ([`Editing::unsaved_work`]).
//! - **Every holder adds its own**: an application that holds documents of
//!   its own beside the host's applications (the code editor's files) is
//!   asked about in the same question, and saves its own when it is told.
//! - **Each document is ticked or not**, every one ticked as the question
//!   comes up: the ticked ones are saved one at a time, each shown as it is
//!   saved through its own Save, and the rest are let go of at the very end.
//!   A document with no file yet asks where in its own window, so the
//!   question is seen over the work it is about. One that is not saved calls
//!   the quit off.
//! - **Cancel keeps everything**, the windows and the work in them.
//!
//! [`dialog`] is the question, and [`Ids::read`] what it is answered with.
//!
//! [`Editing::unsaved_work`]: crate::editing::Editing::unsaved_work

use serde_json::{Value, json};

use crate::closing::{self, Choice};

/// **One document a quit would lose work in**: its window, and the title it
/// is named by in the question, without the unsaved mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsaved {
    /// The window that holds it.
    pub window: i32,
    /// The file of the window's list, `None` where the window is one document.
    pub file: Option<i64>,
    /// What it is called.
    pub title: String,
}

/// **What the question asks**: its title.
pub const TITLE: &str = "Save changes before quitting?";

/// The title of the same question over a change of project, which closes the
/// applications' windows.
pub const PROJECT_TITLE: &str = "Save changes before leaving the project?";

/// What the question says over a list of several documents.
const SAYS: &str = "Ticked documents are saved. Changes in the others are lost.";

/// How many documents the question shows at once; a longer list scrolls.
const ROWS: usize = 8;

/// A row of the list, in logical pixels: a box and its caption.
const ROW_H: f64 = 20.0;

/// Between two of them, in logical pixels.
const ROW_GAP: f64 = 8.0;

/// **The question's widgets, numbered by its holder**: the close form's, and
/// a box for each document where there are several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ids {
    /// The dialog and its buttons.
    pub form: closing::Ids,
    /// The boxes, in the documents' order; none for one document.
    pub ticks: Vec<i32>,
}

/// **What a hand said in the question.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// The document at this place was ticked, or unticked.
    Tick(usize, bool),
    /// The question was answered.
    Choice(Choice),
}

impl Ids {
    /// **What a report from the question says**: a box's value, or what the
    /// close form's widgets answer ([`closing::Ids::read`]).
    #[must_use]
    pub fn read(&self, widget: i64, tag: &str, value: f64) -> Option<Said> {
        let tick = self.ticks.iter().position(|&id| i64::from(id) == widget);
        match tick {
            Some(n) => Some(Said::Tick(n, value != 0.0)),
            None => self.form.read(widget, tag).map(Said::Choice),
        }
    }
}

/// **The saving button with `ticked` of `documents` ticked**, as its props:
/// how many it saves where that is not all of them, and nothing to press with
/// none, which is what `Don't save` is for.
#[must_use]
pub fn save_button(ticked: usize, documents: usize) -> Value {
    let label = if documents <= 1 {
        "Save".to_string()
    } else if ticked == documents {
        "Save all".to_string()
    } else {
        format!("Save {ticked} of {documents}")
    };
    json!({"label": label, "enabled": ticked > 0})
}

/// **The question, as an alert dialog** over `documents`, each its title and
/// whether it is ticked: the close form's ([`closing::asking`]) titled
/// `title`, with a list of boxes between what it says and its buttons, or
/// naming the document where there is one.
#[must_use]
pub fn dialog(ids: &Ids, title: &str, documents: &[(&str, bool)]) -> Value {
    let says = match documents {
        [(title, _)] => format!("\"{title}\" has changes that are not saved."),
        _ => SAYS.to_string(),
    };
    let ticked = documents.iter().filter(|(_, ticked)| *ticked).count();
    let save = save_button(ticked, documents.len());
    let id = |name: &str| ids.form.button(name);
    let question = closing::Question {
        title,
        ..closing::UNSAVED
    };
    let mut form = closing::asking(Some(ids.form.dialog), &question, &says, save, id);
    let boxes: Vec<Value> = ids
        .ticks
        .iter()
        .zip(documents)
        .map(|(id, (title, ticked))| {
            json!({"type": "toggle", "id": id, "label": title, "value": u8::from(*ticked),
                "h": ROW_H})
        })
        .collect();
    if !boxes.is_empty() {
        let list = if boxes.len() > ROWS {
            let pitch = ROW_H + ROW_GAP;
            json!({"type": "plane", "flow": "col", "axis": "y", "zoom": false, "bars": true,
                "margin": 0, "pack": true, "gap": ROW_GAP,
                "h": pitch * ROWS as f64, "children": boxes})
        } else {
            json!({"type": "layout", "flow": "col", "hug": true, "margin": 0,
                "gap": ROW_GAP, "children": boxes})
        };
        if let Some(children) = form["children"].as_array_mut() {
            children.insert(0, list);
        }
    }
    form
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(ticks: &[i32]) -> Ids {
        Ids {
            form: closing::Ids {
                dialog: 2,
                save: 3,
                discard: 4,
                cancel: 5,
            },
            ticks: ticks.to_vec(),
        }
    }

    /// One document is named, with nothing to tick: the close form's own
    /// dialog, titled for a quit.
    #[test]
    fn one_document_is_asked_about_as_a_close_asks() {
        let form = dialog(&ids(&[]), TITLE, &[("a.py", true)]);
        assert_eq!(form["title"], TITLE);
        assert_eq!(form["alert"], true);
        assert_eq!(
            form["description"],
            "\"a.py\" has changes that are not saved."
        );
        let buttons = &form["children"][0]["children"];
        assert_eq!(buttons[3]["label"], "Save");
        assert_eq!(buttons[3]["id"], 3);
    }

    /// Several are a box each, and the saving button says how many it saves.
    #[test]
    fn several_documents_are_ticked_one_by_one() {
        let ids = ids(&[10, 11]);
        let form = dialog(&ids, TITLE, &[("a.py", true), ("Session", false)]);
        let boxes = &form["children"][0]["children"];
        assert_eq!(boxes[0]["label"], "a.py");
        assert_eq!(boxes[0]["value"], 1);
        assert_eq!(boxes[1]["value"], 0);
        assert_eq!(form["children"][1]["children"][3]["label"], "Save 1 of 2");
        assert_eq!(save_button(2, 2)["label"], "Save all");
        assert_eq!(save_button(0, 2)["enabled"], false);
        assert_eq!(ids.read(11, "", 1.0), Some(Said::Tick(1, true)));
        assert_eq!(ids.read(10, "", 0.0), Some(Said::Tick(0, false)));
        assert_eq!(
            ids.read(5, "click", 0.0),
            Some(Said::Choice(Choice::Cancel))
        );
    }

    /// A long list scrolls rather than growing past the window.
    #[test]
    fn a_long_list_scrolls() {
        let ticks: Vec<i32> = (10..30).collect();
        let documents: Vec<(&str, bool)> = ticks.iter().map(|_| ("a", true)).collect();
        let form = dialog(&ids(&ticks), TITLE, &documents);
        assert_eq!(form["children"][0]["type"], "plane");
    }
}
