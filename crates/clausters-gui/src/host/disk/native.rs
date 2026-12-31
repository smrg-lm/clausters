//! **The native front's answerer**: a thread of its own that reads the disk
//! as the answerer asks, so a cold read never holds a frame.
//!
//! What a front sends it is a message on a channel ([`NativeDisk`], the
//! front's [`DiskLink`]); what it answers goes back the way a server's reply
//! does, through the callback the front gave it, and is read by the same code.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use clausters_core::wire::osc::OscMessage;

use super::answer::{Answer, Answerer, Got, Need, Stat};
use super::build::{BuildOrder, not_made};
use super::long::Folder;
use super::measure::{MeasureOrder, Measuring};
use super::{DiskLink, List};
use crate::host::workspace::Workspace;

/// How many rounds of reading one ask may take before it is given up: the
/// shapes, then the blocks, then the answer, with room for a header read
/// again from a larger head.
const ROUNDS: usize = 6;

/// **The most threads a summary is made on**: past them a few minutes of a
/// take come no sooner, the reads of one file being what they wait on.
const MAKE_THREADS: usize = 8;

/// **How often an ask that waits for a summary is told how far it is.**
const PROGRESS_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

/// Files kept open at once.
const OPEN_FILES: usize = 32;

enum Order {
    Define(i32, Arc<List>),
    Forget(i32),
    Ask(OscMessage),
    /// The summary was written, or failed to be.
    Built(Box<BuildOrder>, bool),
    /// The file was measured, or was not.
    Measured(Box<MeasureOrder>, bool),
}

/// The front's way to the thread.
pub struct NativeDisk {
    orders: Sender<Order>,
    /// The host's working folder, which goes with the last folder made in
    /// it, and how many were made.
    work: Mutex<(Weak<Workspace>, u64)>,
}

impl NativeDisk {
    /// Starts the thread; `reply` takes each answer, on the thread.
    pub fn spawn(reply: impl Fn(OscMessage) + Send + 'static) -> Result<Self, String> {
        let (orders, rx) = channel();
        let (builds, to_build) = channel();
        let told = orders.clone();
        let measured = orders.clone();
        std::thread::Builder::new()
            .name("clausters-gui-spectra".into())
            .spawn(move || make_all(to_build, told))
            .map_err(|e| e.to_string())?;
        std::thread::Builder::new()
            .name("clausters-gui-disk".into())
            .spawn(move || serve(rx, builds, measured, reply))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            orders,
            work: Mutex::default(),
        })
    }
}

impl DiskLink for NativeDisk {
    fn define(&self, key: i32, list: Arc<List>) {
        let _ = self.orders.send(Order::Define(key, list));
    }

    fn forget(&self, key: i32) {
        let _ = self.orders.send(Order::Forget(key));
    }

    fn ask(&self, msg: OscMessage) {
        let _ = self.orders.send(Order::Ask(msg));
    }

    fn folder(&self) -> Result<Arc<Folder>, String> {
        let mut held = self.work.lock().unwrap_or_else(PoisonError::into_inner);
        let (work, made) = &mut *held;
        let work = match work.upgrade() {
            Some(work) => work,
            None => {
                let new = Workspace::create("plot").map_err(|e| e.to_string())?;
                let new = Arc::new(new);
                *work = Arc::downgrade(&new);
                new
            }
        };
        *made += 1;
        let path = work.path().join(made.to_string());
        std::fs::create_dir(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Folder::new(path, move |path| {
            // what could not go goes with the working folder it is in
            let _ = std::fs::remove_dir_all(path);
            drop(work);
        }))
    }
}

fn serve(
    orders: Receiver<Order>,
    builds: Sender<BuildOrder>,
    measured: Sender<Order>,
    reply: impl Fn(OscMessage),
) {
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    // the asks that wait for a summary being made, asked again as each is,
    // and told how far it is meanwhile
    let mut waiting: Vec<OscMessage> = Vec::new();
    let mut tell_at = std::time::Instant::now();
    let tell = |answerer: &Answerer, waiting: &[OscMessage]| {
        for msg in waiting {
            if let Some(told) = answerer.waiting_reply(msg) {
                reply(told);
            }
        }
    };
    loop {
        if !waiting.is_empty() && std::time::Instant::now() >= tell_at {
            tell(&answerer, &waiting);
            tell_at = std::time::Instant::now() + PROGRESS_EVERY;
        }
        let order = if waiting.is_empty() {
            orders.recv().ok()
        } else {
            let left = tell_at.saturating_duration_since(std::time::Instant::now());
            match orders.recv_timeout(left) {
                Ok(order) => Some(order),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => None,
            }
        };
        let Some(order) = order else {
            return;
        };
        let asks = match order {
            Order::Define(key, list) => {
                if list.is_raw() {
                    io.close();
                }
                answerer.define(key, list);
                for order in answerer.take_measures() {
                    measure_beside(order, &measured);
                }
                continue;
            }
            Order::Forget(key) => {
                io.close();
                answerer.forget(key);
                continue;
            }
            Order::Ask(msg) => vec![msg],
            Order::Built(order, made) => {
                answerer.built(&order, made);
                std::mem::take(&mut waiting)
            }
            Order::Measured(order, made) => {
                answerer.measured(&order, made);
                std::mem::take(&mut waiting)
            }
        };
        for msg in asks {
            match answer_or_wait(&mut answerer, &mut io, &msg) {
                Answered::Reply(answer) => reply(answer),
                Answered::Wait => {
                    // told at once, so its bar is up from the start
                    tell(&answerer, std::slice::from_ref(&msg));
                    // a view that moved and came back asks the same again
                    if !waiting.contains(&msg) {
                        waiting.push(msg);
                    }
                }
                Answered::Nothing => {}
            }
        }
        for order in answerer.take_builds() {
            let _ = builds.send(order);
        }
    }
}

/// **Measures what `order` names on a thread of its own**, which ends with it,
/// and tells the answerer's: a plot waits for it, and would wait for every
/// summary before it on the one thread those are made on.
fn measure_beside(order: MeasureOrder, told: &Sender<Order>) {
    let (order, tell) = (Box::new(order), told.clone());
    let kept = order.clone();
    let started = std::thread::Builder::new()
        .name("clausters-gui-measure".into())
        .spawn(move || {
            let made = measure(&order)
                .inspect_err(|e| {
                    if order.wanted().is_ok() {
                        crate::host::diag::warn!("{} not measured: {e}", order.source);
                    }
                })
                .is_ok();
            let _ = tell.send(Order::Measured(order, made));
        });
    if let Err(e) = started {
        crate::host::diag::warn!("{} not measured: {e}", kept.source);
        let _ = told.send(Order::Measured(kept, false));
    }
}

/// Writes the samples `order` still holds and measures them, or reads the
/// file and does, and writes the summaries.
pub(crate) fn measure(order: &MeasureOrder) -> Result<(), String> {
    let mut measuring = Measuring::new(order);
    match order.raw.held() {
        Some(samples) => {
            let named = |e: std::io::Error| format!("{}: {e}", order.source);
            let file = File::create(&*order.source).map_err(named)?;
            let mut file = std::io::BufWriter::new(file);
            for block in samples.chunks(1 << 16) {
                let bytes = clausters_core::wire::osc::sample_blob(block);
                file.write_all(&bytes).map_err(named)?;
            }
            file.flush().map_err(named)?;
            drop(file);
            while measuring.feed_held(&samples) {
                order.wanted()?;
            }
        }
        None => {
            let mut io = Disk::default();
            while let Some(need) = measuring.next_read() {
                order.wanted()?;
                if let Got::Bytes(bytes) = io.read(&need)? {
                    measuring.feed(&bytes);
                }
            }
        }
    }
    for (path, bytes) in measuring.finish()? {
        clausters_core::platform::files::write(&path, bytes).map_err(|e| format!("{path}: {e}"))?;
    }
    order.raw.written();
    Ok(())
}

/// **Makes the summaries the answerer hands over**, one after another, on a
/// thread of their own, so a file analyzed whole holds no answer back, and
/// tells the answerer's thread when each is written.
fn make_all(orders: Receiver<BuildOrder>, told: Sender<Order>) {
    // a stretch a core, leaving one to the frames and the answers
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get().saturating_sub(1))
        .clamp(1, MAKE_THREADS);
    while let Ok(order) = orders.recv() {
        let target = Arc::clone(&order.target);
        let made = Answerer::make(&order, threads, || {
            let mut io = Disk::default();
            move |need: &Need| io.read(need)
        })
        .and_then(|bytes| {
            clausters_core::platform::files::write(&*target, bytes)
                .map_err(|e| format!("{target}: {e}"))
        })
        .inspect_err(|e| not_made(&order, e))
        .is_ok();
        if made {
            crate::host::diag::info!("spectral summary made: {target}");
        }
        if told.send(Order::Built(Box::new(order), made)).is_err() {
            return;
        }
    }
}

/// What one ask came to, read through.
pub enum Answered {
    Reply(OscMessage),
    /// It waits for a summary being made ([`Answer::Wait`]).
    Wait,
    Nothing,
}

/// **One ask, read through to its answer**: the answerer is asked, what it
/// needs is read, and it is asked again. An ask that waits is no answer.
pub fn answer(answerer: &mut Answerer, io: &mut Disk, msg: &OscMessage) -> Option<OscMessage> {
    match answer_or_wait(answerer, io, msg) {
        Answered::Reply(reply) => Some(reply),
        Answered::Wait | Answered::Nothing => None,
    }
}

/// [`answer`], saying when the ask waits for a summary being made.
pub fn answer_or_wait(answerer: &mut Answerer, io: &mut Disk, msg: &OscMessage) -> Answered {
    for _ in 0..ROUNDS {
        match answerer.answer(msg) {
            Answer::Reply(reply) => return Answered::Reply(reply),
            Answer::None => return Answered::Nothing,
            Answer::Wait => return Answered::Wait,
            Answer::Need(needs) => {
                for need in needs {
                    let got = io.read(&need);
                    answerer.deliver(&need, got);
                }
            }
        }
    }
    crate::host::diag::warn!(
        "{}: still reading after {ROUNDS} rounds; given up",
        msg.addr
    );
    Answered::Nothing
}

/// The size and age of the file at `path`.
pub fn stat(path: &std::path::Path) -> Result<Stat, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64());
    Ok(Stat {
        len: meta.len(),
        modified,
    })
}

/// The disk, read at offsets, with the files last read kept open.
#[derive(Default)]
pub struct Disk {
    open: HashMap<Arc<str>, File>,
}

impl Disk {
    /// **Lets go of every file open**, which is opened again as it is read: a
    /// file removed while it is open keeps its room on the disk, and on some
    /// platforms keeps its folder from going.
    fn close(&mut self) {
        self.open.clear();
    }

    /// Reads what `need` names.
    pub fn read(&mut self, need: &Need) -> Result<Got, String> {
        match need {
            Need::Stat { path } => {
                // looked at anew: another file may be there than the one open
                self.open.remove(path);
                stat(std::path::Path::new(&**path)).map(Got::Stat)
            }
            Need::Read {
                path, offset, len, ..
            } => {
                if !self.open.contains_key(path) {
                    if self.open.len() >= OPEN_FILES {
                        self.open.clear();
                    }
                    let file = File::open(&**path).map_err(|e| format!("{path}: {e}"))?;
                    self.open.insert(Arc::clone(path), file);
                }
                let file = &self.open[path];
                let mut bytes = vec![0u8; *len];
                read_at(file, &mut bytes, *offset).map_err(|e| format!("{path}: {e}"))?;
                Ok(Got::Bytes(bytes))
            }
        }
    }
}

#[cfg(unix)]
fn read_at(file: &File, bytes: &mut [u8], offset: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, bytes, offset)
}

#[cfg(windows)]
fn read_at(file: &File, bytes: &mut [u8], offset: u64) -> std::io::Result<()> {
    let mut done = 0;
    while done < bytes.len() {
        let n = std::os::windows::fs::FileExt::seek_read(
            file,
            &mut bytes[done..],
            offset + done as u64,
        )?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        done += n;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::long::{At, LONG_BYTES, Long, raw_list};
    use super::*;
    use clausters_core::wire::osc::OscType;

    /// The front's own threads over samples a message carried: they are
    /// written, measured and answered for, and their folder goes with them.
    #[test]
    fn long_samples_are_written_measured_and_let_go_of() {
        let (told, replies) = channel();
        let disk = NativeDisk::spawn(move |msg| {
            let _ = told.send(msg);
        })
        .unwrap();
        let n = LONG_BYTES as usize / 4 * 2;
        let samples: Arc<[f32]> = (0..n).map(|i| (i as f32 / 40.0).sin() * 3.0).collect();
        let long = Long {
            at: At::Held(samples),
            channels: 1,
            sample_rate: 0.0,
        };
        let list = raw_list(&long, None, std::iter::empty(), || disk.folder())
            .unwrap()
            .unwrap();
        let file = std::path::PathBuf::from(&*list.files.values().next().unwrap().path);
        disk.define(-7, list);
        let ask = |addr: &str, args: &[i32]| {
            disk.ask(OscMessage {
                addr: addr.into(),
                args: args.iter().map(|&n| OscType::Int(n)).collect(),
            });
        };
        let limit = std::time::Duration::from_secs(30);
        // asked before the file is whole: the answer waits for it
        ask("/buffer_getRange", &[-7, 1000, 4]);
        let answer = loop {
            let msg = replies.recv_timeout(limit).unwrap();
            if !msg.addr.ends_with(".wait") {
                break msg;
            }
        };
        assert!(
            matches!(answer.args.last(), Some(OscType::Blob(b)) if b.len() == 16),
            "{answer:?}"
        );
        assert_eq!(std::fs::metadata(&file).unwrap().len(), n as u64 * 4);
        let folder = file.parent().unwrap().to_path_buf();
        let work = folder.parent().unwrap().to_path_buf();
        disk.forget(-7);
        let until = std::time::Instant::now() + limit;
        while work.exists() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!folder.exists(), "the samples' folder is gone");
        assert!(!work.exists(), "and the host's, with the last in it");
    }
}
