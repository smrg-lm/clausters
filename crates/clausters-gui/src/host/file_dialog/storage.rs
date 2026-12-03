//! **The storage a file dialog shows, managed from it**: which of the
//! chooser's tools ([`Tool`]) the dialog enables, and how their buttons look.
//! What a tool does, and to which entry, is the chooser's, which says how it
//! went (`"changed"`).
//!
//! **A save makes a folder to write in, and nothing else is changed from
//! it**: its entries are neither renamed nor deleted there. An open and a
//! folder's dialog rename too. The copies to and from the disk (an upload, a
//! download) and a delete are enabled where the storage is a page's own and
//! something is not being saved: **a save is the same dialog everywhere**,
//! and **nothing on the disk is deleted from a file dialog**, since what it
//! removed would not be in the desktop's trash.
//!
//! **The storage on its own** ([`Mode::Manage`]) is the same dialog with
//! nothing to choose in it, which a page's File menu opens (the `opfs` verb).

use super::Mode;
pub use crate::host::files::Tool;
pub use clausters_core::platform::files::STORAGE_IS_THE_DISK;

/// **The tools a dialog of `mode` enables**, in the order it shows them.
pub fn enabled(mode: Mode) -> impl Iterator<Item = Tool> {
    Tool::ALL.into_iter().filter(move |tool| match tool {
        Tool::NewFolder => true,
        Tool::Rename => mode != Mode::Save,
        Tool::Upload | Tool::Download | Tool::Delete => mode != Mode::Save && !STORAGE_IS_THE_DISK,
    })
}

/// What `tool`'s button says.
#[must_use]
pub fn label(tool: Tool) -> &'static str {
    match tool {
        Tool::Upload => "Upload...",
        Tool::Download => "Download",
        Tool::NewFolder => "New folder",
        Tool::Rename => "Rename (F2)",
        Tool::Delete => "Delete",
    }
}

/// The icon `tool`'s button is drawn with; its label is its tip.
#[must_use]
pub fn icon(tool: Tool) -> &'static str {
    match tool {
        Tool::Upload => "upload",
        Tool::Download => "download",
        Tool::NewFolder => "folder-plus",
        Tool::Rename => "pencil",
        Tool::Delete => "trash",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A save only makes folders, in a page as in a window; the others
    /// rename, and what copies or deletes is enabled where the storage is a
    /// page's.
    #[test]
    fn a_save_only_makes_folders() {
        let tools = |mode| enabled(mode).collect::<Vec<Tool>>();
        assert_eq!(tools(Mode::Save), [Tool::NewFolder]);
        for mode in [Mode::Open, Mode::Folder, Mode::Manage] {
            let tools = tools(mode);
            assert!(tools.contains(&Tool::Rename));
            for page in [Tool::Upload, Tool::Download, Tool::Delete] {
                assert_eq!(tools.contains(&page), !STORAGE_IS_THE_DISK);
            }
        }
    }
}
