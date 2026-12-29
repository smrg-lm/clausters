//! **The spectral summary of a file**: what its spectrogram is drawn from
//! when a view shows more of it than its samples are worth reading for, kept
//! beside its peaks.
//!
//! A peaks file keeps a signal's extremes at levels that halve; this keeps
//! its spectrum the same way. The analysis is one transform ([`Analysis`]: a
//! window, its shape and the hop between windows, the columns
//! [`crate::analysis::stft::column_into`] makes), and the finest level keeps
//! one column for every [`Analysis::base`] windows of it, each bin the
//! **mean power** it had over them, and every level above halves that, as
//! the time pyramid of a stored transform does
//! ([`crate::analysis::stft::Stft::build_pyramid`],
//! [`crate::analysis::stft::PowerMean`]): a pixel that stands for seconds
//! shows their energy, rather than whichever window a sampler landed on,
//! and the same sound reads as loud however far a view is zoomed out. The bins are kept whole (a column is the
//! frequency axis at every scale) and a byte apiece, as the texture they are
//! drawn into stores them.
//!
//! **Two kinds are kept, by what they are for.** The **summary**
//! ([`Analysis::SUMMARY`]: the time-frequency view's default transform,
//! [`WINDOW`] frames of Hann every [`HOP`], a column every [`BASE`] windows)
//! costs an eighth of a byte a frame and a channel, levels included: a take
//! of an hour in stereo keeps 43 MB of it, beside 32 MB of peaks and 1.4 GB of
//! float samples, and finer than its first level a view is drawn from the
//! samples. An **analysis of its own** ([`Analysis::of`]), the transform a
//! view was set to, keeps every window (a base of one), so a view at the
//! analysis's own hop reads its columns rather than transforming the samples
//! again: it costs a byte a bin a window, two hundred megabytes for four
//! minutes of stereo analyzed in windows of 2048 every 256 frames
//! ([`Head::size`]), which is why it is made only for a view that asks for
//! it.
//!
//! **Where it is made is where the peaks are.** [`Accumulator`] folds the
//! columns as the samples go by, with nothing allocated per frame (the
//! transform is on the stack), so the measure that writes a file's peaks
//! writes the summary beside them in the same pass ([`beside_peaks`]), and an
//! analysis of its own is folded the same way when a view first asks for it
//! ([`beside_peaks_of`]). The file is read a block of columns at a time
//! ([`Head`]), by whoever draws.

use crate::analysis::stft::{
    PowerMean, analysis_window_of, column_into, magnitude_of_power, power_of, quantize,
};
use crate::formats::bytes;

const MAGIC: &[u8; 4] = b"CLSP";
const VERSION: u32 = 3;

/// The summary's analysis window, in frames.
pub const WINDOW: usize = 1024;

/// Frames between two of the summary's windows: half a window.
pub const HOP: usize = WINDOW / 2;

/// Windows the summary's finest level keeps one column for.
pub const BASE: usize = 16;

/// Bins of a column of the summary: half the window.
pub const BINS: usize = WINDOW / 2;

/// **Frames a column of the summary's finest level stands for**: [`BASE`]
/// hops, 8192.
pub const COLUMN_FRAMES: usize = HOP * BASE;

/// **The transform a summary keeps**, and how many of its windows a column
/// of its finest level stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Analysis {
    /// The window, in frames: a power of two.
    pub window: usize,
    /// Frames between two windows.
    pub hop: usize,
    /// The window's shape, as an `FFT`'s `wintype`.
    pub wintype: i32,
    /// Windows a column of the finest level stands for.
    pub base: usize,
}

impl Analysis {
    /// The summary every measured file has beside its peaks.
    pub const SUMMARY: Analysis = Analysis {
        window: WINDOW,
        hop: HOP,
        wintype: 0,
        base: BASE,
    };

    /// **An analysis of its own**: every window of `window` frames of shape
    /// `wintype` every `hop` (half the window for `0`) kept, a column each.
    pub fn of(window: usize, hop: usize, wintype: i32) -> Analysis {
        Analysis {
            window,
            hop: if hop == 0 { window / 2 } else { hop }.max(1),
            wintype,
            base: 1,
        }
    }

    /// Bins of a column: half the window.
    pub fn bins(self) -> usize {
        self.window / 2
    }

    /// Frames a column of the finest level stands for.
    pub fn column_frames(self) -> usize {
        self.hop * self.base
    }

    /// How many windows a signal of `frames` frames is analyzed with: one
    /// every hop that starts inside it, the last ones reaching past its end
    /// into silence, and one for a signal shorter than a hop.
    pub fn windows(self, frames: usize) -> usize {
        frames.div_ceil(self.hop).max(1)
    }

    /// The columns of each level of the summary of `frames` frames, finest
    /// first, down to one.
    pub fn level_lens(self, frames: usize) -> Vec<usize> {
        let mut lens = vec![self.windows(frames).div_ceil(self.base)];
        while *lens.last().expect("one level") > 1 {
            lens.push(lens.last().expect("one level").div_ceil(2));
        }
        lens
    }

    /// Whether it is one a summary may keep: a window a power of two the
    /// transform supports, and a hop and a base of a frame at least.
    pub fn valid(self) -> bool {
        crate::dsp::fft::supports_analysis(self.window) && self.hop > 0 && self.base > 0
    }
}

/// **The summary beside the peaks file at `peaks`**: its extension replaced
/// by `.spectra`, or `.spectra` added to a name with none. The writer of the
/// peaks and their reader both name it so.
pub fn beside_peaks(peaks: &str) -> String {
    beside_peaks_of(peaks, Analysis::SUMMARY)
}

/// **The summary of `analysis` beside the peaks file at `peaks`**: the
/// summary's own name ([`beside_peaks`]) for [`Analysis::SUMMARY`], and for
/// any other the analysis named before the extension (`take.w2048h256s4.spectra`),
/// so each analysis a file was asked for has a file of its own.
pub fn beside_peaks_of(peaks: &str, analysis: Analysis) -> String {
    let name_at = peaks.rfind('/').map_or(0, |s| s + 1);
    let stem = match peaks.rfind('.') {
        Some(dot) if dot > name_at => &peaks[..dot],
        _ => peaks,
    };
    if analysis == Analysis::SUMMARY {
        format!("{stem}.spectra")
    } else {
        let Analysis {
            window,
            hop,
            wintype,
            base,
        } = analysis;
        format!("{stem}.w{window}h{hop}s{wintype}b{base}.spectra")
    }
}

/// How many windows a signal of `frames` frames is analyzed with by the
/// summary ([`Analysis::windows`]).
pub fn windows(frames: usize) -> usize {
    Analysis::SUMMARY.windows(frames)
}

/// The columns of each level of the summary of `frames` frames, finest first,
/// down to one ([`Analysis::level_lens`]).
pub fn level_lens(frames: usize) -> Vec<usize> {
    Analysis::SUMMARY.level_lens(frames)
}

/// **Folds the summary's finest columns as the samples go by.** Built for an
/// analysis and a number of channels at most, with every buffer it needs, so
/// a channel count set later and every frame pushed allocate nothing: it
/// runs where a render's samples are made, on the audio thread.
pub struct Accumulator {
    analysis: Analysis,
    max_channels: usize,
    channels: usize,
    /// The last window of frames of each channel, a ring.
    ring: Box<[f32]>,
    at: usize,
    /// Frames pushed, and frames through the ring, the silence `finish`
    /// reads past the end included.
    frames: u64,
    through: usize,
    /// Windows analyzed, and windows folded into the column being made.
    analyzed: usize,
    folded: usize,
    /// The column being made, each channel's bins in turn: the first
    /// window's, and the power each bin had over the windows folded.
    column: Box<[u8]>,
    powers: Box<[f32]>,
    taper: Box<[f32]>,
    gain: f32,
    frame: Box<[f32]>,
    windowed: Box<[f32]>,
    spectrum: Box<[f32]>,
    magnitudes: Box<[f32]>,
}

impl Accumulator {
    /// An accumulator of the summary ([`Analysis::SUMMARY`]) for up to
    /// `max_channels` channels.
    pub fn new(max_channels: usize) -> Self {
        Self::of(Analysis::SUMMARY, max_channels)
    }

    /// An accumulator of `analysis` for up to `max_channels` channels.
    pub fn of(analysis: Analysis, max_channels: usize) -> Self {
        let max_channels = max_channels.max(1);
        let (window, bins) = (analysis.window, analysis.bins());
        let (taper, gain) = analysis_window_of(window, analysis.wintype);
        Self {
            analysis,
            max_channels,
            channels: 0,
            ring: vec![0.0; max_channels * window].into_boxed_slice(),
            at: 0,
            frames: 0,
            through: 0,
            analyzed: 0,
            folded: 0,
            column: vec![0; max_channels * bins].into_boxed_slice(),
            powers: vec![0.0; max_channels * bins].into_boxed_slice(),
            taper: taper.into_boxed_slice(),
            gain,
            frame: vec![0.0; window].into_boxed_slice(),
            windowed: vec![0.0; window].into_boxed_slice(),
            spectrum: vec![0.0; bins].into_boxed_slice(),
            magnitudes: vec![0.0; bins].into_boxed_slice(),
        }
    }

    /// The channels it folds, set before the first frame: at most the
    /// number it was built for.
    pub fn set_channels(&mut self, channels: usize) {
        if self.frames == 0 {
            self.channels = channels.clamp(1, self.max_channels);
        }
    }

    /// The channels it folds.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Frames pushed so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// **One frame**, its channel `c` read from `sample(c)`; a finished
    /// column is handed to `done`, each channel's bins in turn.
    pub fn push(&mut self, sample: impl Fn(usize) -> f32, done: &mut impl FnMut(&[u8])) {
        if self.channels == 0 {
            self.channels = 1;
        }
        self.frames += 1;
        self.step(sample, done);
    }

    /// **The columns of the frames pushed that are not handed over yet**:
    /// the windows that start inside the signal and run past its end, read
    /// over silence, and the column they fold into. A signal of no frames
    /// has none.
    pub fn finish(&mut self, done: &mut impl FnMut(&[u8])) {
        let total = self.analysis.windows(self.frames as usize);
        if self.frames == 0 {
            return;
        }
        while self.analyzed < total {
            self.step(|_| 0.0, done);
        }
        if self.folded > 0 {
            self.hand(done);
        }
    }

    /// Writes a frame into the ring, and analyzes the window it ends: window
    /// `j` starts at frame `j * hop` and ends a window later.
    fn step(&mut self, sample: impl Fn(usize) -> f32, done: &mut impl FnMut(&[u8])) {
        let window = self.analysis.window;
        for c in 0..self.channels {
            self.ring[c * window + self.at] = sample(c);
        }
        self.at = (self.at + 1) % window;
        self.through += 1;
        if self.through >= window && (self.through - window).is_multiple_of(self.analysis.hop) {
            self.window_at_ring(done);
        }
    }

    /// Analyzes the window the ring holds and folds it into the column.
    fn window_at_ring(&mut self, done: &mut impl FnMut(&[u8])) {
        let (window, bins) = (self.analysis.window, self.analysis.bins());
        for c in 0..self.channels {
            let ring = &self.ring[c * window..(c + 1) * window];
            let (older, newer) = ring.split_at(self.at);
            self.frame[..newer.len()].copy_from_slice(newer);
            self.frame[newer.len()..].copy_from_slice(older);
            column_into(
                &self.frame,
                &self.taper,
                self.gain,
                &mut self.windowed,
                &mut self.spectrum,
                &mut self.magnitudes,
            );
            let out = &mut self.column[c * bins..(c + 1) * bins];
            let powers = &mut self.powers[c * bins..(c + 1) * bins];
            for ((o, p), m) in out.iter_mut().zip(powers).zip(self.magnitudes.iter()) {
                if self.folded == 0 {
                    *o = quantize(*m);
                }
                *p += power_of(*m);
            }
        }
        self.analyzed += 1;
        self.folded += 1;
        if self.folded == self.analysis.base {
            self.hand(done);
        }
    }

    /// Hands the column over: a window's own where it stands for one, and
    /// the mean power of its windows where it stands for more.
    fn hand(&mut self, done: &mut impl FnMut(&[u8])) {
        let n = self.channels * self.analysis.bins();
        if self.folded > 1 {
            let folded = self.folded as f32;
            for (o, p) in self.column[..n].iter_mut().zip(&self.powers[..n]) {
                *o = quantize(magnitude_of_power(p / folded));
            }
        }
        done(&self.column[..n]);
        self.column[..n].fill(0);
        self.powers[..n].fill(0.0);
        self.folded = 0;
    }
}

/// **The stored mean power of two stored bytes**, by the first and then the
/// second, read once: what [`PowerMean`] makes of the two. A summary's levels
/// hold as many bytes as its finest, and a logarithm for each took twice as
/// long as the analysis did.
fn pair_means() -> &'static [[u8; 256]; 256] {
    static MEANS: std::sync::OnceLock<Box<[[u8; 256]; 256]>> = std::sync::OnceLock::new();
    MEANS.get_or_init(|| {
        let mut means = Box::new([[0; 256]; 256]);
        let every: [u8; 256] = std::array::from_fn(|b| b as u8);
        let mut mean = PowerMean::new(256);
        for (first, row) in means.iter_mut().enumerate() {
            mean.clear();
            mean.add_bytes(&[first as u8; 256], 1.0, 1.0);
            mean.add_bytes(&every, 1.0, 1.0);
            mean.bytes_into(row);
        }
        means
    })
}

/// **A level from the one below it**: each column the mean power of the
/// two it stands for, or the one where the level below ends.
pub fn halve(below: &[u8], level: &mut [u8], bins: usize) {
    let means = pair_means();
    for (pair, out) in below.chunks(2 * bins).zip(level.chunks_exact_mut(bins)) {
        let (first, second) = pair.split_at(bins.min(pair.len()));
        if second.len() == bins {
            for ((o, a), b) in out.iter_mut().zip(first).zip(second) {
                *o = means[usize::from(*a)][usize::from(*b)];
            }
        } else if first.len() == bins {
            out.copy_from_slice(first);
        }
    }
}

/// **A summary in memory**: its shape, and each channel's levels.
#[derive(Clone, Debug, PartialEq)]
pub struct Spectra {
    pub head: Head,
    /// Per channel, per level, the columns one after another.
    levels: Vec<Vec<Vec<u8>>>,
}

impl Spectra {
    /// **The summary of `frames` frames of `channels` channels** from its
    /// finest columns as [`Accumulator`] hands them over, one after another,
    /// each channel's bins in turn. `None` when they are not the columns
    /// such a signal has.
    pub fn from_columns(frames: usize, channels: usize, columns: &[u8]) -> Option<Self> {
        Self::of_columns(Analysis::SUMMARY, frames, channels, columns)
    }

    /// [`Self::from_columns`] of `analysis`.
    pub fn of_columns(
        analysis: Analysis,
        frames: usize,
        channels: usize,
        columns: &[u8],
    ) -> Option<Self> {
        let channels = channels.max(1);
        let bins = analysis.bins();
        let lens = analysis.level_lens(frames);
        if columns.len() != lens[0] * channels * bins {
            return None;
        }
        let levels = (0..channels)
            .map(|c| {
                let mut levels = vec![
                    columns
                        .chunks_exact(channels * bins)
                        .flat_map(|col| &col[c * bins..(c + 1) * bins])
                        .copied()
                        .collect::<Vec<u8>>(),
                ];
                for &n in &lens[1..] {
                    let below = levels.last().expect("the finest level");
                    let mut level = vec![0u8; n * bins];
                    halve(below, &mut level, bins);
                    levels.push(level);
                }
                levels
            })
            .collect();
        Some(Self {
            head: Head::of_analysis(analysis, frames, channels),
            levels,
        })
    }

    /// Column `k` of level `level` of channel `channel`.
    pub fn column(&self, channel: usize, level: usize, k: usize) -> &[u8] {
        let bins = self.head.analysis.bins();
        &self.levels[channel][level][k * bins..(k + 1) * bins]
    }

    /// The file's bytes: the head, then each channel's levels, finest first.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.head.size() as usize);
        self.head.write(&mut out);
        for channel in &self.levels {
            for level in channel {
                out.extend_from_slice(level);
            }
        }
        out
    }

    /// Reads a whole summary back from its bytes.
    pub fn from_bytes(data: &[u8]) -> Result<Self, String> {
        let head = Head::parse(data)?;
        if data.len() as u64 != head.size() {
            return Err("a spectral summary of another size than its head says".into());
        }
        let bins = head.analysis.bins();
        let levels = (0..head.channels)
            .map(|c| {
                (0..head.lens.len())
                    .map(|l| {
                        let at = head.offset(c, l, 0) as usize;
                        data[at..at + head.lens[l] * bins].to_vec()
                    })
                    .collect()
            })
            .collect();
        Ok(Self { head, levels })
    }

    /// Writes the file at `path`.
    pub fn write(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        crate::platform::files::write(path, self.to_bytes())
    }
}

/// **The head of a summary file**: what a reader reads first to find any
/// column in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    /// The transform it keeps.
    pub analysis: Analysis,
    /// The frames summarized.
    pub frames: usize,
    pub channels: usize,
    /// Columns at each level, finest first.
    pub lens: Vec<usize>,
}

impl Head {
    /// The bytes the head is.
    pub const BYTES: usize = 4 + 4 + 7 * 8;

    /// The head of the summary ([`Analysis::SUMMARY`]) of `frames` frames of
    /// `channels` channels.
    pub fn of(frames: usize, channels: usize) -> Self {
        Self::of_analysis(Analysis::SUMMARY, frames, channels)
    }

    /// The head of the summary of `analysis` of `frames` frames of
    /// `channels` channels.
    pub fn of_analysis(analysis: Analysis, frames: usize, channels: usize) -> Self {
        Self {
            analysis,
            frames,
            channels: channels.max(1),
            lens: analysis.level_lens(frames),
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(MAGIC);
        bytes::push_u32(out, VERSION);
        let a = self.analysis;
        for v in [
            a.window,
            a.hop,
            a.base,
            a.wintype as u32 as usize,
            self.frames,
            self.channels,
            self.lens.len(),
        ] {
            bytes::push_u64(out, v);
        }
    }

    /// **Reads a head**, of whatever analysis it keeps: the reader says
    /// which it wants by the name it reads ([`beside_peaks_of`]) and checks
    /// it against [`Head::analysis`].
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < Self::BYTES {
            return Err("not a spectral summary".into());
        }
        let mut r = bytes::Reader::new(bytes);
        r.tag(MAGIC).ok_or("not a spectral summary")?;
        let version = r.u32().ok_or("not a spectral summary")?;
        if version != VERSION {
            return Err(format!(
                "a spectral summary of version {version}, not {VERSION}"
            ));
        }
        let mut field = || r.usize().ok_or("a spectral summary's head is cut short");
        let (window, hop, base, wintype) = (field()?, field()?, field()?, field()?);
        let (frames, channels, levels) = (field()?, field()?, field()?);
        let analysis = Analysis {
            window,
            hop,
            // written as its 32 bits, so a negative shape comes back whole
            wintype: wintype as u32 as i32,
            base,
        };
        if !analysis.valid() {
            return Err(format!(
                "a spectral summary of a window of {window} every {hop} in columns of {base}"
            ));
        }
        let head = Self::of_analysis(analysis, frames, channels);
        if channels == 0 || head.lens.len() != levels {
            return Err("a spectral summary whose head does not add up".into());
        }
        Ok(head)
    }

    /// The bytes the file has.
    pub fn size(&self) -> u64 {
        (Self::BYTES + self.channels * self.channel_bytes()) as u64
    }

    /// Where column `k` of level `level` of channel `channel` begins.
    pub fn offset(&self, channel: usize, level: usize, k: usize) -> u64 {
        let before: usize = self.lens[..level].iter().sum();
        (Self::BYTES + channel * self.channel_bytes() + (before + k) * self.analysis.bins()) as u64
    }

    /// The head's own bytes, [`Head::BYTES`] of them: what a summary made
    /// in place starts with.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::BYTES);
        self.write(&mut out);
        out
    }

    fn channel_bytes(&self) -> usize {
        self.lens.iter().sum::<usize>() * self.analysis.bins()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::stft::Stft;
    use std::f32::consts::PI;

    fn signal(frames: usize, channels: usize) -> Vec<f32> {
        (0..frames * channels)
            .map(|i| {
                let (f, c) = (i / channels, i % channels);
                // a tone per channel, and a click in the second
                let tone =
                    0.5 * (2.0 * PI * (500.0 + 2500.0 * c as f32) * f as f32 / 48_000.0).sin();
                if c == 1 && f == 20_000 { 1.0 } else { tone }
            })
            .collect()
    }

    fn summarize(samples: &[f32], channels: usize) -> Spectra {
        let mut acc = Accumulator::new(8);
        acc.set_channels(channels);
        let mut columns = Vec::new();
        let mut done = |col: &[u8]| columns.extend_from_slice(col);
        for frame in samples.chunks_exact(channels) {
            acc.push(|c| frame[c], &mut done);
        }
        acc.finish(&mut done);
        Spectra::from_columns(samples.len() / channels, channels, &columns).expect("columns")
    }

    /// **A column of the finest level is the mean power of the windows it
    /// stands for**, each window the transform's own column at its hop, the
    /// last ones read past the end over silence.
    #[test]
    fn a_column_keeps_the_mean_power_of_the_transforms_windows() {
        for frames in [100, HOP, WINDOW, 3 * COLUMN_FRAMES + 777] {
            let samples = signal(frames, 2);
            let spectra = summarize(&samples, 2);
            assert_eq!(spectra.head.lens[0], windows(frames).div_ceil(BASE));
            for c in 0..2 {
                let mono: Vec<f32> = samples.iter().skip(c).step_by(2).copied().collect();
                // the transform's windows, padded as the summary pads them
                let mut padded = mono.clone();
                padded.resize(windows(frames) * HOP + WINDOW, 0.0);
                let stft = Stft::compute(&padded, WINDOW, HOP, 48_000.0);
                for k in 0..spectra.head.lens[0] {
                    let js = k * BASE..((k + 1) * BASE).min(windows(frames));
                    let want: Vec<u8> = if js.len() == 1 {
                        stft.column(js.start).iter().map(|m| quantize(*m)).collect()
                    } else {
                        let mut mean = PowerMean::new(BINS);
                        for j in js {
                            mean.add_magnitudes(stft.column(j), 1.0);
                        }
                        mean.bytes()
                    };
                    let got = spectra.column(c, 0, k);
                    assert!(
                        got.iter().zip(&want).all(|(g, w)| g.abs_diff(*w) <= 1),
                        "{frames}: ch {c} col {k}"
                    );
                }
            }
        }
    }

    /// **Each level halves the one below, each bin the mean power of the
    /// two**, so a click is in the column over it at every level, lowered
    /// by the share of the column it fills, and nowhere else.
    #[test]
    fn a_level_keeps_the_mean_power_of_the_two_below_and_a_click_reaches_the_top() {
        let frames = 9 * COLUMN_FRAMES;
        let spectra = summarize(&signal(frames, 2), 2);
        let lens = &spectra.head.lens;
        assert_eq!(lens, &vec![9, 5, 3, 2, 1]);
        for l in 1..lens.len() {
            for k in 0..lens[l] {
                let mut mean = PowerMean::new(BINS);
                for j in [2 * k, 2 * k + 1] {
                    if j < lens[l - 1] {
                        mean.add_bytes(spectra.column(1, l - 1, j), 1.0, 1.0);
                    }
                }
                assert_eq!(spectra.column(1, l, k), &mean.bytes()[..]);
            }
        }
        // The click is broadband: high bins the tone leaves dark are lit in
        // the column over it, and so all the way up, above the channel with
        // none.
        let high = |col: &[u8]| col[BINS - 40];
        assert!(high(spectra.column(1, 0, 2)) > high(spectra.column(1, 0, 5)) + 10);
        let top = lens.len() - 1;
        assert!(high(spectra.column(1, top, 0)) > high(spectra.column(0, top, 0)));
    }

    /// **The file is what the reader finds**: its bytes round-trip, the head
    /// says where every column is, and one of another analysis is refused.
    #[test]
    fn the_file_round_trips_and_its_head_finds_every_column() {
        let frames = 5 * COLUMN_FRAMES + 3;
        let spectra = summarize(&signal(frames, 2), 2);
        let bytes = spectra.to_bytes();
        assert_eq!(bytes.len() as u64, spectra.head.size());
        assert_eq!(Spectra::from_bytes(&bytes).unwrap(), spectra);
        let head = Head::parse(&bytes[..Head::BYTES]).unwrap();
        for c in 0..2 {
            for (l, &n) in head.lens.iter().enumerate() {
                for k in 0..n {
                    let at = head.offset(c, l, k) as usize;
                    assert_eq!(&bytes[at..at + BINS], spectra.column(c, l, k));
                }
            }
        }
        let mut other = bytes.clone();
        other[9] = 0; // the window, 1024 little-endian
        assert!(Head::parse(&other).is_err());
        assert!(Head::parse(&bytes[..10]).is_err());
    }

    #[test]
    fn the_summary_is_named_beside_the_peaks() {
        assert_eq!(beside_peaks("/w/take-1a.peaks"), "/w/take-1a.spectra");
        assert_eq!(beside_peaks("/w.d/r1"), "/w.d/r1.spectra");
        assert_eq!(beside_peaks("r1.peaks"), "r1.spectra");
        let own = Analysis::of(2048, 256, 4);
        assert_eq!(
            beside_peaks_of("/w/take-1a.peaks", own),
            "/w/take-1a.w2048h256s4b1.spectra"
        );
        assert_eq!(
            beside_peaks_of("/w/take-1a.peaks", Analysis::SUMMARY),
            beside_peaks("/w/take-1a.peaks")
        );
    }

    /// **An analysis of its own keeps every window**, a column each, in
    /// the shape it was asked in, and its file says which analysis it is.
    #[test]
    fn an_analysis_of_its_own_keeps_every_window() {
        let own = Analysis::of(512, 128, 4);
        let frames = 20_000;
        let samples = signal(frames, 1);
        let mut acc = Accumulator::of(own, 1);
        acc.set_channels(1);
        let mut columns = Vec::new();
        let mut done = |col: &[u8]| columns.extend_from_slice(col);
        for &x in &samples {
            acc.push(|_| x, &mut done);
        }
        acc.finish(&mut done);
        let spectra = Spectra::of_columns(own, frames, 1, &columns).expect("columns");
        assert_eq!(spectra.head.lens[0], own.windows(frames));
        let (taper, gain) = crate::analysis::stft::analysis_window_of(512, 4);
        let (mut w, mut s, mut m) = (vec![0.0; 512], vec![0.0; 256], vec![0.0; 256]);
        for k in [0, 7, 100] {
            let frame = &samples[k * 128..k * 128 + 512];
            column_into(frame, &taper, gain, &mut w, &mut s, &mut m);
            let want: Vec<u8> = m.iter().map(|x| quantize(*x)).collect();
            assert_eq!(spectra.column(0, 0, k), &want[..], "window {k}");
        }
        let bytes = spectra.to_bytes();
        let head = Head::parse(&bytes).unwrap();
        assert_eq!(head.analysis, own);
        assert_eq!(Spectra::from_bytes(&bytes).unwrap(), spectra);
        let negative = Analysis::of(512, 128, -1);
        assert_eq!(
            Head::parse(&Head::of_analysis(negative, frames, 1).to_bytes())
                .unwrap()
                .analysis,
            negative
        );
    }

    /// Pushing frames allocates nothing once built: it runs on the audio
    /// thread. (The engine's own test over the UGen guards it there.)
    #[test]
    fn a_channel_count_is_bounded_by_what_it_was_built_for() {
        let mut acc = Accumulator::new(2);
        acc.set_channels(9);
        assert_eq!(acc.channels(), 2);
    }

    /// A level is the mean power of the one below, as [`PowerMean`] folds
    /// it, whatever the pair of bytes, and its last column the one there is.
    #[test]
    fn a_level_is_the_mean_power_of_every_pair_of_bytes() {
        let mut mean = PowerMean::new(256);
        let every: Vec<u8> = (0..=255).collect();
        for first in 0..=255u8 {
            let below = [vec![first; 256], every.clone(), every.clone()].concat();
            let mut level = vec![0; 512];
            halve(&below, &mut level, 256);
            let mut folded = vec![0; 256];
            mean.clear();
            mean.add_bytes(&below[..256], 1.0, 1.0);
            mean.add_bytes(&every, 1.0, 1.0);
            mean.bytes_into(&mut folded);
            assert_eq!(level[..256], folded, "{first}");
            mean.clear();
            mean.add_bytes(&every, 1.0, 1.0);
            mean.bytes_into(&mut folded);
            assert_eq!(level[256..], folded, "the last alone");
        }
    }
}
