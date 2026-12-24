//! **The sequence's tempo and meters, changed** ([`crate::tempo_panel`]): the
//! verbs over its tempo map and its grid's meters, and its panel's widgets,
//! which are calls of them.
//!
//! A tempo is of the performance, so it is written in every format; the
//! meters of a sequence written as notation are its page's, and are written
//! there.

use super::*;
use crate::tempo_panel::{self, Counted, Said};
use clausters_document::multitrack::counted::Asked;

impl NotesEditor {
    /// What the sequence is counted by.
    fn counted(&self) -> Counted {
        let held = self.held();
        let tempo = held.tempo_changes();
        let map = held
            .tempo_map
            .clone()
            .unwrap_or_else(|| clausters_document::multitrack::counted::map_of(&[]));
        Counted {
            tempo,
            map,
            meters: held
                .meters()
                .iter()
                .map(|m| (held.meter_beat(m), m.count, m.unit))
                .collect(),
            bars: clausters_editing::notes::bars(&held),
            metered: held.format() != events::Format::Notation,
        }
    }

    /// The panel beside the roll.
    pub(super) fn tempo_panel_of(&self) -> crate::panels::Panel {
        let ids = &self.dialogs.ids;
        let counted = self.tempo_panel.shown.then(|| self.counted());
        self.tempo_panel
            .panel(ids, ids.get(RULER).copied(), counted.as_ref())
    }

    /// The panel's part of the window's corrections.
    pub(super) fn tempo_corrections(&self) -> Vec<Correction> {
        let ids = &self.dialogs.ids;
        self.tempo_panel.corrections(ids, || self.counted())
    }

    /// The edit a verb makes.
    fn tempo_edit(&self, verb: &str, asked: &Asked) -> Result<EventsIntent, String> {
        let beat = asked.beat.unwrap_or(self.cursor);
        let held = self.held();
        Ok(match verb {
            tempo_panel::SET_TEMPO => EventsIntent::Tempo {
                tempo_map: held.with_tempo(beat, asked)?,
            },
            tempo_panel::REMOVE_TEMPO => EventsIntent::Tempo {
                tempo_map: held.without_tempo(beat)?,
            },
            tempo_panel::SET_METER => EventsIntent::SetMeters {
                meters: held.with_meter(beat, asked)?,
            },
            _ => EventsIntent::SetMeters {
                meters: held.without_meter(beat)?,
            },
        })
    }

    /// **One of the panel's verbs**, from a script or the window: at the
    /// position cursor where no beat is named. Answers the refusal, if any.
    pub(super) fn tempo_verb(
        &mut self,
        verb: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<String> {
        let asked: Asked = crate::turn::verb_args(values).unwrap_or_default();
        match self.tempo_edit(verb, &asked) {
            Ok(edit) => self.record(edit, tempo_panel::label(verb), out),
            Err(why) => Some(why),
        }
    }

    /// **A widget of the panel, `name`, spoke**: `None` for one that is not
    /// its.
    pub(super) fn tempo_event(
        &mut self,
        widget: i64,
        name: &str,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let counted = self.counted();
        let said = self
            .tempo_panel
            .said(name, tag, values, &counted, self.cursor)?;
        let Some(said) = said else {
            // another change is chosen: what its fields say from here on is
            // of that one
            for id in self.tempo_panel.fields(&self.dialogs.ids) {
                self.gestures.close(id);
            }
            return Some((None, self.tempo_corrections()));
        };
        let why = self.tempo_said(widget, &said, out);
        let roll = self.widget.map_or(0, i64::from);
        Some((why, self.resync_widget(roll)))
    }

    fn tempo_said(&mut self, widget: i64, said: &Said, out: &mut Outcome) -> Option<String> {
        let edit = match self.tempo_edit(said.verb, &said.asked) {
            Ok(edit) => edit,
            Err(why) => return Some(why),
        };
        let label = tempo_panel::label(said.verb);
        let field = i32::try_from(widget).ok().filter(|_| said.field);
        let was = field.map(|id| (id, self.gestures.makes(id, None)));
        let why = self.record(edit, label, out);
        if let Some((id, was)) = was {
            self.gestures.made(id, why.is_some(), was);
            if out.record.is_some() {
                out.continuing = self.gestures.recorded(id);
            }
        }
        if why.is_none() {
            self.tempo_panel.landed(said);
        }
        why
    }
}
