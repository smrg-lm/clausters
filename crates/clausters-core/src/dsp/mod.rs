//! **Signal processing** the audio thread and the analyses share.
//!
//! - [`biquad`] -- the two-pole sections every two-pole filter realizes, and
//!   what each does to a frequency.
//! - [`fft`] -- the real FFT, both directions, zero-allocation over `microfft`.
//! - [`window`] -- the smoothing windows (Hann, Welch, ...) the FFT chain
//!   applies.
//! - [`resample`] -- sample-rate conversion.
//! - [`stretch`] -- a region's length and pitch apart: the real-time and
//!   offline tiers of time-scale modification and pitch shifting.
//! - [`spectral`] -- a region of a spectrum made quieter, louder, taken away
//!   or filled from what surrounds it.
//! - [`denormals`] -- the processing threads' floating-point policy (flush to
//!   zero, and the bracket that restores it).
//! - [`channel_matrix`] -- how channels of one width become channels of
//!   another: a gain per input in each output.

pub mod biquad;
pub mod channel_matrix;
pub mod denormals;
pub mod fft;
pub mod resample;
pub mod spectral;
pub mod stretch;
pub mod window;
