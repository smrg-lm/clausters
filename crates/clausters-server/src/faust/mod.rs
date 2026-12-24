//! The FaustDef family: one def kind, two backends.
//!
//! A `FaustDef` is a compiled Faust program the node tree can instantiate, and
//! the `faust` feature means exactly that the family exists -- **not** that
//! libfaust is linked in. Which compiler produces the def and how an instance
//! is computed depend on the target:
//!
//! - **Native** -- libfaust with the LLVM JIT, embedded through the
//!   hand-written [`ffi`] binding. [`compiler`] runs the dedicated compilation
//!   thread, [`boxes`] and [`signals`] map the JSON def formats to the Box and
//!   Signal APIs, [`factory`] owns a compiled factory and [`cache`] persists
//!   its bitcode. The decision log records why libfaust is built from source
//!   and the binding is ours: distro packages ship without the LLVM backend
//!   and without headers, and the existing crates (`faust-build`,
//!   `faust-types`) do build-time Faust->Rust codegen, not JIT embedding.
//! - **wasm32** -- a page has no LLVM, so the compiler is `libfaust-wasm`
//!   running in the engine's Worker and the def arrives as a **second wasm
//!   module linked into the engine's own linear memory**, its `compute` reached
//!   through the engine's `__indirect_function_table`. `compiler_web` is the
//!   queue the host drains and answers; `synth_web` is the node, `math` the
//!   functions a module imports, and `shared` the same link in an engine whose
//!   memory several threads share, as the applications' is. See
//!   `docs/decisions.md`, "The page's Faust is a second wasm module linked into
//!   the engine's own memory".
//!
//! Both backends publish the same `faust::compiler` and `faust::synth` paths,
//! so everything above them -- the def table, `/def_send faust`, `/node_set`,
//! the bus mapping, the done actions -- is one piece of code.
//!
//! Threading contract on the native side (see the `faust-embedding` skill):
//! everything in `ffi` except `computeCDSPInstance` allocates or locks and must
//! stay off the audio thread; the lib context is global and single-threaded --
//! the dedicated compiler thread serializes it naturally. In a page the same
//! separation is the Worker's, and the audio thread only ever calls the
//! module's `compute`.

// The def formats and the binding they drive: one interpreter on both
// targets. On wasm32 the `ffi` symbols are not linked but **imported** -- the
// page binds them to the compiler it carries (see `compiler_web`).
pub mod args;
pub mod boxes;
pub mod ffi;
pub mod json_ui;
pub mod json_util;
pub mod signals;
pub mod soundfile;
pub mod wasm_module;

pub mod record;

// The LLVM JIT's own: a factory to own, and a bitcode cache to persist it in.
#[cfg(not(target_arch = "wasm32"))]
pub mod cache;
#[cfg(not(target_arch = "wasm32"))]
pub mod factory;
#[cfg(not(target_arch = "wasm32"))]
pub mod lock;

#[cfg(not(target_arch = "wasm32"))]
pub mod compiler;
#[cfg(target_arch = "wasm32")]
#[path = "compiler_web.rs"]
pub mod compiler;

// The page's own: the libm a module imports, and a module linked into an
// engine that runs on several threads.
#[cfg(target_arch = "wasm32")]
pub mod math;
#[cfg(target_arch = "wasm32")]
pub mod shared;

pub mod node;
#[cfg(not(target_arch = "wasm32"))]
pub mod synth;
#[cfg(target_arch = "wasm32")]
#[path = "synth_web.rs"]
pub mod synth;

/// One named parameter of a Faust def, as declared by its UI elements. The
/// same shape whichever backend compiled the def: `/node_set` writes the value
/// into the instance's zone, and the control index is this parameter's
/// position in declaration order.
pub struct ParamSpec {
    pub name: String,
    pub init: f32,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    /// What its `[unit:...]` declares it is measured in.
    pub unit: Option<String>,
    /// What its `[band:...]` declares it is of an equalizer's band
    /// ([`clausters_core::graphs::bands`]).
    pub band: Option<String>,
    /// Whether its `[scale:log]` asks for equal ratios over equal travel.
    pub log: bool,
}

impl ParamSpec {
    /// A parameter with its range and no metadata read yet.
    pub fn new(name: String, [init, min, max, step]: [f32; 4]) -> Self {
        Self {
            name,
            init,
            min,
            max,
            step,
            unit: None,
            band: None,
            log: false,
        }
    }

    /// **Reads one metadata declaration of the widget** into how it is
    /// drawn: `[unit:Hz]` is its unit, `[scale:log]` its exponential range and
    /// `[band:low freq]` its part of a band, where it reads as one. Any other
    /// key says nothing a control's display holds, and both
    /// walks (`faust::synth`'s and `json_ui`'s) read through this one so
    /// they agree.
    pub fn declare(&mut self, key: &str, value: &str) {
        match key {
            "unit" if !value.trim().is_empty() => self.unit = Some(value.trim().to_string()),
            "band" if clausters_core::graphs::bands::declared(value).is_ok() => {
                self.band = Some(value.trim().to_string());
            }
            "scale" => self.log = value.trim() == "log",
            _ => {}
        }
    }
}

/// **Forgets the def kept as `name` in `dir`**: its record, and the bitcode a
/// native server keeps beside it.
pub fn forget(dir: &std::path::Path, name: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    cache::remove(dir, name);
    #[cfg(target_arch = "wasm32")]
    record::remove(dir, name);
}

/// Cache work attached to a compile request (see
/// `crate::server::defstore`): present when persistence is on, and for an
/// ephemeral def. In a page the host that compiles keeps every compile with one
/// by its content, in the page's own storage, and what is kept in `dir` is the
/// record.
pub struct CacheJob {
    /// `<data>/defs/faustdefs`, where the record and bitcode live.
    pub dir: std::path::PathBuf,
    /// On a startup reload, the record to restore: the compiler tries its
    /// bitcode first and recompiles only on a miss. `None` for a live
    /// `/def_send faust`, which always compiles fresh and then (re)writes
    /// the cache.
    pub restore: Option<record::FaustRecord>,
    /// **Cached by content** rather than by name: an ephemeral def, whose
    /// name is new every time it is sent. The compiler looks for a compile
    /// of the same content first and writes one after a miss
    /// (`cache::content_key`); no record is kept, since nothing reloads an
    /// ephemeral def.
    pub by_content: bool,
}

/// **A compilation asked for**, whichever backend carries it out: a thread
/// over libfaust natively, the page's compiler in a tab.
pub struct CompileRequest {
    pub name: String,
    pub payload: CompilePayload,
    /// Who asked: the async reply goes back to this client. `None` for an
    /// internal startup reload, which has no requester to answer.
    pub client: Option<crate::osc::ClientId>,
    /// Bitcode cache read/write, when there is one. Boxed so a bounced
    /// submit error stays small.
    pub cache: Option<Box<CacheJob>>,
}

/// **A compilation done**, as the command loop answers it.
pub struct CompileResult {
    pub name: String,
    pub client: Option<crate::osc::ClientId>,
    /// The compiled def, or a human-readable compiler error destined for the
    /// `/fail` reply verbatim.
    pub outcome: Result<synth::FaustDef, String>,
}

/// What `/def_send faust` carries: one of the three def formats. Shared by
/// both backends -- the wire is the same in a window and in a tab.
pub enum CompilePayload {
    /// Raw Faust source code.
    Source(String),
    /// JSON box graph (see [`boxes`] for the schema).
    Json(String),
    /// JSON signal tree, root `{"signals": ...}` (see [`signals`]).
    Signal(String),
}

impl CompilePayload {
    /// Classifies a `/def_send faust` def string: raw Faust source unless it
    /// starts with `{`, then a signal tree if the JSON object has a top-level
    /// `"signals"` key, otherwise a box tree. The sniff is unambiguous --
    /// Faust source never starts with `{`, and a box def's root is a single
    /// box node (`{"op": ...}`), never an object keyed by `"signals"`.
    pub fn classify(def: String) -> Self {
        if !def.trim_start().starts_with('{') {
            return Self::Source(def);
        }
        let is_signal = serde_json::from_str::<serde_json::Value>(&def)
            .ok()
            .and_then(|v| v.as_object().map(|o| o.contains_key("signals")))
            .unwrap_or(false);
        if is_signal {
            Self::Signal(def)
        } else {
            Self::Json(def)
        }
    }

    /// The format's wire name, as the host's compile job carries it.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Source(_) => "source",
            Self::Json(_) => "boxes",
            Self::Signal(_) => "signals",
        }
    }

    /// The def text itself, whichever format it is in.
    pub fn text(&self) -> &str {
        match self {
            Self::Source(s) | Self::Json(s) | Self::Signal(s) => s,
        }
    }
}
