//! **A menu is a tree of entries**: what a window's `menu`, a widget's
//! `context` and a button's `menu` all hold, and what a popup lists.
//!
//! It is a prop value and not a node of the widget tree. A menu is shown in
//! three places -- along a window as a bar, at the pointer as a context menu,
//! under a button -- and in none of them is it laid out among the widgets: it
//! opens over them, in the host's popup layer ([`super::popup`]). So the tree
//! is data a prop carries, the way a patcher's `boxes` are, and what a pick
//! reports is the entry's **verb**, the name whoever owns the window answers
//! to.
//!
//! **The wire.** An entry is a JSON object -- `label`, `verb` (the label when
//! it names none), `enabled`, `icon`, `aside` (what it says beside its
//! label, quieter: a recent file's folder), `short` (what the button that
//! opens the list shows while this is the choice in force), and one of: `checked` (a check),
//! `group` with `checked` (one of several: the entries of a list that share a
//! group), `menu` (a submenu holding entries of its own), `recent` (the
//! files used recently of the kinds it lists, a submenu the host fills as
//! the list opens: `host::recent`), `midi_inputs` (a submenu the host fills
//! the same way with the MIDI inputs there are), `midi_outputs` (the same
//! with the outputs, its value the label of the row that chooses none). The string `"-"` is a separator. On
//! the scalar wire (`/gui_set`) the whole list rides as its JSON string,
//! like `theme` and `points`.

use clausters_editing::intake::truthy;
use serde_json::{Map, Value};

/// **What an Open Recent lists**: the files of some kinds (their
/// extensions, every file for none), or the projects the host has been in,
/// which `host::recent` fills the entry with as the list opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listed {
    Files(Vec<String>),
    Projects,
}

/// What an entry is, beside its label.
#[derive(Debug, Clone, PartialEq)]
pub enum EntryKind {
    /// A command: a pick reports its verb.
    Action,
    /// A switch: a pick flips it and reports the verb with the new state.
    Check(bool),
    /// One of several: the entries of one list sharing `group`. A pick turns
    /// this one on and the others off, and reports the verb.
    Radio { group: String, on: bool },
    /// A line between groups of entries; never picked.
    Separator,
    /// An entry that opens a list of its own.
    Submenu(Vec<Entry>),
    /// **A line naming the rows under it**: a section of a key sheet. Read,
    /// never picked, and never on the wire -- the host writes it.
    Heading,
    /// **A row that is read and never picked**: a key sheet's verb, with its
    /// keys in [`Entry::key`]. Never on the wire either.
    Note,
    /// **The files used recently of these kinds** (their extensions, every
    /// file for none), or the projects: the `recent` prop of an Open
    /// Recent, which the host fills as a submenu when the list opens
    /// (`host::recent`).
    Recent(Listed),
    /// **The MIDI ports there are**, one way: the `midi_inputs` prop or the
    /// `midi_outputs` one, which the host fills as a submenu when the list
    /// opens, with the one its verb's action reads in force ([`midi_ports`]).
    MidiPorts(MidiWay),
    /// **One value of its verb's**, in force or not: a pick reports the verb
    /// and this. Never on the wire.
    Value { value: String, on: bool },
    /// **A file used recently**, as the host listed it: a pick reports
    /// `open_recent` and this path. Never on the wire.
    RecentFile(String),
    /// **The entry that clears what an Open Recent lists** from the list;
    /// the host's own, never reported and never on the wire.
    ClearRecent(Listed),
}

/// **Why there are no ports to name.** The last three are a browser's, which
/// asks the person before a page has any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoPorts {
    /// Nothing opened them, or they could not be.
    #[default]
    Closed,
    /// The browser was asked, and has not answered.
    Asked,
    /// The person, or the browser for them, said no.
    Refused,
    /// This browser gives no page any.
    Unsupported,
}

impl NoPorts {
    /// What a list says in place of the ports.
    #[must_use]
    pub fn said(self) -> &'static str {
        match self {
            Self::Closed => "MIDI is not open",
            Self::Asked => "Waiting for the browser's permission",
            Self::Refused => "The browser gave no permission",
            Self::Unsupported => "This browser has no MIDI",
        }
    }
}

/// **Which ports a [`EntryKind::MidiPorts`] lists.**
#[derive(Debug, Clone, PartialEq)]
pub enum MidiWay {
    /// Those notes come in at, every one of them first.
    Inputs,
    /// Those notes go out of, under the row that names none, called so.
    Outputs(String),
}

/// One entry of a menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub label: String,
    /// What a pick reports. `None` only for a separator.
    pub verb: Option<String>,
    pub kind: EntryKind,
    pub enabled: bool,
    /// A glyph of the font drawn before the label (see `host::font`).
    pub icon: Option<char>,
    /// **What the entry says beside its label**, quieter and cut first: a
    /// recent file's folder after its name. The `aside` prop.
    pub aside: Option<String>,
    /// **The entry in a word or two**, where its label is too long: what the
    /// button that opens the list shows while this is the choice in force.
    /// The `short` prop.
    pub short: Option<String>,
    /// The chord bound to this entry's verb, drawn at the right of its row.
    /// Not a prop: the host writes it from its key table when the list opens
    /// ([`show_keys`]), so a list shows the keys of the moment it opened.
    pub key: Option<String>,
}

impl Entry {
    /// A plain row with no verb of its own -- what a chooser lists: a pick is
    /// answered by the element that opened the list, by position.
    pub fn option(label: &str, on: bool) -> Entry {
        Entry {
            label: label.to_string(),
            verb: None,
            kind: EntryKind::Radio {
                group: String::new(),
                on,
            },
            enabled: true,
            icon: None,
            key: None,
            aside: None,
            short: None,
        }
    }

    /// A section's title in a list that is read rather than picked from.
    pub fn heading(label: &str) -> Entry {
        Entry {
            label: label.to_string(),
            verb: None,
            kind: EntryKind::Heading,
            enabled: true,
            icon: None,
            key: None,
            aside: None,
            short: None,
        }
    }

    /// A row that is read: `label`, and `key` at its right.
    pub fn note(label: &str, key: &str) -> Entry {
        Entry {
            label: label.to_string(),
            verb: None,
            kind: EntryKind::Note,
            enabled: true,
            icon: None,
            key: Some(key.to_string()),
            aside: None,
            short: None,
        }
    }

    /// A command: a pick performs `verb`.
    pub fn action(label: &str, verb: &str) -> Entry {
        Entry {
            label: label.to_string(),
            verb: Some(verb.to_string()),
            kind: EntryKind::Action,
            enabled: true,
            icon: None,
            key: None,
            aside: None,
            short: None,
        }
    }

    /// A switch drawn `on` or off: a pick performs `verb`, which names the
    /// state it asks for.
    pub fn check(label: &str, verb: &str, on: bool) -> Entry {
        Entry {
            kind: EntryKind::Check(on),
            ..Entry::action(label, verb)
        }
    }

    /// A submenu: `entries`, opened from a row labelled `label`.
    pub fn opens(label: &str, entries: Vec<Entry>) -> Entry {
        Entry {
            label: label.to_string(),
            verb: None,
            kind: EntryKind::Submenu(entries),
            enabled: true,
            icon: None,
            key: None,
            aside: None,
            short: None,
        }
    }

    /// This entry, drawn and never picked.
    #[must_use]
    pub fn disabled(self) -> Entry {
        Entry {
            enabled: false,
            ..self
        }
    }

    pub fn separator() -> Entry {
        Entry {
            label: String::new(),
            verb: None,
            kind: EntryKind::Separator,
            enabled: false,
            icon: None,
            key: None,
            aside: None,
            short: None,
        }
    }

    /// Whether a pointer or a key can land on this entry.
    pub fn pickable(&self) -> bool {
        self.enabled
            && !matches!(
                self.kind,
                EntryKind::Separator | EntryKind::Heading | EntryKind::Note
            )
    }

    pub fn is_separator(&self) -> bool {
        matches!(self.kind, EntryKind::Separator)
    }

    /// The entries this one opens, when it is a submenu.
    pub fn submenu(&self) -> Option<&[Entry]> {
        match &self.kind {
            EntryKind::Submenu(entries) => Some(entries),
            _ => None,
        }
    }

    /// Whether the entry can ever draw a mark, so its list keeps the gutter
    /// for it whether or not this one is on.
    pub fn can_mark(&self) -> bool {
        matches!(
            self.kind,
            EntryKind::Check(_) | EntryKind::Radio { .. } | EntryKind::Value { .. }
        )
    }

    /// Whether the entry draws a mark: a check that is on, or the chosen one
    /// of a group.
    pub fn marked(&self) -> bool {
        matches!(
            self.kind,
            EntryKind::Check(true)
                | EntryKind::Radio { on: true, .. }
                | EntryKind::Value { on: true, .. }
        )
    }

    fn from_value(v: &Value) -> Option<Entry> {
        match v {
            Value::String(s) if s == "-" => Some(Entry::separator()),
            // A bare string is the shortest action: its label is its verb.
            Value::String(s) => Some(Entry {
                label: s.clone(),
                verb: Some(s.clone()),
                kind: EntryKind::Action,
                enabled: true,
                icon: None,
                key: None,
                aside: None,
                short: None,
            }),
            Value::Object(o) => Entry::from_object(o),
            _ => None,
        }
    }

    fn from_object(o: &Map<String, Value>) -> Option<Entry> {
        if o.get("separator").and_then(Value::as_bool) == Some(true) {
            return Some(Entry::separator());
        }
        let label = o.get("label").and_then(Value::as_str)?.to_string();
        let verb = o
            .get("verb")
            .and_then(Value::as_str)
            .map_or_else(|| label.clone(), str::to_string);
        let checked = o.get("checked").and_then(truthy);
        let kind = if let Some(kinds) = o.get("recent") {
            EntryKind::Recent(if kinds.as_str() == Some("projects") {
                Listed::Projects
            } else {
                Listed::Files(
                    kinds
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(|k| k.trim_start_matches('.').to_string())
                        .collect(),
                )
            })
        } else if o.get("midi_inputs").and_then(truthy) == Some(true) {
            EntryKind::MidiPorts(MidiWay::Inputs)
        } else if let Some(none) = o.get("midi_outputs").and_then(Value::as_str) {
            EntryKind::MidiPorts(MidiWay::Outputs(none.to_string()))
        } else if let Some(sub) = o.get("menu") {
            EntryKind::Submenu(parse(sub))
        } else if let Some(group) = o.get("group").and_then(Value::as_str) {
            EntryKind::Radio {
                group: group.to_string(),
                on: checked.unwrap_or(false),
            }
        } else if let Some(on) = checked {
            EntryKind::Check(on)
        } else {
            EntryKind::Action
        };
        Some(Entry {
            label,
            verb: Some(verb),
            kind,
            enabled: o.get("enabled").and_then(truthy).unwrap_or(true),
            icon: o.get("icon").and_then(icon_of),
            key: None,
            aside: o
                .get("aside")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            short: o
                .get("short")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        })
    }

    fn to_value(&self) -> Value {
        if self.is_separator() {
            return Value::String("-".into());
        }
        let mut o = Map::new();
        o.insert("label".into(), Value::from(self.label.clone()));
        if let Some(verb) = &self.verb {
            o.insert("verb".into(), Value::from(verb.clone()));
        }
        match &self.kind {
            EntryKind::Check(on) => {
                o.insert("checked".into(), Value::from(*on));
            }
            EntryKind::Radio { group, on } => {
                o.insert("group".into(), Value::from(group.clone()));
                o.insert("checked".into(), Value::from(*on));
            }
            EntryKind::Submenu(entries) => {
                o.insert("menu".into(), to_json(entries));
            }
            EntryKind::Recent(Listed::Files(kinds)) => {
                o.insert("recent".into(), Value::from(kinds.clone()));
            }
            EntryKind::Recent(Listed::Projects) => {
                o.insert("recent".into(), Value::from("projects"));
            }
            EntryKind::MidiPorts(MidiWay::Inputs) => {
                o.insert("midi_inputs".into(), Value::from(true));
            }
            EntryKind::MidiPorts(MidiWay::Outputs(none)) => {
                o.insert("midi_outputs".into(), Value::from(none.clone()));
            }
            EntryKind::Action
            | EntryKind::Value { .. }
            | EntryKind::Separator
            | EntryKind::Heading
            | EntryKind::Note
            | EntryKind::RecentFile(_)
            | EntryKind::ClearRecent(_) => {}
        }
        if !self.enabled {
            o.insert("enabled".into(), Value::from(false));
        }
        if let Some(icon) = self.icon {
            o.insert("icon".into(), Value::from(icon.to_string()));
        }
        if let Some(short) = &self.short {
            o.insert("short".into(), Value::from(short.clone()));
        }
        if let Some(aside) = &self.aside {
            o.insert("aside".into(), Value::from(aside.clone()));
        }
        Value::Object(o)
    }
}

/// **The `icon` prop's value**: the name of an icon the host carries (a
/// Lucide name, `"eraser"`, `"chevron-right"`), drawn as its stroked shape,
/// or else the first character of the string, drawn as text is.
pub fn icon_of(v: &Value) -> Option<char> {
    let s = v.as_str()?;
    let mut chars = s.chars();
    let first = chars.next()?;
    if chars.next().is_some()
        && let Some(icon) = clausters_gui_draw::font::outline::icon(s)
    {
        return Some(icon);
    }
    Some(first)
}

/// Reads a menu off the wire: a JSON array of entries, or that array as a
/// string (the scalar carrier a `/gui_set` uses). Anything else is an empty
/// menu, and an entry that cannot be read is dropped rather than failing the
/// list around it.
pub fn parse(v: &Value) -> Vec<Entry> {
    match v {
        Value::Array(items) => items.iter().filter_map(Entry::from_value).collect(),
        Value::String(s) => serde_json::from_str::<Value>(s)
            .ok()
            .filter(Value::is_array)
            .map(|v| parse(&v))
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The menu as the JSON it was read from -- what `/gui_query` answers, so a
/// check a hand flipped reads back as the prop it is.
pub fn to_json(entries: &[Entry]) -> Value {
    Value::Array(entries.iter().map(Entry::to_value).collect())
}

/// The list at `path` inside `entries`: the root for an empty path, else the
/// submenu each index opens in turn.
pub fn list_at<'a>(entries: &'a [Entry], path: &[usize]) -> Option<&'a [Entry]> {
    match path.split_first() {
        None => Some(entries),
        Some((i, tail)) => list_at(entries.get(*i)?.submenu()?, tail),
    }
}

fn list_at_mut<'a>(entries: &'a mut Vec<Entry>, path: &[usize]) -> Option<&'a mut Vec<Entry>> {
    match path.split_first() {
        None => Some(entries),
        Some((i, tail)) => match &mut entries.get_mut(*i)?.kind {
            EntryKind::Submenu(sub) => list_at_mut(sub, tail),
            _ => None,
        },
    }
}

/// **The edit menu of a text field** -- the standard one: Cut, Copy, Paste,
/// Delete, and Select all after a separator. What acts on a selection is
/// disabled without one, and Select all with nothing to select.
pub fn edit_entries(selected: bool, has_text: bool) -> Vec<Entry> {
    let entry = |label: &str, verb: &str, enabled: bool| Entry {
        label: label.to_string(),
        verb: Some(verb.to_string()),
        kind: EntryKind::Action,
        enabled,
        icon: None,
        key: None,
        aside: None,
        short: None,
    };
    vec![
        entry("Cut", "cut", selected),
        entry("Copy", "copy", selected),
        entry("Paste", "paste", true),
        entry("Delete", "delete", selected),
        Entry::separator(),
        entry("Select All", "select_all", has_text),
    ]
}

/// **What a menu over the time range, or over a track, puts after a verb of
/// the clipboard's**: which of the two it acts on, since a key's `delete` with
/// both there is the range's.
pub(crate) const ON_RANGE: &str = ":range";
pub(crate) const ON_TRACK: &str = ":track";

/// **Writes the chord bound to each entry's verb** beside it, at every depth --
/// what a list shows at the right of a row, so a reader finds the key by
/// opening the menu. `chord` answers a verb's chord, or `None` for one no key
/// performs.
pub fn show_keys(entries: &mut [Entry], chord: &dyn Fn(&str) -> Option<String>) {
    for e in entries {
        match &mut e.kind {
            EntryKind::Submenu(sub) => show_keys(sub, chord),
            EntryKind::Separator | EntryKind::Heading | EntryKind::Note => {}
            _ => {
                let bare = |v| {
                    [ON_RANGE, ON_TRACK]
                        .iter()
                        .find_map(|on| str::strip_suffix(v, *on))
                };
                e.key = e.verb.as_deref().and_then(|v| chord(bare(v).unwrap_or(v)));
            }
        }
    }
}

/// **Where the entry reporting `verb` is**, as the path a pick takes, and
/// whether it can be picked -- an entry inside a disabled submenu cannot,
/// whatever it says itself. The first one in reading order, when several
/// report the same verb.
///
/// What a key bound to that verb asks for: the desktop rule, where the
/// accelerator and the entry are one command.
pub fn find_verb(entries: &[Entry], verb: &str) -> Option<(Vec<usize>, bool)> {
    for (i, e) in entries.iter().enumerate() {
        if let Some(sub) = e.submenu() {
            if let Some((mut path, live)) = find_verb(sub, verb) {
                path.insert(0, i);
                return Some((path, live && e.enabled));
            }
        } else if e.verb.as_deref() == Some(verb) && !e.is_separator() {
            return Some((vec![i], e.enabled));
        }
    }
    None
}

/// **What a pick was**: the verb to report, and the state that goes with it
/// when the entry holds one.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub verb: String,
    /// The new state of a check, `true` for the chosen one of a group, `None`
    /// for an action.
    pub state: Option<bool>,
}

/// **The MIDI ports as a menu lists them**: the row that names none, then
/// each of `ports`, with `chosen` in force (`""` is the first row, and none is
/// none in particular). One chosen that is not connected is still listed, and
/// said. Where there are no `ports` to name, why is said too.
pub(crate) fn midi_ports(
    verb: &str,
    way: &MidiWay,
    ports: Result<&[String], NoPorts>,
    chosen: Option<&str>,
) -> Vec<Entry> {
    let none = match way {
        MidiWay::Inputs => "All Inputs",
        MidiWay::Outputs(none) => none,
    };
    let entry = |label: &str, value: &str| Entry {
        kind: EntryKind::Value {
            value: value.to_string(),
            on: chosen == Some(value),
        },
        ..Entry::action(label, verb)
    };
    let there = ports.unwrap_or_default();
    let gone = chosen.filter(|name| !name.is_empty() && !there.iter().any(|held| held == name));
    let mut out = vec![entry(none, "")];
    if !there.is_empty() || gone.is_some() || ports.is_err() {
        out.push(Entry::separator());
    }
    if let Err(why) = ports {
        out.push(Entry::note(why.said(), ""));
    }
    out.extend(there.iter().map(|name| entry(name, name)));
    out.extend(gone.map(|name| Entry {
        aside: Some("not connected".into()),
        ..entry(name, name)
    }));
    out
}

/// Picks the entry at `path` (the indices from the root down to it), **writing
/// the state it holds**: a check flips, and the chosen one of a group turns on
/// while the rest of its group in the same list turn off.
///
/// The state is a prop, so it is written where the prop lives -- the drawn menu
/// then shows what was picked without waiting for whoever owns the window to
/// send it back, exactly as a toggle shows its own flip.
pub fn pick(entries: &mut Vec<Entry>, path: &[usize]) -> Option<Pick> {
    let (&last, parents) = path.split_last()?;
    let list = list_at_mut(entries, parents)?;
    let entry = list.get(last)?;
    if !entry.pickable() {
        return None;
    }
    let verb = entry.verb.clone()?;
    let state = match entry.kind.clone() {
        EntryKind::Action
        | EntryKind::Value { .. }
        | EntryKind::RecentFile(_)
        | EntryKind::ClearRecent(_) => None,
        EntryKind::Check(on) => {
            list[last].kind = EntryKind::Check(!on);
            Some(!on)
        }
        EntryKind::Radio { group, .. } => {
            for (i, other) in list.iter_mut().enumerate() {
                if let EntryKind::Radio { group: g, on } = &mut other.kind
                    && *g == group
                {
                    *on = i == last;
                }
            }
            Some(true)
        }
        EntryKind::Separator
        | EntryKind::Heading
        | EntryKind::Note
        | EntryKind::Submenu(_)
        | EntryKind::MidiPorts(_)
        | EntryKind::Recent(_) => {
            return None;
        }
    };
    Some(Pick { verb, state })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **An icon is named or written**: a name the host carries is its
    /// stroked shape, a single character is itself, and a string that names
    /// nothing is its first character, as it always was.
    /// **The MIDI inputs of a menu**: every one, each connected, and the one
    /// chosen though it is not there, in force and said.
    #[test]
    fn the_midi_inputs_are_listed_with_the_one_chosen() {
        let inputs = ["Keys".to_string(), "Pads".to_string()];
        let on = |chosen: Option<&str>| -> Vec<String> {
            (midi_ports("midi_input", &MidiWay::Inputs, Ok(&inputs), chosen).iter())
                .filter(|entry| entry.marked())
                .map(|entry| entry.label.clone())
                .collect()
        };
        assert_eq!(on(Some("")), ["All Inputs"]);
        assert_eq!(on(Some("Pads")), ["Pads"]);
        assert_eq!(on(None), [""; 0], "the tracks held differ");
        let gone = midi_ports("midi_input", &MidiWay::Inputs, Ok(&inputs), Some("Old"));
        let last = gone.last().unwrap();
        assert!(last.marked() && last.label == "Old");
        assert_eq!(last.aside.as_deref(), Some("not connected"));
        // the outputs' first row is what is used in place of one, and where
        // no port is open yet the list says so
        let none = MidiWay::Outputs("The Instrument".into());
        let closed = midi_ports("midi_output", &none, Err(NoPorts::Refused), Some(""));
        assert!(closed[0].marked() && closed[0].label == "The Instrument");
        let last = closed.last().unwrap();
        assert!(!last.pickable() && last.label == NoPorts::Refused.said());
    }

    #[test]
    fn an_icon_is_a_carried_name_or_a_character() {
        use clausters_gui_draw::font::outline;
        let of = |s: &str| icon_of(&Value::from(s));
        // a build that tessellates no outlines carries no icons, and the
        // name is then its first character
        assert_eq!(of("eraser"), outline::icon("eraser").or(Some('e')));
        #[cfg(feature = "notation")]
        assert!(of("eraser").is_some_and(outline::has));
        assert_eq!(of("x"), Some('x'));
        assert_eq!(of("close"), outline::icon("x").or(Some('c')));
        assert_eq!(of("\u{25B6}"), Some('\u{25B6}'));
        assert_eq!(of("hello"), Some('h'));
        assert_eq!(of(""), None);
    }
    use serde_json::json;

    /// A verb is found at any depth, and a disabled list makes everything in
    /// it unpickable.
    #[test]
    fn a_verb_is_found_where_a_pick_would_reach_it() {
        let menu = parse(&json!([
            {"label": "File", "menu": [{"label": "Save", "verb": "save"}]},
            {"label": "Old", "enabled": false, "menu": [{"label": "Undo", "verb": "undo"}]},
        ]));
        assert_eq!(find_verb(&menu, "save"), Some((vec![0, 0], true)));
        assert_eq!(find_verb(&menu, "undo"), Some((vec![1, 0], false)));
        assert_eq!(find_verb(&menu, "redo"), None);
    }

    fn file_menu() -> Vec<Entry> {
        parse(&json!([
            {"label": "Open", "verb": "open"},
            "-",
            {"label": "Loop", "verb": "loop", "checked": false},
            {"label": "Mode", "menu": [
                {"label": "Draw", "verb": "draw", "group": "mode", "checked": true},
                {"label": "Select", "verb": "select", "group": "mode"},
            ]},
            {"label": "Export", "enabled": false},
        ]))
    }

    #[test]
    fn the_wire_reads_into_the_five_kinds() {
        let m = file_menu();
        assert_eq!(m.len(), 5);
        assert_eq!(m[0].kind, EntryKind::Action);
        assert!(m[1].is_separator());
        assert_eq!(m[2].kind, EntryKind::Check(false));
        assert_eq!(m[3].submenu().map(<[Entry]>::len), Some(2));
        assert!(!m[4].enabled);
        assert_eq!(
            m[4].verb.as_deref(),
            Some("Export"),
            "the label is the verb"
        );
    }

    #[test]
    fn a_menu_rides_the_scalar_wire_as_its_json_string() {
        let m = parse(&json!(r#"[{"label":"Save","verb":"save"},"-","Quit"]"#));
        assert_eq!(m.len(), 3);
        assert_eq!(m[2].verb.as_deref(), Some("Quit"));
        assert!(parse(&json!("not json")).is_empty());
        assert!(parse(&json!(3)).is_empty());
    }

    #[test]
    fn a_pick_reports_the_verb_and_writes_the_state() {
        let mut m = file_menu();
        assert_eq!(
            pick(&mut m, &[0]),
            Some(Pick {
                verb: "open".into(),
                state: None
            })
        );
        assert_eq!(pick(&mut m, &[2]).unwrap().state, Some(true));
        assert_eq!(m[2].kind, EntryKind::Check(true), "the check flipped");
        assert_eq!(pick(&mut m, &[2]).unwrap().state, Some(false));
    }

    #[test]
    fn one_of_several_turns_the_rest_of_its_group_off() {
        let mut m = file_menu();
        let picked = pick(&mut m, &[3, 1]).unwrap();
        assert_eq!(picked.verb, "select");
        let sub = m[3].submenu().unwrap();
        assert!(!sub[0].marked());
        assert!(sub[1].marked());
    }

    #[test]
    fn a_separator_a_submenu_and_a_disabled_entry_are_not_picked() {
        let mut m = file_menu();
        assert_eq!(pick(&mut m, &[1]), None);
        assert_eq!(pick(&mut m, &[3]), None);
        assert_eq!(pick(&mut m, &[4]), None);
        assert_eq!(pick(&mut m, &[9]), None);
    }

    #[test]
    fn a_menu_reads_back_as_the_json_it_was() {
        let m = file_menu();
        assert_eq!(parse(&to_json(&m)), m);
    }
}
