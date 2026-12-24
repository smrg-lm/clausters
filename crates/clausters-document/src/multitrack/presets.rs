//! **An effect's presets, kept by name**: what an effect is set to, without
//! which effect it was, in the data folder beside the defs.
//!
//! A preset is of a def and of nothing else, so its record is
//! `presets/<def>/<name>.json` under the data folder, over the same folders
//! as the def store ([`Layers`]): a project's preset hides the user's of the
//! same name, and the folder written is the project's when there is one. A def
//! freed leaves its presets where they are, since a hand made them.
//!
//! It states a value for **every control** of its def, the ones left at the
//! default among them, so it sounds the same over an effect set to anything
//! and when the def's defaults change later. A control its def has not any
//! more is a value nobody reads.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use clausters_core::platform::files;
use clausters_core::platform::records::{self, Layers};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{Effect, Extra};

/// The folder the presets are in, under a data folder.
const PRESETS: &str = "presets";

/// **What an effect is set to, by name.**
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    /// The def it is of.
    pub def: String,
    /// What a hand calls it, one of its def's.
    pub name: String,
    /// The value of each control, by the control's name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, f64>,
    /// A plugin's own state, as [`Effect::state`] holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<Value>,
    /// Fields a newer writer wrote. See [`Extra`].
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Extra,
}

impl Preset {
    /// **What `effect` is set to, called `name`**: over the `defaults` of
    /// its def's controls, the values it sets, and its plugin's state.
    pub fn of(
        name: impl Into<String>,
        effect: &Effect,
        defaults: impl IntoIterator<Item = (String, f64)>,
    ) -> Preset {
        let mut values: BTreeMap<String, f64> = defaults.into_iter().collect();
        values.extend(effect.values.clone());
        Preset {
            def: effect.def.clone(),
            name: name.into(),
            values,
            state: effect.state.clone(),
            extra: Extra::new(),
        }
    }

    /// **`effect` set to it**: its values and its plugin's state, whole.
    pub fn onto(&self, effect: &mut Effect) {
        effect.values.clone_from(&self.values);
        effect.state.clone_from(&self.state);
    }
}

/// The presets of each def, by the def's name.
pub type ByDef = BTreeMap<String, Vec<Preset>>;

/// **The presets kept on disk**, or in a page's own storage, over the data
/// folders a def store is over.
#[derive(Debug, Clone)]
pub struct Presets(Layers);

impl Presets {
    /// Those of `folders`, the first one written; `None` with no folder.
    pub fn over(folders: &[PathBuf]) -> Option<Presets> {
        Layers::new(folders).map(Presets)
    }

    /// **Every preset, by its def**, each def's by name, any case. A record
    /// nobody can read is none.
    pub fn all(&self) -> ByDef {
        let mut folders: Vec<String> = self
            .0
            .folders()
            .iter()
            .flat_map(|folder| files::read_dir(folder.join(PRESETS)).unwrap_or_default())
            .filter(|entry| entry.is_dir)
            .map(|entry| format!("{PRESETS}/{}", entry.name))
            .collect();
        folders.sort();
        folders.dedup();
        let mut all = ByDef::new();
        for folder in &folders {
            for (_, bytes) in self.0.read(folder, &[folder]) {
                if let Ok(preset) = serde_json::from_slice::<Preset>(&bytes) {
                    all.entry(preset.def.clone()).or_default().push(preset);
                }
            }
        }
        for presets in all.values_mut() {
            presets.sort_by_key(|preset| (preset.name.to_lowercase(), preset.name.clone()));
        }
        all
    }

    /// **`preset` kept**, in place of the one of its name and its def.
    pub fn keep(&self, preset: &Preset) -> io::Result<()> {
        if preset.name.trim().is_empty() {
            let why = "a preset is kept by its name, and this one has none";
            return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
        }
        let record = serde_json::to_vec_pretty(preset)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let path = self
            .0
            .written()
            .join(PRESETS)
            .join(records::sanitize_name(&preset.def))
            .join(records::file_name(&preset.name));
        records::atomic_write(&path, &record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A preset states every control, and is kept for its def alone**: read
    /// back by name, written over the one of its name, and a project's over
    /// the user's.
    #[test]
    fn a_preset_is_kept_by_its_name_for_its_def() {
        let dir = std::env::temp_dir().join(format!("clausters-presets-{}", std::process::id()));
        let (project, user) = (dir.join("project"), dir.join("user"));
        let mut effect = Effect::new(3, "param/eq");
        effect.values.insert("gain".into(), -6.0);
        effect.state = Some(serde_json::json!([1, 2]));
        let defaults = || [("gain".to_string(), 0.0), ("freq".to_string(), 440.0)];
        let dark = Preset::of("Dark / 2", &effect, defaults());
        assert_eq!(dark.values["freq"], 440.0, "a default is stated too");

        let mine = Presets::over(std::slice::from_ref(&user)).unwrap();
        assert!(mine.all().is_empty());
        mine.keep(&dark).unwrap();
        mine.keep(&Preset::of("air", &effect, [])).unwrap();
        let names = |presets: &Presets, def: &str| -> Vec<String> {
            let of_def = presets.all().remove(def).unwrap_or_default();
            of_def.into_iter().map(|p| p.name).collect()
        };
        assert_eq!(names(&mine, "param/eq"), ["air", "Dark / 2"]);
        assert!(names(&mine, "other").is_empty(), "each def has its own");

        let both = Presets::over(&[project, user]).unwrap();
        effect.values.insert("gain".into(), -12.0);
        both.keep(&Preset::of("Dark / 2", &effect, [])).unwrap();
        assert_eq!(names(&both, "param/eq"), ["air", "Dark / 2"]);
        assert_eq!(both.all()["param/eq"][1].values["gain"], -12.0);
        assert_eq!(mine.all()["param/eq"][1], dark, "the user's stays");
        assert!(both.keep(&Preset::of(" ", &effect, [])).is_err());

        let mut other = Effect::new(9, "param/eq");
        dark.onto(&mut other);
        assert_eq!((other.id, other.values["gain"]), (9, -6.0));
        assert_eq!(other.state, Some(serde_json::json!([1, 2])));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
