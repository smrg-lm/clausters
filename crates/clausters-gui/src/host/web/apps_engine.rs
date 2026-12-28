//! **The engine an editing application holds, in a page**: its handle on the
//! application's thread, and its processing half in an AudioWorklet of the
//! page, over the one shared memory (the applications' build only).
//!
//! Natively the engine runs on the machine's output device
//! (`AppEngine::open`). A page's output is an AudioWorklet, which runs on a
//! thread of its own and instantiates the same module over the same memory
//! (`clients/web/src/gui/apps-worklet.ts`): the application makes the engine
//! pair, keeps the handle, and hands the processing half to the page, whose
//! worklet calls [`apps_engine_process`] each block. Built commands cross the
//! engine's lock-free FIFOs exactly as they do natively.
//!
//! **Booting it again** closes that half ([`EngineDevice::close`]) and asks the
//! page for another output, another `AudioContext` where the rate or the
//! period is another, on which the next one plays.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

use clausters_app_engine::device::{EngineConfig, EngineDevice, Opening};
use clausters_app_engine::{
    AppEngine, BLOCK_SIZE, Engine, EngineHandle, Producer, RateMeter, Segment,
};
use wasm_bindgen::prelude::*;

/// How many inputs a page's engine has, once the browser gives them: a
/// microphone of one channel is heard on both.
const INPUTS: usize = 2;

/// The page's input: how many channels are open, or one of the three below.
static INPUT: AtomicI32 = AtomicI32::new(UNASKED);
/// Nobody asked for the input.
const UNASKED: i32 = 0;
/// The browser is asking the person for it.
const ASKED: i32 = -1;
/// The person, or the browser, said no.
const REFUSED: i32 = -2;

/// How late what is played along with the engine is read, in seconds, as the
/// page's audio states it ([`apps_engine_inputs`]).
static ROUND_TRIP: AtomicU32 = AtomicU32::new(0);

/// An output the page made: its rate and how many channels it has, or why
/// there is none.
type Output = Result<(f32, usize), String>;

/// Where the page's answer goes ([`apps_engine_output`]).
static ANSWERS: Mutex<Option<Sender<Output>>> = Mutex::new(None);

#[wasm_bindgen]
extern "C" {
    /// The page's door to its output, from the application's thread: makes the
    /// one the engine is to play on, which [`apps_engine_output`] answers. A
    /// zero, or no name, is the browser's own.
    #[wasm_bindgen(js_namespace = __claustersApps, js_name = output)]
    fn page_output(rate: u32, period: u32, channels: u32, device: &str, exact: bool);

    /// Makes the worklet that processes the engine at `engine`, on the output
    /// the page answered last.
    #[wasm_bindgen(js_namespace = __claustersApps, js_name = engine)]
    fn page_engine(engine: u32, channels: u32);

    /// The page's door to its input: asks the browser for the microphone, or
    /// for the device named, which [`apps_engine_inputs`] answers.
    #[wasm_bindgen(js_namespace = __claustersApps, js_name = input)]
    fn page_input(channels: u32, device: &str);

    /// The devices the browser names, `[outputs, inputs]`, asked on the page's
    /// main thread.
    #[wasm_bindgen(js_namespace = __claustersApps, js_name = devices, catch)]
    async fn page_devices() -> Result<JsValue, JsValue>;
}

/// **The output the page was asked for**: at `rate`, `channels` wide, or why
/// there is none in `failed`.
#[wasm_bindgen]
pub fn apps_engine_output(rate: f32, channels: u32, failed: Option<String>) {
    let output = match failed {
        Some(why) => Err(why),
        None => Ok((rate, channels as usize)),
    };
    let asked = ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(asked) = asked {
        let _ = asked.send(output);
    }
}

/// **What became of the input the page was asked for**: `channels` open, and
/// what is played along with the engine read `round_trip` seconds late; or a
/// negative count, refused.
#[wasm_bindgen]
pub fn apps_engine_inputs(channels: i32, round_trip: f32) {
    ROUND_TRIP.store(round_trip.to_bits(), Ordering::Release);
    let state = if channels > 0 { channels } else { REFUSED };
    INPUT.store(state, Ordering::Release);
}

/// **The devices the browser names**, said to the application when it has
/// answered.
pub(in crate::host) fn find_devices(out: crate::host::audio_app::Said) {
    wasm_bindgen_futures::spawn_local(async move {
        let Ok(found) = page_devices().await else {
            return;
        };
        let named = |at: u32| -> Vec<String> {
            let names = js_sys::Reflect::get_u32(&found, at).unwrap_or_default();
            (js_sys::Array::from(&names).iter())
                .filter_map(|name| name.as_string())
                .collect()
        };
        out.devices(named(0), named(1));
    });
}

/// **The page's output and input**, as what the applications' engine runs on.
#[derive(Default)]
struct Page {
    /// The half the page's worklet processes.
    playing: Option<&'static PageEngine>,
    /// The input asked for, by name.
    input: Option<String>,
}

impl EngineDevice for Page {
    fn open(&mut self, opening: Opening<'_>) -> Result<EngineHandle, String> {
        let config = opening.config;
        if opening.exact && config.workers.is_some_and(|n| n > 0) {
            return Err("a page computes everything on its audio thread".into());
        }
        self.input = config.input.clone();
        let (rate, channels) = ask_output(config, opening.exact)?;
        let (engine, handle, ring) = opening.engine(rate, channels, INPUTS);
        // The worklet of an engine that was closed may look at it once more,
        // whenever the browser runs it again, so this is never freed: what it
        // held is ([`PageEngine::close`]), and two blocks of samples stay.
        let page: &'static PageEngine = Box::leak(Box::new(PageEngine {
            state: AtomicU32::new(IDLE),
            clock: AtomicU64::new(engine.processed_samples()),
            out: UnsafeCell::new(vec![0.0; BLOCK_SIZE * channels]),
            input: UnsafeCell::new(vec![0.0; BLOCK_SIZE * INPUTS]),
            rate: UnsafeCell::new(handle.rate_meter()),
            held: UnsafeCell::new(Some((engine, ring))),
        }));
        page_engine(std::ptr::from_ref(page) as u32, channels as u32);
        self.playing = Some(page);
        Ok(handle)
    }

    fn close(&mut self) {
        if let Some(page) = self.playing.take() {
            page.close();
        }
        INPUT.store(UNASKED, Ordering::Release);
    }

    fn open_input(&mut self) -> Result<usize, String> {
        match INPUT.load(Ordering::Acquire) {
            open if open > 0 => Ok(open as usize),
            ASKED => Err("the browser is asking for the microphone".into()),
            state => {
                INPUT.store(ASKED, Ordering::Release);
                page_input(INPUTS as u32, self.input.as_deref().unwrap_or_default());
                Err(if state == REFUSED {
                    "the page was not given the microphone: it is asked for again"
                } else {
                    "the browser is asking for the microphone"
                }
                .into())
            }
        }
    }

    fn inputs(&self) -> usize {
        usize::try_from(INPUT.load(Ordering::Acquire)).unwrap_or(0)
    }

    fn round_trip(&self) -> Option<f64> {
        Some(f64::from(f32::from_bits(
            ROUND_TRIP.load(Ordering::Acquire),
        )))
    }
}

/// Asks the page for the output `config` says, and waits for it: the page
/// answers each ask once, whatever becomes of it.
fn ask_output(config: &EngineConfig, exact: bool) -> Output {
    let (asked, answer): (_, Receiver<Output>) = channel();
    *ANSWERS.lock().unwrap_or_else(|e| e.into_inner()) = Some(asked);
    page_output(
        config.sample_rate.unwrap_or(0),
        config.period.unwrap_or(0),
        config.channels.unwrap_or(0) as u32,
        config.output.as_deref().unwrap_or_default(),
        exact,
    );
    answer
        .recv()
        .unwrap_or_else(|_| Err("the page did not answer for its output".into()))
}

/// **Where the engine's sample 0 stands, in Unix seconds**, as its server
/// keeps it on the page's wall clock: what a client's timetags are anchored
/// to and a client's clock anchor reports ([`apps_engine_epoch`]).
static EPOCH: OnceLock<Arc<AtomicU64>> = OnceLock::new();

/// The worklet is between two blocks.
const IDLE: u32 = 0;
/// It is in one.
const PROCESSING: u32 = 1;
/// The engine is gone, and no block is processed any more.
const CLOSED: u32 = 2;

/// The engine's processing half, the block it writes and the block it reads.
struct PageEngine {
    /// Whose `held` is: the worklet's while it processes a block, the
    /// application's once it closed it.
    state: AtomicU32,
    /// The engine's samples, as of its last block.
    clock: AtomicU64,
    /// The worklet's alone, for as long as the page lives.
    out: UnsafeCell<Vec<f32>>,
    input: UnsafeCell<Vec<f32>>,
    /// How fast the page takes the blocks.
    rate: UnsafeCell<RateMeter>,
    held: UnsafeCell<Option<(Engine, Producer<f32>)>>,
}

// SAFETY: `out`, `input` and `rate` are touched by the worklet's thread alone, and
// `held` by whoever took `state` to `PROCESSING` or to `CLOSED`.
unsafe impl Sync for PageEngine {}
// SAFETY: everything in it may be sent; the cells are what `Sync` answers for.
unsafe impl Send for PageEngine {}

impl PageEngine {
    /// What the worklet does with the engine between its blocks; `None` once
    /// it was closed.
    fn within<T>(&self, work: impl FnOnce(&mut Engine, &mut Producer<f32>) -> T) -> Option<T> {
        self.state
            .compare_exchange(IDLE, PROCESSING, Ordering::Acquire, Ordering::Relaxed)
            .ok()?;
        // SAFETY: `PROCESSING` is this thread's until it stores `IDLE`.
        let held = unsafe { &mut *self.held.get() };
        let done = held.as_mut().map(|(engine, ring)| work(engine, ring));
        self.state.store(IDLE, Ordering::Release);
        done
    }

    /// **No block of it is processed from here on**, and what it held is
    /// freed, on the application's thread.
    fn close(&self) {
        while self
            .state
            .compare_exchange(IDLE, CLOSED, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            // a block is a fraction of a millisecond
            std::thread::yield_now();
        }
        // SAFETY: `CLOSED` is never left, so nobody else reaches it now.
        drop(unsafe { (*self.held.get()).take() });
    }
}

/// The engine at `engine`, as the worklet names it.
fn page_of(engine: u32) -> &'static PageEngine {
    // SAFETY: `engine` is what [`Page::open`] handed the page, which is never
    // freed.
    unsafe { &*(engine as *const PageEngine) }
}

/// **An engine whose output is the page's**, run as `config` says where the
/// browser takes it.
pub(crate) fn open(config: &EngineConfig) -> Result<AppEngine, String> {
    let device = Box::new(Page::default());
    let mut app = AppEngine::on(device, config, Some(Segment::in_memory()))?;
    app.compile_with(super::apps_faust::compiler());
    // a page holds one engine: its epoch is the one reported
    let _ = EPOCH.set(app.unix_epoch_cell());
    Ok(app)
}

/// **Where the page's worklet writes a block it was given**, interleaved,
/// `BLOCK_SIZE` frames of two channels, before it says so
/// ([`apps_engine_feed`]).
#[wasm_bindgen]
pub fn apps_engine_input(engine: u32) -> u32 {
    // SAFETY: the worklet's alone, and this is its thread.
    unsafe { (*page_of(engine).input.get()).as_ptr() as u32 }
}

/// **The block written at [`apps_engine_input`] is what the next block of the
/// engine reads at its input.**
#[wasm_bindgen]
pub fn apps_engine_feed(engine: u32) {
    let page = page_of(engine);
    // SAFETY: the worklet's alone, and this is its thread.
    let input = unsafe { &*page.input.get() };
    page.within(|_, ring| {
        for sample in input {
            // full only when the engine stopped reading, which drops the sample
            let _ = ring.push(*sample);
        }
    });
}

/// **One block of the engine**, processed on the worklet's thread: answers
/// where its interleaved samples are in the memory, `BLOCK_SIZE` frames of
/// `channels`, or 0 once the engine was closed, another taking its place.
#[wasm_bindgen]
pub fn apps_engine_process(engine: u32) -> u32 {
    let page = page_of(engine);
    // SAFETY: the worklet's alone, and this is its thread.
    let (out, rate) = unsafe { (&mut *page.out.get(), &mut *page.rate.get()) };
    let done = page.within(|engine, _| {
        engine.process_block(out);
        let samples = engine.processed_samples();
        page.clock.store(samples, Ordering::Release);
        rate.observe(js_sys::Date::now() / 1000.0, samples);
    });
    done.map_or(0, |()| out.as_ptr() as u32)
}

/// **The engine's sample clock**, read on the worklet's thread between its
/// blocks: what pairs with the context's own frame counter in a client's clock
/// anchor.
#[wasm_bindgen]
pub fn apps_engine_clock(engine: u32) -> f64 {
    page_of(engine).clock.load(Ordering::Acquire) as f64
}

/// **Where the engine's sample 0 stands, in Unix seconds** ([`EPOCH`]).
#[wasm_bindgen]
pub fn apps_engine_epoch() -> f64 {
    EPOCH
        .get()
        .map_or(0.0, |epoch| f64::from_bits(epoch.load(Ordering::Acquire)))
}

/// The frames a block of the engine is ([`apps_engine_process`]).
#[wasm_bindgen]
pub fn apps_engine_block() -> u32 {
    BLOCK_SIZE as u32
}
