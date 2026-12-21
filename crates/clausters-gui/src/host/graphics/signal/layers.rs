//! Signal layer data is shared with applications; drawing stays in this host.

pub use clausters_apps::view::layers::{Domain, Layer, Paint, Stack, Vertical};

/// **The stack a trace draws over its samples**: the declared one, or, over
/// plain values, the same less the reconstruction, since values have no
/// band-limited signal between them, and a curve drawn there would invent
/// one ([`crate::host::widget::EditorProps::measures_values`]).
pub fn drawn_over(stack: &Stack, values: bool) -> std::borrow::Cow<'_, Stack> {
    if values {
        std::borrow::Cow::Owned(stack.without(Paint::Measure(
            crate::host::graphics::signal::trace::Measure::Signal,
        )))
    } else {
        std::borrow::Cow::Borrowed(stack)
    }
}

/// The default stack for this presentation.
pub fn of_presentation(p: Presentation) -> Stack {
    match p {
        Presentation::TimeFrequency => Stack::from_layers(vec![Layer::new(Paint::Spectrogram)]),
        _ => Stack::default(),
    }
}

/// What a signal element draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Presentation {
    /// Value against time -- the trace, whether navigable (the heavy waveform),
    /// static (a plot) or a triggered live window (a scope).
    #[default]
    Signal,
    /// Magnitude against frequency, in dB -- one analysis of a stored signal, or
    /// one per frame of a live one.
    Spectrum,
    /// Magnitude against time *and* frequency -- the STFT, drawn as a texture.
    TimeFrequency,
    /// The phase relationship of a stereo pair (the rotated Lissajous figure).
    Phase,
}
