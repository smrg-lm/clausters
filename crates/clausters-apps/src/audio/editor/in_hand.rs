//! **The process in hand**: the one process of the take the reader is
//! setting before it is rendered, and what is done with it.
//!
//! A process is entered by its panel (the gain curve's, or the list of
//! effects') and left by applying or cancelling it. One is in hand at a
//! time: showing one's panel puts the other's away. Whichever it is, it is
//! worked by the same four verbs, which stand at the head of its panel and
//! in the Process menu: **hear** it on the take as it plays, **apply** it
//! (rendered into the take), **reset** it to what it starts as, and
//! **cancel** it, which resets it and puts its panel away. A panel hidden by
//! its own switch keeps what was set for the next time it is shown.

use clausters_document::Point;
use clausters_document::multitrack::Effect;
use clausters_document::timebase::Second;

use super::operations::Command;
use super::*;

/// The widgets at the head of a process's panel, by name.
pub(super) const HEAR: &str = "process:hear";
pub(super) const APPLY: &str = "process:apply";
pub(super) const RESET: &str = "process:reset";
pub(super) const CANCEL: &str = "process:cancel";

/// Why an act on the process in hand is refused with none.
pub(super) const NONE: &str = "no process is in hand: show the gain envelope or the processes";

/// The verbs that act on the process in hand.
pub(super) const VERBS: [&str; 4] = ["hear_process", "apply", "reset_process", "cancel_process"];

pub(super) fn names() -> Vec<String> {
    [HEAR, APPLY, RESET, CANCEL].map(String::from).to_vec()
}

/// The verb a widget of the head is, by its name.
pub(super) fn verb_of(name: &str) -> Option<&'static str> {
    Some(match name {
        HEAR => "hear_process",
        APPLY => "apply",
        RESET => "reset_process",
        CANCEL => "cancel_process",
        _ => return None,
    })
}

/// Which process is in hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InHand {
    /// The gain curve, over the take.
    Gain,
    /// The list of effects.
    Effects,
}

impl InHand {
    /// The process as its panel is named, which is what a client reads.
    pub(super) fn name(self) -> &'static str {
        match self {
            InHand::Gain => ENVELOPE_PANEL,
            InHand::Effects => PROCESSES_PANEL,
        }
    }
}

impl AudioEditor {
    /// **The process in hand** on the file in focus: the one whose panel
    /// stands. A file whose curve is shown has the curve in hand.
    #[must_use]
    pub fn in_hand(&self) -> Option<InHand> {
        if !self.open_files.open {
            None
        } else if self.envelope_panel() {
            Some(InHand::Gain)
        } else if self.window_state.processes_visible {
            Some(InHand::Effects)
        } else {
            None
        }
    }

    /// Whether the process in hand is heard as the take plays.
    #[must_use]
    pub fn hearing(&self) -> bool {
        self.window_state.hearing && self.in_hand().is_some()
    }

    /// **The operation that applies the process in hand**, or why there is
    /// nothing to apply. The defs a list of effects names are the context's
    /// to read ([`crate::editing::Editing`]).
    pub(crate) fn apply_command(&self) -> Result<Command, String> {
        match self.in_hand() {
            None => Err(NONE.into()),
            Some(InHand::Gain) if envelope::flat(&self.file) => {
                Err("the gain envelope is flat".into())
            }
            Some(InHand::Gain) => Ok(Command::ApplyGain),
            Some(InHand::Effects) if self.window_state.processes.is_empty() => {
                Err("the processes' list is empty".into())
            }
            Some(InHand::Effects) => Ok(Command::Process(Box::new(process::Process {
                processes: self.window_state.processes.clone(),
                ..Default::default()
            }))),
        }
    }

    /// **The operation an act on the process in hand is**, when it is one:
    /// applying either, and resetting the curve, which is the document's. A
    /// list of effects is the window's, so its reset is no operation.
    pub(crate) fn in_hand_command(&self, verb: &str) -> Option<Command> {
        match verb {
            "apply" => self.apply_command().ok(),
            "reset_process" | "cancel_process" if self.in_hand() == Some(InHand::Gain) => {
                Some(Command::ResetGain {
                    cancel: verb == "cancel_process",
                })
            }
            _ => None,
        }
    }

    /// **An act on the process in hand that is no operation**: whether it is
    /// heard (`on`, the other way with none), the list of effects emptied,
    /// and the reason an apply or a reset is refused. `None` for a verb that
    /// is none of the four.
    pub(super) fn in_hand_act(
        &mut self,
        verb: &str,
        on: Option<bool>,
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        if !VERBS.contains(&verb) {
            return None;
        }
        let Some(held) = self.in_hand() else {
            return Some((Some(NONE.into()), Vec::new()));
        };
        Some(match (verb, held) {
            ("hear_process", _) => {
                self.window_state.hearing = on.unwrap_or(!self.window_state.hearing);
                (None, self.hearing_corrections())
            }
            ("reset_process" | "cancel_process", InHand::Effects) => {
                self.window_state.processes.clear();
                if verb == "cancel_process" {
                    self.set_processes_shown(false);
                }
                out.restructure = true;
                (None, Vec::new())
            }
            // an operation the context carries out, refused here when it has
            // nothing to do
            ("apply", _) => (self.apply_command().err(), Vec::new()),
            _ => (None, Vec::new()),
        })
    }

    /// A widget of a process's panel's head spoke.
    pub(super) fn in_hand_event(
        &mut self,
        name: &str,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let verb = verb_of(name)?;
        let on = if verb == "hear_process" {
            // a switch says its value, with or without a tag before it
            let value = values.first().map(number).or_else(|| tag.parse().ok());
            let Some(value) = value else {
                return Some((None, Vec::new()));
            };
            Some(value != 0.0)
        } else if crate::panels::clicked(tag) {
            None
        } else {
            return Some((None, Vec::new()));
        };
        self.in_hand_act(verb, on, out)
    }

    /// **The head of a process's panel**, the same for every process.
    pub(super) fn in_hand_head(&self) -> Vec<Value> {
        let ids = &self.window_state.dialogs.ids;
        let button = |name: &str, label: &str| json!({"type": "button", "id": ids.get(name), "label": label});
        vec![
            json!({"type": "toggle", "id": ids.get(HEAR), "label": "Hear",
                "value": self.window_state.hearing}),
            crate::forms::buttons(&[
                button(APPLY, "Apply"),
                button(RESET, "Reset"),
                button(CANCEL, "Cancel"),
            ]),
        ]
    }

    /// The switch as it stands, for the panel that shows it.
    pub(super) fn hearing_corrections(&self) -> Vec<Correction> {
        let id = self.window_state.dialogs.ids.get(HEAR);
        id.filter(|_| self.in_hand().is_some())
            .map(|&id| Correction {
                widget: i64::from(id),
                props: json!({"value": self.window_state.hearing}),
            })
            .into_iter()
            .collect()
    }

    /// **The gain curve `file` is heard through** as it plays: its own,
    /// while it is shown and not flat.
    pub(super) fn heard_gain<'a>(&self, file: &'a AudioFileState) -> Option<&'a [Point<Second>]> {
        (self.window_state.hearing && self.curve_shown(file) && !envelope::flat(file))
            .then(|| &file.contents.automation[0].points[..])
    }

    /// Whether `file`'s gain curve is over it, in a window that shows one.
    pub(super) fn curve_shown(&self, file: &AudioFileState) -> bool {
        self.window_state.envelope_widget.is_some()
            && file.contents.automation.first().is_some_and(|a| a.visible)
    }

    /// **The list of effects file `file` is heard through** as it plays,
    /// empty when it is heard as it is.
    pub(crate) fn heard_effects(&self, file: u64) -> &[Effect] {
        let window = &self.window_state;
        let curve = self
            .open_file_state(file)
            .is_some_and(|file| self.curve_shown(file));
        if window.hearing && window.processes_visible && !curve {
            &window.processes
        } else {
            &[]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered() -> AudioEditor {
        let mut e =
            new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":48000}"#).unwrap();
        let names: Value =
            serde_json::from_str(&call_json(&mut e, r#"{"verb":"dialogs"}"#)).unwrap();
        let ids: serde_json::Map<String, Value> = names["dialogs"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str().unwrap().to_string(), json!(100 + i)))
            .collect();
        let window = json!({"verb": "window", "widget": 10, "pane": 11, "envelope": 12,
            "window": 900, "dialogs": ids});
        call_json(&mut e, &window.to_string());
        e.window_state.window = Some(900);
        e
    }

    fn said(e: &mut AudioEditor, widget: i32, args: Vec<Value>) -> Outcome {
        let mut all = vec![json!(widget), json!(1), json!(1)];
        all.extend(args);
        let event = Event {
            addr: "/gui_event".into(),
            args: all,
        };
        e.event(&event, 1)
    }

    fn reason(out: &Outcome) -> Value {
        serde_json::to_value(&out.answer).unwrap()["reason"].clone()
    }

    /// **With no process in hand the four verbs are refused**, each saying
    /// why, and the menu offers none of them.
    #[test]
    fn with_nothing_in_hand_there_is_nothing_to_do() {
        let mut e = numbered();
        let states = e.actions(0, ServerInstance::default(), false, false, false, false);
        for verb in VERBS {
            assert!(!states[verb].enabled, "{verb}");
            assert_eq!(reason(&said(&mut e, 900, vec![json!(verb)])), NONE);
        }
    }

    /// **A process is heard from the moment it is taken in hand**, until its
    /// switch, its panel put away or its render says otherwise; the menu's
    /// entry, the panel's switch and a script say the same.
    #[test]
    fn a_process_in_hand_is_heard_until_it_is_told_not_to() {
        let mut e = numbered();
        e.show_envelope(true, &mut Outcome::default());
        assert!(e.hearing());
        assert!(e.heard_gain(&e.file).is_none(), "a flat curve is nothing");
        e.act(
            &json!({"verb": "setautomation", "points": [0, 0.5, 1, 0]}),
            1,
        );
        let through = e.held_takes(48_000.0, |_, _| true).remove(0);
        assert_eq!(through.gain.as_ref().map(|g| g.points.len()), Some(1));
        let out = said(&mut e, 900, vec![json!("hear_process")]);
        assert!(!e.hearing() && !out.restructure);
        let as_it_is = e.held_takes(48_000.0, |_, _| true).remove(0);
        assert!(as_it_is.gain.is_none());
        assert_ne!(through.revision, as_it_is.revision, "the engine is told");
        // the panel's switch says its value
        let hear = e.window_state.dialogs.ids[HEAR];
        said(&mut e, hear, vec![json!(1)]);
        assert!(e.hearing());
        e.act(&json!({"verb": "hear_process", "on": false}), 1);
        assert!(!e.hearing());
        // the next process taken in hand is heard again
        e.set_processes_shown(true);
        assert!(e.hearing());
        assert!(e.heard_gain(&e.file).is_none(), "the curve is put away");
        e.window_state.processes = vec![Effect::new(1, "verb")];
        let file = e.file.id.0 as u64;
        assert_eq!(e.heard_effects(file).len(), 1);
        e.processed(e.processes().to_vec());
        assert!(e.heard_effects(file).is_empty(), "it is in the take now");
        assert_eq!(e.processes().len(), 1, "and in the panel still");
    }

    /// **Reset is the process as it starts and Cancel puts it away too**,
    /// from the panel's buttons, whichever process is in hand.
    #[test]
    fn a_reset_keeps_the_panel_and_a_cancel_puts_it_away() {
        let mut e = numbered();
        let id = |e: &AudioEditor, name: &str| e.window_state.dialogs.ids[name];
        e.set_processes_shown(true);
        for (button, stays) in [(RESET, true), (CANCEL, false)] {
            e.window_state.processes = vec![Effect::new(1, "verb")];
            let widget = id(&e, button);
            said(&mut e, widget, vec![json!("press")]);
            assert_eq!(e.processes().len(), 1, "a press is no click");
            assert!(said(&mut e, widget, vec![json!("click")]).restructure);
            assert!(e.processes().is_empty());
            assert_eq!(e.processes_panel(), stays);
        }
        // the curve's is the document's: an operation, with its entry
        e.show_envelope(true, &mut Outcome::default());
        let click = |e: &AudioEditor, button: &str| Event {
            addr: "/gui_event".into(),
            args: vec![json!(id(e, button)), json!(1), json!(1), json!("click")],
        };
        for (button, cancel) in [(RESET, false), (CANCEL, true)] {
            let Some(Command::ResetGain { cancel: said }) = e.command_for(&click(&e, button))
            else {
                panic!("{button}");
            };
            assert_eq!(said, cancel);
        }
        e.act(
            &json!({"verb": "setautomation", "points": [0, 0.5, 1, 0]}),
            1,
        );
        let mut out = Outcome::default();
        e.reset_envelope(false, &mut out);
        assert!(out.record.is_some() && e.envelope_panel());
        assert_eq!(e.envelope_quads(false)[1], 1.0);
        e.reset_envelope(true, &mut out);
        assert!(!e.envelope_panel());
    }
}
