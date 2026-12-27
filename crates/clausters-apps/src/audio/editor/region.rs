//! **A region of the take's spectrum**: the tool that selects one, what is
//! selected, and the edits that act on it alone.
//!
//! A region is a stretch of the take by a band of frequencies, with a shape
//! inside the two where a lasso drew one. It is the selection's second axis
//! and never a selection of its own: the stretch is what plays, what loops and
//! what the waveform shows. Its edits are renders over the server's
//! `/buffer_spectral`, put over the channels an edit acts on as any other's.

use super::gestures::Edited;
use super::*;
use crate::audio::spectral::{EDITS, TOOLS};
use clausters_document::selection::{Band, Mask};

/// **What a sweep over the spectrogram left beside its stretch of time.**
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Region {
    /// The stretch it was swept with: a selection made since is another's.
    pub span: (u64, u64),
    pub band: Band,
    pub mask: Option<Mask>,
}

/// The windows of context an edit reads on each side of what it changes.
const CONTEXT: u64 = 6;

/// Why an edit of whole stretches of time is refused over a region.
const BANDED: &str = "a region of the spectrum is selected, and this takes whole stretches of \
     time: sweep one over the waveform or the ruler";

/// Why what acts on a region alone is refused with none selected.
pub(super) const NO_REGION: &str =
    "select a region of the spectrogram: a stretch of time is heard as it is";

/// Why a measure is refused with nothing selected.
pub(super) const NOTHING_TO_MEASURE: &str =
    "select a region of the spectrogram, or a stretch of time";

/// Whether `verb` takes the whole of a stretch of time, never a band of it.
pub(super) fn takes_time(verb: &str) -> bool {
    matches!(verb, "gain" | "normalize" | "reverse" | "apply")
}

/// **How a render over a region is made**: what `/buffer_spectral` does
/// there, by how many decibels, and over which analysis.
pub(super) struct How {
    pub edit: &'static str,
    pub db: f64,
    pub window: usize,
}

/// **A render over a region**: its steps, and the stretch of the take that
/// what it writes stands for.
pub(super) struct Rendered {
    pub steps: Vec<Step>,
    pub first: u64,
    pub frames: u64,
}

impl Region {
    /// What an event says after its span: a band, and the shape inside it.
    pub(super) fn said(span: (u64, u64), values: &[Value]) -> Option<Region> {
        let (low, high) = (values.first()?.as_f64()?, values.get(1)?.as_f64()?);
        let mask = values.get(2).and_then(Value::as_str);
        Some(Region {
            span,
            band: Band::new(low, high),
            mask: mask.and_then(|said| serde_json::from_str(said).ok()),
        })
        .filter(|region| region.band.high > region.band.low)
    }

    /// The region as an event says it: its first frame, its length, and what
    /// [`Self::said`] reads.
    pub(super) fn values(&self) -> Vec<Value> {
        let mask = self.mask.as_ref();
        let mask = mask.map(|mask| serde_json::to_string(mask).unwrap_or_default());
        vec![
            json!(self.span.0),
            json!(self.span.1 - self.span.0),
            json!(self.band.low),
            json!(self.band.high),
            json!(mask.unwrap_or_default()),
        ]
    }
}

impl AudioEditor {
    /// **The region selected**, while the selection is the one it was swept
    /// with and the window shows a spectrogram it can be seen on.
    pub(super) fn region(&self) -> Option<&Region> {
        self.region_of(&self.file)
    }

    /// [`Self::region`], of the open file `file`.
    pub(super) fn region_of<'a>(&self, file: &'a AudioFileState) -> Option<&'a Region> {
        let shown = self.window_state.widget.is_none() || self.spectrogram_of(file).is_some();
        let view = &file.presentation;
        let region = view.region.as_ref();
        region.filter(|region| shown && Some(region.span) == view.selection)
    }

    /// **The region selected, or the stretch of time as one**: every
    /// frequency of it, where no band was swept.
    pub(super) fn region_or_time(&self) -> Option<Region> {
        self.region().cloned().or_else(|| {
            let (from, to) = self.file.presentation.selection?;
            (to > from).then(|| Region {
                span: (from, to),
                band: Band::new(0.0, self.file.rate / 2.0),
                mask: None,
            })
        })
    }

    /// Why `verb` is refused over the region selected, if it is.
    pub(super) fn banded(&self, verb: &str) -> Option<&'static str> {
        (takes_time(verb) && self.region().is_some()).then_some(BANDED)
    }

    /// The widget whose picture is the take's spectrogram, if one is shown.
    pub(super) fn spectrogram_picture(&self) -> Option<i32> {
        self.spectrogram_of(&self.file)
    }

    fn spectrogram_of(&self, file: &AudioFileState) -> Option<i32> {
        match file.presentation.views {
            Views::Waveform => None,
            Views::Spectrogram => self.window_state.widget,
            Views::Stacked => self.window_state.lane,
        }
    }

    /// **What `picture` is told of the tool in hand and of the region
    /// selected**: the spectrogram takes the tool's drag and shows the region,
    /// a waveform sweeps time and shows none.
    pub(super) fn tooled(&self, picture: i32) -> serde_json::Map<String, Value> {
        let spectrogram = self.spectrogram_picture() == Some(picture);
        let held = &self.window_state.spectral;
        let mut props = self.region_props(picture);
        let plan = if spectrogram { held.plan() } else { "select" };
        props.insert("gestures".into(), crate::view::catalogue::gestures(plan));
        props.insert("brush".into(), json!(held.brush));
        props.insert("edit_window".into(), json!(held.window));
        props
    }

    /// The band and the shape `picture` draws its selection in.
    pub(super) fn region_props(&self, picture: i32) -> serde_json::Map<String, Value> {
        let region = self
            .region()
            .filter(|_| self.spectrogram_picture() == Some(picture));
        let band = region.map_or(Band::new(0.0, 0.0), |region| region.band);
        let mask = region.and_then(|region| region.mask.as_ref());
        let mut props = serde_json::Map::new();
        props.insert("sel_min".into(), json!(band.low));
        props.insert("sel_max".into(), json!(band.high));
        let mask = mask.map(|mask| serde_json::to_string(mask).unwrap_or_default());
        props.insert("sel_mask".into(), json!(mask.unwrap_or_default()));
        props
    }

    /// The tool and the settings of a spectral edit.
    pub fn spectral(&self) -> &crate::audio::spectral::Spectral {
        &self.window_state.spectral
    }

    /// **Changes the tool or how a spectral edit is made**: the pictures are
    /// told, and the panel when it is up. A tool over the spectrogram shows
    /// one where the window has none.
    pub(super) fn set_spectral(
        &mut self,
        request: &Value,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if let Err(why) = self.window_state.spectral.set(request) {
            return (Some(why), Vec::new());
        }
        if request.get("tool").is_some() && self.window_state.spectral.tool != "time" {
            self.show_spectrogram(out);
        }
        out.restructure |= self.window_state.spectral_visible;
        (None, self.picture_corrections())
    }

    /// The verb that takes a tool or makes the brush another size, answered.
    pub(super) fn take_tool(
        &mut self,
        verb: &str,
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        if let Some(brush) = self.window_state.spectral.resized(verb) {
            return Some(self.set_spectral(&json!({ "brush": brush }), out));
        }
        let (tool, ..) = TOOLS.iter().find(|tool| tool.1 == verb)?;
        Some(self.set_spectral(&json!({ "tool": tool }), out))
    }

    /// A report from the panel: the setting it changes, and the pictures told.
    pub(super) fn spectral_event(
        &mut self,
        name: &str,
        value: &Value,
    ) -> (Option<String>, Vec<Correction>) {
        if name == crate::audio::spectral::HEAR {
            return self.hear_region(Some(number(value) != 0.0));
        }
        let Some(request) = crate::audio::spectral::Spectral::read(name, value) else {
            return (None, Vec::new());
        };
        let refused = self.window_state.spectral.set(&request).err();
        (refused, self.picture_corrections())
    }

    /// The spectrogram stacked under the waveform, where none is shown.
    fn show_spectrogram(&mut self, out: &mut Outcome) {
        if self.window_state.widget.is_none() || self.spectrogram_picture().is_some() {
            return;
        }
        let verb = match self.window_state.lane {
            Some(_) => "view_both",
            None => "view_spectrogram",
        };
        if let Ok(view) = self.layer_verb(verb, &Value::Null) {
            out.layers = view.layers;
            out.restructure |= view.restructure;
        }
    }

    /// **A region selected by a script** -- `start` and `end` in seconds,
    /// `low` and `high` in hertz, and the shape `mask`, rows of cells from
    /// `low` up -- as a sweep over the spectrogram leaves it.
    pub(super) fn select_region(
        &mut self,
        request: &Value,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let figure = |key: &str| request.get(key).and_then(Value::as_f64);
        let (Some(start), Some(end)) = (figure("start"), figure("end")) else {
            return (
                Some("a region has a start and an end, in seconds".into()),
                Vec::new(),
            );
        };
        let top = self.file.rate / 2.0;
        let band = Band::new(
            figure("low").unwrap_or(0.0).clamp(0.0, top),
            figure("high").unwrap_or(top).clamp(0.0, top),
        );
        let (from, frames) = self.set_span(Some((start.min(end), start.max(end))));
        if frames == 0 || band.high <= band.low {
            self.set_span(None);
            return (
                Some("a region is a stretch of the take by a band of frequencies".into()),
                self.band_corrections(),
            );
        }
        let rows: Vec<&Vec<Value>> = request
            .get("mask")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().filter_map(Value::as_array).collect())
            .unwrap_or_default();
        let mask = (!rows.is_empty()).then(|| {
            let cols = rows.iter().map(|row| row.len()).max().unwrap_or(0);
            let mut mask = Mask::new(cols as u32, rows.len() as u32);
            for (r, row) in rows.iter().enumerate() {
                for (c, cell) in row.iter().enumerate() {
                    let inside = cell.as_bool().unwrap_or_else(|| number(cell) != 0.0);
                    mask.set(c as u32, r as u32, inside);
                }
            }
            mask
        });
        self.window_state.sweeping = false;
        self.file.presentation.region = Some(Region {
            span: (from, from + frames),
            band,
            mask,
        });
        self.show_spectrogram(out);
        self.file.presentation.cursor = from;
        out.cue = Some(from);
        out.locate = Some(self.secs_at(from as f64));
        out.follow = self.follow(true);
        let mut corrections = self.picture_corrections();
        corrections.extend(self.band_corrections());
        (None, corrections)
    }

    /// The region selected, as a script reads it: its stretch in seconds, its
    /// band in hertz and its shape as rows of cells; `null` with none.
    pub(crate) fn region_said(&self) -> Value {
        let Some(region) = self.region() else {
            return Value::Null;
        };
        let rows = region.mask.as_ref().map(|mask| {
            let row = |r| (0..mask.cols).map(|c| mask.get(c, r)).collect::<Vec<_>>();
            (0..mask.rows).map(row).collect::<Vec<_>>()
        });
        json!({
            "start": self.secs_at(region.span.0 as f64),
            "end": self.secs_at(region.span.1 as f64),
            "low": region.band.low,
            "high": region.band.high,
            "mask": rows,
            "statistics": self.region_statistics(),
        })
    }

    /// The analysis an edit is made over, in frames: the settings' own, or
    /// the one the spectrogram shows.
    pub(super) fn window_of(&self, how: &crate::audio::spectral::Spectral) -> usize {
        match how.window {
            0 => self.window_state.settings.window,
            window => window,
        }
    }

    /// **What `how` makes of `region`, rendered into `out`**: the stretch and
    /// its context read into the file `read` names, the region edited there,
    /// and what it may have changed written, a window past it on each side.
    /// `None` for a region past the end of the take.
    pub(super) fn render_region(
        &self,
        region: &Region,
        how: &How,
        read: &renders::Output,
        out: &renders::Output,
    ) -> Result<Option<Rendered>, String> {
        let length = self.length();
        let (start, end) = (region.span.0.min(length), region.span.1.min(length));
        if end <= start {
            return Ok(None);
        }
        let size = how.window as u64;
        let reach = |from: u64, windows: u64| from.saturating_sub(windows * size);
        let (from, to) = (reach(start, CONTEXT), (end + CONTEXT * size).min(length));
        let (first, last) = (reach(start, 1), (end + size).min(length));
        let context = self.edited_list(from, to)?;
        let over = renders::Spectral {
            edit: how.edit,
            start: start - from,
            frames: end - start,
            band: (region.band.low, region.band.high),
            db: how.db,
            window: how.window,
            mask: region.mask.as_ref(),
        };
        let written = (first - from, last - first);
        Ok(Some(Rendered {
            steps: vec![
                renders::consolidate(&context, read),
                renders::spectral(&read.path, &context, &over, written, out),
            ],
            first,
            frames: last - first,
        }))
    }

    /// **The region a cut of `values` takes out**: the one they name, which
    /// its copy was of, or else the one selected.
    pub(super) fn region_cut(&self, values: &[Value]) -> Option<Region> {
        let at = |i: usize| values.get(i).map_or(0.0, number).round().max(0.0) as u64;
        values
            .get(2..)
            .and_then(|said| Region::said((at(0), at(0) + at(1)), said))
            .or_else(|| self.region().cloned())
    }

    /// **A cut of `region` takes out what its copy put on the clipboard**,
    /// all of it, so the copy mixed back where it was leaves the take as it
    /// was. No time goes with it.
    pub(super) fn cut_region(&mut self, region: &Region) -> Result<Edited, String> {
        let how = How {
            edit: "gain",
            db: -clausters_core::dsp::spectral::LEAST_DB,
            window: self.window_of(&self.window_state.spectral),
        };
        self.put_region("cut", region, &how)
    }

    /// `how` over `region`, put over the channels an edit acts on.
    fn put_region(&mut self, verb: &str, region: &Region, how: &How) -> Result<Edited, String> {
        let read = self.render_output("context", verb)?;
        let out = self.render_output("spectral", verb)?;
        let Some(made) = self.render_region(region, how, &read, &out)? else {
            return Ok(None);
        };
        let (mut steps, rate, width) = (made.steps, self.file.rate, self.edited_width());
        // the context goes with the file's other renders
        self.rendered_as(&read, made.frames, rate, width);
        let id = self.rendered_as(&out, made.frames, rate, width);
        let tree = self.tree_of(&[part(id, 0, made.frames)]);
        let list = self.put_over(made.first, made.frames, tree, verb, &mut steps)?;
        Ok(Some((super::gestures::said(verb), list, steps)))
    }

    /// **An edit of a region of the spectrum**: `verb`, one of [`EDITS`], over
    /// what `values` says a brush passed over, or over the region selected --
    /// the whole band of a stretch of time selected with none. `options` may
    /// say `db` and `window`; the settings do otherwise.
    pub(super) fn edit_region(
        &mut self,
        verb: &str,
        painted: Option<Region>,
        options: &Value,
    ) -> Result<Edited, String> {
        let (_, edit, sign) = EDITS
            .iter()
            .find(|(name, ..)| *name == verb)
            .ok_or_else(|| format!("{verb} is no edit of a region"))?;
        let region = painted
            .or_else(|| self.region_or_time())
            .ok_or(NOTHING_TO_MEASURE)?;
        let mut how = self.window_state.spectral.clone();
        if options.is_object() {
            how.set(options)?;
        }
        let window = self.window_of(&how);
        let frames = region
            .span
            .1
            .min(self.length())
            .saturating_sub(region.span.0);
        let longest = clausters_core::dsp::spectral::FILL_COLUMNS as u64 * window as u64 / 4;
        if *edit == "fill" && frames > longest {
            return Err(format!(
                "a fill is of {:.1} s at most with a window of {window}: a longer window fills \
                 more",
                longest as f64 / self.file.rate
            ));
        }
        let db = sign * how.db;
        self.put_region(verb, &region, &How { edit, db, window })
    }
}
