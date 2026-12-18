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
    /// The entries selected, each handed to the browser to keep: a file as
    /// it is, a folder as one zip of it.
    Download,
    /// An empty file in the folder shown, its name typed in a row of its
    /// own; it never takes the place of an entry already there.
    NewFile,
    /// A folder in the one shown, its name typed in a row of its own.
    NewFolder,
    /// The entries selected, held to be moved where the next paste is; a
    /// hand that may cut entries may also drag them into another folder.
    Cut,
    /// The entries selected, held to be copied where the next paste is.
    Copy,
    /// What was cut or copied, into the folder selected (or the one the file
    /// selected is in): moved, or copied under a name no entry there has.
    /// Nothing is ever written over.
    Paste,
    /// The entry selected, its name typed over where it is listed: one
    /// entry, and nothing while several are selected.
    Rename,
    /// The entries selected, files or folders with what they hold, once
    /// their owner has asked ([`delete_question`]): a chooser deletes nothing
    /// by itself, and never the folder it shows.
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

    /// Whether it acts on the entries selected, and so has nothing to do
    /// with none.
    #[must_use]
    pub fn on_entry(self) -> bool {
        matches!(
            self,
            Tool::Download | Tool::Cut | Tool::Copy | Tool::Rename | Tool::Delete
        )
    }
}

/// **What becomes of what a reader deletes**, said before it is: on the disk
/// it goes to the desktop's trash, and a page has none. `several` says it of
/// more than one entry.
#[must_use]
pub fn deleted_where(several: bool) -> &'static str {
    match (STORAGE_IS_THE_DISK, cfg!(windows), several) {
        (false, _, false) => "It is deleted for good: there is no undoing it.",
        (false, _, true) => "They are deleted for good: there is no undoing it.",
        (true, true, false) => "It goes to the Recycle Bin.",
        (true, true, true) => "They go to the Recycle Bin.",
        (true, false, false) => "It goes to the trash.",
        (true, false, true) => "They go to the trash.",
    }
}

/// How many names a question about several entries lists before it counts
/// the others.
const NAMED: usize = 5;

/// **What is asked before the `entries` are deleted**, each a path and
/// whether it is a folder: its title, which names the one entry or counts
/// several, and what is said under it -- the names, where they are, that a
/// folder goes with what it holds, and what becomes of them. A file
/// explorer asks once for the whole selection, as this does.
#[must_use]
pub fn delete_question<S: AsRef<str>>(entries: &[(S, bool)]) -> (String, String) {
    let split = |path: &str| -> (String, String) {
        let cut = path.rfind(['/', '\\']);
        let within = match cut {
            Some(0) => "/",
            Some(at) => &path[..at],
            None => ".",
        };
        (within.to_string(), name(path).to_string())
    };
    let folders = entries.iter().filter(|(_, folder)| *folder).count();
    if let [(path, folder)] = entries {
        let (within, name) = split(path.as_ref());
        let what = if *folder { "folder" } else { "file" };
        let holds = if *folder {
            ", and what it holds goes with it"
        } else {
            ""
        };
        return (
            format!("Delete the {what} \"{name}\"?"),
            format!("It is in {within}{holds}. {}", deleted_where(false)),
        );
    }
    let places: Vec<(String, String)> = entries.iter().map(|(p, _)| split(p.as_ref())).collect();
    let mut names: Vec<String> = places
        .iter()
        .take(NAMED)
        .map(|(_, name)| format!("\"{name}\""))
        .collect();
    let more = entries.len().saturating_sub(NAMED);
    if more > 0 {
        names.push(format!("{more} more"));
    }
    let listed = match names.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, first)) => format!("{} and {last}", first.join(", ")),
        None => String::new(),
    };
    let within = match places.first() {
        Some((first, _)) if places.iter().all(|(w, _)| w == first) => format!("in {first}"),
        _ => "in several folders".to_string(),
    };
    let holds = match folders {
        0 => "",
        1 => "; the folder goes with what it holds",
        _ => "; each folder goes with what it holds",
    };
    (
        format!("Delete these {} entries?", entries.len()),
        format!("{listed}, {within}{holds}. {}", deleted_where(true)),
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
    fn a_delete_names_one_entry_and_counts_several() {
        let (title, says) = delete_question(&[("/a/notes", true)]);
        assert_eq!(title, "Delete the folder \"notes\"?");
        assert!(says.starts_with("It is in /a, and what it holds goes with it. "));
        let (title, says) = delete_question(&[("/take.wav", false)]);
        assert_eq!(title, "Delete the file \"take.wav\"?");
        assert!(says.starts_with("It is in /. "));
        let (title, says) = delete_question(&[("/a/x.wav", false), ("/a/b", true)]);
        assert_eq!(title, "Delete these 2 entries?");
        assert!(says.starts_with("\"x.wav\" and \"b\", in /a; the folder goes with"));
        assert!(says.ends_with(deleted_where(true)));
        let many: Vec<(String, bool)> = (0..7).map(|i| (format!("/a/{i}"), false)).collect();
        let (title, says) = delete_question(&many);
        assert_eq!(title, "Delete these 7 entries?");
        assert!(says.starts_with("\"0\", \"1\", \"2\", \"3\", \"4\" and 2 more, in /a. "));
        let apart = delete_question(&[("/a/x", false), ("/b/y", false)]).1;
        assert!(apart.contains("in several folders"));
    }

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
