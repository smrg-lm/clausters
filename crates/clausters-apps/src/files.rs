//! **What a hand does to the files of a folder**, as every place that shows one
//! says it: the tools of a chooser, and where a file is once a folder above it
//! has another name. The host carries them out; an application over it, linked
//! with the host or not, offers them by the same names.

/// **What a hand does to the storage from a chooser.** A chooser can do all
/// of them and does those its owner enables (its `tools` prop).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// The browser's file picker, its files copied into the folder shown.
    Upload,
    /// The file selected, handed to the browser to keep.
    Download,
    /// A folder in the one shown, its name typed in a row of its own.
    NewFolder,
    /// The entry selected, its name typed over where it is listed.
    Rename,
    /// The entry selected, a file or an empty folder.
    Delete,
}

impl Tool {
    /// Every tool, in the order they are shown.
    pub const ALL: [Tool; 5] = [
        Tool::Upload,
        Tool::Download,
        Tool::NewFolder,
        Tool::Rename,
        Tool::Delete,
    ];

    /// Its name on the wire.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Tool::Upload => "upload",
            Tool::Download => "download",
            Tool::NewFolder => "new_folder",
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
            Tool::Download => "Download",
            Tool::NewFolder => "New folder",
            Tool::Rename => "Rename (F2)",
            Tool::Delete => "Delete",
        }
    }

    /// The icon its button is drawn with; its label is its tip.
    #[must_use]
    pub fn icon(self) -> &'static str {
        match self {
            Tool::Upload => "upload",
            Tool::Download => "download",
            Tool::NewFolder => "folder-plus",
            Tool::Rename => "pencil",
            Tool::Delete => "trash",
        }
    }

    /// Whether what it does begins with a name typed in the chooser.
    #[must_use]
    pub fn names(self) -> bool {
        matches!(self, Tool::NewFolder | Tool::Rename)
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
