//! **The plain values a widget's props are read into**, and the views draw
//! by: a label's alignment, a time ruler's unit, a ruler's side and a value
//! ruler's scale, a continuous control's range, a clip's window onto its
//! contents. Reading them from a props map is the tree's (`host::widget`'s
//! props); what they are is here, below every view that draws with one.

pub mod length;

use clausters_core::math::{fader, warp};
use length::TextSize;

/// Horizontal alignment of a `label`'s text inside its rect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

/// How an editor-grade view labels its time (x) ruler.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Ruler {
    /// Adaptive clock time (`h:mm:ss.mmm`), falling back to sample counts
    /// when no sample rate is known. The default.
    #[default]
    Time,
    /// Plain sample counts.
    Samples,
    /// Musical time on the client's beat grid: `bar:beat` labels from the
    /// `tempo`/`beat_at`/`quant` props (falls back to sample counts when no
    /// rate or tempo is known).
    Beats,
    /// Timecode, `HH:MM:SS:FF` at a frame rate
    /// (`clausters_core::timing::timecode`): `timecode_` and the rate's key,
    /// `timecode_25`, `timecode_29_97_drop`.
    Timecode(clausters_core::timing::timecode::FrameRate),
    /// No ruler strip at all.
    Off,
}

/// **Which side of a ruler strip its marks sit on** -- the side the content it
/// rules is on, which is the only thing that decides it.
///
/// A tick and the pixel it names have to be adjacent, so a ruler above a stack
/// of lanes draws along its **bottom** edge (`Down`: the content is down there)
/// and one below the stack draws along its **top** (`Up`). Put the marks on
/// the far edge instead and the label sits between the tick and the thing the
/// tick points at, which is how a ruler comes to be read one row off.
///
/// Only the document knows where it put the strip, so this is a prop
/// (`dir: "down" | "up" | "left" | "right"`) rather than something the host
/// infers.
///
/// **The four are one rule on two axes.** A value ruler is the time ruler
/// turned on its side: one beside a view's left edge has the view on its
/// right and draws its marks along its right edge (`Right`, what a view's
/// own value strip always is), and one standing on the view's right is its
/// mirror (`Left`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulerDir {
    /// The content is **below** the strip: marks along its bottom edge.
    Down,
    /// The content is **above** the strip: marks along its top edge. What an
    /// inline strip reserved under a view's body always is.
    Up,
    /// The content is **left** of the strip: marks along its left edge, the
    /// labels beyond them. A value ruler standing on a view's right.
    Left,
    /// The content is **right** of the strip: marks along its right edge,
    /// the labels before them. What a view's own value strip, reserved left
    /// of its body, always is.
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulerY {
    /// No vertical ruler strip.
    Off,
    /// Normalized amplitude in [-1, 1] (the waveform default).
    Norm,
    /// dBFS (0 at full scale, symmetric about the zero line).
    Db,
    /// Integer sample values at the `bit_depth` prop's resolution.
    Bits,
    /// Amplitude as a 0-100% proportion of full scale.
    Percent,
    /// Frequency in hertz (the spectrogram default).
    Hz,
    /// **The element's own value range** (`min`/`max`), on the plain 1-2-5
    /// ladder -- beats per minute, a cutoff, a pan position, a controller.
    ///
    /// The other units are all *amplitude* or *frequency*, and they are units
    /// of full scale: a rung at -6 dB or at 2^15 says nothing over `[30, 90]`.
    /// This one names no unit at all, which is the point -- a break-point
    /// function's values are its parameter's, and only the element knows what
    /// they mean.
    Value,
}

/// **The law a control's travel follows** (the `warp` prop).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Warp {
    /// The bend of `curve`, linear at zero. The default.
    #[default]
    Curve,
    /// `"exp"`: equal travel is an equal **ratio**, what a frequency or a
    /// time wants, through the core's `exp_unit`/`exp_value` pair. It holds
    /// only over a positive range: one that touches zero has no ratios.
    Ratios,
    /// `"fader"`: a gain, travelled by a mixing fader's law
    /// ([`clausters_core::math::fader`]) and **read and typed in decibels**.
    /// It holds over a range from silence, zero, up to a gain.
    Fader,
}

impl Warp {
    /// The law a `warp` prop names; any other name is the plain travel.
    pub(crate) fn from_name(name: &str) -> Warp {
        match name {
            "exp" => Warp::Ratios,
            "fader" => Warp::Fader,
            _ => Warp::Curve,
        }
    }

    /// **The law as `lo..hi` has it**: ratios over a positive range, a
    /// fader's from zero up, and the plain travel for a range with neither.
    pub(crate) fn over(self, lo: f32, hi: f32) -> Warp {
        match self {
            Warp::Ratios if lo > 0.0 && hi > 0.0 => Warp::Ratios,
            Warp::Fader if lo == 0.0 && hi > 0.0 => Warp::Fader,
            _ => Warp::Curve,
        }
    }

    /// Where `value` stands in `lo..hi`, from 0 to 1: a control's handle and
    /// a curve's point alike. `curve` bends the plain travel.
    pub(crate) fn unit(self, value: f32, lo: f32, hi: f32, curve: f32) -> f32 {
        match self.over(lo, hi) {
            Warp::Ratios => warp::exp_unit(value, lo, hi),
            Warp::Fader => fader::fader_unit(value, hi),
            Warp::Curve => warp::curve_unit(value, lo, hi, curve),
        }
        .clamp(0.0, 1.0)
    }

    /// The value at `t` of the way along `lo..hi`, the inverse of
    /// [`unit`](Self::unit).
    pub(crate) fn value(self, t: f32, lo: f32, hi: f32, curve: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self.over(lo, hi) {
            Warp::Ratios => warp::exp_value(t, lo, hi),
            Warp::Fader => fader::fader_value(t, hi),
            Warp::Curve => warp::curve_value(t, lo, hi, curve),
        }
    }
}

/// The shared payload of the continuous controls (`slider`/`knob`/`number`): a
/// value clamped to a range, with an optional label -- plus the two rules that
/// say *how* the handle's travel becomes that value, the **curve** it is read
/// along and the **step** it lands on.
#[derive(Debug, Clone)]
pub struct Range {
    pub value: f32,
    pub min: f32,
    pub max: f32,
    /// The bend of the axis between `min` and `max`: `0` is linear, negative
    /// spends most of the range on the first half of the travel, positive on
    /// the last half -- which is the fine-at-the-bottom feel a frequency or an
    /// amplitude control wants. It is
    /// [`clausters_core::math::warp`]'s curve -- the same one an envelope segment and
    /// a client's `lincurve` run -- so a control does not feel one way here and
    /// another where the value was computed.
    pub curve: f32,
    /// The law of the travel (the `warp` prop), which wins over `curve` where
    /// the range has it.
    pub warp: Warp,
    /// The grid a **drag** lands on, in the value's own units: `0` is
    /// continuous, `1` over `0..127` is the integers `\midinote` wants, and a
    /// Faust parameter arrives with the one its `hslider` declared. A value the
    /// script *sends* is drawn as sent -- the step is a rule about the hand, not
    /// a constraint on the document.
    pub step: f32,
    /// **The value a double click puts back** (the `default` prop): a
    /// fader's unity, a pan's centre. `None` where the script named none, and
    /// a double click then does what a press does.
    pub default: Option<f32>,
    /// **The control bus that drives what the control shows**, as its
    /// parameter says: while no hand holds the control it stands where the
    /// bus is, read each frame as a meter reads one -- a fader over a
    /// parameter a curve drives. `None` for a control that shows only what it
    /// is sent.
    pub reads: Option<i32>,
    /// What the value is written with after it (the `suffix` prop), and may be
    /// typed with: `x` for a ratio. A level in decibels has none.
    pub suffix: String,
    pub label: Option<String>,
    /// The glyph scale the control's label and value read-out draw at.
    pub text_size: TextSize,
}

/// **The window a placement shows of the data behind it**: where in the source
/// its own time zero reads, and what happens where the window runs off the
/// samples.
///
/// This is what makes a clip *a view of the data* rather than a rectangle the
/// samples are stretched into. A clip is a window onto a segment of a
/// buffer -- the memory-view idea, and the reason trimming one hides samples
/// instead of squeezing them: shortening the window leaves the samples
/// exactly as it is and shows less of it, and lengthening it again brings the
/// hidden samples back. Splitting a clip in two is the same statement twice,
/// with two windows over one source.
///
/// One timeline sample is one source frame, deliberately: making it anything
/// else is a **time stretch**, which resamples or re-synthesizes the samples
/// and is a rendering rather than a placement. [`fit`](Self::fit) is where that
/// will land when it exists, and until then it is what a picture deliberately
/// scaled into its rectangle asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceWindow {
    /// The source frame this placement's time zero reads (`start`). Negative
    /// values are as meaningful as positive ones on a **looping** window: they
    /// are the tail of the iteration before this one.
    pub start: f64,
    /// Whether the window **wraps** around the samples: past the end it
    /// begins again, and before the beginning it shows the samples' own tail
    /// -- which is what stretching an edge past the source means when a loop is
    /// what the placement is. Off, the window shows the samples where it has
    /// any and nothing where it has none.
    pub looping: bool,
    /// Whether the samples are **fitted** to the placement's span instead of
    /// read frame for sample -- the picture a time stretch would produce,
    /// which nothing here produces yet. Off by default: an edge drag is a trim.
    pub fit: bool,
    /// **How many frames of the source one unit of the placement's time is.**
    ///
    /// One, for every source whose samples were written at the rate the
    /// placement is measured in -- which is why it is a ratio and not two
    /// rates: the drawing never needs to know either one. A 44.1 kHz take
    /// placed on a 48 kHz axis reads `0.91875`, and a box whose region asks to
    /// be played at double speed reads twice whatever that is. It is the same
    /// product the reader that sounds crosses its phase by
    /// (`clausters_core::graphs::mixer`, `BufRateScale(buf) * rate`), so the picture
    /// and the sound follow one number.
    ///
    /// Not to be confused with [`fit`](Self::fit), which is not a ratio at all:
    /// a fitted window scales the *whole* source into the span however long
    /// either is.
    pub rate: f64,
}

impl Default for SourceWindow {
    fn default() -> Self {
        Self {
            start: 0.0,
            looping: false,
            fit: false,
            rate: 1.0,
        }
    }
}
