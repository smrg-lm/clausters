//! **The preferences and what the editor remembers between runs**: the
//! size of the text, the indentation, the post window's scroll,
//! how a block is evaluated, the files left open, the
//! dock's arrangement, the window's size and place, and the code's font --
//! `settings.json`, kept by [`store`](crate::store).

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DEFAULT_SIZE: f32 = 14.0;
/// The smallest size is the smallest the elements draw text at: a
/// `text_size` of 1 is 9.6 pixels of the code's face (see `text_size`).
pub const MIN_SIZE: f32 = 10.0;
pub const MAX_SIZE: f32 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// **The look, as the editor kept it before the host kept it**
    /// (`clausters_gui::host::look`): read, handed to the host once and
    /// never written again.
    #[serde(skip_serializing)]
    pub theme: Option<ThemePref>,
    /// The text's size, in pixels of the code's face.
    pub size: f32,
    /// The post window follows each new output.
    pub autoscroll: bool,
    /// Ctrl+Enter takes the contiguous lines around the caret as one block,
    /// rather than the one top-level statement.
    pub eval_paragraph: bool,
    /// One indentation level: `"tab"`, `"2"` or `"4"`.
    pub indent: String,
    /// **The files last opened or saved**, most recent first, as the
    /// editor kept them before the list was the host's
    /// (`clausters_gui::host::recent`): read, handed to the host once and
    /// never written again.
    #[serde(skip_serializing)]
    pub recent: Vec<String>,
    /// At start, the files and the project open when the editor was closed
    /// open again.
    pub reopen_files: bool,
    /// **What the editor was left as outside any project**: its files, the
    /// one on screen and the dock. In a project it is the project's, kept by
    /// the host among the user's data ([`Workspace`]).
    #[serde(flatten)]
    pub workspace: Workspace,
    /// The project the editor was in, opened again as the files are.
    pub project: Option<String>,
    /// The window's size, in logical pixels.
    pub window: Option<(u32, u32)>,
    /// Where the window was on the screen, its outer corner in the screen's
    /// pixels, on a desktop that says it.
    pub position: Option<(i32, i32)>,
    /// The family code is written in, `None` for the one the host carries.
    pub font: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: None,
            size: DEFAULT_SIZE,
            autoscroll: true,
            eval_paragraph: false,
            indent: "4".into(),
            recent: Vec::new(),
            reopen_files: false,
            workspace: Workspace::default(),
            project: None,
            window: None,
            position: None,
            font: None,
        }
    }
}

/// **What the editor was left as over a project, or over none**: the files
/// open, the one on screen and the dock's arrangement. Outside a project it
/// is in the settings; in one it is the editor's entry of the project
/// (`/gui_keep`, under [`WORKSPACE_KEY`]), so each project opens as it was
/// left and none of it is written in the project's folder.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    /// The files open, in tab order, kept whether or not `reopen_files` is
    /// on so that turning it on finds them.
    pub open_files: Vec<String>,
    /// The one on screen.
    pub active_file: Option<String>,
    /// The dock's arrangement as it answered it, by the panels' roles.
    pub layout: Option<Value>,
}

/// The key the editor keeps its entry of a project under.
pub const WORKSPACE_KEY: &str = "clausters-editor";

const NAME: &str = "settings.json";

impl Settings {
    /// **The project to open again at start**, when the preference says so.
    #[must_use]
    pub fn last_project(&self) -> Option<&str> {
        self.project.as_deref().filter(|_| self.reopen_files)
    }

    pub fn load() -> Self {
        let mut s: Settings = crate::store::kept_parsed(NAME).unwrap_or_default();
        s.size = s.size.clamp(MIN_SIZE, MAX_SIZE);
        if !["tab", "2", "4"].contains(&s.indent.as_str()) {
            s.indent = "4".into();
        }
        s.recent.retain(|p| !p.is_empty());
        s
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self)
            && let Err(e) = crate::store::write(NAME, &json)
        {
            tracing::warn!("the preferences are not kept: {e}");
        }
    }

    /// The code element's `indent`: a number of spaces or `"tab"`.
    pub fn indent_prop(&self) -> Value {
        match self.indent.as_str() {
            "tab" => Value::from("tab"),
            n => Value::from(n.parse::<u32>().unwrap_or(4)),
        }
    }

    /// The elements' `text_size` for the size in pixels: the glyph scale
    /// whose cap height is the face's at that size (JetBrains Mono's cap
    /// height is 0.73 of its em, over the 7-pixel cell).
    pub fn text_size(&self) -> f64 {
        f64::from(self.size) * 0.73 / 7.0
    }

    /// The size changed by `delta`; `None` goes back to the default.
    pub fn zoom(&mut self, delta: Option<f32>) {
        self.size = match delta {
            None => DEFAULT_SIZE,
            Some(d) => (self.size + d).clamp(MIN_SIZE, MAX_SIZE),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default size is the elements' own default, near enough.
    #[test]
    fn the_default_size_is_the_elements() {
        let s = Settings::default();
        assert!((s.text_size() - 1.5).abs() < 0.05);
        let mut s = s;
        s.zoom(Some(100.0));
        assert_eq!(s.size, MAX_SIZE);
        s.zoom(None);
        assert_eq!(s.size, DEFAULT_SIZE);
    }

    /// Every size the editor offers is one the elements draw as asked,
    /// inside the `text_size` range they clamp to, 1 to 16.
    #[test]
    fn every_size_is_inside_the_elements_range() {
        let at = |size| {
            Settings {
                size,
                ..Settings::default()
            }
            .text_size()
        };
        assert!(at(MIN_SIZE) >= 1.0, "{}", at(MIN_SIZE));
        assert!(at(MAX_SIZE) <= 16.0, "{}", at(MAX_SIZE));
    }
}
