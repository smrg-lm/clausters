//! The meter: what a level looks like when a person has to read it.
//!
//! A picture of the raw block peak is unreadable -- it flickers, and a transient
//! shows for one frame of the screen or for none at all. Every meter anybody has
//! ever read answers three rules instead: the attack is instantaneous, the fall
//! is a fixed number of decibels per second, and a peak is held long enough to
//! be seen. Those rules are arithmetic, so they live in
//! [`clausters_core::analysis::measure::Ballistics`] and this is the UGen that runs them:
//! two clients drawing two different falls off one signal would be two answers
//! to a question that has one.
//!
//! It emits the value rather than writing it anywhere, so what a caller does
//! with it -- a control bus per channel in a mixer, a `SendReply`, a signal that
//! drives something -- stays the caller's.

use clausters_core::analysis::measure::Ballistics;

use crate::dsp::{ProcessCtx, UGen, at};

/// A meter's ballistics over a signal. Inputs: 0 signal, 1 fall in decibels per
/// second, 2 the seconds a peak is held before it begins to fall.
///
/// One block is one measurement: the block's own peak goes in, and the whole
/// block comes out at what the meter now reads. That is what a meter *is* -- a
/// number per block, which is also exactly what a control bus carries -- and it
/// is why a finer answer would be samples nothing can read.
pub struct Meter {
    state: Ballistics,
}

impl Meter {
    pub fn new() -> Self {
        Self {
            state: Ballistics::new(),
        }
    }
}

impl Default for Meter {
    fn default() -> Self {
        Self::new()
    }
}

impl UGen for Meter {
    fn reset(&mut self) {
        self.state = Ballistics::new();
    }

    fn resume(&mut self) {
        // A held peak is "the loudest thing lately", and lately ended when the
        // transport did: a meter thawed with the old pass's peak still up
        // reports a level the transport has not played yet.
        self.state = Ballistics::new();
    }

    fn process(&mut self, ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
        let signal = inputs[0];
        // **Every sample the input carries**, not every sample this UGen
        // emits. A `kr` meter emits one number a block and its audio-rate
        // input is still the whole block, so walking the *output* would read
        // one sample in sixty-four and call it the peak -- which is exactly the
        // reading a meter exists to not give.
        let mut peak = 0.0f32;
        for &sample in signal {
            peak = peak.max(sample.abs());
        }
        let seconds = if ctx.sample_rate > 0.0 {
            output.len() as f32 / ctx.sample_rate
        } else {
            0.0
        };
        let level = self
            .state
            .tick(peak, seconds, at(inputs[1], 0), at(inputs[2], 0));
        output.fill(level);
    }
}

/// **Counting overs**: how many times the signal was flattened, since the pass
/// began. Inputs: 0 signal, 1 the ceiling in linear amplitude, 2 how many
/// consecutive samples at or over it count as one over.
///
/// The count and not the flag, for the reason a level is a level and not a
/// colour: the flag is a *reader's* state -- it stays lit until a hand puts it
/// out, and two windows watching one bus each have their own -- while the count
/// is the signal's, and it is what a reader differences to notice an over it
/// has not seen yet. [`clausters_core::analysis::measure::ClipLatch`] is the other half,
/// and it lives wherever the mark is drawn.
///
/// It runs per **sample** rather than per block, unlike [`Meter`]: a run is the
/// whole of what distinguishes a flattened peak from a sample that legitimately
/// reached full scale, and a block peak has already lost it.
pub struct ClipCount {
    state: clausters_core::analysis::measure::ClipCount,
}

impl ClipCount {
    pub fn new() -> Self {
        Self {
            state: clausters_core::analysis::measure::ClipCount::new(),
        }
    }
}

impl Default for ClipCount {
    fn default() -> Self {
        Self::new()
    }
}

impl UGen for ClipCount {
    fn reset(&mut self) {
        self.state.reset();
    }

    fn resume(&mut self) {
        // A new pass counts its own overs, and a count that goes backwards is
        // what puts a reader's mark out without anybody reaching for it.
        self.state.reset();
    }

    fn process(&mut self, _ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
        let signal = inputs[0];
        let ceiling = at(inputs[1], 0);
        let run = at(inputs[2], 0).max(1.0) as u32;
        // The input's samples, not this UGen's: see [`Meter::process`]. A run
        // is the whole of what this counts, so reading one sample a block
        // would not merely be coarse -- it would be counting a different thing.
        self.state.feed_block(signal, ceiling, run);
        output.fill(self.state.overs() as f32);
    }
}

/// **A meter's level, over the reconstructed signal.** Inputs: 0 signal, 1 fall
/// in decibels per second, 2 the seconds a peak is held before it begins to
/// fall -- the same three [`Meter`] takes, so a script swaps one for the other.
///
/// What goes in is not the block's largest sample but its **true peak**: the
/// signal between the samples, reconstructed with the ITU-R BS.1770-4 Annex 2
/// filter ([`clausters_core::dsp::resample::TruePeakMeter`]). A signal whose samples
/// all sit at full scale can reach three decibels over it between them, and
/// every converter sees that; a sample meter cannot. The reading is therefore
/// in **dBTP**, and it is never below what [`Meter`] reads off the same signal.
///
/// The filter's context lives across blocks, so a peak that straddles two of
/// them is still one peak. It walks the **input's** samples, as [`Meter`] does:
/// at control rate the output is one number a block and the input is still the
/// whole block.
pub struct TruePeak {
    filter: clausters_core::dsp::resample::TruePeakMeter,
    state: Ballistics,
}

impl TruePeak {
    pub fn new() -> Self {
        Self {
            filter: clausters_core::dsp::resample::TruePeakMeter::new(),
            state: Ballistics::new(),
        }
    }
}

impl Default for TruePeak {
    fn default() -> Self {
        Self::new()
    }
}

impl UGen for TruePeak {
    fn reset(&mut self) {
        self.filter.reset();
        self.state = Ballistics::new();
    }

    fn resume(&mut self) {
        // A new pass measures its own signal: neither the old pass's held peak
        // nor the tail of its last block in the filter's window.
        self.filter.reset();
        self.state = Ballistics::new();
    }

    fn process(&mut self, ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
        let peak = self.filter.feed_block(inputs[0]);
        let seconds = if ctx.sample_rate > 0.0 {
            output.len() as f32 / ctx.sample_rate
        } else {
            0.0
        };
        let level = self
            .state
            .tick(peak, seconds, at(inputs[1], 0), at(inputs[2], 0));
        output.fill(level);
    }
}

/// The inputs of a [`Lufs`] before its channels: the reading, the reset and
/// the gate.
const LUFS_HEAD: usize = 3;

/// **The loudness of a signal of any width**, as ITU-R BS.1770 and EBU R 128
/// define it. Inputs: 0 the reading, 1 a reset, 2 a gate, then the channels in
/// the field's order, weighted as a layout of that many is
/// ([`clausters_core::analysis::loudness::channel_weight`]: a surround at
/// 1.41, an LFE left out).
///
/// The reading is `0` the momentary loudness (the last 400 ms), `1` the
/// short-term one (the last 3 s), `2` the **integrated** one and `3` the
/// **range**, both over everything since the last reset: a rising edge of
/// input 1, or a transport's play over a governed node ([`UGen::resume`]).
/// All are in LUFS but the range, in LU. **With the gate at or under zero
/// the meter takes nothing and every reading holds**, and what comes after it
/// is measured as though it followed what came before.
///
/// The K-weighting, the windows, the gates and the readings are
/// [`clausters_core::analysis::loudness::LoudnessMeter`]'s, which the
/// constructor allocates whole, so the audio thread only feeds it. One
/// number a block comes out, as a meter's does, a loudness floored at the
/// absolute gate (-70 LUFS): silence reads the floor rather than minus
/// infinity, which a control bus and a reader would both have to
/// special-case.
pub struct Lufs {
    meter: clausters_core::analysis::loudness::LoudnessMeter,
    /// One frame of the channels, as the meter takes it.
    frame: Box<[f32]>,
    prev_reset: f32,
    /// Frames between two blocks the integrated readings are taken over, and
    /// the last count of them read: those two walk a histogram, so they are
    /// read again only when it holds another block.
    hop: u64,
    hops: u64,
    aggregate: f32,
}

impl Lufs {
    /// A meter for a def that wires `inputs` inputs, its channels among them.
    pub fn new(inputs: usize, sample_rate: f32) -> Self {
        use clausters_core::analysis::loudness::{HOP_SECONDS, LoudnessMeter};
        let channels = inputs.saturating_sub(LUFS_HEAD).max(1);
        let rate = f64::from(sample_rate.max(10.0));
        Self {
            meter: LoudnessMeter::new(channels, rate),
            frame: vec![0.0; channels].into_boxed_slice(),
            prev_reset: 0.0,
            hop: ((HOP_SECONDS * rate).round() as u64).max(1),
            hops: u64::MAX,
            aggregate: 0.0,
        }
    }

    fn restart(&mut self) {
        self.meter.reset();
        self.hops = u64::MAX;
    }

    /// The integrated loudness, or the range with `range`, as of the last
    /// block that ended.
    fn aggregate(&mut self, range: bool) -> f32 {
        let hops = self.meter.frames() / self.hop;
        if hops != self.hops {
            self.hops = hops;
            self.aggregate = if range {
                self.meter.range() as f32
            } else {
                floored(self.meter.integrated())
            };
        }
        self.aggregate
    }
}

/// A loudness no lower than the absolute gate.
fn floored(lufs: f64) -> f32 {
    lufs.max(clausters_core::analysis::loudness::ABSOLUTE_GATE) as f32
}

impl UGen for Lufs {
    fn reset(&mut self) {
        self.restart();
        self.prev_reset = 0.0;
    }

    fn resume(&mut self) {
        // a window over the last pass's audio is not what this one sounds
        self.restart();
    }

    fn process(&mut self, _ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
        for &reset in inputs[1] {
            if reset > 0.0 && self.prev_reset <= 0.0 {
                self.restart();
            }
            self.prev_reset = reset;
        }
        let gate = inputs[2];
        let channels = &inputs[LUFS_HEAD..];
        // the input's samples, as `Meter` reads them: a `kr` reading is one
        // number a block over the whole block
        let frames = channels.iter().map(|c| c.len()).max().unwrap_or(0);
        for n in 0..frames {
            if gate.get(n).copied().unwrap_or_else(|| at(gate, 0)) <= 0.0 {
                continue;
            }
            for (slot, channel) in self.frame.iter_mut().zip(channels) {
                *slot = channel.get(n).copied().unwrap_or_else(|| at(channel, 0));
            }
            self.meter.feed(&self.frame);
        }
        let which = at(inputs[0], 0).round() as i32;
        let reading = match which {
            2 => self.aggregate(false),
            3.. => self.aggregate(true),
            1 => floored(self.meter.short_term()),
            _ => floored(self.meter.momentary()),
        };
        output.fill(reading);
    }
}
