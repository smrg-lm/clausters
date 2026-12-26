//! **How the take is listened to, in the window**: the parameters its two
//! controls show ([`crate::audio::listening`]), what a hand or a script makes
//! of them, and what the views are told.

use super::*;
use crate::audio::listening::{Control, Listening};
use crate::parameters::{Worth, answered, held_field, held_name};

impl AudioEditor {
    /// How the take is listened to.
    pub fn listening(&self) -> Listening {
        self.window_state.listening
    }

    /// **The ids its parameters have**, shared by the windows of its
    /// application.
    pub(crate) fn share_parameters(&mut self, ids: crate::parameters::Ids) {
        self.window_state.parameter_ids = ids;
    }

    /// The id `control` has at the host, the window's own.
    pub(crate) fn listening_id(&self, control: Control) -> Option<i32> {
        let name = held_name(self.window_state.widget?, control.name());
        self.window_state.parameter_ids.id(0, &name)
    }

    /// The control `widget` is the parameter of.
    pub(super) fn listened(&self, widget: i64) -> Option<(i32, Control)> {
        let id = i32::try_from(widget).ok()?;
        let name = self.window_state.parameter_ids.name(id)?;
        let field = held_field(&name, self.window_state.widget?)?;
        let control = Control::ALL.into_iter().find(|c| c.name() == field)?;
        Some((id, control))
    }

    fn listening_worth(&self, control: Control) -> Option<Worth> {
        Some(Worth {
            id: self.listening_id(control)?,
            value: self.window_state.listening.of(control),
            reads: None,
            default: Some(1.0),
        })
    }

    /// The window's `params`: none in a window with no toolbar to show them.
    pub(super) fn listening_declared(&self) -> Option<Value> {
        let worths = Control::ALL.map(|control| self.listening_worth(control));
        (!self.window_state.bare).then(|| worths.iter().flatten().map(Worth::declared).collect())
    }

    /// What stands on the toolbar after the clock.
    pub(super) fn listening_controls(&self) -> Vec<Value> {
        crate::audio::listening::controls(|control| {
            self.listening_id(control)
                .map_or(Value::Null, |id| json!({ "param": id }))
        })
    }

    /// **Changes how the take is listened to**: the controls that show it are
    /// told. What plays follows where the turn ends.
    pub(super) fn set_listening(&mut self, request: &Value) -> (Option<String>, Vec<Correction>) {
        let was = self.window_state.listening;
        if let Err(why) = self.window_state.listening.set(request) {
            return (Some(why), Vec::new());
        }
        let now = self.window_state.listening;
        let mut told: Vec<Correction> = Vec::new();
        if !self.window_state.bare {
            told.extend(
                Control::ALL
                    .into_iter()
                    .filter(|control| was.of(*control) != now.of(*control))
                    .filter_map(|control| self.listening_worth(control))
                    .map(|worth| worth.correction()),
            );
        }
        (None, told)
    }

    /// **A report of the parameter `id`**: a gesture's values set the gain as
    /// they come, and the speed once the hand lets go, with the last of them.
    /// A gain is glided to; a speed is the take read anew from where it is,
    /// which a hand passing over fifty of them would be heard doing.
    pub(super) fn listening_event(
        &mut self,
        (id, control): (i32, Control),
        tag: &str,
        values: &[Value],
    ) -> (Option<String>, Vec<Correction>) {
        let value = match (tag, control) {
            ("begin", Control::Speed) => {
                self.window_state.speeding = Some(None);
                return (None, Vec::new());
            }
            ("end", Control::Speed) => self.window_state.speeding.take().flatten(),
            ("begin" | "end", _) => None,
            _ => crate::turn::spoken_number(tag, values),
        };
        let Some(value) = value else {
            return (None, Vec::new());
        };
        if control == Control::Speed
            && let Some(last) = self.window_state.speeding.as_mut()
        {
            *last = Some(value);
            return (None, Vec::new());
        }
        let (refused, mut told) = self.set_listening(&json!({ control.name(): value }));
        let worth = self.listening_worth(control).map(|mut worth| {
            // the figure the control has is the one it is worth, but for what
            // single precision and the step left of it
            if (worth.value - value).abs() < 1e-5 {
                worth.value = value;
            }
            worth
        });
        answered(id, value, worth.as_ref(), &mut told);
        (refused, told)
    }
}
