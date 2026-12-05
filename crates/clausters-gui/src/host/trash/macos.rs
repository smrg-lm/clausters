//! **macOS's trash**, through the `trash` crate and the system's own call
//! (`trashItemAtURL`), which answers an error for a disk with no trash. The
//! crate's other way drives the Finder by a script the reader has to allow,
//! and the Finder may delete at once what it cannot keep.

use std::path::Path;

use trash::macos::{DeleteMethod, TrashContextExtMacos};

pub fn move_there(entry: &Path) -> Result<(), String> {
    // the crate writes the bytes that are no text as `%XX`, which is the name
    // of another file
    if entry.to_str().is_none() {
        return Err("its name cannot be read".into());
    }
    let mut trash = trash::TrashContext::new();
    trash.set_delete_method(DeleteMethod::NsFileManager);
    trash.delete(entry).map_err(super::reason)
}
