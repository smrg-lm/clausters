//! **Long samples with no header, read a span at a time**: a plot of
//! megabytes drawn as a take is, from a file and what is measured of it,
//! rather than held whole in the host's memory.
//!
//! A `signal` names its samples by a `path` or carries them in its message.
//! Past [`LONG_BYTES`] a view that draws only the span it shows asks for them
//! as [`Long`], and the host answers with a [`List`] of one part over the file
//! ([`raw_list`]): its summaries are made off the frame ([`super::measure`])
//! and its samples are read where a zoom shows them. What a message carried is
//! written to a file first and let go of.
//!
//! **What the host writes is its own and goes when nothing reads it**: each
//! file is in a [`Folder`] the front made for it alone, inside the host's
//! working folder, removed when the last list or view that names it is gone.
//! A file a client named stays the client's: nothing is written beside it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use clausters_document::file::{Part, SeamShape};
use clausters_document::parts::{TakeFile, Tree};
use clausters_document::{Lifetime, Range, SourceId, SourceRef};

use super::List;
use super::answer::Stat;

/// **The bytes of samples from which they are read from a file**: a quarter
/// of a million values. Under it they are read whole, which takes a few
/// milliseconds and a few megabytes.
pub const LONG_BYTES: u64 = 1 << 20;

/// What the samples a host writes are named in their folder.
pub(crate) const SAMPLES: &str = "samples.f32";

/// What their summary is named in its folder.
const PEAKS: &str = "samples.peaks";

/// **A folder the host made for what it writes of one signal**, removed when
/// nothing names it any more.
pub struct Folder {
    path: PathBuf,
    let_go: Option<LetGo>,
}

type LetGo = Box<dyn FnOnce(&Path) + Send + Sync>;

impl Folder {
    /// The folder at `path`, which `let_go` removes.
    pub fn new(path: PathBuf, let_go: impl FnOnce(&Path) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            path,
            let_go: Some(Box::new(let_go)),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The file `name` in it, as a list names a file.
    pub(crate) fn file(&self, name: &str) -> Arc<str> {
        self.path.join(name).to_string_lossy().into()
    }
}

impl std::fmt::Debug for Folder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Folder").field(&self.path).finish()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Some(let_go) = self.let_go.take() {
            let_go(&self.path);
        }
    }
}

/// Where long samples are.
#[derive(Debug, Clone, PartialEq)]
pub enum At {
    /// In the file a client named, or one the host wrote.
    File(PathBuf),
    /// In the message that carried them.
    Held(Arc<[f32]>),
}

/// **Samples a view would read a span at a time**, if there are enough of
/// them: what it asks for instead of the whole of them.
#[derive(Debug, Clone, PartialEq)]
pub struct Long {
    pub at: At,
    pub channels: usize,
    /// The rate the view was told, or 0.
    pub sample_rate: f64,
}

/// **What a front found of a file** a view named: its size and age, and the
/// folder it is in when the front brought it into one.
#[derive(Debug, Clone)]
pub struct Found {
    pub path: PathBuf,
    pub stat: Stat,
    pub folder: Option<Arc<Folder>>,
}

/// **What a list over samples with no header holds beside its parts**: the
/// samples not written yet, and the folders of what the host wrote.
#[derive(Debug)]
pub struct Raw {
    held: Mutex<Option<Arc<[f32]>>>,
    /// The samples' folder, when the host wrote them.
    pub(crate) source: Option<Arc<Folder>>,
    /// The folder of their summaries, which goes with the list.
    _beside: Arc<Folder>,
}

impl Raw {
    /// The samples still to be written to the list's file.
    pub(crate) fn held(&self) -> Option<Arc<[f32]>> {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The samples are in their file, and are held no longer.
    pub(crate) fn written(&self) {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// **Which writing of a file `stat` is of**: another number once the file is
/// another length or age.
fn version(stat: &Stat) -> u64 {
    let age = stat.modified.unwrap_or(0.0).to_bits();
    age.rotate_left(17) ^ stat.len | 1
}

/// **The list over `long`**, or `None` where there is too little of it, read
/// whole then. `found` is the file it names, `known` the lists made before,
/// one of which answers again while its file is as it was, and `folder` makes
/// a folder for what is written.
pub(crate) fn raw_list(
    long: &Long,
    found: Option<Found>,
    known: impl Iterator<Item = Arc<List>>,
    folder: impl Fn() -> Result<Arc<Folder>, String>,
) -> Result<Option<Arc<List>>, String> {
    let channels = long.channels.max(1);
    let width = channels as u64 * 4;
    let (path, bytes, version, held, source): (Arc<str>, _, _, _, _) = match (&long.at, found) {
        (At::Held(samples), _) => {
            let source = folder()?;
            let bytes = samples.len() as u64 * 4;
            let path = source.file(SAMPLES);
            (path, bytes, 1, Some(Arc::clone(samples)), Some(source))
        }
        (At::File(_), None) => return Ok(None),
        (At::File(_), Some(found)) => {
            // a list names its files in text
            let Some(path) = found.path.to_str() else {
                return Ok(None);
            };
            let version = version(&found.stat);
            (path.into(), found.stat.len, version, None, found.folder)
        }
    };
    let frames = bytes / width;
    if bytes < LONG_BYTES || frames == 0 {
        return Ok(None);
    }
    let same = |list: &Arc<List>| {
        list.raw.is_some()
            && list.sample_rate == long.sample_rate
            && list.files.values().all(|file| {
                file.path == path && file.version == version && file.channels == channels as u32
            })
    };
    if let Some(list) = known.into_iter().find(same) {
        return Ok(Some(list));
    }
    let beside = folder()?;
    let id = SourceId(0);
    let file = TakeFile {
        path,
        peaks: Some(beside.file(PEAKS)),
        channels: channels as u32,
        frames,
        rate: long.sample_rate,
        version,
    };
    let part = Part {
        source: SourceRef {
            source: id,
            lifetime: Lifetime::Temporary,
            generation: 0,
            range: Some(Range {
                start: 0,
                end: frames,
            }),
        },
        fade_in: 0,
        fade_out: 0,
        fade_in_shape: SeamShape::default(),
        fade_out_shape: SeamShape::default(),
        channels: None,
    };
    Ok(Some(Arc::new(List {
        channels,
        sample_rate: long.sample_rate,
        frames: frames as usize,
        tree: Tree::from_counted(vec![(part, frames)]),
        files: Arc::new(BTreeMap::from([(id, file)])),
        wire: None,
        raw: Some(Arc::new(Raw {
            held: Mutex::new(held),
            source,
            _beside: beside,
        })),
    })))
}
