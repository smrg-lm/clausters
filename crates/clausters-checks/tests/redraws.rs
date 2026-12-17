//! **Every event loop answers the frames its windows ask** (`docs/architecture.md`,
//! "Asking a window for a frame").
//!
//! A window is asked for a frame once until its frame is drawn
//! (`clausters_gui::gpu::ask_redraw`), and the ask is answered by
//! `gpu::Answering`, the handler every event loop of the host runs its own
//! inside: on a `RedrawRequested` it lets the next ask through. A loop that
//! ran its handler bare would draw one frame and never be asked again, and
//! nothing the compiler reads says so. So every place a crate starts a
//! winit event loop hands it an `Answering`, and this reads that it does.

use std::fs;
use std::path::Path;

/// The calls that start a winit event loop with a handler.
const STARTS: &[&str] = &[
    ".run_app(",
    ".run_app_on_demand(",
    ".register_app(",
    ".spawn_app(",
    "pump_app_events(",
];

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_event_loop_runs_its_handler_answering() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    sources(&root.join("crates"), &mut files);
    let mut starts = 0;
    let mut bare = Vec::new();
    for file in files {
        if file.ends_with("redraws.rs") {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap_or_default();
        for start in STARTS {
            for (at, _) in text.match_indices(start) {
                // the handler is the call's argument, written after it
                let rest = &text[at + start.len()..];
                let arg: String = rest
                    .chars()
                    .take(80)
                    .filter(|c| !c.is_whitespace())
                    .collect();
                starts += 1;
                if !arg.starts_with("crate::gpu::Answering(")
                    && !arg.starts_with("Answering(")
                    && !arg.starts_with("clausters_gui::gpu::Answering(")
                {
                    let line = text[..at].lines().count();
                    bare.push(format!("{}:{line}: {start}{arg}", file.display()));
                }
            }
        }
    }
    assert!(starts > 0, "no event loop found: the search is wrong");
    assert!(
        bare.is_empty(),
        "an event loop runs a handler that answers no ask (wrap it in gpu::Answering):\n{}",
        bare.join("\n")
    );
}
