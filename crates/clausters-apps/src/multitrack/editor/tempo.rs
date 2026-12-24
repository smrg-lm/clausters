//! **The multitrack's tempo and meters, changed** ([`crate::tempo_panel`]):
//! the verbs over its two maps and its panel's widgets, which are calls of
//! them.
//!
//! Every tempo is written through [`beats::retempo`], so the regions placed
//! in beats stay on theirs; a meter moves nothing, since bars are counted and
//! no region is placed by them.

use super::*;
use crate::tempo_panel::{self, Counted, Said};
use clausters_document::MultitrackIntent;
use clausters_document::multitrack::{beats, counted};

impl MultitrackEditor {
    /// What the multitrack is counted by.
    pub(super) fn counted(&self) -> Counted {
        let multitrack = self.multitrack();
        Counted {
            tempo: multitrack.tempo.clone(),
            map: projection::tempo_map(&multitrack),
            meters: multitrack
                .meter
                .iter()
                .map(|m| (m.at.0, m.beats, m.unit))
                .collect(),
            bars: projection::bars(&multitrack),
            metered: true,
        }
    }

    /// The panel's part of the window's corrections.
    pub(super) fn tempo_corrections(&self) -> Vec<Correction> {
        if !self.has_document() {
            return Vec::new();
        }
        let ids = &self.dialogs.ids;
        self.tempo_panel.corrections(ids, || self.counted())
    }

    /// The position cursor, in beats.
    fn cursor_beat(&self) -> f64 {
        projection::tempo_map(&self.multitrack()).beats_at(self.cursor)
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
                let label = tempo_panel::label(tag).into();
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
        let tempo = |tempo: Vec<_>| beats::retempo(&multitrack, &tempo);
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
        let name = self.dialogs.name(widget)?.to_string();
        let (counted, cursor) = (self.counted(), self.cursor_beat());
        let said = self
            .tempo_panel
            .said(&name, tag, values, &counted, cursor)?;
        let Some(said) = said else {
            // another change is chosen: what its fields say from here on is
            // of that one
            for id in self.tempo_panel.fields(&self.dialogs.ids) {
                self.gestures.close(id);
            }
            return Some((None, self.tempo_corrections()));
        };
        Some(self.tempo_said(widget, &said, out))
    }

    fn tempo_said(
        &mut self,
        widget: i64,
        said: &Said,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let answered = self.tempo_edits(said.verb, &said.asked).map(|edits| {
            let payloads = landing::to_payloads(&edits);
            let label = tempo_panel::label(said.verb).into();
            match i32::try_from(widget) {
                Ok(id) if said.field => self.run(id, payloads, label, Drawn::Owner, None, out),
                _ => self.edited(payloads, label, out),
            }
        });
        let (why, mut corrections) = answered.unwrap_or_else(|why| (Some(why), Vec::new()));
        if why.is_none() {
            self.tempo_panel.landed(said);
        }
        // the panel as it stands now, with the change that is chosen in it
        let ids: Vec<i64> = self.dialogs.ids.values().copied().map(i64::from).collect();
        let panel = self.tempo_corrections();
        corrections
            .retain(|c| !(ids.contains(&c.widget) && panel.iter().any(|p| p.widget == c.widget)));
        corrections.extend(panel);
        (why, corrections)
    }
}
