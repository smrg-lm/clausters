//! **Signal processing** the audio thread and the analyses share.
//!
//! - [`fft`] -- the real FFT, both directions, zero-allocation over `microfft`.
//! - [`window`] -- the smoothing windows (Hann, Welch, ...) the FFT chain
//!   applies.
//! - [`resample`] -- sample-rate conversion.
//! - [`denormals`] -- the processing threads' floating-point policy (flush to
//!   zero, and the bracket that restores it).
//! - [`channel_matrix`] -- how channels of one width become channels of
//!   another: a gain per input in each output.

pub mod channel_matrix;
pub mod denormals;
pub mod fft;
pub mod resample;
pub mod window;
