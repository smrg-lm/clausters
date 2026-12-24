//! `FaustSynth`: a JIT-compiled Faust instance living in the node tree.
//!
//! [`FaustDef`] is what the def table stores: the compiled factory plus the
//! parameters and I/O arity discovered by probing one throwaway instance on
//! the compiler thread. [`FaustSynth`] is the per-node instance: built on the
//! network thread (`createCDSPInstance` + `init` allocate), processed on the
//! audio thread (`compute` is the only RT-safe libfaust call) and dropped on
//! the network thread via the garbage FIFO.
//!
//! # Idle instances
//!
//! Making an instance and freeing one write libfaust's global table, which
//! a compile writes too, so both run under the libfaust lock
//! ([`crate::faust::lock`]) -- and the network thread does not wait for a
//! compile to take it. So a def keeps a few **idle instances**: the probe's,
//! and those of the synths freed (up to [`IDLE`]). A synth is built from an
//! idle one when there is one, which touches no table, and `init` makes it
//! as good as new; a def left with none is given one again by the lock's
//! next holder. Only a def with none idle, while a compile holds the lock,
//! waits for it. An instance freed past [`IDLE`] is freed under the lock,
//! by the next holder if a compile holds it.
//!
//! # Controls
//!
//! Control indices `0..params.len()` are the def's UI parameters in
//! declaration order; `/node_set` writes the value through the instance's
//! `FAUSTFLOAT*` zone -- a plain aligned store, RT-safe (Faust reads zones at
//! block boundaries). Two reserved names follow the Faust parameters:
//! `"out"` (index `params.len()`) and `"in"` (one past it), the first audio
//! bus the synth's outputs/inputs map to. A def that declares how many of its
//! inputs are its sidechain (`declare sidechain "1";`) has one more,
//! `"sidechain"`, the first bus those last inputs read; negative, its default,
//! they read silence. Parameter names are the bare UI
//! labels (group paths are ignored); on a collision the first declaration
//! wins. Defaults: `out = 0` (hardware), `in = 0`.
//!
//! # Bus mapping
//!
//! Faust I/O is non-interleaved `float**`, the same layout as our buses, but
//! the synth stages through private block buffers: outputs **sum** into the
//! buses (`Out` UGen semantics, so synths mix) and inputs are copied out
//! before outputs are written (an in-place `in == out` chain stays correct).

use std::ffi::{CStr, c_char, c_void};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

use crate::dsp::buffer::BufferPool;
use crate::dsp::{NUM_AUDIO_BUSES, ProcessCtx};
use crate::faust::factory::FaustFactory;
use crate::faust::ffi;
use crate::faust::lock::{self, Leftover, ffi_lock, try_ffi_lock};
use crate::faust::node::{self, FaustBody};
use crate::faust::soundfile::SoundfileData;
use crate::node::SynthNode;
use clausters_core::graphs::plugin_catalog::REDUCTION;

pub use crate::faust::ParamSpec;

/// A compiled Faust def ready to instantiate: the factory plus the metadata
/// shared by every instance. The def table holds it as `Arc<FaustDef>` and
/// every [`FaustSynth`] keeps a clone, so `/def_free` with live synths cannot
/// delete the factory under them (`deleteCDSPFactory` with live instances is
/// UB).
pub struct FaustDef {
    // Freed after the idle instances (`Drop`): freeing a factory frees what
    // libfaust's table still lists of it.
    factory: FaustFactory,
    pub params: Vec<ParamSpec>,
    pub num_inputs: usize,
    pub num_outputs: usize,
    /// What its source declares it is (`declare kind`, `declare tags`).
    pub declared: clausters_core::graphs::plugin_catalog::Declared,
    /// How many of its bargraphs say its gain reduction (`reduction`), one a
    /// channel.
    pub reduction: usize,
    /// Instances nobody plays, the next synths' (see the module docs).
    idle: Mutex<Vec<Idle>>,
}

/// How many idle instances a def keeps: what a phrase of notes frees and
/// the next one takes again, never more than were playing at once.
pub const IDLE: usize = 8;

/// **An instance nobody plays**: made of its def's factory, and so listed in
/// libfaust's table, with the memory its `soundfile` zones last pointed at.
/// It is never computed until `init` and the UI walk make it a synth's.
struct Idle {
    dsp: NonNull<ffi::llvm_dsp>,
    soundfiles: Vec<SoundfileData>,
}

// SAFETY: owned by one def or one synth at a time; only its owner's thread
// touches it, and the def's mutex hands it over.
unsafe impl Send for Idle {}

impl Idle {
    /// Frees it, and leaves its soundfiles' memory to drop after: the
    /// instance goes first. The caller holds the libfaust lock.
    fn free(self) -> Leftover {
        unsafe { ffi::deleteCDSPInstance(self.dsp.as_ptr()) };
        Some(Box::new(Memory {
            _soundfiles: self.soundfiles,
        }))
    }
}

/// Soundfile memory an instance no longer points at, on its way out.
struct Memory {
    _soundfiles: Vec<SoundfileData>,
}

// SAFETY: nothing points into it any more; it is only dropped.
unsafe impl Send for Memory {}

impl FaustDef {
    /// Probes a throwaway instance to discover parameters and I/O arity.
    /// Allocates and must run off the audio thread (the compiler thread does,
    /// right after creating the factory).
    pub fn probe(factory: FaustFactory) -> Result<Self, String> {
        // The probe's instance is libfaust's too, and its teardown raced a
        // compile on another thread (a SIGSEGV in `llvm_dsp::~llvm_dsp`), so
        // it is made under the lock every compile holds -- and kept, as the
        // def's first idle instance, rather than freed.
        let guard = ffi_lock();
        let dsp = unsafe { ffi::createCDSPInstance(factory.as_ptr()) };
        let Some(dsp) = NonNull::new(dsp) else {
            return Err("probe instance creation failed".into());
        };
        // Parameters and arity do not depend on the sample rate; any valid
        // one will do for the probe.
        unsafe { ffi::initCDSPInstance(dsp.as_ptr(), 48_000) };
        // No buffers during the probe: any `soundfile` zone gets a silent
        // placeholder, kept with the idle instance its zones point into.
        let ui = collect_ui(dsp.as_ptr(), None);
        let declared = collect_declared(dsp.as_ptr());
        let num_inputs = unsafe { ffi::getNumInputsCDSPInstance(dsp.as_ptr()) } as usize;
        let num_outputs = unsafe { ffi::getNumOutputsCDSPInstance(dsp.as_ptr()) } as usize;
        let probed = Idle {
            dsp,
            soundfiles: ui.soundfiles,
        };
        if num_inputs > NUM_AUDIO_BUSES || num_outputs > NUM_AUDIO_BUSES {
            drop(probed.free());
            drop(guard);
            return Err(format!(
                "def has {num_inputs} inputs / {num_outputs} outputs, more than the {NUM_AUDIO_BUSES} audio buses"
            ));
        }
        drop(guard);
        Ok(Self {
            factory,
            params: ui.specs,
            num_inputs,
            num_outputs,
            declared,
            reduction: ui.reductions.len(),
            idle: Mutex::new(vec![probed]),
        })
    }

    /// **An instance for a new synth**: an idle one if the def has one,
    /// and a def left with none is given one again by the lock's next
    /// holder. Else one made under the libfaust lock, waited for only here,
    /// while a compile holds it.
    fn instance(self: &Arc<Self>) -> Result<Idle, String> {
        let (taken, emptied) = {
            let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
            let taken = idle.pop();
            (taken, idle.is_empty())
        };
        if let Some(idle) = taken {
            if emptied {
                self.refill();
            }
            return Ok(idle);
        }
        let guard = try_ffi_lock().unwrap_or_else(ffi_lock);
        let made = self.make();
        drop(guard);
        made
    }

    /// A new instance. The caller holds the libfaust lock.
    fn make(&self) -> Result<Idle, String> {
        let dsp = unsafe { ffi::createCDSPInstance(self.factory.as_ptr()) };
        NonNull::new(dsp)
            .map(|dsp| Idle {
                dsp,
                soundfiles: Vec::new(),
            })
            .ok_or_else(|| "Faust instance creation failed".into())
    }

    /// **One idle instance again**, made by the lock's next holder, for a
    /// def that still has synths to come and none idle.
    fn refill(self: &Arc<Self>) {
        let def = Arc::clone(self);
        lock::later(move || {
            let wanted = Arc::strong_count(&def) > 1
                && def
                    .idle
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_empty();
            if wanted && let Ok(idle) = def.make() {
                def.idle
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(idle);
            }
            // the def may go with this, which frees under the lock again
            Some(Box::new(def))
        });
    }

    /// **A synth's instance, given back**: kept idle while the def keeps
    /// fewer than [`IDLE`], else freed under the libfaust lock.
    fn give_back(&self, instance: Idle) {
        let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
        if idle.len() < IDLE {
            idle.push(instance);
            return;
        }
        drop(idle);
        lock::later(move || instance.free());
    }

    /// How many idle instances the def keeps now.
    pub fn idle(&self) -> usize {
        self.idle.lock().unwrap_or_else(|e| e.into_inner()).len()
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

    pub fn factory(&self) -> &FaustFactory {
        &self.factory
    }
}

impl Drop for FaustDef {
    /// The idle instances are freed under the libfaust lock, before the
    /// factory (the field, dropped after this) is: either both now, or both
    /// by the lock's next holder, in that order.
    fn drop(&mut self) {
        let idle = std::mem::take(self.idle.get_mut().unwrap_or_else(|e| e.into_inner()));
        if !idle.is_empty() {
            lock::later(move || {
                let memory: Vec<Leftover> = idle.into_iter().map(Idle::free).collect();
                Some(Box::new(memory))
            });
        }
    }
}

/// A live instance in the node tree. See the module docs for the threading
/// and control conventions.
pub struct FaustSynth {
    /// Keeps the factory alive for as long as this instance exists.
    _def: Arc<FaustDef>,
    dsp: NonNull<ffi::llvm_dsp>,
    /// Everything around `compute`, over the instance's zones.
    body: FaustBody,
    /// Backing memory for the instance's `soundfile` zones (one per declared
    /// `soundfile`). Kept alive for the instance's lifetime; the DSP holds raw
    /// pointers into it. Goes back with the instance (see `Drop`), and is
    /// dropped after `deleteCDSPInstance` or once an idle instance's zones
    /// point elsewhere.
    _soundfiles: Vec<SoundfileData>,
}

// SAFETY: the instance pointer is owned exclusively and the zone pointers
// reach into that same instance. Only one thread touches the synth at a
// time: built on the network thread, handed to the audio thread through the
// command FIFO, returned through the garbage FIFO (both provide the
// necessary synchronization), dropped on the network thread.
unsafe impl Send for FaustSynth {}

impl FaustSynth {
    /// Instantiates the def at the engine's sample rate (frozen by `init`;
    /// see PLAN.md on hot SR changes). Allocates: network thread only.
    pub fn new(def: Arc<FaustDef>, sample_rate: f32, buffers: &BufferPool) -> Result<Self, String> {
        // `init` makes an idle instance as good as a new one: the sample
        // rate's constants, the controls at their defaults, the state cleared.
        let Idle {
            dsp,
            soundfiles: stale,
        } = def.instance()?;
        unsafe { ffi::initCDSPInstance(dsp.as_ptr(), sample_rate as i32) };
        // `soundfile` zones, if any, are filled here from the server buffer the
        // def's `soundfile("<bufnum>", n)` names -- before any `compute`; what
        // an idle instance's zones pointed at goes once they point elsewhere.
        let ui = collect_ui(dsp.as_ptr(), Some(buffers));
        drop(stale);
        debug_assert_eq!(
            ui.zones.len(),
            def.params.len(),
            "instance UI must match the def probe"
        );
        let body = FaustBody::new(
            (ui.zones, ui.reductions),
            (def.num_inputs, def.sidechain()),
            def.num_outputs,
        );
        Ok(Self {
            _def: def,
            dsp,
            body,
            _soundfiles: ui.soundfiles,
        })
    }
}

impl SynthNode for FaustSynth {
    fn control_state(&self, index: usize) -> Option<(f32, crate::node::ControlMap)> {
        self.body.control_state(index)
    }

    fn process(&mut self, ctx: &mut ProcessCtx) {
        let dsp = self.dsp.as_ptr();
        self.body.process(ctx, |frames, inputs, outputs| unsafe {
            ffi::computeCDSPInstance(dsp, frames, inputs, outputs);
        });
    }

    fn set_control(&mut self, index: u32, value: f32) {
        self.body.set_control(index, value);
    }

    fn reset(&mut self) {
        unsafe { ffi::instanceClearCDSPInstance(self.dsp.as_ptr()) };
    }

    fn map_control(&mut self, index: u32, bus: i32, audio: bool) {
        self.body.map_control(index, bus, audio);
    }

    /// The whole JIT instance counts as one UGen in `/server_status.reply`.
    fn ugen_count(&self) -> usize {
        1
    }
}

impl Drop for FaustSynth {
    /// Gives the instance back to its def, idle or freed: must run off the
    /// audio thread. Freed nodes always leave through the garbage FIFO and
    /// drop on the network thread; the `def` Arc (and with it the factory)
    /// outlives this call by definition.
    fn drop(&mut self) {
        self._def.give_back(Idle {
            dsp: self.dsp,
            soundfiles: std::mem::take(&mut self._soundfiles),
        });
    }
}

/// Output of one `buildUserInterface` walk: parameter specs and the matching
/// zone pointers (declaration order), plus any `soundfile` backing memory and,
/// while walking, the buffer pool to fill them from.
struct CollectedUi {
    specs: Vec<ParamSpec>,
    zones: Vec<*mut f32>,
    /// The zones of the bargraphs named `reduction`.
    reductions: Vec<*mut f32>,
    /// Buffer pool to resolve `soundfile("<bufnum>", n)`, as a raw pointer so
    /// the struct can cross the FFI boundary without a lifetime. Null during
    /// the probe (no buffers): soundfiles get silent placeholders. Only read
    /// inside `collect_ui`, where the real borrow is alive.
    buffers: *const BufferPool,
    soundfiles: Vec<SoundfileData>,
    /// The `declare`s since the last widget, `(zone, key, value)`.
    declared: Vec<(*mut f32, String, String)>,
}

fn collect_ui(dsp: *mut ffi::llvm_dsp, buffers: Option<&BufferPool>) -> CollectedUi {
    let mut ui = CollectedUi {
        specs: Vec::new(),
        zones: Vec::new(),
        reductions: Vec::new(),
        buffers: buffers.map_or(std::ptr::null(), |b| b as *const BufferPool),
        soundfiles: Vec::new(),
        declared: Vec::new(),
    };
    let mut glue = ffi::UIGlue {
        uiInterface: &mut ui as *mut CollectedUi as *mut c_void,
        openTabBox: open_box,
        openHorizontalBox: open_box,
        openVerticalBox: open_box,
        closeBox: close_box,
        addButton: add_button,
        addCheckButton: add_button,
        addVerticalSlider: add_slider,
        addHorizontalSlider: add_slider,
        addNumEntry: add_slider,
        addHorizontalBargraph: add_bargraph,
        addVerticalBargraph: add_bargraph,
        addSoundfile: add_soundfile,
        declare,
    };
    unsafe { ffi::buildUserInterfaceCDSPInstance(dsp, &mut glue) };
    ui
}

unsafe fn collector<'a>(ui: *mut c_void) -> &'a mut CollectedUi {
    unsafe { &mut *(ui as *mut CollectedUi) }
}

unsafe fn add_param(ui: *mut c_void, label: *const c_char, zone: *mut f32, spec: [f32; 4]) {
    let ui = unsafe { collector(ui) };
    let name = unsafe { CStr::from_ptr(label) }
        .to_string_lossy()
        .into_owned();
    let mut param = ParamSpec::new(name, spec);
    // libfaust declares a widget's metadata on its zone just before adding
    // it; what was declared on another zone (or on none, the def's own) is
    // not this widget's.
    for (on, key, value) in ui.declared.drain(..) {
        if on == zone {
            param.declare(&key, &value);
        }
    }
    ui.specs.push(param);
    ui.zones.push(zone);
}

unsafe extern "C" fn add_slider(
    ui: *mut c_void,
    label: *const c_char,
    zone: *mut f32,
    init: f32,
    min: f32,
    max: f32,
    step: f32,
) {
    unsafe { add_param(ui, label, zone, [init, min, max, step]) };
}

unsafe extern "C" fn add_button(ui: *mut c_void, label: *const c_char, zone: *mut f32) {
    unsafe { add_param(ui, label, zone, [0.0, 0.0, 1.0, 1.0]) };
}

// Group structure is flattened (bare labels) and passive widgets are not
// settable controls: ignored, but the bargraphs that say the gain reduction.
unsafe extern "C" fn open_box(_ui: *mut c_void, _label: *const c_char) {}
unsafe extern "C" fn close_box(_ui: *mut c_void) {}
unsafe extern "C" fn add_bargraph(
    ui: *mut c_void,
    label: *const c_char,
    zone: *mut f32,
    _min: f32,
    _max: f32,
) {
    let label = unsafe { CStr::from_ptr(label) };
    if label.to_bytes() == REDUCTION.as_bytes() {
        unsafe { collector(ui) }.reductions.push(zone);
    }
}
/// `soundfile("<label>", n)`: bind the zone to a `Soundfile` filled from the
/// server buffer whose index is the (integer) label or url; a non-numeric name
/// or an empty/missing slot yields a silent placeholder so `compute` is always
/// safe. The data is owned by `CollectedUi::soundfiles` and lives as long as
/// the instance.
unsafe extern "C" fn add_soundfile(
    ui: *mut c_void,
    label: *const c_char,
    url: *const c_char,
    sf_zone: *mut *mut c_void,
) {
    let ui = unsafe { collector(ui) };
    let parse = |p: *const c_char| -> Option<usize> {
        if p.is_null() {
            return None;
        }
        unsafe { CStr::from_ptr(p) }
            .to_str()
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
    };
    let bufnum = parse(label).or_else(|| parse(url));
    let buffer = bufnum.and_then(|i| {
        // SAFETY: `buffers` is alive for the whole `collect_ui` call.
        let pool = unsafe { ui.buffers.as_ref() }?;
        pool.get(i).and_then(|slot| slot.clone())
    });
    let data = SoundfileData::new(buffer.as_deref());
    // SAFETY: the boxed struct's address is stable; the instance keeps `data`
    // alive in `_soundfiles`, so the DSP can read it until the synth is freed.
    unsafe { *sf_zone = &*data.soundfile as *const ffi::Soundfile as *mut c_void };
    ui.soundfiles.push(data);
}
/// **What a DSP's source declares it is**: its global `declare`s, read
/// through `Declared::declare`, the rule the page's JSON reading follows
/// too.
fn collect_declared(dsp: *mut ffi::llvm_dsp) -> clausters_core::graphs::plugin_catalog::Declared {
    unsafe extern "C" fn meta(out: *mut c_void, key: *const c_char, value: *const c_char) {
        if out.is_null() || key.is_null() || value.is_null() {
            return;
        }
        // SAFETY: `out` is the `Declared` below, alive for the walk.
        let declared =
            unsafe { &mut *out.cast::<clausters_core::graphs::plugin_catalog::Declared>() };
        let text = |p| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        declared.declare(&text(key), &text(value));
    }
    let mut declared = clausters_core::graphs::plugin_catalog::Declared::default();
    let mut glue = ffi::MetaGlue {
        metaInterface: (&raw mut declared).cast(),
        declare: meta,
    };
    // SAFETY: a live instance, and the glue outlives the call.
    unsafe { ffi::metadataCDSPInstance(dsp, &mut glue) };
    declared
}

/// A metadata declaration (`[unit:Hz]`, `[scale:log]`), kept for the widget
/// added next on the same zone (`add_param`).
unsafe extern "C" fn declare(
    ui: *mut c_void,
    zone: *mut f32,
    key: *const c_char,
    value: *const c_char,
) {
    if zone.is_null() || key.is_null() || value.is_null() {
        return;
    }
    let ui = unsafe { collector(ui) };
    let text = |p| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    ui.declared.push((zone, text(key), text(value)));
}
