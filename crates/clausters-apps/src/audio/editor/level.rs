//! **The level of the selection**: raised or lowered by so many decibels, and
//! normalized, which is the gain that puts its loudest sample where it is
//! asked.
//!
//! A normalize reads the span twice, since what it multiplies by is known only
//! once the whole of it is read: the span measured first
//! ([`AudioEditor::measure_level`]), exactly as it is and written nowhere, and
//! the gain it comes to made as the edit that goes on from it
//! ([`super::Continued`]). The samples are 32-bit float, so a gain past full
//! scale loses nothing until a save in integers cuts it.

use clausters_core::analysis::statistics::{Report, amplitude, db};

use super::gestures::Edited;
use super::*;

/// The most a level is moved or asked for, in decibels, either way.
const MOST_DB: f64 = 120.0;

/// **A span measured**, for the gain that normalizes it.
#[derive(Debug)]
pub(super) struct Measured {
    /// Where its statistics are written.
    statistics: String,
    /// The revision the span was measured at.
    revision: u64,
    start: u64,
    frames: u64,
    /// Where its loudest sample goes, in decibels.
    target: f64,
}

/// `amount` as a level is said in, or why it is none.
pub(super) fn decibels(amount: Option<f64>) -> Result<f64, String> {
    amount
        .filter(|db| db.abs() <= MOST_DB)
        .ok_or_else(|| format!("a level is a number of decibels from -{MOST_DB} to {MOST_DB}"))
}

impl AudioEditor {
    /// `gesture` over the file in focus as it is now.
    pub(crate) fn goes_on(&self, gesture: &str, values: Vec<Value>) -> Continued {
        Continued {
            file: self.focused_file(),
            before_revision: self.file.revision,
            gesture: gesture.into(),
            values,
            seq: 0,
        }
    }

    /// **The edit that waited, made**: over the file it was asked of, as it
    /// was then.
    ///
    /// # Errors
    /// When the file changed meanwhile.
    pub(super) fn go_on(
        &mut self,
        next: &Continued,
        out: &mut Outcome,
    ) -> Result<(Option<String>, Vec<Correction>), String> {
        if next.file != self.focused_file() || next.before_revision != self.file.revision {
            return Err(format!(
                "the file changed while the {} was under way",
                next.gesture
            ));
        }
        let widget = i64::from(self.window_state.widget.unwrap_or_default());
        Ok(self.gesture(widget, &next.gesture, &next.values, out))
    }

    /// The selection a level is changed over; why there is none.
    fn level_span(&self, verb: &str) -> Result<(u64, u64), String> {
        if let Some(why) = self.banded(verb) {
            return Err(why.into());
        }
        let (start, end) = self.file.presentation.selection.unwrap_or_default();
        let end = end.min(self.length());
        if end <= start {
            return Err(format!("select the span to {verb}"));
        }
        Ok((start, end - start))
    }

    /// **The selection's level moved by `values`' decibels**, rendered into a
    /// file the list then names. A normalize says after them what it is
    /// called and the span it measured.
    pub(super) fn level(&mut self, values: &[Value]) -> Result<Edited, String> {
        let amount = decibels(values.first().and_then(Value::as_f64))?;
        let normalized = values.len() > 1;
        let (label, (start, frames)) = match values {
            [_, label, start, frames] => (
                text(label),
                (
                    start.as_u64().unwrap_or_default(),
                    frames.as_u64().unwrap_or_default(),
                ),
            ),
            _ => (format!("gain {amount:+} dB"), self.level_span("gain")?),
        };
        if amount == 0.0 || frames == 0 {
            return Ok(None);
        }
        let list = self.edited_list(start, start + frames)?;
        let out = self.render_output("gain", if normalized { "normalize" } else { "gain" })?;
        let level = renders::level(&list, amplitude(amount), &out);
        let mut steps = vec![if normalized {
            level.as_part(1, 2)
        } else {
            level
        }];
        let id = self.rendered_as(&out, frames, self.file.rate, self.edited_width());
        let made = self.tree_of(&[part(id, 0, frames)]);
        let list = self.put_over(start, frames, made, "gain", &mut steps)?;
        Ok(Some((label, list, steps)))
    }

    /// **The step that measures the selection**, the channels an edit acts on
    /// alone, for a normalize to `target` decibels.
    pub(super) fn measure_level(&self, target: f64) -> Result<(Step, Measured), String> {
        let target = decibels(Some(target))?;
        let (start, frames) = self.level_span("normalize")?;
        let list = self.edited_list(start, start + frames)?;
        let made = self.render_output("level", "normalize")?;
        let statistics = format!("{}.json", made.path);
        let out = renders::Output {
            path: String::new(),
            peaks: String::new(),
            statistics: statistics.clone(),
            ..made
        };
        Ok((
            // the first half of the work, the gain it comes to the second
            renders::consolidate(&list, &out).as_part(0, 2),
            Measured {
                statistics,
                revision: self.file.revision,
                start,
                frames,
                target,
            },
        ))
    }

    /// **The span measured, and the gain it comes to asked for**: none over a
    /// span at that level already, and none over a silent one, which says so.
    pub(super) fn land_level(
        &mut self,
        measured: Measured,
        out: &mut Outcome,
    ) -> Result<(), String> {
        let report = Report::read(&measured.statistics)?;
        out.delete_files.push(measured.statistics);
        let peak = report.channels.iter().map(|c| c.peak).fold(0.0, f32::max);
        if peak <= 0.0 {
            out.declined = Some("the selection is silent: no gain normalizes it".into());
            return Ok(());
        }
        let wanted = amplitude(measured.target) as f32;
        if peak == wanted {
            return Ok(());
        }
        out.continued = Some(Continued {
            before_revision: measured.revision,
            ..self.goes_on(
                "gain",
                vec![
                    // a span too quiet for one gain to raise it whole is
                    // raised by the most there is
                    json!((measured.target - db(f64::from(peak))).clamp(-MOST_DB, MOST_DB)),
                    json!(format!("normalize to {} dB", measured.target)),
                    json!(measured.start),
                    json!(measured.frames),
                ],
            )
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::opened;
    use super::*;
    use clausters_core::analysis::statistics::Statistics;

    fn selected() -> AudioEditor {
        let mut e = opened(1);
        e.file.presentation.selection = Some((10, 30));
        e
    }

    /// **A gain is over the selection alone**, one file of its length, and
    /// says how much in the history.
    #[test]
    fn a_gain_renders_the_selection_and_says_how_much() {
        let mut e = selected();
        let (label, list, steps) = e.level(&[json!(6.0)]).unwrap().unwrap();
        assert_eq!((label.as_str(), steps.len()), ("gain +6 dB", 1));
        assert_eq!((steps[0].label(), steps[0].part()), (Some("Gain"), (0, 1)));
        assert_eq!(list.frames(), 100);
        assert!(e.level(&[json!(0.0)]).unwrap().is_none(), "nothing to do");
        for refused in [json!(null), json!(500.0), json!("loud")] {
            assert!(e.level(&[refused]).unwrap_err().contains("decibels"));
        }
        e.file.presentation.selection = None;
        assert_eq!(
            e.level(&[json!(6.0)]).unwrap_err(),
            "select the span to gain"
        );
    }

    /// **A normalize is the gain from what was measured to what is asked**,
    /// over the span that was measured whatever is selected by then, and
    /// nothing over silence or over a span already there.
    #[test]
    fn a_normalize_goes_on_as_the_gain_its_measure_comes_to() {
        let folder = std::env::temp_dir().join(format!("clausters-level-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (peak, target, gain) in [
            (0.5_f32, 0.0, Some(6.0206)),
            (0.5, -12.0, Some(-5.9794)),
            (1.0, 0.0, None),
            (0.0, 0.0, None),
        ] {
            let mut e = selected();
            let (step, mut measured) = e.measure_level(target).unwrap();
            assert_eq!((step.label(), step.part()), (Some("Normalize"), (0, 2)));
            measured.statistics = folder.join("level.json").to_string_lossy().into_owned();
            let mut read = Statistics::new(1, 48_000.0);
            read.push(&[0.0, -peak, peak / 2.0]);
            read.finish().write(&measured.statistics).unwrap();
            e.file.presentation.selection = None;
            let mut out = Outcome::default();
            e.land_level(measured, &mut out).unwrap();
            assert_eq!(out.declined.is_some(), peak == 0.0);
            let made = out.continued.map(|next| {
                assert_eq!(next.values[2..], [json!(10), json!(20)]);
                let mut done = Outcome::default();
                e.go_on(&next, &mut done).unwrap();
                assert!(done.changed);
                // one work, whose progress goes on from the measure's
                let steps = done.steps.as_ref().and_then(Value::as_array).unwrap();
                let said = (steps.iter())
                    .find_map(|step| step.get("render"))
                    .expect("a render");
                assert_eq!(said["label"], "Normalize");
                assert_eq!(said["part"], json!([1, 2]));
                assert!(e.go_on(&next, &mut done).is_err(), "the file moved on");
                next.values[0].as_f64().unwrap()
            });
            match (made, gain) {
                (Some(made), Some(gain)) => assert!((made - gain).abs() < 1e-3, "{made}"),
                (made, gain) => assert_eq!(made, gain),
            }
        }
        std::fs::remove_file(folder.join("level.json")).unwrap();
        std::fs::remove_dir(&folder).unwrap();
    }
}
