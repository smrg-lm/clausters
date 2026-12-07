//! **What a signal measures**, as every view and meter reads it.
//!
//! - [`peaks`] -- the min/max peak pyramid of a navigable waveform, with its
//!   memory-mappable cache.
//! - [`stft`] -- the short-time transform of a take, with its cache.
//! - [`spectra`] -- a file's spectral summary, folded from its levels.
//! - [`spectrum`] -- the per-frame magnitude curve in decibels a spectrum
//!   display reads.
//! - [`envelope`] -- the envelope of a span of a file read off its peaks:
//!   its peak, where it is silent and where something starts.
//! - [`loudness`] -- BS.1770 loudness and EBU R 128's readings over it.
//! - [`statistics`] -- a signal's statistics: each channel's lowest and
//!   highest sample, peak, true peak, DC offset and RMS, and its loudness.
//! - [`measure`] -- the stereo-field measurements (correlation, the
//!   goniometer's projection).
//! - [`scale`] -- the perceptual frequency scales: hertz <-> mel and hertz <->
//!   bark.

pub mod envelope;
pub mod loudness;
pub mod measure;
pub mod peaks;
pub mod scale;
pub mod spectra;
pub mod spectrum;
pub mod statistics;
pub mod stft;
