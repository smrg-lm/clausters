//! **Preferences**: what a reader chooses once for an application, apart
//! from every file and every session, written once for all of them.
//!
//! An application says what may be chosen as **data**: its [`Section`]s,
//! each of [`Group`]s of [`Row`]s, a row being one preference -- its key,
//! its words, the values it takes ([`Kind`]) and the one it has until
//! somebody chooses another. The window that shows them ([`Shown`]), the
//! reading of a value a file or a script names ([`Row::accept`]) and the
//! value it falls back to all come from that table, so a preference is added
//! with a row and whoever reads it, and a section with an entry of the list.
//!
//! **They are each application's own** ([`Preferences::sections`]): the audio editor's, the
//! multitrack's, the roll's and the score's, by the word a client opens
//! each with. The engine they play on has its own too ([`engine`]), shown in
//! every application's window ([`Preferences::shown_in`]), and so have the
//! MIDI ports ([`midi`]), shown in those that play notes. A program over the
//! same host composes the same window over sections of its own, as the code
//! editor does.
//!
//! **A preference is in force as it is chosen**: in every window of its
//! application open then, through the verb a hand would use there
//! ([`Applied`]), and in every window opened after, which starts with it.
//! What is changed in a window from its menus stays the window's until the
//! preference is chosen again; what is kept with a document goes over the
//! preference as it opens, and what a script asks as it opens one goes over
//! both.
//!
//! What is chosen is held here ([`Preferences`]) and kept by the host, in a
//! file of the user's configuration: only what was chosen, so a value
//! nobody touched follows the application's.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

pub mod engine;
pub mod midi;
mod rows;
mod shown;

pub use rows::{
    CURSOR_IN_VIEW, PLAY_PAUSE, PLAY_STOP, SPACE_BAR, cursor_in_view, follow, grid, grid_lines,
    overview, ruler, snap, space_bar, stop_at_end,
};
pub(crate) use rows::{asked, transport_applied, turned};
pub use shown::{Change, Said, Shown};

/// What the window is called, and the File menu's entry less its dots.
pub const TITLE: &str = "Preferences";

/// The verb that shows them, in every application.
pub const VERB: &str = "preferences";

/// The verb that makes the settings a panel shows what a new window starts
/// with.
pub const SETTINGS_DEFAULT: &str = clausters_editing::verbs::SETTINGS_DEFAULT.name;

/// **The button a panel of settings ends with**: [`SETTINGS_DEFAULT`], in a
/// part of its own under what it keeps.
#[must_use]
pub fn default_button() -> [Value; 2] {
    let words = clausters_editing::verbs::SETTINGS_DEFAULT.label;
    [
        json!({"type": "separator"}),
        json!({"type": "button", "variant": "outline", "verb": SETTINGS_DEFAULT,
            "label": words, "tip": "Open new windows with these settings"}),
    ]
}

/// The widgets of a panel of settings named under `prefix`, one a row.
pub(crate) fn names(prefix: &str, groups: &[Group]) -> Vec<String> {
    let rows = groups.iter().flat_map(|group| &group.rows);
    rows.map(|row| format!("{prefix}:{}", row.key)).collect()
}

/// **What a report from widget `name` of such a panel changes**, as a request
/// of its one key: a choice reports the index of what was chosen, a field its
/// figure and a switch its state. `None` for a report that is not a value.
pub(crate) fn reported(prefix: &str, groups: &[Group], name: &str, value: &Value) -> Option<Value> {
    let part = name.strip_prefix(prefix)?.strip_prefix(':')?;
    let mut rows = groups.iter().flat_map(|group| &group.rows);
    let row = rows.find(|row| row.key == part)?;
    Some(json!({ part: row.read(value)? }))
}

/// **What such a panel shows**, a part a group, its widgets showing `held`;
/// `None` when the caller numbered none of them.
pub(crate) fn contents(
    prefix: &str,
    groups: &[Group],
    ids: &crate::forms::Ids,
    held: &Value,
) -> Option<Vec<Value>> {
    let parts = groups
        .iter()
        .map(|group| {
            let widgets = group.rows.iter().filter_map(|row| {
                let id = *ids.get(&format!("{prefix}:{}", row.key))?;
                Some(row.widget(id, &held[&row.key], true))
            });
            (group.title.as_str(), widgets.collect())
        })
        .collect();
    crate::panels::parted(parts)
}

/// The settings of a panel (`held`, by key) as the preferences of `app`
/// they are, of those its `sections` declare under `prefix`:
/// [`Preferences::under`], the other way.
#[must_use]
pub fn from_settings(app: &str, sections: &[Section], prefix: &str, held: &Value) -> Value {
    let values: Map<String, Value> = sections
        .iter()
        .flat_map(Section::rows)
        .filter_map(|r| {
            let value = held.get(r.key.strip_prefix(prefix)?)?;
            Some((r.key.clone(), value.clone()))
        })
        .collect();
    json!({ app: values })
}

/// **What a preference takes.**
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// On or off.
    Switch,
    /// One of several, each a value and what it is called.
    Choice(Vec<(Value, String)>),
    /// A number within `min` and `max`, moved by `step`.
    Number { min: f64, max: f64, step: f64 },
    /// A line of text.
    Text,
    /// **One of what the machine has, by its name** (its audio devices), and
    /// its own default for an empty one. The names are those found when the
    /// window is shown ([`Shown::offer`]); any name is taken and kept, since
    /// what is unplugged today is there tomorrow.
    Named(Vec<String>),
    /// **Several names**, as many as are wanted up to `most`: how many there
    /// are, each to be typed over and each to be taken out. One made is
    /// `word` and its number.
    Names { word: String, most: usize },
    /// A file or a folder, shown and not typed: what its buttons change.
    Path,
}

/// **One preference.**
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// What it is kept and named by.
    pub key: String,
    pub label: String,
    /// The sentence under it that says what it is for, or none.
    pub help: String,
    pub kind: Kind,
    /// What it is until somebody chooses another.
    pub factory: Value,
    /// Buttons beside it, each a name and its words: what is done about a
    /// preference rather than chosen among its values.
    pub buttons: Vec<(String, String)>,
}

impl Row {
    fn new(key: &str, label: &str, kind: Kind, factory: Value) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            help: String::new(),
            kind,
            factory,
            buttons: Vec::new(),
        }
    }

    /// A preference that is on or off, `on` until chosen.
    #[must_use]
    pub fn switch(key: &str, label: &str, on: bool) -> Self {
        Self::new(key, label, Kind::Switch, json!(on))
    }

    /// One of `options`, each a value and its words, `factory` until chosen.
    #[must_use]
    pub fn choice<V: Into<Value> + Clone>(
        key: &str,
        label: &str,
        options: &[(V, &str)],
        factory: impl Into<Value>,
    ) -> Self {
        let options = options
            .iter()
            .map(|(v, words)| (v.clone().into(), (*words).to_string()))
            .collect();
        Self::new(key, label, Kind::Choice(options), factory.into())
    }

    /// A number within `min` and `max`, moved by `step`.
    #[must_use]
    pub fn number(key: &str, label: &str, (min, max): (f64, f64), step: f64, factory: f64) -> Self {
        Self::new(key, label, Kind::Number { min, max, step }, json!(factory))
    }

    /// A line of text.
    #[must_use]
    pub fn text(key: &str, label: &str, factory: &str) -> Self {
        Self::new(key, label, Kind::Text, json!(factory))
    }

    /// One of what the machine has, its own default until chosen.
    #[must_use]
    pub fn found(key: &str, label: &str) -> Self {
        Self::new(key, label, Kind::Named(Vec::new()), json!(""))
    }

    /// Several names, one until chosen, each `word` and its number until it
    /// is typed over.
    #[must_use]
    pub fn names(key: &str, label: &str, word: &str, most: usize) -> Self {
        let word = word.to_string();
        let mut row = Self::new(key, label, Kind::Names { word, most }, Value::Null);
        row.factory = row.counted(&Value::Null, 1);
        row
    }

    /// **`held` as `count` names**: the last ones taken out, or as many as are
    /// missing made, each with the first number no other has.
    pub(crate) fn counted(&self, held: &Value, count: usize) -> Value {
        let mut names = listed_names(held);
        if let Kind::Names { word, most } = &self.kind {
            names.truncate(count);
            while names.len() < count.min(*most) {
                let mut made = (1..).map(|n| format!("{word} {n}"));
                names.extend(made.find(|name| !names.contains(name)));
            }
        }
        json!(names)
    }

    /// A file or a folder, which its buttons change.
    #[must_use]
    pub fn path(key: &str, label: &str, buttons: &[(&str, &str)]) -> Self {
        let mut row = Self::new(key, label, Kind::Path, Value::Null);
        row.buttons = buttons
            .iter()
            .map(|(name, words)| ((*name).into(), (*words).into()))
            .collect();
        row
    }

    /// With the sentence that says what it is for.
    #[must_use]
    pub fn helped(mut self, help: &str) -> Self {
        self.help = help.into();
        self
    }

    /// Under another key and other words: a setting of a panel's, shown
    /// among others.
    #[must_use]
    pub fn named(mut self, key: &str, label: &str) -> Self {
        self.key = key.into();
        self.label = label.into();
        self
    }

    /// Where `value` is among the options of a choice.
    fn index_of(&self, value: &Value) -> Option<usize> {
        let Kind::Choice(options) = &self.kind else {
            return None;
        };
        options.iter().position(|(v, _)| same(v, value))
    }

    /// **`value` as this preference holds it**, or why it is none of its
    /// values.
    ///
    /// # Errors
    ///
    /// A value of another kind, out of the range or among no option.
    pub fn accept(&self, value: &Value) -> Result<Value, String> {
        let key = &self.key;
        match &self.kind {
            Kind::Switch => value
                .as_bool()
                .or_else(|| value.as_f64().map(|n| n != 0.0))
                .map(Value::from)
                .ok_or_else(|| format!("{key} is on or off, not {value}")),
            Kind::Choice(options) => self
                .index_of(value)
                .map(|at| options[at].0.clone())
                .ok_or_else(|| {
                    let offered: Vec<&Value> = options.iter().map(|(v, _)| v).collect();
                    format!("{key} is one of {}, not {value}", json!(offered))
                }),
            Kind::Number { min, max, .. } => value
                .as_f64()
                .filter(|n| (*min..=*max).contains(n))
                .map(Value::from)
                .ok_or_else(|| format!("{key} is a number from {min} to {max}, not {value}")),
            Kind::Names { most, .. } => {
                // a count alone is that many of the names a new one has
                if let Some(count) = value.as_u64().filter(|n| *n <= *most as u64) {
                    return Ok(self.counted(&Value::Null, count as usize));
                }
                let names = listed_names(value);
                let named = names.iter().all(|name| !name.trim().is_empty());
                let apart = (1..names.len()).all(|i| !names[..i].contains(&names[i]));
                let whole = value
                    .as_array()
                    .is_some_and(|list| list.len() == names.len());
                (whole && names.len() <= *most && named && apart)
                    .then(|| json!(names))
                    .ok_or_else(|| {
                        format!("{key} is up to {most} names, no two alike, not {value}")
                    })
            }
            Kind::Text | Kind::Path | Kind::Named(_) => value
                .as_str()
                .map(Value::from)
                .ok_or_else(|| format!("{key} is text, not {value}")),
        }
    }

    /// **What its widget's report `value` comes to**: a choice reports the
    /// index of what was chosen, a switch its state, a field its figure or
    /// its text. `None` for a report that is not a value.
    #[must_use]
    pub fn read(&self, value: &Value) -> Option<Value> {
        let number = || {
            value
                .as_f64()
                .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
        };
        match &self.kind {
            Kind::Switch => number().map(|n| json!(n != 0.0)),
            Kind::Choice(options) => {
                let index = number()?.round().max(0.0) as usize;
                options.get(index).map(|(v, _)| v.clone())
            }
            Kind::Number { min, max, .. } => number().map(|n| json!(n.clamp(*min, *max))),
            Kind::Text => value.as_str().map(Value::from),
            Kind::Named(names) => match number()?.round().max(0.0) as usize {
                0 => Some(json!("")),
                // past the names is the one it has and nobody found
                index => names.get(index - 1).map(|name| json!(name)),
            },
            // read against the names there are ([`Self::counted`])
            Kind::Names { .. } => None,
            Kind::Path => None,
        }
    }

    /// **Its control, showing `value`**, numbered `id`: a switch, a choice
    /// of the options, a figure with its steps, a field, or the path.
    /// `labelled` writes its name on it, as a panel beside the work does, and
    /// its help is the tip; without, a form writes the name over it and the
    /// help under it.
    #[must_use]
    pub fn widget(&self, id: i32, value: &Value, labelled: bool) -> Value {
        let mut widget = match &self.kind {
            Kind::Switch => json!({"type": "toggle", "label": self.label}),
            Kind::Choice(options) => json!({"type": "choice",
                "options": options.iter().map(|(_, words)| words).collect::<Vec<_>>()}),
            Kind::Number { min, max, step } => json!({"type": "number", "stepper": true,
                "min": min, "max": max, "step": step}),
            Kind::Text => json!({"type": "text"}),
            Kind::Named(_) => json!({"type": "choice"}),
            Kind::Names { most, .. } => json!({"type": "number", "stepper": true,
                "min": 0, "max": most, "step": 1}),
            Kind::Path => json!({"type": "label", "variant": "path"}),
        };
        if let Some(map) = widget.as_object_mut() {
            map.insert("id".into(), json!(id));
            if labelled {
                map.insert("label".into(), json!(self.label));
                if !self.help.is_empty() {
                    map.insert("tip".into(), json!(self.help));
                }
            }
            map.extend(self.showing(value));
        }
        widget
    }

    /// **The prop its control shows `value` by**: what it is corrected with.
    #[must_use]
    pub fn showing(&self, value: &Value) -> Map<String, Value> {
        let (prop, shown) = match &self.kind {
            Kind::Named(names) => {
                let (options, index) = offered(names, value.as_str().unwrap_or_default());
                return Map::from_iter([
                    ("options".to_string(), json!(options)),
                    ("index".to_string(), json!(index)),
                ]);
            }
            Kind::Switch => ("value", json!(u8::from(value == &json!(true)))),
            Kind::Names { .. } => ("value", json!(listed_names(value).len())),
            Kind::Choice(_) => ("index", json!(self.index_of(value).unwrap_or(0))),
            Kind::Number { .. } | Kind::Text => ("value", value.clone()),
            Kind::Path => ("text", json!(value.as_str().unwrap_or_default())),
        };
        Map::from_iter([(prop.to_string(), shown)])
    }
}

/// **What a choice among `names` offers where `name` is the one it has**, and
/// where that is: the machine's default, the names, and `name` itself where
/// it is none of them.
fn offered(names: &[String], name: &str) -> (Vec<String>, usize) {
    let mut options = vec!["System default".to_string()];
    options.extend(names.iter().cloned());
    if name.is_empty() {
        return (options, 0);
    }
    let at = names.iter().position(|n| n == name);
    let at = at.unwrap_or_else(|| {
        options.push(format!("{name} (not found)"));
        names.len()
    });
    (options, at + 1)
}

/// The names `value` lists.
pub(crate) fn listed_names(value: &Value) -> Vec<String> {
    let names = value.as_array().into_iter().flatten();
    names
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

/// Whether two values are one: numbers by what they come to, since `1` and
/// `1.0` are written alike by whoever writes a file.
fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() < 1e-6,
        _ => a == b,
    }
}

/// **Preferences that read together**, under a title; none for the only
/// group of a section.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub title: String,
    pub rows: Vec<Row>,
}

impl Group {
    #[must_use]
    pub fn new(title: &str, rows: Vec<Row>) -> Self {
        Self {
            title: title.into(),
            rows,
        }
    }
}

/// **One page of the window**, by the name a caller opens it at.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub name: String,
    pub title: String,
    pub groups: Vec<Group>,
    /// The word its preferences are kept under, where that is not the
    /// window's own: a section every application shows. Empty for its own.
    pub of: &'static str,
    /// What there is to know of it before choosing, over its rows.
    pub about: &'static str,
}

impl Section {
    #[must_use]
    pub fn new(name: &str, title: &str, groups: Vec<Group>) -> Self {
        Self {
            name: name.into(),
            title: title.into(),
            groups,
            of: "",
            about: "",
        }
    }

    /// Headed by `about`, what there is to know before choosing.
    #[must_use]
    pub fn about(mut self, about: &'static str) -> Self {
        self.about = about;
        self
    }

    /// Kept under `word`, whichever application's window shows it.
    #[must_use]
    pub fn of(mut self, word: &'static str) -> Self {
        self.of = word;
        self
    }

    /// Its preferences, in order.
    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.groups.iter().flat_map(|g| &g.rows)
    }
}

/// The titles the applications' sections share, so each is in the same
/// words and the same place whichever opens the window.
pub mod titles {
    pub const PLAYBACK: (&str, &str) = ("playback", "Playback");
    pub const EDITING: (&str, &str) = ("editing", "Editing");
    pub const DISPLAY: (&str, &str) = ("display", "Display");
}

/// A section under one of the shared [`titles`], of one group.
pub(crate) fn section((name, title): (&str, &str), rows: Vec<Row>) -> Section {
    Section::new(name, title, vec![Group::new("", rows)])
}

/// **What a set of applications declares**, each by the word a client opens
/// it with: the table [`Preferences`] reads by. The editing context holds the
/// applications' own (`crate::editing::preferences`), since it opens them
/// all.
pub type Table = [(&'static str, Vec<Section>)];

/// **How a preference chosen reaches a window open over its application**:
/// by what a hand or a client does there, so a window is moved by one path
/// whoever moves it.
#[derive(Clone, Debug, PartialEq)]
pub enum Applied {
    /// A verb that chooses one of several (`follow_page`, `ruler_time`,
    /// `view_both`), performed as a menu entry is.
    Choose(String),
    /// A switch's verb (`view_rms`, `snap`), performed only where the window
    /// does not stand as `on` already.
    Turn(String, bool),
    /// An action of the window's door, as a client asks it (`set_spectrogram`
    /// with its settings, a grid's step).
    Act(Value),
}

/// The audio editor.
pub const AUDIO: &str = "audio";
/// The multitrack editor.
pub const MULTITRACK: &str = "multitrack";
/// The roll.
pub const NOTES: &str = "notes";
/// The score editor.
pub const SCORE: &str = "score";
/// The engine they all play on, which is no application and has preferences
/// as each has ([`engine`]).
pub const ENGINE: &str = "engine";

/// The MIDI ports they hear and play out of, which are the program's
/// ([`midi`]).
pub const MIDI: &str = "midi";

/// **What was chosen**, by application and key, whatever was not being the
/// application's own.
#[derive(Clone, PartialEq)]
pub struct Preferences {
    /// What may be chosen, and what each is until it is.
    table: &'static Table,
    chosen: BTreeMap<String, Map<String, Value>>,
}

impl std::fmt::Debug for Preferences {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Preferences")
            .field("chosen", &self.chosen)
            .finish_non_exhaustive()
    }
}

impl Preferences {
    /// **Nothing chosen** of what `table` declares: every preference its
    /// application's own.
    #[must_use]
    pub fn new(table: &'static Table) -> Self {
        Self {
            table,
            chosen: BTreeMap::new(),
        }
    }

    /// What application `app` declares, or nothing for a word none has.
    #[must_use]
    pub fn sections(&self, app: &str) -> &'static [Section] {
        self.table
            .iter()
            .find(|(name, _)| *name == app)
            .map_or(&[], |(_, sections)| sections)
    }

    /// **What the window of application `app` shows**: its own sections, and
    /// the engine's and, in one that plays notes, the MIDI ports', where the
    /// table declares them.
    #[must_use]
    pub fn shown_in(&self, app: &str) -> Vec<Section> {
        let ports = [MULTITRACK, NOTES, SCORE].contains(&app).then_some(MIDI);
        let shared = [ENGINE].into_iter().chain(ports);
        let shared = shared.flat_map(|word| {
            let sections = self.sections(word).iter();
            sections.map(move |section| section.clone().of(word))
        });
        self.sections(app).iter().cloned().chain(shared).collect()
    }

    /// Several names ([`Kind::Names`]).
    #[must_use]
    pub fn names(&self, app: &str, key: &str) -> Vec<String> {
        listed_names(&self.get(app, key))
    }

    /// The preference `key` of application `app`.
    #[must_use]
    pub fn row(&self, app: &str, key: &str) -> Option<&'static Row> {
        self.sections(app)
            .iter()
            .flat_map(Section::rows)
            .find(|r| r.key == key)
    }

    /// **What a kept file says** (`{"audio": {"rms": false}}`), and what of
    /// it was passed over, in words: a value its preference does not take
    /// reads as not chosen, and what no application declares is another
    /// version's.
    #[must_use]
    pub fn read(&self, kept: &Value) -> (Self, Vec<String>) {
        let mut read = Self::new(self.table);
        let mut passed = Vec::new();
        for (app, values) in kept.as_object().into_iter().flatten() {
            for (key, value) in values.as_object().into_iter().flatten() {
                let Some(row) = self.row(app, key) else {
                    continue;
                };
                match row.accept(value) {
                    Ok(value) => read.put(app, key, value),
                    Err(why) => passed.push(format!("{app}: {why}")),
                }
            }
        }
        (read, passed)
    }

    fn put(&mut self, app: &str, key: &str, value: Value) {
        self.chosen
            .entry(app.to_string())
            .or_default()
            .insert(key.to_string(), value);
    }

    /// **The preference `key` of `app`**: what was chosen, or the
    /// application's own. Null for one nobody declares.
    #[must_use]
    pub fn get(&self, app: &str, key: &str) -> Value {
        self.chosen
            .get(app)
            .and_then(|values| values.get(key))
            .cloned()
            .or_else(|| self.row(app, key).map(|r| r.factory.clone()))
            .unwrap_or_default()
    }

    /// A preference that is on or off.
    #[must_use]
    pub fn on(&self, app: &str, key: &str) -> bool {
        self.get(app, key) == json!(true)
    }

    /// A preference chosen by a word.
    #[must_use]
    pub fn word(&self, app: &str, key: &str) -> String {
        self.get(app, key).as_str().unwrap_or_default().to_string()
    }

    /// A preference that is a number.
    #[must_use]
    pub fn number(&self, app: &str, key: &str) -> f64 {
        self.get(app, key).as_f64().unwrap_or_default()
    }

    /// **The preferences of `app` under `prefix`**, less the prefix, as one
    /// request: what a panel's settings are set with.
    #[must_use]
    pub fn under(&self, app: &str, prefix: &str) -> Value {
        self.sections(app)
            .iter()
            .flat_map(Section::rows)
            .filter_map(|r| {
                let name = r.key.strip_prefix(prefix)?;
                Some((name.to_string(), self.get(app, &r.key)))
            })
            .collect::<Map<_, _>>()
            .into()
    }

    /// **What is in force now that was not in `before`**, by application
    /// and key: what the windows open are moved by.
    #[must_use]
    pub fn changed(&self, before: &Preferences) -> BTreeMap<String, Map<String, Value>> {
        let mut out: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
        for (app, sections) in self.table {
            for row in sections.iter().flat_map(Section::rows) {
                let now = self.get(app, &row.key);
                if !same(&now, &before.get(app, &row.key)) {
                    out.entry((*app).to_string())
                        .or_default()
                        .insert(row.key.clone(), now);
                }
            }
        }
        out
    }

    /// **Every preference in force**, by application: what a client reads.
    #[must_use]
    pub fn all(&self) -> Value {
        self.table
            .iter()
            .map(|(app, sections)| {
                let values: Map<String, Value> = sections
                    .iter()
                    .flat_map(Section::rows)
                    .map(|r| (r.key.clone(), self.get(app, &r.key)))
                    .collect();
                ((*app).to_string(), Value::Object(values))
            })
            .collect::<Map<_, _>>()
            .into()
    }

    /// **Chooses what `request` names** (`{"audio": {"rms": false}}`), a
    /// null giving one back to the application's own: whole, or not at all
    /// and why. Answers what moved, as the same shape, for whoever keeps it.
    ///
    /// # Errors
    ///
    /// An application or a key nobody declares, or a value the preference
    /// does not take.
    pub fn set(&mut self, request: &Value) -> Result<Value, String> {
        let mut next = self.clone();
        let mut moved: Map<String, Value> = Map::new();
        let apps = request
            .as_object()
            .ok_or("preferences are set as {application: {key: value}}")?;
        for (app, values) in apps {
            if self.sections(app).is_empty() {
                let known: Vec<&str> = self.table.iter().map(|(a, _)| *a).collect();
                return Err(format!(
                    "{app:?} is no application with preferences: {known:?}"
                ));
            }
            let values = values
                .as_object()
                .ok_or_else(|| format!("{app}'s preferences are {{key: value}}"))?;
            for (key, value) in values {
                let row = self
                    .row(app, key)
                    .ok_or_else(|| format!("{app} has no preference {key:?}"))?;
                let kept = if value.is_null() {
                    if let Some(values) = next.chosen.get_mut(app) {
                        values.remove(key);
                    }
                    Value::Null
                } else {
                    let value = row.accept(value).map_err(|why| format!("{app}: {why}"))?;
                    next.put(app, key, value.clone());
                    value
                };
                let of_app = moved.entry(app.clone()).or_insert_with(|| json!({}));
                of_app[key] = kept;
            }
        }
        next.chosen.retain(|_, values| !values.is_empty());
        *self = next;
        Ok(Value::Object(moved))
    }
}

/// **What a kept file holds once `moved` is laid over it** ([`Preferences::set`]'s
/// answer): the rest of it as it was, what another version wrote included,
/// or why it cannot be -- text that is no JSON object is a reader's file
/// with a mistake in it, and writing over it would lose what it says.
///
/// # Errors
///
/// `kept` holds something that is not a JSON object.
pub fn merged(kept: Option<&[u8]>, moved: &Value) -> Result<Vec<u8>, String> {
    let mut whole = match kept.filter(|bytes| !bytes.trim_ascii().is_empty()) {
        None => Map::new(),
        Some(bytes) => match serde_json::from_slice(bytes) {
            Ok(Value::Object(whole)) => whole,
            Ok(_) => return Err("it is no JSON object".into()),
            Err(e) => return Err(e.to_string()),
        },
    };
    for (app, values) in moved.as_object().into_iter().flatten() {
        let of_app = whole.entry(app.clone()).or_insert_with(|| json!({}));
        if !of_app.is_object() {
            *of_app = json!({});
        }
        for (key, value) in values.as_object().into_iter().flatten() {
            if let Some(map) = of_app.as_object_mut() {
                if value.is_null() {
                    map.remove(key);
                } else {
                    map.insert(key.clone(), value.clone());
                }
            }
        }
    }
    whole.retain(|_, values| values.as_object().is_none_or(|v| !v.is_empty()));
    serde_json::to_vec_pretty(&Value::Object(whole)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
