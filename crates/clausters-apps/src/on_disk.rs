//! **The file a document is saved over, as its window last read or wrote
//! it**: what tells a save that it would lose something.
//!
//! Between an open and a save the file is anybody's: another program writes
//! it, a version control puts another in its place, a second host has it open.
//! And a file may hold from the start what the window has no place for, which
//! what it writes leaves out. Either way Save would write over what is nowhere
//! else. So every window keeps its file here, one rule for the five editors:
//!
//! - **A window that comes back says what changed** ([`told`]), once a change.
//! - **A Save over a file that would lose something asks**
//!   ([`OnDisk::at_stake`]): another name, no save, or over it all the same.
//!   A path somebody named is an answer already: the file dialog asked before
//!   it replaced a file, and a script wrote the name.
//!
//! A document is compared whole, since a time says neither that a file is
//! another nor that it is the same. A take is as long as a recording, and is
//! told by its time and its size.

use std::sync::Arc;

use clausters_core::platform::files::{self, Metadata};

/// **The window's word that it came back, or was put away**: `"activated"
/// 1|0`, from every window ([`crate::chrome::window`]).
pub const BACK: &str = "activated";

/// A window's file, as it was when the window last read or wrote it.
#[derive(Clone, Debug)]
pub struct OnDisk {
    path: String,
    held: Held,
    /// What the window was last told of, or found unchanged.
    seen: Option<Metadata>,
    /// What the file holds that the window does not write, when there is
    /// something.
    more: Option<String>,
}

#[derive(Clone, Debug)]
enum Held {
    /// The whole of a document.
    Whole(Arc<[u8]>),
    /// Its time and its size; `None` for a file that was not there.
    Stamp(Option<Metadata>),
}

/// What became of the file since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Same,
    Changed,
    Gone,
}

impl OnDisk {
    /// The file at `path`, which held `bytes` when it was read, or holds them
    /// now that they were written.
    #[must_use]
    pub fn whole(path: &str, bytes: &[u8]) -> Self {
        OnDisk {
            path: path.into(),
            held: Held::Whole(bytes.into()),
            seen: None,
            more: None,
        }
    }

    /// The document at `path` as it is at this moment, for one whose contents
    /// came another way: a file that is not there is one the window may make.
    #[must_use]
    pub fn found(path: &str) -> Self {
        match files::read(path) {
            Ok(bytes) => Self::whole(path, &bytes),
            Err(_) => Self::stamped(path),
        }
    }

    /// The file at `path` as it is at this moment, known by its time and its
    /// size: a take, too long to keep.
    #[must_use]
    pub fn stamped(path: &str) -> Self {
        let now = files::metadata(path).ok();
        OnDisk {
            path: path.into(),
            held: Held::Stamp(now),
            seen: now,
            more: None,
        }
    }

    /// The same, holding `more` that the window does not write.
    #[must_use]
    pub fn holding(mut self, more: Option<String>) -> Self {
        self.more = more;
        self
    }

    /// Where it is.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// What it held, for a document's: what one is written over
    /// (the notes editor's `write_over`).
    #[must_use]
    pub fn bytes(&self) -> Option<&[u8]> {
        match &self.held {
            Held::Whole(bytes) => Some(bytes),
            Held::Stamp(_) => None,
        }
    }

    /// **What became of it since.** One that is there and cannot be read is
    /// not known to be the same.
    #[must_use]
    pub fn look(&self) -> Found {
        let now = match files::metadata(&self.path) {
            Ok(now) => now,
            Err(_) if matches!(self.held, Held::Stamp(None)) => return Found::Same,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Found::Gone,
            Err(_) => return Found::Changed,
        };
        let same = match &self.held {
            Held::Whole(bytes) => {
                now.len == bytes.len() as u64
                    && files::read(&self.path).is_ok_and(|there| *there == **bytes)
            }
            Held::Stamp(was) => *was == Some(now),
        };
        if same { Found::Same } else { Found::Changed }
    }

    /// What became of it that the window was not told yet. Nothing is read
    /// while its time and its size are the ones last looked at.
    fn news(&mut self) -> Found {
        let now = files::metadata(&self.path).ok();
        let missed = matches!(self.held, Held::Stamp(None)) && now.is_none();
        if missed || (self.seen.is_some() && self.seen == now) {
            return Found::Same;
        }
        // one that was gone is told once, and looked for again
        let told = now.is_none() && self.seen.is_some_and(|seen| seen.len == u64::MAX);
        self.seen = Some(now.unwrap_or(GONE));
        if told { Found::Same } else { self.look() }
    }

    /// **What a save to `path` would lose**, as the form that asks says it:
    /// `lost` is what the contents about to be written leave out of the file.
    /// `None` for another file, and for one that loses nothing.
    #[must_use]
    pub fn at_stake(&self, path: &str, lost: Option<&str>) -> Option<String> {
        if !same_file(&self.path, path) {
            return None;
        }
        let name = name(&self.path);
        let more = lost.or(self.more.as_deref()).map(|more| {
            format!(
                "\"{name}\" holds more than this window writes, and saving over it loses {more}."
            )
        });
        let changed = (self.look() == Found::Changed).then(|| changed(&self.path));
        match (changed, more) {
            (Some(changed), Some(more)) => Some(format!("{changed} {more}")),
            (one, other) => one.or(other),
        }
    }
}

/// **Whether two paths name one file**: the file each resolves to, where
/// both exist on a disk, and otherwise the same absolute path, written
/// either way (`./a` or `a`, a trailing separator). A page's storage has no
/// links, so the written path is the file there.
pub fn same_file(a: &str, b: &str) -> bool {
    use std::path::{Component, Path, PathBuf};
    if a == b {
        return true;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let (Ok(a), Ok(b)) = (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        return a == b;
    }
    let plain = |path: &str| -> PathBuf {
        let path = std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path));
        path.components()
            .filter(|c| !matches!(c, Component::CurDir))
            .collect()
    };
    plain(a) == plain(b) || Path::new(a) == Path::new(b)
}

/// A file told as gone, which no file is.
const GONE: Metadata = Metadata {
    len: u64::MAX,
    modified_ms: None,
    is_dir: false,
};

/// **A window's file once a client named its path**: the one held, when it
/// is that file still, or the file as it is now, `more` asked of its bytes.
#[must_use]
pub fn taken(
    held: Option<OnDisk>,
    path: Option<&str>,
    more: impl FnOnce(&[u8]) -> Option<String>,
) -> Option<OnDisk> {
    let path = path?;
    if let Some(held) = held.filter(|held| held.path == path) {
        return Some(held);
    }
    let found = OnDisk::found(path);
    let more = found.bytes().and_then(more);
    Some(found.holding(more))
}

/// **What a save over the file at `path` says when another program changed
/// it** since the window read it: the question's words, for a window that
/// looks at its file itself.
#[must_use]
pub fn changed(path: &str) -> String {
    format!(
        "\"{}\" was changed by another program since this window read it, and saving over \
         it loses that change.",
        name(path)
    )
}

/// What a script is told of a save that would lose something: `why`, and what
/// to write instead.
#[must_use]
pub fn refused(why: &str) -> String {
    format!("{why} Name a path to save it there, this one included")
}

fn name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// **What a window that came back says of its `files`**: the ones that changed
/// since it read them and the ones that are gone, each once.
#[must_use]
pub fn told<'a>(files: impl Iterator<Item = &'a mut OnDisk>) -> Option<String> {
    let (mut changed, mut gone): (Vec<String>, Vec<String>) = Default::default();
    for file in files {
        match file.news() {
            Found::Same => {}
            Found::Changed => changed.push(name(&file.path).into()),
            Found::Gone => gone.push(name(&file.path).into()),
        }
    }
    said(&changed, &gone)
}

/// **The line that says which files `changed` on disk and which are `gone`**,
/// by name, for a window that came back; `None` for none.
#[must_use]
pub fn said(changed: &[String], gone: &[String]) -> Option<String> {
    let said = |names: &[String], one: &str, many: &str| match names {
        [] => None,
        [name] => Some(format!("{name} {one}")),
        names => Some(format!("{} {many}", names.join(", "))),
    };
    let lines: Vec<String> = [
        said(changed, "changed on disk", "changed on disk"),
        said(gone, "is no longer on disk", "are no longer on disk"),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!lines.is_empty()).then(|| lines.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("clausters-on-disk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    /// **A document is another when its bytes are**, however its time reads:
    /// written again the same it is the same, and one of the same length is
    /// not.
    #[test]
    fn a_document_is_compared_whole() {
        let path = scratch("a.json");
        let at = path.to_str().unwrap();
        std::fs::write(&path, b"mine").unwrap();
        let mut file = OnDisk::whole(at, b"mine");
        assert_eq!(told([&mut file].into_iter()), None);
        std::fs::write(&path, b"mine").unwrap();
        assert_eq!(file.look(), Found::Same);
        assert_eq!(told([&mut file].into_iter()), None);
        assert_eq!(file.at_stake(at, None), None);

        std::fs::write(&path, b"your").unwrap();
        assert_eq!(file.look(), Found::Changed);
        let why = file.at_stake(at, None).unwrap();
        assert!(why.contains("another program"), "{why}");
        assert_eq!(file.at_stake("/elsewhere/a.json", None), None);

        std::fs::remove_file(&path).unwrap();
        assert_eq!(file.look(), Found::Gone);
        assert_eq!(file.at_stake(at, None), None, "nothing is there to lose");
    }

    /// **Each change is said once**, and a file told as changed still asks.
    #[test]
    fn a_change_is_said_once() {
        let path = scratch("b.json");
        let at = path.to_str().unwrap();
        std::fs::write(&path, b"mine").unwrap();
        for whole in [true, false] {
            // each taken as the file is when it is read
            let mut file = if whole {
                OnDisk::whole(at, b"mine")
            } else {
                OnDisk::stamped(at)
            };
            let mut come_back = || told([&mut file].into_iter());
            assert_eq!(come_back(), None);
            std::fs::write(&path, b"theirs").unwrap();
            assert_eq!(come_back().as_deref(), Some("b.json changed on disk"));
            assert_eq!(come_back(), None);
            std::fs::write(&path, b"theirs again").unwrap();
            assert_eq!(come_back().as_deref(), Some("b.json changed on disk"));
            std::fs::remove_file(&path).unwrap();
            assert_eq!(come_back().as_deref(), Some("b.json is no longer on disk"));
            assert_eq!(come_back(), None);
            std::fs::write(&path, b"back, another").unwrap();
            assert_eq!(come_back().as_deref(), Some("b.json changed on disk"));
            assert!(file.at_stake(at, None).is_some());
            std::fs::write(&path, b"mine").unwrap();
        }
        // a file that never was there is not gone
        let mut none = OnDisk::stamped("/nowhere/at/all.wav");
        assert_eq!(told([&mut none].into_iter()), None);
        std::fs::remove_file(&path).unwrap();
    }

    /// **What the window does not write is at stake too**, changed or not.
    #[test]
    fn what_the_window_does_not_write_is_at_stake() {
        let path = scratch("c.mid");
        let at = path.to_str().unwrap();
        std::fs::write(&path, b"mine").unwrap();
        let file = OnDisk::whole(at, b"mine").holding(Some("its markers".into()));
        assert!(file.at_stake(at, None).unwrap().contains("its markers"));
        let file = OnDisk::whole(at, b"mine");
        assert!(
            file.at_stake(at, Some("its lyrics"))
                .unwrap()
                .contains("its lyrics")
        );
        std::fs::write(&path, b"your").unwrap();
        let both = file.at_stake(at, Some("its lyrics")).unwrap();
        assert!(both.contains("another program") && both.contains("its lyrics"));
        std::fs::remove_file(&path).unwrap();
    }
}
