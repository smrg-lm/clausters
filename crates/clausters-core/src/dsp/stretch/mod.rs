//! **Changing how long a sound lasts without changing its pitch, and its
//! pitch without changing how long it lasts**: time-scale modification,
//! pitch shifting and the resampling under both.
//!
//! A region of a multitrack reads its source at a speed. Read the way a tape
//! is, the speed is the pitch: twice as fast is an octave up and half as
//! long. A region that keeps its pitch, or is transposed, separates the two,
//! and the field has two families of algorithms for that, with a third
//! problem under both (reading a signal at a ratio). This page is the survey
//! they were chosen from, then what is implemented and why.
//!
//! # The problem
//!
//! A time-scale modification by a factor `alpha` makes a signal `alpha` times
//! as long while every frequency in it stays where it was; a pitch shift by
//! `q` moves every frequency by `q` while the length stays. Each is the other
//! followed by a resampling: stretch by `q`, then read the result `q` times
//! as fast, and the length is back while the pitch moved by `q`. So one
//! time-scale algorithm and one resampler give both, and a region that reads
//! its source at a speed `s` and a pitch `q` stretches by `q / s` and reads at
//! `q` (Laroche and Dolson (1999) describe the other way round, the shift done
//! inside the spectrum, which is the same trade-off at a higher cost).
//!
//! What is hard is that a signal has no "frequency now" to keep: it is a sum
//! of partials whose phases relate to one another, and of events (onsets)
//! that are short in time and broad in frequency. Every method keeps some of
//! that structure and loses the rest; the artifacts are named by what they
//! lose: **phasiness** (the partials' phases no longer agree across bins, a
//! distant, reverberant colour), **transient smearing** (an onset spread
//! over a window), **doubling and skipping** (a time-domain method repeating
//! or dropping a short event) and **chipmunk formants** (a voice shifted up
//! sounding like a smaller one, because its spectral envelope moved with its
//! partials).
//!
//! # The survey
//!
//! Each method is read for four things: **quality** (which artifacts, on
//! which material), **cost** (operations per output second), **latency**
//! (how much of the future it reads before it can answer) and whether a
//! reader can **locate anywhere** (start at any instant and produce what it
//! would have produced arriving there from the start), which is what a
//! multitrack's reader needs, since a transport jumps and every channel of a
//! track is read on its own.
//!
//! ## Time domain: overlap-add with similarity
//!
//! Cut the signal into overlapping windowed **grains**, and lay them down at
//! another spacing than they were taken at. Laid down blindly (OLA) the
//! grains interfere where they overlap and every periodic sound
//! beats. **SOLA** (Roucos and Wilgus, 1985) slides each grain, within a
//! tolerance, to where it best correlates with what is already laid down;
//! **WSOLA** (Verhelst and Roelands, 1993) turns that around: it slides where
//! the next grain is *taken from*, to resemble the natural continuation of
//! the grain before it in the input, which keeps the output's grid regular
//! and makes the search one correlation per grain. **PSOLA**
//! (Moulines and Charpentier, 1990) places grains a pitch period apart, which
//! gives excellent speech and shifts pitch while keeping formants -- for a
//! signal with one pitch, which a mixture is not.
//!
//! - *Quality*: very good on speech and on one voice; on dense mixtures the
//!   grain boundaries are heard as roughness, and a transient inside a grain
//!   is repeated (stretching) or dropped (compressing). Grofit and Lavner
//!   (2008) and Driedger, Muller and Ewert (2014) reduce the last by treating
//!   transients apart.
//! - *Cost*: one correlation per grain, `O(tolerance * grain)`, a few
//!   million multiply-adds per second with a decimated search; no FFT.
//! - *Latency*: one grain plus the tolerance, some tens of milliseconds.
//! - *Locating*: the slide of each grain depends on the one before, a chain
//!   with no end; but it **forgets**: two chains started a few grains apart
//!   agree after a few grains, since each slide answers to the waveform.
//!   A chain restarted at fixed points, a few grains before each, is
//!   deterministic from any instant.
//!
//! ## Frequency domain: the phase vocoder
//!
//! The **phase vocoder** (Flanagan and Golden, 1966; in its FFT form
//! Portnoff, 1976; Dolson, 1986, is the tutorial) analyses overlapping
//! windows with a short-time Fourier transform, measures each bin's
//! instantaneous frequency from the advance of its phase between two
//! windows, and resynthesizes at another hop with each bin's phase advanced
//! by that frequency over the new hop. Every partial keeps its frequency; the
//! classic artifact is phasiness, because each bin's phase is integrated on
//! its own and the bins of one partial drift apart.
//!
//! - **Phase locking** keeps the bins of a partial together. *Loose* locking
//!   (Puckette, 1995) and **identity phase locking** (Laroche and Dolson,
//!   1999) find the spectral peaks, advance only their phases, and give the
//!   bins around each peak the phase relation they had in the analysis. It
//!   is the method most implementations rest on.
//! - **Phase reconstruction.** Phase-gradient heap integration (**PGHI**,
//!   Prusa, Balazs and Sondergaard, 2017) rebuilds a coherent phase from the
//!   gradient of the phase over time *and* frequency, integrating it across
//!   the time-frequency plane in the order of the magnitudes, the loudest
//!   bins first, so the phase of a partial and of an onset spreads from where
//!   they are strongest. Prusa and Holighaus (2017) ("Phase vocoder done
//!   right") applies it to time-scale modification: time integration where
//!   the previous window's bin is the louder neighbour, frequency integration
//!   where a louder bin of the same window is. It removes the peak picking of
//!   phase locking and handles a partial that moves. Iterative
//!   reconstruction (Griffin and Lim, 1984) converges to a consistent STFT at
//!   tens of transforms per window; it is the reference and is too slow to
//!   be the method. Ottosen and Dorfler (2017) vary the resolution with
//!   frequency; Moinet and Dutoit (2011) (PVSOLA) resynchronize the vocoder's
//!   phases periodically by a time-domain alignment.
//! - **Transients.** A vocoder smears an onset over its window. **Phase
//!   reset** (Duxbury, Davies and Sandler, 2002) sets the synthesis phases to
//!   the analysis ones at a window where an onset is detected, which puts
//!   the onset's broadband structure back where it was; Robel (2003) detects
//!   and treats the transient bin by bin, so the stationary partials beside
//!   it are left alone; Nagel and Walther (2009) take the transients out,
//!   stretch what remains and put them back. Onset detection itself is the
//!   tutorial of Bello et al. (2005): a spectral flux, rectified, is the
//!   robust general detector.
//! - *Cost*: one forward and one inverse transform per channel per window, at
//!   a quarter of the window's hop, plus the integration; tens of millions
//!   of operations per second at a 4096-point window. Cheap offline, and
//!   real-time capable when scheduled.
//! - *Latency*: a window (85 ms at 4096 points and 48 kHz) at least; the
//!   integration of Prusa and Holighaus (2017) also looks one window ahead.
//! - *Locating*: every phase is the integral of all the windows before it,
//!   so locating means restarting the integral, which is a reset of every
//!   phase: heard as a small discontinuity of colour. A render that runs from
//!   the region's start never locates.
//!
//! Driedger and Muller (2016) compares the two families: the time-domain
//! methods keep a voice and a melody's waveform, the vocoder keeps a
//! mixture's partials; neither is best everywhere, and the hybrids that
//! separate harmonic from percussive parts (Driedger, Muller and Ewert, 2014)
//! give each part the method it suits.
//!
//! ## Formants
//!
//! A pitch shift by resampling moves the **spectral envelope** with the
//! partials. Keeping it means estimating the envelope and, for each window,
//! weighting the spectrum by the envelope at the frequency it will be moved
//! from over the one it is at, so that after the move it is back
//! (Laroche and Dolson, 1999; the DAFX book edited by Zolzer, 2011,
//! chapters 7 and 8). The envelope is a **cepstral** smoothing of the log
//! magnitude, and the **true envelope** (Robel and Rodet, 2005) iterates
//! that smoothing, each time raising the log spectrum to the envelope where
//! it fell below, so the envelope rests on the partials' peaks rather than
//! on the average between them.
//!
//! ## Resampling
//!
//! Reading a signal at a ratio is reconstructing it between its samples.
//! **Linear interpolation** is one multiply-add, and its error is the
//! images and the high-frequency loss of a triangle kernel; every real-time
//! reader of a buffer uses it, and so does a region's reader as a tape.
//! **Windowed sinc** interpolation (Smith and Gossett, 1984, and Smith's
//! resampling notes) evaluates a sinc kernel, windowed (Kaiser, 1974),
//! from a table oversampled between its zero crossings, with the cutoff
//! lowered to the output's Nyquist when the ratio decimates, so nothing
//! aliases. A **polyphase** filter (Crochiere and Rabiner, 1983) is the same
//! kernel for a fixed rational ratio, precomputed per phase; a region's
//! ratio is any real number, so the table form is the one used. Quality is
//! the window's: a Kaiser window of beta 8 over 16 zero crossings each side
//! keeps the images about 80 dB down.
//!
//! # What is implemented: one algorithm in two variants, and a simpler one
//!
//! A region is heard while it is edited, in real time, from wherever the
//! transport is, and is rendered offline, from its start, where cost does not
//! matter. Each use says which tier it reads with ([`Tier`]). The offline
//! tier reads with the phase vocoder's offline variant; the real-time tier
//! with the phase vocoder's real-time variant, or with WSOLA, a simpler
//! algorithm, when the multitrack asks for it ([`RealTimeStretch`]).
//!
//! - **The phase vocoder** ([`vocoder`]). Its phases are integrated over
//!   the time-frequency plane in the order of the magnitudes, as Prusa and
//!   Holighaus (2017) do, with one choice of its own stated there: the step
//!   from a bin to its neighbour in one window keeps the phase difference
//!   the analysis measured between them, which is identity phase locking's
//!   relation (Laroche and Dolson, 1999) applied by the heap rather than
//!   around picked peaks, and needs no constant of the window. Its channels
//!   share one phase integration, made per bin on the loudest channel, each
//!   channel keeping its own phase relative to that one, so the image is
//!   kept. An onset found by a rectified spectral flux resets the phases
//!   (Duxbury, Davies and Sandler, 2002). Formants are kept, when a region
//!   asks, by the true envelope (Robel and Rodet, 2005). The pitch is the
//!   result read at a ratio by the windowed-sinc reader
//!   ([`crate::dsp::resample::Sinc`]). It starts anywhere: a reader that
//!   locates starts it a few windows before the frame, from a phase reset,
//!   which is what an onset does.
//!
//!   Its two variants differ in two settings and in nothing else. The
//!   **offline variant** reads its result through a sinc of sixteen zero
//!   crossings each side and measures the formants' envelope on every
//!   window; the **real-time variant** through one of eight, and measures
//!   the envelope every fourth window. Measured against outputs synthesized
//!   at the target, the two are within a hair of each other, but their
//!   results are not the same: the real-time variant costs a little less,
//!   and half as much when it keeps formants.
//! - **WSOLA** ([`grains`]), another algorithm, simpler, for real time
//!   only: about half the vocoder's real-time cost and well below its
//!   quality (a chord or a glide roughened, an attack doubled), for a
//!   multitrack whose stretched regions are too many for the vocoder in
//!   real time. It locates exactly: each grain's slide is planned in blocks
//!   of [`grains::BLOCK`] grains, each block's chain started
//!   [`grains::WARM`] grains before its first from a grain taken where it
//!   belongs, so a block is a function of the source alone and the same
//!   frame is the same sample whether the transport arrived there or
//!   started there. Its channels stay together: the slides are planned once,
//!   on the channels' sum, and every channel reads its grains at the same
//!   places. A pitch is the grains read at the pitch's speed (linear
//!   interpolation, as every real-time reader reads), so formants move with
//!   the pitch.
//!
//! None of them reads a region that reads its source as a tape (its
//! pitch is its speed): that stays the linear reading every reader of a
//! buffer makes, so nothing that played before sounds different now.

pub mod grains;
pub mod vocoder;

/// **Which tier reads a region whose pitch is not its speed**: the
/// real-time tier a reader that follows a transport plays, or the offline
/// tier a render runs from the region's start.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// What is heard while a multitrack plays, and what a render that
    /// sounds as it was heard reads: the algorithm the multitrack chose
    /// for real time ([`RealTimeStretch`]).
    #[default]
    RealTime,
    /// The phase vocoder's offline variant ([`vocoder`]): a render's, at its
    /// best, knowingly not what was heard.
    Offline,
}

impl Tier {
    /// Its name, as a render's form says it.
    pub fn name(self) -> &'static str {
        match self {
            Tier::RealTime => "real time",
            Tier::Offline => "offline",
        }
    }
}

/// **Which algorithm the real-time tier reads with**: a multitrack's
/// choice, the phase vocoder's real-time variant unless it asks for WSOLA.
///
/// The phase vocoder is one algorithm in two variants: the real-time one
/// reads its result through a shorter sinc and measures the formants'
/// envelope every fourth window, which costs about half and measures
/// within a hair of the offline one, but is not the same result. WSOLA is
/// another algorithm, simpler, for real time only: about half the real-time
/// variant's cost again, and well below it in quality.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum RealTimeStretch {
    /// The phase vocoder's real-time variant ([`vocoder`]).
    #[default]
    Vocoder,
    /// WSOLA ([`grains`]), the simpler algorithm.
    Wsola,
}

impl RealTimeStretch {
    /// Its name as a file and a client write it.
    pub fn name(self) -> &'static str {
        match self {
            RealTimeStretch::Vocoder => "vocoder",
            RealTimeStretch::Wsola => "wsola",
        }
    }
}

/// **The algorithm and the variant that read a region in `tier`**, when the
/// multitrack reads real time with `real_time`: what a render says it
/// read with.
pub fn reading(tier: Tier, real_time: RealTimeStretch) -> &'static str {
    match (tier, real_time) {
        (Tier::Offline, _) => "the phase vocoder, offline variant",
        (Tier::RealTime, RealTimeStretch::Vocoder) => "the phase vocoder, real-time variant",
        (Tier::RealTime, RealTimeStretch::Wsola) => "WSOLA",
    }
}

/// **How a region reads its content when its pitch is not its speed.**
///
/// The region's speed is its reader's `step` (frames of the source per frame
/// of the track); this is the rest: the speed the content is heard at, and
/// whether its formants stay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    /// **Frames of the source a frame of the track reads inside the
    /// content**: the speed the ear hears, as a tape would play it. Equal to
    /// the step's magnitude for a region read as a tape; the source's rate
    /// over the track's for a region kept at its pitch.
    pub pitch: f64,
    /// Whether the spectral envelope stays where it is when the pitch moves.
    /// The phase vocoder keeps it; WSOLA moves it with the pitch.
    pub formants: bool,
    /// The algorithm the real-time tier reads with.
    pub real_time: RealTimeStretch,
    /// The rate the track is read at, in frames a second: what the grains'
    /// and the windows' lengths are measured against.
    pub rate: f64,
}

/// A rate the sizes are measured against when none is known.
pub(crate) const RATE: f64 = 48_000.0;

impl Stretch {
    /// The rate, or [`RATE`] when it is none.
    pub(crate) fn rate(&self) -> f64 {
        if self.rate > 0.0 { self.rate } else { RATE }
    }
}
