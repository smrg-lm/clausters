//! Every tracked script is named by something.
//!
//! A script nothing names is a tool nobody runs, or one that does what another
//! already does: it is found by nothing, so it drifts until it is wrong. Each
//! is named by a document, a workflow, a skill, another script or a module
//! that imports it, and this reads every tracked text for the name.

use std::path::Path;

/// Where a tool lives: a file of one of these extensions under one of these
/// directories, or a script beside a crate's or a package's manifest.
const EXT: &[&str] = &["sh", "py", "mjs"];
const DIRS: &[&str] = &[
    "scripts/",
    "third_party/",
    ".githooks/",
    ".agents/",
    "audit/scripts/",
    "clients/web/tools/",
];

/// The texts a name is looked for in.
const READ: &[&str] = &[
    "md", "yml", "yaml", "sh", "py", "mjs", "toml", "json", "rs", "ts", "html",
];

fn extension(path: &Path) -> &str {
    path.extension().and_then(|e| e.to_str()).unwrap_or("")
}

/// Whether `path` is a tool this check covers.
fn is_tool(path: &Path) -> bool {
    let name = path.to_string_lossy();
    if !EXT.contains(&extension(path)) {
        return false;
    }
    let beside_a_manifest = {
        let parts: Vec<&str> = name.split('/').collect();
        parts.len() == 3 && matches!(parts[0], "crates" | "clients")
    };
    DIRS.iter().any(|d| name.starts_with(d))
        || beside_a_manifest
        || name.starts_with("crates/clausters-gui-draw/assets/")
}

#[test]
fn every_tracked_script_is_named_by_something() {
    let root = clausters_checks::root();
    let tracked = clausters_checks::tracked();
    let texts: Vec<(String, String)> = tracked
        .iter()
        .filter(|p| READ.contains(&extension(p)) || p.starts_with(".githooks"))
        .filter_map(|p| {
            let text = std::fs::read_to_string(root.join(p)).ok()?;
            Some((p.to_string_lossy().to_string(), text))
        })
        .collect();
    let mut wrong = Vec::new();
    for tool in tracked.iter().filter(|p| is_tool(p)) {
        let path = tool.to_string_lossy().to_string();
        let file = tool.file_name().and_then(|f| f.to_str()).unwrap_or("");
        let stem = tool.file_stem().and_then(|f| f.to_str()).unwrap_or("");
        let imported = [format!("import {stem}"), format!("from {stem} import")];
        let named = texts.iter().any(|(other, text)| {
            *other != path
                && (text.contains(file) || imported.iter().any(|i| text.contains(i.as_str())))
        });
        if !named {
            wrong.push(path);
        }
    }
    assert!(
        wrong.is_empty(),
        "a tracked script nothing names: say where it is run (a document, a workflow, \
         a skill), or delete it if another tool does its work:\n{}",
        wrong.join("\n")
    );
}
