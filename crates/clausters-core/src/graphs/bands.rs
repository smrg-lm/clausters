//! **An equalizer's bands**: which of a def's controls are a band's frequency,
//! gain and width, where each band stands, and what they do together to every
//! frequency.
//!
//! A def says it control by control, in the `band` of a control's display
//! ([`ControlDisplay::band`](super::node_editor::ControlDisplay::band)): the
//! band's name and what the control is of it, `"low freq low_shelf"`,
//! `"low gain"`. The same text in every family: beside a SynthDef's control, in
//! a FaustDef's metadata (`[band:low freq low_shelf]`). An equalizer that
//! declares nothing, a plugin's above all, is read by its controls' names
//! ([`of_controls`]).
//!
//! What is drawn is the response of the sections the server's own filters
//! compute ([`crate::dsp::biquad`]), from the values and not from the sound: a
//! def whose bands are other filters has its curve drawn as if they were these.

use serde::{Deserialize, Serialize};

use super::node_editor::Control;
use crate::dsp::biquad::{Biquad, SvfMode};

/// **What a band does** to the frequencies around its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// Raises or lowers what is around it.
    #[default]
    Peak,
    /// Raises or lowers all that is below it.
    LowShelf,
    /// Raises or lowers all that is above it.
    HighShelf,
    /// Lets through what is below it.
    LowPass,
    /// Lets through what is above it.
    HighPass,
    /// Lets through what is around it.
    BandPass,
    /// Takes out what is around it.
    Notch,
    /// The server's `MidEQ`: a peak whose cut is not the mirror of its boost.
    Mid,
}

impl Shape {
    /// Every shape with its word, in the order a control that chooses one by
    /// number counts them.
    pub const ALL: [(Shape, &'static str); 8] = [
        (Shape::Peak, "peak"),
        (Shape::LowShelf, "low_shelf"),
        (Shape::HighShelf, "high_shelf"),
        (Shape::LowPass, "low_pass"),
        (Shape::HighPass, "high_pass"),
        (Shape::BandPass, "band_pass"),
        (Shape::Notch, "notch"),
        (Shape::Mid, "mid"),
    ];

    /// The shape called `word`.
    pub fn named(word: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, w)| *w == word).map(|(s, _)| *s)
    }

    /// The shape a plugin's list calls `label`.
    fn labelled(label: &str) -> Option<Self> {
        let words = words(label);
        let has = |any: &[&str]| words.iter().any(|w| any.contains(&w.as_str()));
        let low = has(&["low", "lo", "ls", "lp", "lowshelf", "lowpass"]);
        let high = has(&["high", "hi", "hs", "hp", "highshelf", "highpass"]);
        let shelf = has(&["shelf", "shelving", "ls", "hs", "lowshelf", "highshelf"]);
        // a cut is named for what it takes: a low cut lets the high pass
        let cut = has(&["cut"]);
        let pass = has(&["pass", "lp", "hp", "lowpass", "highpass"]);
        match () {
            () if has(&["notch"]) => Some(Shape::Notch),
            () if has(&["bandpass", "bp"]) || (pass && has(&["band"])) => Some(Shape::BandPass),
            () if shelf && low => Some(Shape::LowShelf),
            () if shelf && high => Some(Shape::HighShelf),
            () if (pass && low) || (cut && high) => Some(Shape::LowPass),
            () if (pass && high) || (cut && low) => Some(Shape::HighPass),
            () if has(&["peak", "bell", "peaking", "parametric"]) => Some(Shape::Peak),
            () => None,
        }
    }

    /// Whether a gain moves it: a filter that only lets through has none.
    pub fn has_gain(self) -> bool {
        matches!(
            self,
            Shape::Peak | Shape::LowShelf | Shape::HighShelf | Shape::Mid
        )
    }

    /// How sharp one is whose def has no control for it.
    fn natural_q(self) -> f64 {
        match self {
            Shape::Peak | Shape::BandPass | Shape::Notch | Shape::Mid => 1.0,
            _ => std::f64::consts::FRAC_1_SQRT_2,
        }
    }
}

/// **What a control of a band's width is measured in.**
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Width {
    /// The quality: the frequency over the bandwidth.
    #[default]
    Q,
    /// Its reciprocal, as the server's filters take it.
    Rq,
    /// The bandwidth, in octaves.
    Octaves,
    /// A shelf's slope, the reciprocal of `S`: `BLowShelf`'s and
    /// `BHiShelf`'s `rs`.
    #[serde(rename = "rs")]
    Slope,
}

/// The sharpest and the widest a band is drawn or set.
const Q: (f64, f64) = (0.05, 100.0);

impl Width {
    /// The quality a width of `value` is, for a band of `gain` decibels.
    fn to_q(self, value: f64, gain: f64) -> f64 {
        let q = match self {
            Width::Q => value,
            Width::Rq => 1.0 / value.max(1e-6),
            Width::Octaves => 0.5 / (std::f64::consts::LN_2 * 0.5 * value.max(1e-6)).sinh(),
            Width::Slope => ((value - 1.0) * steepness(gain) + 2.0)
                .max(1e-6)
                .sqrt()
                .recip(),
        };
        q.clamp(Q.0, Q.1)
    }

    /// The width a quality is, for a band of `gain` decibels.
    fn of_q(self, q: f64, gain: f64) -> f64 {
        match self {
            Width::Q => q,
            Width::Rq => 1.0 / q,
            Width::Octaves => 2.0 * (0.5 / q).asinh() / std::f64::consts::LN_2,
            Width::Slope => slope(q, gain),
        }
    }
}

/// `A + 1/A`, where `A` is the shelf's middle gain: what its slope is
/// weighed by.
fn steepness(gain: f64) -> f64 {
    let a = 10f64.powf(gain * 0.025);
    a + 1.0 / a
}

/// The `rs` of a shelf of quality `q`.
fn slope(q: f64, gain: f64) -> f64 {
    1.0 + (1.0 / (q * q) - 2.0) / steepness(gain)
}

/// **What a control is of its band.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Its frequency, in Hz.
    Freq,
    /// Its gain, in dB.
    Gain,
    /// Its width.
    Width(Width),
    /// Which [`Shape`] it is, by number.
    Shape,
    /// Whether it does anything.
    On,
}

/// The words a declaration names each part by.
const PARTS: [(&str, Part); 8] = [
    ("freq", Part::Freq),
    ("gain", Part::Gain),
    ("q", Part::Width(Width::Q)),
    ("rq", Part::Width(Width::Rq)),
    ("octaves", Part::Width(Width::Octaves)),
    ("rs", Part::Width(Width::Slope)),
    ("shape", Part::Shape),
    ("on", Part::On),
];

/// **A declaration read**: the band's name, what the control is of it and,
/// where it says one, the band's shape.
pub fn declared(text: &str) -> Result<(&str, Part, Option<Shape>), String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let (name, part, shape) = match words[..] {
        [name, part] => (name, part, None),
        [name, part, shape] => (name, part, Some(shape)),
        _ => {
            return Err(format!(
                "a control's band is a name, a part and at most a shape, not {text:?}"
            ));
        }
    };
    let list = |words: Vec<&str>| words.join(", ");
    let part = PARTS
        .iter()
        .find(|(word, _)| *word == part)
        .map(|(_, part)| *part)
        .ok_or_else(|| {
            let known = list(PARTS.iter().map(|(word, _)| *word).collect());
            format!("a band has no {part:?}: its parts are {known}")
        })?;
    let shape = match shape {
        None => None,
        Some(word) => Some(Shape::named(word).ok_or_else(|| {
            let known = list(Shape::ALL.iter().map(|(_, word)| *word).collect());
            format!("no band is a {word:?}: a shape is {known}")
        })?),
    };
    Ok((name, part, shape))
}

/// **A band as a view draws it and a hand moves it**: where its controls
/// stand, each in its own unit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Band {
    /// What it is called.
    pub name: String,
    /// Its frequency, in Hz.
    pub freq: f64,
    /// Its gain, in dB; `None` for one with no control of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gain: Option<f64>,
    /// Its width, in `unit`; `None` for one with no control of it, which has
    /// the width its shape has by nature.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// What `width` is measured in.
    pub unit: Width,
    pub shape: Shape,
    /// Whether it does anything.
    pub on: bool,
    /// How far each of the three goes.
    pub freq_range: [f64; 2],
    pub gain_range: [f64; 2],
    pub width_range: [f64; 2],
    /// The shape each step of the control that chooses it is, for one with
    /// such a control.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<Shape>,
}

impl Default for Band {
    /// A peak that does nothing, over all it may be.
    fn default() -> Self {
        Self {
            name: String::new(),
            freq: 1000.0,
            gain: None,
            width: None,
            unit: Width::Q,
            shape: Shape::Peak,
            on: true,
            freq_range: [20.0, 20_000.0],
            gain_range: [-24.0, 24.0],
            width_range: [Q.0, Q.1],
            shapes: Vec::new(),
        }
    }
}

/// `value` in `range`, whichever way round it is stated.
fn held(value: f64, [a, b]: [f64; 2]) -> f64 {
    value.max(a.min(b)).min(a.max(b))
}

impl Band {
    /// The gain it has: none for a shape no gain moves.
    pub fn db(&self) -> f64 {
        self.gain.filter(|_| self.shape.has_gain()).unwrap_or(0.0)
    }

    /// How sharp it is.
    pub fn q(&self) -> f64 {
        self.width
            .map_or(self.shape.natural_q(), |w| self.unit.to_q(w, self.db()))
    }

    /// What `part` stands at, as its control says it: the switch one or zero,
    /// the shape its step.
    pub fn worth(&self, part: &str) -> Option<f64> {
        match part {
            "freq" => Some(self.freq),
            "gain" => self.gain,
            "width" => self.width,
            "on" => Some(f64::from(u8::from(self.on))),
            "shape" => self
                .shapes
                .iter()
                .position(|s| *s == self.shape)
                .map(|at| at as f64),
            _ => None,
        }
    }

    /// **`part` put at `value`**, held to its range. A part it has no control
    /// of, or a step that is no shape, moves nothing.
    pub fn put(&mut self, part: &str, value: f64) {
        match part {
            _ if !value.is_finite() => {}
            "freq" => self.freq = held(value, self.freq_range),
            "gain" if self.gain.is_some() => self.gain = Some(held(value, self.gain_range)),
            "width" if self.width.is_some() => self.width = Some(held(value, self.width_range)),
            "on" => self.on = value >= 0.5,
            "shape" => {
                let step = value.round().max(0.0) as usize;
                self.shape = self.shapes.get(step).copied().unwrap_or(self.shape);
            }
            _ => {}
        }
    }

    /// **As much sharper as `by`**, a ratio of its quality, in the unit its
    /// width is measured in.
    pub fn sharpen(&mut self, by: f64) {
        let q = (self.q() * by).clamp(Q.0, Q.1);
        let width = self.unit.of_q(q, self.db());
        self.put("width", width);
    }

    /// The section it is at `sr`.
    fn section(&self, sr: f64) -> Biquad {
        let (q, gain) = (self.q(), self.db());
        let rq = 1.0 / q;
        let (mode, rq) = match self.shape {
            Shape::Peak => (SvfMode::BPeakEq, rq),
            Shape::LowShelf => (SvfMode::BLowShelf, slope(q, gain)),
            Shape::HighShelf => (SvfMode::BHiShelf, slope(q, gain)),
            Shape::LowPass => (SvfMode::BLowPass, rq),
            Shape::HighPass => (SvfMode::BHiPass, rq),
            Shape::BandPass => (SvfMode::Bp, rq),
            Shape::Notch => (SvfMode::Notch, rq),
            Shape::Mid => (SvfMode::MidEq, rq),
        };
        Biquad::scsynth(mode, self.freq, rq, gain, sr)
    }
}

/// **What several bands do together**, one after another.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Response {
    sections: Vec<Biquad>,
    sr: f64,
}

impl Response {
    /// The ones of `bands` that are on, at `sr`.
    pub fn new<'a>(bands: impl IntoIterator<Item = &'a Band>, sr: f64) -> Self {
        let on = bands.into_iter().filter(|b| b.on);
        Self {
            sections: on.map(|b| b.section(sr)).collect(),
            sr,
        }
    }

    /// The gain at `freq`, in dB.
    pub fn db(&self, freq: f64) -> f64 {
        let freq = freq.clamp(0.0, self.sr * 0.5);
        let each = self.sections.iter().map(|s| s.magnitude(freq, self.sr));
        20.0 * each.product::<f64>().max(1e-12).log10()
    }
}

/// **A band of a def**: which of its controls are what of it, by their place
/// in the list it was read from.
#[derive(Clone, Debug, PartialEq)]
pub struct Controls {
    /// What the band is called.
    pub name: String,
    /// Each part it has a control of.
    parts: Vec<(Part, usize)>,
    /// Its shape, where no control chooses it.
    shape: Shape,
}

impl Part {
    /// What [`Band::put`] and a view's report call it.
    fn word(self) -> &'static str {
        match self {
            Part::Freq => "freq",
            Part::Gain => "gain",
            Part::Width(_) => "width",
            Part::Shape => "shape",
            Part::On => "on",
        }
    }
}

impl Controls {
    /// **The controls it is made of**: each part, as [`Band::put`] names it,
    /// and the control's place.
    pub fn parts(&self) -> impl Iterator<Item = (&'static str, usize)> {
        self.parts.iter().map(|(part, at)| (part.word(), *at))
    }

    /// The place of the control of `part`, by the word [`Self::parts`] says.
    pub fn control(&self, part: &str) -> Option<usize> {
        self.parts().find(|(word, _)| *word == part).map(|p| p.1)
    }

    /// **The band as it stands**, `value` saying what each of `controls` is at.
    pub fn band(&self, controls: &[Control], value: &dyn Fn(&Control) -> f64) -> Band {
        let mut band = Band {
            name: self.name.clone(),
            shape: self.shape,
            ..Band::default()
        };
        for (part, at) in &self.parts {
            let c = &controls[*at];
            let (lo, hi, _) = c.range();
            let now = value(c);
            match part {
                Part::Freq => {
                    band.freq_range = [lo, hi];
                    band.freq = now;
                }
                Part::Gain => {
                    band.gain_range = [lo, hi];
                    band.gain = Some(now);
                }
                Part::Width(unit) => {
                    band.width_range = [lo, hi];
                    band.unit = *unit;
                    band.width = Some(now);
                }
                Part::On => band.on = now >= 0.5,
                Part::Shape => {
                    band.shapes = match c.labels.len() {
                        0 => Shape::ALL.map(|(shape, _)| shape).to_vec(),
                        _ => {
                            let named = |label: &String| Shape::labelled(label);
                            let steps = c.labels.iter();
                            steps.map(|l| named(l).unwrap_or(self.shape)).collect()
                        }
                    };
                    // a list's steps go evenly over its range
                    let last = band.shapes.len().saturating_sub(1).max(1) as f64;
                    let step = if c.labels.len() > 1 && hi > lo {
                        (now - lo) / (hi - lo) * last
                    } else {
                        now - lo
                    };
                    band.put("shape", step);
                }
            }
        }
        band
    }
}

/// The words of a name, apart where the letters change to digits as well:
/// `"Band1 Freq"` is `band`, `1`, `freq`.
fn words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut last = None;
    for c in name.chars() {
        let kind = c.is_alphanumeric().then(|| c.is_ascii_digit());
        if let Some(digit) = kind {
            if last != Some(digit) {
                out.push(String::new());
            }
            out.last_mut()
                .expect("a word was begun")
                .extend(c.to_lowercase());
        }
        last = kind;
    }
    out
}

/// **What a control's name says it is of a band**, and what is left of the
/// name, which is the band's: `"Band 1 Freq"` is the frequency of `band 1`.
/// `None` for a control that names no part, or whose range is no part's: a
/// frequency reaches past 100 Hz and a gain goes both ways from zero, so a
/// plugin whose parameters all go from 0 to 1 says no bands.
fn by_name(c: &Control) -> Option<(String, Part)> {
    let all = words(c.label());
    let (lo, hi, _) = c.range();
    let part = |word: &str| match word {
        "freq" | "frequency" | "cutoff" if hi > 100.0 => Some(Part::Freq),
        "gain" | "db" | "boost" if lo < 0.0 && hi > 0.0 => Some(Part::Gain),
        "q" | "resonance" | "reso" => Some(Part::Width(Width::Q)),
        "rq" => Some(Part::Width(Width::Rq)),
        "rs" => Some(Part::Width(Width::Slope)),
        "bw" | "bandwidth" | "octaves" => Some(Part::Width(Width::Octaves)),
        "type" | "shape" | "mode" if !c.labels.is_empty() => Some(Part::Shape),
        "on" | "enable" | "enabled" | "active" => Some(Part::On),
        _ => None,
    };
    let at = all.iter().rposition(|w| part(w).is_some())?;
    let key: Vec<&str> = std::iter::once(c.group.as_str())
        .filter(|group| !group.is_empty())
        .chain(
            all.iter()
                .enumerate()
                .filter(|(i, _)| *i != at)
                .map(|(_, w)| w.as_str()),
        )
        .collect();
    Some((key.join(" ").to_lowercase(), part(&all[at])?))
}

/// **The bands of a def of `controls`**, in the order their frequencies are
/// declared. What the controls declare ([`declared`]) is all there is to say
/// where any of them declares something; else, for a def tagged as an
/// equalizer (`eq`), what their names say: a frequency and a gain of one name
/// are a band, and a shelf where that name is `low` or `high` alone and has no
/// width of its own.
pub fn of_controls(controls: &[Control], eq: bool) -> Vec<Controls> {
    let offered = |c: &Control| c.editable();
    let says = |c: &Control| -> Option<(String, Part, Option<Shape>)> {
        let (name, part, shape) = declared(c.display.band.as_deref()?).ok()?;
        Some((name.to_string(), part, shape))
    };
    let any = controls.iter().any(|c| says(c).is_some());
    let read: Vec<(usize, String, Part, Option<Shape>)> = controls
        .iter()
        .enumerate()
        .filter(|(_, c)| offered(c))
        .filter_map(|(at, c)| {
            if any {
                let (name, part, shape) = says(c)?;
                return Some((at, name, part, shape));
            }
            let (name, part) = by_name(c).filter(|_| eq)?;
            Some((at, name, part, None))
        })
        .collect();
    let mut bands: Vec<Controls> = Vec::new();
    for (_, name, ..) in read.iter().filter(|(_, _, part, _)| *part == Part::Freq) {
        if bands.iter().any(|b| b.name == *name) {
            continue;
        }
        let mine = || read.iter().filter(|(_, of, ..)| of == name);
        // the first control that says a part is it
        let mut parts: Vec<(Part, usize)> = Vec::new();
        for (at, _, part, _) in mine() {
            if parts.iter().all(|(p, _)| p.word() != part.word()) {
                parts.push((*part, *at));
            }
        }
        let has = |word: &str| parts.iter().any(|(part, _)| part.word() == word);
        let stated = mine().find_map(|(_, _, _, shape)| *shape);
        let guessed = match name.as_str() {
            "low" if !any && !has("width") => Shape::LowShelf,
            "high" if !any && !has("width") => Shape::HighShelf,
            _ => Shape::Peak,
        };
        let gains = has("gain");
        let band = Controls {
            name: name.clone(),
            parts,
            shape: stated.unwrap_or(guessed),
        };
        // by its name alone, a frequency is a band where it has a gain
        if any || gains {
            bands.push(band);
        }
    }
    bands
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphs::node_editor::ControlDisplay;
    use std::f64::consts::FRAC_1_SQRT_2;

    const SR: f64 = 48_000.0;

    fn control(name: &str, default: f64, range: (f64, f64), band: Option<&str>) -> Control {
        Control {
            display: ControlDisplay {
                min: Some(range.0),
                max: Some(range.1),
                band: band.map(str::to_string),
                ..ControlDisplay::default()
            },
            ..Control::new(name, default)
        }
    }

    fn point(shape: Shape, freq: f64, gain: f64, q: f64) -> Band {
        Band {
            freq,
            gain: Some(gain),
            width: Some(q),
            shape,
            ..Band::default()
        }
    }

    fn near(a: f64, b: f64, by: f64) {
        assert!((a - b).abs() <= by, "{a} against {b}");
    }

    /// **Each shape does at its frequency and at the ends what it is named
    /// for**: a peak its gain at its frequency and nothing far from it, a
    /// shelf its gain on its side and half of it at its frequency, a filter
    /// that lets through 3 dB less there at the quality it has by nature.
    #[test]
    fn each_shape_is_what_its_name_says() {
        let db = |p: &Band, freq: f64| Response::new([p], SR).db(freq);
        for shape in [Shape::Peak, Shape::Mid] {
            let p = point(shape, 1000.0, 9.0, 2.0);
            near(db(&p, 1000.0), 9.0, 0.01);
            near(db(&p, 20.0), 0.0, 0.05);
            near(db(&p, 23_000.0), 0.0, 0.05);
        }
        let low = point(Shape::LowShelf, 300.0, -12.0, FRAC_1_SQRT_2);
        near(db(&low, 10.0), -12.0, 0.05);
        near(db(&low, 300.0), -6.0, 0.05);
        near(db(&low, 15_000.0), 0.0, 0.05);
        let high = point(Shape::HighShelf, 3000.0, 6.0, FRAC_1_SQRT_2);
        near(db(&high, 20.0), 0.0, 0.05);
        near(db(&high, 3000.0), 3.0, 0.05);
        near(db(&high, 22_000.0), 6.0, 0.05);
        for shape in [Shape::LowPass, Shape::HighPass] {
            let q = shape.natural_q();
            near(db(&point(shape, 1000.0, 0.0, q), 1000.0), -3.01, 0.05);
        }
        assert!(db(&point(Shape::LowPass, 1000.0, 0.0, 0.7), 8000.0) < -30.0);
        assert!(db(&point(Shape::HighPass, 1000.0, 0.0, 0.7), 125.0) < -30.0);
        near(
            db(&point(Shape::BandPass, 1000.0, 0.0, 2.0), 1000.0),
            0.0,
            0.01,
        );
        assert!(db(&point(Shape::Notch, 1000.0, 0.0, 2.0), 1000.0) < -60.0);
    }

    /// **Bands one after another add their decibels**, and one that is off
    /// does nothing.
    #[test]
    fn a_response_is_the_bands_that_are_on() {
        let a = point(Shape::Peak, 500.0, 6.0, 1.0);
        let b = point(Shape::Peak, 700.0, -4.0, 1.0);
        let alone = |p: &Band| Response::new([p], SR).db(600.0);
        near(
            Response::new([&a, &b], SR).db(600.0),
            alone(&a) + alone(&b),
            1e-9,
        );
        let off = Band { on: false, ..b };
        near(Response::new([&a, &off], SR).db(600.0), alone(&a), 1e-12);
        near(Response::new([], SR).db(600.0), 0.0, 1e-12);
    }

    /// **A width says the same quality in any unit**, there and back.
    #[test]
    fn a_width_is_read_and_set_in_its_unit() {
        for width in [Width::Q, Width::Rq, Width::Octaves, Width::Slope] {
            for gain in [-12.0, 0.0, 7.0] {
                for q in [0.4, FRAC_1_SQRT_2, 3.0] {
                    near(width.to_q(width.of_q(q, gain), gain), q, 1e-9);
                }
            }
        }
        near(
            Width::Octaves.to_q(1.0, 0.0),
            std::f64::consts::SQRT_2,
            1e-3,
        );
        near(
            Width::Slope.to_q(1.0, 9.0),
            std::f64::consts::FRAC_1_SQRT_2,
            1e-9,
        );
    }

    /// **A declaration is a band's name, a part and at most a shape**, and
    /// one that is not says what it could have been.
    #[test]
    fn a_declaration_is_read_or_refused_with_why() {
        assert_eq!(
            declared("low freq low_shelf"),
            Ok(("low", Part::Freq, Some(Shape::LowShelf)))
        );
        assert_eq!(declared("1 rq"), Ok(("1", Part::Width(Width::Rq), None)));
        assert!(declared("low").is_err());
        assert!(declared("low pitch").unwrap_err().contains("octaves"));
        assert!(declared("low freq hill").unwrap_err().contains("notch"));
        for (shape, word) in Shape::ALL {
            assert_eq!(serde_json::to_value(shape).unwrap(), word);
        }
    }

    /// **A def that declares its bands has those and no others**, wherever its
    /// controls stand; a hand's move sets what moved, in each control's own
    /// unit and range.
    #[test]
    fn declared_bands_are_read_and_moved() {
        let controls = [
            control("bodygain", 3.0, (-24.0, 24.0), Some("body gain")),
            control("mix", 1.0, (0.0, 1.0), None),
            control("bodyfreq", 800.0, (20.0, 20_000.0), Some("body freq")),
            control("bodyrq", 0.5, (0.1, 2.0), Some("body rq")),
            control("lofreq", 60.0, (20.0, 400.0), Some("low freq high_pass")),
        ];
        let bands = of_controls(&controls, false);
        let names: Vec<&str> = bands.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["body", "low"]);
        let default = |c: &Control| c.default;
        let mut body = bands[0].band(&controls, &default);
        assert_eq!(
            (body.freq, body.gain, body.width),
            (800.0, Some(3.0), Some(0.5))
        );
        assert_eq!((body.shape, body.q()), (Shape::Peak, 2.0));
        let low = bands[1].band(&controls, &default);
        assert_eq!(
            (low.shape, low.gain, low.db()),
            (Shape::HighPass, None, 0.0)
        );
        let parts: Vec<_> = bands[0].parts().collect();
        assert_eq!(parts, [("gain", 0), ("freq", 2), ("width", 3)]);
        assert_eq!(bands[1].control("gain"), None);

        body.put("freq", 5.0);
        body.put("gain", 40.0);
        assert_eq!((body.freq, body.gain), (20.0, Some(24.0)), "to its range");
        body.sharpen(2.0);
        near(body.worth("width").unwrap(), 0.25, 1e-12);
        body.sharpen(100.0);
        near(body.worth("width").unwrap(), 0.1, 1e-12);
        let mut low = low;
        low.put("gain", 6.0);
        low.sharpen(2.0);
        assert_eq!((low.gain, low.width), (None, None), "it has no control");
    }

    /// **An equalizer that declares nothing is read by its controls' names**,
    /// a group's among them, its list saying the shape; parameters of 0 to 1
    /// say none, and a def that is no equalizer is not read so.
    #[test]
    fn an_equalizer_is_read_by_its_names() {
        let of = |name: &str, default: f64, range: (f64, f64)| control(name, default, range, None);
        let kind = Control {
            labels: ["Bell", "Low Cut", "High Shelf"].map(String::from).to_vec(),
            ..of("Band 1 Type", 1.0, (0.0, 2.0))
        };
        let controls = [
            of("Band 1 Freq", 200.0, (20.0, 20_000.0)),
            of("Band 1 Gain", 2.0, (-18.0, 18.0)),
            of("Band 1 Q", 0.9, (0.1, 10.0)),
            of("Band 1 On", 1.0, (0.0, 1.0)),
            kind,
            of("Low Frequency", 90.0, (20.0, 400.0)),
            of("Low Gain", -3.0, (-12.0, 12.0)),
            of("Output Gain", 0.0, (-12.0, 12.0)),
            of("Sweep Freq", 1.0, (20.0, 20_000.0)),
        ];
        let bands = of_controls(&controls, true);
        let names: Vec<&str> = bands.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["band 1", "low"], "a frequency with no gain is none");
        let default = |c: &Control| c.default;
        let mut one = bands[0].band(&controls, &default);
        assert_eq!((one.shape, one.db(), one.q()), (Shape::HighPass, 0.0, 0.9));
        assert_eq!(one.worth("shape"), Some(1.0));
        one.put("shape", 2.0);
        assert_eq!((one.shape, one.db()), (Shape::HighShelf, 2.0));
        let low = bands[1].band(&controls, &default);
        assert_eq!((low.shape, low.db()), (Shape::LowShelf, -3.0));
        assert!(of_controls(&controls, false).is_empty());

        let unit = [
            of("Band 1 Freq", 0.5, (0.0, 1.0)),
            of("Band 1 Gain", 0.5, (0.0, 1.0)),
        ];
        assert!(of_controls(&unit, true).is_empty());
    }
}
