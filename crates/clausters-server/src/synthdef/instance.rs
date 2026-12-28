//! Runtime instance of a SynthDef: the UGen vector plus its wiring.

use std::sync::Arc;

use crate::dsp::buffer::Buffer;
use crate::dsp::rand::{Generators, SynthRand};
use crate::dsp::registry::{BuildCtx, ExecMode};
use crate::dsp::spectral::SpectralChain;
use crate::dsp::{
    BLOCK_SIZE, Block, DemandInputs, DoneAction, MAX_UGEN_INPUTS, NodeRequest, ProcessCtx, Rate,
    ReplyMsg, UGen, USUAL_UGEN_INPUTS, at,
};
use crate::node::{ControlMap, SynthNode};
use crate::server::meters::Meters;
use crate::synthdef::{ControlType, InputRef, SynthDef};

/// Built entirely on the network thread (allocates); `process` runs on the
/// audio thread and does not allocate.
pub struct UGenSynth {
    def: Arc<SynthDef>,
    controls: Vec<f32>,
    /// Bus mappings parallel to `controls` (`/node_map`/`/node_mapAudio`).
    maps: Vec<ControlMap>,
    ugens: Vec<Box<dyn UGen>>,
    /// One output wire per UGen, cache-line aligned.
    wires: Vec<Block>,
    /// Synth-private feedback channels (`LocalIn`/`LocalOut`): unlike `wires`,
    /// these **persist across blocks** -- that persistence is the one-block
    /// feedback delay. Empty for defs without feedback.
    locals: Vec<Block>,
    /// Synth-private spectral frames, one per `FFT` chain, shared by that
    /// chain's `FFT`/`PV_*`/`IFFT` UGens through their compile-assigned slot.
    /// Persistent across blocks and allocated once here (network thread), never
    /// on the audio thread. Empty for defs with no `FFT`.
    chains: Vec<SpectralChain>,
    /// The synth's own buffers (`LocalBuf`), allocated here and numbered
    /// after the pool: what [`ProcessCtx::buffer`] resolves past it. Empty
    /// for defs with none.
    local_buffers: Vec<Option<Arc<Buffer>>>,
    /// False until the first `process` runs. The `ir` init pass runs each
    /// `ir` UGen exactly once, on that first block; its wire then holds the
    /// value (wires persist across blocks) and the UGen is skipped thereafter.
    initialized: bool,
    /// True when any UGen is a side-effect reply UGen (`SendReply`/`SendTrig`/
    /// `Poll`); precomputed so `has_replies` is O(1) and the tree only
    /// enqueues these synths for the reply drain.
    has_reply_ugens: bool,
    /// Whether a UGen may act on another node (`Free`, `Pause`).
    has_node_requests: bool,
    /// How late its latest output is ([`longest_path`]).
    latency: usize,
    /// True when any UGen streams from disk (`UGen::cued`): the synths a
    /// transport's cue runs.
    streams: bool,
}

/// One demand UGen's inputs as the pull protocol sees them -- the synth
/// side of [`DemandInputs`].
///
/// `ugens` and `wires` are the **prefix** of the graph before the UGen being
/// served, so an index into either stays absolute while every nested pull
/// targets a strictly smaller one. That is what makes the recursion both
/// expressible and obviously sound: the UGens borrowed up the call stack form a
/// strictly decreasing chain of indices, so no UGen can be reached twice and no
/// `&mut` ever aliases. The graph is acyclic by construction (a UGen's inputs
/// are earlier UGens), and `MAX_DEMAND_DEPTH` bounds the depth at compile time,
/// so this cannot run away on the audio thread. Nothing here allocates.
struct Pull<'a> {
    def: &'a SynthDef,
    controls: &'a [f32],
    /// Output wires of the UGens before the one being served.
    wires: &'a [Block],
    /// The UGens before the one being served.
    ugens: &'a mut [Box<dyn UGen>],
    /// Input references of the UGen being served.
    refs: &'a [InputRef],
    ctx: ProcessCtx<'a>,
    /// Sample within the slice at which an ordinary input is read.
    frame: usize,
}

impl Pull<'_> {
    /// The recursion step: runs `f` with UGen `w` and a `Pull` over *its*
    /// inputs. `w` is strictly less than the index this `Pull` serves, so the
    /// split is always disjoint.
    fn nested<R>(&mut self, w: usize, f: impl FnOnce(&mut dyn UGen, &mut Pull) -> R) -> R {
        let (head, tail) = self.ugens.split_at_mut(w);
        let mut inner = Pull {
            def: self.def,
            controls: self.controls,
            wires: self.wires,
            ugens: head,
            refs: &self.def.ugens[w].inputs,
            ctx: self.ctx,
            frame: self.frame,
        };
        f(&mut *tail[0], &mut inner)
    }

    /// Wire `w` read as an ordinary value: one sample per block for `kr`/`ir`,
    /// the current frame for `ar`. Wire slices are run-relative (index 0 is the
    /// first frame of *this* slice), so `frame` indexes them directly.
    fn wire_value(&self, w: usize) -> f32 {
        if self.def.ugens[w].rate == Rate::Ar {
            self.wires[w].0[self.frame.min(BLOCK_SIZE - 1)]
        } else {
            self.wires[w].0[0]
        }
    }

    /// Whether wire `w` carries a demand stream rather than samples.
    fn is_stream(&self, w: usize) -> bool {
        self.def.ugens[w].rate == Rate::Dr
    }
}

impl DemandInputs for Pull<'_> {
    fn len(&self) -> usize {
        self.refs.len()
    }

    fn is_demand(&self, k: usize) -> bool {
        matches!(self.refs.get(k), Some(&InputRef::Wire(w)) if self.is_stream(w))
    }

    fn pull(&mut self, k: usize) -> f32 {
        match self.refs.get(k) {
            // An input that does not exist has nothing to yield.
            None => f32::NAN,
            Some(&InputRef::Const(c)) => self.def.constants[c],
            Some(&InputRef::Control(c)) => self.controls[c],
            Some(&InputRef::Wire(w)) => {
                if self.is_stream(w) {
                    let ctx = self.ctx;
                    self.nested(w, |u, inner| u.demand(&ctx, inner))
                } else {
                    self.wire_value(w)
                }
            }
        }
    }

    fn reset(&mut self, k: usize) {
        if let Some(&InputRef::Wire(w)) = self.refs.get(k)
            && self.is_stream(w)
        {
            self.nested(w, |u, inner| u.reset_demand(inner));
        }
    }

    fn at(&self, k: usize) -> f32 {
        match self.refs.get(k) {
            None => 0.0,
            Some(&InputRef::Const(c)) => self.def.constants[c],
            Some(&InputRef::Control(c)) => self.controls[c],
            // A demand wire is never written in block order: it has no samples.
            Some(&InputRef::Wire(w)) if self.is_stream(w) => 0.0,
            Some(&InputRef::Wire(w)) => self.wire_value(w),
        }
    }

    fn seek(&mut self, frame: usize) {
        self.frame = frame;
    }
}

impl UGenSynth {
    /// Builds the instance on the network thread. `sample_rate` reaches the
    /// UGens' constructors through [`BuildCtx`], for the kinds whose
    /// *allocation* is sized in samples (a delay line); the engine's own rate
    /// arrives per block in `ProcessCtx` as before.
    ///
    /// The instance's random UGens draw from a table of generators of its
    /// own, seeded from `seed`: a synth outside a server, as a test or a
    /// render of one graph builds it. A server's synths draw from the
    /// engine's table ([`UGenSynth::built`]).
    pub fn new(def: Arc<SynthDef>, sample_rate: f32, seed: u64) -> Self {
        Self::metered(def, sample_rate, seed, Meters::detached())
    }

    /// [`UGenSynth::new`] whose UGens that own a thread (`DiskIn`, `DiskOut`)
    /// account its work in `meters`, a server's load table.
    pub fn metered(def: Arc<SynthDef>, sample_rate: f32, seed: u64, meters: Arc<Meters>) -> Self {
        Self::built(
            def,
            sample_rate,
            &Generators::seeded(seed),
            meters,
            false,
            0.0,
        )
    }

    /// The instance a server builds: its random UGens draw from
    /// `generators`, the engine's table ([`crate::dsp::rand`]), and when
    /// `offline` (`BuildCtx::offline`) its streams wait for their threads
    /// instead of racing them.
    pub fn built(
        def: Arc<SynthDef>,
        sample_rate: f32,
        generators: &Arc<Generators>,
        meters: Arc<Meters>,
        offline: bool,
        subsample: f32,
    ) -> Self {
        let rand = SynthRand::new(Arc::clone(generators));
        let mut build_ctx = BuildCtx::metered(sample_rate, BLOCK_SIZE, rand, meters);
        build_ctx.offline = offline;
        build_ctx.subsample = subsample;
        let controls = def.control_defaults.clone();
        let maps = vec![ControlMap::UNMAPPED; controls.len()];
        let ugens: Vec<_> = def
            .ugens
            .iter()
            .map(|u| (u.desc.build)(&u.config, &build_ctx))
            .collect();
        let wires = vec![Block::SILENCE; ugens.len()];
        let locals = vec![Block::SILENCE; def.num_locals];
        let chains = def
            .spectral_sizes
            .iter()
            .map(|&sz| SpectralChain::new(sz))
            .collect();
        // Zeroed, which scsynth's are not: a `LocalBuf` it allocates holds
        // whatever the memory held until a `ClearBuf` or a write.
        let local_buffers = def
            .local_buffers
            .iter()
            .map(|&(channels, frames)| {
                Some(Arc::new(Buffer::zeroed(
                    frames,
                    channels,
                    sample_rate as f64,
                )))
            })
            .collect();
        let latency = longest_path(&def, &ugens);
        let has_reply_ugens = ugens.iter().any(|u| u.is_reply());
        let has_node_requests = ugens.iter().any(|u| u.requests_nodes());
        let streams = ugens.iter().any(|u| u.cued().is_some());
        Self {
            def,
            controls,
            maps,
            ugens,
            wires,
            locals,
            chains,
            local_buffers,
            initialized: false,
            has_reply_ugens,
            has_node_requests,
            streams,
            latency,
        }
    }
}

/// **How late the latest wire of a graph is**: the latencies of the UGens
/// along each path summed, and the longest path's. Two channels that each
/// convolve are as late as one. Paths of unequal latency inside one def are
/// not aligned with each other: synths connected by buses are.
fn longest_path(def: &SynthDef, ugens: &[Box<dyn UGen>]) -> usize {
    let mut late = vec![0usize; ugens.len()];
    for (i, ugen) in ugens.iter().enumerate() {
        let before = def.ugens[i].inputs.iter().filter_map(|input| match input {
            InputRef::Wire(w) if *w < i => Some(late[*w]),
            _ => None,
        });
        late[i] = before.max().unwrap_or(0) + ugen.latency();
    }
    late.into_iter().max().unwrap_or(0)
}

impl SynthNode for UGenSynth {
    fn control_state(&self, index: usize) -> Option<(f32, ControlMap)> {
        Some((*self.controls.get(index)?, *self.maps.get(index)?))
    }

    fn latency(&self) -> usize {
        self.latency
    }

    fn resume(&mut self) {
        for u in &mut self.ugens {
            u.resume();
        }
    }

    fn cue(&mut self, ctx: &mut ProcessCtx) -> Option<bool> {
        if !self.streams {
            return None;
        }
        self.process(ctx);
        Some(self.ugens.iter().all(|u| u.cued() != Some(false)))
    }

    fn looped(&self, transport: &crate::dsp::TransportCtx) -> Option<bool> {
        if !self.streams {
            return None;
        }
        Some(
            self.ugens
                .iter()
                .all(|u| u.looped(transport) != Some(false)),
        )
    }

    fn reset(&mut self) {
        for u in &mut self.ugens {
            u.reset();
        }
        for wire in self.wires.iter_mut().chain(&mut self.locals) {
            *wire = Block::SILENCE;
        }
        for chain in &mut self.chains {
            chain.reset();
        }
        // A new note starts from empty buffers, its `SetBuf`s writing them
        // again in the `ir` pass.
        for buf in self.local_buffers.iter().flatten() {
            for i in 0..buf.len() {
                buf.set_at(i, 0.0);
            }
        }
        // The `ir` pass runs again on the next block, so a scalar reads the
        // controls the new note set.
        self.initialized = false;
    }

    fn set_node_id(&mut self, id: i32) {
        for u in &mut self.ugens {
            u.set_node_id(id);
        }
    }

    fn process(&mut self, ctx: &mut ProcessCtx) {
        // The synth's own buffers join the pool for its UGens.
        let mut synth_ctx = ProcessCtx {
            local_buffers: &self.local_buffers,
            ..*ctx
        };
        let ctx = &mut synth_ctx;
        // Pull any bus-mapped controls before running UGens: a control bus
        // value, or one frame of an audio bus (control-rate, `/node_mapAudio`).
        // Written straight to `controls`, never through `set_control` (which
        // would clear the mapping).
        for i in 0..self.maps.len() {
            let m = self.maps[i];
            if m.bus >= 0 {
                self.controls[i] = if m.audio {
                    ctx.buses
                        .audio((m.bus as usize).min(ctx.buses.audio_count() - 1))[ctx.offset]
                } else {
                    ctx.buses.control_value(m.bus as usize)
                };
            }
        }
        // `ctx.frames` < BLOCK_SIZE when a scheduled bundle split the block:
        // every `ar` wire then carries only the slice being processed. A `kr`
        // or `ir` wire is length-1 (one value per block / per node life); the
        // `wire_len` helper picks the right slice length by the producer rate.
        let wire_len = |def: &SynthDef, w: usize, frames: usize| {
            if def.ugens[w].rate == Rate::Ar {
                frames
            } else {
                1
            }
        };
        // **On the first block every `ir` UGen runs before the rest**, as
        // scsynth's constructors all run before its first block: an `ir`
        // UGen reads only `ir` inputs, so it can, and what one does to the
        // synth's state at its start (a `SetBuf` filling a `LocalBuf`) is
        // then there for every reader, wherever the def placed it.
        let first = !self.initialized;
        let def: &SynthDef = &self.def;
        let n = self.ugens.len();
        let is_ir = move |i: &usize| def.ugens[*i].rate == Rate::Ir;
        let order = (0..n)
            .filter(move |i| first && is_ir(i))
            .chain((0..n).filter(move |i| !is_ir(i)));
        for i in order {
            let rate = self.def.ugens[i].rate;
            // Demand-rate UGens produce nothing in block order -- their driver
            // pulls them (see the Demand arm below).
            if rate == Rate::Dr {
                continue;
            }
            // `ir` UGens are computed once at init and then held: after the
            // first block their wire already carries the value, so skip them.
            if rate == Rate::Ir && self.initialized {
                continue;
            }
            // `ar`: one value per sample; `kr`/`ir`: one value per block.
            let out_len = if rate == Rate::Ar { ctx.frames } else { 1 };

            // Every UGen runs at *its own* sample rate, scsynth's
            // `unit->mRate->mSampleRate`. A `kr` UGen emits one sample per
            // slice, so one of its samples lasts `frames` engine samples and
            // its rate is `full / frames` -- which is the control rate for a
            // whole block, and stays exact when a scheduled bundle splits one
            // (the slice is shorter, the tick covers less time, and the two
            // cancel). Deriving it per slice rather than from `BLOCK_SIZE` is
            // what keeps a split block from advancing control time too fast.
            // Everything time-dependent then divides by `ctx.sample_rate` and
            // is correct at either rate with no branch of its own.
            let mut kr_ctx;
            let ctx: &mut ProcessCtx = if rate == Rate::Kr {
                kr_ctx = *ctx;
                kr_ctx.sample_rate = ctx.full_sample_rate / ctx.frames.max(1) as f32;
                &mut kr_ctx
            } else {
                &mut *ctx
            };

            // Topological order guarantees inputs only reference earlier wires.
            let (earlier, rest) = self.wires.split_at_mut(i);
            let output = &mut rest[0].0[..out_len];

            let refs = &self.def.ugens[i].inputs;
            // **As wide as this UGen needs**: the usual list, or the whole
            // ceiling for the few that take more (a long envelope) -- one of
            // the two is cleared, so the common case pays for 32 slots a
            // block, not for the ceiling.
            let (mut usual, mut wide);
            let inputs: &mut [&[f32]] = if refs.len() <= USUAL_UGEN_INPUTS {
                usual = [&[][..]; USUAL_UGEN_INPUTS];
                &mut usual
            } else {
                wide = [&[][..]; MAX_UGEN_INPUTS];
                &mut wide
            };
            for (k, r) in refs.iter().enumerate() {
                inputs[k] = match r {
                    InputRef::Const(c) => std::slice::from_ref(&self.def.constants[*c]),
                    InputRef::Control(c) => std::slice::from_ref(&self.controls[*c]),
                    InputRef::Wire(w) => &earlier[*w].0[..wire_len(&self.def, *w, ctx.frames)],
                };
            }
            // LocalIn/LocalOut feed back through the persistent `locals`
            // buffer -- synth-private state the UGen trait can't reach -- so
            // they are handled here instead of by `process`. Reading before
            // writing (LocalIn precedes LocalOut, enforced at compile) is the
            // one-block delay.
            let (lo, hi) = (ctx.offset, ctx.offset + ctx.frames);
            match self.def.ugens[i].desc.exec {
                ExecMode::LocalIn => {
                    let ch = inputs[0][0] as usize;
                    output.copy_from_slice(&self.locals[ch].0[lo..hi]);
                }
                ExecMode::LocalOut => {
                    let ch = inputs[0][0] as usize;
                    let signal = inputs[1];
                    let dst = &mut self.locals[ch].0[lo..hi];
                    for (j, d) in dst.iter_mut().enumerate() {
                        *d = at(signal, j);
                    }
                    // Pass the signal through this UGen's wire too, so a
                    // LocalOut can sit mid-chain and still feed later UGens.
                    for (j, o) in output.iter_mut().enumerate() {
                        *o = at(signal, j);
                    }
                }
                // Done query: `Done`/`FreeSelfWhenDone` read the *done
                // flag* of the UGen input 0 names -- an identity, not a value,
                // like the demand source below. Topological order puts that
                // UGen before this one, so the flag is the one it raised this
                // very slice.
                ExecMode::DoneQuery => {
                    let (u_earlier, u_rest) = self.ugens.split_at_mut(i);
                    let flag = match refs.first() {
                        // Compile guarantees a wire to a kind with a done flag.
                        Some(InputRef::Wire(w)) => u_earlier[*w].is_done(),
                        _ => false,
                    };
                    u_rest[0].set_done_flag(flag);
                    u_rest[0].process(ctx, &inputs[..refs.len()], output);
                }
                // Demand driver : the driver decides
                // when to pull, and `Pull` resolves each of its inputs -- a
                // value if it is one, the next item of a stream if it is a `dr`
                // wire, recursing into that stream's own demand inputs. The
                // sources are reached only this way (they are skipped in block
                // order), so there is a single mutable path to each and nothing
                // allocates.
                ExecMode::DemandDriver => {
                    let ctx_copy = *ctx; // Copy: shared refs, no aliasing
                    let (u_earlier, u_rest) = self.ugens.split_at_mut(i);
                    let mut pull = Pull {
                        def: &self.def,
                        controls: &self.controls,
                        wires: earlier,
                        ugens: u_earlier,
                        refs,
                        ctx: ctx_copy,
                        frame: 0,
                    };
                    u_rest[0].drive(&ctx_copy, &mut pull, output);
                }
                // Spectral chain: the FFT/PV_*/IFFT UGen runs with its
                // synth-private `SpectralChain`, resolved by the compile-
                // assigned slot. `chains` is a distinct field from `ugens`, so
                // both can be borrowed mutably at once.
                ExecMode::Spectral => {
                    let slot = self.def.ugens[i]
                        .chain_slot
                        .expect("compile assigns a chain slot to every spectral UGen");
                    // A two-chain combiner borrows both of its chains at
                    // once; compile guarantees the slots are distinct, so the
                    // split borrow is always disjoint.
                    if let Some(slot_b) = self.def.ugens[i].chain_slot_b {
                        let (a, b) = if slot < slot_b {
                            let (lo, hi) = self.chains.split_at_mut(slot_b);
                            (&mut lo[slot], &mut hi[0])
                        } else {
                            let (lo, hi) = self.chains.split_at_mut(slot);
                            (&mut hi[0], &mut lo[slot_b])
                        };
                        self.ugens[i].process_spectral_pair(
                            ctx,
                            &inputs[..refs.len()],
                            output,
                            a,
                            b,
                        );
                    } else {
                        self.ugens[i].process_spectral(
                            ctx,
                            &inputs[..refs.len()],
                            output,
                            &mut self.chains[slot],
                        );
                    }
                }
                ExecMode::Normal => self.ugens[i].process(ctx, &inputs[..refs.len()], output),
            }
        }
        // Trigger controls hold their `/node_set` value for exactly one
        // block, then reset to 0 so a rising edge fires once (e.g. an EnvGen
        // gate). Cheap: most defs carry no triggers.
        for (i, ty) in self.def.control_types.iter().enumerate() {
            if *ty == ControlType::Trigger {
                self.controls[i] = 0.0;
            }
        }
        // The `ir` init pass has now run (on the first block); mark it so `ir`
        // UGens are skipped from here on.
        self.initialized = true;
    }

    fn set_control(&mut self, index: u32, value: f32) {
        let i = index as usize;
        // Scalar (`ir`) controls are read once at init and frozen: a
        // `/node_set` after the synth has run is ignored, per scsynth. The initial
        // `/synth_new` values are applied before the first block (still `!initialized`),
        // so they take.
        if self.initialized && matches!(self.def.control_types.get(i), Some(ControlType::Scalar)) {
            return;
        }
        // An explicit set overrides and clears any mapping (scsynth).
        if let Some(m) = self.maps.get_mut(i) {
            m.bus = -1;
        }
        // unknown indices are ignored, like scsynth
        if let Some(c) = self.controls.get_mut(i) {
            *c = value;
        }
    }

    fn map_control(&mut self, index: u32, bus: i32, audio: bool) {
        if let Some(m) = self.maps.get_mut(index as usize) {
            *m = ControlMap { bus, audio };
        }
    }

    fn ugen_count(&self) -> usize {
        self.ugens.len()
    }

    fn ugen_command(&mut self, index: u32, cmd: &crate::dsp::UGenCmd) {
        if let Some(ugen) = self.ugens.get_mut(index as usize) {
            ugen.command(cmd);
        }
    }

    fn has_replies(&self) -> bool {
        self.has_reply_ugens
    }

    fn drain_replies(&mut self, node_id: i32, sink: &mut dyn FnMut(ReplyMsg)) {
        for ugen in &mut self.ugens {
            ugen.drain_replies(node_id, sink);
        }
    }

    fn node_requests(&self, sink: &mut dyn FnMut(NodeRequest)) {
        if self.has_node_requests {
            for u in &self.ugens {
                if let Some(r) = u.node_request() {
                    sink(r);
                }
            }
        }
    }

    fn done_action(&self) -> DoneAction {
        let mut max_action = DoneAction::None;
        for u in &self.ugens {
            let act = u.done();
            if (act as u8) > (max_action as u8) {
                max_action = act;
            }
        }
        max_action
    }
}
