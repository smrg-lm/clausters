//! **The take's markers**: the instants it names, on the window's time ruler,
//! edited by a hand on the ruler or by a script, kept in the take so the
//! history holds them, moved by an edit that moves the take's time, and
//! written into its file as cue points.

use super::*;
use crate::audio::dialogs::{Form, Open};
use crate::forms;
use clausters_document::marker::{self, Marker};
use clausters_document::timebase::Second;
use clausters_editing::markers::{self as marks, Seconds};

impl AudioEditor {
    /// The take's axis, between its seconds and the ruler's frames.
    fn marker_axis(&self) -> Seconds {
        Seconds(self.file.rate)
    }

    /// **The markers as the strip states them** ([`marks::ruler`]).
    fn markers_stated(&self) -> Value {
        Value::Array(marks::ruler(
            &self.file.contents.markers,
            &self.marker_axis(),
        ))
    }

    /// **The widget that shows the markers**: the window's time ruler, or
    /// the view that carries the strip where it has none -- the stacked
    /// spectrogram's lane, else the take's.
    fn marker_widget(&self) -> Option<i32> {
        self.window_state.ruler.or_else(|| {
            self.window_state
                .lane
                .filter(|_| self.file.presentation.views == Views::Stacked)
                .or(self.window_state.widget)
        })
    }

    /// **The strip told the markers it shows now**: what an edit of them, an
    /// edit that moves them and a history step leave behind.
    pub(super) fn marker_corrections(&self) -> Vec<Correction> {
        self.marker_widget()
            .map(|widget| Correction {
                widget: i64::from(widget),
                props: json!({ "markers": self.markers_stated() }),
            })
            .into_iter()
            .collect()
    }

    /// **The markers, as a script reads them**: each its time in seconds,
    /// its name and its colour, in the order of their times.
    pub(super) fn markers_said(&self) -> Vec<marker::Said<f64>> {
        let mut said: Vec<_> = (self.file.contents.markers.iter())
            .map(|m| marker::Said(m.at.0, m.name.clone(), m.color.clone()))
            .collect();
        said.sort_by(|a, b| a.0.total_cmp(&b.0));
        said
    }

    /// The take's markers in the order of the ruler's list: their times'.
    fn markers_in_order(&self) -> Vec<Marker> {
        let mut markers = self.file.contents.markers.clone();
        markers.sort_by(|a, b| a.at.0.total_cmp(&b.at.0));
        markers
    }

    /// **The ruler asked to edit marker `values[0]`**, an index into the
    /// list it was given: its form, opened on its time, colour and text
    /// ([`crate::marker_form`]).
    pub(super) fn marker_edit(&mut self, values: &[Value]) -> (Option<String>, Vec<Correction>) {
        let index = values.first().and_then(Value::as_u64).map(|i| i as usize);
        let markers = self.markers_in_order();
        let Some((index, held)) = index.and_then(|i| Some((i, markers.get(i)?))) else {
            return (Some("no marker is there".into()), self.marker_corrections());
        };
        if !self.has_dialogs() {
            return (Some("this window has no dialogs".into()), Vec::new());
        }
        let values = crate::marker_form::values(
            index,
            held.at.0,
            held.name.as_deref(),
            held.color.as_deref(),
        );
        let shown = self.window_state.dialogs.open(Form::Marker, values);
        (None, forms::corrections(shown))
    }

    /// **The marker form's `OK`**: the marker it names moved, renamed and
    /// recoloured as it says, one edit; or why not.
    pub(super) fn marker_edited(&mut self, open: &Open, out: &mut Outcome) -> Option<String> {
        let edited = match crate::marker_form::read(|name| open.value(name)) {
            Ok(edited) => edited,
            Err(why) => return Some(why),
        };
        let mut markers = self.markers_in_order();
        let held = markers.get_mut(edited.index)?;
        held.at = Second(edited.seconds);
        held.name = edited.text;
        held.color = edited.color;
        self.set_markers(markers, "edit a marker", out);
        None
    }

    /// **The markers set whole**, one edit, under `label`: kept in the order
    /// of their times, numbered from one, each inside the take.
    fn set_markers(&mut self, mut markers: Vec<Marker>, label: &str, out: &mut Outcome) {
        let length = self.length() as f64 / self.file.rate.max(1.0);
        markers.retain(|m| m.at.0.is_finite());
        for m in &mut markers {
            m.at = Second(m.at.0.clamp(0.0, length));
            m.name = m.name.take().filter(|n| !n.is_empty());
            m.color = m.color.take().filter(|c| !c.is_empty());
        }
        markers.sort_by(|a, b| a.at.0.total_cmp(&b.at.0));
        for (i, m) in markers.iter_mut().enumerate() {
            m.id = clausters_document::NodeId(i as u64 + 1);
        }
        if markers == self.file.contents.markers {
            return;
        }
        let before = self.file.contents.clone();
        self.file.contents.markers = markers;
        out.record = Some(self.record(label, &before));
        out.changed = true;
        out.version += 1;
    }

    /// **What a hand left on the ruler's markers**, `values` the strip's
    /// `time label color` triples: read against the take's markers
    /// ([`marks::read`]) and written as one edit.
    pub(super) fn markers_event(
        &mut self,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let held = &self.file.contents.markers;
        let changes = marks::read(held, values, &self.marker_axis(), marker::fresh(held).0);
        if let Some(label) = marks::label(&changes) {
            let mut markers = held.clone();
            marks::apply(&mut markers, changes);
            self.set_markers(markers, label, out);
        }
        (None, self.marker_corrections())
    }

    /// **The markers a script sets**, `request["markers"]` as `[[seconds,
    /// name, colour], ...]`, a name or a colour `null` for none (the colour
    /// may be left out): one edit.
    pub(super) fn markers_set(
        &mut self,
        request: &Value,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let said = request.get("markers").cloned().unwrap_or(Value::Null);
        let Ok(said) = serde_json::from_value::<Vec<marker::Said<f64>>>(said) else {
            return (
                Some("markers are [seconds, name] or [seconds, name, colour]".into()),
                self.marker_corrections(),
            );
        };
        let markers = said
            .into_iter()
            .map(|marker::Said(at, name, color)| {
                marker::Said(Second(at), name, color).marker(clausters_document::NodeId(0))
            })
            .collect();
        self.set_markers(markers, "set the markers", out);
        (None, self.marker_corrections())
    }

    /// **The take's time from `start` to `end` taken out** (frames), its
    /// markers with it ([`marker::close`]).
    pub(super) fn markers_closed(&mut self, start: u64, end: u64) {
        let rate = self.file.rate.max(1.0);
        let at = |frame: u64| Second(frame as f64 / rate);
        marker::close(&mut self.file.contents.markers, at(start), at(end));
    }

    /// **`frames` of time put in at `at`** (a frame), the markers from it
    /// on moved later ([`marker::open`]).
    pub(super) fn markers_opened(&mut self, at: u64, frames: u64) {
        let rate = self.file.rate.max(1.0);
        let by = frames as f64 / rate;
        marker::open(
            &mut self.file.contents.markers,
            Second(at as f64 / rate),
            by,
        );
    }

    /// **The cue points of the file the take was opened from**, each a frame
    /// and a label, as its markers: numbered from one, a label its name.
    pub(super) fn read_cue_points(&mut self, points: &[(u64, String)]) {
        let rate = self.file.rate.max(1.0);
        self.file.contents.markers = points
            .iter()
            .enumerate()
            .map(|(i, (frame, label))| {
                let mut marker = Marker::new(
                    clausters_document::NodeId(i as u64 + 1),
                    Second(*frame as f64 / rate),
                );
                marker.name = Some(label.clone()).filter(|l| !l.is_empty());
                marker
            })
            .collect();
    }

    /// **The markers as the take's file keeps them**: each its frame and
    /// its name (empty for none), in the order of their frames.
    pub(super) fn cue_points(&self) -> Vec<(u64, String)> {
        let rate = self.file.rate;
        let mut points: Vec<(u64, String)> = (self.file.contents.markers.iter())
            .map(|m| {
                (
                    (secs_to_samples(m.at.0, rate).max(0) as u64).min(self.length()),
                    m.name.clone().unwrap_or_default(),
                )
            })
            .collect();
        points.sort_by_key(|(frame, _)| *frame);
        points
    }
}
