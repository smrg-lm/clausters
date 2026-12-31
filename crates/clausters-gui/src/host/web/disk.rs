//! **The page's answerer for lists of segments over files**: the native
//! front's, driven over the page's own storage (OPFS) instead of a thread.
//!
//! OPFS answers with promises, so an ask is driven off the event loop: the
//! answerer says what it needs, each need is read (`getFile`, then a slice of
//! it), handed over, and the ask is answered again; the answer comes back
//! through the proxy as a server's reply does and is read by the same code.
//! Two asks may be under way at once, and neither holds the answerer across a
//! read.
//!
//! **A round's reads go out together, and the near ones as one.** One answer
//! can need a hundred blocks of one peaks file, and a promise awaited after
//! another made a round of them last over a second, where natively each is a
//! read on a thread. Each file is looked up once a round, blocks that lie
//! close together in it are read as one slice, and the slices are asked at
//! once. An ask the same as one under way is not asked again, since the one
//! under way answers it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use clausters_core::wire::osc::{OscMessage, OscPacket, encode};
use wasm_bindgen::{JsCast, JsValue};

use super::files::{call, field};
use super::{HostEvent, HostId, WebEvent, web_proxy};
use crate::host::disk::answer::{Answer, Answerer, Got, Need, Stat};
use crate::host::disk::build::{BuildOrder, assemble, not_made, stretches};
use crate::host::disk::long::Folder;
use crate::host::disk::measure::{MeasureOrder, Measuring};
use crate::host::disk::{DiskLink, List};

/// Rounds of reading one ask may take, as natively.
const ROUNDS: usize = 6;

thread_local! {
    /// The file handles already found, by path: walking the directories to
    /// a file is a promise per level, and a list asks about the same few
    /// files over and over.
    static HANDLES: RefCell<HashMap<String, JsValue>> = RefCell::new(HashMap::new());
}

/// The page's [`DiskLink`].
pub(super) struct WebDisk {
    host: HostId,
    answerer: Rc<RefCell<Answerer>>,
    /// The asks under way, as their bytes: a frame clock that asks again
    /// for a summary still being read would start the same reads twice.
    under_way: Rc<RefCell<HashSet<Vec<u8>>>>,
    /// The summaries to make, one after another as natively, and whether
    /// one is being made.
    builds: Rc<RefCell<(VecDeque<BuildOrder>, bool)>>,
    /// The asks that wait for a summary being made, asked again as each is.
    waiting: Rc<RefCell<Vec<OscMessage>>>,
}

impl WebDisk {
    pub(super) fn new(host: HostId) -> Self {
        Self {
            host,
            answerer: Rc::new(RefCell::new(Answerer::default())),
            under_way: Rc::default(),
            builds: Rc::default(),
            waiting: Rc::default(),
        }
    }
}

impl WebDisk {
    /// Another handle on the same answerer, asks and summaries.
    fn clone_shared(&self) -> WebDisk {
        WebDisk {
            host: self.host,
            answerer: Rc::clone(&self.answerer),
            under_way: Rc::clone(&self.under_way),
            builds: Rc::clone(&self.builds),
            waiting: Rc::clone(&self.waiting),
        }
    }
}

impl WebDisk {
    /// Asks again what waited for a summary or a measure.
    fn ask_again(&self) {
        let waiting = std::mem::take(&mut *self.waiting.borrow_mut());
        for msg in waiting {
            self.ask(msg);
        }
    }
}

impl DiskLink for WebDisk {
    fn define(&self, key: i32, list: Arc<List>) {
        self.answerer.borrow_mut().define(key, list);
        let measures = self.answerer.borrow_mut().take_measures();
        for order in measures {
            let disk = self.clone_shared();
            wasm_bindgen_futures::spawn_local(async move {
                let made = measure(&order).await;
                if let (Err(why), Ok(())) = (&made, order.wanted()) {
                    crate::host::diag::warn!("{} not measured: {why}", order.source);
                }
                disk.answerer.borrow_mut().measured(&order, made.is_ok());
                disk.ask_again();
            });
        }
    }

    fn folder(&self) -> Result<Arc<Folder>, String> {
        Ok(super::work::plot_folder())
    }

    fn forget(&self, key: i32) {
        self.answerer.borrow_mut().forget(key);
    }

    fn ask(&self, msg: OscMessage) {
        let Ok(key) = encode(&OscPacket::Message(msg.clone())) else {
            return;
        };
        if !self.under_way.borrow_mut().insert(key.clone()) {
            return;
        }
        let disk = self.clone_shared();
        wasm_bindgen_futures::spawn_local(async move {
            if drive(disk.host, Rc::clone(&disk.answerer), msg.clone()).await {
                // told at once, so its bar is up from the start
                if let Some(told) = disk.answerer.borrow().waiting_reply(&msg) {
                    send(disk.host, told);
                }
                // a view that moved and came back asks the same again
                let mut waiting = disk.waiting.borrow_mut();
                if !waiting.contains(&msg) {
                    waiting.push(msg);
                }
            }
            disk.under_way.borrow_mut().remove(&key);
            let start = {
                let mut builds = disk.builds.borrow_mut();
                builds.0.extend(disk.answerer.borrow_mut().take_builds());
                let start = !builds.1 && !builds.0.is_empty();
                builds.1 |= start;
                start
            };
            if start {
                make_all(&disk).await;
            }
        });
    }
}

/// **One ask, read through to its answer and handed back**: answers
/// whether it waits for a summary being made instead.
async fn drive(host: HostId, answerer: Rc<RefCell<Answerer>>, msg: OscMessage) -> bool {
    // **A spectrum's answers give the page its turn.** Each analyzes a
    // bounded number of windows, but a reply's event asks for the next at
    // once, and a chain of answers run as promises would keep the page from
    // drawing until a view of minutes was analyzed whole; a timer between
    // them lets a frame in.
    if msg.addr == "/buffer_spectrum" {
        let _ = super::next_turn().await;
    }
    for _ in 0..ROUNDS {
        let answer = answerer.borrow_mut().answer(&msg);
        match answer {
            Answer::Reply(reply) => {
                send(host, reply);
                return false;
            }
            Answer::None => return false,
            Answer::Wait => return true,
            Answer::Need(needs) => {
                let got = read_all(&needs).await;
                let mut answerer = answerer.borrow_mut();
                for (need, got) in needs.iter().zip(got) {
                    answerer.deliver(need, got);
                }
            }
        }
    }
    crate::host::diag::warn!(
        "{}: still reading after {ROUNDS} rounds; given up",
        msg.addr
    );
    false
}

/// Writes the samples `order` still holds and measures them, or reads the
/// file and does, a block at a time with the page's turn between, and writes
/// the summaries.
async fn measure(order: &MeasureOrder) -> Result<(), String> {
    super::work::ready().await?;
    let mut measuring = Measuring::new(order);
    match order.raw.held() {
        Some(samples) => {
            let parts = js_sys::Array::new();
            for block in samples.chunks(1 << 18) {
                let bytes = clausters_core::wire::osc::sample_blob(block);
                parts.push(&js_sys::Uint8Array::from(&bytes[..]));
            }
            let blob = web_sys::Blob::new_with_u8_array_sequence(&parts)
                .map_err(|e| super::files::js_err("a blob", e))?;
            super::files::write_blob(&order.source, blob.into()).await?;
            while measuring.feed_held(&samples) {
                let _ = super::next_turn().await;
                order.wanted()?;
            }
        }
        None => {
            while let Some(need) = measuring.next_read() {
                let _ = super::next_turn().await;
                order.wanted()?;
                match read_all(std::slice::from_ref(&need)).await.pop() {
                    Some(Ok(Got::Bytes(bytes))) => measuring.feed(&bytes),
                    Some(Err(why)) => return Err(why),
                    _ => return Err("a read that brought no bytes".into()),
                }
            }
        }
    }
    for (path, bytes) in measuring.finish()? {
        super::files::write_opfs(&path, &bytes).await?;
    }
    order.raw.written();
    Ok(())
}

/// **Makes the summaries the answerer handed over**, one after another and
/// a block at a time and in one stretch, giving the page its turn between
/// blocks, where the native front makes a stretch on each of its threads
/// (`Answerer::make`), and tells the answerer when each is written.
async fn make_all(disk: &WebDisk) {
    loop {
        let Some(order) = disk.builds.borrow_mut().0.pop_front() else {
            disk.builds.borrow_mut().1 = false;
            return;
        };
        let target = Arc::clone(&order.target);
        let mut made: Result<(), String> = Ok(());
        let mut columns = Vec::new();
        'stretches: for mut stretch in stretches(&order, 1) {
            while let Some(need) = stretch.next_read() {
                let _ = super::next_turn().await;
                if let Err(e) = order.wanted() {
                    made = Err(e);
                    break 'stretches;
                }
                match read_all(std::slice::from_ref(&need)).await.pop() {
                    Some(Ok(Got::Bytes(bytes))) => {
                        stretch.feed(&bytes);
                        // what waits for it is told how far it is
                        for msg in disk.waiting.borrow().iter() {
                            if let Some(told) = disk.answerer.borrow().waiting_reply(msg) {
                                send(disk.host, told);
                            }
                        }
                    }
                    Some(Err(e)) => {
                        made = Err(e);
                        break 'stretches;
                    }
                    _ => {
                        made = Err("a read that brought no bytes".into());
                        break 'stretches;
                    }
                }
            }
            columns.push(stretch.finish());
        }
        if made.is_ok() {
            made = super::files::write_opfs(&target, &assemble(&order, columns)).await;
        }
        match &made {
            Ok(()) => crate::host::diag::info!("spectral summary made: {target}"),
            Err(e) => not_made(&order, e),
        }
        disk.answerer.borrow_mut().built(&order, made.is_ok());
        disk.ask_again();
    }
}

/// Hands `reply` back to the host, as a server's reply comes.
fn send(host: HostId, reply: OscMessage) {
    if let (Some(proxy), Ok(bytes)) = (web_proxy(), encode(&OscPacket::Message(reply))) {
        let _ = proxy.send_event(HostEvent::To(host, WebEvent::DiskReply(bytes)));
    }
}

/// The `File` at `path` in the page's storage, as it is now.
async fn file(path: &str) -> Result<JsValue, String> {
    let handle = match HANDLES.with(|h| h.borrow().get(path).cloned()) {
        Some(handle) => handle,
        None => {
            let handle = super::files::file_handle(path).await?;
            HANDLES.with(|h| h.borrow_mut().insert(path.to_string(), handle.clone()));
            handle
        }
    };
    call(&handle, "getFile", &[]).await.inspect_err(|_| {
        // A file that went is looked up again next time.
        HANDLES.with(|h| h.borrow_mut().remove(path));
    })
}

/// The size and age of the file at `path`, as it is now.
pub(super) async fn stat(path: &str) -> Result<Stat, String> {
    Ok(stat_of(&file(path).await?))
}

/// The size and age of a browser's `File`, its milliseconds since the epoch
/// as the native clock's seconds.
fn stat_of(file: &JsValue) -> Stat {
    Stat {
        len: field(file, "size").as_f64().unwrap_or(0.0) as u64,
        modified: field(file, "lastModified").as_f64().map(|ms| ms / 1000.0),
    }
}

/// What one need's read brought, or why it brought nothing.
type Read = Result<Got, String>;

/// **Reads every need of a round at once**: each file looked up once, the
/// reads that lie close together in it joined into one slice
/// ([`joined`](crate::host::disk::joined)),
/// every slice asked together, and the answers in the order of `needs`.
async fn read_all(needs: &[Need]) -> Vec<Read> {
    let mut files: HashMap<&str, Result<JsValue, String>> = HashMap::new();
    for need in needs {
        if !files.contains_key(need.path()) {
            files.insert(need.path(), file(need.path()).await);
        }
    }
    let got: Rc<RefCell<Vec<Option<Read>>>> =
        Rc::new(RefCell::new(needs.iter().map(|_| None).collect()));
    let asked = js_sys::Array::new();
    for (path, (from, to), members) in crate::host::disk::joined(needs) {
        let file = files[path].clone();
        let got = Rc::clone(&got);
        let lens: Vec<(usize, u64, usize)> = members
            .iter()
            .map(|&at| match &needs[at] {
                Need::Read { offset, len, .. } => (at, *offset - from, *len),
                Need::Stat { .. } => unreachable!("a stat is never joined"),
            })
            .collect();
        let path = path.to_string();
        asked.push(&wasm_bindgen_futures::future_to_promise(async move {
            let bytes = match file {
                Ok(file) => slice(&file, &path, from, to).await,
                Err(e) => Err(e),
            };
            let mut got = got.borrow_mut();
            for (at, offset, len) in lens {
                got[at] = Some(match &bytes {
                    Ok(bytes) => {
                        let start = offset as usize;
                        bytes
                            .get(start..start + len)
                            .map(|b| Got::Bytes(b.to_vec()))
                            .ok_or_else(|| {
                                format!(
                                    "{path}: {} bytes where {len} were asked",
                                    bytes.len().saturating_sub(start)
                                )
                            })
                    }
                    Err(e) => Err(e.clone()),
                });
            }
            Ok(JsValue::UNDEFINED)
        }));
    }
    for (at, need) in needs.iter().enumerate() {
        if let Need::Stat { path } = need {
            let stat = match &files[&**path] {
                Ok(file) => Ok(Got::Stat(stat_of(file))),
                Err(e) => Err(e.clone()),
            };
            got.borrow_mut()[at] = Some(stat);
        }
    }
    let _ = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::all(&asked)).await;
    got.take()
        .into_iter()
        .map(|g| g.unwrap_or_else(|| Err("a read that never finished".into())))
        .collect()
}

/// Bytes `from..to` of `file`, the `File` at `path`.
async fn slice(file: &JsValue, path: &str, from: u64, to: u64) -> Result<Vec<u8>, String> {
    let slice = call(
        file,
        "slice",
        &[JsValue::from_f64(from as f64), JsValue::from_f64(to as f64)],
    )
    .await?;
    let buffer = call(&slice, "arrayBuffer", &[]).await?;
    let buffer = buffer
        .dyn_ref::<js_sys::ArrayBuffer>()
        .ok_or_else(|| format!("{path}: a read that is not bytes"))?;
    super::files::bytes_of(&js_sys::Uint8Array::new(buffer)).map_err(|why| format!("{path}: {why}"))
}
