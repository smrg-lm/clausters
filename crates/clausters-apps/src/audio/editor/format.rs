//! **The take's sample rate and its bit depth**: the edits that take it to
//! others, and what its file is written in.
//!
//! # An edit, and a choice of the file
//!
//! [`AudioEditor::reformat`] is an edit: the take is rendered at another rate,
//! or in fewer bits, and what is heard, measured and drawn from then on is
//! that. Its list says so (`parts::Take::rate`, `parts::Take::format`), so an
//! undo gives back what there was, counted at its own rate.
//!
//! A save says the same three things of the file alone ([`FileFormat`]): the
//! take is converted on its way to the disk and stays as it is, as it stays in
//! 32-bit float whatever the depth of its file.
//!
//! # Where the hand stands
//!
//! The cursor, the selection and the view are frames of the take, so another
//! rate moves them to the same instants ([`AudioFileState::hold`]). Markers
//! and the gain curve are in seconds and stay.

use clausters_core::dsp::resample::converted;
use serde::{Deserialize, Serialize};

use super::*;

/// **What a request says its file is written in.** What it leaves out is the
/// take's: the depth it was converted to, or 32-bit float where it was not,
/// its rate, and no dither.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileFormat {
    /// The sample format (`int16`, `int24`, `float`).
    pub format: Option<String>,
    /// The sample rate, in hertz.
    pub sample_rate: Option<f64>,
    /// What 16 and 8 bits are rounded with.
    pub dither: Dither,
}

impl FileFormat {
    /// `format` at the take's own rate, with no dither.
    #[must_use]
    pub fn of(format: &str) -> FileFormat {
        FileFormat {
            format: Some(format.into()),
            ..FileFormat::default()
        }
    }
}

/// What a file is written in, once a [`FileFormat`] was read over a take.
#[derive(Clone, Debug)]
pub(super) struct Written {
    pub format: String,
    pub rate: f64,
    pub dither: Dither,
}

impl Written {
    /// `step`, a render of the take in this format, writing at this rate and
    /// through this dither.
    pub fn made(&self, step: Step) -> Step {
        step.at_rate(self.rate).dithered(self.dither)
    }
}

/// `rate` as one a file states, or why it is none.
fn whole_rate(rate: Option<f64>) -> Result<f64, String> {
    rate.filter(|r| *r >= 1.0 && *r <= f64::from(u32::MAX) && r.fract() == 0.0)
        .ok_or_else(|| "a rate is a whole number of hertz from 1".into())
}

impl AudioFileState {
    /// The rate `take` is counted at.
    fn rate_of(&self, take: &parts::Take) -> f64 {
        take.rate.unwrap_or(self.opened_rate)
    }

    /// Whether the take differs from `was` in what the whole window is drawn
    /// from: its channels, its rate or its depth.
    pub(super) fn reshaped(&self, was: &parts::Take) -> bool {
        was.channels != self.contents.channels
            || was.format != self.contents.format
            || self.rerated(was)
    }

    /// Whether the take is at another rate than `was`.
    pub(super) fn rerated(&self, was: &parts::Take) -> bool {
        self.rate_of(was) != self.rate
    }

    /// How long `was` is at the rate the take is at now.
    pub(super) fn frames_now(&self, was: &parts::Take) -> u64 {
        converted(was.parts.frames(), self.rate_of(was), self.rate)
    }

    /// The rate and the depth of `contents`, about to be held: what is placed
    /// in frames goes to the same instants, and a save writes what they say.
    pub(super) fn hold_format(&mut self, contents: &parts::Take) {
        let rate = self.rate_of(contents);
        if rate != self.rate {
            let by = rate / std::mem::replace(&mut self.rate, rate);
            let at = |frame: u64| (frame as f64 * by).round() as u64;
            let span = |(a, b): (u64, u64)| (at(a), at(b));
            let shown = &mut self.presentation;
            shown.cursor = at(shown.cursor);
            shown.selection = shown.selection.map(span).filter(|(a, b)| b > a);
            shown.stepped = shown.stepped.map(span);
            shown.viewport = shown.viewport.map(|(start, len)| (start * by, len * by));
            // a band the rate has no room for is a stretch of time again
            shown.region = (shown.region.take())
                .filter(|region| region.band.high <= rate / 2.0)
                .map(|region| region::Region {
                    span: span(region.span),
                    ..region
                });
            // a file saved at another rate than the take's was of that take
            self.written_rate = None;
        }
        if contents.format != self.contents.format {
            self.depth = match (&self.contents.format, &contents.format) {
                (None, Some(format)) => {
                    self.unconverted = Some(self.save_format());
                    Some(format.clone())
                }
                (_, Some(format)) => Some(format.clone()),
                (_, None) => self.unconverted.take(),
            };
            // the samples are in that depth: nothing is left to round
            self.dither = Dither::None;
        }
    }

    /// The rate a save writes: the one the last was asked for, else the take's.
    pub(super) fn save_rate(&self) -> f64 {
        self.written_rate.unwrap_or(self.rate)
    }

    /// **What a save from the window writes**: what the file is.
    pub(super) fn save_as(&self) -> FileFormat {
        FileFormat {
            format: Some(self.save_format()),
            sample_rate: Some(self.save_rate()),
            dither: self.dither,
        }
    }

    /// What `asked` writes of this take, or why it writes none.
    pub(super) fn written(&self, asked: FileFormat) -> Result<Written, String> {
        let format = (asked.format)
            .or_else(|| self.contents.format.clone())
            .unwrap_or_else(|| crate::kinds::FLOAT.into());
        let rate = match asked.sample_rate {
            Some(rate) if rate != self.rate => whole_rate(Some(rate))?,
            _ => self.rate,
        };
        Ok(Written {
            dither: asked.dither.of(&format)?,
            format,
            rate,
        })
    }

    /// The file was written as `written`, and is saved so from now on.
    pub(super) fn saved_as(&mut self, written: Written) {
        self.written_format = Some(written.format);
        self.depth = None;
        self.written_rate = Some(written.rate).filter(|rate| *rate != self.rate);
        self.dither = written.dither;
    }
}

/// An edit of the take's format: what it is called, the take after it and the
/// steps that make it.
type Reformatted = (String, parts::Take, Vec<Step>);

impl AudioEditor {
    /// **What the window is told once a step that took the take to another
    /// rate drew it again**: where the cursor, the selection and the view are,
    /// which it held in frames of the rate there was. `None` for any other.
    pub(crate) fn follow_rate(&mut self) -> Option<Answer> {
        let applied = self.window_state.conversation.applied;
        std::mem::take(&mut self.window_state.restand)
            .then(|| conversation::answer(0, applied, None, self.focus_corrections()))
    }

    /// **The take at another sample rate, or in another bit depth**:
    /// `resample`, whose value is the rate; `convert_bit_depth`, whose values
    /// are the sample format and the dither. One entry of the history, the
    /// whole take whatever is selected or chosen.
    pub(super) fn reformat(
        &mut self,
        verb: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let made = match verb {
            "resample" => self.resampled(values),
            _ => self.in_depth(values),
        };
        match made {
            Ok(None) => (None, Vec::new()),
            Ok(Some((label, after, steps))) => {
                let made = after.format.clone().filter(|_| !steps.is_empty());
                out.notice = made.and_then(|format| self.cut_by(&format));
                let before = self.file.hold(after);
                out.record = Some(self.record(&label, &before));
                // the ruler, the status bar and the values are of the new one
                out.restructure = true;
                out.planned_steps = steps.clone();
                out.steps = Some(steps_json(&steps));
                out.changed = true;
                out.version += 1;
                let mut corrections = self.reread();
                // what the host holds in frames is of the rate there was
                if self.file.rerated(&before) {
                    corrections.extend(self.focus_corrections());
                }
                (None, corrections)
            }
            Err(why) => (Some(why), Vec::new()),
        }
    }

    fn resampled(&mut self, values: &[Value]) -> Result<Option<Reformatted>, String> {
        let from = self.file.rate;
        let rate = whole_rate(values.first().and_then(Value::as_f64))?;
        if rate == from {
            return Ok(None);
        }
        let mut after = parts::Take {
            rate: Some(rate),
            ..self.file.contents.clone()
        };
        after.lead = after.lead.map(|lead| parts::Lead {
            at: converted(lead.at, from, rate),
            frames: converted(lead.frames, from, rate),
        });
        let mut steps = Vec::new();
        if self.length() > 0 {
            let whole = self.render_list(0, self.length())?;
            let made = self.render_output("resampled", "resample")?;
            steps.push(renders::consolidate(&whole, &made).at_rate(rate));
            let frames = converted(self.length(), from, rate);
            let id = self.rendered_as(&made, frames, rate, self.file.channels);
            let rates = parts::Rates {
                join: rate,
                of: &self.file.rates,
            };
            after.parts = parts::Tree::from_parts(&[part(id, 0, frames)], &rates)?;
        }
        Ok(Some((format!("resample to {rate} Hz"), after, steps)))
    }

    fn in_depth(&mut self, values: &[Value]) -> Result<Option<Reformatted>, String> {
        let said = |i: usize| values.get(i).and_then(Value::as_str);
        let format = said(0).unwrap_or_default();
        let Some((name, _)) = crate::kinds::FORMATS.iter().find(|(_, f)| *f == format) else {
            return Err(super::dialogs::not_written(format));
        };
        let dither = Dither::named(said(1).unwrap_or("none"))?.of(format)?;
        let mut after = parts::Take {
            format: Some(format.into()),
            ..self.file.contents.clone()
        };
        // **a take is held in 32-bit float**, so one of floats is what it was
        // and a wider file holds it whole
        if !format.starts_with("int") {
            let same = self.file.save_format() == format;
            return Ok((!same).then(|| (format!("convert to {name}"), after, Vec::new())));
        }
        let mut steps = Vec::new();
        let frames = self.length();
        if frames > 0 {
            let whole = self.render_list(0, frames)?;
            let made = renders::Output {
                format: format.into(),
                ..self.render_output("depth", "convert_bit_depth")?
            };
            steps.push(renders::consolidate(&whole, &made).dithered(dither));
            let id = self.rendered_as(&made, frames, self.file.rate, self.file.channels);
            after.parts = self.tree_of(&[part(id, 0, frames)]);
        }
        Ok(Some((format!("convert to {name}"), after, steps)))
    }
}
