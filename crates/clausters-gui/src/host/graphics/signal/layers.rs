//! Signal layer data is shared with applications; drawing stays in this host.

pub use clausters_apps::view::layers::{Domain, Layer, Paint, Stack, Vertical};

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
