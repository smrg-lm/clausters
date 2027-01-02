//! **What deletes is listed, with what it deletes** (`AGENTS.md`, "Deleting
//! what a reader has").
//!
//! A file of a reader's goes to the desktop's trash through `host::trash`,
//! which deletes nothing, and everything else that takes a file away takes one
//! the program made. No compiler tells the two apart, and the ones that were
//! wrong were wrong for months: a folder shown deleted for the entry selected,
//! a script that removed the folder it installed beside. So a file that calls
//! a delete is named here with what it deletes, and one that is not named
//! fails: the row is the claim that no file of a reader's is among them.
//!
//! Read are the sources that ship (the crates', the Python package's, the web
//! client's) for any delete, and every other script for a recursive one.

use std::collections::BTreeSet;
use std::fs;

const DELETES: &[(&str, &str)] = &[
    // what ships
    (
        "clients/python/clausters/base/_files.py",
        "the file it was writing beside the target",
    ),
    (
        "clients/python/clausters/gui/guidef.py",
        "the temporary file of the samples it handed over",
    ),
    (
        "clients/python/clausters/render.py",
        "the render script it wrote for one render",
    ),
    (
        "clients/web/src/engine/file-render.ts",
        "the file it was rendering beside the target",
    ),
    (
        "clients/web/src/engine/opfs.ts",
        "a page's storage, which has no trash: the door's own delete, its half-written files \
         and the oldest files of a cache",
    ),
    (
        "clients/web/src/gui/apps-files.ts",
        "a page's storage: the file worker's answer to the applications, and the working \
         folders it marked as its own",
    ),
    (
        "crates/clausters-app-engine/src/app.rs",
        "the renders no list names, by their paths",
    ),
    (
        "crates/clausters-core/src/platform/files.rs",
        "the door of the programs' own files, the one written beside a target, and the empty \
         file it made to take a name nobody wrote",
    ),
    (
        "crates/clausters-editor/src/native/envs.rs",
        "the environment it was creating, when that failed",
    ),
    (
        "crates/clausters-gui/src/host/disk/native.rs",
        "the folder it made for what it writes of one signal, inside its working folder",
    ),
    (
        "crates/clausters-gui/src/host/trash/guard.rs",
        "the second names it gave an entry while the Recycle Bin took it, in a folder it made",
    ),
    (
        "crates/clausters-gui/src/host/web/files.rs",
        "a page's storage: a file, or an empty folder",
    ),
    (
        "crates/clausters-gui/src/host/web/folder_check.rs",
        "the folder its own check makes in a page's storage",
    ),
    (
        "crates/clausters-gui/src/host/web/threads.rs",
        "the folder its own check makes",
    ),
    (
        "crates/clausters-gui/src/host/workspace.rs",
        "a working folder it made, marked inside as its own and held by its lock",
    ),
    (
        "crates/clausters-gui/src/host/workspace_page.rs",
        "the same, in a page's storage",
    ),
    (
        "crates/clausters-plugin-host/src/mapping.rs",
        "the shared memory it made",
    ),
    (
        "crates/clausters-server/src/dsp/region.rs",
        "the shared memory it made",
    ),
    (
        "crates/clausters-server/src/faust/cache.rs",
        "the bitcode it wrote for a def, by its name",
    ),
    (
        "crates/clausters-server/src/faust/record.rs",
        "a def's record, when it is freed",
    ),
    (
        "crates/clausters-server/src/osc/server/restore.rs",
        "a def that loads no more, when asked to",
    ),
    (
        "crates/clausters-server/src/server/defstore.rs",
        "a def's record, when it is freed",
    ),
    (
        "crates/clausters-server/src/server/ipc.rs",
        "the shared memory it made, by exact names",
    ),
    // scripts, where a folder goes whole
    (
        ".agents/skills/api-exploration/shrink.py",
        "the folder of tries it made, by a name of its own",
    ),
    (
        ".agents/skills/feature-matrix/check.sh",
        "the build folders it made under target/",
    ),
    (
        "crates/clausters-apps/check-features.sh",
        "the temporary folder it made",
    ),
    (
        "clients/docs/book_blocks.py",
        "the temporary folder it made",
    ),
    ("clients/python/build_docs.py", "the pages it generates"),
    (
        "clients/python/build_native.py",
        "the data it stages in the package",
    ),
    (
        "clients/web/test.sh",
        "the browser's profile it made, and its own output",
    ),
    (
        "clients/web/tools/check-examples.mjs",
        "the tree of scripts it made, a temporary directory",
    ),
    ("clients/web/tools/demo-bundle.sh", "the bundle it writes"),
    (
        "clients/web/tools/run-examples.mjs",
        "the browser's profile it made, a temporary directory",
    ),
    (
        "clients/web/tools/profile-bus-stream.sh",
        "the browser's profile it made",
    ),
    (
        "crates/clausters-editor/install.sh",
        "what it installed, by name, and with --purge the editor's own folders",
    ),
    (
        "crates/clausters-editor/wheel/setup.py",
        "what it stages for the wheel",
    ),
    (
        "scripts/install-venv.sh",
        "what clausters wrote, by name, when asked to reset",
    ),
    (
        "scripts/look.py",
        "the pictures of its last run, and its temporary folder",
    ),
    (
        "scripts/check-trash.sh",
        "the folder it made for its own disk or trash, whole",
    ),
    ("scripts/parity-web.sh", "the browser's profile it made"),
    ("scripts/smoke-web.sh", "the browser's profile it made"),
    (
        "third_party/build-verovio-wasm.sh",
        "the temporary folder it made",
    ),
];

/// What takes a file away.
const ANY: &[&str] = &[
    "remove_file(",
    "remove_dir(",
    "remove_dir_all(",
    "removeEntry(",
    "\"removeEntry\"",
    "os.remove(",
    "os.unlink(",
    ".unlink(",
    "os.rmdir(",
    ".rmdir(",
    "rmtree(",
    "unlinkSync(",
    "rmSync(",
];

/// What takes a folder away with what is in it.
const WHOLE: &[&str] = &["remove_dir_all(", "rmtree(", "rmSync(", "rm -r", "rm -fr"];

/// Where the module of a file's tests starts, or its end.
fn tests_at(text: &str) -> usize {
    text.match_indices("\n#[cfg(")
        .find(|(at, _)| {
            let mut lines = text[at + 1..].lines();
            lines.next().is_some_and(|cfg| cfg.contains("test"))
                && (lines.next())
                    .is_some_and(|item| item.trim_start_matches("pub(crate) ").starts_with("mod "))
        })
        .map_or(text.len(), |(at, _)| at)
}

#[test]
fn what_deletes_is_listed_with_what_it_deletes() {
    let mut found = BTreeSet::new();
    for rel in clausters_checks::tracked() {
        let path = rel.to_string_lossy().replace('\\', "/");
        let ext = rel.extension().and_then(|e| e.to_str()).unwrap_or("");
        let tested = ["/tests/", "/examples/", "/src/bin/"]
            .iter()
            .any(|d| path.contains(d))
            || path.ends_with("tests.rs");
        if tested || !["rs", "py", "sh", "ts", "js", "mjs"].contains(&ext) {
            continue;
        }
        let ships = (path.starts_with("crates/") && path.contains("/src/"))
            || path.starts_with("clients/python/clausters/")
            || path.starts_with("clients/web/src/");
        let Ok(text) = fs::read_to_string(clausters_checks::root().join(&rel)) else {
            continue;
        };
        // a crate's inline tests are the end of its file
        let code = match ext {
            "rs" => &text[..tests_at(&text)],
            _ => &text[..],
        };
        let calls = if ships { ANY } else { WHOLE };
        let deletes = code.lines().map(str::trim_start).any(|line| {
            !["//", "#", "*"].iter().any(|c| line.starts_with(c))
                && calls
                    .iter()
                    // a node of the server's tree is unlinked too
                    .any(|call| line.contains(call) && (ext != "rs" || *call != ".unlink("))
        });
        if deletes {
            found.insert(path);
        }
    }
    let listed: BTreeSet<String> = DELETES.iter().map(|(path, _)| path.to_string()).collect();
    let new: Vec<_> = found.difference(&listed).collect();
    let gone: Vec<_> = listed.difference(&found).collect();
    assert!(
        new.is_empty(),
        "these delete and are not listed in DELETES: {new:#?}\nA file of a reader's goes through \
         `host::trash`; what the program made is listed with what it is"
    );
    assert!(
        gone.is_empty(),
        "these delete nothing now, so their row goes: {gone:#?}"
    );
}
