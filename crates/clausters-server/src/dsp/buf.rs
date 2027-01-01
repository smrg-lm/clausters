//! Buffer-reading and buffer-**writing** UGens: `PlayBuf` and `BufRd`,
//! `RecordBuf` and `BufWr`, plus the `BufInfo` family that reports a buffer's
//! shape/rate at run time.
//!
//! All four are **mono**: our UGens have a single output, so multichannel
//! buffers are read or written one channel per UGen via the `chan` input (two
//! UGens with the same inputs stay sample-locked, so a stereo file is two
//! readers and two writers). This diverges from scsynth's multi-output
//! PlayBuf/BufRd -- documented in `docs/schemas.md`. How the readers
//! interpolate is scsynth's: `PlayBuf` always cubically, `BufRd` as its
//! `interpolation` input says (1 none, 2 linear, 4 cubic), and both with
//! scsynth's rule at a buffer's ends -- the frames past an end are the
//! buffer's other end when looping and its own end frame when not.
//!
//! **A cue point belongs to a reader that carries a position.** `PlayBuf` and
//! `RecordBuf` advance themselves, so each takes a `trigger`, a frame to cue to
//! and a `done_action`; `BufRd` and `BufWr` are driven by a phase signal and
//! have no position of their own to cue -- re-cueing one means changing the
//! signal that drives it.
//!
//! **A buffer's contents are mutable** (`dsp::buffer`), so recording into one
//! while another node plays it is the ordinary case rather than a hazard: what
//! a reader crossing the write head sees is some old samples and some new,
//! never half of one, which is what a looper has always sounded like. The
//! writers here take `&self` on the buffer for the same reason everything else
//! does -- the pool reaches the audio thread through an `Arc`, and the cells
//! carry the mutability.

use crate::dsp::buffer::{Buffer, Run};
use crate::dsp::interp::cubic;
use crate::dsp::{DoneAction, ProcessCtx, UGen, at};

/// **A reader's place in a buffer**: the buffer, and the contiguous run it is
/// currently inside.
///
/// The run is the whole buffer, its cells taken once, so a read is an indexed
/// load with a bounds check in front ([`Buffer::run_at`]).
///
/// One of these lives in a local for the length of a `process` call: a run
/// borrows the buffer, and the buffer cannot be replaced while it is borrowed.
struct Reader<'a> {
    buf: &'a Buffer,
    run: Run<'a>,
}

impl<'a> Reader<'a> {
    /// A reader of `buf`, opened on the run frame 0 falls in.
    #[inline]
    fn new(buf: &'a Buffer) -> Self {
        Self {
            buf,
            run: buf.run_at(0),
        }
    }

    /// Reads at fractional frame `pos` (must be within `0..frames`) with linear
    /// interpolation; the upper frame wraps when looping, clamps otherwise.
    ///
    /// The two frames are read through the run when it holds them, and through
    /// the buffer when they are not -- which is exactly the seam: the last frame
    /// of a part interpolates towards the first of the next, and reading a zero
    /// there would click at every cut.
    /// One frame's sample, through the run when it holds the frame.
    #[inline]
    fn frame(&mut self, f: usize, channel: usize) -> f32 {
        if !self.run.holds(f) {
            self.run = self.buf.run_at(f);
        }
        self.run.sample(f, channel)
    }

    /// Reads at fractional frame `pos` (within `0..frames`) the way scsynth's
    /// readers do for an `interpolation` of 1 (none), 2 (linear) or 4
    /// (cubic); anything else reads linearly, as scsynth's does.
    ///
    /// The cubic reads two frames each side. Past an end they are the other
    /// end when looping and the end frame itself when not, which is
    /// scsynth's `LOOP_BODY_4`.
    #[inline]
    fn read_with(&mut self, pos: f64, channel: usize, looping: bool, interpolation: i32) -> f32 {
        match interpolation {
            1 => self.frame(pos as usize, channel),
            4 => {
                let frames = self.buf.frames();
                let i1 = pos as usize;
                let frac = pos - i1 as f64;
                let last = frames.saturating_sub(1);
                let (i0, i2, i3) = if looping {
                    (
                        (i1 + frames - 1) % frames,
                        (i1 + 1) % frames,
                        (i1 + 2) % frames,
                    )
                } else {
                    (i1.saturating_sub(1), (i1 + 1).min(last), (i1 + 2).min(last))
                };
                let y = |r: &mut Self, f| r.frame(f, channel) as f64;
                let (y0, y1, y2, y3) = (y(self, i0), y(self, i1), y(self, i2), y(self, i3));
                cubic(frac, y0, y1, y2, y3) as f32
            }
            _ => self.read(pos, channel, looping),
        }
    }

    #[inline]
    fn read(&mut self, pos: f64, channel: usize, looping: bool) -> f32 {
        let f0 = pos as usize; // pos >= 0 by contract
        let frac = pos - f0 as f64;
        let f1 = if f0 + 1 < self.buf.frames() {
            f0 + 1
        } else if looping {
            0
        } else {
            f0
        };
        // The run is re-taken only when the frame left it, so a block that
        // stays inside one part pays one comparison per sample.
        if !self.run.holds(f0) {
            self.run = self.buf.run_at(f0);
        }
        // **The one linear reading**, the core's, so that what this produces
        // and what a drawing of it claims are the same arithmetic.
        clausters_core::dsp::resample::Interpolator::played(
            self.run.sample(f0, channel),
            self.run.sample(f1, channel),
            frac,
        )
    }
}

/// Self-advancing buffer player. Inputs: 0 buffer index, 1 channel,
/// 2 rate (frames advanced per output sample, so 1.0 plays at the server
/// rate; scale by `buffer_sr / server_sr` to honor the file's pitch),
/// 3 loop flag, 4 `trigger`, 5 `start_pos` (the frame a start or a re-trigger
/// cues to), 6 `done_action`.
///
/// A rising `trigger` re-cues to `start_pos` mid-play, which is what makes one
/// player a re-usable voice instead of a one-use node. Without `loop`, reaching
/// the last frame (or frame 0, playing backwards) stops it there and fires the
/// done action -- `2` frees the synth, so a one-shot leaves the tree by
/// itself; a player left alive holds the frame it stopped on, as scsynth's
/// does. With `loop`, the reader never finishes and the action never fires.
///
/// It reads cubically, scsynth's interpolation for `PlayBuf`: at a rate of
/// exactly 1 that is every frame verbatim, and at any other rate it is the
/// four-point curve through the frames around the position.
///
/// The three arrive **after** the original four rather than in scsynth's order
/// (`rate, trigger, startPos, loop`): inputs are positional, so putting
/// `start_pos` before `loop` would have re-read every existing `loop` argument
/// as a cue frame -- a change no arity check can catch, since the count is right
/// either way.
pub struct PlayBuf {
    phase: f64,
    started: bool,
    finished: bool,
    prev_trig: f32,
    done_action: DoneAction,
}

impl PlayBuf {
    pub fn new() -> Self {
        Self {
            phase: 0.0,
            started: false,
            finished: false,
            prev_trig: 0.0,
            done_action: DoneAction::None,
        }
    }
}

impl Default for PlayBuf {
    fn default() -> Self {
        Self::new()
    }
}

impl UGen for PlayBuf {
    fn reset(&mut self) {
        *self = Self::new();
    }

    fn process(&mut self, ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
        let index = inputs[0][0].max(0.0) as usize;
        let channel = inputs[1][0].max(0.0) as usize;
        let looping = inputs[3][0] != 0.0;
        // Read like `EnvGen`'s: block-scalar, so a def can pick the action from
        // a control and a client can change it before the pass ends.
        self.done_action = DoneAction::from_i32(at(inputs[6], 0) as i32);
        if !self.started {
            self.phase = at(inputs[5], 0) as f64;
            self.started = true;
        }
        let Some(buf) = ctx.buffer(index) else {
            output.fill(0.0);
            return;
        };
        let frames = buf.frames();
        if frames == 0 {
            output.fill(0.0);
            return;
        }
        // scsynth's `sc_loop`: a looping position wraps over the whole
        // buffer, and a one-shot stops on its last frame (or its first,
        // going backwards) and holds there.
        let hi = if looping { frames } else { frames - 1 } as f64;
        let mut reader = Reader::new(buf);
        for (i, s) in output.iter_mut().enumerate() {
            // The trigger is read whatever else is happening: re-cueing a
            // finished player is how one is played again.
            let t = at(inputs[4], i);
            if t > 0.0 && self.prev_trig <= 0.0 {
                self.phase = at(inputs[5], 0) as f64;
                self.finished = false;
            }
            self.prev_trig = t;
            if self.phase >= hi {
                if looping {
                    self.phase -= hi;
                    if self.phase >= hi {
                        self.phase -= hi * (self.phase / hi).floor();
                    }
                } else {
                    self.finished = true;
                    self.phase = hi;
                }
            } else if self.phase < 0.0 {
                if looping {
                    self.phase += hi;
                    if self.phase < 0.0 {
                        self.phase -= hi * (self.phase / hi).floor();
                    }
                } else {
                    self.finished = true;
                    self.phase = 0.0;
                }
            }
            *s = reader.read_with(self.phase, channel, looping, 4);
            self.phase += at(inputs[2], i) as f64;
        }
    }

    fn done(&self) -> DoneAction {
        if self.finished {
            self.done_action
        } else {
            DoneAction::None
        }
    }
}

/// Buffer reader driven by a phase signal in frames. Inputs: 0 buffer
/// index, 1 channel, 2 phase, 3 loop flag (wrap vs clamp out-of-range
/// phases), 4 interpolation (1 none, 2 linear, 4 cubic -- scsynth's values
/// and its default of 2). Stateless; drive it with any signal for
/// scrubbing/wavetables.
pub struct BufRd;

impl UGen for BufRd {
    fn reset(&mut self) {}

    fn process(&mut self, ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
        let index = inputs[0][0].max(0.0) as usize;
        let channel = inputs[1][0].max(0.0) as usize;
        let looping = inputs[3][0] != 0.0;
        let Some(buf) = ctx.buffer(index) else {
            output.fill(0.0);
            return;
        };
        let frames = buf.frames() as f64;
        if frames == 0.0 {
            output.fill(0.0);
            return;
        }
        let interpolation = inputs.get(4).map_or(2, |x| at(x, 0) as i32);
        let mut reader = Reader::new(buf);
        for (i, s) in output.iter_mut().enumerate() {
            let raw = at(inputs[2], i) as f64;
            let pos = if looping {
                raw.rem_euclid(frames)
            } else {
                raw.clamp(0.0, frames - 1.0)
            };
            *s = reader.read_with(pos, channel, looping, interpolation);
        }
    }
}

/// A buffer reader that **follows the transport** and keeps every frame:
/// `BufRd` at `(position - offset) * rate + start`, all of it worked out here
/// in `f64`. Inputs: 0 buffer index, 1 channel, 2 `offset` (where frame
/// `start` is on the transport's axis, as `TransportPos` takes it), 3 `rate`
/// (frames of the buffer per frame of the transport: `BufRateScale` for a
/// buffer at another rate, times a playrate), 4 `start` (the buffer frame
/// read at `offset`), 5 loop flag.
///
/// **Why it is one UGen and not `TransportPos` into `BufRd`.** A signal is
/// `f32`, which counts single frames only up to 2^24 -- about 5.8 minutes at
/// 48 kHz -- and in steps of 2, then 4, then 8 after that. A phase handed from
/// one UGen to the next is such a signal, so a reader past that point reads
/// the same frame twice and skips the next: the sound distorts more the
/// further it plays. `TransportPos`'s `offset` keeps a clip's own phase small,
/// but a take longer than that, or a window that starts deep into one, has a
/// buffer index past 2^24 however it is subtracted. Here the position stays a
/// `u64` and the phase an `f64` until the frame is read, so nothing that
/// varies per sample is ever rounded to `f32`. The three operands are still
/// signals: they are constant across a reader's life, so their rounding moves
/// where it reads by a fixed amount, which plays every frame, rather than
/// rounding the ramp, which repeats and drops frames.
///
/// Like `TransportPos` it ramps one frame per sample while the transport
/// rolls and holds while it is stopped.
pub struct TransportBufRd;

impl UGen for TransportBufRd {
    fn reset(&mut self) {}

    fn process(&mut self, ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
        let index = inputs[0][0].max(0.0) as usize;
        let channel = inputs[1][0].max(0.0) as usize;
        let looping = inputs[5][0] != 0.0;
        let Some(buf) = ctx.buffer(index) else {
            output.fill(0.0);
            return;
        };
        let frames = buf.frames() as f64;
        if frames == 0.0 {
            output.fill(0.0);
            return;
        }
        let base = ctx.transport.position as f64;
        let step = if ctx.sample_rate > 0.0 {
            (ctx.full_sample_rate / ctx.sample_rate) as f64
        } else {
            1.0
        };
        let rolling = ctx.transport.rolling;
        let mut reader = Reader::new(buf);
        for (i, s) in output.iter_mut().enumerate() {
            let played = if rolling { i as f64 * step } else { 0.0 };
            let since = base + played - at(inputs[2], i) as f64;
            let raw = since * at(inputs[3], i) as f64 + at(inputs[4], i) as f64;
            let pos = if looping {
                raw.rem_euclid(frames)
            } else {
                raw.clamp(0.0, frames - 1.0)
            };
            *s = reader.read(pos, channel, looping);
        }
        ctx.transport.dimmed(output, step as f32);
    }
}

/// Writes a signal into a buffer at a **phase** in frames -- the write-side twin
/// of [`BufRd`], and stateless in the same way. Inputs: 0 buffer index, 1
/// channel, 2 phase, 3 loop flag (wrap vs clamp out-of-range phases), 4 the
/// signal.
///
/// The destination comes first and the signal last, which is the order every
/// writer in this catalog uses (`Out`, `ReplaceOut`, `OutCtl`). Like `OutCtl`
/// it **passes the signal through** as its output, so a chain can go on using
/// what it just recorded without a second wire.
///
/// No interpolation: a write lands on the frame the phase names, truncated.
/// Spreading one sample over two frames -- what interpolating on write would
/// mean -- writes a value that was never in the signal, and the two neighbours
/// of consecutive writes would fight over the same cells.
pub struct BufWr;

impl UGen for BufWr {
    fn reset(&mut self) {}

    fn process(&mut self, ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
        let index = inputs[0][0].max(0.0) as usize;
        let channel = inputs[1][0].max(0.0) as usize;
        let looping = inputs[3][0] != 0.0;
        let Some(buf) = ctx.buffer(index) else {
            // Nowhere to write, but the signal still passes: a missing buffer
            // silences the recording, not the chain.
            for (i, s) in output.iter_mut().enumerate() {
                *s = at(inputs[4], i);
            }
            return;
        };
        let frames = buf.frames() as f64;
        // The furthest frame this block reached, published once at the end
        // rather than per sample: a peer drawing the samples wants to know
        // how far it goes, and asking that question 64 times a block would
        // answer it no better.
        let mut reached = 0usize;
        for (i, s) in output.iter_mut().enumerate() {
            let x = at(inputs[4], i);
            let raw = at(inputs[2], i) as f64;
            let pos = if looping {
                raw.rem_euclid(frames.max(1.0))
            } else {
                raw
            };
            if pos >= 0.0 && pos < frames {
                let frame = pos as usize;
                buf.set_sample(frame, channel, x);
                reached = reached.max(frame + 1);
            }
            *s = x;
        }
        if reached > 0 {
            buf.raise_frontier(reached);
        }
    }
}

/// Records a signal into a buffer, advancing one frame per sample -- the
/// self-advancing writer, as [`PlayBuf`] is the self-advancing reader.
///
/// Inputs: 0 buffer index, 1 channel, 2 the signal, 3 `offset` (the frame a
/// start or a re-trigger cues to), 4 `rec_level`, 5 `pre_level`, 6 `run`, 7
/// loop flag, 8 `trigger`, 9 `done_action`.
///
/// **`rec_level` and `pre_level` are what make it a looper rather than a tape
/// head**: each frame becomes `in*rec_level + old*pre_level`, so `(1, 0)`
/// overwrites, `(1, 1)` overdubs onto what is there, and `(1, 0.5)` overdubs
/// with the older layers fading -- scsynth's own convention, and the reason
/// they are inputs rather than a mode.
///
/// `run` at zero holds the position and writes nothing, so a recording can be
/// gated without losing its place. A rising `trigger` re-cues to `offset`.
/// Without `loop`, reaching the end stops the recording and fires the done
/// action; with it, the position wraps and recording never ends.
///
/// The output is the input, passed through, for the reason [`BufWr`]'s is.
pub struct RecordBuf {
    /// Next frame to write. `usize` rather than a phase: a recorder advances
    /// exactly one frame per sample, and there is no fractional position for
    /// it to be at.
    pos: usize,
    started: bool,
    finished: bool,
    prev_trig: f32,
    done_action: DoneAction,
}

impl RecordBuf {
    pub fn new() -> Self {
        Self {
            pos: 0,
            started: false,
            finished: false,
            prev_trig: 0.0,
            done_action: DoneAction::None,
        }
    }
}

impl Default for RecordBuf {
    fn default() -> Self {
        Self::new()
    }
}

impl UGen for RecordBuf {
    fn reset(&mut self) {
        *self = Self::new();
    }

    fn process(&mut self, ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
        let index = inputs[0][0].max(0.0) as usize;
        let channel = inputs[1][0].max(0.0) as usize;
        let looping = inputs[7][0] != 0.0;
        let offset = inputs[3][0].max(0.0) as usize;
        // Read like `EnvGen`'s: block-scalar, so a def can pick the action from
        // a control and a client can change it before the recording ends.
        self.done_action = DoneAction::from_i32(at(inputs[9], 0) as i32);
        if !self.started {
            self.pos = offset;
            self.started = true;
        }
        let Some(buf) = ctx.buffer(index) else {
            for (i, s) in output.iter_mut().enumerate() {
                *s = at(inputs[2], i);
            }
            return;
        };
        let frames = buf.frames();
        let mut wrote = false;
        for (i, s) in output.iter_mut().enumerate() {
            let x = at(inputs[2], i);
            *s = x;
            // The trigger is read whatever else is happening: re-cueing a
            // finished or paused recorder is how one is restarted.
            let t = at(inputs[8], i);
            if t > 0.0 && self.prev_trig <= 0.0 {
                self.pos = offset;
                self.finished = false;
            }
            self.prev_trig = t;
            if self.finished || at(inputs[6], i) <= 0.0 || frames == 0 {
                continue;
            }
            if self.pos >= frames {
                if looping {
                    self.pos %= frames;
                } else {
                    self.finished = true;
                    continue;
                }
            }
            let old = buf.sample(self.pos, channel);
            buf.set_sample(
                self.pos,
                channel,
                x * at(inputs[4], i) + old * at(inputs[5], i),
            );
            self.pos += 1;
            wrote = true;
        }
        // How far the samples now goes, once per block. A looping recorder
        // that wrapped does not pull it back: the frontier only rises, so what
        // it says is how much of the buffer has ever been recorded.
        if wrote {
            buf.raise_frontier(self.pos);
        }
    }

    fn done(&self) -> DoneAction {
        if self.finished {
            self.done_action
        } else {
            DoneAction::None
        }
    }
}

/// What a [`BufInfo`] UGen reports about the buffer named by its single input
/// (the buffer index). All are block-constant (control-rate-like), mirroring
/// scsynth's `BufSampleRate`, `BufRateScale`, `BufFrames`, `BufChannels` and
/// `BufDur`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufInfoKind {
    /// The file's own sample rate, in Hz.
    SampleRate,
    /// `file_sr / server_sr`: multiply `PlayBuf`'s rate by this so a file at a
    /// different sample rate plays back at its true pitch (the server never
    /// resamples on its own -- see the module docs and `docs/schemas.md`).
    RateScale,
    /// Frame count.
    Frames,
    /// Channel count.
    Channels,
    /// Duration in seconds (`frames / file_sr`).
    Duration,
    /// Sample count, every channel's: frames times channels.
    Samples,
}

/// Reports a static property of a buffer (see [`BufInfoKind`]). Input 0 is the
/// buffer index; the output is constant over the block. An empty/missing slot
/// reports `0`.
pub struct BufInfo(pub BufInfoKind);

impl UGen for BufInfo {
    fn reset(&mut self) {}

    fn process(&mut self, ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
        let index = inputs[0][0].max(0.0) as usize;
        let value = match ctx.buffer(index) {
            Some(buf) => {
                let file_sr = buf.sample_rate() as f32;
                match self.0 {
                    BufInfoKind::SampleRate => file_sr,
                    // The engine's rate as a *fact*, not as a time base: this
                    // ratio corrects a file's pitch against the hardware rate,
                    // so it divides by `full_sample_rate` and reads the same at
                    // either rate. Dividing by the instance's own rate would
                    // make a control-rate `BufRateScale` report the block size
                    // (`sr / (sr / 64)`), which silently ruins a `PlayBuf`.
                    BufInfoKind::RateScale => {
                        if ctx.full_sample_rate > 0.0 {
                            file_sr / ctx.full_sample_rate
                        } else {
                            0.0
                        }
                    }
                    BufInfoKind::Frames => buf.frames() as f32,
                    BufInfoKind::Channels => buf.channels() as f32,
                    BufInfoKind::Samples => (buf.frames() * buf.channels()) as f32,
                    BufInfoKind::Duration => {
                        if file_sr > 0.0 {
                            buf.frames() as f32 / file_sr
                        } else {
                            0.0
                        }
                    }
                }
            }
            None => 0.0,
        };
        output.fill(value);
    }
}

/// `ScopeOut(bufnum, signals...)`: writes the signals round the buffer, one
/// a channel and a frame a sample, wrapping at its end, so a client reading
/// it sees the latest frames. Its output is silence.
///
/// scsynth's waits for its GUI scope to read each full buffer before
/// writing the next; a buffer here is readable at any moment, and a reader
/// takes what is there. It also reads as many signals as the buffer has
/// channels, past its inputs; here each signal fills its channel and a
/// channel with no signal is left as it is.
#[derive(Default)]
pub struct ScopeOut {
    frame: usize,
    written: usize,
}

impl UGen for ScopeOut {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn process(&mut self, ctx: &mut ProcessCtx, inputs: &[&[f32]], output: &mut [f32]) {
        output.fill(0.0);
        let Some(buf) = ctx.buffer(inputs[0][0].max(0.0) as usize) else {
            self.frame = 0;
            return;
        };
        let frames = buf.frames();
        if frames == 0 {
            return;
        }
        let signals = &inputs[1..];
        let channels = signals.len().min(buf.channels());
        let mut frame = self.frame % frames;
        for i in 0..output.len() {
            for (c, sig) in signals[..channels].iter().enumerate() {
                buf.set_sample(frame, c, at(sig, i));
            }
            frame += 1;
            if frame == frames {
                frame = 0;
            }
        }
        self.frame = frame;
        self.written = (self.written + output.len()).min(frames);
        buf.raise_frontier(self.written);
    }
}
