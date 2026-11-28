//! A free function is defined in one crate.
//!
//! Two crates that each define a free function of one name and one list of
//! parameter types are, most of the time, two copies of one rule: the
//! audit that wrote this check found the platform's folders, the stores'
//! names and a wire value's truth each written in two crates. A name alone
//! is not enough to say so, since the domain's words (`build`, `draw`,
//! `apply`) name a different thing in each crate; the parameters are what
//! claims the two are the same function.
//!
//! What is read: every tracked `.rs` under a crate's `src/`, but a binary's
//! (`src/bin/`) and a test's (`tests.rs`, a `tests/` directory), and a
//! function written at the start of a line, which is what a free function
//! of a module is (a method or a test's helper is indented). The binding
//! crates are not read, since a binding takes the name of what it binds and
//! `bindings` holds that pair.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The crates whose free functions bind another crate's, under its names.
const BINDINGS: &[&str] = &["clausters-core-web", "clausters-ffi"];

/// **The functions that are in two crates and are not a copy**, as
/// `(name and parameters' types, why)`, written as a failure prints them.
const ALLOWED: &[(&str, &str)] = &[
    ("main()", "a binary's entry point"),
    (
        "decode_packet(&[u8])",
        "the server's delegates to the core's, the one decoder",
    ),
    (
        "curves(&Multitrack)",
        "the editing crate's is the wire's form of the document's, which it calls",
    ),
    (
        "layers(&Multitrack)",
        "the editing crate's is the wire's form of the document's, which it calls",
    ),
    (
        "ffi_lock()",
        "each serializes its own library (libfaust, the engraver)",
    ),
    (
        "root()",
        "a different root in each: the repository, a workspace",
    ),
    (
        "names()",
        "each dialog's or panel's own list of what it holds",
    ),
    (
        "words(&str)",
        "the key sheet's delegates to the verbs'; the docs' index splits a text",
    ),
    (
        "write(&EventSequence)",
        "a notes file's bytes and the MIDI events of a sequence, two things",
    ),
    (
        "number(&Map<String,Value>,&str)",
        "a one-line read of a key of an event's map, the language and not a rule",
    ),
    ("is_yes(&bool)", "a serde attribute's predicate, one line"),
    ("is_zero(&u64)", "a serde attribute's predicate, one line"),
    ("is_zero(&usize)", "a serde attribute's predicate, one line"),
    (
        "is_zero_f64(&f64)",
        "a serde attribute's predicate, one line",
    ),
    ("one()", "a serde attribute's default, one line"),
    ("yes()", "a serde attribute's default, one line"),
];

/// Where the copies are joined: the plan and the track that hold each case.
const SHARED_LEAVES: &str = "the GUI plan, \"One implementation of each thing\": the platform's folders, the stores and a prop";
const SMALLER_RULES: &str =
    "the GUI plan, \"One implementation of each thing\": the smaller rules written twice";
const KERNELS: &str = "the server's plan, R track: the DSP's kernels once";
const OSC: &str = "the server's plan, R track: one OSC codec and one OSC score file";

/// **The copies there are today**, as `(name and parameters' types, where
/// they are joined)`.
///
/// **This list only shrinks.** A name no two crates define alike any more
/// fails the test until its entry goes, so an entry cannot outlive its case;
/// a new copy is not added here, the second crate calls the first instead.
const CASES: &[(&str, &str)] = &[
    ("resolve_data_dir(Option<&str>)", SHARED_LEAVES),
    ("sanitize_name(&str)", SHARED_LEAVES),
    ("read_json_files(&Path)", SHARED_LEAVES),
    ("atomic_write(&Path,&[u8])", SHARED_LEAVES),
    ("truthy(&Value)", SHARED_LEAVES),
    ("number(&Value)", SHARED_LEAVES),
    ("text(&Value)", SHARED_LEAVES),
    ("alloc_node(&mutIdSpaces)", SMALLER_RULES),
    ("channel_of(&Map<String,Value>)", SMALLER_RULES),
    ("with_alpha(Color,f32)", SMALLER_RULES),
    ("at(&[f32],usize)", KERNELS),
    ("fold(f32,f32,f32)", KERNELS),
    ("unix_to_ntp(f64)", OSC),
];

/// Whether `path` is a test's source inside `src/`.
fn is_test(path: &str) -> bool {
    path.split('/')
        .any(|seg| seg == "tests" || seg == "test" || seg == "tests.rs")
        || path.ends_with("_tests.rs")
        || path.ends_with("_test.rs")
}

/// The crate a source of `src/` is in, or `None` for a file this does not
/// read.
fn crate_of(path: &str) -> Option<&str> {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() < 4 || parts[0] != "crates" || parts[2] != "src" {
        return None;
    }
    if parts[3] == "bin" || !path.ends_with(".rs") || is_test(path) {
        return None;
    }
    if BINDINGS.contains(&parts[1]) {
        return None;
    }
    Some(parts[1])
}

/// The name of the free function a line starts, if it starts one.
fn function(line: &str) -> Option<(&str, usize)> {
    let mut rest = line;
    loop {
        let before = rest;
        if let Some(r) = rest.strip_prefix("pub(") {
            rest = r.split_once(')')?.1.trim_start();
        } else {
            for word in ["pub ", "const ", "async ", "unsafe ", "extern \"C\" "] {
                if let Some(r) = rest.strip_prefix(word) {
                    rest = r.trim_start();
                }
            }
        }
        if rest == before {
            break;
        }
    }
    let rest = rest.strip_prefix("fn ")?;
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    Some((&rest[..end], line.len() - rest.len() + end))
}

/// The parameters' types of the function whose name ends at `at`, written
/// without spaces and joined by commas.
fn parameters(src: &str, at: usize) -> String {
    let bytes = src.as_bytes();
    let Some(open) = src[at..].find('(').map(|i| at + i) else {
        return String::new();
    };
    let mut depth = 0i32;
    let mut close = open;
    for (i, &b) in bytes.iter().enumerate().skip(open) {
        match b {
            b'(' | b'[' | b'<' => depth += 1,
            b')' | b']' => depth -= 1,
            b'>' if bytes[i - 1] != b'-' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            close = i;
            break;
        }
    }
    let mut types = Vec::new();
    let mut depth = 0i32;
    let mut current = String::new();
    let inner = &src[open + 1..close];
    let mut previous = ' ';
    for c in inner.chars() {
        match c {
            '(' | '[' | '<' => depth += 1,
            ')' | ']' => depth -= 1,
            '>' if previous != '-' => depth -= 1,
            _ => {}
        }
        previous = c;
        if c == ',' && depth == 0 {
            types.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    types.push(current);
    types
        .iter()
        .map(|p| p.split_whitespace().collect::<String>())
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once(':') {
            Some((name, ty)) if !name.contains('&') && !ty.starts_with(':') => ty.to_string(),
            _ => p,
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Every free function of a crate's `src/`: `(name, parameters)` to where
/// each is defined, as `(crate, file:line)`.
fn functions() -> BTreeMap<(String, String), Vec<(String, String)>> {
    let root = clausters_checks::root();
    let mut out: BTreeMap<(String, String), Vec<(String, String)>> = BTreeMap::new();
    for path in clausters_checks::tracked() {
        let name = path.to_string_lossy().to_string();
        let Some(krate) = crate_of(&name) else {
            continue;
        };
        let src = std::fs::read_to_string(root.join(&path)).expect("a tracked source");
        let mut offset = 0;
        for (n, line) in src.split_inclusive('\n').enumerate() {
            if let Some((function, end)) = function(line) {
                let key = (function.to_string(), parameters(&src, offset + end));
                out.entry(key)
                    .or_default()
                    .push((krate.to_string(), format!("{name}:{}", n + 1)));
            }
            offset += line.len();
        }
    }
    out
}

#[test]
fn a_free_function_is_defined_in_one_crate() {
    let mut wrong = Vec::new();
    let mut found = BTreeSet::new();
    for ((name, params), sites) in functions() {
        let crates: BTreeSet<&str> = sites.iter().map(|(c, _)| c.as_str()).collect();
        if crates.len() < 2 {
            continue;
        }
        let signature = format!("{name}({params})");
        let listed = ALLOWED.iter().chain(CASES).any(|(s, _)| *s == signature);
        found.insert(signature.clone());
        if listed {
            continue;
        }
        let at: Vec<&str> = sites.iter().map(|(_, at)| at.as_str()).collect();
        wrong.push(format!(
            "`fn {signature}` is defined in {}: {}\n  \
             call the one that exists, or, if the two are not one rule, add \
             `{signature}` to ALLOWED with why",
            crates.into_iter().collect::<Vec<_>>().join(", "),
            at.join(", ")
        ));
    }
    for (signature, _) in ALLOWED.iter().chain(CASES) {
        if !found.contains(*signature) {
            wrong.push(format!(
                "`{signature}` is listed, and no two crates define it alike any \
                 more: remove its entry"
            ));
        }
    }
    assert!(wrong.is_empty(), "\n{}\n", wrong.join("\n"));
}

#[test]
fn the_reader_finds_a_function_and_its_types() {
    let src = "pub(crate) fn alloc(ids: &mut Ids, f: impl FnMut(u8) -> u64) -> u8 {\n";
    let (name, end) = function(src).expect("a function");
    assert_eq!(name, "alloc");
    assert_eq!(parameters(src, end), "&mutIds,implFnMut(u8)->u64");
    assert!(function("    fn method(&self) {}").is_none());
    assert!(function("fnord();").is_none());
    let path = Path::new("crates/clausters-gui/src/host/tests.rs");
    assert!(crate_of(&path.to_string_lossy()).is_none());
}
