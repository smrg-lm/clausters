//! What a Faust instance does in the node tree, whichever backend compiled it.
//!
//! The native backend holds a libfaust instance and the page's a struct in the
//! engine's own memory, but everything around the one `compute` call is the
//! same code: the controls are the def's UI parameters in declaration order
//! followed by the reserved ones ([`reserved`]), `/node_set` is an aligned
//! store into a zone, bus-mapped parameters are pulled into their zones before
//! `compute`, inputs are copied out before outputs are summed into the buses,
//! and the node counts as one UGen. [`FaustBody`] is that code, and each
//! backend's `FaustSynth` holds one beside its instance.

use crate::dsp::{Block, NUM_AUDIO_BUSES, ProcessCtx};
use crate::faust::ParamSpec;
use crate::node::ControlMap;
use clausters_core::graphs::plugin_catalog::{REDUCTION, SIDECHAIN};

/// **The controls a def has after its parameters**, each with its default: the
/// `out` and `in` buses, `sidechain` for a def that declares one and
/// `reduction` for one with a bargraph of that name, both at -1, connected to
/// nothing.
pub fn reserved(sidechain: usize, reduction: usize) -> impl Iterator<Item = (&'static str, f32)> {
    [("out", 0.0), ("in", 0.0)]
        .into_iter()
        .chain((sidechain > 0).then_some((SIDECHAIN, -1.0)))
        .chain((reduction > 0).then_some((REDUCTION, -1.0)))
}

/// **A def's control by its name**: its parameters first, in declaration order,
/// then the [`reserved`] ones it has.
pub fn control_index(
    params: &[ParamSpec],
    (sidechain, reduction): (usize, usize),
    name: &str,
) -> Option<u32> {
    let own = params.iter().position(|p| p.name == name);
    own.or_else(|| {
        let at = reserved(sidechain, reduction).position(|(r, _)| r == name)?;
        Some(params.len() + at)
    })
    .map(|i| i as u32)
}

/// The node-tree half of a Faust instance: its zones, their bus maps, the
/// buses it reads and writes, and the staging buffers `compute` runs over.
pub struct FaustBody {
    /// Parameter zones inside the instance, aligned with the def's params.
    zones: Vec<*mut f32>,
    /// Bus mappings parallel to `zones` (`/node_map`/`/node_mapAudio`). The
    /// reserved `out`/`in` routing controls are not mappable.
    maps: Vec<ControlMap>,
    out_bus: usize,
    out_value: f32,
    in_value: f32,
    in_bus: usize,
    /// How many of the inputs, the first ones, read from `in`; the others
    /// are the sidechain.
    main_inputs: usize,
    side_value: f32,
    side_bus: usize,
    /// The bargraphs that say its gain reduction, inside the instance.
    reductions: Vec<*mut f32>,
    /// The first control bus they are written to; negative writes none.
    reduction_value: f32,
    in_bufs: Vec<Block>,
    out_bufs: Vec<Block>,
    /// Scratch pointer arrays for `compute`, refreshed every block.
    in_ptrs: Vec<*mut f32>,
    out_ptrs: Vec<*mut f32>,
}

impl FaustBody {
    /// A body over `zones` (pointers into the instance, which must outlive
    /// it), with the bargraphs that say its `reductions` (into it too),
    /// `num_inputs` inputs, the last `sidechain` of them its sidechain, and
    /// `num_outputs` outputs. Allocates: network thread only.
    pub fn new(
        (zones, reductions): (Vec<*mut f32>, Vec<*mut f32>),
        (num_inputs, sidechain): (usize, usize),
        num_outputs: usize,
    ) -> Self {
        let maps = vec![ControlMap::UNMAPPED; zones.len()];
        FaustBody {
            zones,
            maps,
            out_bus: 0,
            out_value: 0.0,
            in_value: 0.0,
            in_bus: 0,
            main_inputs: num_inputs - sidechain,
            side_value: -1.0,
            side_bus: 0,
            reductions,
            reduction_value: -1.0,
            in_bufs: vec![Block::SILENCE; num_inputs],
            out_bufs: vec![Block::SILENCE; num_outputs],
            in_ptrs: vec![std::ptr::null_mut(); num_inputs],
            out_ptrs: vec![std::ptr::null_mut(); num_outputs],
        }
    }

    /// One call's worth of processing around `compute(frames, inputs,
    /// outputs)`, the backend's own entry point.
    pub fn process(
        &mut self,
        ctx: &mut ProcessCtx,
        compute: impl FnOnce(i32, *mut *mut f32, *mut *mut f32),
    ) {
        // Scheduled bundles may split the block: only the
        // `offset..offset+frames` range of the buses belongs to this call.
        let (offset, frames) = (ctx.offset, ctx.frames);
        // Pull bus-mapped parameters into their zones before `compute` reads
        // them: a control bus, or one frame of an audio bus (control-rate,
        // `/node_mapAudio`). Zones are scalar, so audio mappings are always
        // sampled -- Faust has no audio-rate parameter.
        for i in 0..self.maps.len() {
            let m = self.maps[i];
            if m.bus >= 0 {
                let v = if m.audio {
                    ctx.buses
                        .audio((m.bus as usize).min(ctx.buses.audio_count() - 1))[offset]
                } else {
                    ctx.buses.control_value(m.bus as usize)
                };
                // SAFETY: a zone points into the instance, which outlives the
                // body (see `new`).
                unsafe { self.zones[i].write(v) };
            }
        }
        for i in 0..self.in_bufs.len() {
            let staged = &mut self.in_bufs[i].0[..frames];
            let first = match i.checked_sub(self.main_inputs) {
                None => Some(self.in_bus + i),
                Some(channel) => (self.side_value >= 0.0).then_some(self.side_bus + channel),
            };
            match first {
                Some(bus) => {
                    let bus = bus.min(NUM_AUDIO_BUSES - 1);
                    staged.copy_from_slice(&ctx.buses.audio(bus)[offset..offset + frames]);
                }
                // a sidechain no bus feeds is silent
                None => staged.fill(0.0),
            }
            self.in_ptrs[i] = self.in_bufs[i].0.as_mut_ptr();
        }
        for i in 0..self.out_bufs.len() {
            self.out_ptrs[i] = self.out_bufs[i].0.as_mut_ptr();
        }
        compute(
            frames as i32,
            self.in_ptrs.as_mut_ptr(),
            self.out_ptrs.as_mut_ptr(),
        );
        if self.reduction_value >= 0.0 {
            for (i, zone) in self.reductions.iter().enumerate() {
                // SAFETY: as the parameter zones, read by the thread that
                // just ran `compute`.
                let db = unsafe { **zone };
                ctx.buses.control.set(self.reduction_value as usize + i, db);
            }
        }
        for (i, buf) in self.out_bufs.iter().enumerate() {
            let bus = (self.out_bus + i).min(NUM_AUDIO_BUSES - 1);
            // a bus its input reads is worked on in place
            let read = self.in_bus..self.in_bus + self.main_inputs;
            // SAFETY: stage disjointness -- no other thread touches this bus
            // while we write it.
            unsafe {
                ctx.buses
                    .put(bus, offset, &buf.0[..frames], read.contains(&bus))
            };
        }
    }

    /// Stored control state for validating an off-thread routing snapshot.
    pub fn control_state(&self, index: usize) -> Option<(f32, ControlMap)> {
        if let Some(zone) = self.zones.get(index) {
            // SAFETY: the audio owner reads its instance's parameter zone.
            Some((unsafe { **zone }, self.maps[index]))
        } else {
            let value = match self.reserved_at(index)? {
                "out" => self.out_value,
                "in" => self.in_value,
                SIDECHAIN => self.side_value,
                _ => self.reduction_value,
            };
            Some((value, ControlMap::UNMAPPED))
        }
    }

    /// Which of the [`reserved`] controls control `index` is.
    fn reserved_at(&self, index: usize) -> Option<&'static str> {
        let sidechain = self.in_bufs.len() - self.main_inputs;
        let at = index.checked_sub(self.zones.len())?;
        reserved(sidechain, self.reductions.len())
            .nth(at)
            .map(|(name, _)| name)
    }

    pub fn set_control(&mut self, index: u32, value: f32) {
        let i = index as usize;
        // An explicit set overrides and clears any mapping (scsynth).
        if let Some(m) = self.maps.get_mut(i) {
            m.bus = -1;
        }
        if let Some(zone) = self.zones.get(i) {
            // SAFETY: as in `process`.
            unsafe { zone.write(value) };
            return;
        }
        // anything else is ignored, like scsynth
        match self.reserved_at(i) {
            Some("out") => {
                self.out_value = value;
                self.out_bus = clamp_first_bus(value, self.out_bufs.len());
            }
            Some("in") => {
                self.in_value = value;
                self.in_bus = clamp_first_bus(value, self.main_inputs);
            }
            Some(SIDECHAIN) => {
                self.side_value = value;
                self.side_bus = clamp_first_bus(value, self.in_bufs.len() - self.main_inputs);
            }
            Some(_) => self.reduction_value = value,
            None => {}
        }
    }

    /// Writes parameter zone `index` and leaves its bus map alone -- what a
    /// reset puts back, unlike [`Self::set_control`], which unmaps.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn write_zone(&mut self, index: usize, value: f32) {
        if let Some(zone) = self.zones.get(index) {
            // SAFETY: as in `process`.
            unsafe { zone.write(value) };
        }
    }

    pub fn map_control(&mut self, index: u32, bus: i32, audio: bool) {
        // Only the parameter zones are mappable; `out`/`in` routing is not.
        if let Some(m) = self.maps.get_mut(index as usize) {
            *m = ControlMap { bus, audio };
        }
    }
}

/// Clamps a bus control value so the synth's whole channel span stays inside
/// the audio buses.
fn clamp_first_bus(value: f32, width: usize) -> usize {
    let max_first = NUM_AUDIO_BUSES - width.max(1);
    (value.max(0.0) as usize).min(max_first)
}
