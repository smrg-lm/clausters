//! Streaming disk I/O in a page: the same two UGens, fed by the host.
//!
//! The native module ([`crate::dsp::disk`]'s other half) gives each UGen a
//! background thread that opens a file and races the audio thread through a
//! lock-free ring. A page has neither half of that: no `std::thread`, and no
//! filesystem the engine can reach -- the private one it does have (OPFS) is a
//! JS API, and a synchronous handle on it exists only in a dedicated Worker.
//!
//! So the ring stays and the thread goes. **The host is the reader.** A stream
//! registers itself when the synth is built, the host asks what each open
//! stream wants ([`poll`]) and fills or drains it ([`push`], [`pull`]); the
//! `process` half is unchanged, and so is what it does when the host is late --
//! an underrun plays silence, an overrun drops samples, exactly as a slow disk
//! would. That is the honest shape of it: without shared memory the two threads
//! cannot share a ring, so the chunks are *moved* across and **how far ahead
//! the host reads is the design**, not a tuning constant.
//!
//! **A file's shape arrives late, and that is fine.** Natively `DiskIn::open`
//! opens the file and learns its channel count on the spot. Here it cannot --
//! reading is asynchronous and belongs to another thread -- so a stream is born
//! not knowing, plays silence while it does not, and is told ([`set_shape`])
//! when the host has looked. Nothing declares anything up front, which matters
//! for more than convenience: a declaration would be a call the other client
//! has no counterpart for, and this way the surface a script writes against is
//! the same one in both.
//!
//! **A thread that can read a file synchronously is its own host**: an
//! offline render's Worker, and the one an application's engine is turned on.
//! There a [`Streams`] opens the files, learns their shape as natively and
//! moves the samples itself.
//!
//! The registry is a `thread_local`, and that is not a shortcut: everything
//! that touches it -- building a synth, dropping one, and the host's own calls --
//! happens on one thread. The blocks may run on another, so they read nothing
//! of it but the two ends of a ring and a stream's [`Shape`].

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use clausters_core::platform::files::File;
use rtrb::{Consumer, Producer, RingBuffer};

use crate::dsp::pcm::Writer;
use crate::dsp::registry::{BuildCtx, UGenConfig};
use crate::dsp::{ProcessCtx, UGen, at};

/// Ring capacity in samples, as natively (~1.4 s of mono at 48 kHz).
const RING_SAMPLES: usize = 1 << 16;

/// Which way a stream runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    /// A file being read into the graph (`DiskIn`).
    In,
    /// The graph being written to a file (`DiskOut`).
    Out,
}

/// What one open stream wants from the host right now.
#[derive(Clone, Debug)]
pub struct StreamRequest {
    pub id: u32,
    pub direction: Direction,
    pub path: String,
    /// `DiskIn`: the file's channel count, as declared. `DiskOut`: one
    /// per input, as natively.
    pub channels: usize,
    /// `DiskIn`: restart from the top at end of stream.
    pub looping: bool,
    /// `DiskIn`: the frame of the file the first read is from; a loop goes
    /// back to the top.
    pub start: u64,
    /// `DiskOut`: the WAV sample format, a name of the writing family
    /// (`dsp::pcm::Encoding::named`).
    pub format: String,
    /// `DiskIn`: room in the ring, in samples -- how much the host may push.
    /// `DiskOut`: samples waiting to be pulled.
    pub samples: usize,
}

enum End {
    Feeding(Producer<f32>),
    Draining(Consumer<f32>),
}

struct Slot {
    id: u32,
    direction: Direction,
    path: String,
    channels: Shape,
    looping: bool,
    start: u64,
    format: String,
    end: End,
    /// A `DiskIn` this thread reads itself ([`Streams`]): the file, and the
    /// frame read to.
    read: Option<FileRead>,
}

/// A stream's channel count, 0 while nobody has said: the block that plays
/// reads it, on another thread than the registry's where a page has two.
type Shape = Arc<AtomicUsize>;

/// What a `DiskIn` read on its own thread has read of its file: a PCM file by arithmetic,
/// from the frame it has read to, or any other through the decoder, from its
/// top -- a compressed file, as a native render streams one.
enum FileRead {
    Pcm {
        layout: crate::dsp::pcm::Layout,
        next: u64,
    },
    Decoded {
        file: crate::dsp::decode::Decoded,
        /// The last packet decoded, and how much of it the ring has taken.
        pending: Vec<f32>,
        at: usize,
        /// Samples still to throw away before the start.
        skip: usize,
    },
}

impl FileRead {
    /// The read of the file at `path` from frame `start`: by arithmetic when
    /// it is PCM, else through the decoder.
    fn open(path: &str, start: u64) -> Result<FileRead, String> {
        match layout_through_files(path) {
            Ok(layout) => Ok(FileRead::Pcm {
                next: start.min(layout.frames),
                layout,
            }),
            Err(why) => {
                let file =
                    crate::dsp::decode::Decoded::open(path).map_err(|e| format!("{why}; {e}"))?;
                let skip = usize::try_from(start)
                    .unwrap_or(usize::MAX)
                    .saturating_mul(file.channels);
                Ok(FileRead::Decoded {
                    file,
                    pending: Vec::new(),
                    at: 0,
                    skip,
                })
            }
        }
    }

    fn channels(&self) -> usize {
        match self {
            FileRead::Pcm { layout, .. } => layout.channels,
            FileRead::Decoded { file, .. } => file.channels,
        }
    }
}

thread_local! {
    static STREAMS: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) };
    static NEXT_ID: RefCell<u32> = const { RefCell::new(0) };
    static FILES: RefCell<Option<Arc<PageFiles>>> = const { RefCell::new(None) };
    /// Whether this thread drains its outputs itself ([`Streams`]).
    static DRAINED: Cell<bool> = const { Cell::new(false) };
}

/// **The files of a thread that reads its streams itself**, each opened once.
///
/// Natively a stream has a thread of its own, and an offline render's waits
/// for it: a frame not read yet is waited for, never played as silence
/// (`dsp::disk::wait_for`). A page's engine cannot wait inside a block, but the
/// thread an offline render runs on, and an application's, can read a file
/// synchronously (`clausters_core::platform::files`). So a [`Streams`] of that
/// thread hands these over, and an input stream reads through them: a render's
/// `DiskIn` its next run the moment it needs it, which makes what is rendered
/// what a native render renders; an application's between two turns, ahead of
/// what plays ([`Streams::turn`]).
#[derive(Default)]
struct PageFiles {
    open: Mutex<HashMap<String, File>>,
}

impl PageFiles {
    fn with<T>(
        &self,
        path: &str,
        f: impl FnOnce(&mut File) -> std::io::Result<T>,
    ) -> Result<T, String> {
        let mut open = self.open.lock().map_err(|e| e.to_string())?;
        if !open.contains_key(path) {
            let file = File::open(path).map_err(|e| format!("{path}: {e}"))?;
            open.insert(path.to_string(), file);
        }
        let file = open.get_mut(path).expect("opened above");
        f(file).map_err(|e| format!("{path}: {e}"))
    }

    /// The length of the file at `path`, in bytes.
    fn size(&self, path: &str) -> Result<u64, String> {
        self.with(path, |file| file.len())
    }

    /// `len` bytes of the file at `path` from `offset`; fewer at its end.
    fn read(&self, path: &str, offset: u64, len: usize) -> Result<Vec<u8>, String> {
        self.with(path, |file| {
            file.seek(SeekFrom::Start(offset))?;
            let mut out = vec![0u8; len];
            let mut got = 0;
            while got < len {
                match file.read(&mut out[got..])? {
                    0 => break,
                    n => got += n,
                }
            }
            out.truncate(got);
            Ok(out)
        })
    }

    /// Closes the files no input stream of this thread reads: one is recorded
    /// again under the name it had, and is another file.
    fn close_unread(&self) {
        STREAMS.with(|s| {
            let streams = s.borrow();
            let read = |path: &String| {
                streams
                    .iter()
                    .any(|slot| slot.direction == Direction::In && slot.path == *path)
            };
            if let Ok(mut open) = self.open.lock() {
                open.retain(|path, _| read(path));
            }
        });
    }
}

fn files() -> Option<Arc<PageFiles>> {
    FILES.with(|f| f.borrow().clone())
}

/// **The layout of the file at `path`, read through the render's files**:
/// its head, and a larger one when the header runs past it.
pub fn layout_through_files(path: &str) -> Result<crate::dsp::pcm::Layout, String> {
    let files = files().ok_or_else(|| {
        format!(
            "{path}: this thread of a page's engine reaches no file: its streams are read by \
             the host"
        )
    })?;
    let size = files.size(path)?;
    let mut head = files.read(path, 0, (1 << 16).min(size as usize))?;
    let parsed =
        crate::dsp::pcm::Layout::parse_within(&mut std::io::Cursor::new(&head), path, Some(size));
    if parsed.is_ok() || head.len() as u64 >= size {
        return parsed;
    }
    head = files.read(path, 0, (1 << 20).min(size as usize))?;
    crate::dsp::pcm::Layout::parse_within(&mut std::io::Cursor::new(&head), path, Some(size))
}

/// `frames` frames of `layout` from `first`, decoded and interleaved.
fn read_frames(
    files: &PageFiles,
    layout: &crate::dsp::pcm::Layout,
    first: u64,
    frames: usize,
) -> Result<Vec<f32>, String> {
    let width = layout.frame_bytes();
    let bytes = files.read(
        &layout.path,
        layout.data_offset + first * width as u64,
        frames * width,
    )?;
    let one = layout.encoding.bytes();
    Ok(bytes
        .chunks_exact(one)
        .map(|b| layout.encoding.decode(b))
        .collect())
}

/// Tells a stream how many channels its file has, once the host has looked.
///
/// A `DiskIn` reports `channels: 0` until this arrives and plays silence
/// meanwhile; the host sees the zero in [`poll`] and knows the one thing it
/// still owes. `0` here is ignored -- a file with no channels is a file that
/// could not be read, and the stream stays silent rather than dividing by it.
pub fn set_shape(id: u32, channels: usize) {
    if channels == 0 {
        return;
    }
    STREAMS.with(|s| {
        if let Some(slot) = s.borrow_mut().iter_mut().find(|slot| slot.id == id) {
            slot.channels.store(channels, Ordering::Relaxed);
        }
    });
}

fn register(slot: Slot) -> u32 {
    let id = slot.id;
    STREAMS.with(|s| s.borrow_mut().push(slot));
    id
}

fn fresh_id() -> u32 {
    NEXT_ID.with(|n| {
        let mut n = n.borrow_mut();
        *n += 1;
        *n
    })
}

/// Forgets a stream: what the host calls once it has drained one whose
/// synth is gone.
pub fn release(id: u32) {
    STREAMS.with(|s| s.borrow_mut().retain(|slot| slot.id != id));
}

/// Every open stream and what it wants. The host walks this each turn: it is
/// the whole interface between the graph and whatever is reading files.
///
/// A stream whose synth has been freed is simply not here any more.
pub fn poll() -> Vec<StreamRequest> {
    STREAMS.with(|s| {
        let mut s = s.borrow_mut();
        let mut out = Vec::with_capacity(s.len());
        for slot in s.iter_mut() {
            out.push(StreamRequest {
                id: slot.id,
                direction: slot.direction,
                path: slot.path.clone(),
                channels: slot.channels.load(Ordering::Relaxed),
                looping: slot.looping,
                start: slot.start,
                format: slot.format.clone(),
                samples: match &slot.end {
                    End::Feeding(p) => p.slots(),
                    End::Draining(c) => c.slots(),
                },
            });
        }
        out
    })
}

/// **The streams of an engine whose thread serves them itself**: each
/// `DiskOut` drained into the file a native one would write, in the same
/// format, and each `DiskIn` read from its file.
///
/// For a thread that reaches the page's files synchronously
/// (`clausters_core::platform::files`) and builds and drops the synths itself:
/// an offline render's, between two runs, and an application's, on every turn
/// of its engine.
pub struct Streams {
    rate: f64,
    files: Arc<PageFiles>,
    writers: HashMap<u32, Option<Writer>>,
    scratch: Vec<f32>,
}

impl Streams {
    /// The streams of an engine that runs at `rate`, served on this thread
    /// from here on.
    pub fn new(rate: f64) -> Streams {
        let streams = Streams {
            rate,
            files: Arc::default(),
            writers: HashMap::new(),
            scratch: Vec::new(),
        };
        streams.enter();
        streams
    }

    /// **This thread is the one that serves them**: said before it builds a
    /// synth, since an engine may be made on another thread than it is turned
    /// on, and an offline render on the same one takes the files back.
    pub fn enter(&self) {
        DRAINED.set(true);
        FILES.with(|f| *f.borrow_mut() = Some(Arc::clone(&self.files)));
    }

    /// Empties the outputs into their files, and closes the files of the
    /// streams whose synths are gone.
    pub fn drain(&mut self) {
        self.enter();
        for row in poll() {
            if row.direction == Direction::Out {
                self.record(&row);
            }
        }
    }

    /// **One turn of a live engine**: the outputs drained, and the inputs read
    /// as far as their rings have room, over a second ahead of what plays. A
    /// turn later than that is an underrun, as a slow disk is.
    pub fn turn(&mut self) {
        self.drain();
        for row in poll() {
            if row.direction == Direction::In {
                serve_in(row.id);
            }
        }
        self.files.close_unread();
    }

    fn record(&mut self, row: &StreamRequest) {
        // **a node that never ran writes no file**, as natively: one made ahead
        // of its time, and freed before it, would empty the file at its path
        if row.samples > 0 && !self.writers.contains_key(&row.id) {
            let format = if row.format.is_empty() {
                "int16"
            } else {
                &row.format
            };
            // a file that cannot be made is told once, and the stream is
            // drained into nothing, as a native `DiskOut`'s thread ends
            let writer = Writer::record(&row.path, row.channels, self.rate, format)
                .inspect_err(|e| tracing::warn!("DiskOut: {e}"))
                .ok();
            self.writers.insert(row.id, writer);
        }
        if row.samples > 0 {
            self.scratch.resize(row.samples, 0.0);
            let got = pull(row.id, &mut self.scratch);
            if let Some(Some(writer)) = self.writers.get_mut(&row.id)
                && let Err(e) = writer.write(&self.scratch[..got])
            {
                tracing::warn!("DiskOut: {e}");
                self.writers.insert(row.id, None);
            }
        }
        // `looping` says the synth is gone
        if row.looping {
            release(row.id);
            if let Some(Some(writer)) = self.writers.remove(&row.id) {
                close(writer);
            }
        }
    }

    /// Closes the files still open, their synths gone or not.
    pub fn finish(&mut self) {
        DRAINED.set(false);
        for writer in self.writers.drain().filter_map(|(_, writer)| writer) {
            close(writer);
        }
    }
}

impl Drop for Streams {
    fn drop(&mut self) {
        FILES.with(|f| {
            let ours = |held: &Arc<PageFiles>| Arc::ptr_eq(held, &self.files);
            let mut held = f.borrow_mut();
            if held.as_ref().is_some_and(ours) {
                *held = None;
            }
        });
    }
}

fn close(writer: Writer) {
    if let Err(e) = writer.finalize() {
        tracing::warn!("DiskOut: {e}");
    }
}

/// The frames an offline `DiskIn` reads in one run: 0.4 s at 48 kHz.
const READ_SPAN: usize = 19_200;

fn push_frames(producer: &mut Producer<f32>, frames: &[f32]) {
    if let Ok(chunk) = producer.write_chunk_uninit(frames.len()) {
        chunk.fill_from_iter(frames.iter().copied());
    }
}

/// **Serves a `DiskIn` on the spot**: runs of its file from where it has
/// read to, until its ring is full or the file is played out (and from the
/// top again, looping).
fn serve_in(id: u32) {
    let Some(files) = files() else {
        return;
    };
    STREAMS.with(|s| {
        let mut s = s.borrow_mut();
        let Some(slot) = s.iter_mut().find(|slot| slot.id == id) else {
            return;
        };
        let looping = slot.looping;
        let (End::Feeding(producer), Some(read)) = (&mut slot.end, slot.read.as_mut()) else {
            return;
        };
        let channels = read.channels().max(1);
        let served = match read {
            FileRead::Pcm { layout, next } => {
                serve_pcm(&files, layout, next, looping, producer, channels)
            }
            FileRead::Decoded {
                file,
                pending,
                at,
                skip,
            } => serve_decoded(file, pending, at, skip, looping, producer, channels),
        };
        if let Err(e) = served {
            tracing::warn!("DiskIn: {e}");
        }
    });
}

/// A PCM file's runs, read by arithmetic from frame `next`.
fn serve_pcm(
    files: &PageFiles,
    layout: &crate::dsp::pcm::Layout,
    next: &mut u64,
    looping: bool,
    producer: &mut Producer<f32>,
    channels: usize,
) -> Result<(), String> {
    loop {
        if *next >= layout.frames {
            if !looping || layout.frames == 0 {
                return Ok(());
            }
            *next = 0;
        }
        let room = producer.slots() / channels;
        let n = room.min(READ_SPAN).min((layout.frames - *next) as usize);
        if n == 0 {
            return Ok(());
        }
        let samples = read_frames(files, layout, *next, n)?;
        push_frames(producer, &samples);
        *next += n as u64;
    }
}

/// A decoded file's packets, as far as the ring has room for: whole frames
/// of the packet in hand, then the next one, past the start.
fn serve_decoded(
    file: &mut crate::dsp::decode::Decoded,
    pending: &mut Vec<f32>,
    at: &mut usize,
    skip: &mut usize,
    looping: bool,
    producer: &mut Producer<f32>,
    channels: usize,
) -> Result<(), String> {
    // a file that decodes to nothing ends a loop's restarts here
    let mut restarted = false;
    loop {
        if *at < pending.len() {
            let room = producer.slots() / channels * channels;
            let n = room.min(pending.len() - *at);
            if n == 0 {
                return Ok(());
            }
            push_frames(producer, &pending[*at..*at + n]);
            *at += n;
            continue;
        }
        *at = 0;
        if file.next(pending)? {
            let dropped = (*skip).min(pending.len());
            *at = dropped;
            *skip -= dropped;
            restarted &= pending.is_empty();
        } else if looping && !restarted {
            file.again()?;
            restarted = true;
        } else {
            return Ok(());
        }
    }
}

/// Pushes interleaved frames into a `DiskIn` stream, returning how many
/// samples were taken. Fewer than offered means the ring filled: the rest is
/// the host's to keep and offer again.
pub fn push(id: u32, samples: &[f32]) -> usize {
    STREAMS.with(|s| {
        let mut s = s.borrow_mut();
        let Some(slot) = s.iter_mut().find(|slot| slot.id == id) else {
            return 0;
        };
        let End::Feeding(producer) = &mut slot.end else {
            return 0;
        };
        let mut wrote = 0;
        for v in samples {
            if producer.push(*v).is_err() {
                break;
            }
            wrote += 1;
        }
        wrote
    })
}

/// Pulls what a `DiskOut` stream has produced into `out`, returning how many
/// samples were taken.
pub fn pull(id: u32, out: &mut [f32]) -> usize {
    STREAMS.with(|s| {
        let mut s = s.borrow_mut();
        let Some(slot) = s.iter_mut().find(|slot| slot.id == id) else {
            return 0;
        };
        let End::Draining(consumer) = &mut slot.end else {
            return 0;
        };
        let mut read = 0;
        for cell in out.iter_mut() {
            match consumer.pop() {
                Ok(v) => {
                    *cell = v;
                    read += 1;
                }
                Err(_) => break,
            }
        }
        read
    })
}

// ---- DiskIn ----

/// Streams a file into the graph. Input 0: channel selector. A path the host
/// never declared is inert (silent), as an unopenable file is natively.
pub struct DiskIn {
    active: Option<Active>,
}

struct Active {
    id: u32,
    consumer: Option<Consumer<f32>>,
    producer: Option<Producer<f32>>,
    channels: Shape,
    /// Served on the spot each block, in an offline render ([`PageFiles`]).
    serve: bool,
}

impl DiskIn {
    /// The load table is taken and unused: the reader here is the host, not a
    /// thread of the engine, and `wasm32` has no clock to bracket with anyway.
    pub fn open(config: &UGenConfig, ctx: &BuildCtx) -> Self {
        let Some(path) = config.path.clone() else {
            tracing::warn!("DiskIn has no path; it will be silent");
            return Self { active: None };
        };
        // A thread that reads its files itself: the file's shape is read now,
        // as natively. An offline render serves the stream as it plays; a live
        // engine's is read ahead, its first run below and the rest each turn.
        let read = files().and_then(|_| {
            FileRead::open(&path, config.start)
                .inspect_err(|e| tracing::warn!("DiskIn: {e}"))
                .ok()
        });
        let channels: Shape = Arc::new(read.as_ref().map_or(0, FileRead::channels).into());
        let served = read.is_some();
        let serve = served && ctx.offline;
        // Elsewhere the channel count is not knowable here (see the module
        // docs): the stream starts shapeless and the host fills it in. The ring is sized
        // in samples rather than frames for the same reason -- there is no
        // frame yet -- and the host pushes whole frames, which is what keeps it
        // aligned.
        let (producer, consumer) = RingBuffer::new(RING_SAMPLES);
        let id = fresh_id();
        register(Slot {
            id,
            direction: Direction::In,
            path,
            channels: Arc::clone(&channels),
            looping: config.looping,
            start: config.start,
            format: String::new(),
            end: End::Feeding(producer),
            read,
        });
        if served && !serve {
            serve_in(id);
        }
        Self {
            active: Some(Active {
                id,
                consumer: Some(consumer),
                producer: None,
                channels,
                serve,
            }),
        }
    }
}

impl UGen for DiskIn {
    fn reset(&mut self) {
        // A stream is its I/O thread's and cannot be restarted from here: a
        // `Voices` node refuses a def that holds one.
    }

    fn process(&mut self, _ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
        let Some(a) = self.active.as_mut() else {
            output.fill(0.0);
            return;
        };
        if a.serve {
            serve_in(a.id);
        }
        let Some(consumer) = a.consumer.as_mut() else {
            output.fill(0.0);
            return;
        };
        // Ask once per block, not per sample: the answer only changes when the
        // host first learns the file's shape.
        let chans = a.channels.load(Ordering::Relaxed);
        if chans == 0 {
            // Nobody has looked at the file yet.
            output.fill(0.0);
            return;
        }
        let channel = (inputs[0][0].max(0.0) as usize).min(chans - 1);
        for s in output.iter_mut() {
            // A whole frame or nothing: a partial pop would misalign the ring
            // for good. Nothing means silence, which is what an underrun is.
            if consumer.slots() >= chans {
                let mut sample = 0.0;
                for c in 0..chans {
                    let v = consumer.pop().unwrap_or(0.0);
                    if c == channel {
                        sample = v;
                    }
                }
                *s = sample;
            } else {
                *s = 0.0;
            }
        }
    }
}

impl Drop for DiskIn {
    fn drop(&mut self) {
        if let Some(a) = self.active.as_ref() {
            release(a.id);
        }
    }
}

// ---- DiskOut ----

/// Streams its inputs to one WAV file, a channel each. The first is passed
/// through so the UGen can sit mid-chain.
pub struct DiskOut {
    active: Option<Active>,
}

impl DiskOut {
    /// As [`DiskIn::open`]: the writer is the host.
    pub fn open(config: &UGenConfig, _ctx: &BuildCtx) -> Self {
        let Some(path) = config.path.clone() else {
            tracing::warn!("DiskOut has no path; it will discard its input");
            return Self { active: None };
        };
        let format = config.format.clone().unwrap_or_else(|| "int16".into());
        let channels = config.inputs.max(1);
        let (producer, consumer) = RingBuffer::new(RING_SAMPLES * channels);
        let id = fresh_id();
        let shape: Shape = Arc::new(channels.into());
        register(Slot {
            id,
            direction: Direction::Out,
            path,
            channels: Arc::clone(&shape),
            looping: false,
            start: 0,
            format,
            end: End::Draining(consumer),
            read: None,
        });
        Self {
            active: Some(Active {
                id,
                consumer: None,
                producer: Some(producer),
                channels: shape,
                serve: false,
            }),
        }
    }
}

impl UGen for DiskOut {
    fn reset(&mut self) {
        // A stream is its I/O thread's and cannot be restarted from here: a
        // `Voices` node refuses a def that holds one.
    }

    fn process(&mut self, _ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
        // Heard regardless of whether anything is recording it.
        for (i, s) in output.iter_mut().enumerate() {
            *s = inputs.first().map_or(0.0, |signal| at(signal, i));
        }
        let Some(a) = self.active.as_mut() else {
            return;
        };
        let Some(producer) = a.producer.as_mut() else {
            return;
        };
        let channels = a.channels.load(Ordering::Relaxed);
        for i in 0..output.len() {
            // A full ring drops the frame, as it does natively: the recording
            // has a hole rather than the audio having a stall.
            if producer.slots() < channels {
                break;
            }
            for k in 0..channels {
                let _ = producer.push(inputs.get(k).map_or(0.0, |signal| at(signal, i)));
            }
        }
    }
}

impl Drop for DiskOut {
    fn drop(&mut self) {
        let Some(a) = self.active.as_ref() else {
            return;
        };
        if !DRAINED.get() {
            release(a.id);
            return;
        }
        // The last samples are still in the ring when the synth goes: whoever
        // drains it takes them and releases it, told by `looping` that the
        // synth is gone, as a `PeaksOut`'s does.
        let id = a.id;
        STREAMS.with(|s| {
            if let Some(slot) = s.borrow_mut().iter_mut().find(|slot| slot.id == id) {
                slot.looping = true;
            }
        });
    }
}
