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

/// The switch at the head of a process's panel, by name: its buttons are the
/// menu's verbs, and have none.
pub(super) const HEAR: &str = "process:hear";

/// Why an act on the process in hand is refused with none.
pub(super) const NONE: &str = "no process is in hand: show the gain envelope or the processes";

/// The verbs that act on the process in hand.
pub(super) const VERBS: [&str; 4] = ["hear_process", "apply", "reset_process", "cancel_process"];

pub(super) fn names() -> Vec<String> {
    vec![HEAR.into()]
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
            Some(InHand::Effects) => {
                let process = process::Process {
                    processes: self.window_state.processes.clone(),
                    ..Default::default()
                };
                if !process.heard() {
                    return Err(process::ALL_BYPASSED.into());
                }
                Ok(Command::Process(Box::new(process)))
            }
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
                self.window_state.applied_over = None;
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

    /// The switch of a process's panel's head spoke.
    pub(super) fn in_hand_event(
        &mut self,
        name: &str,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        if name != HEAR {
            return None;
        }
        // a switch says its value, with or without a tag before it
        let value = values.first().map(number).or_else(|| tag.parse().ok());
        let Some(value) = value else {
            return Some((None, Vec::new()));
        };
        self.in_hand_act("hear_process", Some(value != 0.0), out)
    }

    /// **The head of a process's panel**, the same for every process. Its
    /// buttons are tools over the menu's verbs, so each is available exactly
    /// when its entry is.
    pub(super) fn in_hand_head(&self) -> Vec<Value> {
        let ids = &self.window_state.dialogs.ids;
        let button = |verb: &str, label: &str| json!({"type": "button", "variant": "outline", "verb": verb, "label": label});
        vec![
            json!({"type": "toggle", "id": ids.get(HEAR), "label": "Hear",
                "value": self.window_state.hearing}),
            crate::forms::buttons(&[
                button("apply", "Apply"),
                button("reset_process", "Reset"),
                button("cancel_process", "Cancel"),
            ]),
        ]
    }

    /// **Whether Apply has something to render now**: what is over the
    /// selection, or a gain curve that is not flat.
    pub(crate) fn applies(&self) -> bool {
        let over = self.in_hand() != Some(InHand::Effects) || self.selected().is_some();
        over && self.banded("apply").is_none() && self.apply_command().is_ok()
    }

    /// What the file in focus has selected, by the file's number.
    fn selected(&self) -> Option<(i64, (u64, u64))> {
        let span = self.file.presentation.selection?;
        Some((self.focused_file(), span))
    }

    /// **A list just applied is heard no more**, being in the take it was
    /// applied to, until another span is selected ([`Self::heard_again`]).
    pub(super) fn heard_until_selected(&mut self) {
        if std::mem::take(&mut self.window_state.hearing) {
            self.window_state.applied_over = self.selected();
        }
    }

    /// **A list applied is heard again over another selection**, which it is
    /// not in: Hear goes back on, unless a hand turned it off since. Answers
    /// what tells the switch.
    pub(crate) fn heard_again(&mut self) -> Vec<Correction> {
        let applied = self.window_state.applied_over;
        let now = self.selected();
        if applied.is_none() || now.is_none() || now == applied {
            return Vec::new();
        }
        self.window_state.applied_over = None;
        self.window_state.hearing = true;
        self.hearing_corrections()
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
    /// empty when it is heard as it is. **With nothing selected every one is
    /// bypassed**, since Apply renders a selection and nothing else; their
    /// nodes stay, and so does a plugin's own editor over one.
    pub(crate) fn heard_effects(&self, file: u64) -> Vec<Effect> {
        let window = &self.window_state;
        let state = self.open_file_state(file);
        let curve = state.is_some_and(|file| self.curve_shown(file));
        if !window.hearing || !window.processes_visible || curve {
            return Vec::new();
        }
        let selected = state.is_some_and(|file| file.presentation.selection.is_some());
        if selected {
            window.processes.clone()
        } else {
            crate::effects::all_bypassed(&window.processes, 0, true, &[])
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
        assert!(e.heard_effects(file)[0].bypass, "nothing is selected");
        e.set_span(Some((0.1, 0.2)));
        assert!(!e.heard_effects(file)[0].bypass);
        e.processed(e.processes().to_vec());
        assert!(e.heard_effects(file).is_empty(), "it is in the take now");
        assert_eq!(e.processes().len(), 1, "and in the panel still");
    }

    /// **A list applied is heard again over another selection**, and not over
    /// the one it was applied to, over none, or once a hand turned it off.
    #[test]
    fn a_list_applied_is_heard_again_over_another_selection() {
        let mut e = numbered();
        e.set_processes_shown(true);
        e.window_state.processes = vec![Effect::new(1, "verb")];
        e.set_span(Some((0.1, 0.2)));
        e.processed(e.processes().to_vec());
        assert!(e.heard_again().is_empty() && !e.hearing(), "the same span");
        e.set_span(None);
        assert!(e.heard_again().is_empty() && !e.hearing(), "none");
        e.set_span(Some((0.3, 0.4)));
        let told = e.heard_again();
        assert_eq!(told[0].props, json!({"value": true}));
        assert!(e.hearing());
        e.processed(e.processes().to_vec());
        e.act(&json!({"verb": "hear_process", "on": false}), 1);
        e.set_span(Some((0.5, 0.6)));
        assert!(e.heard_again().is_empty() && !e.hearing(), "the hand's");
    }

    /// **Reset is the process as it starts and Cancel puts it away too**,
    /// whichever process is in hand; the panel's buttons are the verbs the
    /// menu's entries are.
    #[test]
    fn a_reset_keeps_the_panel_and_a_cancel_puts_it_away() {
        let mut e = numbered();
        e.set_processes_shown(true);
        let head = json!(e.in_hand_head()).to_string();
        for verb in VERBS.iter().filter(|verb| **verb != "hear_process") {
            assert!(head.contains(&format!(r#""verb":"{verb}""#)), "{verb}");
        }
        for (verb, stays) in [("reset_process", true), ("cancel_process", false)] {
            e.window_state.processes = vec![Effect::new(1, "verb")];
            assert!(said(&mut e, 900, vec![json!(verb)]).restructure);
            assert!(e.processes().is_empty());
            assert_eq!(e.processes_panel(), stays);
        }
        // the curve's is the document's: an operation, with its entry
        e.show_envelope(true, &mut Outcome::default());
        let picked = |verb: &str| Event {
            addr: "/gui_event".into(),
            args: vec![json!(900), json!(1), json!(1), json!(verb)],
        };
        for (verb, cancel) in [("reset_process", false), ("cancel_process", true)] {
            let Some(Command::ResetGain { cancel: said }) = e.command_for(&picked(verb)) else {
                panic!("{verb}");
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
