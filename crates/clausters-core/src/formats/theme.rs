//! **A theme's file**: a look as one file, which a reader keeps, chooses from a
//! menu or hands to another, and a script reads as it reads its own tables.
//!
//! ```toml
//! name = "Harbor"          # what a menu calls it; the file's own name without it
//! look = "dark"            # the look it is built on
//!
//! [theme]                  # colors, in either look
//! accent = "#4cc7f2"
//! [theme.multitrack]       # ...one application's
//! lane = "#102a43"
//!
//! [metrics]                # sizes, by the same rules
//! scale = 0.95
//!
//! [dark]                   # colors in one look alone, an application's
//! playhead = "#ffd166"     # as [dark.multitrack]
//! [light]
//! playhead = "#b45309"
//! ```
//!
//! **A flat file of colors reads too**: a color at the top is one of `[theme]`,
//! and a table by any other name an application's.
//!
//! What a role is, and which names are roles, is the GUI host's: here a color
//! is text and a size a number, and nothing checks that a role exists. The
//! host lays what a file says as it lays any table ([`Theme::tables`]) and
//! says what it could not read.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::config::{Number, Scoped};

/// The folder of a reader's themes, beside the configuration.
pub const FOLDER: &str = "themes";

/// What the name of a theme's file ends with.
pub const SUFFIX: &str = ".toml";

/// A table of roles, an application's in a table under its name.
pub type Table<V> = BTreeMap<String, Scoped<V>>;

/// The two looks a theme may differ by.
const LOOKS: [&str; 2] = ["dark", "light"];

/// A theme's file: see the module.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Theme {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub theme: Table<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub metrics: Table<Number>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub dark: Table<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub light: Table<String>,
    /// What stands at the top of a flat file, until [`Theme::parse`] puts it
    /// among the colors.
    #[serde(flatten, skip_serializing)]
    flat: Table<String>,
}

impl Theme {
    /// **The theme a file's text says**, or why it says none.
    pub fn parse(text: &str) -> Result<Theme, String> {
        let theme: Theme = toml::from_str(text).map_err(|e| e.to_string())?;
        theme.settled()
    }

    /// The theme a JSON object says, of the same shape as the file.
    pub fn from_json(value: &Value) -> Result<Theme, String> {
        let theme: Theme = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        theme.settled()
    }

    /// This theme with a flat file's entries among its colors, and its look
    /// one there is.
    fn settled(mut self) -> Result<Theme, String> {
        for (name, entry) in std::mem::take(&mut self.flat) {
            self.theme.entry(name).or_insert(entry);
        }
        match self.look.as_deref() {
            Some(look) if !LOOKS.contains(&look) => {
                Err(format!("look is \"dark\" or \"light\", not {look:?}"))
            }
            _ => Ok(self),
        }
    }

    /// **The text of its file.**
    pub fn text(&self) -> Result<String, String> {
        toml::to_string_pretty(self).map_err(|e| e.to_string())
    }

    /// The theme as a JSON object, of the same shape as the file.
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| json!({}))
    }

    /// **The two tables the GUI host takes** (`/gui_theme`, `/gui_metrics`):
    /// the colors, with the look and what differs by look under `dark` and
    /// `light`, and the sizes.
    ///
    /// With a `scope`, the theme laid on that application alone: its own
    /// colors and sizes as that application's, under what the theme already
    /// says of it.
    pub fn tables(&self, scope: Option<&str>) -> (Map<String, Value>, Map<String, Value>) {
        let mut colors = laid(&self.theme, scope);
        if let Some(look) = &self.look {
            match scope {
                Some(scope) => put(&mut colors, scope, "look", json!(look)),
                None => drop(colors.insert("look".into(), json!(look))),
            }
        }
        for (look, table) in LOOKS.into_iter().zip([&self.dark, &self.light]) {
            let table = laid(table, scope);
            if !table.is_empty() {
                colors.insert(look.into(), Value::Object(table));
            }
        }
        (colors, laid(&self.metrics, scope))
    }
}

/// `table` as the host takes it, or all of it as `scope`'s.
fn laid<V: Serialize>(table: &Table<V>, scope: Option<&str>) -> Map<String, Value> {
    let mut whole = match serde_json::to_value(table) {
        Ok(Value::Object(whole)) => whole,
        _ => Map::new(),
    };
    let Some(scope) = scope else {
        return whole;
    };
    let own = whole.remove(scope);
    whole.retain(|_, entry| !entry.is_object());
    if let Some(Value::Object(own)) = own {
        whole.extend(own);
    }
    match whole.is_empty() {
        true => Map::new(),
        false => Map::from_iter([(scope.to_string(), Value::Object(whole))]),
    }
}

/// `value` as `role` of `scope`'s table in `table`.
fn put(table: &mut Map<String, Value>, scope: &str, role: &str, value: Value) {
    let entry = table.entry(scope).or_insert_with(|| json!({}));
    if let Value::Object(own) = entry {
        own.insert(role.into(), value);
    }
}

/// **A theme read or written by one JSON request**, as both clients ask
/// it: `{"parse": text}` answers the theme and `{"text": theme}` its file's
/// text as `{"text": ...}`; `{"error": why}` for one that cannot be.
pub fn answer(request: &Value) -> Value {
    let asked = || -> Result<Value, String> {
        if let Some(text) = request.get("parse").and_then(Value::as_str) {
            return Ok(Theme::parse(text)?.to_json());
        }
        if let Some(theme) = request.get("text") {
            return Ok(json!({"text": Theme::from_json(theme)?.text()?}));
        }
        Err("ask for parse or text".into())
    };
    asked().unwrap_or_else(|why| json!({ "error": why }))
}

/// **The folder a reader's themes are kept in**: `themes`, beside the
/// configuration file.
#[cfg(not(target_arch = "wasm32"))]
pub fn folder() -> Option<std::path::PathBuf> {
    Some(super::config::user_config_path()?.parent()?.join(FOLDER))
}

/// **The themes of a folder's files**, each by its file's name and text:
/// named after the file where the text gives no name, in the order of their
/// names. What cannot be read is answered beside them, with why.
pub fn of_files(files: impl IntoIterator<Item = (String, String)>) -> (Vec<Theme>, Vec<String>) {
    let (mut themes, mut problems) = (Vec::new(), Vec::new());
    for (file, text) in files {
        let Some(stem) = file.strip_suffix(SUFFIX) else {
            continue;
        };
        match Theme::parse(&text) {
            Ok(mut theme) => {
                theme.name.get_or_insert_with(|| stem.to_string());
                themes.push(theme);
            }
            Err(why) => problems.push(format!("{file}: {why}")),
        }
    }
    themes.sort_by(|a, b| a.name.cmp(&b.name));
    (themes, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HARBOR: &str = r##"
name = "Harbor"
look = "dark"

[theme]
accent = "#4cc7f2"
[theme.multitrack]
lane = "#102a43"

[metrics]
scale = 0.95
[metrics.editor]
pad = 4

[dark.multitrack]
grid = "#203040"
[light]
playhead = "#b45309"
"##;

    /// The file reads into the host's two tables, and its own text reads back
    /// as the same theme.
    #[test]
    fn a_theme_reads_and_writes_its_file() {
        let theme = Theme::parse(HARBOR).unwrap();
        assert_eq!(theme.name.as_deref(), Some("Harbor"));
        let (colors, sizes) = theme.tables(None);
        assert_eq!(
            Value::Object(colors),
            json!({"look": "dark", "accent": "#4cc7f2",
                "multitrack": {"lane": "#102a43"},
                "dark": {"multitrack": {"grid": "#203040"}},
                "light": {"playhead": "#b45309"}})
        );
        assert_eq!(
            Value::Object(sizes),
            json!({"scale": 0.95, "editor": {"pad": 4}})
        );
        assert_eq!(Theme::parse(&theme.text().unwrap()).unwrap(), theme);
        assert_eq!(Theme::from_json(&theme.to_json()).unwrap(), theme);
    }

    /// Laid on one application, a theme's own colors are that application's,
    /// what it said of it over them, and nothing of another's.
    #[test]
    fn a_theme_is_laid_on_one_application() {
        let theme = Theme::parse(HARBOR).unwrap();
        let (colors, sizes) = theme.tables(Some("multitrack"));
        assert_eq!(
            Value::Object(colors),
            json!({"multitrack": {"accent": "#4cc7f2", "lane": "#102a43", "look": "dark"},
                "dark": {"multitrack": {"grid": "#203040"}},
                "light": {"multitrack": {"playhead": "#b45309"}}})
        );
        assert_eq!(Value::Object(sizes), json!({"multitrack": {"scale": 0.95}}));
    }

    /// A flat file of colors, with an application's in a table of its own.
    #[test]
    fn a_flat_file_of_colors_is_a_theme() {
        let theme = Theme::parse("accent = \"#ff0000\"\n[editor]\nlook = \"light\"\n").unwrap();
        let (colors, sizes) = theme.tables(None);
        assert_eq!(
            Value::Object(colors),
            json!({"accent": "#ff0000", "editor": {"look": "light"}})
        );
        assert!(sizes.is_empty());
    }

    #[test]
    fn a_file_that_is_no_theme_says_why() {
        assert!(
            Theme::parse("look = \"dusk\"")
                .unwrap_err()
                .contains("dusk")
        );
        assert!(Theme::parse("[theme]\naccent = 3").is_err());
        assert!(answer(&json!({"parse": "= "}))["error"].is_string());
        assert_eq!(
            answer(&json!({"parse": "accent = \"#fff000\""})),
            json!({"theme": {"accent": "#fff000"}})
        );
    }

    /// A folder's themes are named by their files where they name none.
    #[test]
    fn a_folder_s_themes_are_in_the_order_of_their_names() {
        let files = [
            ("tide.toml", "accent = \"#0000ff\""),
            ("b.toml", "name = \"Ember\""),
            ("broken.toml", "accent ="),
            ("notes.txt", "none"),
        ]
        .map(|(f, t)| (f.to_string(), t.to_string()));
        let (themes, problems) = of_files(files);
        let names: Vec<_> = themes.iter().filter_map(|t| t.name.as_deref()).collect();
        assert_eq!(names, ["Ember", "tide"]);
        assert_eq!(problems.len(), 1, "{problems:?}");
    }
}
