//! **What may be chosen for the code editor**, in the window every
//! application's preferences are chosen in
//! (`clausters_apps::preferences`): its sections, and what each preference
//! is now. What is chosen stays in the editor's own files
//! ([`crate::settings`], [`crate::config`]).

use clausters_apps::preferences::{Group, Row, Section};
use serde_json::{Value, json};

use crate::config::Config;
use crate::settings::Settings;

pub const REOPEN: &str = "reopen_files";
pub const DOCS_DIR: &str = "docs_dir";
pub const INDENT: &str = "indent";
pub const STARTUP: &str = "startup";

/// The buttons of the documentation's folder.
pub const CHOOSE: &str = "choose";
pub const BUNDLED: &str = "bundled";
/// The startup code's.
pub const EDIT: &str = "edit";

/// One indentation level, by the word the settings keep.
const INDENTS: &[(&str, &str)] = &[
    ("tab", "Tab character"),
    ("2", "2 spaces"),
    ("4", "4 spaces"),
];

/// **What the editor declares**; `docs_folder` where the platform has a
/// folder of the user's to choose.
pub fn sections(docs_folder: bool) -> Vec<Section> {
    let unchosen = Settings::default();
    let mut general = vec![Row::switch(
        REOPEN,
        "Open the last session's files and project at startup",
        unchosen.reopen_files,
    )];
    if docs_folder {
        general.push(Row::path(
            DOCS_DIR,
            "Documentation folder (.md files)",
            &[(CHOOSE, "Choose folder..."), (BUNDLED, "Use bundled")],
        ));
    }
    let page =
        |name: &str, title: &str, rows| Section::new(name, title, vec![Group::new("", rows)]);
    vec![
        page("general", "General", general),
        page(
            "editing",
            "Editing",
            vec![
                Row::choice(INDENT, "Indentation", INDENTS, unchosen.indent).helped(
                    "What Tab inserts at the caret, and one level of indentation for the \
                     selected lines.",
                ),
            ],
        ),
        page(
            "session",
            "Session",
            vec![
                Row::path(STARTUP, "Startup code", &[(EDIT, "Edit...")]).helped(
                    "Runs every time the session starts (when it is first needed, when it is \
                     restarted or when its environment changes) and is shown in the post \
                     window. Until the file is made, the editor's own runs: every name of the \
                     clausters library, and its session as session, server and host.",
                ),
            ],
        ),
    ]
}

/// **What preference `key` is now**, by the editor's files; `startup` is the
/// startup file's path.
pub fn value(key: &str, settings: &Settings, config: &Config, startup: &str) -> Value {
    match key {
        REOPEN => json!(settings.reopen_files),
        INDENT => json!(settings.indent),
        DOCS_DIR => json!(
            config
                .docs_dir
                .as_deref()
                .unwrap_or("The one that comes with the editor")
        ),
        STARTUP => json!(startup),
        _ => Value::Null,
    }
}
