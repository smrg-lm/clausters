//! **What a placement does to the level of the samples it shows**, read per
//! column: a box's fades, its level and the curve that drives its gain.
//!
//! A box of samples is drawn at the level it sounds at, so the picture is the
//! take times what the box does to it. That product is taken **per column**,
//! on the column the renderer already read ([`super::trace::draw_channel`]):
//! one evaluation of the envelope at the column's middle, never a pass over
//! the samples, so a box with an envelope costs what one without does.
//!
//! The two kinds of gain are drawn apart because they say two things. The
//! level and the gain curve are what the box *is*: the samples are drawn at
//! that amplitude and nothing else is shown. A fade is a shape put over the
//! box's edges, and what it takes away is still shown, greyed, around what
//! it leaves ([`TraceStyle::faded`](super::trace::TraceStyle::faded)).

use std::sync::Arc;

use clausters_core::math::envshape::shape_value;

use crate::host::graphics::track::FadeEdge;
use crate::host::structures::points::{self, BpfPoint};

/// **A box's envelope over its own time**, in the box's frames from its
/// start: the two fades, its level and the curve over its gain.
#[derive(Debug, Clone, PartialEq)]
pub struct Envelope {
    /// How long the box is, which is where the fade out ends.
    pub dur: f64,
    pub fade_in: Option<FadeEdge>,
    pub fade_out: Option<FadeEdge>,
    /// The box's level, a linear gain (above one where a box was raised).
    pub level: f32,
    /// The curve that drives the box's gain, which stands in for its level
    /// while it does.
    pub curve: Option<Vec<BpfPoint>>,
}

impl Envelope {
    /// **Whether the envelope changes anything**: a box at unity with no
    /// fade and no curve is drawn as its take is, at no cost at all.
    pub fn is_unity(&self) -> bool {
        self.fade_in.is_none()
            && self.fade_out.is_none()
            && self.curve.is_none()
            && (self.level - 1.0).abs() <= f32::EPSILON
    }

    /// **What the fades leave at box time `t`**, from 0 to 1: the fade in's
    /// segment from silence, the fade out's to it, one between them. The
    /// shapes are the ones the reader plays them with (`shape_value`).
    pub fn fade(&self, t: f64) -> f32 {
        if let Some(edge) = self.fade_in.filter(|e| e.length > 0.0)
            && t < edge.length
        {
            let at = (t.max(0.0) / edge.length) as f32;
            return shape_value(edge.shape, edge.curve, 0.0, 1.0, at).clamp(0.0, 1.0);
        }
        if let Some(edge) = self.fade_out.filter(|e| e.length > 0.0) {
            let from = self.dur - edge.length;
            if t > from {
                let at = ((t - from) / edge.length).min(1.0) as f32;
                return shape_value(edge.shape, edge.curve, 1.0, 0.0, at).clamp(0.0, 1.0);
            }
        }
        1.0
    }

    /// **The box's amplitude at box time `t`**: its gain curve where one
    /// drives it, its level otherwise.
    pub fn amp(&self, t: f64) -> f32 {
        match &self.curve {
            Some(curve) if !curve.is_empty() => points::value_at(curve, t).max(0.0),
            _ => self.level.max(0.0),
        }
    }
}

/// **An envelope placed on the samples a picture reads**: the map from a
/// frame of the source to the box's own time, `t = origin + s * per_frame`,
/// which is one affine map per run of the box over its take (a box read
/// backwards has a negative `per_frame`).
#[derive(Debug, Clone, PartialEq)]
pub struct Gain {
    pub origin: f64,
    pub per_frame: f64,
    pub envelope: Arc<Envelope>,
}

impl Gain {
    /// The box time source frame `s` sounds at.
    pub fn time(&self, s: f64) -> f64 {
        self.origin + s * self.per_frame
    }

    /// **The two factors over the source span `[s0, s1)`**, read at its
    /// middle: what the fades leave, and the amplitude.
    pub fn factors(&self, s0: f64, s1: f64) -> (f32, f32) {
        let t = self.time((s0 + s1) * 0.5);
        (self.envelope.fade(t), self.envelope.amp(t))
    }

    /// The whole gain at source frame `s`.
    pub fn at(&self, s: f64) -> f32 {
        let t = self.time(s);
        self.envelope.fade(t) * self.envelope.amp(t)
    }

    /// Whether any fade is there to be drawn greyed.
    pub fn fades(&self) -> bool {
        self.envelope.fade_in.is_some_and(|e| e.length > 0.0)
            || self.envelope.fade_out.is_some_and(|e| e.length > 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_core::math::envshape::SHAPE_LINEAR;

    fn edge(length: f64) -> Option<FadeEdge> {
        Some(FadeEdge {
            length,
            shape: SHAPE_LINEAR,
            curve: 0.0,
        })
    }

    /// **The fades shape the edges and the level the whole**: a linear fade
    /// in is half way at its middle, the top is the level, and a curve over
    /// the gain stands in for the level where it is.
    #[test]
    fn a_box_sounds_at_its_fades_times_its_amplitude() {
        let env = Envelope {
            dur: 100.0,
            fade_in: edge(10.0),
            fade_out: edge(20.0),
            level: 0.5,
            curve: None,
        };
        assert!((env.fade(5.0) - 0.5).abs() < 1e-6);
        assert_eq!(env.fade(50.0), 1.0);
        assert!((env.fade(90.0) - 0.5).abs() < 1e-6);
        assert_eq!(env.amp(50.0), 0.5);
        let gain = Gain {
            origin: -1000.0,
            per_frame: 1.0,
            envelope: Arc::new(env),
        };
        assert!((gain.at(1005.0) - 0.25).abs() < 1e-6);
        assert!(gain.fades());
        let curved = Envelope {
            curve: Some(vec![
                BpfPoint {
                    time: 0.0,
                    value: 0.0,
                    shape: SHAPE_LINEAR,
                    curve: 0.0,
                },
                BpfPoint {
                    time: 100.0,
                    value: 2.0,
                    shape: SHAPE_LINEAR,
                    curve: 0.0,
                },
            ]),
            fade_in: None,
            fade_out: None,
            ..Envelope {
                dur: 100.0,
                fade_in: None,
                fade_out: None,
                level: 0.5,
                curve: None,
            }
        };
        assert!((curved.amp(50.0) - 1.0).abs() < 1e-6);
        assert!(!curved.is_unity());
    }
}
