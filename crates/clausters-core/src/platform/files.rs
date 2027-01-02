//! **A file by its path, wherever an application runs**: the disk natively,
//! and in a page the origin's own storage (OPFS).
//!
//! An editing application reads its takes, writes its renders and keeps its
//! peaks in files, and the same code runs natively and in a page. Natively
//! every call here is `std::fs`'s. In a page there is no `std::fs` at all, and
//! the origin's storage answers a synchronous read or write only to a worker
//! holding a file's sync access handle, which it gets asynchronously. So in a
//! page a call is a request the calling thread writes into the shared memory
//! and waits on, while a file worker of the page does the work with its sync
//! handles and wakes it (`set_bridge`, registered by the host's
//! applications' build). Waiting is a thread's: a page's main thread cannot
//! wait, and a call from it is refused rather than made. The audio engine's
//! thread cannot either, and its few files are held in memory
//! ([`super::mirror`]).
//!
//! The surface is the part of `std::fs` the applications use, with its
//! names: [`File`] (`open`, `create`, `Read`, `Write`, `Seek`), [`read`],
//! [`write()`], [`rename`], [`copy`], [`remove_file`], [`remove_dir`],
//! [`remove_dir_all`], [`create_dir`], [`create_dir_all`], [`metadata`] and
//! [`read_dir`].

use std::collections::BTreeSet;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering as Counted};

/// **Whether the files an application has are the disk's**: natively they
/// are; a page has its origin's own storage, apart from the disk, so files
/// are copied between the two and only the page manages what is there.
pub const STORAGE_IS_THE_DISK: bool = !cfg!(target_arch = "wasm32");

/// **What is known of a file or a directory**: its length in bytes, when it
/// was last modified (milliseconds since the epoch, where the platform says),
/// and whether it is a directory.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metadata {
    pub len: u64,
    pub modified_ms: Option<f64>,
    pub is_dir: bool,
}

/// One entry of a directory: its name, and whether it is a directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use super::*;

    /// An open file: `std::fs::File`.
    #[derive(Debug)]
    pub struct File(pub(super) std::fs::File);

    pub fn open(path: &Path) -> io::Result<File> {
        std::fs::File::open(path).map(File)
    }

    pub fn create(path: &Path) -> io::Result<File> {
        std::fs::File::create(path).map(File)
    }

    pub fn edit(path: &Path) -> io::Result<File> {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map(File)
    }

    pub fn len(file: &File) -> io::Result<u64> {
        file.0.metadata().map(|m| m.len())
    }

    /// An empty file where nothing is, or `AlreadyExists`.
    pub fn create_new(path: &Path) -> io::Result<()> {
        std::fs::File::create_new(path).map(drop)
    }

    /// Where a path leads: the end of its chain of links, whether or not a
    /// file is there.
    pub fn followed(path: &Path) -> PathBuf {
        let mut at = path.to_path_buf();
        // as many as the system itself follows
        for _ in 0..40 {
            let Ok(next) = std::fs::read_link(&at) else {
                break;
            };
            at = at.parent().unwrap_or(Path::new("")).join(next);
        }
        at
    }

    /// The file `at` is created to stand for the one at `target`, with its
    /// permissions; `None` when it is `target` itself that must be written:
    /// something other than a file (a device, a pipe), or a file in a folder
    /// that takes no new one. A file that may not be written is refused, as
    /// it would be written in place.
    pub fn stand_in(at: &Path, target: &Path) -> io::Result<Option<File>> {
        let there = match std::fs::metadata(target) {
            Ok(there) if !there.is_file() => return Ok(None),
            Ok(there) => Some(there),
            Err(_) => None,
        };
        if there.is_some() {
            std::fs::OpenOptions::new().write(true).open(target)?;
        }
        match (std::fs::File::create_new(at), there) {
            (Ok(file), None) => Ok(Some(File(file))),
            (Ok(file), Some(there)) => {
                // a filesystem with no permissions to set keeps its own
                let _ = file.set_permissions(there.permissions());
                Ok(Some(File(file)))
            }
            // only a folder that takes no file: on a full disk, writing in
            // place would empty the file and then fail
            (Err(e), Some(_)) if e.kind() == io::ErrorKind::PermissionDenied => Ok(None),
            (Err(e), _) => Err(e),
        }
    }

    pub fn sync(file: &File) -> io::Result<()> {
        file.0.sync_all()
    }

    pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    /// `from` renamed over the file at `to`, with its permissions, and on the
    /// disk before it is.
    pub fn rename_as(from: &Path, to: &Path) -> io::Result<()> {
        std::fs::File::open(from)?.sync_all()?;
        if let Ok(there) = std::fs::metadata(to) {
            let _ = std::fs::set_permissions(from, there.permissions());
        }
        std::fs::rename(from, to)
    }

    /// Another name of the file at `from`.
    pub fn link(from: &Path, to: &Path) -> io::Result<()> {
        std::fs::hard_link(from, to)
    }

    pub fn remove_file(path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    pub fn remove_dir(path: &Path) -> io::Result<()> {
        std::fs::remove_dir(path)
    }

    pub fn remove_dir_all(path: &Path) -> io::Result<()> {
        std::fs::remove_dir_all(path)
    }

    pub fn create_dir(path: &Path) -> io::Result<()> {
        std::fs::create_dir(path)
    }

    pub fn create_dir_all(path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    pub fn metadata(path: &Path) -> io::Result<Metadata> {
        let m = std::fs::metadata(path)?;
        let modified_ms = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64() * 1000.0);
        Ok(Metadata {
            len: m.len(),
            modified_ms,
            is_dir: m.is_dir(),
        })
    }

    /// When what is at `path` was written or put there, whichever is later.
    pub fn placed_ms(path: &Path) -> Option<f64> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let m = std::fs::metadata(path).ok()?;
            let secs = u64::try_from(m.ctime()).ok()?;
            let nanos = u32::try_from(m.ctime_nsec()).ok()?;
            let changed = std::time::Duration::new(secs, nanos).as_secs_f64() * 1000.0;
            Some(changed.max(metadata(path).ok()?.modified_ms.unwrap_or(0.0)))
        }
        #[cfg(not(unix))]
        {
            metadata(path).ok()?.modified_ms
        }
    }

    pub fn read_dir(path: &Path) -> io::Result<Vec<Entry>> {
        std::fs::read_dir(path)?
            .map(|entry| {
                let entry = entry?;
                Ok(Entry {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    is_dir: entry.file_type()?.is_dir(),
                })
            })
            .collect()
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use super::*;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicI32, Ordering};

    /// **One call into the page's storage**, as it sits in the shared memory
    /// for the file worker to read and answer: the calling thread fills it,
    /// hands its address to the bridge and waits on `state` until the worker
    /// sets it. The layout is the file worker's to read
    /// (`clients/web/src/gui/apps-files.ts`): `repr(C)`, every field four or
    /// eight bytes, in this order.
    #[repr(C)]
    #[derive(Debug)]
    pub struct Request {
        /// [`PENDING`] until the worker answers, then [`DONE`].
        pub state: AtomicI32,
        /// What to do ([`Op`]).
        pub op: u32,
        /// The file it is done to, for a call on an open one.
        pub handle: u32,
        /// How many bytes a read or a write moves.
        pub len: u32,
        /// Where they are in the memory.
        pub buf: u32,
        /// The path, UTF-8, and its length; then a rename's target.
        pub path: u32,
        pub path_len: u32,
        pub path2: u32,
        pub path2_len: u32,
        /// Where in the file a read or a write starts.
        pub at: f64,
        /// What came back: bytes moved, a handle, a length; negative when it
        /// failed, with the reason in `error`.
        pub result: f64,
        /// A metadata's modification time, or a negative number.
        pub modified: f64,
        /// A metadata's kind: 1 for a directory.
        pub is_dir: u32,
        /// Why it failed, UTF-8, written into `error` up to `error_cap`.
        pub error: u32,
        pub error_cap: u32,
        pub error_len: u32,
    }

    /// A request not answered yet.
    pub const PENDING: i32 = 0;
    /// A request answered.
    pub const DONE: i32 = 1;

    impl Request {
        /// The request answered with `result`.
        pub fn answered(&mut self, result: f64) {
            self.result = result;
            self.state.store(DONE, Ordering::Release);
        }

        /// The text of `len` bytes at `ptr`, which a field of this names.
        ///
        /// # Safety
        /// The request is one being answered, and what it points at is held by
        /// the call that made it.
        pub unsafe fn text(&self, ptr: u32, len: u32) -> String {
            if len == 0 {
                return String::new();
            }
            // SAFETY: the caller's
            let bytes = unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) };
            String::from_utf8_lossy(bytes).into_owned()
        }

        /// The bytes a read fills or a write takes.
        ///
        /// # Safety
        /// As [`Self::text`]; a write's are only read.
        pub unsafe fn bytes<'a>(&self) -> &'a mut [u8] {
            if self.len == 0 {
                return &mut [];
            }
            // SAFETY: the caller's
            unsafe { std::slice::from_raw_parts_mut(self.buf as *mut u8, self.len as usize) }
        }
    }

    /// What a [`Request`] asks of the page's storage.
    #[repr(u32)]
    #[derive(Clone, Copy, Debug)]
    pub enum Op {
        Open = 1,
        Create = 2,
        Read = 3,
        Write = 4,
        Len = 5,
        Close = 6,
        Rename = 7,
        RemoveFile = 8,
        RemoveDir = 9,
        RemoveDirAll = 10,
        CreateDir = 11,
        CreateDirAll = 12,
        Metadata = 13,
        ReadDir = 14,
        /// A new folder under `path` named after `path2`, held by a Web Lock
        /// of the page's; its name comes back in `buf`.
        HoldNew = 15,
        /// The Web Lock on the folder at `path` let go of.
        Release = 16,
        /// The working folders under `path` no tab holds, as [`Op::ReadDir`]
        /// lists a folder.
        Unheld = 17,
    }

    impl Op {
        /// The one a request's number names.
        pub fn of(number: u32) -> Option<Op> {
            const ALL: [Op; 17] = [
                Op::Open,
                Op::Create,
                Op::Read,
                Op::Write,
                Op::Len,
                Op::Close,
                Op::Rename,
                Op::RemoveFile,
                Op::RemoveDir,
                Op::RemoveDirAll,
                Op::CreateDir,
                Op::CreateDirAll,
                Op::Metadata,
                Op::ReadDir,
                Op::HoldNew,
                Op::Release,
                Op::Unheld,
            ];
            ALL.into_iter().find(|op| *op as u32 == number)
        }
    }

    /// **What carries a request to the page's storage and waits for its
    /// answer**: the host's ([`set_bridge`]), or the files held in memory
    /// (`platform::mirror`). Called on a worker; it answers an error itself on
    /// a thread that cannot wait.
    pub type Bridge = fn(&mut Request) -> io::Result<()>;

    static BRIDGE: OnceLock<Bridge> = OnceLock::new();

    /// **How a page's threads reach its storage**, from now on: the host's
    /// applications' build registers it. The first one stays.
    pub fn set_bridge(bridge: Bridge) {
        let _ = BRIDGE.set(bridge);
    }

    /// An open file of the page's storage: the file worker's handle on it,
    /// and where this one reads and writes next.
    #[derive(Debug)]
    pub struct File {
        handle: u32,
        pub(super) position: u64,
    }

    impl Drop for File {
        fn drop(&mut self) {
            let _ = call(Op::Close, |r| r.handle = self.handle);
        }
    }

    /// One request made and answered; the answer's `result` when it is not
    /// negative, its reason otherwise.
    fn call(op: Op, fill: impl FnOnce(&mut Request)) -> io::Result<Request> {
        let bridge = BRIDGE.get().ok_or_else(|| {
            io::Error::new(io::ErrorKind::Unsupported, "this page has no file storage")
        })?;
        let mut error = vec![0u8; 512];
        let mut request = Request {
            state: AtomicI32::new(PENDING),
            op: op as u32,
            handle: 0,
            len: 0,
            buf: 0,
            path: 0,
            path_len: 0,
            path2: 0,
            path2_len: 0,
            at: 0.0,
            result: 0.0,
            modified: -1.0,
            is_dir: 0,
            error: error.as_mut_ptr() as u32,
            error_cap: error.len() as u32,
            error_len: 0,
        };
        fill(&mut request);
        bridge(&mut request)?;
        if request.state.load(Ordering::Acquire) != DONE {
            return Err(io::Error::other("the page's storage did not answer"));
        }
        if request.result < 0.0 {
            let len = (request.error_len as usize).min(error.len());
            let reason = String::from_utf8_lossy(&error[..len]).into_owned();
            let kind = match request.result as i64 {
                -2 => io::ErrorKind::NotFound,
                -3 => io::ErrorKind::AlreadyExists,
                -4 => io::ErrorKind::DirectoryNotEmpty,
                _ => io::ErrorKind::Other,
            };
            return Err(io::Error::new(kind, reason));
        }
        Ok(request)
    }

    /// The path as the page's storage names it: `/`-separated, from its root.
    fn named(path: &Path) -> String {
        path.to_string_lossy().trim_start_matches('/').to_string()
    }

    /// `op` on `path`, the path held in place for the call.
    fn on_path(op: Op, path: &Path, fill: impl FnOnce(&mut Request)) -> io::Result<Request> {
        let name = named(path);
        call(op, |r| {
            r.path = name.as_ptr() as u32;
            r.path_len = name.len() as u32;
            fill(r);
        })
    }

    pub fn open(path: &Path) -> io::Result<File> {
        let answer = on_path(Op::Open, path, |_| {})?;
        Ok(File {
            handle: answer.result as u32,
            position: 0,
        })
    }

    pub fn create(path: &Path) -> io::Result<File> {
        let answer = on_path(Op::Create, path, |_| {})?;
        Ok(File {
            handle: answer.result as u32,
            position: 0,
        })
    }

    /// A file of the page's storage is read and written through the one
    /// handle an open gives.
    pub fn edit(path: &Path) -> io::Result<File> {
        open(path)
    }

    pub fn len(file: &File) -> io::Result<u64> {
        Ok(call(Op::Len, |r| r.handle = file.handle)?.result as u64)
    }

    /// An empty file where nothing is, or `AlreadyExists`. The storage has no
    /// one call for it: the two asks are apart, and another tab may come
    /// between them.
    pub fn create_new(path: &Path) -> io::Result<()> {
        if metadata(path).is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        create(path).map(drop)
    }

    /// The page's storage has no links.
    pub fn followed(path: &Path) -> PathBuf {
        path.to_path_buf()
    }

    /// The page's storage holds files and folders alone, and takes a file in
    /// any folder it has.
    pub fn stand_in(at: &Path, _target: &Path) -> io::Result<Option<File>> {
        create(at).map(Some)
    }

    /// Every write is the storage's as it is made.
    pub fn sync(_file: &File) -> io::Result<()> {
        Ok(())
    }

    pub fn read_at(file: &File, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        let answer = call(Op::Read, |r| {
            r.handle = file.handle;
            r.at = at as f64;
            r.buf = buf.as_mut_ptr() as u32;
            r.len = buf.len() as u32;
        })?;
        Ok(answer.result as usize)
    }

    pub fn write_at(file: &File, at: u64, buf: &[u8]) -> io::Result<usize> {
        let answer = call(Op::Write, |r| {
            r.handle = file.handle;
            r.at = at as f64;
            r.buf = buf.as_ptr() as u32;
            r.len = buf.len() as u32;
        })?;
        let wrote = answer.result as usize;
        if wrote == 0 && !buf.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::StorageFull,
                "the page's storage is full",
            ));
        }
        Ok(wrote)
    }

    pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
        let target = named(to);
        on_path(Op::Rename, from, |r| {
            r.path2 = target.as_ptr() as u32;
            r.path2_len = target.len() as u32;
        })
        .map(drop)
    }

    /// The storage keeps no permissions, and every write is its own.
    pub fn rename_as(from: &Path, to: &Path) -> io::Result<()> {
        rename(from, to)
    }

    /// A file of the storage has one name.
    pub fn link(_from: &Path, _to: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn remove_file(path: &Path) -> io::Result<()> {
        on_path(Op::RemoveFile, path, |_| {}).map(drop)
    }

    pub fn remove_dir(path: &Path) -> io::Result<()> {
        on_path(Op::RemoveDir, path, |_| {}).map(drop)
    }

    pub fn remove_dir_all(path: &Path) -> io::Result<()> {
        on_path(Op::RemoveDirAll, path, |_| {}).map(drop)
    }

    pub fn create_dir(path: &Path) -> io::Result<()> {
        on_path(Op::CreateDir, path, |_| {}).map(drop)
    }

    pub fn create_dir_all(path: &Path) -> io::Result<()> {
        on_path(Op::CreateDirAll, path, |_| {}).map(drop)
    }

    pub fn metadata(path: &Path) -> io::Result<Metadata> {
        let answer = on_path(Op::Metadata, path, |_| {})?;
        Ok(Metadata {
            len: answer.result as u64,
            modified_ms: (answer.modified >= 0.0).then_some(answer.modified),
            is_dir: answer.is_dir == 1,
        })
    }

    /// When what is at `path` was put there: the storage says only when it
    /// was written.
    pub fn placed_ms(_path: &Path) -> Option<f64> {
        None
    }

    /// **A new folder under `root`, named after `name`, made and held** by
    /// a Web Lock of the page's, which the browser lets go of when the tab
    /// goes however it goes. Answers the folder's path.
    pub fn hold_new(root: &Path, name: &str) -> io::Result<String> {
        let mut buf = vec![0u8; 512];
        let answer = on_path(Op::HoldNew, root, |r| {
            r.path2 = name.as_ptr() as u32;
            r.path2_len = name.len() as u32;
            r.buf = buf.as_mut_ptr() as u32;
            r.len = buf.len() as u32;
        })?;
        let len = (answer.result as usize).min(buf.len());
        Ok(String::from_utf8_lossy(&buf[..len]).into_owned())
    }

    /// Lets go of the Web Lock on the folder at `path`.
    pub fn release(path: &Path) -> io::Result<()> {
        on_path(Op::Release, path, |_| {}).map(drop)
    }

    /// The names of the working folders under `root` no tab holds.
    pub fn unheld(root: &Path) -> io::Result<Vec<String>> {
        let listed = listed(Op::Unheld, root)?;
        Ok(listed.into_iter().map(|entry| entry.name).collect())
    }

    /// The entries of a directory, which the file worker writes as lines,
    /// each a name after `d ` or `f `: asked again with room for all of them
    /// when they did not fit.
    pub fn read_dir(path: &Path) -> io::Result<Vec<Entry>> {
        listed(Op::ReadDir, path)
    }

    /// What `op` lists of the directory at `path`.
    fn listed(op: Op, path: &Path) -> io::Result<Vec<Entry>> {
        let mut room = 1 << 14;
        loop {
            let mut buf = vec![0u8; room];
            let answer = on_path(op, path, |r| {
                r.buf = buf.as_mut_ptr() as u32;
                r.len = buf.len() as u32;
            })?;
            let needed = answer.result as usize;
            if needed > room {
                room = needed;
                continue;
            }
            return Ok(String::from_utf8_lossy(&buf[..needed])
                .lines()
                .filter_map(|line| {
                    let (kind, name) = line.split_at_checked(2)?;
                    Some(Entry {
                        name: name.to_string(),
                        is_dir: kind == "d ",
                    })
                })
                .collect());
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use imp::{Bridge, DONE, Op, PENDING, Request, hold_new, release, set_bridge, unheld};

/// **An open file**, read, written and sought as a `std::fs::File` is.
#[derive(Debug)]
pub struct File(imp::File);

impl File {
    /// Opens the file at `path` to read.
    pub fn open(path: impl AsRef<Path>) -> io::Result<File> {
        imp::open(path.as_ref()).map(File)
    }

    /// Creates the file at `path` to write, emptying one that is there.
    pub fn create(path: impl AsRef<Path>) -> io::Result<File> {
        imp::create(path.as_ref()).map(File)
    }

    /// **Opens the file at `path` to read and to write**, as it is: what
    /// adds to a file a writer has finished, in place.
    pub fn edit(path: impl AsRef<Path>) -> io::Result<File> {
        imp::edit(path.as_ref()).map(File)
    }

    /// Its length, in bytes.
    pub fn len(&self) -> io::Result<u64> {
        imp::len(&self.0)
    }

    /// Whether it holds nothing.
    pub fn is_empty(&self) -> io::Result<bool> {
        self.len().map(|len| len == 0)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Read for File {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.0.read(buf)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Write for File {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.0.flush()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Seek for File {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.0.0.seek(pos)
    }
}

#[cfg(target_arch = "wasm32")]
impl Read for File {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = imp::read_at(&self.0, self.0.position, buf)?;
        self.0.position += n as u64;
        Ok(n)
    }
}

#[cfg(target_arch = "wasm32")]
impl Write for File {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = imp::write_at(&self.0, self.0.position, buf)?;
        self.0.position += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        // every write is the storage's as it is made
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
impl Seek for File {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let to = match pos {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.0.position.checked_add_signed(by),
            SeekFrom::End(by) => self.len()?.checked_add_signed(by),
        };
        self.0.position =
            to.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "a seek before 0"))?;
        Ok(self.0.position)
    }
}

/// A temporary sibling of `path`, for a file written before it takes its
/// name. It carries this process's pid and a counter, so **two processes
/// sharing a directory never pick the same one**, and it is never a name a
/// user's file would have. It ends in `.tmp`, which
/// [`super::records::read_json_files`] skips.
pub fn temp_sibling(path: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Counted::Relaxed);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // a name is 255 bytes at most, and this one is longer than the file's
    let mut end = name.len().min(200);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    // a page has no process to name, and its tabs hardly share a write
    let process = if cfg!(target_arch = "wasm32") {
        0
    } else {
        std::process::id()
    };
    path.with_file_name(format!(".{}.{process}.{n}.tmp", &name[..end]))
}

/// The names this process took with [`claim`] and has not written yet.
static CLAIMED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn claimed() -> std::sync::MutexGuard<'static, BTreeSet<PathBuf>> {
    CLAIMED.lock().unwrap_or_else(|e| e.into_inner())
}

/// **Takes a name for a file to be written**: `name` in `folder`, or the
/// first numbered after it that is free (`take-2.wav`), made there and then as
/// an empty file, so nobody else, in this process or in another, is given the
/// same one while it waits to be written. What writes it goes over the empty
/// file; a name that is not to be written after all is given back
/// ([`unclaim`]), which a [`Whole`] let go before its end does itself.
///
/// The folder is made when it is not there.
///
/// # Errors
///
/// What the platform says of the folder or of the file, other than that one is
/// there already.
pub fn claim(folder: impl AsRef<Path>, name: &str) -> io::Result<PathBuf> {
    let folder = folder.as_ref();
    create_dir_all(folder)?;
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    let mut n = 1;
    loop {
        let path = folder.join(match n {
            1 => name.to_string(),
            n => format!("{stem}-{n}{extension}"),
        });
        match claim_at(&path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            taken => return taken.map(|()| path),
        }
    }
}

/// [`claim`] of exactly `path`, in a folder that is there.
///
/// # Errors
///
/// `AlreadyExists` where something is there, and what the platform says.
pub fn claim_at(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    imp::create_new(path)?;
    claimed().insert(path.to_path_buf());
    Ok(())
}

/// **Gives a name back**: the empty file [`claim`] made at `path` is removed.
/// Nothing is done for a path this process did not take, or for one that was
/// written since.
pub fn unclaim(path: impl AsRef<Path>) {
    let path = path.as_ref();
    if claimed().remove(path) && metadata(path).is_ok_and(|m| !m.is_dir && m.len == 0) {
        let _ = imp::remove_file(path);
    }
}

/// **Names taken together** ([`claim`]), given back unless they are kept: what
/// is planned takes the names of all it writes, and a plan that fails half way
/// leaves no empty file.
#[derive(Debug, Default)]
pub struct Claims(Vec<PathBuf>);

impl Claims {
    /// [`claim`], with the others.
    ///
    /// # Errors
    ///
    /// As [`claim`]'s.
    pub fn claim(&mut self, folder: impl AsRef<Path>, name: &str) -> io::Result<PathBuf> {
        let path = claim(folder, name)?;
        self.0.push(path.clone());
        Ok(path)
    }

    /// The names are to be written: they stay taken.
    pub fn keep(mut self) {
        self.0.clear();
    }
}

impl Drop for Claims {
    fn drop(&mut self) {
        for path in &self.0 {
            unclaim(path);
        }
    }
}

/// **A file written whole or not at all.** What is written goes to a
/// temporary sibling, which takes the file's name at [`Whole::finish`]: until
/// then whatever was at the path is as it was, and a writer dropped before
/// (an error, a full disk, a render called off) leaves it so and takes its
/// temporary with it. A link is followed, so what it names is what is
/// replaced, and the replaced file's permissions are kept.
///
/// Every file that replaces one somebody may have is written with this, or
/// with [`write()`] or [`copy`], which are over it. A recording is not: a
/// process that dies under it has to leave what was recorded where it was
/// asked for ([`Whole::in_place`]).
#[derive(Debug)]
pub struct Whole {
    /// `None` once finished.
    file: Option<File>,
    /// The temporary, or the target itself for a file written in place.
    at: PathBuf,
    target: PathBuf,
}

impl Whole {
    /// Starts the file that will be at `path`.
    pub fn create(path: impl AsRef<Path>) -> io::Result<Whole> {
        let target = imp::followed(path.as_ref());
        let at = temp_sibling(&target);
        match imp::stand_in(&at, &target)? {
            Some(file) => Ok(Whole {
                file: Some(File(file)),
                at,
                target,
            }),
            None => Whole::in_place(target),
        }
    }

    /// The file at `path` written where it is, emptied first: what a
    /// recording is, and what can only be written so.
    pub fn in_place(path: impl AsRef<Path>) -> io::Result<Whole> {
        let path = path.as_ref().to_path_buf();
        Ok(Whole {
            file: Some(File::create(&path)?),
            at: path.clone(),
            target: path,
        })
    }

    /// **The file takes its name.** One that replaces another reaches the
    /// disk first, so a machine that stops leaves the one or the other.
    pub fn finish(self) -> io::Result<()> {
        // a name taken for it holds nothing to lose
        let replaces =
            self.at != self.target && !claimed().contains(&self.target) && exists(&self.target);
        self.named(replaces)
    }

    /// [`Whole::finish`], the disk waited for or not.
    pub(super) fn named(mut self, sync: bool) -> io::Result<()> {
        let mut file = self.file.take().expect("a file finished once");
        let written = file
            .flush()
            .and_then(|()| if sync { imp::sync(&file.0) } else { Ok(()) });
        // closed before it is moved
        drop(file);
        if self.at == self.target {
            claimed().remove(&self.target);
            return written;
        }
        let named = written.and_then(|()| imp::rename(&self.at, &self.target));
        if named.is_err() {
            let _ = imp::remove_file(&self.at);
            unclaim(&self.target);
        } else {
            claimed().remove(&self.target);
        }
        named
    }

    fn file(&mut self) -> &mut File {
        self.file.as_mut().expect("a file not finished")
    }
}

impl Drop for Whole {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            drop(file);
            if self.at != self.target {
                let _ = imp::remove_file(&self.at);
            }
            unclaim(&self.target);
        }
    }
}

impl Write for Whole {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.file().write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file().flush()
    }
}

impl Seek for Whole {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file().seek(pos)
    }
}

/// The whole of the file at `path`.
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let len = usize::try_from(file.len().unwrap_or(0)).unwrap_or(usize::MAX);
    let mut bytes = super::memory::vec_for(len)
        .map_err(|why| io::Error::new(io::ErrorKind::OutOfMemory, why))?;
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Writes `bytes` as the file at `path`, replacing what was there once they
/// are whole ([`Whole`]): a write that fails leaves it as it was.
pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    let mut file = Whole::create(path)?;
    file.write_all(bytes.as_ref())?;
    file.finish()
}

/// Moves the file at `from` to `to`, over whatever is there.
pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    imp::rename(from.as_ref(), to.as_ref())
}

/// **Puts the file at `from` where the one at `to` is, which goes on at
/// `held`**: what a save over a file that is still read does. The file at `to`
/// is there, the old one or the new one whole, at every moment, so a process
/// that dies in the middle of it loses neither: the old one is kept first and
/// replaced after, never moved away and waited for. It keeps its permissions,
/// and a link at `to` is followed.
///
/// `held` is a second name of the same file where both are on one filesystem,
/// and a copy where they are not, as a working folder and a file on another
/// disk are not.
pub fn replace(
    from: impl AsRef<Path>,
    to: impl AsRef<Path>,
    held: impl AsRef<Path>,
) -> io::Result<()> {
    let (from, to, held) = (from.as_ref(), imp::followed(to.as_ref()), held.as_ref());
    // a file that can only be written in place is the same file at every name
    // of it, so it is kept as a copy
    let at = temp_sibling(&to);
    let named = imp::stand_in(&at, &to)?.is_some();
    if named {
        imp::remove_file(&at)?;
    }
    // what an attempt that failed left
    let _ = imp::remove_file(held);
    if !(named && imp::link(&to, held).is_ok()) {
        copy(&to, held)?;
    }
    let put = || {
        if named && imp::rename_as(from, &to).is_ok() {
            return Ok(());
        }
        copy(from, &to)?;
        imp::remove_file(from)
    };
    let Err(e) = put() else {
        return Ok(());
    };
    // written in place and not to the end: what was there goes back
    if !named && let Err(back) = copy(held, &to) {
        let held = held.display();
        return Err(io::Error::new(
            e.kind(),
            format!("{e}; what was there is at {held}: {back}"),
        ));
    }
    let _ = imp::remove_file(held);
    Err(e)
}

/// **The file at `from`, copied to `to`**, a piece at a time so a file of
/// any length never sits in memory ([`Whole`]): a copy that fails leaves
/// `to` and `from` as they were.
pub fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    let mut source = File::open(from)?;
    let mut copy = Whole::create(to)?;
    let mut piece = vec![0u8; 1 << 20];
    loop {
        match source.read(&mut piece)? {
            0 => return copy.finish(),
            read => copy.write_all(&piece[..read])?,
        }
    }
}

/// **A file held open for what it holds**, so its contents are there still
/// once its name is not: moved, renamed or deleted by another program. The
/// page's storage reads a file by its name, so there it holds nothing.
#[derive(Clone, Debug, Default)]
pub struct Kept(#[cfg(not(target_arch = "wasm32"))] Option<std::sync::Arc<std::fs::File>>);

impl Kept {
    /// The file at `path`, held; one that cannot be opened holds nothing.
    #[must_use]
    pub fn of(path: impl AsRef<Path>) -> Kept {
        #[cfg(not(target_arch = "wasm32"))]
        return Kept(std::fs::File::open(path).ok().map(std::sync::Arc::new));
        #[cfg(target_arch = "wasm32")]
        {
            let _ = path;
            Kept()
        }
    }

    /// Whether it holds anything to put back.
    #[must_use]
    pub fn holds(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.0.is_some();
        #[cfg(target_arch = "wasm32")]
        false
    }

    /// **The file put back at `path`**, whole and with its own date, the
    /// folders above it made where they went too. A file that is there by then
    /// is left as it is.
    ///
    /// # Errors
    /// When its contents are not to be had any more, or cannot be written.
    pub fn put_back(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        if exists(path) {
            return Ok(());
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(held) = &self.0 {
            make_room(path)?;
            let mut from = held.try_clone()?;
            from.seek(SeekFrom::Start(0))?;
            let mut whole = Whole::create(path)?;
            let mut piece = vec![0u8; 1 << 20];
            loop {
                match from.read(&mut piece)? {
                    0 => break,
                    read => whole.write_all(&piece[..read])?,
                }
            }
            whole.finish()?;
            // its date tells it is the same file, which a look at it asks
            if let Ok(modified) = held.metadata().and_then(|m| m.modified()) {
                let put = std::fs::File::options().write(true).open(path)?;
                let _ = put.set_modified(modified);
            }
            return Ok(());
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "what it held is gone with it",
        ))
    }
}

/// Two are the same when they hold the same open file.
impl PartialEq for Kept {
    fn eq(&self, other: &Self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return match (&self.0, &other.0) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        #[cfg(target_arch = "wasm32")]
        {
            let _ = other;
            true
        }
    }
}

/// Makes the folders above `path` that are not there.
pub fn make_room(path: impl AsRef<Path>) -> io::Result<()> {
    match path.as_ref().parent() {
        Some(folder) if !folder.as_os_str().is_empty() && !exists(folder) => create_dir_all(folder),
        _ => Ok(()),
    }
}

/// Removes the file at `path`.
pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    imp::remove_file(path.as_ref())
}

/// Removes the empty directory at `path`.
pub fn remove_dir(path: impl AsRef<Path>) -> io::Result<()> {
    imp::remove_dir(path.as_ref())
}

/// Removes the directory at `path` and what it holds.
pub fn remove_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    imp::remove_dir_all(path.as_ref())
}

/// Makes the directory at `path`; the one above must be there.
pub fn create_dir(path: impl AsRef<Path>) -> io::Result<()> {
    imp::create_dir(path.as_ref())
}

/// Makes the directory at `path` and every one above it.
pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    imp::create_dir_all(path.as_ref())
}

/// What is known of the file or directory at `path`.
pub fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    imp::metadata(path.as_ref())
}

/// **Which file is at `path`**: a number that is another for a file written
/// anew or put in its place, made of its length and of when it was last
/// written; 0 where nothing is, or where the platform does not say when. What
/// a reader that keeps something of a file keeps it under. At most 53 bits, so
/// it crosses JSON whole.
pub fn version(path: impl AsRef<Path>) -> u64 {
    let Ok(Metadata {
        len,
        modified_ms: Some(at),
        ..
    }) = metadata(path)
    else {
        return 0;
    };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in len.to_le_bytes().into_iter().chain(at.to_le_bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (hash >> 11).max(1)
}

/// **Whether the file at `made` was made of the one at `of` as it is now**:
/// both there, and `made` written since. A file put in place with the date of
/// an older one counts from when it was put there, where the platform says, and
/// so do the two of them in a folder copied whole with its dates.
pub fn made_since(made: impl AsRef<Path>, of: impl AsRef<Path>) -> bool {
    let made_path = made.as_ref();
    let (Ok(made), Ok(source)) = (metadata(made_path), metadata(of.as_ref())) else {
        return false;
    };
    let source_at = imp::placed_ms(of.as_ref()).or(source.modified_ms);
    let made_at = imp::placed_ms(made_path).or(made.modified_ms);
    match (made_at, source_at) {
        (Some(made), Some(source)) => made >= source,
        _ => true,
    }
}

/// Whether anything is at `path`.
pub fn exists(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok()
}

/// The entries of the directory at `path`.
pub fn read_dir(path: impl AsRef<Path>) -> io::Result<Vec<Entry>> {
    imp::read_dir(path.as_ref())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// **A name is taken as it is chosen**, numbered past what is there, and
    /// one that is not written is given back; what was there is never touched.
    #[test]
    fn a_name_is_taken_before_it_is_written() {
        let dir = std::env::temp_dir().join(format!("files-claim-{}", std::process::id()));
        let audio = dir.join("audio");
        let first = claim(&audio, "take.wav").unwrap();
        assert_eq!(first, audio.join("take.wav"));
        assert_eq!(metadata(&first).unwrap().len, 0);
        // as another process finds it
        let second = claim(&audio, "take.wav").unwrap();
        assert_eq!(second, audio.join("take-2.wav"));
        // written over, it is nobody's to give back
        write(&first, b"sound").unwrap();
        unclaim(&first);
        assert_eq!(read(&first).unwrap(), b"sound");
        // a write let go before its end gives the name back
        drop(Whole::create(&second).unwrap());
        assert!(!exists(&second));
        // a plan that fails gives back all it took
        let mut claims = Claims::default();
        let third = claims.claim(&audio, "take.wav").unwrap();
        drop(claims);
        assert!(!exists(&third));
        let mut claims = Claims::default();
        let kept = claims.claim(&audio, "take.wav").unwrap();
        claims.keep();
        assert!(exists(&kept));
        // an empty file this process did not make is a reader's
        let theirs = audio.join("theirs.wav");
        std::fs::write(&theirs, b"").unwrap();
        unclaim(&theirs);
        drop(Whole::create(&theirs).unwrap());
        assert!(exists(&theirs));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// **A file written anew, or put in the place of another with an older
    /// date, is another version**, and what was made of the one before was not
    /// made of it.
    #[test]
    fn a_file_replaced_is_another_version() {
        let dir = std::env::temp_dir().join(format!("files-version-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (take, made) = (dir.join("take.wav"), dir.join("take.peaks"));
        assert_eq!(version(&take), 0);
        std::fs::write(&take, b"one").unwrap();
        std::fs::write(&made, b"of one").unwrap();
        let one = version(&take);
        assert!(one != 0 && one == version(&take) && one < 1 << 53);
        assert!(made_since(&made, &take));
        std::thread::sleep(std::time::Duration::from_millis(20));
        let old = dir.join("old.wav");
        std::fs::write(&old, b"two").unwrap();
        let year = std::time::Duration::from_secs(365 * 24 * 3600);
        let was = std::time::SystemTime::now() - year;
        let file = std::fs::File::options().write(true).open(&old).unwrap();
        file.set_modified(was).unwrap();
        drop(file);
        std::fs::rename(&old, &take).unwrap();
        assert_ne!(version(&take), one);
        #[cfg(unix)]
        assert!(!made_since(&made, &take));
        assert!(!made_since(dir.join("none"), &take));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// **A file replaced goes on where it is kept**, and one that cannot be
    /// replaced is where it was, with nothing kept.
    #[test]
    fn a_file_replaced_goes_on_where_it_is_kept() {
        let dir = scratch("replace");
        let path = |name: &str| dir.join(name);
        std::fs::write(path("take"), b"the take").unwrap();
        // what an attempt that failed left
        std::fs::write(path("held"), b"half").unwrap();
        assert!(replace(path("no-render"), path("take"), path("held")).is_err());
        assert_eq!(std::fs::read(path("take")).unwrap(), b"the take");
        assert_eq!(names(&dir), ["take"]);
        std::fs::write(path("render"), b"saved").unwrap();
        replace(path("render"), path("take"), path("held")).unwrap();
        assert_eq!(std::fs::read(path("take")).unwrap(), b"saved");
        assert_eq!(std::fs::read(path("held")).unwrap(), b"the take");
        assert_eq!(names(&dir), ["held", "take"]);
        // what is kept is not the file any more: writing one leaves the other
        std::fs::write(path("take"), b"by another program").unwrap();
        assert_eq!(std::fs::read(path("held")).unwrap(), b"the take");
        // a copy leaves what it copied where it was
        copy(path("take"), path("copied")).unwrap();
        assert_eq!(names(&dir), ["copied", "held", "take"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// An empty folder of the test's own.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("clausters-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The names a folder holds, in order.
    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = read_dir(dir).unwrap().into_iter().map(|e| e.name).collect();
        names.sort();
        names
    }

    /// **What was at a path stays until the file that replaces it is whole**,
    /// and a writer that does not get there leaves nothing else behind.
    #[test]
    fn a_file_not_finished_leaves_the_one_there_as_it_was() {
        let dir = scratch("whole");
        let path = dir.join("take.wav");
        std::fs::write(&path, b"the take").unwrap();
        // a file of the user's under a name a writer might have picked
        std::fs::write(dir.join("take.wav.writing"), b"theirs").unwrap();
        let mut half = Whole::create(&path).unwrap();
        half.write_all(b"ha").unwrap();
        half.flush().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"the take");
        drop(half);
        assert_eq!(std::fs::read(&path).unwrap(), b"the take");
        let mut whole = Whole::create(&path).unwrap();
        whole.write_all(b"one new").unwrap();
        whole.finish().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"one new");
        assert_eq!(names(&dir), ["take.wav", "take.wav.writing"]);
        assert!(write(dir.join("no-folder/x"), b"").is_err());
        // a name as long as a name can be
        let long = dir.join("n".repeat(255));
        write(&long, b"1").unwrap();
        write(&long, b"2").unwrap();
        assert_eq!(std::fs::read(&long).unwrap(), b"2");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// **A link is followed and stays a link, the permissions stay, and a
    /// file that may not be written is refused**; what is not a file is
    /// written where it is.
    #[cfg(unix)]
    #[test]
    fn a_file_replaced_keeps_its_link_and_its_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = scratch("links");
        std::fs::create_dir(dir.join("archive")).unwrap();
        let (real, link) = (dir.join("archive/take.wav"), dir.join("take.wav"));
        std::fs::write(&real, b"old").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
        symlink("archive/take.wav", &link).unwrap();
        write(&link, b"new").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(std::fs::read(&real).unwrap(), b"new");
        let mode = std::fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        // what a save over the file a list reads does: the new one takes its
        // place, at the link's end
        std::fs::write(dir.join("rendered"), b"saved").unwrap();
        replace(dir.join("rendered"), &link, dir.join("original")).unwrap();
        assert_eq!(std::fs::read(dir.join("original")).unwrap(), b"new");
        let mode = std::fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(std::fs::read(&real).unwrap(), b"saved");
        // read-only, which says not to write it (but to root)
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o440)).unwrap();
        if std::fs::OpenOptions::new().write(true).open(&real).is_err() {
            assert!(write(&link, b"over").is_err());
            assert_eq!(std::fs::read(&real).unwrap(), b"saved");
            // a folder that takes no new file still has its own written
            let (folder, file) = (dir.join("shut"), dir.join("shut/a"));
            std::fs::create_dir(&folder).unwrap();
            std::fs::write(&file, b"a").unwrap();
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
            write(&file, b"b").unwrap();
            assert_eq!(std::fs::read(&file).unwrap(), b"b");
            std::fs::write(dir.join("rendered"), b"c").unwrap();
            replace(dir.join("rendered"), &file, dir.join("kept")).unwrap();
            assert_eq!(std::fs::read(&file).unwrap(), b"c");
            assert_eq!(std::fs::read(dir.join("kept")).unwrap(), b"b");
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        write("/dev/null", b"nowhere").unwrap();
        assert!(!std::fs::metadata("/dev/null").unwrap().is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_is_written_read_sought_and_moved() {
        let dir = std::env::temp_dir().join(format!("clausters-files-{}", std::process::id()));
        let _ = remove_dir_all(&dir);
        create_dir_all(dir.join("a/b")).unwrap();
        let path = dir.join("a/b/take.bin");
        write(&path, b"0123456789").unwrap();
        let mut file = File::open(&path).unwrap();
        assert_eq!(file.len().unwrap(), 10);
        file.seek(SeekFrom::Start(4)).unwrap();
        let mut four = [0u8; 4];
        file.read_exact(&mut four).unwrap();
        assert_eq!(&four, b"4567");
        drop(file);
        let meta = metadata(&path).unwrap();
        assert_eq!((meta.len, meta.is_dir), (10, false));
        assert!(meta.modified_ms.is_some());
        rename(&path, dir.join("a/moved.bin")).unwrap();
        assert!(!exists(&path));
        let mut names: Vec<Entry> = read_dir(dir.join("a")).unwrap();
        names.sort_by(|x, y| x.name.cmp(&y.name));
        assert_eq!(
            names,
            vec![
                Entry {
                    name: "b".into(),
                    is_dir: true
                },
                Entry {
                    name: "moved.bin".into(),
                    is_dir: false
                }
            ]
        );
        assert_eq!(read(dir.join("a/moved.bin")).unwrap(), b"0123456789");
        remove_file(dir.join("a/moved.bin")).unwrap();
        remove_dir(dir.join("a/b")).unwrap();
        remove_dir_all(&dir).unwrap();
        assert!(!exists(&dir));
    }
}
