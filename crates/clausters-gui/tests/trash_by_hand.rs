//! **What a platform's trash does, checked on the platform**: run by hand on
//! each one this project is ported to, before anything there deletes
//! (`AGENTS.md`, "Deleting what a reader has"), since it writes in the
//! machine's own trash and wants a disk that has none:
//!
//! ```text
//! cargo test -p clausters-gui --test trash_by_hand -- --ignored --nocapture
//! CLAUSTERS_NO_TRASH=<a folder> cargo test ... -- --ignored --nocapture
//! ```
//!
//! The folder is on a disk whose files the desktop cannot keep: a network
//! drive, a disk whose Recycle Bin is turned off, one the user cannot write at
//! the top of. Every one the platform has is worth a run.

use std::fs;
use std::path::{Path, PathBuf};

use clausters_gui::host::trash::to_trash;

/// A folder of this run in `base`, with a file and a folder in it.
fn filled(base: &Path) -> PathBuf {
    let root = base.join(format!("clausters-trash-{}", std::process::id()));
    fs::create_dir_all(root.join("a folder/inside")).unwrap();
    fs::write(root.join("a file.txt"), "file").unwrap();
    fs::write(root.join("a folder/inside/one.txt"), "one").unwrap();
    root
}

#[test]
#[ignore = "writes in this machine's own trash; run by hand with --ignored"]
fn the_platform_keeps_what_is_deleted() {
    let root = filled(Path::new(env!("CARGO_TARGET_TMPDIR")));
    for name in ["a file.txt", "a folder"] {
        to_trash(&root.join(name)).unwrap();
        assert!(!root.join(name).exists());
    }
    println!(
        "look in the trash: \"a file.txt\" and \"a folder\", with inside/one.txt in it, of {}; \
         restore them and see that they are back there",
        root.display()
    );
}

#[test]
#[ignore = "wants a folder on a disk with no trash; run by hand with --ignored"]
fn a_disk_with_no_trash_keeps_its_files() {
    let Some(base) = std::env::var_os("CLAUSTERS_NO_TRASH") else {
        println!("CLAUSTERS_NO_TRASH names no folder: nothing was checked");
        return;
    };
    let root = filled(Path::new(&base));
    for name in ["a file.txt", "a folder"] {
        let why = to_trash(&root.join(name)).expect_err("it went somewhere");
        println!("{why}");
    }
    let kept = |name: &str| fs::read_to_string(root.join(name)).unwrap();
    assert_eq!(
        (kept("a file.txt"), kept("a folder/inside/one.txt")),
        ("file".into(), "one".into())
    );
    println!("the files are in {}, to remove by hand", root.display());
}
