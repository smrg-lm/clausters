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
//! the top of. Every one the platform has is worth a run. Where it is not
//! known whether the desktop keeps them, `CLAUSTERS_TRASHES` names the folders
//! it could keep them in, as a `PATH` does: what goes has to be in one.
//!
//! `scripts/check-trash.sh` runs both, looks in the trash itself and makes the
//! disks without one that it can.

use std::fs;
use std::path::{Path, PathBuf};

use clausters_gui::host::trash::to_trash;

/// What tells this run's files from another's in a trash both are in:
/// `CLAUSTERS_TRASH_RUN`, for a script that looks for them after.
fn run() -> String {
    std::env::var("CLAUSTERS_TRASH_RUN").unwrap_or_else(|_| std::process::id().to_string())
}

/// A folder of this run in `base`, and the names of the file and the folder
/// in it, each file `size` bytes.
fn filled(base: &Path, size: usize) -> (PathBuf, [String; 2]) {
    let run = run();
    let root = base.join(format!("clausters-trash-{run}"));
    let names = [format!("a file {run}.txt"), format!("a folder {run}")];
    fs::create_dir_all(root.join(&names[1]).join("inside")).unwrap();
    fs::write(root.join(&names[0]), "f".repeat(size)).unwrap();
    fs::write(
        root.join(&names[1]).join("inside/one.txt"),
        "o".repeat(size),
    )
    .unwrap();
    (root, names)
}

/// What is in `root` besides `names`: nothing a delete made stays there.
fn beside(root: &Path, names: &[String]) -> Vec<String> {
    let there = fs::read_dir(root).unwrap();
    there
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !names.contains(name))
        .collect()
}

#[test]
#[ignore = "writes in this machine's own trash; run by hand with --ignored"]
fn the_platform_keeps_what_is_deleted() {
    let (root, names) = filled(Path::new(env!("CARGO_TARGET_TMPDIR")), 4);
    for name in &names {
        to_trash(&root.join(name)).unwrap();
        assert!(!root.join(name).exists());
    }
    assert_eq!(beside(&root, &names), Vec::<String>::new());
    println!(
        "look in the trash: \"{}\" and \"{}\", with inside/one.txt in it, of {}; \
         restore them and see that they are back there",
        names[0],
        names[1],
        root.display()
    );
}

/// Whether one of the folders of `CLAUSTERS_TRASHES` has `inside`, holding
/// `what`.
fn in_a_trash(inside: &Path, what: &str) -> bool {
    let trashes = std::env::var_os("CLAUSTERS_TRASHES").unwrap_or_default();
    std::env::split_paths(&trashes)
        .map(|trash| trash.join(inside))
        .filter(|at| fs::read_to_string(at).is_ok_and(|held| held == what))
        .inspect(|at| println!("in the trash: {}", at.display()))
        .count()
        > 0
}

/// The files are past the size of the smallest Recycle Bin Windows can be
/// told to keep, a megabyte, so the same test asks about an item larger than
/// its bin.
#[test]
#[ignore = "wants a folder on a disk with no trash; run by hand with --ignored"]
fn a_disk_with_no_trash_keeps_its_files() {
    const SIZE: usize = 3 << 20;
    let Some(base) = std::env::var_os("CLAUSTERS_NO_TRASH") else {
        println!("CLAUSTERS_NO_TRASH names no folder: nothing was checked");
        return;
    };
    let (root, names) = filled(Path::new(&base), SIZE);
    let held = [
        (PathBuf::from(&names[0]), "f".repeat(SIZE)),
        (
            Path::new(&names[1]).join("inside/one.txt"),
            "o".repeat(SIZE),
        ),
    ];
    let mut lost = Vec::new();
    for (name, (file, what)) in names.iter().zip(&held) {
        let kept = match to_trash(&root.join(name)) {
            Ok(()) => in_a_trash(file, what),
            Err(why) => {
                println!("{why}");
                fs::read_to_string(root.join(file)).is_ok_and(|held| held == *what)
            }
        };
        if !kept {
            lost.push(name);
        }
    }
    println!(
        "what did not go is in {}, to remove by hand",
        root.display()
    );
    assert!(lost.is_empty(), "neither there nor in a trash: {lost:?}");
    assert_eq!(beside(&root, &names), Vec::<String>::new());
}
