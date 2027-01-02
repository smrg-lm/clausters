//! The UGen catalog as **data**: one [`UGenDescriptor`] per kind, holding
//! everything the compiler and engine need (name, arity, rates, bus role,
//! execution mode, constructor). There is no central `match kind { ... }`: the
//! compiler and the bus analysis read descriptor fields, so they stay generic
//! and **adding a UGen is a single entry in `UGENS`** -- the catalog grows
//! without touching general logic.
//!
//! The small closed sets that *are* general logic stay as enums: [`Rate`]
//! (the four calculation rates), [`ExecMode`] (how the synth runs a UGen that
//! needs cross-ugen coordination), [`BusRole`] (its audio-bus role for the
//! dependency analysis) and [`Arity`]. A UGen names one of each; it does
//! not invent new control flow.

use std::sync::Arc;

use crate::dsp::ambi::{BFormat, BKind, DecodeB2, Pan4};
use crate::dsp::analytic::{FreqShift, Hilbert};
use crate::dsp::banks::{Klang, Klank};
use crate::dsp::beat::{BeatTrack, BeatTrack2};
use crate::dsp::binop::{BinOp, BinaryOp};
use crate::dsp::bound::Bound;
use crate::dsp::buf::{
    BufInfo, BufInfoKind, BufRd, BufWr, PlayBuf, RecordBuf, ScopeOut, TransportBufRd,
};
use crate::dsp::chaos::{Chaos, ChaosInterp, ChaosMap, Logistic};
use crate::dsp::conv::{Conv, ConvKind, DirectConv, SignalConv};
use crate::dsp::delay::{Delay, Feedback, Interp};
use crate::dsp::demand::{
    Dbufrd, Dbufwr, Dconst, Demand, DemandEnvGen, Dlist, Dpoll, Dramp, Drandom, Dreset, Dstutter,
    Dswitch, Dswitch1, Duty, DutyKind, ListOrder, RampKind, RandKind,
};
use crate::dsp::disk::{DiskIn, DiskOut};
use crate::dsp::dynamics::{Amplitude, Compander, Lookahead, LookaheadKind};
use crate::dsp::envgen::{EnvGen, EnvShape, IEnvGen, Linen};
use crate::dsp::features::{KeyTrack, Loudness, Mfcc, SpecCentroid, SpecFlatness, SpecPcile};
use crate::dsp::filter::{Formlet, OneFilter, OneKind, Svf, SvfMode};
use crate::dsp::fused::{MulAdd, Sum3, Sum4};
use crate::dsp::gendy::{Gendy, Gendy3, GendyKind};
use crate::dsp::grains::{GrainKind, GrainTap, Granular, TGrains, Warp1};
use crate::dsp::harmonic::{Blip, Formant};
use crate::dsp::impulse::Impulse;
use crate::dsp::io::{
    In, InCtl, InFeedback, InPrevious, InTrig, LagIn, Out, OutCtl, ReplaceOut, XOut,
};
use crate::dsp::ladder::MoogFf;
use crate::dsp::lag::{Lag, LagCascade, LagUD, VarLag};
use crate::dsp::lfo::{LfGauss, Vibrato};
use crate::dsp::line::{Line, LineShape};
use crate::dsp::lines::{DelTapRd, DelTapWr, PitchShift, Pluck};
use crate::dsp::local::{LocalIn, LocalOut};
use crate::dsp::localbuf::{ClearBuf, LocalBuf, MaxLocalBufs, SetBuf};
use crate::dsp::maps::{
    AmpComp, AmpCompA, Hasher, InRange, InRect, LinExp, MantissaMask, ModDif, Unwrap,
};
use crate::dsp::nodectl::{Free, Pause, SelfControl, WhenDone, WhenDoneMode};
use crate::dsp::noise::{
    BrownNoise, ClipNoise, Crackle, Dust, DustMode, GrayNoise, LfNoise, LfNoiseShape, LfdNoise,
    LfdShape, PinkNoise, WhiteNoise,
};
use crate::dsp::onsets::{OnsetKind, Onsets, PvOnset};
use crate::dsp::osc::{COsc, Osc, OscN, Shaper, VOsc, VOsc3};
use crate::dsp::pan::{Pan, PanAz, PanKind, RotKind, Rotate, Select, SelectKind};
use crate::dsp::phase::{Lf, LfShape, Phasor, Pulse, Saw, SyncSaw, TransportFade, TransportPos};
use crate::dsp::physical::{Ball, BallKind, Spring};
use crate::dsp::pitch::Pitch;
use crate::dsp::pv::{
    MaskShape, PackFft, PhaseOp, PvBinScramble, PvConformalMap, PvCopy, PvDiffuser, PvLocalMax,
    PvMagNoise, PvMask, PvPhase, Unpack1Fft,
};
use crate::dsp::rand::SynthRand;
use crate::dsp::random::{
    CoinGate, Once, OnceKind, RandId, RandSeed, TWindex, Triggered, TriggeredKind,
};
use crate::dsp::randop::RandOp;
use crate::dsp::rangemap::RangeMap;
use crate::dsp::rates::{A2K, Dc, K2A, T2A, T2K};
use crate::dsp::reply::{Poll, SendPeakRMS, SendReply, SendTrig};
use crate::dsp::reverb::{FreeVerb, FreeVerb2, GVerb};
use crate::dsp::running::{
    Change, LastValue, PeakFollower, Running, RunningKind, RunningSum, ZeroCrossing,
};
use crate::dsp::scalar::{Info, InfoKind, SampleRate};
use crate::dsp::sections::{
    Fir, FirKind, Flip, Fos, LineRamp, Median, SampleDelay, Slew, Sos, TwoZero,
};
use crate::dsp::sine::{FSinOsc, PSinGrain, SinOscFb, Sine};
use crate::dsp::spectral::{
    CombineOp, Fft, FftTrigger, Ifft, MagMode, PvBinShift, PvCombine, PvKernel, PvMag, PvMagFreeze,
    PvMagSmear,
};
use crate::dsp::tables::{DegreeToKey, DetectIndex, Index, IndexInBetween, IndexL, IndexMode};
use crate::dsp::trig::{
    Changed, Counter, CounterMode, Decay, DetectSilence, Elapsed, ElapsedMode, FlipFlop,
    FlipFlopMode, Hold, HoldMode, Schmidt, Stepper, TrigMode, TrigPulse,
};
use crate::dsp::unop::UnaryOp;
use crate::dsp::vdisk::VDiskIn;
use crate::dsp::{DoneAction, Rate, UGen};
use crate::server::meters::Meters;

/// Line length a delay row allocates when the def omits `max_delay`, in
/// seconds. A default rather than a hard error, like `fft_size`'s -- but a def
/// that wants a long echo must say so, because the field sizes memory and
/// cannot be widened later.
const DEFAULT_MAX_DELAY: f32 = 0.2;

/// Static, per-UGen parameters that are not signal inputs: set in the SynthDef
/// spec and resolved at compile time, consumed by a descriptor's `build`.
/// Empty for almost every UGen; `DiskIn`/`DiskOut` use it to carry their file
/// path and options.
#[derive(Clone, Debug, Default)]
pub struct UGenConfig {
    /// File path for `DiskIn`/`DiskOut`.
    pub path: Option<String>,
    /// `DiskIn`: restart from the top of the file at end of stream.
    pub looping: bool,
    /// `DiskIn`: the frame of the file reading starts at -- where a take placed
    /// partway into its file begins. A loop goes back to the file's top.
    pub start: u64,
    /// `DiskOut` WAV sample format, a name of the writing family
    /// (`dsp::pcm::Encoding::named`).
    pub format: Option<String>,
    /// Special-index operator for `BinaryOpUGen`/`UnaryOpUGen`/`RangeMapUGen`
    /// -- a `clausters_core::math::builtins` (or `warp::MapOp`) opcode discriminant,
    /// validated at compile time and read by their `build`.
    pub op: Option<u32>,
    /// `RangeMapUGen`: what an out-of-range input is trimmed to before it is
    /// mapped -- a `clausters_core::math::warp::Clip` discriminant, resolved from the
    /// spec's name at compile time. `None` is the default (`minmax`, sclang's
    /// and the value functions'). Ignored by every other kind.
    pub clip: Option<u32>,
    /// Static string tag for the side-effect UGens: `SendReply`'s command
    /// name (the OSC address it replies with, default `/reply`) and `Poll`'s
    /// label (default `poll`). Ignored by every other kind.
    pub label: Option<String>,
    /// Spectral chain: FFT window size, a power of two (`FFT`/`IFFT`/
    /// `PV_*`). Sizes the pre-allocated transform scratch, so it is static
    /// config, not a signal input. The compiler propagates the `FFT`'s size to
    /// the rest of its chain. Ignored by every other kind.
    pub fft_size: Option<usize>,
    /// Spectral chain: hop as a fraction of the window (`FFT`), default
    /// `0.5`. Ignored by every other kind.
    pub hop: Option<f32>,
    /// Spectral chain: window type (`FFT`/`IFFT`), a
    /// [`Window`](clausters_core::dsp::window::Window) `wintype` integer, default `0`
    /// (Hann). Also settable live via `/node_ugenCmd`. Ignored by every other kind.
    pub wintype: Option<i32>,
    /// Spectral chain: the frame an `FFT` windows (`winsize`), zero-padded to
    /// `fft_size`; `None` is the whole transform. Propagated with the rest of
    /// the chain's shape. Ignored by every other kind.
    pub winsize: Option<usize>,
    /// Spectral chain: whether the chain's frames are written rather than
    /// analysed (an `FFTTrigger` opened it), so its `IFFT` normalizes by the
    /// synthesis window alone. Set by the compiler. Ignored by every other
    /// kind.
    pub written: bool,
    /// `Conv`: FDL capacity in partitions -- the longest prepared kernel
    /// this instance accepts, sizing its pre-allocated state. Ignored by
    /// every other kind.
    pub partitions: Option<usize>,
    /// `PV_Kernel`: the compiled magnitude / phase bin-expression programs
    /// (validated at def compile time from the spec's `mag_expr`/`phase_expr`
    /// token lists -- see `crate::dsp::pvprog`). `None` means the identity.
    /// Ignored by every other kind.
    pub mag_prog: Option<crate::dsp::pvprog::PvProgram>,
    pub phase_prog: Option<crate::dsp::pvprog::PvProgram>,
    /// Delay family: the longest delay this instance accepts, in
    /// **seconds**. It sizes the pre-allocated line, so like `partitions` it is
    /// static config resolved at build time, not a signal input. Ignored by
    /// every other kind.
    pub max_delay: Option<f32>,
    /// How many inputs the def wires to this UGen: what a variadic kind that
    /// keeps state per group of inputs sizes that state by at build time
    /// (`Klank`'s resonators, `Klang`'s partials), since `process` may not
    /// allocate. Set by the compiler for every kind.
    pub inputs: usize,
    /// The value of each input the def wires to a constant, `None` for one
    /// it wires to a control or a UGen: what a kind that sizes memory by an
    /// input reads at build time (`Gendy1`'s control points), as scsynth's
    /// constructor reads it. Set by the compiler for every kind.
    pub constants: Vec<Option<f32>>,
    /// Whether each input is wired to an audio-rate UGen: what a kind that
    /// reads an input differently at the two rates (`Pitch`, which takes a
    /// control-rate input once a block) reads at build time. Set by the
    /// compiler for every kind.
    pub audio_inputs: Vec<bool>,
    /// `LocalBuf`: which of the synth's own buffers this one is, assigned by
    /// the compiler in def order. Ignored by every other kind.
    pub local_buffer: Option<usize>,
}

impl UGenConfig {
    /// Input `k`'s constant value, or `default` where the def does not wire
    /// it to a constant.
    pub fn constant(&self, k: usize, default: f32) -> f32 {
        self.constants.get(k).copied().flatten().unwrap_or(default)
    }
}

/// What the engine knows at **build** time, handed to every
/// [`UGenDescriptor::build`].
///
/// A UGen whose *allocation* depends on the sample rate -- a delay line is
/// `max_delay * sample_rate` samples -- cannot compute its size from
/// [`UGenConfig`] alone, and it must allocate here, on the network thread,
/// never in `process`. This is the same information `FaustSynth::new` already
/// takes for the same reason.
#[derive(Clone, Debug)]
pub struct BuildCtx {
    /// The engine's sample rate in Hz, fixed for the server's run.
    pub sample_rate: f32,
    /// The full control block length in samples. A scheduled bundle may split a
    /// block into shorter runs, so this is a **capacity**, not the length any
    /// single `process` call sees -- size buffers by it, never loop over it.
    pub block_size: usize,
    /// The synth's access to its engine's random generators, which every
    /// random UGen of the synth draws from ([`crate::dsp::rand`]): clone it
    /// into the UGen with [`BuildCtx::rand`].
    rand: SynthRand,
    /// The server's load table, for the UGens that own a thread (`DiskIn`,
    /// `DiskOut`): the thread accounts its work there, as every other worker
    /// of the server does. A table nobody reads unless
    /// [`BuildCtx::metered`] is handed the server's.
    pub meters: Arc<Meters>,
    /// **Whether this synth plays in an offline render**, where nothing waits
    /// on the clock: the UGens that own an I/O thread then wait for it rather
    /// than playing silence or dropping samples -- a `DiskIn` for its frames,
    /// a `DiskOut` for room -- which is scsynth's NRT reading. A render runs
    /// as fast as it can, so without this a stream would lose every race.
    pub offline: bool,
    /// Where within its first sample the bundle that started the synth fell,
    /// scsynth's subsample offset in `[0, 1)` (0 for a synth not started by
    /// a timed bundle): what `SubsampleOffset` reports.
    pub subsample: f32,
}

impl BuildCtx {
    /// A build context whose random UGens draw from a table of their own,
    /// seeded from `seed`: a synth built outside a server, for a test or a
    /// render of one graph.
    pub fn new(sample_rate: f32, block_size: usize, seed: u64) -> Self {
        Self::metered(
            sample_rate,
            block_size,
            SynthRand::detached(seed),
            Meters::detached(),
        )
    }

    /// [`BuildCtx::new`] with the synth's access to its engine's generators
    /// and the load table its UGens' threads report to -- what a server
    /// builds a synth with. Taking the table here rather than swapping it in
    /// afterwards keeps a `/synth_new` from allocating one it then throws
    /// away.
    pub fn metered(
        sample_rate: f32,
        block_size: usize,
        rand: SynthRand,
        meters: Arc<Meters>,
    ) -> Self {
        Self {
            sample_rate,
            block_size,
            rand,
            meters,
            offline: false,
            subsample: 0.0,
        }
    }

    /// The synth's access to its generators, for a random UGen to keep.
    pub fn rand(&self) -> SynthRand {
        self.rand.clone()
    }
}

/// Input count of a UGen: a fixed number, or variable (`EnvGen`, `Dseq`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arity {
    Fixed(usize),
    Variadic,
}

/// One named input slot of a UGen, in **wire order** -- the position it occupies
/// in the def's `inputs` array.
///
/// The wire itself stays positional (a def names a `kind` and lists values; no
/// input is ever addressed by name), so the *name* is descriptive metadata: it
/// exists so `/ugen_query` can report a UGen's signature and a client palette
/// can label an inlet instead of copying the names into its own table. The
/// `optional` flag is not -- see below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UGenInput {
    pub name: &'static str,
    /// The value a client should offer when the user leaves the slot alone --
    /// and, for an [`optional`](Self::optional) slot, the value the compiler
    /// fills in when a def stops before it.
    pub default: f32,
    /// Whether this slot is part of the kind's **declared optional tail**: a
    /// def may stop before it, and `synthdef::compile` fills what is missing
    /// from `default`. The optional slots are always a *suffix* of the input
    /// list (`tests` in this module enforces it), so "how many inputs are
    /// required" is one number and a short def is never ambiguous.
    ///
    /// **What this is for.** Arity is exact, so a UGen that grows an input
    /// breaks every def ever written against it -- including the ones persisted
    /// on disk and the ones inside a saved bundle. `PlayBuf` going from four
    /// inputs to seven made every stored def that used it unloadable. A
    /// declared tail makes growth **by the tail** non-breaking; it does nothing
    /// for an input inserted in the middle, which stays breaking.
    ///
    /// **Why not simply fill whatever is missing.** That would make a short def
    /// legal in every slot of the catalog, and `BinaryOpUGen` is `a=0, b=0` -- a
    /// `Mul` truncated to one input would compile, fill `b=0` and silence the
    /// chain with no `/fail` and no name. So a slot is optional only when
    /// **its default is inert**: the value that makes the UGen behave as if the
    /// slot were not there (0 for a trigger, an offset, a phase, a channel, a
    /// done action; 1 for a level or a rate scale). A slot whose default is a
    /// *choice* -- `freq=440`, `delaytime=0.2`, `width=0.5`, `max=7` -- stays
    /// required, because omitting it would not be "leave it alone" but "pick a
    /// number for me". Neither is a slot the UGen reads its **signal, source,
    /// position or chain** from, whatever its default: silence and frame 0 are
    /// legal values, so a def missing one would run and be wrong.
    ///
    /// The declared default is therefore **wire contract**: changing it later
    /// changes what every def leaning on the fill sounds like.
    pub optional: bool,
    /// The largest constant a def may give it, for an input that sizes the
    /// instance's memory; `f32::MAX` for the rest. A larger one is refused
    /// when the def is sent, by name.
    pub most: f32,
}

/// A named input slot the def must give (keeps the `UGENS` rows readable).
const fn inp(name: &'static str, default: f32) -> UGenInput {
    UGenInput {
        name,
        default,
        optional: false,
        most: f32::MAX,
    }
}

/// The longest private line a UGen may ask for, in seconds: half an hour. A
/// longer one is a buffer's, which the `Buf*` family reads.
pub const MAX_LINE_SECONDS: f32 = 1800.0;

/// The longest window a UGen may look ahead or cut its input into, in
/// seconds.
const MAX_WINDOW_SECONDS: f32 = 60.0;

/// A named slot of the kind's **optional tail**: a def may stop before it, and
/// the compiler fills `default` in. See [`UGenInput::optional`] for the rule
/// that decides which slots earn this.
const fn inp_opt(name: &'static str, default: f32) -> UGenInput {
    UGenInput {
        name,
        default,
        optional: true,
        most: f32::MAX,
    }
}

impl UGenInput {
    /// The same slot, held to `most`: for an input that sizes the memory the
    /// instance allocates, which no number on the wire may size freely.
    const fn at_most(self, most: f32) -> Self {
        Self { most, ..self }
    }
}

/// How the synth runs a UGen that needs coordination the plain `process` path
/// cannot express -- state shared across the whole ugen vector. Everything else
/// is [`ExecMode::Normal`] and runs through [`UGen::process`]. This is
/// the *only* per-UGen behavior the engine special-cases, and it is a small
/// closed set (not a per-kind switch): see `synthdef::instance`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecMode {
    /// Runs through `UGen::process` like the vast majority of UGens.
    Normal,
    /// Reads a synth-private feedback channel (`LocalIn`).
    LocalIn,
    /// Writes a synth-private feedback channel and passes through (`LocalOut`).
    LocalOut,
    /// Pulls its demand source each block (`Demand`); see the `dr` contract.
    DemandDriver,
    /// Reads the **done flag** of the UGen its first input names, before
    /// running (`Done`, `FreeSelfWhenDone`). Like [`DemandDriver`](Self::
    /// DemandDriver) this needs the input's *identity*, not its value, so the
    /// synth resolves the wire index and the compiler requires a wire there --
    /// a kind whose descriptor sets `has_done_flag`.
    DoneQuery,
    /// Runs through [`UGen::process_spectral`] with its synth-private
    /// [`SpectralChain`](crate::dsp::spectral::SpectralChain) (`FFT`/`PV_*`/
    /// `IFFT`). The `spectral` role field says how it uses the chain.
    Spectral,
}

/// A spectral-chain UGen's place in the `FFT`->`PV_*`->`IFFT` pipeline, used
/// by the compiler to allocate and thread the synth-private
/// [`SpectralChain`](crate::dsp::spectral::SpectralChain). `None` on every
/// non-spectral kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpectralRole {
    /// Not a spectral UGen.
    None,
    /// Opens a chain: analyses audio into a fresh chain (`FFT`). Gets its own
    /// new chain slot.
    Source,
    /// Opens a chain whose frames are written, not analysed (`FFTTrigger`):
    /// a fresh slot, marked ready once per hop; its `IFFT` normalizes by the
    /// synthesis window alone.
    Trigger,
    /// Opens a chain that copies another (`PV_Copy`): input 0 is the source
    /// chain wire; it gets a new slot of the source's shape, and runs as a
    /// pair with the copy as chain A and the source as chain B.
    Copy,
    /// Transforms a chain in place (`PV_*`). Its input 0 is the upstream chain
    /// wire; it inherits that chain's slot.
    Filter,
    /// Combines **two** chains (`PV_Add`/`PV_Mul`/...): inputs 0 and 1 are
    /// chain wires of equal window size and distinct slots; the result lands
    /// in chain A (input 0), whose slot the combiner inherits.
    Filter2,
    /// Closes a chain: resynthesises audio from it (`IFFT`), or reads a value
    /// out of it (`Unpack1FFT`). Its input 0 is the upstream chain wire; it
    /// inherits that chain's slot, and its output is not a chain.
    Sink,
}

/// The operator family of a generic op UGen (`BinaryOpUGen`/`UnaryOpUGen`):
/// which `clausters_core::math::builtins` opcode table its `op` index selects. The
/// compiler uses it to validate `op` before instantiation. `None` on every
/// other kind (whose behavior is fixed by its name, not an index).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpFamily {
    Unary,
    Binary,
    /// The range maps (`clausters_core::math::warp`), carried by `RangeMapUGen`.
    Map,
    /// The random distributions (`clausters_core::math::rng::Draw`), carried by
    /// `RandOpUGen`.
    Draw,
}

/// How a kind touches the engine's random generators ([`crate::dsp::rand`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RandomRole {
    /// Draws nothing.
    None,
    /// Draws from (or reseeds) the generator the synth selects.
    Draws,
    /// Chooses the generator the synth draws from (`RandID`).
    Selects,
}

/// The audio-bus role a UGen plays, for the dependency analysis
/// (`osc::graph::ugen_usage`), read off input 0 (the bus index).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusRole {
    /// Touches no bus (the default).
    None,
    /// Reads the bus (`In`).
    Read,
    /// Reads the bus whatever the order of the nodes: what was written this
    /// block, or the block before's where nothing has been (`InFeedback`).
    ReadFeedback,
    /// Writes the bus (`Out`).
    Write,
    /// Overwrites the bus: nothing of what it held is left (`ReplaceOut`).
    /// Ordering counts it as a reader too, so it runs after what it replaces.
    Replace,
    /// Reads the bus and overwrites it with what it made of it (`XOut`).
    ReadWrite,
    /// Reads a **control** bus (`InCtl`).
    ReadControl,
    /// Writes a **control** bus (`OutCtl`).
    WriteControl,
    /// Reads a run of **control** buses: input 0 the first, input 1 how
    /// many (`BeatTrack2`).
    ReadControls,
}

/// Everything the compiler and engine need to know about one UGen kind, as
/// data co-located per UGen. Adding a UGen is one `UGENS` entry; nothing
/// else changes.
pub struct UGenDescriptor {
    /// Wire name (the def's `"kind"`).
    pub name: &'static str,
    pub arity: Arity,
    /// The named input slots, in wire order. For a [`Arity::Fixed`] kind this
    /// covers every slot; for a [`Arity::Variadic`] one it names only the
    /// **fixed head** (`EnvGen`'s five before the envelope array, `Dseq`'s
    /// `repeats`), the tail being an unbounded run of like-typed values.
    pub inputs: &'static [UGenInput],
    /// Rate when the def omits `"rate"`.
    pub default_rate: Rate,
    /// Rates this UGen may be instantiated at (the compiler rejects the rest).
    pub rates: &'static [Rate],
    pub exec: ExecMode,
    pub bus: BusRole,
    /// Requires a non-empty `path` in the config (`DiskIn`/`DiskOut`).
    pub needs_path: bool,
    /// Generic op UGen: requires a valid `op` index of this family in the
    /// config (`BinaryOpUGen`/`UnaryOpUGen`). `None` for every fixed-behavior
    /// kind.
    pub op_family: Option<OpFamily>,
    /// Spectral-chain role: whether this kind opens, transforms or closes
    /// an `FFT` chain. [`SpectralRole::None`] for every non-spectral kind.
    pub spectral: SpectralRole,
    /// Whether this kind raises a **done flag** when it finishes, i.e. whether
    /// [`UGen::is_done`] can ever be true for it.
    /// `Done`/`FreeSelfWhenDone` may only watch a kind that does; the compiler
    /// rejects the rest by name, since watching a UGen that never finishes
    /// would read zero for the life of the node with nothing to see.
    pub has_done_flag: bool,
    /// Whether the kind draws from the synth's random generator, or chooses
    /// which one the synth draws from: what the stage scheduler reads to keep
    /// two nodes drawing from one generator out of one parallel stage
    /// ([`crate::dsp::rand`]).
    pub random: RandomRole,
    /// Builds an instance. Runs on the network thread (allocates); `config`
    /// carries static per-UGen parameters, ignored by most kinds, and `ctx` the
    /// engine facts a kind may need to size that allocation (the sample rate,
    /// for a delay line). Most kinds ignore both.
    pub build: fn(&UGenConfig, &BuildCtx) -> Box<dyn UGen>,
}

impl UGenDescriptor {
    /// Whether this kind may be instantiated at `rate`.
    pub fn allows(&self, rate: Rate) -> bool {
        self.rates.contains(&rate)
    }

    /// How many inputs a def must actually give: every slot before the
    /// declared optional tail (see [`UGenInput::optional`]). Equal to the
    /// arity for a kind with no tail, which is every kind by default.
    pub fn required_inputs(&self) -> usize {
        self.inputs.iter().take_while(|i| !i.optional).count()
    }
}

// Rate sets, shared by the table. The default (a plain signal processor) is
// audio-or-control rate; the exceptions widen (`ir`/`dr` scalars and the
// demand source) or narrow to audio-only (whole-block I/O).
const R_KR_AR: &[Rate] = &[Rate::Kr, Rate::Ar];
const R_KR: &[Rate] = &[Rate::Kr];
const R_AR: &[Rate] = &[Rate::Ar];
const R_IR_KR: &[Rate] = &[Rate::Ir, Rate::Kr];
const R_IR_KR_AR: &[Rate] = &[Rate::Ir, Rate::Kr, Rate::Ar];
const R_IR: &[Rate] = &[Rate::Ir];
const R_DR: &[Rate] = &[Rate::Dr];

/// Full descriptor constructor.
#[allow(clippy::too_many_arguments)]
const fn desc_full(
    name: &'static str,
    arity: Arity,
    inputs: &'static [UGenInput],
    default_rate: Rate,
    rates: &'static [Rate],
    exec: ExecMode,
    bus: BusRole,
    needs_path: bool,
    op_family: Option<OpFamily>,
    spectral: SpectralRole,
    build: fn(&UGenConfig, &BuildCtx) -> Box<dyn UGen>,
) -> UGenDescriptor {
    UGenDescriptor {
        name,
        arity,
        inputs,
        default_rate,
        rates,
        exec,
        bus,
        needs_path,
        op_family,
        spectral,
        build,
        has_done_flag: false,
        random: RandomRole::None,
    }
}

/// A kind that raises a done flag when it finishes (the envelope family), so
/// `Done`/`FreeSelfWhenDone` may watch it. Wraps [`desc`] rather than widening
/// its argument list, since three rows out of a hundred want this.
const fn desc_done(d: UGenDescriptor) -> UGenDescriptor {
    UGenDescriptor {
        has_done_flag: true,
        ..d
    }
}

/// A kind that draws from the synth's random generator (or reseeds it).
const fn desc_draws(d: UGenDescriptor) -> UGenDescriptor {
    UGenDescriptor {
        random: RandomRole::Draws,
        ..d
    }
}

/// A kind that chooses which generator the synth draws from (`RandID`).
const fn desc_selects(d: UGenDescriptor) -> UGenDescriptor {
    UGenDescriptor {
        random: RandomRole::Selects,
        ..d
    }
}

/// The plainest row: a signal processor at audio or control rate, audio by
/// default, with one fixed input per name -- most of scsynth's library.
const fn plain(
    name: &'static str,
    inputs: &'static [UGenInput],
    build: fn(&UGenConfig, &BuildCtx) -> Box<dyn UGen>,
) -> UGenDescriptor {
    desc(
        name,
        Arity::Fixed(inputs.len()),
        inputs,
        Rate::Ar,
        R_KR_AR,
        ExecMode::Normal,
        BusRole::None,
        false,
        build,
    )
}

/// Compact descriptor constructor (keeps `UGENS` readable as a table): a plain
/// fixed-behavior kind, no `op` family.
#[allow(clippy::too_many_arguments)]
const fn desc(
    name: &'static str,
    arity: Arity,
    inputs: &'static [UGenInput],
    default_rate: Rate,
    rates: &'static [Rate],
    exec: ExecMode,
    bus: BusRole,
    needs_path: bool,
    build: fn(&UGenConfig, &BuildCtx) -> Box<dyn UGen>,
) -> UGenDescriptor {
    desc_full(
        name,
        arity,
        inputs,
        default_rate,
        rates,
        exec,
        bus,
        needs_path,
        None,
        SpectralRole::None,
        build,
    )
}

/// Descriptor for a spectral-chain UGen (`FFT`/`PV_*`/`IFFT`): it runs
/// through [`UGen::process_spectral`] on the synth-private chain. `FFT` and the
/// `PV_*` filters carry the chain at control rate (one marker per block); `IFFT`
/// produces audio.
const fn desc_spectral(
    name: &'static str,
    arity: Arity,
    inputs: &'static [UGenInput],
    default_rate: Rate,
    rates: &'static [Rate],
    role: SpectralRole,
    build: fn(&UGenConfig, &BuildCtx) -> Box<dyn UGen>,
) -> UGenDescriptor {
    desc_full(
        name,
        arity,
        inputs,
        default_rate,
        rates,
        ExecMode::Spectral,
        BusRole::None,
        false,
        None,
        role,
        build,
    )
}

/// Descriptor for a generic op UGen (`BinaryOpUGen`/`UnaryOpUGen`): audio-or-
/// control rate, no bus/path, its behavior chosen by the config `op` index.
const fn desc_op(
    name: &'static str,
    arity: Arity,
    inputs: &'static [UGenInput],
    family: OpFamily,
    build: fn(&UGenConfig, &BuildCtx) -> Box<dyn UGen>,
) -> UGenDescriptor {
    desc_full(
        name,
        arity,
        inputs,
        Ar,
        R_KR_AR,
        Normal,
        BusRole::None,
        false,
        Some(family),
        SpectralRole::None,
        build,
    )
}

use Arity::{Fixed, Variadic};
use BusRole::{Read, ReadWrite, Replace, Write};
use ExecMode::{DemandDriver, DoneQuery, LocalIn as ExecLocalIn, LocalOut as ExecLocalOut, Normal};
use Rate::{Ar, Dr, Ir, Kr};

// Input signatures shared by several rows. Named in **wire order** and in
// `snake_case`, the one style the whole surface uses (the Python callables, the
// catalog table in `docs/schemas.md` and these rows must agree -- a client test
// contrasts them, see the note in docs/decisions.md).
const I_NONE: &[UGenInput] = &[];
const I_A: &[UGenInput] = &[inp("a", 0.0)];
const I_AB: &[UGenInput] = &[inp("a", 0.0), inp("b", 0.0)];
const I_ABC: &[UGenInput] = &[inp("a", 0.0), inp("b", 0.0), inp("c", 0.0)];
/// `RandOpUGen`'s two slots: the signal a draw scales by (or its low bound),
/// and the high bound only the two-bound draws read -- a declared tail, 0 for
/// the one-argument ones, which ignore it.
const I_RANDOP: &[UGenInput] = &[inp("a", 1.0), inp_opt("b", 0.0)];
/// `Clip`/`Wrap`/`Fold`'s three slots. The unit range is what a client offers
/// (sclang's defaults), and both bounds stay required: a range nobody gave is
/// a choice, not an inert value.
const I_BOUND: &[UGenInput] = &[inp("in", 0.0), inp("lo", 0.0), inp("hi", 1.0)];
/// `RangeMapUGen`'s six slots. The four bounds are required -- a map with a
/// range it was not given is not "leave it alone" but "pick a number for me" --
/// while `curve` is the declared tail: 0 is *no bend*, which is the inert value
/// the rule asks for, and the four maps that do not read it ignore whatever
/// arrives. (A client's `lincurve` still passes sclang's -4 rather than
/// leaning on this: the wire default is the inert one, the client's is the
/// useful one.)
const I_MAP: &[UGenInput] = &[
    inp("in", 0.0),
    inp("in_lo", 0.0),
    inp("in_hi", 1.0),
    inp("out_lo", 0.0),
    inp("out_hi", 1.0),
    inp_opt("curve", 0.0),
];
/// The non-band-limited modulation shapes. The two with a duty cycle
/// declare a third input; the two without do not, so `/ugen_query` never reports
/// an inlet the UGen ignores.
const I_LF: &[UGenInput] = &[inp("freq", 440.0), inp_opt("iphase", 0.0)];
const I_LF_WIDTH: &[UGenInput] = &[inp("freq", 440.0), inp("iphase", 0.0), inp("width", 0.5)];
/// The one-segment ramps. `start`, `end` and `dur` are read once, on the
/// first sample, as scsynth reads them: the ramp's geometry is fixed at birth
/// and modulating these does nothing. `done_action` is the exception -- an
/// input rather than static config, read every block, because it says what
/// happens to the *node* and a def may re-aim that mid-flight.
const I_LINE: &[UGenInput] = &[
    inp("start", 0.0),
    inp("end", 1.0),
    inp("dur", 1.0),
    inp_opt("done_action", 0.0),
];
/// `XLine`'s only difference is where it starts: an exponential ramp from zero
/// is degenerate, so the value a client offers must not be one.
const I_XLINE: &[UGenInput] = &[
    inp("start", 0.01),
    inp("end", 1.0),
    inp("dur", 1.0),
    inp_opt("done_action", 0.0),
];
/// The noise family. The three spectral shapes and the two bit sources
/// take no input at all; the held ones take a frequency, and `Dust` a mean
/// density in impulses per second.
const I_LF_NOISE: &[UGenInput] = &[inp("freq", 500.0)];
const I_DENSITY: &[UGenInput] = &[inp("density", 1.0)];
const I_CHAOS: &[UGenInput] = &[inp("chaos", 1.5)];
/// The pan family. Every row that emits two channels ends in `chan`, the
/// index of the one *this* instance carries: the engine gives a UGen one
/// output, so a stereo panner is two rows sharing their inputs, and the Python
/// builder returns the pair as a channel list. It sits last because it is the
/// builder's business, not the reader's -- the inputs before it are scsynth's,
/// in scsynth's order.
const I_PAN2: &[UGenInput] = &[
    inp("signal", 0.0),
    inp_opt("pos", 0.0),
    inp_opt("level", 1.0),
    inp_opt("chan", 0.0),
];
const I_BALANCE2: &[UGenInput] = &[
    inp("left", 0.0),
    inp("right", 0.0),
    inp_opt("pos", 0.0),
    inp_opt("level", 1.0),
    inp_opt("chan", 0.0),
];
const I_XFADE2: &[UGenInput] = &[
    inp("a", 0.0),
    inp("b", 0.0),
    inp_opt("pan", 0.0),
    inp_opt("level", 1.0),
];
const I_ROTATE2: &[UGenInput] = &[
    inp("x", 0.0),
    inp("y", 0.0),
    inp_opt("pos", 0.0),
    inp_opt("chan", 0.0),
];
const I_MIDSIDE: &[UGenInput] = &[inp("a", 0.0), inp("b", 0.0), inp_opt("chan", 0.0)];
const I_WIDTH: &[UGenInput] = &[
    inp("left", 0.0),
    inp("right", 0.0),
    inp_opt("width", 1.0),
    inp_opt("chan", 0.0),
];
const I_PAN_AZ: &[UGenInput] = &[
    inp("signal", 0.0),
    inp("pos", 0.0),
    inp("level", 1.0),
    inp("width", 2.0),
    inp("orientation", 0.5),
    inp("numchans", 2.0),
    inp_opt("chan", 0.0),
];
/// `Select`/`SelectX`: the index, then an unbounded run of sources.
const I_WHICH: &[UGenInput] = &[inp("which", 0.0)];
// The demand family. `repeats` leads every source that has one -- for a
// list it counts passes, for a random pick it counts items (scsynth's own
// asymmetry, kept). The two stochastic shapes differ by the walk's `step`
// alone. Both drivers put their clock first; `gap_first` is `TDuty`'s only.
const I_REPEATS: &[UGenInput] = &[inp("repeats", 0.0)];
const I_DRAW: &[UGenInput] = &[inp("repeats", 0.0), inp("lo", 0.0), inp("hi", 1.0)];
const I_DWALK: &[UGenInput] = &[
    inp("repeats", 0.0),
    inp("lo", 0.0),
    inp("hi", 1.0),
    inp("step", 0.01),
];
const I_DUTY: &[UGenInput] = &[
    inp("dur", 1.0),
    inp("reset", 0.0),
    inp("level", 1.0),
    inp_opt("done_action", 0.0),
];
const I_TDUTY: &[UGenInput] = &[
    inp("dur", 1.0),
    inp("reset", 0.0),
    inp("level", 1.0),
    inp_opt("done_action", 0.0),
    inp_opt("gap_first", 0.0),
];
/// The trigger family. A kind that takes only triggers has no signal
/// input at all -- but it still defaults to `ar`, because a `kr` consumer
/// samples an `ar` wire once per block and would drop most of a trigger train.
const I_TRIG_DUR: &[UGenInput] = &[inp("signal", 0.0), inp("dur", 0.1)];
const I_HOLD: &[UGenInput] = &[inp("signal", 0.0), inp("trig", 0.0)];
const I_SCHMIDT: &[UGenInput] = &[inp("signal", 0.0), inp("lo", 0.0), inp("hi", 1.0)];
const I_TRIG: &[UGenInput] = &[inp("trig", 0.0)];
const I_TRIG_RESET: &[UGenInput] = &[inp("trig", 0.0), inp("reset", 0.0)];
const I_DIVIDER: &[UGenInput] = &[inp("trig", 0.0), inp("div", 2.0), inp_opt("start", 0.0)];
const I_STEPPER: &[UGenInput] = &[
    inp("trig", 0.0),
    inp("reset", 0.0),
    inp("min", 0.0),
    inp("max", 7.0),
    inp_opt("step", 1.0),
    inp_opt("resetval", 0.0),
];
const I_SWEEP: &[UGenInput] = &[inp("trig", 0.0), inp_opt("rate", 1.0)];
const I_CHANGED: &[UGenInput] = &[inp("signal", 0.0), inp_opt("threshold", 0.0)];
const I_DECAY: &[UGenInput] = &[inp("signal", 0.0), inp("decaytime", 1.0)];
const I_DECAY2: &[UGenInput] = &[
    inp("signal", 0.0),
    inp("attacktime", 0.01),
    inp("decaytime", 1.0),
];
const I_SILENCE: &[UGenInput] = &[
    inp("signal", 0.0),
    inp("amp", 0.0001),
    inp("time", 0.1),
    inp_opt("done_action", 0.0),
];
/// The node-control rows: `FreeSelf`/`PauseSelf` watch a signal,
/// `Done`/`FreeSelfWhenDone` watch the UGen wired into `source`. The names
/// differ because what they read differs -- one is a value, the other an
/// identity.
const I_SIGNAL: &[UGenInput] = &[inp("signal", 0.0)];
const I_SOURCE: &[UGenInput] = &[inp("source", 0.0)];
/// The two-pole rows. The Butterworth pair fixes its own damping and
/// therefore has no `rq` wire; the resonant ones read it.
const I_FILT: &[UGenInput] = &[inp("signal", 0.0), inp("freq", 440.0)];
const I_FILT_RQ: &[UGenInput] = &[inp("signal", 0.0), inp("freq", 440.0), inp("rq", 1.0)];
/// The delay family. `max_delay` is static config, not an input: it sizes
/// the allocation, so it belongs where `fft_size` and `partitions` are.
const I_DELAY: &[UGenInput] = &[inp("signal", 0.0), inp("delaytime", 0.2)];
/// The `Buf*` delays prepend the buffer and the channel, as every other buffer
/// UGen names them -- so a line can be moved between buffers with a `/node_set`.
const I_BUF_DELAY: &[UGenInput] = &[
    inp("bufnum", 0.0),
    inp("chan", 0.0),
    inp("signal", 0.0),
    inp("delaytime", 0.2),
];
const I_BUF_DELAY_DECAY: &[UGenInput] = &[
    inp("bufnum", 0.0),
    inp("chan", 0.0),
    inp("signal", 0.0),
    inp("delaytime", 0.2),
    inp("decaytime", 1.0),
];
const I_DELAY_DECAY: &[UGenInput] = &[
    inp("signal", 0.0),
    inp("delaytime", 0.2),
    inp("decaytime", 1.0),
];
/// The one-pole family takes a pole coefficient, not a frequency. The two
/// whose job fixes where that pole belongs offer their own value: a DC blocker
/// and a leaky integrator both want a pole just inside the unit circle, and 0.5
/// would make one deaf to bass and the other forget almost immediately.
const I_ONE: &[UGenInput] = &[inp("signal", 0.0), inp("coef", 0.5)];
const I_LEAK: &[UGenInput] = &[inp("signal", 0.0), inp("coef", 0.995)];
const I_INTEGRATE: &[UGenInput] = &[inp("signal", 0.0), inp("coef", 0.999)];
const I_BUS: &[UGenInput] = &[inp("bus", 0.0)];
const I_BUS_SIGNAL: &[UGenInput] = &[inp("bus", 0.0), inp("signal", 0.0)];
const I_BUFNUM: &[UGenInput] = &[inp("bufnum", 0.0)];
const I_TABLE_OSC: &[UGenInput] = &[
    inp("bufnum", 0.0),
    inp("freq", 440.0),
    inp_opt("phase", 0.0),
];
const I_CHAIN: &[UGenInput] = &[inp("chain", 0.0)];
const I_CHAIN_AB: &[UGenInput] = &[inp("chain_a", 0.0), inp("chain_b", 0.0)];
const I_CHAIN_THRESHOLD: &[UGenInput] = &[inp("chain", 0.0), inp_opt("threshold", 0.0)];
const I_CHAIN_SHIFT: &[UGenInput] = &[
    inp("chain", 0.0),
    inp_opt("stretch", 1.0),
    inp_opt("shift", 0.0),
];

mod analysis;
mod arith;
mod buf;
mod delay;
mod demand;
mod disk;
mod dynamics;
mod env;
mod filter;
mod grains;
mod io;
mod lag;
mod models;
mod noise;
mod osc;
mod pan;
mod random;
mod reply;
mod spectral;
mod trig;

/// The UGen catalog, one table per family. **To add a UGen, add one row to
/// the family it belongs to** (plus its `dsp` module) -- the compiler and bus
/// analysis pick it up with no other change.
///
/// A slice of slices, because an array literal cannot be assembled from
/// pieces at compile time. The families are listed in the order the one
/// table had them, so the catalog [`all`] walks -- and `/ugen_query`
/// reports -- is the same sequence it always was. It stays entirely static:
/// no allocation, no lazy initialization.
static FAMILIES: &[&[UGenDescriptor]] = &[
    osc::UGENS,
    filter::UGENS,
    dynamics::UGENS,
    delay::UGENS,
    models::UGENS,
    grains::UGENS,
    arith::UGENS,
    io::UGENS,
    buf::UGENS,
    disk::UGENS,
    lag::UGENS,
    env::UGENS,
    noise::UGENS,
    pan::UGENS,
    trig::UGENS,
    random::UGENS,
    demand::UGENS,
    reply::UGENS,
    spectral::UGENS,
    analysis::UGENS,
];

/// Looks a UGen up by its wire name. Returns the descriptor (the single source
/// of truth for that kind) or `None` for an unknown name.
pub fn lookup(name: &str) -> Option<&'static UGenDescriptor> {
    all().find(|d| d.name == name)
}

/// The whole catalog, in table order -- what `/ugen_query` reports. The
/// contents depend on the build (`DiskIn`/`DiskOut` are native-only), which is
/// exactly why a client asks the server instead of carrying its own copy.
pub fn all() -> impl Iterator<Item = &'static UGenDescriptor> {
    FAMILIES.iter().copied().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The catalog is data, and `/ugen_query` publishes it: a row whose names do
    /// not line up with its arity would ship a wrong signature to every client
    /// palette. Not feature-gated -- the table exists in every build.
    #[test]
    fn every_descriptor_names_its_inputs() {
        for d in all() {
            match d.arity {
                Arity::Fixed(n) => assert_eq!(
                    d.inputs.len(),
                    n,
                    "{} declares arity {n} but names {} inputs",
                    d.name,
                    d.inputs.len()
                ),
                // The named slots are the fixed head, so they can only be
                // fewer than what an instance ends up with -- never a count.
                Arity::Variadic => assert!(
                    !d.inputs.is_empty(),
                    "{} is variadic but names no fixed head",
                    d.name
                ),
            }
            for i in d.inputs {
                assert!(!i.name.is_empty(), "{} has an unnamed input", d.name);
            }
            for (i, a) in d.inputs.iter().enumerate() {
                assert!(
                    !d.inputs[..i].iter().any(|b| b.name == a.name),
                    "{} repeats the input name {:?}",
                    d.name,
                    a.name
                );
            }
        }
    }

    /// **The optional slots are a suffix, and a variadic kind has none.**
    /// The compiler completes a short def by filling from the first missing
    /// slot to the end, so a required slot *after* an optional one would be
    /// filled with a default the kind says is not safe to guess. And a
    /// variadic kind's tail is an unbounded run of like-typed values, so a
    /// short def there is genuinely ambiguous and nothing may be filled.
    #[test]
    fn the_optional_inputs_are_a_tail() {
        for d in all() {
            let least = d.required_inputs();
            for (i, slot) in d.inputs.iter().enumerate() {
                assert_eq!(
                    slot.optional,
                    i >= least,
                    "{}: input {i} ({}) breaks the optional tail",
                    d.name,
                    slot.name
                );
            }
            if matches!(d.arity, Arity::Variadic) {
                assert_eq!(
                    least,
                    d.inputs.len(),
                    "{} is variadic: its fixed head cannot be optional",
                    d.name
                );
            }
        }
    }

    #[test]
    fn catalog_names_are_unique() {
        // Across the families too: the catalog is their concatenation, so a
        // name repeated in two of them is exactly what this has to catch.
        let names: Vec<&str> = all().map(|d| d.name).collect();
        for (i, name) in names.iter().enumerate() {
            assert!(
                !names[..i].contains(name),
                "duplicate catalog entry {:?}",
                name
            );
        }
    }
}
