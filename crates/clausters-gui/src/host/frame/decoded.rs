//! **What the bytes of a file an element named become**: the samples, the
//! pyramid or the analyses it asked for ([`Bulk`]), the same natively, where
//! the file is on the disk, and in a page, where it is in the storage or
//! fetched.

use std::sync::Arc;

use super::{deinterleave, stft_channels};
use crate::host::diag;
use crate::host::widget::element::{Bulk, Loaded};
use crate::peaks::MultiPyramid;
use crate::spectrogram::Stft;
use crate::waveform::WaveformData;

/// **`bytes`, the file at `from`, as `request` asks**, or why not. What it
/// takes is asked for before it is made: the samples, a copy a channel each
/// and what is measured of them.
pub(crate) fn decoded(from: &str, bytes: &[u8], request: Bulk) -> Result<Loaded, String> {
    let len = bytes.len() as u64;
    let more = match &request {
        Bulk::PeakCache(_) | Bulk::StftCache(_) | Bulk::Samples { .. } => len,
        Bulk::Stft {
            window_size, hop, ..
        } => len * 2 + len / (*hop).max(1) as u64 * (*window_size as u64 / 2 + 1),
        _ => len * 2,
    };
    clausters_core::platform::memory::room_for(more).map_err(|why| format!("{from}: {why}"))?;
    Ok(match request {
        Bulk::PeakCache(_) => {
            let Some(multi) = MultiPyramid::from_bytes(bytes) else {
                return Err(format!("{from}: malformed peak pyramid"));
            };
            diag::info!(
                "waveform: read peak cache {from} ({} samples x {} channel(s), no raw data)",
                multi.frames(),
                multi.num_channels()
            );
            Loaded::Peaks(Arc::new(WaveformData::with_multi_pyramid(multi)))
        }
        Bulk::Peaks {
            channels,
            base_bucket,
            ..
        } => {
            let flat = decode_f32(bytes)?;
            diag::info!(
                "waveform: read {} samples x {channels} channel(s) from {from}",
                flat.len() / channels.max(1)
            );
            Loaded::Peaks(Arc::new(WaveformData::from_interleaved(
                &flat,
                channels,
                base_bucket,
            )))
        }
        Bulk::StftCache(_) => {
            let Some(stft) = Stft::from_bytes(bytes) else {
                return Err(format!("{from}: malformed STFT cache"));
            };
            diag::info!(
                "spectrogram: read STFT cache {from} ({} frames x {} bins)",
                stft.n_frames(),
                stft.n_bins()
            );
            Loaded::Stfts(vec![stft])
        }
        Bulk::Stft {
            channels,
            window_size,
            hop,
            wintype,
            sample_rate,
            ..
        } => {
            let flat = decode_f32(bytes)?;
            let stfts = stft_channels(
                deinterleave(&flat, channels),
                (window_size, hop, wintype),
                sample_rate,
            );
            diag::info!(
                "spectrogram: read {} samples x {channels} channel(s) from {from}",
                flat.len() / channels.max(1)
            );
            Loaded::Stfts(stfts)
        }
        Bulk::Samples { channels, .. } => {
            let mut flat = decode_f32(bytes)?;
            let channels = channels.max(1);
            flat.truncate(flat.len() / channels * channels);
            diag::info!(
                "plot: read {} samples x {channels} channel(s) from {from}",
                flat.len() / channels
            );
            Loaded::Samples(flat.into())
        }
        // a buffer names no file and never comes here, whether its
        // samples are wanted or only its shape
        Bulk::Buffer(_) | Bulk::Recording { .. } | Bulk::Long(_) => {
            return Err(format!("{from}: no file"));
        }
    })
}

/// Decodes raw little-endian `f32` bytes flat (interleaved as sent) -- the
/// multichannel views de-interleave downstream.
fn decode_f32(bytes: &[u8]) -> Result<Vec<f32>, String> {
    let mut flat = clausters_core::platform::memory::vec_for::<f32>(bytes.len() / 4)?;
    flat.extend(clausters_core::wire::osc::blob_samples(bytes));
    Ok(flat)
}
