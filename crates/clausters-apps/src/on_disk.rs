//! **The file a document is saved over, as its window last read or wrote
//! it**: what tells a save that it would lose something.
//!
//! Between an open and a save the file is anybody's: another program writes
//! it, a version control puts another in its place, a second host has it open.
//! And a file may hold from the start what the window has no place for, which
//! what it writes leaves out. Either way Save would write over what is nowhere
//! else. So every window keeps its file here, one rule for the five editors:
//!
//! - **A window that comes back reads again what another program changed**
//!   ([`back`]): a file whose document has nothing unsaved is read again as
//!   its own open reads it, and one with unsaved work asks which to keep --
//!   the file read again, this window's under another name, or this
//!   window's as it is. **Files gone**, moved, renamed or deleted, are asked
//!   about together ([`GONE_FILES`]): saved again where they were, or ignored,
//!   and then they stay open and close like any other. Nothing watches the
//!   disk meanwhile: the window looks when it is come back to.
//! - **A Save over a file that would lose something asks**
//!   ([`OnDisk::at_stake`]): another name, no save, or over it all the same.
//!   A path somebody named is an answer already: the file dialog asked before
//!   it replaced a file, and a script wrote the name.
//!
//! A document is compared whole, since a time says neither that a file is
//! another nor that it is the same. A take is as long as a recording, and is
//! told by its time and its size.

use std::sync::Arc;

use crate::files::name;
use clausters_core::platform::files::{self, Kept, Metadata};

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
    /// Its time and its size; `None` for a file that was not there. The file
    /// is held open, since nothing else has its contents once it is gone.
    Stamp(Option<Metadata>, Kept),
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
            held: Held::Stamp(now, Kept::of(path)),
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
            Held::Stamp(..) => None,
        }
    }

    /// **The file held open**, for a take's: what puts it back where it was
    /// ([`Kept::put_back`]) once another program moved or deleted it.
    #[must_use]
    pub fn kept(&self) -> Option<&Kept> {
        match &self.held {
            Held::Whole(_) => None,
            Held::Stamp(_, kept) => Some(kept),
        }
    }

    /// Whether it holds something the window does not write.
    #[must_use]
    pub fn holds_more(&self) -> bool {
        self.more.is_some()
    }

    /// **What became of it since.** One that is there and cannot be read is
    /// not known to be the same.
    #[must_use]
    pub fn look(&self) -> Found {
        let now = match files::metadata(&self.path) {
            Ok(now) => now,
            Err(_) if matches!(self.held, Held::Stamp(None, _)) => return Found::Same,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Found::Gone,
            Err(_) => return Found::Changed,
        };
        let same = match &self.held {
            Held::Whole(bytes) => {
                now.len == bytes.len() as u64
                    && files::read(&self.path).is_ok_and(|there| *there == **bytes)
            }
            Held::Stamp(was, _) => *was == Some(now),
        };
        if same { Found::Same } else { Found::Changed }
    }

    /// What became of it that the window was not told yet. Nothing is read
    /// while its time and its size are the ones last looked at.
    fn news(&mut self) -> Found {
        let now = files::metadata(&self.path).ok();
        let missed = matches!(self.held, Held::Stamp(None, _)) && now.is_none();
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

/// What an open or a save of `path` is told when application `app` has it open
/// in another window.
pub fn open_elsewhere(path: &str, app: &str) -> String {
    format!("{path} is open in another window, in the {app} editor")
}

/// What a save to `path` is told when another file of the same window is it.
pub fn open_beside(path: &str) -> String {
    format!("{} is open in this window too", crate::files::name(path))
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

/// **The folders above `path` made again**, for a save over the window's
/// `file` when it went with the folder it was in. A folder that is not there
/// for any other path is that save's to say.
pub fn make_room(file: Option<&OnDisk>, path: &str) {
    if file.is_some_and(|file| same_file(&file.path, path) && file.look() == Found::Gone) {
        // the save says why it could not be written
        let _ = files::make_room(path);
    }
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

/// **What a window that came back found of its `files`**: each that changed
/// since it read them or is gone, by its path, each change once.
#[must_use]
pub fn news<'a>(files: impl Iterator<Item = &'a mut OnDisk>) -> Vec<(String, Found)> {
    files
        .filter_map(|file| match file.news() {
            Found::Same => None,
            found => Some((file.path.clone(), found)),
        })
        .collect()
}

/// **What a window that came back does of what it `found`**
/// ([`news`]), one rule for every editor and the code editor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Back {
    /// The files read again, each as the window's own open reads it: their
    /// documents had nothing unsaved.
    pub again: Vec<String>,
    /// What the window asks: which to keep of a file another program changed
    /// while the window has unsaved work in it, or what becomes of the files
    /// gone.
    pub ask: Option<Asked>,
    /// The line that says the rest: what was read again, what changed with
    /// no question left to ask about it, and what is gone.
    pub said: Option<String>,
}

/// **What a window asks of its files on disk**, one question at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Which to keep of the file at this path ([`CHANGED`]).
    Changed(String),
    /// Whether the files at these paths are saved again ([`GONE_FILES`]).
    Gone(Vec<String>),
}

impl Asked {
    /// What the question says under its title.
    #[must_use]
    pub fn says(&self) -> String {
        match self {
            Asked::Changed(path) => differs(path),
            Asked::Gone(paths) => vanished(paths),
        }
    }

    /// The line a window with no form to ask in says instead.
    #[must_use]
    pub fn told(&self) -> Option<String> {
        let names = |paths: &[String]| -> Vec<String> {
            paths.iter().map(|path| name(path).to_string()).collect()
        };
        match self {
            Asked::Changed(path) => said(&names(std::slice::from_ref(path)), &[], &[]),
            Asked::Gone(paths) => said(&[], &names(paths), &[]),
        }
    }
}

/// **What the window does of the files it `found` changed or gone**, given
/// whether the document of the file at a path has `unsaved` work, and
/// whether the window can `ask` now (no question of its own up): a file
/// with nothing unsaved is read again; the first with unsaved work is asked
/// about, and the others' changes said, as everything is while the window
/// asks something else; the files gone are asked about together, and said
/// where another question comes first.
#[must_use]
pub fn back(found: Vec<(String, Found)>, ask: bool, unsaved: impl Fn(&str) -> bool) -> Back {
    let mut back = Back::default();
    let (mut changed, mut gone, mut again) = (Vec::new(), Vec::new(), Vec::new());
    let named = |paths: &[String]| -> Vec<String> {
        paths.iter().map(|path| name(path).to_string()).collect()
    };
    for (path, found) in found {
        match found {
            Found::Same => {}
            Found::Gone => gone.push(path),
            Found::Changed if !ask => changed.push(name(&path).to_string()),
            Found::Changed if !unsaved(&path) => {
                again.push(name(&path).to_string());
                back.again.push(path);
            }
            Found::Changed if back.ask.is_none() => back.ask = Some(Asked::Changed(path)),
            Found::Changed => changed.push(name(&path).to_string()),
        }
    }
    if ask && back.ask.is_none() && !gone.is_empty() {
        back.ask = Some(Asked::Gone(std::mem::take(&mut gone)));
    }
    back.said = said(&changed, &named(&gone), &again);
    back
}

/// **What the window that asks which to keep says**, over [`CHANGED`].
#[must_use]
pub fn differs(path: &str) -> String {
    format!(
        "\"{}\" was changed by another program, and this window has changes to it \
         that are not saved. Reading it again loses them; Save as keeps them in \
         another file.",
        name(path)
    )
}

/// How many files a question names before it counts the others.
const NAMED: usize = 6;

/// **What the window that asks about files gone says**, over [`GONE_FILES`].
#[must_use]
pub fn vanished(paths: &[String]) -> String {
    if let [path] = paths {
        return format!(
            "\"{}\" is no longer in {}: another program moved, renamed or deleted it. \
             Save writes it there again; Ignore leaves it open as it is.",
            name(path),
            folder_said(path)
        );
    }
    let mut names: Vec<String> = (paths.iter().take(NAMED))
        .map(|path| format!("\"{}\"", name(path)))
        .collect();
    if paths.len() > NAMED {
        names.push(format!("{} more", paths.len() - NAMED));
    }
    format!(
        "{} are no longer where this window read them: another program moved, renamed \
         or deleted them. Save writes them there again; Ignore leaves them open as they are.",
        names.join(", ")
    )
}

/// The folder a file is in, as a sentence names it.
fn folder_said(path: &str) -> String {
    match std::path::Path::new(path).parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder.display().to_string(),
        _ => "its folder".into(),
    }
}

/// **The question a window asks of its files gone from the disk**: saved
/// again where they were, or left open as they are. Neither answer loses
/// anything.
pub const GONE_FILES: crate::closing::Question = crate::closing::Question {
    title: "Save what is gone from the disk?",
    accept: "Save",
    apart: None,
    cancel: "Ignore",
    loses: crate::closing::Loses::Neither,
};

/// **The question a window asks of a file another program changed while it
/// had unsaved work in it**: read it again, losing that work, or keep the
/// work under another name; Cancel keeps it as it is, and a Save then asks
/// before it writes over the change ([`OnDisk::at_stake`]).
pub const CHANGED: crate::closing::Question = crate::closing::Question {
    title: "Read the file again?",
    accept: "Read again",
    apart: Some("Save as..."),
    cancel: "Cancel",
    loses: crate::closing::Loses::Accept,
};

/// **The line that says which files `changed` on disk, which are `gone` and
/// which were read `again`**, by name, for a window that came back; `None`
/// for none.
#[must_use]
pub fn said(changed: &[String], gone: &[String], again: &[String]) -> Option<String> {
    let said = |names: &[String], one: &str, many: &str| match names {
        [] => None,
        [name] => Some(format!("{name} {one}")),
        names => Some(format!("{} {many}", names.join(", "))),
    };
    let lines: Vec<String> = [
        said(
            again,
            "changed on disk and was read again",
            "changed on disk and were read again",
        ),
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

    /// What a window that cannot ask says of `files` when it comes back.
    fn told<'a>(files: impl Iterator<Item = &'a mut OnDisk>) -> Option<String> {
        back(news(files), false, |_| true).said
    }

    /// **A changed file is read again, or asked about**: one with nothing
    /// unsaved is read again and said so, the first with unsaved work is
    /// asked about and the next one only said, a gone one said; a window
    /// asking something else reads nothing again.
    #[test]
    fn a_changed_file_is_read_again_or_asked_about() {
        let found = vec![
            ("/w/a.mid".to_string(), Found::Changed),
            ("/w/b.mid".to_string(), Found::Changed),
            ("/w/c.mid".to_string(), Found::Changed),
            ("/w/d.mid".to_string(), Found::Gone),
        ];
        let unsaved = |path: &str| path != "/w/a.mid";
        let came = back(found.clone(), true, unsaved);
        assert_eq!(came.again, ["/w/a.mid"]);
        assert_eq!(came.ask, Some(Asked::Changed("/w/b.mid".into())));
        assert_eq!(
            came.said.as_deref(),
            Some(
                "a.mid changed on disk and was read again; c.mid changed on disk; \
                 d.mid is no longer on disk"
            )
        );
        let busy = back(found, false, unsaved);
        assert!(busy.again.is_empty() && busy.ask.is_none());
        assert_eq!(
            busy.said.as_deref(),
            Some("a.mid, b.mid, c.mid changed on disk; d.mid is no longer on disk")
        );
        // the files gone are one question, and nothing else is said of them
        let gone = |names: &[&str]| -> Vec<(String, Found)> {
            (names.iter().map(|name| (format!("/w/{name}"), Found::Gone))).collect()
        };
        let went = back(gone(&["d.mid", "e.mid"]), true, unsaved);
        assert_eq!(went.said, None);
        let Some(Asked::Gone(paths)) = &went.ask else {
            panic!("{went:?}");
        };
        assert_eq!(paths, &["/w/d.mid", "/w/e.mid"]);
        let says = went.ask.as_ref().unwrap().says();
        assert!(
            says.starts_with("\"d.mid\", \"e.mid\" are no longer"),
            "{says}"
        );
        let one = back(gone(&["d.mid"]), true, unsaved).ask.unwrap();
        assert!(one.says().starts_with("\"d.mid\" is no longer in /w"));
        assert_eq!(one.told().as_deref(), Some("d.mid is no longer on disk"));
    }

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

    /// **A take gone is put back as it was**, its folder with it, and is then
    /// the same file; one that is there again is left alone.
    #[test]
    fn a_take_gone_is_put_back_as_it_was() {
        let folder = scratch("gone");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("take.wav");
        let at = path.to_str().unwrap();
        std::fs::write(&path, b"the samples").unwrap();
        let file = OnDisk::stamped(at);
        let moved = scratch("elsewhere.wav");
        std::fs::rename(&path, &moved).unwrap();
        std::fs::remove_dir(&folder).unwrap();
        assert_eq!(file.look(), Found::Gone);
        file.kept().unwrap().put_back(at).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"the samples");
        assert_eq!(file.look(), Found::Same, "with the date it had");
        std::fs::write(&path, b"another").unwrap();
        file.kept().unwrap().put_back(at).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"another");
        for file in [&path, &moved] {
            std::fs::remove_file(file).unwrap();
        }
        std::fs::remove_dir(&folder).unwrap();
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
