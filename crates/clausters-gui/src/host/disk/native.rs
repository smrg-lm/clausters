//! **The native front's answerer**: a thread of its own that reads the disk
//! as the answerer asks, so a cold read never holds a frame.
//!
//! What a front sends it is a message on a channel ([`NativeDisk`], the
//! front's [`DiskLink`]); what it answers goes back the way a server's reply
//! does, through the callback the front gave it, and is read by the same code.

use std::collections::HashMap;
use std::fs::File;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use clausters_core::wire::osc::OscMessage;

use super::answer::{Answer, Answerer, Got, Need, Stat, waiting_reply};
use super::build::BuildOrder;
use super::{DiskLink, List};

/// How many rounds of reading one ask may take before it is given up: the
/// shapes, then the blocks, then the answer, with room for a header read
/// again from a larger head.
const ROUNDS: usize = 6;

/// **The most threads a summary is made on**: past them a few minutes of a
/// take come no sooner, the reads of one file being what they wait on.
const MAKE_THREADS: usize = 8;

/// **How often an ask that waits for a summary is told how far it is.**
const PROGRESS_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

/// **How far the summary being made is**: frames read of the frames it
/// reads, shared by the threads that make it and the one that tells the
/// asks waiting for it.
#[derive(Default)]
struct Made {
    done: std::sync::atomic::AtomicU64,
    total: std::sync::atomic::AtomicU64,
}

impl Made {
    fn start(&self, total: u64) {
        use std::sync::atomic::Ordering::Relaxed;
        self.done.store(0, Relaxed);
        self.total.store(total, Relaxed);
    }

    fn add(&self, frames: u64) {
        self.done
            .fetch_add(frames, std::sync::atomic::Ordering::Relaxed);
    }

    /// Frames read and frames in all, the first no more than the second:
    /// the stretches read a window's worth past their ends.
    fn get(&self) -> (u64, u64) {
        use std::sync::atomic::Ordering::Relaxed;
        let total = self.total.load(Relaxed);
        (self.done.load(Relaxed).min(total), total)
    }
}

/// Files kept open at once.
const OPEN_FILES: usize = 32;

enum Order {
    Define(i32, Arc<List>),
    Forget(i32),
    Ask(OscMessage),
    /// A summary was written at the path, or failed to be.
    Built(Arc<str>, bool),
}

/// The front's way to the thread.
pub struct NativeDisk {
    orders: Sender<Order>,
}

impl NativeDisk {
    /// Starts the thread; `reply` takes each answer, on the thread.
    pub fn spawn(reply: impl Fn(OscMessage) + Send + 'static) -> Result<Self, String> {
        let (orders, rx) = channel();
        let (builds, to_build) = channel();
        let told = orders.clone();
        let made = Arc::new(Made::default());
        let making = Arc::clone(&made);
        std::thread::Builder::new()
            .name("clausters-gui-spectra".into())
            .spawn(move || make_all(to_build, told, making))
            .map_err(|e| e.to_string())?;
        std::thread::Builder::new()
            .name("clausters-gui-disk".into())
            .spawn(move || serve(rx, builds, made, reply))
            .map_err(|e| e.to_string())?;
        Ok(Self { orders })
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
}

fn serve(
    orders: Receiver<Order>,
    builds: Sender<BuildOrder>,
    made: Arc<Made>,
    reply: impl Fn(OscMessage),
) {
    let mut answerer = Answerer::default();
    let mut io = Disk::default();
    // the asks that wait for a summary being made, asked again as each is,
    // and told how far it is meanwhile
    let mut waiting: Vec<OscMessage> = Vec::new();
    let mut tell_at = std::time::Instant::now();
    let tell = |waiting: &[OscMessage]| {
        let (done, total) = made.get();
        for msg in waiting {
            if let Some(told) = waiting_reply(msg, done, total) {
                reply(told);
            }
        }
    };
    loop {
        if !waiting.is_empty() && std::time::Instant::now() >= tell_at {
            tell(&waiting);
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
                answerer.define(key, list);
                continue;
            }
            Order::Forget(key) => {
                answerer.forget(key);
                continue;
            }
            Order::Ask(msg) => vec![msg],
            Order::Built(target, made) => {
                answerer.built(&target, made);
                std::mem::take(&mut waiting)
            }
        };
        for msg in asks {
            match answer_or_wait(&mut answerer, &mut io, &msg) {
                Answered::Reply(answer) => reply(answer),
                Answered::Wait => {
                    // told at once, so its bar is up from the start
                    tell(std::slice::from_ref(&msg));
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

/// **Makes the summaries the answerer hands over**, one after another, on a
/// thread of their own, so a file analyzed whole holds no answer back, and
/// tells the answerer's thread when each is written.
fn make_all(orders: Receiver<BuildOrder>, told: Sender<Order>, made_so_far: Arc<Made>) {
    // a stretch a core, leaving one to the frames and the answers
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get().saturating_sub(1))
        .clamp(1, MAKE_THREADS);
    while let Ok(order) = orders.recv() {
        let target = Arc::clone(&order.target);
        let width = order.layout.frame_bytes().max(1) as u64;
        made_so_far.start(order.layout.frames);
        let made = Answerer::make(&order, threads, || {
            let mut io = Disk::default();
            let made_so_far = &made_so_far;
            move |need: &Need| {
                if let Need::Read { len, .. } = need {
                    made_so_far.add(*len as u64 / width);
                }
                io.read(need)
            }
        })
        .and_then(|bytes| {
            clausters_core::platform::files::write(&*target, bytes)
                .map_err(|e| format!("{target}: {e}"))
        })
        .inspect_err(|e| crate::host::diag::warn!("spectral summary not made: {e}"))
        .is_ok();
        if made {
            crate::host::diag::info!("spectral summary made: {target}");
        }
        if told.send(Order::Built(target, made)).is_err() {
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

/// The disk, read at offsets, with the files last read kept open.
#[derive(Default)]
pub struct Disk {
    open: HashMap<Arc<str>, File>,
}

impl Disk {
    /// Reads what `need` names.
    pub fn read(&mut self, need: &Need) -> Result<Got, String> {
        match need {
            Need::Stat { path } => {
                // looked at anew: another file may be there than the one open
                self.open.remove(path);
                let meta = std::fs::metadata(&**path).map_err(|e| format!("{path}: {e}"))?;
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs_f64());
                Ok(Got::Stat(Stat {
                    len: meta.len(),
                    modified,
                }))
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
