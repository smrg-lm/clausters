//! **A second name for what goes to the trash, held until it is there**: for
//! a platform that says it will keep an item and then deletes it for good.
//!
//! The Recycle Bin does: asked for a file larger than the bin, the shell
//! answers that it will be recycled, deletes it and says so afterwards. So
//! each file is given a hard link beside the entry before the shell is asked,
//! and what is deleted all the same is put back from it. A link takes no room
//! and no time however large the file, and with one held the disk has let go
//! of nothing. Where one cannot be made (a disk that has none, a folder kept
//! in step with a server, a link to another place inside a folder) nothing is
//! asked of the shell, and the entry stays.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// The second names of one entry, in a folder made for them beside it.
pub struct Guard {
    entry: PathBuf,
    folder: PathBuf,
}

impl Guard {
    /// **Every file of `entry` given a second name**, or `Err` and none.
    pub fn over(entry: &Path) -> Result<Self, String> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!(".clausters-trash-{}-{n}", std::process::id());
        let guard = Guard {
            folder: entry.with_file_name(name),
            entry: entry.to_path_buf(),
        };
        let said = |e: io::Error| format!("it cannot be held while it goes: {e}");
        // refused where there is one: only a folder made here is let go of
        fs::create_dir(&guard.folder).map_err(said)?;
        if let Err(e) = linked(entry, &guard.held()) {
            guard.let_go()?;
            return Err(said(e));
        }
        Ok(guard)
    }

    /// Where the entry is by its second name.
    fn held(&self) -> PathBuf {
        self.folder.join("held")
    }

    /// **What is gone from the entry's place put back there**; what is still
    /// there is left as it is.
    pub fn put_back(&self) -> Result<(), String> {
        put_back(&self.held(), &self.entry)
            .map_err(|e| format!("what it held is in {}: {e}", self.folder.display()))
    }

    /// The second names taken away, with the folder made for them.
    pub fn let_go(self) -> Result<(), String> {
        fs::remove_dir_all(&self.folder).map_err(|e| {
            format!(
                "a second name of it stayed in {}: {e}",
                self.folder.display()
            )
        })
    }
}

fn linked(from: &Path, to: &Path) -> io::Result<()> {
    let what = fs::symlink_metadata(from)?;
    if what.is_symlink() {
        return Err(io::Error::other(format!("{} is a link", from.display())));
    }
    if !what.is_dir() {
        return fs::hard_link(from, to);
    }
    fs::create_dir(to)?;
    for inside in fs::read_dir(from)? {
        let inside = inside?;
        linked(&inside.path(), &to.join(inside.file_name()))?;
    }
    Ok(())
}

fn put_back(held: &Path, place: &Path) -> io::Result<()> {
    match fs::symlink_metadata(place) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => fs::rename(held, place),
        Err(e) => Err(e),
        Ok(there) => {
            if there.is_dir() && fs::symlink_metadata(held)?.is_dir() {
                for inside in fs::read_dir(held)? {
                    let inside = inside?;
                    put_back(&inside.path(), &place.join(inside.file_name()))?;
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own holding `one.txt` and `kit/a.txt`,
    /// `kit/in/b.txt`.
    fn made(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("clausters-guard-{name}-{}", std::process::id()));
        fs::create_dir_all(root.join("kit/in")).unwrap();
        for (file, what) in [("one.txt", "1"), ("kit/a.txt", "a"), ("kit/in/b.txt", "b")] {
            fs::write(root.join(file), what).unwrap();
        }
        root
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = (fs::read_dir(folder).unwrap())
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// **A file and a folder deleted for good are where they were**, whole,
    /// and so is a folder that lost a part; nothing else stays beside them.
    #[test]
    fn what_was_deleted_for_good_is_put_back() {
        let root = made("back");
        let read = |file: &str| fs::read_to_string(root.join(file)).unwrap();

        let guard = Guard::over(&root.join("one.txt")).unwrap();
        fs::remove_file(root.join("one.txt")).unwrap();
        guard.put_back().unwrap();
        guard.let_go().unwrap();
        assert_eq!(read("one.txt"), "1");

        let guard = Guard::over(&root.join("kit")).unwrap();
        fs::remove_dir_all(root.join("kit")).unwrap();
        guard.put_back().unwrap();
        guard.let_go().unwrap();
        assert_eq!(
            (read("kit/a.txt"), read("kit/in/b.txt")),
            ("a".into(), "b".into())
        );

        let guard = Guard::over(&root.join("kit")).unwrap();
        fs::remove_dir_all(root.join("kit/in")).unwrap();
        guard.put_back().unwrap();
        guard.let_go().unwrap();
        assert_eq!(
            (read("kit/a.txt"), read("kit/in/b.txt")),
            ("a".into(), "b".into())
        );
        assert_eq!(names(&root), ["kit", "one.txt"]);
        fs::remove_dir_all(&root).unwrap();
    }

    /// **What the trash took is not put back**, and what it holds is whole
    /// once the second name is gone.
    #[test]
    fn what_the_trash_took_stays_there() {
        let root = made("took");
        let guard = Guard::over(&root.join("kit")).unwrap();
        fs::rename(root.join("kit"), root.join("bin")).unwrap();
        guard.let_go().unwrap();
        assert_eq!(names(&root), ["bin", "one.txt"]);
        assert_eq!(fs::read_to_string(root.join("bin/in/b.txt")).unwrap(), "b");
        fs::remove_dir_all(&root).unwrap();
    }

    /// **An entry that cannot be held is refused**, with nothing left beside
    /// it and what a link inside it leads to untouched.
    #[cfg(unix)]
    #[test]
    fn a_folder_with_a_link_inside_is_refused() {
        let root = made("link");
        std::os::unix::fs::symlink(root.join("one.txt"), root.join("kit/in/link")).unwrap();
        assert!(Guard::over(&root.join("kit")).is_err());
        assert_eq!(names(&root), ["kit", "one.txt"]);
        assert_eq!(names(&root.join("kit/in")), ["b.txt", "link"]);
        assert_eq!(fs::read_to_string(root.join("one.txt")).unwrap(), "1");
        fs::remove_dir_all(&root).unwrap();
    }
}
