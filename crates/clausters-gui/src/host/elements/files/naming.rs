//! **A name typed in the chooser's list**, where the entry is: over the name
//! of the one renamed, and in a row of its own for a folder to be made. The
//! field is the `text` element's, placed in the row.

use super::super::text::Text;
use super::Item;
use crate::host::files::{Change, Tool, join, stem_len};

/// What a new folder is called until something is typed.
const NEW_FOLDER: &str = "New folder";

/// **A name being typed**, and what it is for.
#[derive(Debug, Clone)]
pub(super) struct Naming {
    /// The entry renamed; none, for a folder to be made.
    pub entry: Option<Item>,
    /// The folder it is in, or is made in.
    pub folder: String,
    pub field: Text,
    /// What the field held before anything was typed.
    initial: String,
}

impl Naming {
    /// `entry`'s name to be typed over: a file's stem selected, so its
    /// extension stays, and a folder's whole name.
    pub fn rename(entry: Item, size: f32) -> Naming {
        let selected = if entry.dir {
            entry.name.chars().count()
        } else {
            stem_len(&entry.name)
        };
        Naming {
            field: Text::line(&entry.name, selected, size),
            initial: entry.name.clone(),
            folder: entry.folder.clone(),
            entry: Some(entry),
        }
    }

    /// A folder's to be made in `folder`, its name one that no entry `taken`
    /// has.
    pub fn folder(folder: String, taken: impl Fn(&str) -> bool, size: f32) -> Naming {
        let mut name = NEW_FOLDER.to_string();
        let mut n = 2;
        while taken(&name) {
            name = format!("{NEW_FOLDER} {n}");
            n += 1;
        }
        Naming {
            field: Text::line(&name, name.chars().count(), size),
            initial: name,
            folder,
            entry: None,
        }
    }

    /// The tool it is typed for.
    pub fn tool(&self) -> Tool {
        if self.entry.is_some() {
            Tool::Rename
        } else {
            Tool::NewFolder
        }
    }

    /// The name as typed, without the spaces around it.
    pub fn typed(&self) -> &str {
        self.field.value.trim()
    }

    /// Whether what it holds is what it held before anything was typed.
    pub fn untouched(&self) -> bool {
        self.field.value == self.initial
    }

    /// Whether the entry keeps the name it has.
    pub fn same(&self) -> bool {
        self.entry.as_ref().is_some_and(|e| e.name == self.typed())
    }

    /// The change it asks for.
    pub fn change(&self) -> Change {
        let to = join(&self.folder, self.typed());
        match &self.entry {
            Some(e) => Change::Rename(e.path(), to),
            None => Change::MakeFolder(to),
        }
    }
}
