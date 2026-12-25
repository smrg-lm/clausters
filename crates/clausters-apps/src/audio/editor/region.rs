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

/// Whether `verb` takes the whole of a stretch of time, never a band of it.
pub(super) fn takes_time(verb: &str) -> bool {
    matches!(verb, "cut" | "copy" | "copy_cut" | "reverse" | "apply")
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
}

impl AudioEditor {
    /// **The region selected**, while the selection is the one it was swept
    /// with and the window shows a spectrogram it can be seen on.
    pub(super) fn region(&self) -> Option<&Region> {
        let shown = self.window_state.widget.is_none() || self.spectrogram_picture().is_some();
        self.file
            .presentation
            .region
            .as_ref()
            .filter(|region| shown && Some(region.span) == self.file.presentation.selection)
    }

    /// Why `verb` is refused over the region selected, if it is.
    pub(super) fn banded(&self, verb: &str) -> Option<&'static str> {
        (takes_time(verb) && self.region().is_some()).then_some(BANDED)
    }

    /// The widget whose picture is the take's spectrogram, if one is shown.
    pub(super) fn spectrogram_picture(&self) -> Option<i32> {
        match self.file.presentation.views {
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

    /// The verb that takes a tool, answered.
    pub(super) fn take_tool(
        &mut self,
        verb: &str,
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let (tool, ..) = TOOLS.iter().find(|tool| tool.1 == verb)?;
        Some(self.set_spectral(&json!({ "tool": tool }), out))
    }

    /// A report from the panel: the setting it changes, and the pictures told.
    pub(super) fn spectral_event(
        &mut self,
        name: &str,
        value: &Value,
    ) -> (Option<String>, Vec<Correction>) {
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
        })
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
        let whole = Band::new(0.0, self.file.rate / 2.0);
        let region = painted
            .or_else(|| self.region().cloned())
            .or_else(|| {
                let span = self.file.presentation.selection?;
                let (band, mask) = (whole, None);
                Some(Region { span, band, mask })
            })
            .ok_or("select a region of the spectrogram, or a stretch of time")?;
        let mut how = self.window_state.spectral.clone();
        if options.is_object() {
            how.set(options)?;
        }
        let window = match how.window {
            0 => self.window_state.settings.window,
            window => window,
        };
        let length = self.length();
        let (start, end) = (region.span.0.min(length), region.span.1.min(length));
        if end <= start {
            return Ok(None);
        }
        let size = window as u64;
        let longest = clausters_core::dsp::spectral::FILL_COLUMNS as u64 * size / 4;
        if *edit == "fill" && end - start > longest {
            return Err(format!(
                "a fill is of {:.1} s at most with a window of {window}: a longer window fills \
                 more",
                longest as f64 / self.file.rate
            ));
        }
        // what the edit reads, and within it what it changes: nothing past a
        // window from the region
        let reach = |from: u64, windows: u64| from.saturating_sub(windows * size);
        let (from, to) = (reach(start, CONTEXT), (end + CONTEXT * size).min(length));
        let (first, last) = (reach(start, 1), (end + size).min(length));
        let context = self.edited_list(from, to)?;
        let read = self.render_output("context", verb)?;
        let mut steps = vec![renders::consolidate(&context, &read)];
        let (rate, width) = (self.file.rate, self.edited_width());
        self.rendered_as(&read, to - from, rate, width);
        let out = self.render_output("spectral", verb)?;
        let over = renders::Spectral {
            edit,
            start: start - from,
            frames: end - start,
            band: (region.band.low, region.band.high),
            db: sign * how.db,
            window,
            mask: region.mask.as_ref(),
        };
        let written = (first - from, last - first);
        steps.push(renders::spectral(
            &read.path, &context, &over, written, &out,
        ));
        let id = self.rendered_as(&out, last - first, rate, width);
        let made = self.tree_of(&[part(id, 0, last - first)]);
        let list = self.put_over(first, last - first, made, verb, &mut steps)?;
        Ok(Some((verb.into(), list, steps)))
    }
}
