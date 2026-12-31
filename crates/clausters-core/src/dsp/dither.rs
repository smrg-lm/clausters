//! **Fewer bits a sample, without the distortion of rounding**: the dither
//! and the noise shaping a signal is written in 16 or 8 bits through.
//!
//! Rounding a sample to an integer makes an error that follows the signal: on
//! a quiet tone or a fade's end it is heard as distortion, and what is below
//! half a step is gone. **Dither** is noise added before the rounding, which
//! makes the error independent of the signal. The noise here has a triangular
//! distribution two steps wide (the sum of two uniform ones), the narrowest
//! that leaves both the error's mean and its power independent of the signal
//! (Lipshitz, Wannamaker and Vanderkooy, "Quantization and Dither: A
//! Theoretical Survey", JAES 40, 1992). What is left is a steady noise, 4.8 dB
//! over the error of a plain rounding.
//!
//! **Noise shaping** ([`Dither::Shaped`]) moves that noise to where the ear
//! hears least. The error of each sample, dither and all, is fed back into the
//! ones after it through a filter, so the noise takes the filter's spectrum
//! while the signal is left as it is. It adds power (the noise measures some
//! 8 dB more at 44.1 kHz) and is heard less (some 12 dB, weighed by the
//! threshold in quiet).
//!
//! **The filter is designed for the rate**, since a table made for 44.1 kHz
//! puts its noise elsewhere at another. It is the prediction-error filter of a
//! signal whose spectrum is the inverse of the wanted one, which linear
//! prediction gives in closed form and always stable to feed back (Verhelst
//! and De Koning, "Noise Shaping Filter Design for Minimally Audible Signal
//! Requantization", WASPAA 2001). The wanted one is the threshold in quiet
//! (Terhardt, 1979), held to 30 dB over its lowest.
//!
//! **24 bits and more take neither**: a step there is some 144 dB under full
//! scale, under the noise of any converter, so [`Dither::applies`] is only of
//! 16 and 8 bits.

use crate::formats::pcm::Encoding;
use crate::math::rng::Rng;

/// **What is added to a signal as it is rounded to fewer bits.**
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dither {
    /// Nothing: each sample to its nearest integer.
    #[default]
    None,
    /// Triangular noise, two steps wide.
    Triangular,
    /// The same noise, shaped to where the ear hears least.
    Shaped,
}

impl Dither {
    /// Every one, in the order they are offered.
    const ALL: [Dither; 3] = [Dither::None, Dither::Triangular, Dither::Shaped];

    /// The name a request says it by.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Dither::None => "none",
            Dither::Triangular => "triangular",
            Dither::Shaped => "shaped",
        }
    }

    /// The one named `name`.
    ///
    /// # Errors
    /// When it is none of the three names.
    pub fn named(name: &str) -> Result<Dither, String> {
        Dither::ALL
            .into_iter()
            .find(|dither| dither.name() == name)
            .ok_or_else(|| {
                format!("a dither is \"none\", \"triangular\" or \"shaped\", not {name:?}")
            })
    }

    /// **Whether a file in `sample_format` can take one**: 16 and 8 bits.
    #[must_use]
    pub fn applies(sample_format: &str) -> bool {
        bits_of(sample_format).is_some()
    }

    /// **This dither for a file in `sample_format`**, as a request says both.
    ///
    /// # Errors
    /// When there is one and the format takes none.
    pub fn of(self, sample_format: &str) -> Result<Dither, String> {
        match self {
            Dither::None => Ok(self),
            _ if Dither::applies(sample_format) => Ok(self),
            _ => Err("only 16 and 8 bits take a dither".into()),
        }
    }
}

/// The bits of a format that takes a dither.
fn bits_of(sample_format: &str) -> Option<u16> {
    match Encoding::named(sample_format) {
        Ok(Encoding::I16) => Some(16),
        Ok(Encoding::U8) => Some(8),
        _ => None,
    }
}

/// How many past errors the shaping feeds back.
const ORDER: usize = 9;
/// How far over its lowest the shaped noise may rise, in decibels: a wider
/// range is heard less and adds more power, near half the sampling rate.
const RANGE_DB: f64 = 30.0;
/// The frequencies the shaping's filter is designed over.
const DESIGN: usize = 1024;
/// Where the noise starts, the same in every run: a render made again writes
/// the same file.
const SEED: u64 = 0x5EED_D17E;

/// The threshold in quiet at `hz`, in decibels (Terhardt, 1979).
fn threshold(hz: f64) -> f64 {
    let khz = hz.max(20.0) / 1000.0;
    3.64 * khz.powf(-0.8) - 6.5 * (-0.6 * (khz - 3.3).powi(2)).exp() + 1e-3 * khz.powi(4)
}

/// **The shaping's filter at `rate`**: what each of the last [`ORDER`] errors
/// is weighed by, the newest first.
fn shaping(rate: f64) -> [f64; ORDER] {
    let hz = |i: usize| (i as f64 + 0.5) * rate / 2.0 / DESIGN as f64;
    let levels: Vec<f64> = (0..DESIGN).map(|i| threshold(hz(i))).collect();
    let floor = levels.iter().copied().fold(f64::INFINITY, f64::min);
    let power: Vec<f64> = levels
        .iter()
        .map(|level| 10f64.powf(-(level - floor).min(RANGE_DB) / 10.0))
        .collect();
    let correlation: Vec<f64> = (0..=ORDER)
        .map(|k| {
            let turn = |i: usize| core::f64::consts::PI * (i as f64 + 0.5) * k as f64;
            let sum: f64 = (power.iter().enumerate())
                .map(|(i, p)| p * (turn(i) / DESIGN as f64).cos())
                .sum();
            sum / DESIGN as f64
        })
        .collect();
    // Levinson's recursion
    let mut a = [0.0f64; ORDER + 1];
    a[0] = 1.0;
    let mut error = correlation[0];
    for m in 1..=ORDER {
        let k = -(0..m).map(|j| a[j] * correlation[m - j]).sum::<f64>() / error;
        let before = a;
        for j in 1..=m {
            a[j] = before[j] + k * before[m - j];
        }
        error *= 1.0 - k * k;
    }
    core::array::from_fn(|i| a[i + 1])
}

/// **A signal rounded to a file's integers as it is written**, through a
/// dither. What it answers are whole steps of the format, which the file's
/// writer holds as they are, but for what passes full scale: that is the
/// writer's to cut, as it is of any other samples, so whoever measures them
/// first can say it was.
#[derive(Clone)]
pub struct Quantizer {
    bits: u16,
    /// What each past error is weighed by; empty for no shaping.
    weights: Vec<f64>,
    /// Each channel's noise and its past errors, the newest first.
    channels: Vec<(Rng, [f64; ORDER])>,
}

impl Quantizer {
    /// For a file of `channels` channels at `rate`, in `sample_format`. None
    /// where nothing is added, and the file's writer rounds alone.
    #[must_use]
    pub fn new(dither: Dither, sample_format: &str, channels: usize, rate: f64) -> Option<Self> {
        let bits = bits_of(sample_format)?;
        let weights = match dither {
            Dither::None => return None,
            Dither::Triangular => Vec::new(),
            Dither::Shaped => shaping(rate).to_vec(),
        };
        let channels = (0..channels.max(1) as u64)
            .map(|c| (Rng::from_seed(SEED + c), [0.0; ORDER]))
            .collect();
        Some(Quantizer {
            bits,
            weights,
            channels,
        })
    }

    /// Rounds `samples`, interleaved and going on from the last ones, in
    /// place.
    pub fn run(&mut self, samples: &mut [f32]) {
        let scale = f64::from(1u32 << (self.bits - 1));
        let width = self.channels.len();
        for frame in samples.chunks_mut(width) {
            for (sample, (noise, errors)) in frame.iter_mut().zip(&mut self.channels) {
                let fed: f64 = self
                    .weights
                    .iter()
                    .zip(errors.iter())
                    .map(|(w, e)| w * e)
                    .sum();
                let wanted = f64::from(*sample) * scale + fed;
                let rounded = (wanted + noise.next_f64() + noise.next_f64() - 1.0).round();
                if !self.weights.is_empty() {
                    errors.rotate_right(1);
                    errors[0] = rounded - wanted;
                }
                *sample = (rounded / scale) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::pcm::quantize;

    const RATE: f64 = 44_100.0;

    fn rounded(dither: Dither, format: &str, signal: &[f32]) -> Vec<f32> {
        let mut out = signal.to_vec();
        Quantizer::new(dither, format, 1, RATE)
            .unwrap()
            .run(&mut out);
        out
    }

    /// A sine of `amplitude` steps of 16 bits.
    fn quiet(amplitude: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| {
                let turn = core::f64::consts::TAU * 441.0 * i as f64 / RATE;
                (amplitude / 32_768.0 * turn.sin()) as f32
            })
            .collect()
    }

    /// The amplitude of `signal` at `hz`, in steps of 16 bits.
    fn at(signal: &[f32], hz: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, s) in signal.iter().enumerate() {
            let turn = core::f64::consts::TAU * hz * i as f64 / RATE;
            re += f64::from(*s) * turn.cos();
            im += f64::from(*s) * turn.sin();
        }
        2.0 * re.hypot(im) / signal.len() as f64 * 32_768.0
    }

    /// **A tone under half a step is gone when it is rounded and kept when it
    /// is dithered**, and one of a few steps loses its distortion.
    #[test]
    fn a_dither_keeps_what_rounding_loses_and_removes_its_distortion() {
        let faint = quiet(0.4, 44_100);
        assert!(faint.iter().all(|s| quantize(*s, 16) == 0));
        let tone = quiet(1.3, 44_100);
        let plain: Vec<f32> = tone
            .iter()
            .map(|s| quantize(*s, 16) as f32 / 32_768.0)
            .collect();
        assert!(at(&plain, 3.0 * 441.0) > 0.1, "a third harmonic");
        for dither in [Dither::Triangular, Dither::Shaped] {
            assert!((at(&rounded(dither, "int16", &faint), 441.0) - 0.4).abs() < 0.03);
            assert!(at(&rounded(dither, "int16", &tone), 3.0 * 441.0) < 0.03);
        }
    }

    /// **What it writes is what the file holds**: every sample a step of the
    /// format's, so the writer rounds none, and cuts at full scale alone.
    #[test]
    fn what_it_answers_are_steps_of_the_file() {
        let mut loud = quiet(30_000.0, 2_000);
        loud.extend([1.0, -1.0, 1.5, -1.5]);
        for (format, encoding) in [("int16", Encoding::I16), ("int8", Encoding::U8)] {
            for dither in [Dither::Triangular, Dither::Shaped] {
                let out = rounded(dither, format, &loud);
                let mut bytes = Vec::new();
                crate::formats::pcm::encode(&out, encoding, &mut bytes);
                let read: Vec<f32> = (bytes.chunks(encoding.bytes()))
                    .map(|b| encoding.decode(b))
                    .collect();
                let top = 1.0 - 2.0f32.powi(1 - i32::from(bits_of(format).unwrap()));
                let cut: Vec<f32> = out.iter().map(|s| s.clamp(-1.0, top)).collect();
                assert_eq!(read, cut);
                assert!(out[out.len() - 2] > 1.4, "said to be over");
            }
        }
    }

    /// **The shaped noise is lower where the ear hears best and higher near
    /// half the rate**, at whatever rate it was designed for.
    #[test]
    fn the_noise_goes_where_the_ear_hears_least() {
        let gain = |rate: f64, hz: f64| {
            let (mut re, mut im) = (1.0, 0.0);
            for (i, w) in shaping(rate).iter().enumerate() {
                let turn = core::f64::consts::TAU * hz * (i + 1) as f64 / rate;
                re += w * turn.cos();
                im -= w * turn.sin();
            }
            10.0 * (re * re + im * im).log10()
        };
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            assert!(
                gain(rate, 3_500.0) < -15.0,
                "{rate}: {}",
                gain(rate, 3_500.0)
            );
            assert!(gain(rate, rate * 0.45) > 0.0, "{rate}");
        }
        // and the noise written is what the filter says it is
        let silence = vec![0.0f32; 1 << 16];
        let power = |out: &[f32]| {
            let sum: f64 = out.iter().map(|s| (f64::from(*s) * 32_768.0).powi(2)).sum();
            10.0 * (sum / out.len() as f64).log10()
        };
        let flat = power(&rounded(Dither::Triangular, "int16", &silence));
        // a quarter of a step squared: the dither's and the rounding's
        assert!((flat - 10.0 * 0.25f64.log10()).abs() < 0.2, "{flat}");
        let shaped = power(&rounded(Dither::Shaped, "int16", &silence)) - flat;
        assert!((6.0..10.0).contains(&shaped), "{shaped}");
    }

    /// **Two channels have noises of their own**, and only 16 and 8 bits take
    /// one.
    #[test]
    fn each_channel_has_its_noise_and_wide_formats_have_none() {
        let mut silence = vec![0.0f32; 2_000];
        let mut two = Quantizer::new(Dither::Triangular, "int16", 2, RATE).unwrap();
        two.run(&mut silence);
        assert!(silence.chunks(2).any(|f| f[0] != f[1]));
        for wide in ["int24", "int32", "float", "double"] {
            assert!(Quantizer::new(Dither::Shaped, wide, 1, RATE).is_none());
            assert!(Dither::Shaped.of(wide).is_err() && Dither::None.of(wide).is_ok());
        }
        assert_eq!(Dither::named("shaped"), Ok(Dither::Shaped));
        assert!(Dither::named("loud").is_err());
    }
}
