//! What a reader deletes on the disk goes to the desktop's trash, and what
//! cannot go there stays. **One test, in a binary of its own**: the trash is
//! the one the environment names, set here to a folder of the test's so that
//! the machine's is never written in.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};

use clausters_gui::host::files::{Change, change_disk};
use clausters_gui::host::trash::to_trash;

#[test]
fn a_delete_goes_to_the_trash_or_nowhere() {
    let root =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("trash-{}", std::process::id()));
    let work = root.join("work");
    fs::create_dir_all(work.join("takes/old")).unwrap();
    let root = root.canonicalize().unwrap();
    let (work, data) = (root.join("work"), root.join("home/data"));
    // SAFETY: the binary has this one test, and no thread reads it meanwhile
    unsafe {
        std::env::set_var("HOME", root.join("home"));
        std::env::set_var("XDG_DATA_HOME", &data);
    }
    let files = data.join("Trash/files");
    let info = data.join("Trash/info");
    let remove = |path: &Path| change_disk(&Change::Remove(path.to_string_lossy().into_owned()));

    // a file, and another of the same name: both are kept
    for (n, text) in ["first", "second"].into_iter().enumerate() {
        fs::write(work.join("a b.wav"), text).unwrap();
        remove(&work.join("a b.wav")).unwrap();
        assert!(!work.join("a b.wav").exists());
        let kept = if n == 0 { "a b.wav" } else { "a b.wav.2" };
        assert_eq!(fs::read_to_string(files.join(kept)).unwrap(), text);
    }
    let says = fs::read_to_string(info.join("a b.wav.trashinfo")).unwrap();
    let from = format!("{}/a%20b.wav", work.display());
    assert!(
        says.contains(&format!("Path={from}")) && says.contains("DeletionDate="),
        "{says}"
    );

    // a folder, with everything in it
    fs::write(work.join("takes/old/one.wav"), "one").unwrap();
    remove(&work.join("takes")).unwrap();
    assert!(!work.join("takes").exists());
    assert_eq!(
        fs::read_to_string(files.join("takes/old/one.wav")).unwrap(),
        "one"
    );

    // a link, and not what it leads to
    fs::write(work.join("kept.wav"), "kept").unwrap();
    std::os::unix::fs::symlink(work.join("kept.wav"), work.join("link")).unwrap();
    remove(&work.join("link")).unwrap();
    assert!(fs::symlink_metadata(work.join("link")).is_err());
    assert!(files.join("link").is_symlink());

    // what is no entry of a folder, is not there, or holds the reader's files
    let refused = [
        PathBuf::from("/"),
        PathBuf::from("kept.wav"),
        PathBuf::new(),
        work.join(".."),
        work.join("nothing"),
        root.join("home"),
        data.clone(),
        root.clone(),
    ];
    for path in refused {
        assert!(to_trash(&path).is_err(), "{}", path.display());
    }
    // a disk of another's, with no trash to write in
    if Path::new("/proc/self/environ").exists() {
        let why = to_trash(Path::new("/proc/self/environ")).unwrap_err();
        assert!(why.contains("has no trash"), "{why}");
    }

    // a trash that cannot be written: nothing goes
    fs::remove_dir_all(&data).unwrap();
    fs::write(&data, "a file where the folder would be").unwrap();
    assert!(
        remove(&work.join("kept.wav"))
            .unwrap_err()
            .contains("is where it was")
    );
    assert_eq!(fs::read_to_string(work.join("kept.wav")).unwrap(), "kept");
    fs::remove_dir_all(&root).unwrap();
}
