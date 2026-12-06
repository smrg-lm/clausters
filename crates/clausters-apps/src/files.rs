//! **What a hand does to the files of a folder**, as every place that shows one
//! says it: the tools of a chooser, and where a file is once a folder above it
//! has another name. The host carries them out; an application over it, linked
//! with the host or not, offers them by the same names.

use clausters_core::platform::files::STORAGE_IS_THE_DISK;

/// **What a hand does to the storage from a chooser.** A chooser can do all
/// of them and does those its owner enables (its `tools` prop).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// The browser's file picker, its files copied into the folder shown.
    Upload,
    /// The browser's folder picker, the folder copied whole into the one
    /// shown.
    UploadFolder,
    /// The file selected, handed to the browser to keep, or the folder, as one
    /// zip of it.
    Download,
    /// An empty file in the folder shown, its name typed in a row of its
    /// own; it never takes the place of an entry already there.
    NewFile,
    /// A folder in the one shown, its name typed in a row of its own.
    NewFolder,
    /// The entry selected, held to be moved where the next paste is; a hand
    /// that may cut an entry may also drag it into another folder.
    Cut,
    /// The entry selected, held to be copied where the next paste is.
    Copy,
    /// What was cut or copied, into the folder selected (or the one the file
    /// selected is in): moved, or copied under a name no entry there has.
    /// Nothing is ever written over.
    Paste,
    /// The entry selected, its name typed over where it is listed.
    Rename,
    /// The entry selected, a file or a folder (in a page an empty one), once
    /// its owner has asked ([`delete_question`]): a chooser deletes nothing by itself, and
    /// never the folder it shows.
    Delete,
}

impl Tool {
    /// Every tool, in the order they are shown.
    pub const ALL: [Tool; 10] = [
        Tool::Upload,
        Tool::UploadFolder,
        Tool::Download,
        Tool::NewFile,
        Tool::NewFolder,
        Tool::Cut,
        Tool::Copy,
        Tool::Paste,
        Tool::Rename,
        Tool::Delete,
    ];

    /// Its name on the wire.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Tool::Upload => "upload",
            Tool::UploadFolder => "upload_folder",
            Tool::Download => "download",
            Tool::NewFile => "new_file",
            Tool::NewFolder => "new_folder",
            Tool::Cut => "cut",
            Tool::Copy => "copy",
            Tool::Paste => "paste",
            Tool::Rename => "rename",
            Tool::Delete => "delete",
        }
    }

    /// The tool `name` names.
    #[must_use]
    pub fn read(name: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.name() == name)
    }

    /// What its button says, or its menu's entry.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Tool::Upload => "Upload...",
            Tool::UploadFolder => "Upload a folder...",
            Tool::Download => "Download",
            Tool::NewFile => "New file",
            Tool::NewFolder => "New folder",
            Tool::Cut => "Cut",
            Tool::Copy => "Copy",
            Tool::Paste => "Paste",
            Tool::Rename => "Rename (F2)",
            Tool::Delete => "Delete",
        }
    }

    /// The icon its button is drawn with; its label is its tip.
    #[must_use]
    pub fn icon(self) -> &'static str {
        match self {
            Tool::Upload => "upload",
            Tool::UploadFolder => "folder-up",
            Tool::Download => "download",
            Tool::NewFile => "file-plus",
            Tool::NewFolder => "folder-plus",
            Tool::Cut => "scissors",
            Tool::Copy => "copy",
            Tool::Paste => "clipboard-paste",
            Tool::Rename => "pencil",
            Tool::Delete => "trash",
        }
    }

    /// Whether what it does begins with a name typed in the chooser.
    #[must_use]
    pub fn names(self) -> bool {
        matches!(self, Tool::NewFile | Tool::NewFolder | Tool::Rename)
    }

    /// Whether it acts on the entry selected, and so has nothing to do with
    /// none.
    #[must_use]
    pub fn on_entry(self) -> bool {
        matches!(
            self,
            Tool::Download | Tool::Cut | Tool::Copy | Tool::Rename | Tool::Delete
        )
    }
}

/// **What becomes of what a reader deletes**, said before it is: on the disk
/// it goes to the desktop's trash, and a page has none.
#[must_use]
pub fn deleted_where() -> &'static str {
    if !STORAGE_IS_THE_DISK {
        "It is deleted for good: there is no undoing it."
    } else if cfg!(windows) {
        "It goes to the Recycle Bin."
    } else {
        "It goes to the trash."
    }
}

/// **What is asked before the entry at `path` is deleted**: its title, which
/// names it and says whether a folder goes, where it is and what becomes of it.
#[must_use]
pub fn delete_question(path: &str, folder: bool) -> (String, String) {
    let cut = path.rfind(['/', '\\']);
    let name = cut.map_or(path, |at| &path[at + 1..]);
    let within = match cut {
        Some(0) => "/",
        Some(at) => &path[..at],
        None => ".",
    };
    let what = if folder { "folder" } else { "file" };
    (
        format!("Delete the {what} \"{name}\"?"),
        format!("It is in {within}. {}", deleted_where()),
    )
}

/// The last part of `path`: the name of what it leads to.
#[must_use]
pub fn name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// **Whether file `path` is of one of `kinds`**, extensions without the
/// dot, in either case; every file is of none.
#[must_use]
pub fn of_kinds<K: AsRef<str>>(path: &str, kinds: &[K]) -> bool {
    if kinds.is_empty() {
        return true;
    }
    let Some((_, ext)) = name(path).rsplit_once('.') else {
        return false;
    };
    kinds.iter().any(|k| k.as_ref().eq_ignore_ascii_case(ext))
}

/// **Whether `path` is `folder` or inside it**: where `folder` cannot be
/// moved or copied to, since it would go into itself.
#[must_use]
pub fn within(path: &str, folder: &str) -> bool {
    moved(path, folder, folder).is_some()
}

/// **The name a copy of `name` is given beside the entries `taken`**: the
/// name itself where none has it, and else its stem with ` copy`, then ` copy
/// 2` and on, before the extension.
#[must_use]
pub fn copy_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    let mut n = 1;
    loop {
        let candidate = match n {
            1 => format!("{stem} copy{ext}"),
            n => format!("{stem} copy {n}{ext}"),
        };
        if !taken(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// **`path` once `from` is called `to`**: `None` for one that is neither it
/// nor in it.
#[must_use]
pub fn moved(path: &str, from: &str, to: &str) -> Option<String> {
    let inside = path.strip_prefix(from)?;
    let within = inside.is_empty() || from.ends_with('/') || inside.starts_with(['/', '\\']);
    within.then(|| format!("{to}{inside}"))
}

/// **`path` as it is written from `base`**: relative to it for an entry
/// inside it, and as it is for any other, `base` itself included. An empty
/// `base` leaves every path as it is.
#[must_use]
pub fn relative(path: &str, base: &str) -> String {
    let base = base.trim_end_matches(['/', '\\']);
    match path.strip_prefix(base) {
        Some(inside) if !base.is_empty() && inside.starts_with(['/', '\\']) => {
            inside.trim_start_matches(['/', '\\']).to_string()
        }
        _ => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_in_the_base_is_written_from_it() {
        assert_eq!(relative("/p/a/take.wav", "/p/a"), "take.wav");
        assert_eq!(relative("/p/a/b/x.py", "/p/a/"), "b/x.py");
        assert_eq!(relative("/p/ab/x.py", "/p/a"), "/p/ab/x.py");
        assert_eq!(relative("/p/a", "/p/a"), "/p/a");
        assert_eq!(relative("/elsewhere/x", ""), "/elsewhere/x");
    }

    #[test]
    fn a_copy_takes_a_name_no_entry_has() {
        let taken = ["a.py", "a copy.py", "notes"];
        let free = |name: &str| copy_name(name, |n| taken.contains(&n));
        assert_eq!(free("b.py"), "b.py");
        assert_eq!(free("a.py"), "a copy 2.py");
        assert_eq!(free("notes"), "notes copy");
        assert_eq!(free(".hidden"), ".hidden");
    }

    #[test]
    fn a_folder_is_within_itself_and_not_beside_a_longer_name() {
        assert!(within("/p/a", "/p/a"));
        assert!(within("/p/a/b", "/p/a"));
        assert!(!within("/p/ab", "/p/a"));
        assert!(!within("/p", "/p/a"));
    }
}
