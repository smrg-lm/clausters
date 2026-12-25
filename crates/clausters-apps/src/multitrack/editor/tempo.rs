//! **The multitrack's tempo and meters, changed** ([`crate::tempo_panel`]):
//! the verbs over its two maps and its panel's widgets, which are calls of
//! them.
//!
//! Every tempo is written through [`beats::retempo`], so the regions placed
//! in beats stay on theirs; a meter moves nothing, since bars are counted and
//! no region is placed by them.

use super::*;
use crate::tempo_panel::{self, Counted, OnRuler, Said};
use clausters_document::MultitrackIntent;
use clausters_document::multitrack::{beats, counted};

impl MultitrackEditor {
    /// What the multitrack is counted by.
    pub(super) fn counted(&self) -> Counted {
        let in_beats = self.ruler_unit == crate::ruler::Unit::Beats;
        Counted::of(&self.multitrack(), in_beats)
    }

    /// The panel's part of the window's corrections.
    pub(super) fn tempo_corrections(&self) -> Vec<Correction> {
        if !self.has_document() {
            return Vec::new();
        }
        self.tempo_panel
            .corrections(&self.tempo_widgets(), || self.counted())
    }

    /// What the panel's fields are worth, while it is shown.
    pub(super) fn tempo_worths(&self) -> Vec<crate::parameters::Worth> {
        if !self.has_document() {
            return Vec::new();
        }
        self.tempo_panel
            .worths(&self.tempo_widgets(), || self.counted())
    }

    /// The panel's widgets, and the parameters its fields are of.
    pub(super) fn tempo_widgets(&self) -> tempo_panel::Widgets<'_> {
        let window = self.widget.unwrap_or_default();
        tempo_panel::Widgets::new(&self.dialogs.ids, |field| {
            let name = tempo_panel::parameter(window, field);
            self.parameter_ids.id(self.structure, &name)
        })
    }

    /// The panel's widget `widget` is, or the one whose parameter it is.
    pub(super) fn tempo_widget(&self, widget: i64) -> Option<String> {
        if let Some(name) = self.dialogs.name(widget) {
            return Some(name.to_string());
        }
        let text = self.parameter_ids.name(i32::try_from(widget).ok()?)?;
        let field = tempo_panel::field(&text, self.widget.unwrap_or_default())?;
        Some(field.to_string())
    }

    /// The position cursor, in beats.
    pub(super) fn cursor_beat(&self) -> f64 {
        let at = self.cursor * self.rate;
        let sample = if (at - at.round()).abs() < 1e-3 {
            at.round()
        } else {
            at
        };
        projection::tempo_map(&self.multitrack()).beat_on_sample(sample, self.rate)
    }

    /// **One of the panel's verbs**, from the window or a script: at the
    /// position cursor where no beat is named.
    pub(super) fn tempo_verb(
        &mut self,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.has_document() {
            return (Some("no file is open".into()), Vec::new());
        }
        let asked: counted::Asked = verb_args(values).unwrap_or_default();
        match self.tempo_edits(tag, &asked) {
            Ok(edits) => {
                let label = tempo_panel::done(tag).into();
                self.edited(landing::to_payloads(&edits), label, out)
            }
            Err(why) => (Some(why), Vec::new()),
        }
    }

    /// The edits a verb makes.
    fn tempo_edits(
        &self,
        verb: &str,
        asked: &counted::Asked,
    ) -> Result<Vec<MultitrackIntent>, String> {
        let beat = asked.beat.unwrap_or_else(|| self.cursor_beat());
        let multitrack = self.multitrack();
        let mut policies = self.policies;
        policies.overlap = Some(policies.overlap(&multitrack));
        let tempo = |tempo: Vec<_>| beats::retempo(&multitrack, &tempo, &policies);
        let meter = |meter| vec![MultitrackIntent::SetMeterMap { meter }];
        Ok(match verb {
            tempo_panel::SET_TEMPO => tempo(counted::with_tempo(&multitrack.tempo, beat, asked)?),
            tempo_panel::REMOVE_TEMPO => tempo(counted::without_tempo(&multitrack.tempo, beat)?),
            tempo_panel::SET_METER => meter(counted::with_meter(&multitrack.meter, beat, asked)?),
            _ => meter(counted::without_meter(&multitrack.meter, beat)?),
        })
    }

    /// **A widget of the panel spoke**: `None` for one that is not its.
    pub(super) fn tempo_event(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let name = self.tempo_widget(widget)?;
        if let Some((open, writer)) = tempo_panel::gesture(&name, tag, values) {
            let id = i32::try_from(widget).ok()?;
            if open {
                self.gestures
                    .begin(id, writer, parameters::What::Edit(None));
            } else {
                self.gestures.end(id, writer);
            }
            return Some((None, Vec::new()));
        }
        let (counted, cursor) = (self.counted(), self.cursor_beat());
        let said = self
            .tempo_panel
            .said(&name, tag, values, &counted, cursor)?;
        let Some(said) = said else {
            // another change is chosen: what the fields say is of that one now
            let fields = self.tempo_widgets().fields();
            self.gestures.close_all(fields);
            return Some((None, self.tempo_corrections()));
        };
        Some(self.tempo_said(widget, &said, &counted, out))
    }

    /// **A hand on the changes the ruler shows**: `None` for a report of
    /// anything else. The ruler is told them again, since it drew one where
    /// the hand let it go.
    pub(super) fn change_event(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        if self.ruler.map(i64::from) != Some(widget) || !self.has_document() {
            return None;
        }
        let (counted, grid) = (self.counted(), self.snap.then_some(self.grid));
        let panel = &mut self.tempo_panel;
        let on = panel.on_ruler(tag, values, &counted, grid, self.rate)?;
        let (why, mut corrections) = match on {
            OnRuler::Chosen { opened } => {
                out.restructure |= opened;
                let fields = self.tempo_widgets().fields();
                self.gestures.close_all(fields);
                return Some((None, self.tempo_corrections()));
            }
            OnRuler::Stays => (None, Vec::new()),
            OnRuler::Asked(said) => self.tempo_said(widget, &said, &counted, out),
        };
        corrections.retain(|c| c.widget != widget);
        corrections.push(Correction {
            widget,
            props: Value::Object(self.ruler_marks()),
        });
        Some((why, corrections))
    }

    /// **What a widget or a hand on the ruler `said`**, over what was `counted`.
    fn tempo_said(
        &mut self,
        widget: i64,
        said: &Said,
        counted: &Counted,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let answered = self.tempo_edits(said.verb, &said.asked).map(|edits| {
            let payloads = landing::to_payloads(&edits);
            let label = tempo_panel::done(said.verb).into();
            match i32::try_from(widget) {
                Ok(id) if said.field => self.run(id, payloads, label, Drawn::Owner, None, out),
                _ => self.edited(payloads, label, out),
            }
        });
        let (why, mut corrections) = answered.unwrap_or_else(|why| (Some(why), Vec::new()));
        if why.is_none() {
            let now = self.counted();
            self.tempo_panel.landed(said, counted, &now);
        }
        // the panel as it stands now, with the change that is chosen in it
        let panel = self.tempo_corrections();
        corrections.retain(|c| !panel.iter().any(|p| p.widget == c.widget));
        corrections.extend(panel);
        (why, corrections)
    }
}
