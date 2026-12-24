//! `FaustSynth` in a page: a Faust wasm module linked into the engine's memory.
//!
//! The native backend holds an opaque libfaust instance pointer and calls
//! `computeCDSPInstance` once per block. Here the instance is a struct **we**
//! allocate inside the engine's own linear memory, and `compute` is a function
//! of a second wasm module whose `env.memory` is that same memory -- reached
//! through the engine's `__indirect_function_table`, so the call is a plain
//! `call_indirect` with no JavaScript frame on the audio path. See
//! `docs/decisions.md`, "The page's Faust is a second wasm module linked into
//! the engine's own memory".
//!
//! Everything around the call is the native node's own code, shared rather
//! than copied: [`FaustBody`] (`faust::node`) holds the zones, their bus maps
//! and the staging buffers, and both backends' `FaustSynth` delegate to it.
//!
//! # What the host must have done first
//!
//! [`FaustDef::link`] is handed table indices, not bytes. The host compiles the
//! def in the Worker, strips the module's data segment
//! ([`crate::faust::wasm_module::strip_data_section`]), instantiates it against
//! the engine's memory and table with its math imports bound to the engine's
//! own exports, and passes the resulting slots here. A wrong index is a
//! signature mismatch at the first `call_indirect`, which traps rather than
//! corrupting anything.

use std::sync::Arc;

use crate::dsp::buffer::BufferPool;
use crate::dsp::{NUM_AUDIO_BUSES, ProcessCtx};
use crate::faust::ffi;
use crate::faust::json_ui::{DefLayout, SoundfileSlot};
use crate::faust::node::{self, FaustBody};
use crate::faust::shared::catch_up;
use crate::faust::soundfile::SoundfileData;
use crate::node::SynthNode;

pub use crate::faust::ParamSpec;

/// `void compute(dsp*, int count, float** inputs, float** outputs)` -- the ABI
/// the Faust wasm backend emits, and the one `computeCDSPInstance` has.
type ComputeFn = extern "C" fn(*mut u8, i32, *mut *mut f32, *mut *mut f32);
/// `void init(dsp*, int sampleRate)`.
type InitFn = extern "C" fn(*mut u8, i32);

/// A compiled Faust def ready to instantiate. Holds no memory of its own: the
/// module lives in the engine's instance for the page's lifetime and the def
/// only remembers where its entry points landed in the table.
pub struct FaustDef {
    compute: ComputeFn,
    init: InitFn,
    /// Byte size of one DSP struct, from the compiler's JSON (`"size"`).
    struct_bytes: usize,
    /// Byte offset of each parameter's zone inside the struct, aligned with
    /// `params` (`"index"` per UI element).
    offsets: Vec<usize>,
    pub params: Vec<ParamSpec>,
    pub num_inputs: usize,
    pub num_outputs: usize,
    /// What its source declares it is (`declare kind`, `declare tags`).
    pub declared: clausters_core::graphs::plugin_catalog::Declared,
    /// How many of its bargraphs say its gain reduction (`reduction`), one a
    /// channel.
    pub reduction: usize,
    /// Byte offset of each of them.
    reductions: Vec<usize>,
    /// Each `soundfile` the def declares. The wasm backend moves those fields
    /// to the front of the DSP struct and leaves them for whoever instantiates
    /// it to fill.
    soundfiles: Vec<SoundfileSlot>,
}

// SAFETY: a def is immutable after `link`, and the two function pointers are
// table indices. An engine that is one instance has one table; one that runs on
// several threads has a table each, and `shared::catch_up`, before every call
// through them, puts the def at the same indices in the caller's. Nothing here
// is mutated after construction.
unsafe impl Send for FaustDef {}
unsafe impl Sync for FaustDef {}

impl FaustDef {
    /// Adopts a module the host has already instantiated against the engine.
    ///
    /// # Safety
    /// `compute` and `init` must be live slots of the engine's
    /// `__indirect_function_table` holding functions with exactly the
    /// signatures above, belonging to a module instantiated against **this**
    /// linear memory, and `struct_bytes`/`offsets` must be the ones that
    /// module's own JSON declared. A mismatch is undefined behaviour in the
    /// engine's memory, not a Faust error.
    pub unsafe fn link(compute: u32, init: u32, layout: DefLayout) -> Result<Self, String> {
        let DefLayout {
            struct_bytes,
            params,
            offsets,
            num_inputs,
            num_outputs,
            soundfiles,
            declared,
            reductions,
        } = layout;
        if compute == 0 || init == 0 {
            return Err("faust module exports landed at table slot 0".into());
        }
        if offsets.len() != params.len() {
            return Err(format!(
                "faust def declares {} parameters but {} zone offsets",
                params.len(),
                offsets.len()
            ));
        }
        if let Some(bad) = offsets
            .iter()
            .chain(&reductions)
            .find(|o| **o + 4 > struct_bytes)
        {
            return Err(format!(
                "faust parameter zone at byte {bad} is outside the {struct_bytes}-byte struct"
            ));
        }
        // A `Soundfile*` is a pointer, so four bytes on this target, and it is
        // checked for the same reason a zone is: what goes in there is written
        // by us into the engine's own memory.
        if let Some(bad) = soundfiles.iter().find(|s| s.offset + 4 > struct_bytes) {
            return Err(format!(
                "faust soundfile field at byte {} is outside the {struct_bytes}-byte struct",
                bad.offset
            ));
        }
        if num_inputs > NUM_AUDIO_BUSES || num_outputs > NUM_AUDIO_BUSES {
            return Err(format!(
                "def has {num_inputs} inputs / {num_outputs} outputs, more than the {NUM_AUDIO_BUSES} audio buses"
            ));
        }
        // On wasm32 a function pointer *is* its table index, so the two
        // transmutes below are the whole of the linking step.
        let (compute, init) = unsafe {
            (
                std::mem::transmute::<usize, ComputeFn>(compute as usize),
                std::mem::transmute::<usize, InitFn>(init as usize),
            )
        };
        Ok(Self {
            compute,
            init,
            struct_bytes,
            offsets,
            params,
            num_inputs,
            num_outputs,
            declared,
            reduction: reductions.len(),
            reductions,
            soundfiles,
        })
    }

    /// Control reference for `/synth_new`/`/node_set` by name
    /// ([`node::control_index`]).
    pub fn control_index(&self, name: &str) -> Option<u32> {
        node::control_index(&self.params, (self.sidechain(), self.reduction), name)
    }

    /// **How many of its inputs, the last ones, are its sidechain** (`declare
    /// sidechain "1";`), read from the buses its `sidechain` control says.
    pub fn sidechain(&self) -> usize {
        self.declared.sidechain.min(self.num_inputs)
    }
}

/// A live instance in the node tree. See the module docs.
pub struct FaustSynth {
    /// Keeps the def (and with it the entry points) alive for this instance.
    def: Arc<FaustDef>,
    /// The DSP struct itself. `f64` elements so the allocation is 8-byte
    /// aligned, which is what the widest field Faust emits needs.
    dsp: Vec<f64>,
    /// Everything around `compute`, over the zones inside `dsp`.
    body: FaustBody,
    /// Backing memory for the instance's `soundfile` fields, one per declared
    /// `soundfile`. Kept alive for the instance's life: the DSP holds raw
    /// pointers into it.
    _soundfiles: Vec<SoundfileData>,
    /// The rate `init` was given, for a reset's.
    sample_rate: i32,
    /// Room for the controls while a reset runs `init`, which puts them back
    /// to their defaults: allocated here so the reset does not.
    held: Vec<f32>,
}

// SAFETY: the struct is owned exclusively and the zone pointers reach into
// that same allocation. Only one thread touches the synth at a time: built on
// the network thread, handed to the audio thread through the command FIFO,
// returned through the garbage FIFO, dropped on the network thread.
unsafe impl Send for FaustSynth {}

impl FaustSynth {
    /// Instantiates the def at the engine's sample rate (frozen by `init`).
    /// Allocates: network thread only. `buffers` is the pool a
    /// `soundfile("<bufnum>", n)` names, read here as a snapshot.
    pub fn new(def: Arc<FaustDef>, sample_rate: f32, buffers: &BufferPool) -> Result<Self, String> {
        let words = def.struct_bytes.div_ceil(8).max(1);
        let mut dsp = vec![0.0f64; words];
        let base = dsp.as_mut_ptr() as *mut u8;
        // The soundfile fields go in **before** `init`: the wasm backend moves
        // them to the front of the struct and `instanceInit` reads a file's
        // sample rate out of them. A null there is what made a def that
        // declares one silent rather than sounding.
        let mut soundfiles = Vec::with_capacity(def.soundfiles.len());
        for slot in &def.soundfiles {
            let buffer = slot
                .bufnum
                .and_then(|i| buffers.get(i).and_then(|held| held.clone()));
            let data = SoundfileData::new(buffer.as_deref());
            // SAFETY: `offset + 4` was checked against `struct_bytes` in
            // `link`, and the allocation covers that many bytes. The address
            // stays valid because `data` is kept in `_soundfiles` for as long
            // as the instance lives.
            unsafe {
                let field = base.add(slot.offset) as *mut u32;
                field.write_unaligned(&*data.soundfile as *const ffi::Soundfile as u32);
            }
            soundfiles.push(data);
        }
        catch_up();
        (def.init)(base, sample_rate as i32);
        // SAFETY: every offset was checked against `struct_bytes` in `link`,
        // and the allocation covers that many bytes.
        let zones_at = |offsets: &[usize]| -> Vec<*mut f32> {
            offsets
                .iter()
                .map(|o| unsafe { base.add(*o) } as *mut f32)
                .collect()
        };
        let zones = zones_at(&def.offsets);
        let held = vec![0.0; zones.len()];
        let body = FaustBody::new(
            (zones, zones_at(&def.reductions)),
            (def.num_inputs, def.sidechain()),
            def.num_outputs,
        );
        Ok(Self {
            def,
            dsp,
            body,
            _soundfiles: soundfiles,
            sample_rate: sample_rate as i32,
            held,
        })
    }
}

impl SynthNode for FaustSynth {
    fn control_state(&self, index: usize) -> Option<(f32, crate::node::ControlMap)> {
        self.body.control_state(index)
    }

    fn process(&mut self, ctx: &mut ProcessCtx) {
        catch_up();
        let (compute, dsp) = (self.def.compute, self.dsp.as_mut_ptr() as *mut u8);
        self.body.process(ctx, |frames, inputs, outputs| {
            compute(dsp, frames, inputs, outputs)
        });
    }

    fn set_control(&mut self, index: u32, value: f32) {
        self.body.set_control(index, value);
    }

    /// The wasm module exports `init` and not `instanceClear`, so the state
    /// is cleared by `init` with the controls held across it -- the same
    /// state the native backend's `instanceClear` leaves.
    fn reset(&mut self) {
        for (i, held) in self.held.iter_mut().enumerate() {
            *held = self.body.control_state(i).map_or(0.0, |(v, _)| v);
        }
        catch_up();
        (self.def.init)(self.dsp.as_mut_ptr() as *mut u8, self.sample_rate);
        for (i, held) in self.held.iter().enumerate() {
            self.body.write_zone(i, *held);
        }
    }

    fn map_control(&mut self, index: u32, bus: i32, audio: bool) {
        self.body.map_control(index, bus, audio);
    }

    /// The whole instance counts as one UGen in `/server_status.reply`.
    fn ugen_count(&self) -> usize {
        1
    }
}
