//! **The two-pole sections**: scsynth's own coefficient formula for every
//! two-pole filter, and what each does to a frequency.
//!
//! The server's filters realize these sections (`dsp::filter` there), and an
//! equalizer's curve is drawn from them ([`crate::graphs::bands`]): one formula
//! for what is heard and for what is seen.

use std::f64::consts::PI;

/// `ln(0.001)`: a decay time is the time to fall 60 dB.
const LOG001: f64 = -6.907_755_278_982_137;

/// Which filter a row is: scsynth's coefficient formula for the named rows,
/// or the tap gains as inputs for `Svf`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SvfMode {
    /// Butterworth lowpass: `LPF`.
    Lp,
    /// Butterworth highpass: `HPF`.
    Hp,
    /// Resonant lowpass, `rq` from input 2: `RLPF`.
    RLp,
    /// Resonant highpass: `RHPF`.
    RHp,
    /// Bandpass with unity gain at the centre, `rq` the bandwidth: `BPF`.
    Bp,
    /// scsynth's two-pole resonator with zeros at DC and Nyquist: `Resonz`.
    Resonz,
    /// Band reject: `BRF`.
    Notch,
    /// Two poles at `freq` with a radius from input 2: `TwoPole`.
    TwoPole,
    /// The two-pole allpass at `freq` with a radius from input 2: `APF`.
    Allpass,
    /// A resonator ringing `decaytime` seconds (input 2) to -60 dB: `Ringz`.
    Ringz,
    /// A boost or cut of `db` (input 3) around `freq`, `rq` its bandwidth:
    /// `MidEQ`.
    MidEq,
    /// The cookbook biquads of scsynth's `BEQSuite`: `BLowPass`, `BHiPass`,
    /// `BAllPass` (input 2 `rq`), `BBandPass`, `BBandStop` (input 2 `bw`, in
    /// octaves), `BPeakEQ` (`rq`, then `db`), `BLowShelf`, `BHiShelf` (`rs`,
    /// the shelf's slope, then `db`).
    BLowPass,
    BHiPass,
    BAllPass,
    BBandPass,
    BBandStop,
    BPeakEq,
    BLowShelf,
    BHiShelf,
    /// The three tap gains are signal inputs 3, 4 and 5: `Svf`, which has no
    /// section of its own.
    Mix,
}

/// A two-pole section as scsynth writes one: `w[n] = x[n] + b1 w[n-1] + b2
/// w[n-2]` and `y[n] = n0 w[n] + n1 w[n-1] + n2 w[n-2]`, so
/// `H(z) = (n0 + n1 z^-1 + n2 z^-2) / (1 - b1 z^-1 - b2 z^-2)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Biquad {
    pub n: [f64; 3],
    pub b1: f64,
    pub b2: f64,
}

impl Biquad {
    /// The section that lets everything through as it is.
    pub const THROUGH: Self = Self {
        n: [1.0, 0.0, 0.0],
        b1: 0.0,
        b2: 0.0,
    };

    /// scsynth's coefficients for `mode` at cutoff `freq` (Hz), with the
    /// row's parameter `rq` (or radius, decay time, bandwidth, shelf slope)
    /// and its gain `db` where it has one, at `sr`. `freq` is kept inside
    /// `(0, sr/2)`, where every formula is defined.
    pub fn scsynth(mode: SvfMode, freq: f64, rq: f64, db: f64, sr: f64) -> Self {
        let freq = freq.clamp(1e-3, sr * 0.4999);
        let w = freq * 2.0 * PI / sr;
        // scsynth's `sqrt2_f`: the float, not the double.
        let sqrt2 = std::f32::consts::SQRT_2 as f64;
        match mode {
            SvfMode::Lp => {
                let c = 1.0 / (w * 0.5).tan();
                let a0 = 1.0 / (1.0 + sqrt2 * c + c * c);
                Self {
                    n: [a0, 2.0 * a0, a0],
                    b1: -2.0 * (1.0 - c * c) * a0,
                    b2: -(1.0 - sqrt2 * c + c * c) * a0,
                }
            }
            SvfMode::Hp => {
                let c = (w * 0.5).tan();
                let a0 = 1.0 / (1.0 + sqrt2 * c + c * c);
                Self {
                    n: [a0, -2.0 * a0, a0],
                    b1: 2.0 * (1.0 - c * c) * a0,
                    b2: -(1.0 - sqrt2 * c + c * c) * a0,
                }
            }
            SvfMode::RLp | SvfMode::RHp => {
                let q = rq.max(0.001);
                let d = (w * q * 0.5).tan();
                let c = (1.0 - d) / (1.0 + d);
                let b1 = (1.0 + c) * w.cos();
                let b2 = -c;
                if mode == SvfMode::RLp {
                    let a0 = (1.0 + c - b1) * 0.25;
                    Self {
                        n: [a0, 2.0 * a0, a0],
                        b1,
                        b2,
                    }
                } else {
                    let a0 = (1.0 + c + b1) * 0.25;
                    Self {
                        n: [a0, -2.0 * a0, a0],
                        b1,
                        b2,
                    }
                }
            }
            SvfMode::Bp => {
                let c = 1.0 / (rq * w * 0.5).tan();
                let d = 2.0 * w.cos();
                let a0 = 1.0 / (1.0 + c);
                Self {
                    n: [a0, 0.0, -a0],
                    b1: c * d * a0,
                    b2: (1.0 - c) * a0,
                }
            }
            SvfMode::Notch => {
                let c = (rq * w * 0.5).tan();
                let d = 2.0 * w.cos();
                let a0 = 1.0 / (1.0 + c);
                let a1 = -d * a0;
                Self {
                    n: [a0, a1, a0],
                    b1: -a1,
                    b2: -(1.0 - c) * a0,
                }
            }
            SvfMode::Resonz => {
                let b = w * rq;
                let r = 1.0 - b * 0.5;
                let r2 = r * r;
                let cost = (2.0 * r * w.cos()) / (1.0 + r2);
                let a0 = (1.0 - r2) * 0.5;
                Self {
                    n: [a0, 0.0, -a0],
                    b1: 2.0 * r * cost,
                    b2: -r2,
                }
            }
            SvfMode::TwoPole | SvfMode::Allpass => {
                let (b1, b2) = (2.0 * rq * w.cos(), -(rq * rq));
                if mode == SvfMode::TwoPole {
                    Self {
                        n: [1.0, 0.0, 0.0],
                        b1,
                        b2,
                    }
                } else {
                    // The allpass with those poles: the numerator is the
                    // denominator reversed. (scsynth's `APF` is the identity
                    // in exact arithmetic -- its recurrence subtracts the
                    // input's history from the output's with the same
                    // coefficients -- and only its unrolled loop's misread
                    // state makes it pass anything but its input; this is the
                    // filter its documentation describes.)
                    Self {
                        n: [-b2, -b1, 1.0],
                        b1,
                        b2,
                    }
                }
            }
            SvfMode::Ringz => {
                let r = if rq == 0.0 {
                    0.0
                } else {
                    (LOG001 / (rq * sr)).exp()
                };
                let (two_r, r2) = (2.0 * r, r * r);
                let cost = (two_r * w.cos()) / (1.0 + r2);
                Self {
                    n: [0.5, 0.0, -0.5],
                    b1: two_r * cost,
                    b2: -r2,
                }
            }
            SvfMode::MidEq => {
                let amp = 10f64.powf(db / 20.0) - 1.0;
                let c = 1.0 / (rq * w * 0.5).tan();
                let d = 2.0 * w.cos();
                let a0 = 1.0 / (1.0 + c);
                let (b1, b2) = (c * d * a0, (1.0 - c) * a0);
                let a0 = a0 * amp;
                // The input plus the bandpass: `x + a0 (w0 - w2)`.
                Self {
                    n: [1.0 + a0, -b1, -b2 - a0],
                    b1,
                    b2,
                }
            }
            SvfMode::BLowPass | SvfMode::BHiPass => {
                let cosw = w.cos();
                let alpha = w.sin() * 0.5 * rq;
                let b0rz = 1.0 / (1.0 + alpha);
                let i = if mode == SvfMode::BLowPass {
                    1.0 - cosw
                } else {
                    1.0 + cosw
                };
                let a0 = i * 0.5 * b0rz;
                let a1 = if mode == SvfMode::BLowPass {
                    i * b0rz
                } else {
                    -i * b0rz
                };
                Self {
                    n: [a0, a1, a0],
                    b1: cosw * 2.0 * b0rz,
                    b2: (1.0 - alpha) * -b0rz,
                }
            }
            SvfMode::BAllPass => {
                let alpha = w.sin() * 0.5 * rq;
                let b0rz = 1.0 / (1.0 + alpha);
                let b1 = w.cos() * 2.0 * b0rz;
                let a0 = (1.0 - alpha) * b0rz;
                Self {
                    n: [a0, -b1, 1.0],
                    b1,
                    b2: -a0,
                }
            }
            SvfMode::BBandPass | SvfMode::BBandStop => {
                // Held below where the width of a band near the Nyquist
                // frequency overflows, long past the band being all there is.
                let width = (0.346_573_590_279_97 * rq * w) / w.sin();
                let alpha = w.sin() * width.min(40.0).sinh();
                let b0rz = 1.0 / (1.0 + alpha);
                let b1 = w.cos() * 2.0 * b0rz;
                let b2 = (1.0 - alpha) * -b0rz;
                if mode == SvfMode::BBandPass {
                    let a0 = alpha * b0rz;
                    Self {
                        n: [a0, 0.0, -a0],
                        b1,
                        b2,
                    }
                } else {
                    Self {
                        n: [b0rz, -b1, b0rz],
                        b1,
                        b2,
                    }
                }
            }
            SvfMode::BPeakEq => {
                let a = 10f64.powf(db * 0.025);
                let alpha = w.sin() * 0.5 * rq;
                let b0rz = 1.0 / (1.0 + alpha / a);
                let b1 = 2.0 * b0rz * w.cos();
                Self {
                    n: [(1.0 + alpha * a) * b0rz, -b1, (1.0 - alpha * a) * b0rz],
                    b1,
                    b2: (1.0 - alpha / a) * -b0rz,
                }
            }
            SvfMode::BLowShelf | SvfMode::BHiShelf => {
                let a = 10f64.powf(db * 0.025);
                let (sinw, cosw) = (w.sin(), w.cos());
                let alpha = sinw * 0.5 * ((a + 1.0 / a) * (rq - 1.0) + 2.0).sqrt();
                let i = (a + 1.0) * cosw;
                let j = (a - 1.0) * cosw;
                let k = 2.0 * a.sqrt() * alpha;
                if mode == SvfMode::BLowShelf {
                    let b0rz = 1.0 / ((a + 1.0) + j + k);
                    Self {
                        n: [
                            a * ((a + 1.0) - j + k) * b0rz,
                            2.0 * a * ((a - 1.0) - i) * b0rz,
                            a * ((a + 1.0) - j - k) * b0rz,
                        ],
                        b1: 2.0 * ((a - 1.0) + i) * b0rz,
                        b2: ((a + 1.0) + j - k) * -b0rz,
                    }
                } else {
                    let b0rz = 1.0 / ((a + 1.0) - j + k);
                    Self {
                        n: [
                            a * ((a + 1.0) + j + k) * b0rz,
                            -2.0 * a * ((a - 1.0) + i) * b0rz,
                            a * ((a + 1.0) + j - k) * b0rz,
                        ],
                        b1: -2.0 * ((a - 1.0) - i) * b0rz,
                        b2: -((a + 1.0) - j - k) * b0rz,
                    }
                }
            }
            SvfMode::Mix => Self::THROUGH,
        }
    }

    /// **How much of `freq` (Hz) it lets through** at `sr`: `|H(e^jw)|`, an
    /// amplitude.
    pub fn magnitude(self, freq: f64, sr: f64) -> f64 {
        let w = 2.0 * PI * freq / sr;
        // e^-jw and e^-2jw
        let (c1, s1) = (w.cos(), -w.sin());
        let (c2, s2) = ((2.0 * w).cos(), -(2.0 * w).sin());
        let [n0, n1, n2] = self.n;
        let over = (n0 + n1 * c1 + n2 * c2).hypot(n1 * s1 + n2 * s2);
        over / (1.0 - self.b1 * c1 - self.b2 * c2).hypot(self.b1 * s1 + self.b2 * s2)
    }
}
