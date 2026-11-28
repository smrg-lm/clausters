//! No two sources share a run of lines.
//!
//! A run of [`RUN`] lines written alike in two files is a copy: of a
//! function, of a table, of a sequence of steps. It is found by nothing
//! else, since each copy compiles and passes its own tests, until the two
//! drift and the same thing behaves two ways.
//!
//! What is read: every tracked Rust, Python, TypeScript and JavaScript source
//! but a test's, an example's, a benchmark's and a generated one's. A line is
//! read as its words, the spaces between them set aside, and the lines that
//! say nothing of their own (blank ones, a lone bracket, a comment, an
//! import, an attribute) are not counted, so a run is [`RUN`] lines that say
//! something. A Rust source's test module is a test's too, and is not read.
//! The runs inside one file are not compared.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::path::Path;

/// How many lines that say something make a copy.
const RUN: usize = 10;

/// The sources read.
const EXT: &[&str] = &["rs", "py", "ts", "mjs", "js"];

/// Why a pair is not a copy.
const REEXPORTS: &str = "a package's list of what it re-exports";
const FAUST_APIS: &str =
    "the box and the signal APIs each name libfaust's primitives, as libfaust does";
const CONFORMANCE: &str =
    "each answers one trait's questions, and the answers call the helpers they share";

/// Where the copies are joined: the plan and the track that hold each case.
const TOOLS: &str = "the GUI plan, \"One implementation of each thing\": one entry for each check";
const SHARED_LEAVES: &str = "the GUI plan, \"One implementation of each thing\": the platform's folders, the stores and a prop";
const SMALLER_RULES: &str =
    "the GUI plan, \"One implementation of each thing\": the smaller rules written twice";
const FRONTS: &str = "the GUI plan, \"One implementation of each thing\": the two windowed fronts";

/// **The pairs of files that share a run today**, as `(file, file, why)`,
/// the two in the order a failure prints them.
///
/// **This list only shrinks.** A pair that shares no run any more fails the
/// test until its entry goes, so an entry cannot outlive its case; a new
/// copy is not added here, the second file calls the first instead.
const KNOWN: &[(&str, &str, &str)] = &[
    (
        "clients/python/clausters/__init__.py",
        "clients/python/clausters/base/__init__.py",
        REEXPORTS,
    ),
    (
        "clients/python/clausters/defs/__init__.py",
        "clients/python/clausters/defs/ugens/__init__.py",
        SMALLER_RULES,
    ),
    (
        "clients/python/clausters/defs/__init__.py",
        "clients/web/src/defs/ugens/index.ts",
        SMALLER_RULES,
    ),
    (
        "clients/python/clausters/defs/boxes.py",
        "clients/python/clausters/defs/signals.py",
        FAUST_APIS,
    ),
    (
        "clients/python/clausters/defs/ugens/__init__.py",
        "clients/web/src/defs/ugens/index.ts",
        SMALLER_RULES,
    ),
    (
        "clients/python/clausters/gui/__init__.py",
        "clients/python/clausters/gui/guidef.py",
        REEXPORTS,
    ),
    (
        "clients/python/clausters/plot.py",
        "clients/python/clausters/scope.py",
        SMALLER_RULES,
    ),
    (
        "clients/python/setup.py",
        "crates/clausters-editor/wheel/setup.py",
        TOOLS,
    ),
    (
        "clients/web/src/defs/boxes.ts",
        "clients/web/src/defs/signals.ts",
        FAUST_APIS,
    ),
    (
        "crates/clausters-apps/src/editing/audio_operations.rs",
        "crates/clausters-apps/src/editing/multitrack_walks.rs",
        SMALLER_RULES,
    ),
    (
        "crates/clausters-apps/src/notes/editor.rs",
        "crates/clausters-apps/src/score/editor.rs",
        CONFORMANCE,
    ),
    (
        "crates/clausters-core-web/src/tempomap.rs",
        "crates/clausters-ffi/src/tempomap.rs",
        SMALLER_RULES,
    ),
    (
        "crates/clausters-core/src/audio_editor.rs",
        "crates/clausters-core/src/mixer.rs",
        SMALLER_RULES,
    ),
    (
        "crates/clausters-ffi/src/document.rs",
        "crates/clausters-ffi/src/history.rs",
        SMALLER_RULES,
    ),
    (
        "crates/clausters-gui-draw/src/font/atlas.rs",
        "crates/clausters-gui-draw/src/image.rs",
        SMALLER_RULES,
    ),
    (
        "crates/clausters-gui/src/canvas.rs",
        "crates/clausters-gui/src/painter.rs",
        SMALLER_RULES,
    ),
    (
        "crates/clausters-gui/src/canvas.rs",
        "crates/clausters-gui/src/spectrogram.rs",
        SMALLER_RULES,
    ),
    (
        "crates/clausters-gui/src/host/elements/code/mod.rs",
        "crates/clausters-gui/src/host/elements/text.rs",
        SMALLER_RULES,
    ),
    (
        "crates/clausters-gui/src/host/elements/knob.rs",
        "crates/clausters-gui/src/host/elements/number.rs",
        CONFORMANCE,
    ),
    (
        "crates/clausters-gui/src/host/elements/knob.rs",
        "crates/clausters-gui/src/host/elements/slider.rs",
        CONFORMANCE,
    ),
    (
        "crates/clausters-gui/src/host/elements/number.rs",
        "crates/clausters-gui/src/host/elements/slider.rs",
        CONFORMANCE,
    ),
    (
        "crates/clausters-gui/src/host/frame/underlay.rs",
        "crates/clausters-gui/src/spectrogram.rs",
        SMALLER_RULES,
    ),
    (
        "crates/clausters-gui/src/host/gui/app.rs",
        "crates/clausters-gui/src/host/web/mod.rs",
        FRONTS,
    ),
    (
        "crates/clausters-gui/src/host/gui/dock.rs",
        "crates/clausters-gui/src/host/web/dock.rs",
        FRONTS,
    ),
    (
        "crates/clausters-gui/src/host/gui/input.rs",
        "crates/clausters-gui/src/host/web/input.rs",
        FRONTS,
    ),
    (
        "crates/clausters-gui/src/host/gui/serverleg.rs",
        "crates/clausters-gui/src/host/replies.rs",
        FRONTS,
    ),
    (
        "crates/clausters-gui/src/host/native/store.rs",
        "crates/clausters-server/src/server/defstore.rs",
        SHARED_LEAVES,
    ),
    (
        "crates/clausters-gui/src/host/web/disk.rs",
        "crates/clausters-gui/src/host/web/files.rs",
        SMALLER_RULES,
    ),
    (
        "crates/clausters-gui/src/painter.rs",
        "crates/clausters-gui/src/spectrogram.rs",
        SMALLER_RULES,
    ),
    (
        "crates/clausters-server/src/dsp/features.rs",
        "crates/clausters-server/src/dsp/pv.rs",
        CONFORMANCE,
    ),
    (
        "crates/clausters-server/src/dsp/pv.rs",
        "crates/clausters-server/src/dsp/spectral.rs",
        CONFORMANCE,
    ),
    (
        "crates/clausters-server/src/faust/compiler.rs",
        "crates/clausters-server/src/faust/compiler_web.rs",
        SMALLER_RULES,
    ),
];

/// Whether `path` is a source this check reads.
fn is_read(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    if !EXT.contains(&ext) || path.ends_with(".d.ts") || path.ends_with(".min.js") {
        return false;
    }
    let file = path.rsplit('/').next().unwrap_or(path);
    let segments: Vec<&str> = path.split('/').collect();
    let generated = path.contains("_generated/")
        || path.contains("/generated")
        || path.contains("/vectors/")
        || path.starts_with("third_party/")
        || file == "lucide.rs";
    let test = segments
        .iter()
        .any(|s| matches!(*s, "tests" | "test" | "examples" | "benches"))
        || matches!(file, "tests.rs" | "test.rs")
        || file.starts_with("test_")
        || file.contains(".test.")
        || file.contains("_test.")
        || file.contains("_tests.");
    !generated && !test
}

/// A line as its words, or `None` for a line that says nothing of its own.
fn said(line: &str) -> Option<String> {
    let words = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.len() < 4 || words.chars().all(|c| "{}()[];, ".contains(c)) {
        return None;
    }
    let quiet = [
        "use ", "import ", "from ", "#", "//", "/*", "*", "pub mod ", "mod ",
    ];
    if quiet.iter().any(|q| words.starts_with(q)) {
        return None;
    }
    Some(words)
}

/// A Rust source without the test module it ends with (`#[cfg(test)]` and a
/// `mod` at the start of a line); any other source as it is.
fn untested(text: &str) -> &str {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_end() == "#[cfg(test)]" && text[at + line.len()..].starts_with("mod ") {
            return &text[..at];
        }
        at += line.len();
    }
    text
}

/// The first line of a run in each file, for each pair of files that share
/// one: `(file, file)` to `(line, line)`.
fn shared() -> BTreeMap<(String, String), (usize, usize)> {
    let root = clausters_checks::root();
    let mut files = Vec::new();
    let mut runs: HashMap<u64, Vec<(usize, usize)>> = HashMap::new();
    for path in clausters_checks::tracked() {
        let name = path.to_string_lossy().to_string();
        if !is_read(&name) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&path)) else {
            continue;
        };
        let lines: Vec<(usize, String)> = untested(&text)
            .lines()
            .enumerate()
            .filter_map(|(n, l)| said(l).map(|s| (n + 1, s)))
            .collect();
        let index = files.len();
        files.push(name);
        for window in lines.windows(RUN) {
            let mut hasher = DefaultHasher::new();
            for (_, line) in window {
                line.hash(&mut hasher);
            }
            runs.entry(hasher.finish())
                .or_default()
                .push((index, window[0].0));
        }
    }
    let mut out: BTreeMap<(String, String), (usize, usize)> = BTreeMap::new();
    for sites in runs.values() {
        for (i, &(a, at_a)) in sites.iter().enumerate() {
            for &(b, at_b) in &sites[i + 1..] {
                if a == b {
                    continue;
                }
                let (first, second) = if files[a] < files[b] {
                    ((a, at_a), (b, at_b))
                } else {
                    ((b, at_b), (a, at_a))
                };
                let key = (files[first.0].clone(), files[second.0].clone());
                let lines = (first.1, second.1);
                out.entry(key)
                    .and_modify(|seen| *seen = (*seen).min(lines))
                    .or_insert(lines);
            }
        }
    }
    out
}

#[test]
fn no_two_sources_share_a_run_of_lines() {
    let mut wrong = Vec::new();
    let mut found = BTreeSet::new();
    for ((a, b), (at_a, at_b)) in shared() {
        let listed = KNOWN.iter().any(|(x, y, _)| *x == a && *y == b);
        found.insert((a.clone(), b.clone()));
        if !listed {
            wrong.push(format!(
                "{a}:{at_a} and {b}:{at_b} share {RUN} lines or more\n  \
                 call the one that exists from the other"
            ));
        }
    }
    for (a, b, _) in KNOWN {
        if !found.contains(&(a.to_string(), b.to_string())) {
            wrong.push(format!(
                "{a} and {b} are listed, and share no run any more: remove \
                 their entry"
            ));
        }
    }
    assert!(wrong.is_empty(), "\n{}\n", wrong.join("\n"));
}

#[test]
fn a_line_is_read_as_what_it_says() {
    assert_eq!(said("    let  x =  1;").as_deref(), Some("let x = 1;"));
    assert_eq!(said("    });"), None);
    assert_eq!(said("// a comment"), None);
    assert_eq!(said("use std::path::Path;"), None);
    assert!(is_read("crates/clausters-gui/src/host/mod.rs"));
    assert!(!is_read("crates/clausters-gui/src/host/tests.rs"));
    assert!(!is_read("clients/web/src/gui-host/clausters_gui.d.ts"));
    assert!(!is_read("clients/python/examples/gui/scope.py"));
    assert_eq!(
        untested("fn a() {}\n#[cfg(test)]\nmod tests {}\n"),
        "fn a() {}\n"
    );
}
