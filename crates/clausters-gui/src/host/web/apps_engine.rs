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

use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};

use clausters_app_engine::{AppEngine, BLOCK_SIZE, Engine, InputDoor, Producer};
use wasm_bindgen::prelude::*;

/// How many channels the application's engine plays.
const CHANNELS: usize = 2;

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

/// The rate the page's audio runs at, as the page says it
/// ([`apps_engine_rate`]); 48 kHz until it does.
static RATE: AtomicU32 = AtomicU32::new(0x473b_8000);

#[wasm_bindgen]
extern "C" {
    /// The page's door to its output, from the application's thread: makes
    /// the worklet that processes the engine at `engine`, and answers
    /// whether it could.
    #[wasm_bindgen(js_namespace = __claustersApps, js_name = engine)]
    fn page_engine(engine: u32, rate: f32, channels: u32) -> bool;

    /// The page's door to its input: asks the browser for the microphone,
    /// which [`apps_engine_inputs`] answers.
    #[wasm_bindgen(js_namespace = __claustersApps, js_name = input)]
    fn page_input(channels: u32);
}

/// **The rate the page's audio runs at**: its AudioContext's, said by the
/// page before an application opens an engine.
#[wasm_bindgen]
pub fn apps_engine_rate(rate: f32) {
    RATE.store(rate.to_bits(), Ordering::Release);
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

/// The input of a page: a microphone the browser asks the person for.
struct PageInput;

impl InputDoor for PageInput {
    fn open(&mut self) -> Result<usize, String> {
        match INPUT.load(Ordering::Acquire) {
            open if open > 0 => Ok(open as usize),
            ASKED => Err("the browser is asking for the microphone".into()),
            state => {
                INPUT.store(ASKED, Ordering::Release);
                page_input(INPUTS as u32);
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

    fn round_trip(&self) -> f64 {
        f64::from(f32::from_bits(ROUND_TRIP.load(Ordering::Acquire)))
    }
}

/// **Where the engine's sample 0 stands, in Unix seconds**, as its server
/// keeps it on the page's wall clock: what a client's timetags are anchored
/// to and a client's clock anchor reports ([`apps_engine_epoch`]).
static EPOCH: std::sync::OnceLock<std::sync::Arc<std::sync::atomic::AtomicU64>> =
    std::sync::OnceLock::new();

/// The engine's processing half, the block it writes and the block it reads.
struct PageEngine {
    engine: Engine,
    out: Vec<f32>,
    input: Vec<f32>,
    ring: Producer<f32>,
}

/// **An engine whose output is the page's**: the pair made, the processing
/// half handed to the page's worklet, the handle answered.
pub(crate) fn open() -> Result<AppEngine, String> {
    let rate = f32::from_bits(RATE.load(Ordering::Acquire));
    let (mut app, engine, ring) = AppEngine::detached_with_input(rate, CHANNELS, INPUTS);
    app.input_through(PageInput);
    app.compile_with(super::apps_faust::compiler());
    let page = Box::into_raw(Box::new(PageEngine {
        engine,
        out: vec![0.0; BLOCK_SIZE * CHANNELS],
        input: vec![0.0; BLOCK_SIZE * INPUTS],
        ring,
    }));
    if page_engine(page as u32, rate, CHANNELS as u32) {
        // a page holds one engine: its epoch is the one reported
        let _ = EPOCH.set(app.unix_epoch_cell());
        return Ok(app);
    }
    // SAFETY: the page made no worklet, so nothing else holds the box.
    drop(unsafe { Box::from_raw(page) });
    Err("the page could not make the engine's worklet".into())
}

/// **Where the page's worklet writes a block it was given**, interleaved,
/// `BLOCK_SIZE` frames of two channels, before it says so
/// ([`apps_engine_feed`]).
#[wasm_bindgen]
pub fn apps_engine_input(engine: u32) -> u32 {
    // SAFETY: as `apps_engine_process`: the worklet's box, on its thread.
    let page = unsafe { &*(engine as *const PageEngine) };
    page.input.as_ptr() as u32
}

/// **The block written at [`apps_engine_input`] is what the next block of the
/// engine reads at its input.**
#[wasm_bindgen]
pub fn apps_engine_feed(engine: u32) {
    // SAFETY: as `apps_engine_process`: the worklet's box, on its thread.
    let page = unsafe { &mut *(engine as *mut PageEngine) };
    for sample in &page.input {
        // full only when the engine stopped reading, which drops the sample
        let _ = page.ring.push(*sample);
    }
}

/// **One block of the engine**, processed on the worklet's thread: answers
/// where its interleaved samples are in the memory, `BLOCK_SIZE` frames of
/// `channels`.
#[wasm_bindgen]
pub fn apps_engine_process(engine: u32) -> u32 {
    // SAFETY: `engine` is the box `open` handed the page, which only the
    // worklet processes, one block at a time.
    let page = unsafe { &mut *(engine as *mut PageEngine) };
    page.engine.process_block(&mut page.out);
    page.out.as_ptr() as u32
}

/// **The engine's sample clock**, read on the worklet's thread between its
/// blocks: what pairs with the context's own frame counter in a client's clock
/// anchor.
#[wasm_bindgen]
pub fn apps_engine_clock(engine: u32) -> f64 {
    // SAFETY: as `apps_engine_process`: the worklet's box, read on its thread.
    let page = unsafe { &*(engine as *const PageEngine) };
    page.engine.processed_samples() as f64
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
