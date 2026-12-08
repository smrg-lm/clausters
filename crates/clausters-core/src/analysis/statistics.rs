//! **The statistics of a signal**, as an audio editor's Statistics command
//! reports them: per channel the lowest and the highest sample, the peak,
//! the true peak, the DC offset and the average RMS, and for the whole the
//! loudness EBU R 128 reads -- integrated, its range, and the largest
//! momentary and short-term readings.
//!
//! It is a fold ([`Statistics`]): the samples go in a block at a time, in
//! any blocks, and the report ([`Report`]) is the same as for the whole
//! signal at once. What an application asks of a file is the fold over its
//! blocks ([`file()`]); a render folds what it writes as it writes it. Every
//! number is linear or in the unit its standard names (LUFS, LU), and a
//! reader says it in decibels.
//!
//! **The average RMS is AES17's**: the RMS of the channel over the whole
//! signal, which [`db_aes17`] reads with the standard's 3.01 dB so that a
//! full-scale sine reads 0 dB, as its peak does.

use std::sync::atomic::AtomicBool;

use serde_json::{Value, json};

use crate::analysis::loudness::{Loudness, LoudnessMeter};
use crate::dsp::resample::TruePeakMeter;

/// **What one channel measures.**
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    /// The lowest sample, linear: negative for a signal that goes below
    /// zero.
    pub min: f32,
    /// The highest sample, linear.
    pub max: f32,
    /// The largest magnitude of a sample, linear.
    pub peak: f32,
    /// The largest magnitude of the signal between the samples too,
    /// reconstructed as BS.1770 says, linear.
    pub true_peak: f32,
    /// The mean of the samples, linear: what the signal stands off zero by.
    pub dc_offset: f64,
    /// The root of the mean square of the samples, linear.
    pub rms: f64,
}

/// **What a whole signal measures**: each channel's readings, and its
/// loudness when the signal is long enough to have one.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// The frames measured.
    pub frames: u64,
    /// The rate they were at.
    pub rate: f64,
    /// One reading per channel, in their order.
    pub channels: Vec<Channel>,
    /// The loudness of all the channels together; `None` for no frames.
    pub loudness: Option<Loudness>,
}

/// One channel's running sums.
#[derive(Clone)]
struct Running {
    min: f32,
    max: f32,
    sum: f64,
    squares: f64,
    true_peak: TruePeakMeter,
}

/// **A signal's statistics, folded so far.**
#[derive(Clone)]
pub struct Statistics {
    rate: f64,
    frames: u64,
    channels: Vec<Running>,
    loudness: Option<LoudnessMeter>,
}

impl Statistics {
    /// A fold of a signal of `channels` channels at `rate`, nothing pushed
    /// yet. A rate under 10 Hz reads no loudness.
    pub fn new(channels: usize, rate: f64) -> Self {
        let channels = channels.max(1);
        let running = Running {
            min: f32::INFINITY,
            max: f32::NEG_INFINITY,
            sum: 0.0,
            squares: 0.0,
            true_peak: TruePeakMeter::new(),
        };
        Self {
            rate,
            frames: 0,
            channels: vec![running; channels],
            loudness: ((rate * 0.1).round() >= 1.0).then(|| LoudnessMeter::new(channels, rate)),
        }
    }

    /// Frames pushed so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// **Folds `interleaved` frames in**; a trailing partial frame is not
    /// one.
    pub fn push(&mut self, interleaved: &[f32]) {
        let width = self.channels.len();
        let whole = interleaved.len() / width * width;
        let interleaved = &interleaved[..whole];
        for frame in interleaved.chunks_exact(width) {
            for (running, &x) in self.channels.iter_mut().zip(frame) {
                running.min = running.min.min(x);
                running.max = running.max.max(x);
                running.sum += f64::from(x);
                running.squares += f64::from(x) * f64::from(x);
                running.true_peak.feed(x);
            }
        }
        if let Some(loudness) = self.loudness.as_mut() {
            loudness.feed(interleaved);
        }
        self.frames += (whole / width) as u64;
    }

    /// **The report of everything pushed.**
    pub fn finish(mut self) -> Report {
        let frames = self.frames;
        let n = frames.max(1) as f64;
        let channels = self
            .channels
            .iter_mut()
            .map(|running| {
                running.true_peak.flush();
                let (min, max) = if frames == 0 {
                    (0.0, 0.0)
                } else {
                    (running.min, running.max)
                };
                Channel {
                    min,
                    max,
                    peak: min.abs().max(max.abs()),
                    true_peak: running.true_peak.peak(),
                    dc_offset: running.sum / n,
                    rms: (running.squares / n).sqrt(),
                }
            })
            .collect();
        Report {
            frames,
            rate: self.rate,
            channels,
            loudness: self
                .loudness
                .filter(|_| frames > 0)
                .map(|meter| meter.summary()),
        }
    }
}

/// **A linear amplitude in dBFS**: `f64::NEG_INFINITY` for silence.
pub fn db(amplitude: f64) -> f64 {
    20.0 * amplitude.abs().log10()
}

/// **A level in dB as a linear amplitude**: [`db`] undone.
pub fn amplitude(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// **An RMS in dB as AES17 reads it**: 3.01 dB over [`db`], so that a
/// full-scale sine, whose RMS is its peak over the root of two, reads 0 dB.
pub fn db_aes17(rms: f64) -> f64 {
    db(rms * core::f64::consts::SQRT_2)
}

/// A number the JSON carries, or `null` for one it cannot (silence's
/// minus infinity, a loudness under the gate).
fn carried(value: f64) -> Value {
    if value.is_finite() {
        json!(value)
    } else {
        Value::Null
    }
}

/// A number read back, `null` being minus infinity.
fn read_number(value: &Value) -> f64 {
    value.as_f64().unwrap_or(f64::NEG_INFINITY)
}

impl Report {
    /// **The report as JSON**: what a measure writes beside a file and an
    /// application reads back. A number that is not finite is `null`.
    pub fn to_json(&self) -> Value {
        let channels: Vec<Value> = self
            .channels
            .iter()
            .map(|c| {
                json!({
                    "min": carried(f64::from(c.min)),
                    "max": carried(f64::from(c.max)),
                    "peak": carried(f64::from(c.peak)),
                    "true_peak": carried(f64::from(c.true_peak)),
                    "dc_offset": carried(c.dc_offset),
                    "rms": carried(c.rms),
                })
            })
            .collect();
        let loudness = self.loudness.map(|l| {
            json!({
                "integrated": carried(l.integrated),
                "range": carried(l.range),
                "momentary_max": carried(l.momentary_max),
                "short_term_max": carried(l.short_term_max),
            })
        });
        json!({"frames": self.frames, "rate": self.rate, "channels": channels,
            "loudness": loudness})
    }

    /// **A report read back** from [`to_json`](Self::to_json)'s shape;
    /// `None` for JSON that is not one.
    pub fn from_json(value: &Value) -> Option<Report> {
        let channels = value["channels"]
            .as_array()?
            .iter()
            .map(|c| Channel {
                min: read_number(&c["min"]) as f32,
                max: read_number(&c["max"]) as f32,
                peak: read_number(&c["peak"]) as f32,
                true_peak: read_number(&c["true_peak"]) as f32,
                dc_offset: read_number(&c["dc_offset"]),
                rms: read_number(&c["rms"]),
            })
            .collect();
        let loudness = value["loudness"].as_object().map(|l| Loudness {
            integrated: read_number(&l["integrated"]),
            range: l["range"].as_f64().unwrap_or(0.0),
            momentary_max: read_number(&l["momentary_max"]),
            short_term_max: read_number(&l["short_term_max"]),
        });
        Some(Report {
            frames: value["frames"].as_u64()?,
            rate: value["rate"].as_f64()?,
            channels,
            loudness,
        })
    }

    /// **Writes the report to `to`**, as JSON.
    pub fn write(&self, to: &str) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(&self.to_json()).map_err(|e| e.to_string())?;
        crate::platform::files::write(to, &text).map_err(|e| format!("{to}: {e}"))
    }

    /// **A report read from `path`**, as [`write`](Self::write) left it.
    pub fn read(path: &str) -> Result<Report, String> {
        let bytes = crate::platform::files::read(path).map_err(|e| format!("{path}: {e}"))?;
        let value: Value = serde_json::from_slice(&bytes).map_err(|e| format!("{path}: {e}"))?;
        Report::from_json(&value).ok_or_else(|| format!("{path}: not a report of statistics"))
    }
}

/// **The statistics of the PCM file at `path`**, read in blocks while
/// `live` holds, `progress` told the frames done and the frames it comes
/// to, and written to `to` as JSON. Answers the report.
pub fn file(
    path: &str,
    to: &str,
    live: &AtomicBool,
    progress: impl FnMut(u64, u64),
) -> Result<Report, String> {
    let layout = crate::formats::pcm::Layout::open(path)?;
    let mut statistics = Statistics::new(layout.channels, layout.sample_rate);
    crate::formats::pcm::fold_blocks(path, live, progress, |block| statistics.push(block))?;
    let report = statistics.finish();
    report.write(to)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stereo signal at 48 kHz: a sine of amplitude `a` at 997 Hz on the
    /// left, the same at half and standing `dc` off zero on the right.
    fn signal(seconds: f64, a: f32, dc: f32) -> Vec<f32> {
        let rate = 48_000.0;
        let frames = (seconds * rate) as usize;
        (0..frames)
            .flat_map(|i| {
                let x = a * (2.0 * std::f64::consts::PI * 997.0 * i as f64 / rate).sin() as f32;
                [x, 0.5 * x + dc]
            })
            .collect()
    }

    /// **A sine of known level reads its level**: the peak and the true
    /// peak its amplitude, the RMS its amplitude over the root of two -- 0
    /// dB by AES17 for a full-scale one -- the DC offset what it stands
    /// off by, and the loudness a mono-weighted sine reads.
    #[test]
    fn a_sine_of_known_level_reads_its_level() {
        let samples = signal(4.0, 0.5, 0.1);
        let mut statistics = Statistics::new(2, 48_000.0);
        statistics.push(&samples);
        let report = statistics.finish();
        assert_eq!(report.frames, 4 * 48_000);
        let left = report.channels[0];
        assert!((left.max - 0.5).abs() < 1e-3, "{}", left.max);
        assert!((left.min + 0.5).abs() < 1e-3, "{}", left.min);
        assert!((left.peak - 0.5).abs() < 1e-3);
        assert!(left.true_peak >= left.peak && left.true_peak < 0.51);
        assert!(left.dc_offset.abs() < 1e-4, "{}", left.dc_offset);
        assert!((left.rms - 0.5 / 2f64.sqrt()).abs() < 1e-4, "{}", left.rms);
        assert!((db_aes17(left.rms) - db(0.5)).abs() < 0.01);
        let right = report.channels[1];
        assert!((right.dc_offset - 0.1).abs() < 1e-4, "{}", right.dc_offset);
        assert!((right.max - 0.35).abs() < 1e-3, "{}", right.max);
        assert!((right.min + 0.15).abs() < 1e-3, "{}", right.min);
        assert!((right.peak - 0.35).abs() < 1e-3);
        // the left's mean square is 0.125 and the right's 0.03125 (its DC
        // is weighted away), and near 1 kHz the K-weighting's gain is the
        // 0.691 dB the standard takes off: 10 log10(0.15625) = -8.06 LUFS
        let loudness = report.loudness.expect("a loudness");
        assert!(
            (loudness.integrated + 8.06).abs() < 0.05,
            "{}",
            loudness.integrated
        );
        assert!(loudness.momentary_max >= loudness.integrated - 0.5);
        assert!(loudness.range.abs() < 0.5, "a steady sine has no range");
    }

    /// **The blocks do not matter**: a signal pushed in any blocks reads
    /// what it reads pushed whole, and the report reads back from its JSON.
    #[test]
    fn the_blocks_do_not_matter_and_the_report_reads_back() {
        let samples = signal(1.5, 0.8, 0.0);
        let whole = {
            let mut s = Statistics::new(2, 48_000.0);
            s.push(&samples);
            s.finish()
        };
        for block in [1, 7, 1000, 48_001] {
            let mut s = Statistics::new(2, 48_000.0);
            for chunk in samples.chunks(block * 2) {
                s.push(chunk);
            }
            let report = s.finish();
            assert_eq!(report.frames, whole.frames);
            for (a, b) in report.channels.iter().zip(&whole.channels) {
                assert_eq!((a.min, a.max, a.true_peak), (b.min, b.max, b.true_peak));
                assert!((a.rms - b.rms).abs() < 1e-9);
            }
        }
        let back = Report::from_json(&whole.to_json()).unwrap();
        assert_eq!(back.frames, whole.frames);
        assert_eq!(back.channels[0].peak, whole.channels[0].peak);
        assert_eq!(
            back.loudness.map(|l| l.integrated.round()),
            whole.loudness.map(|l| l.integrated.round())
        );
    }

    /// **Silence reads silence**: no frames, or all zero, has no level --
    /// minus infinity in dB, `null` in its JSON.
    #[test]
    fn silence_reads_silence() {
        let empty = Statistics::new(1, 48_000.0).finish();
        assert_eq!(empty.frames, 0);
        assert!(empty.loudness.is_none());
        assert_eq!(db(f64::from(empty.channels[0].peak)), f64::NEG_INFINITY);
        let mut zeros = Statistics::new(1, 48_000.0);
        zeros.push(&[0.0; 48_000]);
        let report = zeros.finish();
        assert_eq!(report.channels[0].peak, 0.0);
        assert!(report.to_json()["channels"][0]["rms"].is_number());
        assert!(report.to_json()["loudness"]["integrated"].is_null());
    }

    /// **A file is read in blocks and its report written beside**.
    #[test]
    fn a_file_is_read_and_its_report_written() {
        let dir = std::env::temp_dir().join(format!("clausters-statistics-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let wav = dir.join("sine.wav").to_string_lossy().into_owned();
        let json = dir.join("sine.json").to_string_lossy().into_owned();
        let samples = signal(1.0, 0.5, 0.0);
        let mut writer = crate::formats::pcm::Writer::create(&wav, 2, 48_000.0, "float").unwrap();
        writer.write(&samples).unwrap();
        writer.finalize().unwrap();
        let report = file(&wav, &json, &AtomicBool::new(true), |_, _| {}).unwrap();
        assert_eq!(report.frames, 48_000);
        let back = Report::read(&json).unwrap();
        assert_eq!(back.channels.len(), 2);
        assert!((back.channels[0].peak - 0.5).abs() < 1e-3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
