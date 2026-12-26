//! **The themes a reader keeps**, listed beside the two looks: which there
//! are, which one is in force in every window and which in one application's
//! alone.
//!
//! A theme is a file (`clausters_core::formats::theme`) in the `themes` folder
//! of the reader's configuration, or of a page's storage ([`Shelf`]). The
//! folder is read as the host starts and again as a menu that lists the looks
//! opens, so a file put there is in the next list.
//!
//! **One theme is in force at a time**, whole: another goes in its place and
//! nothing of the first stays. Each application may have one of its own over
//! it, and what the configuration and a script lay role by role goes over
//! both ([`super::style`]). Two verbs put one in force, in every window alike
//! as the look's do: `theme_use:<name>` for every window and
//! `theme_here:<name>` for the application of the window it is performed in, no
//! name leaving none. What they choose is the reader's, and kept. A script's
//! ([`super::GUI_STYLE`]) goes in the same place and is not kept: giving it up
//! goes back to the reader's.
//!
//! **A theme that names a look is drawn in it**: chosen, it chooses its look
//! too, and a look chosen after it goes under it as under any table. One that
//! names none holds in both, with what differs in its `dark` and `light`
//! tables.

use std::collections::{BTreeMap, BTreeSet};

#[cfg(not(target_arch = "wasm32"))]
use clausters_core::formats::theme::SUFFIX;
use clausters_core::formats::theme::{Theme, of_files};
use serde::{Deserialize, Serialize};

use super::diag;
use super::look::CHOICES;
use super::menu::{Entry, EntryKind};

/// The verb that puts a theme in force in every window, before its name.
pub const USE: &str = "theme_use:";

/// The verb that puts one in force in one application, before its name.
pub const HERE: &str = "theme_here:";

/// **Where the themes are kept**: each file's name and text, as far as they
/// can be read at once.
pub trait Shelf: Send {
    fn read(&self) -> Vec<(String, String)>;
}

/// The themes of a folder on the disk.
#[cfg(not(target_arch = "wasm32"))]
pub struct Folder(pub std::path::PathBuf);

#[cfg(not(target_arch = "wasm32"))]
impl Shelf for Folder {
    fn read(&self) -> Vec<(String, String)> {
        let Ok(listing) = std::fs::read_dir(&self.0) else {
            return Vec::new();
        };
        listing
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let text = name.ends_with(SUFFIX).then(|| entry.path())?;
                Some((name, std::fs::read_to_string(text).ok()?))
            })
            .collect()
    }
}

/// The names of the themes a reader chose.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chosen {
    /// The one in every window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all: Option<String>,
    /// Each application's own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub own: BTreeMap<String, String>,
}

impl Chosen {
    /// The one chosen for `scope`, or for every window.
    pub fn of(&self, scope: Option<&str>) -> Option<&str> {
        match scope {
            None => self.all.as_deref(),
            Some(scope) => self.own.get(scope).map(String::as_str),
        }
    }

    /// Chooses `name` for `scope`, or for every window.
    pub fn choose(&mut self, scope: Option<&str>, name: Option<&str>) {
        let name = name.map(str::to_string);
        match (scope, name) {
            (None, name) => self.all = name,
            (Some(scope), Some(name)) => drop(self.own.insert(scope.to_string(), name)),
            (Some(scope), None) => drop(self.own.remove(scope)),
        }
    }
}

/// **The host's themes**: see the module.
#[derive(Default)]
pub struct Themes {
    shelf: Option<Box<dyn Shelf>>,
    list: Vec<Theme>,
    /// What of the folder could not be read, told once.
    told: Vec<String>,
    /// What the reader chose, as it is kept.
    pub chosen: Chosen,
    /// The theme this run was started with, over the one chosen for every
    /// window until another is.
    pub launched: Option<Theme>,
    /// The name of the theme in force by scope, for one that has a name.
    pub laid: BTreeMap<Option<String>, String>,
    /// The scopes whose theme in force a script laid, which what the reader
    /// chose before does not replace as it is read.
    pub scripted: BTreeSet<Option<String>>,
}

impl std::fmt::Debug for Themes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Themes")
            .field("chosen", &self.chosen)
            .field("laid", &self.laid)
            .finish()
    }
}

impl Themes {
    /// Lists what `shelf` keeps from now on.
    pub fn keep(&mut self, shelf: Box<dyn Shelf>) {
        self.shelf = Some(shelf);
        self.read();
    }

    /// The folder read again.
    pub fn read(&mut self) {
        let Some(shelf) = &self.shelf else { return };
        let (list, told) = of_files(shelf.read());
        self.list = list;
        if told != self.told {
            for why in &told {
                diag::warn!("themes: {why}");
            }
            self.told = told;
        }
    }

    /// The names there are, in order.
    pub fn names(&self) -> Vec<&str> {
        self.list.iter().filter_map(|t| t.name.as_deref()).collect()
    }

    /// The theme called `name`.
    pub fn named(&self, name: &str) -> Option<&Theme> {
        self.list.iter().find(|t| t.name.as_deref() == Some(name))
    }

    /// The reader's theme for `scope`, or for every window.
    pub fn reader_s(&self, scope: Option<&str>) -> Option<&Theme> {
        let launched = self.launched.as_ref().filter(|_| scope.is_none());
        launched.or_else(|| self.named(self.chosen.of(scope)?))
    }
}

/// **The theme verb `verb` names**: whether for one application, and the
/// name, none for the verb with no name after it.
pub fn chosen(verb: &str) -> Option<(bool, Option<&str>)> {
    let (here, name) = match verb.strip_prefix(USE) {
        Some(name) => (false, name),
        None => (true, verb.strip_prefix(HERE)?),
    };
    Some((here, Some(name).filter(|name| !name.is_empty())))
}

/// **The themes, after the looks of a menu's list**: every one there is, the
/// one in force on, and the same for the application of the window `scope`
/// names, in a list that says it is its own. Written by the host as a list
/// opens, as the look in force is; a host with no themes adds nothing.
pub fn fill(entries: &mut Vec<Entry>, themes: &Themes, scope: Option<&str>) {
    for entry in entries.iter_mut() {
        if let EntryKind::Submenu(sub) = &mut entry.kind {
            fill(sub, themes, scope);
        }
    }
    let looks = |e: &Entry| {
        e.verb
            .as_deref()
            .is_some_and(|v| CHOICES.iter().any(|(choice, _)| *choice == v))
    };
    let names = themes.names();
    let Some(last) = entries.iter().rposition(looks) else {
        return;
    };
    if names.is_empty() {
        return;
    }
    let list = |verb: &str, none: &str, of: Option<&str>| {
        let laid = themes.laid.get(&of.map(str::to_string));
        let row = |label: &str, name: &str, on: bool| {
            let mut entry = Entry::action(label, &format!("{verb}{name}"));
            entry.kind = EntryKind::Radio {
                group: verb.into(),
                on,
            };
            entry
        };
        std::iter::once(row(none, "", laid.is_none()))
            .chain(
                names
                    .iter()
                    .map(|name| row(name, name, laid.is_some_and(|laid| laid == name))),
            )
            .collect::<Vec<_>>()
    };
    let mut added = vec![Entry::separator()];
    added.extend(list(USE, "No Theme", None));
    if scope.is_some() {
        added.push(Entry::separator());
        added.push(Entry::opens(
            "This Application Only",
            list(HERE, "As Every Window", scope),
        ));
    }
    entries.splice(last + 1..last + 1, added);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Files(Vec<(&'static str, &'static str)>);
    impl Shelf for Files {
        fn read(&self) -> Vec<(String, String)> {
            let own = |(f, t): &(&str, &str)| (f.to_string(), t.to_string());
            self.0.iter().map(own).collect()
        }
    }

    fn look() -> Vec<Entry> {
        vec![
            Entry::action("Light", "theme_light"),
            Entry::action("Dark", "theme_dark"),
            Entry::action("System", "theme_system"),
        ]
    }

    #[test]
    fn a_verb_names_its_theme() {
        assert_eq!(chosen("theme_use:Harbor"), Some((false, Some("Harbor"))));
        assert_eq!(chosen("theme_here:"), Some((true, None)));
        assert_eq!(chosen("theme_dark"), None);
    }

    /// The themes go after the looks, the one in force on, and an
    /// application's in a list of its own.
    #[test]
    fn a_menu_lists_the_themes_after_the_looks() {
        let mut themes = Themes::default();
        let mut none = look();
        fill(&mut none, &themes, Some("audio"));
        assert_eq!(none, look(), "nothing to list");

        themes.keep(Box::new(Files(vec![
            ("tide.toml", ""),
            ("harbor.toml", "name = \"Harbor\""),
        ])));
        themes.laid.insert(Some("audio".into()), "tide".into());
        let mut menu = vec![Entry::opens("Theme", look())];
        fill(&mut menu, &themes, Some("audio"));
        let EntryKind::Submenu(list) = &menu[0].kind else {
            panic!("{menu:?}")
        };
        let on = |list: &[Entry]| -> Vec<String> {
            let on = |e: &&Entry| matches!(e.kind, EntryKind::Radio { on: true, .. });
            list.iter().filter(on).map(|e| e.label.clone()).collect()
        };
        let labels: Vec<_> = list.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels[4..7], ["No Theme", "Harbor", "tide"]);
        assert_eq!(on(list), ["No Theme"]);
        let EntryKind::Submenu(own) = &list.last().unwrap().kind else {
            panic!("{list:?}")
        };
        assert_eq!(on(own), ["tide"]);
        assert_eq!(own[1].verb.as_deref(), Some("theme_here:Harbor"));

        let mut plain = look();
        fill(&mut plain, &themes, None);
        assert_eq!(plain.len(), 7, "a window of no application has no own list");
    }
}
