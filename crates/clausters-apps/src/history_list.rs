//! **The panel of the history**: every entry of the order the window's undo
//! walks, oldest first, the state the document is in marked and what was
//! undone greyed after it. A row chosen goes to that state in one step
//! ([`Direction::To`]), as an undo or a redo goes one.
//!
//! An application composes the panel and says whether it is shown; what it
//! lists is its context's ([`crate::editing::Editing::window_history`]),
//! which keeps the history, so the list is one in every application and in
//! every window over one order.
//!
//! [`Direction::To`]: clausters_document::history::Direction::To

use std::collections::BTreeMap;

use clausters_document::history::{Entry, GO_TO_STATE, History, StructureId};
use serde_json::{Value, json};

use crate::panels::{Edge, Panel};

/// The panel, by the name the window shows and hides it with.
pub const PANEL: &str = "history";

/// Its title.
pub const TITLE: &str = "History";

/// What the list is numbered by, with the window's dialogs and panels.
pub const NAME: &str = "history_list";

/// The first row: the state before the oldest entry kept.
const START: &str = "Start";

/// What the entries are called over their column.
const ENTRY: &str = "Entry";

/// The mark of the state the file holds.
const SAVED: &str = "saved";

/// **The panel**, hidden while it is not `shown` or where the caller numbered
/// no list. It opens empty: what fills it is [`props`].
#[must_use]
pub fn panel(ids: &BTreeMap<String, i32>, shown: bool) -> Panel {
    let list = ids.get(NAME).filter(|_| shown);
    Panel::beside(PANEL, TITLE, Edge::Right, crate::panels::WIDTH)
        .fixed()
        .showing(list.map(|id| {
            vec![
                json!({"type": "table", "id": id, "name": PANEL, "weight": 1,
                "columns": columns(false), "rows": []}),
            ]
        }))
}

/// The columns: the entry, what it changed where the order is over several
/// things, and the mark of the file's state.
fn columns(several: bool) -> Value {
    let mark = json!({"title": "", "w": "fit"});
    if several {
        json!([ENTRY, "In", mark])
    } else {
        json!([ENTRY, mark])
    }
}

/// **What the list shows of `history`**: a row for the state it starts from
/// and one per entry, the state it is in selected and the one the window's
/// file holds marked (`saved`). `name` says what a
/// structure is, read only where the order is over more than one.
#[must_use]
pub fn props(
    history: &History,
    saved: Option<usize>,
    name: &dyn Fn(StructureId) -> String,
) -> Value {
    let entries = history.entries();
    let mut over: Vec<StructureId> = entries.iter().flat_map(Entry::structures).collect();
    over.sort_unstable();
    over.dedup();
    let several = over.len() > 1;
    let row = |state: usize, label: &str, over: String| {
        let saved = if saved == Some(state) { SAVED } else { "" };
        let cells = if several {
            json!([label, over, saved])
        } else {
            json!([label, saved])
        };
        if state > history.position() {
            json!({"cells": cells, "dim": true})
        } else {
            json!({ "cells": cells })
        }
    };
    let mut rows = vec![row(0, START, String::new())];
    rows.extend(entries.iter().enumerate().map(|(at, entry)| {
        let over: Vec<String> = if several {
            entry.structures().into_iter().map(name).collect()
        } else {
            Vec::new()
        };
        row(at + 1, &sentence(&entry.label), over.join(", "))
    }));
    json!({"columns": columns(several), "rows": rows, "selected": [history.position()]})
}

/// **Where a history stands**, kept from one turn to the next to say what a turn
/// did to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stands {
    at: usize,
    of: usize,
    /// The last entry done, and the one a redo would do.
    done: Option<String>,
    next: Option<String>,
}

impl Stands {
    #[must_use]
    pub fn of(history: &History) -> Stands {
        let at = history.position();
        let label = |i: Option<usize>| Some(history.entries().get(i?)?.label.clone());
        Stands {
            at,
            of: history.entries().len(),
            done: label(at.checked_sub(1)),
            next: label(Some(at)),
        }
    }

    /// **What was done since it stood at `was`**, in the entry's words: the edit
    /// recorded, or the state gone to in the list. `None` where it stands as it
    /// did.
    #[must_use]
    pub fn since(&self, was: &Stands) -> Option<String> {
        if (self.at, self.of, &self.done) == (was.at, was.of, &was.done) {
            return None;
        }
        let redone = self.at != was.at + 1 || self.done == was.next;
        if self.of == was.of && self.at != was.at && redone {
            let state = self.done.as_deref().map_or(START.into(), sentence);
            return Some(format!("{TITLE}: {state}"));
        }
        self.done.as_deref().map(sentence)
    }

    /// **The entry one step from `was` to here took back or did again**, in
    /// its words, which an undo or a redo says. `None` where it was no such
    /// step.
    #[must_use]
    pub fn step(&self, was: &Stands) -> Option<String> {
        let label = if self.of != was.of {
            None
        } else if self.at + 1 == was.at {
            was.done.as_deref()
        } else if self.at == was.at + 1 {
            self.done.as_deref()
        } else {
            None
        };
        label.map(sentence)
    }
}

/// An entry's label as a row says it: its first letter a capital.
fn sentence(label: &str) -> String {
    let mut letters = label.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// **The history as a client reads it**: `entries` (each its label), the
/// `state` it is in -- how many of them are done -- and the state the file
/// holds (`saved`), `null` where none is reachable or there is no file.
#[must_use]
pub fn read(history: &History, saved: Option<usize>) -> Value {
    let entries: Vec<&str> = history.entries().iter().map(|e| e.label.as_str()).collect();
    json!({"entries": entries, "state": history.position(), "saved": saved})
}

/// **The verb a report of the list asks**: the state of the row chosen.
/// `None` for a report that chooses none.
#[must_use]
pub fn verb(tag: &str, values: &[Value]) -> Option<String> {
    let row = values.first().and_then(Value::as_u64)?;
    (tag == "select").then(|| format!("{GO_TO_STATE}:{row}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_document::Opaque;
    use clausters_document::history::{Direction, Step};

    fn edit(structure: StructureId, label: &str) -> Entry {
        Entry::new(
            label,
            structure,
            Step::Edit(Opaque(json!(1))),
            Opaque(json!(0)),
        )
    }

    /// **The rows are the states**: the one it starts from and one per entry,
    /// the one it is in selected, what was undone greyed, the file's marked.
    #[test]
    fn the_rows_are_the_states() {
        let mut history = History::new();
        let track = history.register("multitrack");
        history.record(edit(track, "move region"));
        history.mark_saved();
        history.record(edit(track, "split"));
        history.record(edit(track, "delete region"));
        history.step(Direction::To(1));
        let name = |_| -> String { unreachable!("one structure is named by nothing") };
        assert_eq!(
            props(&history, history.saved_at(), &name),
            json!({
                "columns": ["Entry", {"title": "", "w": "fit"}],
                "rows": [
                    {"cells": ["Start", ""]},
                    {"cells": ["Move region", "saved"]},
                    {"cells": ["Split", ""], "dim": true},
                    {"cells": ["Delete region", ""], "dim": true},
                ],
                "selected": [1],
            })
        );
        assert_eq!(
            read(&history, history.saved_at()),
            json!({"entries": ["move region", "split", "delete region"], "state": 1, "saved": 1})
        );
    }

    /// **An order over several things says what each entry changed.**
    #[test]
    fn an_order_over_several_things_names_them() {
        let mut history = History::new();
        let (track, notes) = (history.register("multitrack"), history.register("notes"));
        history.record(edit(track, "move region"));
        history.record(edit(notes, "add note"));
        let shown = props(&history, Some(0), &|s| {
            if s == track { "Song" } else { "keys" }.to_string()
        });
        assert_eq!(shown["columns"][1], "In");
        assert_eq!(shown["rows"][0]["cells"], json!(["Start", "", "saved"]));
        assert_eq!(shown["rows"][2]["cells"], json!(["Add note", "keys", ""]));
    }

    /// A row chosen is a walk to its state, and nothing else is.
    #[test]
    fn a_row_chosen_goes_to_its_state() {
        assert_eq!(
            verb("select", &[json!(3)]).as_deref(),
            Some("go_to_state:3")
        );
        assert_eq!(verb("select", &[]), None);
        assert_eq!(verb("activate", &[json!(3)]), None);
    }

    /// **What a turn did is said in the entry's words**, a step by the state it
    /// left, and a turn that did nothing says nothing.
    #[test]
    fn what_a_turn_did_is_said_by_its_entry() {
        let mut history = History::new();
        let structure = history.register("text");
        let mut was = Stands::of(&history);
        let mut said = |history: &History| {
            let now = Stands::of(history);
            let said = now.since(&was);
            was = now;
            said
        };
        assert_eq!(said(&history), None);
        for label in ["cut", "paste"] {
            history.record(edit(structure, label));
        }
        assert_eq!(said(&history).as_deref(), Some("Paste"));
        assert_eq!(said(&history), None);
        history.step(Direction::To(1));
        assert_eq!(said(&history).as_deref(), Some("History: Cut"));
        // an undo and a redo name the entry they step over
        let (undone, all) = (Stands::of(&history), {
            history.step(Direction::To(2));
            Stands::of(&history)
        });
        assert_eq!(undone.step(&all).as_deref(), Some("Paste"));
        assert_eq!(all.step(&undone).as_deref(), Some("Paste"));
        assert_eq!(all.step(&all), None);
        history.step(Direction::To(1));
        // an edit over what was undone is the edit
        history.record(edit(structure, "join"));
        assert_eq!(said(&history).as_deref(), Some("Join"));
    }
}
