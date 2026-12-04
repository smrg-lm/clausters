//! **A few folders of a page's storage, held in memory** for a thread that
//! cannot wait for the storage.
//!
//! The audio engine in a page runs in its audio thread, and the origin's
//! storage answers with promises, which that thread never waits on. So what
//! the engine keeps on disk natively it keeps here: the files of its data
//! folders are read into a [`Mirror`] before it starts ([`Mirror::hold`]),
//! every call of [`super::files`] is answered from it at once, and what they
//! changed is taken out afterwards ([`Mirror::take`]) for a worker to write in
//! the storage. The files are small records, whole in memory anyway while they
//! are read.
//!
//! A folder here is the files under it: one is there while a file is, and
//! making one is nothing to do. [`attach`] answers the process's files from one
//! mirror, which is a page's engine and nothing else.

use std::collections::{BTreeMap, BTreeSet};
use std::io;

use super::files::Entry;

/// **What a file of the storage is to hold now**: its path from the storage's
/// root, and its bytes, or none for one that is not there any more.
pub type Change = (String, Option<Vec<u8>>);

/// The files held, by their path from the storage's root. See the module.
#[derive(Debug, Default)]
pub struct Mirror {
    files: BTreeMap<String, Vec<u8>>,
    /// The ones the storage has, so a file written and gone between two takes
    /// is never said to it.
    stored: BTreeSet<String>,
    changed: BTreeSet<String>,
    open: BTreeMap<u32, String>,
    next: u32,
}

/// A path as the mirror keys it: from the root, with no `/` before it.
fn key(path: &str) -> String {
    path.trim_matches('/').to_string()
}

fn missing(path: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("{path}: no such file"))
}

impl Mirror {
    /// Holds the file at `path`, as the storage has it.
    pub fn hold(&mut self, path: &str, bytes: Vec<u8>) {
        let path = key(path);
        self.stored.insert(path.clone());
        self.files.insert(path, bytes);
    }

    /// **What changed since the last take**, for the storage to have.
    pub fn take(&mut self) -> Vec<Change> {
        let changed = std::mem::take(&mut self.changed);
        changed
            .into_iter()
            .filter_map(|path| match self.files.get(&path) {
                Some(bytes) => {
                    self.stored.insert(path.clone());
                    Some((path, Some(bytes.clone())))
                }
                None => self.stored.remove(&path).then_some((path, None)),
            })
            .collect()
    }

    /// Opens the file at `path` to read; its handle.
    pub fn open(&mut self, path: &str) -> io::Result<u32> {
        let path = key(path);
        if !self.files.contains_key(&path) {
            return Err(missing(&path));
        }
        Ok(self.handle(path))
    }

    /// Creates the file at `path`, empty; its handle.
    pub fn create(&mut self, path: &str) -> u32 {
        let path = key(path);
        self.files.insert(path.clone(), Vec::new());
        self.changed.insert(path.clone());
        self.handle(path)
    }

    fn handle(&mut self, path: String) -> u32 {
        self.next += 1;
        self.open.insert(self.next, path);
        self.next
    }

    pub fn close(&mut self, handle: u32) {
        self.open.remove(&handle);
    }

    /// The path and the bytes of the open file `handle`.
    fn held(&mut self, handle: u32) -> io::Result<(&String, &mut Vec<u8>)> {
        let path = self
            .open
            .get(&handle)
            .ok_or_else(|| io::Error::other("no such open file"))?;
        let bytes = self.files.get_mut(path).ok_or_else(|| missing(path))?;
        Ok((path, bytes))
    }

    pub fn len(&mut self, handle: u32) -> io::Result<usize> {
        Ok(self.held(handle)?.1.len())
    }

    /// Reads what fits in `into` from `at` on; how much it was.
    pub fn read(&mut self, handle: u32, at: usize, into: &mut [u8]) -> io::Result<usize> {
        let (_, bytes) = self.held(handle)?;
        let from = bytes.get(at..).unwrap_or_default();
        let n = from.len().min(into.len());
        into[..n].copy_from_slice(&from[..n]);
        Ok(n)
    }

    pub fn write(&mut self, handle: u32, at: usize, from: &[u8]) -> io::Result<usize> {
        let (path, bytes) = self.held(handle)?;
        let end = at + from.len();
        if bytes.len() < end {
            bytes.resize(end, 0);
        }
        bytes[at..end].copy_from_slice(from);
        let path = path.clone();
        self.changed.insert(path);
        Ok(from.len())
    }

    pub fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        let (from, to) = (key(from), key(to));
        let bytes = self.files.remove(&from).ok_or_else(|| missing(&from))?;
        self.files.insert(to.clone(), bytes);
        self.changed.extend([from, to]);
        Ok(())
    }

    pub fn remove(&mut self, path: &str) -> io::Result<()> {
        let path = key(path);
        self.files.remove(&path).ok_or_else(|| missing(&path))?;
        self.changed.insert(path);
        Ok(())
    }

    /// The length of the file at `path`, or none for a folder.
    pub fn metadata(&self, path: &str) -> io::Result<Option<usize>> {
        let path = key(path);
        if let Some(bytes) = self.files.get(&path) {
            return Ok(Some(bytes.len()));
        }
        self.under(&path).next().ok_or_else(|| missing(&path))?;
        Ok(None)
    }

    /// The paths under the folder `path`, from it.
    fn under<'a>(&'a self, path: &str) -> impl Iterator<Item = &'a str> + use<'a> {
        let folder = match path {
            "" => String::new(),
            path => format!("{path}/"),
        };
        self.files
            .keys()
            .filter_map(move |held| held.strip_prefix(folder.as_str()))
    }

    pub fn read_dir(&self, path: &str) -> io::Result<Vec<Entry>> {
        let path = key(path);
        let entries: BTreeMap<&str, bool> = self
            .under(&path)
            .map(|rest| match rest.split_once('/') {
                Some((folder, _)) => (folder, true),
                None => (rest, false),
            })
            .collect();
        if entries.is_empty() {
            return Err(missing(&path));
        }
        Ok(entries
            .into_iter()
            .map(|(name, is_dir)| Entry {
                name: name.to_string(),
                is_dir,
            })
            .collect())
    }
}

#[cfg(target_arch = "wasm32")]
pub use answers::{attach, with};

/// The process's files, answered from one mirror.
#[cfg(target_arch = "wasm32")]
mod answers {
    use super::*;
    use crate::platform::files::{Op, Request, set_bridge};
    use std::sync::Mutex;

    static MIRROR: Mutex<Option<Mirror>> = Mutex::new(None);

    /// **From now on this module's files are a mirror's**, empty until it is
    /// given some.
    pub fn attach() {
        MIRROR
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_default();
        set_bridge(answer);
    }

    /// `f` over the mirror; none when there is none attached.
    pub fn with<T>(f: impl FnOnce(&mut Mirror) -> T) -> Option<T> {
        MIRROR
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
            .map(f)
    }

    /// One request carried out on the mirror.
    fn answer(request: &mut Request) -> io::Result<()> {
        let done = with(|mirror| carry_out(mirror, request))
            .unwrap_or_else(|| Err(io::Error::other("no files are held here")));
        let result = done?;
        request.answered(result);
        Ok(())
    }

    fn carry_out(mirror: &mut Mirror, r: &mut Request) -> io::Result<f64> {
        // SAFETY: the request is the one `files` filled for this call, and
        // what its fields point at is held by it until it returns
        let (path, path2) = unsafe { (r.text(r.path, r.path_len), r.text(r.path2, r.path2_len)) };
        let at = r.at as usize;
        Ok(match Op::of(r.op) {
            Some(Op::Open) => f64::from(mirror.open(&path)?),
            Some(Op::Create) => f64::from(mirror.create(&path)),
            // SAFETY: as above
            Some(Op::Read) => mirror.read(r.handle, at, unsafe { r.bytes() })? as f64,
            // SAFETY: as above
            Some(Op::Write) => mirror.write(r.handle, at, unsafe { r.bytes() })? as f64,
            Some(Op::Len) => mirror.len(r.handle)? as f64,
            Some(Op::Close) => {
                mirror.close(r.handle);
                0.0
            }
            Some(Op::Rename) => {
                mirror.rename(&path, &path2)?;
                0.0
            }
            Some(Op::RemoveFile) => {
                mirror.remove(&path)?;
                0.0
            }
            // a folder is the files under it
            Some(Op::CreateDir | Op::CreateDirAll) => 0.0,
            Some(Op::Metadata) => {
                let len = mirror.metadata(&path)?;
                r.is_dir = u32::from(len.is_none());
                len.unwrap_or(0) as f64
            }
            Some(Op::ReadDir) => {
                let lines: String = mirror
                    .read_dir(&path)?
                    .iter()
                    .map(|e| format!("{} {}\n", if e.is_dir { 'd' } else { 'f' }, e.name))
                    .collect();
                // SAFETY: as above
                let room = unsafe { r.bytes() };
                if lines.len() <= room.len() {
                    room[..lines.len()].copy_from_slice(lines.as_bytes());
                }
                lines.len() as f64
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    format!("{path}: not a thing done to the files held here"),
                ));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(mirror: &mut Mirror, path: &str, bytes: &[u8]) {
        let handle = mirror.create(path);
        mirror.write(handle, 0, bytes).unwrap();
        mirror.close(handle);
    }

    /// A record written through a temporary and a rename, as
    /// `records::atomic_write` does, is one change; what the storage had is
    /// none, and a file it never had is never removed from it.
    #[test]
    fn what_changed_is_taken_once() {
        let mut mirror = Mirror::default();
        mirror.hold("/p/defs/synthdefs/a.json", b"{}".to_vec());
        assert!(mirror.take().is_empty());

        write(&mut mirror, "/p/defs/synthdefs/.b.json.0.1.tmp", b"new");
        mirror
            .rename(
                "/p/defs/synthdefs/.b.json.0.1.tmp",
                "/p/defs/synthdefs/b.json",
            )
            .unwrap();
        assert_eq!(
            mirror.take(),
            [("p/defs/synthdefs/b.json".to_string(), Some(b"new".to_vec()))]
        );
        assert!(mirror.take().is_empty());

        mirror.remove("/p/defs/synthdefs/a.json").unwrap();
        assert!(mirror.remove("/p/defs/synthdefs/a.json").is_err());
        assert_eq!(
            mirror.take(),
            [("p/defs/synthdefs/a.json".to_string(), None)]
        );
    }

    #[test]
    fn a_folder_is_the_files_under_it() {
        let mut mirror = Mirror::default();
        mirror.hold("defs/synthdefs/a.json", b"12".to_vec());
        mirror.hold("defs/synthdefs/b.json", Vec::new());
        mirror.hold("boot.json", Vec::new());
        let names = |path: &str| -> Vec<(String, bool)> {
            mirror
                .read_dir(path)
                .unwrap()
                .into_iter()
                .map(|e| (e.name, e.is_dir))
                .collect()
        };
        assert_eq!(
            names("/"),
            [("boot.json".to_string(), false), ("defs".to_string(), true)]
        );
        assert_eq!(names("/defs"), [("synthdefs".to_string(), true)]);
        assert_eq!(names("/defs/synthdefs").len(), 2);
        assert!(mirror.read_dir("/def").is_err());
        assert_eq!(mirror.metadata("/defs/synthdefs/a.json").unwrap(), Some(2));
        assert_eq!(mirror.metadata("/defs").unwrap(), None);
        assert!(mirror.metadata("/other").is_err());
    }

    #[test]
    fn a_file_is_read_from_where_it_is_asked() {
        let mut mirror = Mirror::default();
        mirror.hold("a", b"abcdef".to_vec());
        let handle = mirror.open("/a").unwrap();
        let mut into = [0; 4];
        assert_eq!(mirror.read(handle, 4, &mut into).unwrap(), 2);
        assert_eq!(&into[..2], b"ef");
        assert_eq!(mirror.read(handle, 9, &mut into).unwrap(), 0);
        mirror.close(handle);
        assert!(mirror.len(handle).is_err());
        assert!(mirror.open("/b").is_err());
    }
}
