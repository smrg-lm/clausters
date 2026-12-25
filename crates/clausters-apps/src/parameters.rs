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
//! - **`Worth`**: what a parameter is worth, as the host is told it.
//! - **A field over the things held** in a window (`held_name`) is a
//!   parameter too, the window's own, since the hold is.
//! - **[`Gestures`]**: what an open gesture is (an edit, a hold over a curve, a
//!   refusal) is decided as it begins and kept until it ends, and the values
//!   of one gesture are **one entry** of the history.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value, json};

use clausters_core::wire::widgetids::{PARAMETER_BASE, PARAMETER_CAPACITY, WidgetIds};
use clausters_editing::conversation::Correction;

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

/// **`corrected` without what its parameters say**: a control's value is stated
/// once, under the id of the parameter it shows.
pub(crate) fn stated_apart(
    corrected: impl IntoIterator<Item = (i32, Map<String, Value>)>,
) -> Vec<Correction> {
    corrected
        .into_iter()
        .map(|(id, props)| (id, own_props(props)))
        .filter(|(_, props)| !props.is_empty())
        .map(|(id, props)| Correction {
            widget: i64::from(id),
            props: Value::Object(props),
        })
        .collect()
}

/// **What the field `field` over the things held in `window` is called**: the
/// window's own, since what is held is.
pub(crate) fn held_name(window: i32, field: &str) -> String {
    format!("held/{window}/{field}")
}

/// **The field a name [`held_name`] made is of**, where it is `window`'s.
pub(crate) fn held_field(name: &str, window: i32) -> Option<&str> {
    let (of, field) = name.strip_prefix("held/")?.split_once('/')?;
    (of.parse() == Ok(window)).then_some(field)
}

/// What a parameter is worth now, as the host is told it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Worth {
    /// Its id at the host.
    pub id: i32,
    /// Its value.
    pub value: f64,
    /// The bus of the curve that drives it, while the engine sounds it.
    pub reads: Option<i32>,
    /// What a double click puts it back at: nothing over a curve, since a
    /// hand on it holds it rather than setting it.
    pub default: Option<f64>,
}

impl Worth {
    /// What the host is told of it beside its id.
    fn props(&self) -> Map<String, Value> {
        let mut props = Map::new();
        props.insert("value".into(), json!(self.value));
        props.insert("reads".into(), json!(self.reads));
        props.insert("default".into(), json!(self.default));
        props
    }

    /// The parameter told what it is worth.
    pub fn correction(&self) -> Correction {
        Correction {
            widget: i64::from(self.id),
            props: Value::Object(self.props()),
        }
    }

    /// **What a window's `params` says of it**: its owner answers its reports.
    pub fn declared(&self) -> Value {
        let mut props = self.props();
        props.insert("id".into(), json!(self.id));
        props.insert("answers".into(), json!(1));
        Value::Object(props)
    }
}

/// **What a report of `value` on parameter `id`, now `worth`, is answered with
/// of it.** An answer that says no value took the one reported, so one that is
/// worth something else says it, and one that is not does not.
pub(crate) fn answered(
    id: i32,
    value: f64,
    worth: Option<&Worth>,
    corrections: &mut Vec<Correction>,
) {
    corrections.retain(|c| {
        c.widget != i64::from(id) || worth.is_none_or(|w| w.value != value || w.reads.is_some())
    });
    let told = corrections.iter().any(|c| c.widget == i64::from(id));
    if let Some(worth) = worth.filter(|w| !told && w.value != value) {
        corrections.push(worth.correction());
    }
}

/// **What a gesture is, as its editor decided it**, with where it began.
pub(crate) trait Began {
    /// Something else moved what it edits: it counts from there on.
    fn restart(&mut self);
}

/// An edit counted from where what it moves stood, kept from its first value.
impl<T> Began for Option<T> {
    fn restart(&mut self) {
        *self = None;
    }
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
/// one recorded continue that entry, and so do the ones of another parameter the
/// same writer has open with it: a point that is two parameters, dragged, is one
/// entry. A value that comes with no gesture around
/// it (a notch of the wheel, an arrow key) continues the entry before it when
/// that is the same parameter's, left the same way and with nothing between.
#[derive(Clone, Debug)]
pub struct Gestures<W> {
    open: HashMap<(i32, i64), Open<W>>,
    /// The parameter of the last entry, where a value alone left it.
    alone: Option<i32>,
    /// **How far each field that is a change has moved what is held**, since
    /// it was held or since something else moved it.
    moved: HashMap<i32, f64>,
    /// The ones that count from none again because something else moved it,
    /// whose fields still show how far they went until they are told.
    begun_again: Vec<i32>,
    /// Whether what lands now is an edit of one of these gestures, which
    /// interrupts none.
    own: bool,
}

impl<W> Default for Gestures<W> {
    fn default() -> Self {
        Self {
            open: HashMap::new(),
            alone: None,
            moved: HashMap::new(),
            begun_again: Vec::new(),
            own: false,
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
        self.moved.remove(&parameter);
        self.begun_again.retain(|id| *id != parameter);
    }

    /// [`Self::close`] for each of `parameters`.
    pub fn close_all(&mut self, parameters: impl IntoIterator<Item = i32>) {
        for parameter in parameters {
            self.close(parameter);
        }
    }

    /// **The changes something else began again**, which no edit's own values
    /// say: what a window is corrected with after one tells them too.
    pub(crate) fn begun_again(&self) -> &[i32] {
        &self.begun_again
    }

    /// How far the change `parameter` is has moved what is held.
    pub fn moved(&self, parameter: i32) -> f64 {
        self.moved.get(&parameter).copied().unwrap_or(0.0)
    }

    /// **An edit of `parameter` begins to land**, which makes the change it is,
    /// for one that is, `moved`. Answers what it was, for [`Self::made`].
    pub(crate) fn makes(&mut self, parameter: i32, moved: Option<f64>) -> Option<f64> {
        self.own = true;
        self.begun_again.retain(|id| *id != parameter);
        match moved {
            Some(moved) => self.moved.insert(parameter, moved),
            None => self.moved.remove(&parameter),
        }
    }

    /// **It landed, or was refused**: then the change is what it `was`.
    pub(crate) fn made(&mut self, parameter: i32, refused: bool, was: Option<f64>) {
        self.own = false;
        if refused {
            match was {
                Some(was) => self.moved.insert(parameter, was),
                None => self.moved.remove(&parameter),
            };
        }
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
        let writer = self.open.keys().find(|(on, _)| *on == parameter);
        let Some(&(_, writer)) = writer else {
            return self.alone.replace(parameter) == Some(parameter);
        };
        self.alone = None;
        let hand = self.open.iter_mut().filter(|((_, by), _)| *by == writer);
        let mut continues = false;
        for ((on, _), gesture) in hand {
            continues |= gesture.recorded;
            gesture.recorded |= *on == parameter;
        }
        continues
    }

    /// **Something else was recorded, or the history walked**: what comes next
    /// is an entry of its own, counted from where that left things. An edit of
    /// one of these gestures ([`Self::makes`]) is not something else.
    pub(crate) fn interrupted(&mut self)
    where
        W: Began,
    {
        if self.own {
            return;
        }
        self.alone = None;
        let went = self.moved.drain().filter(|(_, moved)| *moved != 0.0);
        self.begun_again.extend(went.map(|(id, _)| id));
        for gesture in self.open.values_mut() {
            gesture.recorded = false;
            gesture.what.restart();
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
        gestures.begin(1, 7, None::<()>);
        assert!(!gestures.recorded(1), "the first opens it");
        assert!(gestures.recorded(1) && gestures.recorded(1));
        assert!(gestures.end(1, 7).is_some());
        assert!(gestures.end(1, 7).is_none(), "once");

        gestures.begin(1, 7, Some(()));
        assert!(!gestures.recorded(1), "the next gesture is another entry");
        gestures.interrupted();
        assert_eq!(gestures.open_on(1), Some(&mut None), "from there on");
        assert!(!gestures.recorded(1), "and so is what follows a walk");
        gestures.end(1, 7);

        assert!(!gestures.recorded(1), "a notch");
        assert!(gestures.recorded(1), "another of the same");
        assert!(!gestures.recorded(2), "another parameter's");
        assert!(!gestures.recorded(1));
        gestures.interrupted();
        assert!(!gestures.recorded(1), "something came between");
    }

    /// **A hand that moves two parameters at once leaves one entry**, and
    /// another writer's gesture beside it its own.
    #[test]
    fn one_writer_s_gestures_are_one_entry() {
        let mut gestures = Gestures::default();
        for (parameter, writer) in [(1, 7), (2, 7), (3, 8)] {
            gestures.begin(parameter, writer, None::<()>);
        }
        assert!(!gestures.recorded(1), "the first opens it");
        assert!(gestures.recorded(2), "the other axis of the same drag");
        assert!(!gestures.recorded(3), "another hand");
        gestures.interrupted();
        assert!(!gestures.recorded(2) && gestures.recorded(1));
        gestures.end(1, 7);
        gestures.end(2, 7);
        gestures.begin(2, 7, None);
        assert!(!gestures.recorded(2), "the next drag");
    }

    /// **A change is counted until something else moves what it is of**: its
    /// own edits keep it, one refused leaves it as it was, and an undo or
    /// other things held begin it again.
    #[test]
    fn a_change_is_counted_until_something_else_moves_it() {
        let mut gestures: Gestures<Option<()>> = Gestures::default();
        let land = |gestures: &mut Gestures<Option<()>>, to: f64, refused: bool| {
            let was = gestures.makes(1, Some(to));
            gestures.interrupted();
            gestures.made(1, refused, was);
        };
        land(&mut gestures, 2.0, false);
        assert_eq!(gestures.moved(1), 2.0);
        land(&mut gestures, 3.0, true);
        assert_eq!(gestures.moved(1), 2.0, "refused");
        gestures.interrupted();
        assert_eq!(gestures.moved(1), 0.0, "an undo");
        assert_eq!(gestures.begun_again(), [1], "to be told");
        land(&mut gestures, 2.0, false);
        gestures.close(1);
        assert_eq!(gestures.moved(1), 0.0, "others held");
    }
}
