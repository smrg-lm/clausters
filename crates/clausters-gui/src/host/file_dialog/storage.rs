//! **The storage a file dialog shows, managed from it**: which of the
//! chooser's tools ([`Tool`]) the dialog enables, and how their buttons look.
//! What a tool does, and to which entry, is the chooser's, which says how it
//! went (`"changed"`).
//!
//! **A save makes a folder to write in, and nothing else is changed from
//! it**: its entries are neither renamed nor deleted there. An open and a
//! folder's dialog rename too. The copies to and from the disk (an upload, a
//! download) are enabled where the storage is a page's own, and so is a
//! delete: **nothing on the disk is deleted from a file dialog**, since what
//! it removed would not be in the desktop's trash.

use super::Mode;
pub use crate::host::files::{STORAGE_IS_THE_DISK, Tool};

/// **The tools a dialog of `mode` enables**, in the order it shows them.
pub fn enabled(mode: Mode) -> impl Iterator<Item = Tool> {
    Tool::ALL.into_iter().filter(move |tool| match tool {
        Tool::Upload | Tool::Download => !STORAGE_IS_THE_DISK,
        Tool::NewFolder => true,
        Tool::Rename => mode != Mode::Save,
        Tool::Delete => mode != Mode::Save && !STORAGE_IS_THE_DISK,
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

    /// A save only makes folders; the others rename, and what copies or
    /// deletes is enabled where the storage is a page's.
    #[test]
    fn a_save_neither_renames_nor_deletes() {
        let on_the_disk = |mode| {
            enabled(mode)
                .filter(|t| !matches!(t, Tool::Upload | Tool::Download))
                .collect::<Vec<Tool>>()
        };
        assert_eq!(on_the_disk(Mode::Save), [Tool::NewFolder]);
        for mode in [Mode::Open, Mode::Folder] {
            assert!(on_the_disk(mode).contains(&Tool::Rename));
            assert_eq!(
                on_the_disk(mode).contains(&Tool::Delete),
                !STORAGE_IS_THE_DISK
            );
        }
    }
}
