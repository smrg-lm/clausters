//! **The parameters an application's windows declare**: the id each one has at
//! the host, and the gestures on them.
//!
//! A value of a document is one parameter however many controls show it
//! (`clausters_editing::parameter`): a window declares it, its controls name
//! it, and what a hand writes on any of them comes back under its id as
//! `begin`, values and `end`. Which values a window has is its editor's to
//! say; what is here is the same for every one.
//!
//! - **[`Ids`]**: a parameter is asked for by the structure it is of and its
//!   name there, so two windows over one document show one parameter.
//! - **[`Gestures`]**: what an open gesture is (an edit, a hold over a curve, a
//!   refusal) is decided as it begins and kept until it ends, and the values
//!   of one gesture are **one entry** of the history.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value};

use clausters_core::wire::widgetids::{PARAMETER_BASE, PARAMETER_CAPACITY, WidgetIds};

/// The role a parameter's name is asked for under.
const ROLE: &str = "parameter";

/// The ids given, and what each names.
struct Table {
    ids: WidgetIds,
    owner: i64,
    names: HashMap<i32, String>,
}

/// **The ids of the parameters of every window of an application**, shared by
/// its editors.
#[derive(Clone)]
pub struct Ids(Arc<Mutex<Table>>);

impl Default for Ids {
    fn default() -> Self {
        let mut ids = WidgetIds::new(PARAMETER_BASE, PARAMETER_CAPACITY);
        let owner = ids.owner();
        Self(Arc::new(Mutex::new(Table {
            ids,
            owner,
            names: HashMap::new(),
        })))
    }
}

impl std::fmt::Debug for Ids {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ids")
    }
}

impl Ids {
    fn table(&self) -> std::sync::MutexGuard<'_, Table> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// **The id of parameter `name` of `structure`**: the same one every time
    /// it is asked for. `None` when there is none left.
    pub fn id(&self, structure: i64, name: &str) -> Option<i32> {
        let mut table = self.table();
        let owner = table.owner;
        let id = table.ids.id_for(owner, structure, ROLE, name)?;
        let id = i32::try_from(id).ok()?;
        table.names.entry(id).or_insert_with(|| name.to_string());
        Some(id)
    }

    /// What parameter `id` is called in its structure.
    pub fn name(&self, id: i32) -> Option<String> {
        self.table().names.get(&id).cloned()
    }
}

/// **`props` without the ones a parameter says** (`{"param": id}`): what is left
/// of a control to correct, since a parameter's value is stated once, under its
/// own id, and every control that names it shows it.
#[must_use]
pub fn own_props(mut props: Map<String, Value>) -> Map<String, Value> {
    props.retain(|_, value| value.get("param").is_none());
    props
}

/// One open gesture: what it is, as it was decided when it began.
#[derive(Clone, Debug)]
struct Open<W> {
    what: W,
    /// Whether it left an entry its next value continues.
    recorded: bool,
}

/// **The gestures open on a window's parameters**, `W` what the editor decided
/// each one is.
///
/// A gesture is one parameter's and one writer's. Its values after the first
/// one recorded continue that entry. A value that comes with no gesture around
/// it (a notch of the wheel, an arrow key) continues the entry before it when
/// that is the same parameter's, left the same way and with nothing between.
#[derive(Clone, Debug)]
pub struct Gestures<W> {
    open: HashMap<(i32, i64), Open<W>>,
    /// The parameter of the last entry, where a value alone left it.
    alone: Option<i32>,
}

impl<W> Default for Gestures<W> {
    fn default() -> Self {
        Self {
            open: HashMap::new(),
            alone: None,
        }
    }
}

impl<W> Gestures<W> {
    /// `writer` began to change `parameter`, which is `what`.
    pub fn begin(&mut self, parameter: i32, writer: i64, what: W) {
        let gesture = Open {
            what,
            recorded: false,
        };
        self.open.insert((parameter, writer), gesture);
    }

    /// It let go. Answers what the gesture was, if it had begun.
    pub fn end(&mut self, parameter: i32, writer: i64) -> Option<W> {
        self.open.remove(&(parameter, writer)).map(|g| g.what)
    }

    /// **Every gesture on `parameter` is over**, whoever makes it: it is of
    /// something else from here on.
    pub fn close(&mut self, parameter: i32) {
        self.open.retain(|(on, _), _| *on != parameter);
        self.alone = self.alone.filter(|alone| *alone != parameter);
    }

    /// **What the gesture open on `parameter` is**, whoever makes it: the
    /// host gives a parameter one writer at a time.
    pub fn open_on(&mut self, parameter: i32) -> Option<&mut W> {
        self.open
            .iter_mut()
            .find(|((on, _), _)| *on == parameter)
            .map(|(_, gesture)| &mut gesture.what)
    }

    /// **An edit of `parameter` left an entry.** Answers whether it continues
    /// the one before it.
    pub fn recorded(&mut self, parameter: i32) -> bool {
        let gesture = self
            .open
            .iter_mut()
            .find(|((on, _), _)| *on == parameter)
            .map(|(_, gesture)| gesture);
        match gesture {
            Some(gesture) => {
                self.alone = None;
                std::mem::replace(&mut gesture.recorded, true)
            }
            None => self.alone.replace(parameter) == Some(parameter),
        }
    }

    /// **Something else was recorded, or the history walked**: what comes next
    /// is an entry of its own.
    pub fn interrupted(&mut self) {
        self.alone = None;
        for gesture in self.open.values_mut() {
            gesture.recorded = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A name has one id**, shared by every window that asks, and another
    /// structure's of the same name is another parameter.
    #[test]
    fn a_name_has_one_id_in_its_structure() {
        let ids = Ids::default();
        let shared = ids.clone();
        let gain = ids.id(1, "track/10/gain").unwrap();
        assert_eq!(shared.id(1, "track/10/gain"), Some(gain));
        assert_ne!(ids.id(2, "track/10/gain"), Some(gain));
        assert_ne!(ids.id(1, "track/10/pan"), Some(gain));
        assert_eq!(shared.name(gain).as_deref(), Some("track/10/gain"));
        assert!(i64::from(gain) >= PARAMETER_BASE);
    }

    /// **The values of a gesture are one entry, and two gestures two**; what
    /// comes between ends the run.
    #[test]
    fn a_gesture_is_one_entry_and_a_run_of_notches_another() {
        let mut gestures = Gestures::default();
        gestures.begin(1, 7, ());
        assert!(!gestures.recorded(1), "the first opens it");
        assert!(gestures.recorded(1) && gestures.recorded(1));
        assert!(gestures.end(1, 7).is_some());
        assert!(gestures.end(1, 7).is_none(), "once");

        gestures.begin(1, 7, ());
        assert!(!gestures.recorded(1), "the next gesture is another entry");
        gestures.interrupted();
        assert!(!gestures.recorded(1), "and so is what follows a walk");
        gestures.end(1, 7);

        assert!(!gestures.recorded(1), "a notch");
        assert!(gestures.recorded(1), "another of the same");
        assert!(!gestures.recorded(2), "another parameter's");
        assert!(!gestures.recorded(1));
        gestures.interrupted();
        assert!(!gestures.recorded(1), "something came between");
    }
}
