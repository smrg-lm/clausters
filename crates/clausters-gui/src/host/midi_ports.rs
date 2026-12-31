//! **The MIDI ports as the host knows them**, whichever front holds them: the
//! ones there are, by name, which a menu lists and a client is told, and the
//! fixed ones the preferences ask for, which the front keeps open.
//!
//! The host opens none: a front with ports of its own (the desktop's) says
//! what it has with [`Host::midi_ports_are`] and takes what it is to keep
//! with [`Host::take_midi_fixed`], and a page's says the browser's devices,
//! which it asks for once something looks for them
//! ([`Host::midi_looked_for`]), and where that stands while there are none
//! ([`NoPorts`]).

use clausters_apps::preferences::{MIDI, Preferences, midi};
use clausters_core::wire::osc::OscType;
use serde_json::json;

use super::apps::app_reply;
use super::menu::EntryKind;
pub use super::menu::NoPorts;
use super::protocol::{GUI_MIDI_INPUTS, GUI_MIDI_OUTPUTS, int_arg};
use super::{ClientId, Host, HostEffect, diag};

/// Port names, those notes come in at and those they go out of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PortNames {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

/// What the host holds of them.
#[derive(Debug)]
pub(super) struct MidiPorts {
    /// Those there are, or why there are none.
    there: Result<PortNames, NoPorts>,
    /// The fixed ports asked for, until the front takes them.
    fixed: Option<PortNames>,
    /// Whether somebody looks for them, until they are refused.
    looked_for: bool,
    /// Whether a list of them was open when last looked at.
    listed: bool,
}

impl Default for MidiPorts {
    fn default() -> Self {
        Self {
            there: Err(NoPorts::default()),
            fixed: None,
            looked_for: false,
            listed: false,
        }
    }
}

impl MidiPorts {
    /// The inputs there are.
    pub(super) fn inputs(&self) -> Result<&[String], NoPorts> {
        (self.there.as_ref()).map_or_else(|why| Err(*why), |there| Ok(&there.inputs[..]))
    }

    /// The outputs there are.
    pub(super) fn outputs(&self) -> Result<&[String], NoPorts> {
        (self.there.as_ref()).map_or_else(|why| Err(*why), |there| Ok(&there.outputs[..]))
    }
}

/// The fixed ports `chosen` asks for.
fn fixed(chosen: &Preferences) -> PortNames {
    PortNames {
        inputs: chosen.names(MIDI, midi::INPUTS),
        outputs: chosen.names(MIDI, midi::OUTPUTS),
    }
}

impl Host {
    /// **The MIDI ports there are**, as the front that holds them says them,
    /// or why there are none. A list of them that is open says so at once.
    /// Refused, nobody looks for them any more: the next to do so asks again.
    /// Answers the windows whose picture changed.
    #[must_use]
    pub fn midi_ports_are(&mut self, there: Result<PortNames, NoPorts>) -> Vec<i32> {
        if matches!(there, Err(NoPorts::Refused | NoPorts::Unsupported)) {
            self.midi.looked_for = false;
        }
        if self.midi.there == there {
            return Vec::new();
        }
        self.midi.there = there;
        let asked = |p: &super::popup::Popups| p.stack.as_ref()?.asked.as_ref().map(|(of, _)| *of);
        let mut of: Vec<i32> = self.popups.values().filter_map(asked).collect();
        of.sort_unstable();
        of.dedup();
        of.into_iter()
            .flat_map(|def| self.reread_popups(def))
            .collect()
    }

    /// Whether the ports were asked for and refused.
    #[must_use]
    pub fn midi_refused(&self) -> bool {
        matches!(
            self.midi.there,
            Err(NoPorts::Refused | NoPorts::Unsupported)
        )
    }

    /// The fixed MIDI ports the preferences ask for.
    #[must_use]
    pub fn midi_fixed(&self) -> PortNames {
        fixed(self.preferences())
    }

    /// [`Self::midi_fixed`], where they are others than when last taken.
    pub fn take_midi_fixed(&mut self) -> Option<PortNames> {
        self.midi.fixed.take()
    }

    /// The preferences go from `was` to `now`: ports made or closed are the
    /// front's to take.
    pub(super) fn midi_preferred(&mut self, was: &Preferences, now: &Preferences) {
        let asked = fixed(now);
        if asked != fixed(was) {
            self.midi.fixed = Some(asked);
        }
    }

    /// **Whether somebody looks for the MIDI ports**: a list of them opened
    /// ([`Self::note_midi_lists`]), a client that asked, a message for one of
    /// them.
    #[must_use]
    pub fn midi_looked_for(&self) -> bool {
        self.midi.looked_for
    }

    /// Somebody looks for them ([`Self::midi_looked_for`]).
    pub fn look_for_midi(&mut self) {
        self.midi.looked_for = true;
    }

    /// **A list of the ports that was opened since this was last asked** looks
    /// for them: the list itself, and not the menu it is an entry of, which is
    /// opened for much else.
    pub fn note_midi_lists(&mut self) {
        let lists = |stack: &super::popup::Stack| {
            let Some((_, sent)) = &stack.asked else {
                return false;
            };
            stack.levels.iter().any(|level| {
                let Some((&last, above)) = level.path.split_last() else {
                    return false;
                };
                let list = above.iter().try_fold(&sent[..], |list, &row| {
                    list.get(row).and_then(super::menu::Entry::submenu)
                });
                let row = list.and_then(|list| list.get(last));
                row.is_some_and(|row| matches!(row.kind, EntryKind::MidiPorts(_)))
            })
        };
        let mut open = self.popups.values().filter_map(|p| p.stack.as_ref());
        let listed = open.any(lists);
        self.midi.looked_for |= listed && !self.midi.listed;
        self.midi.listed = listed;
    }

    /// `/gui_midi_inputs <seq>` ([`GUI_MIDI_INPUTS`]) and
    /// `/gui_midi_outputs <seq>` ([`GUI_MIDI_OUTPUTS`]), by `addr`.
    pub(super) fn on_midi_ports(
        &mut self,
        addr: &str,
        args: &[OscType],
        from: ClientId,
        effects: &mut Vec<HostEffect>,
    ) {
        debug_assert!([GUI_MIDI_INPUTS, GUI_MIDI_OUTPUTS].contains(&addr));
        let Some(seq) = int_arg(args, 0) else {
            return diag::warn!("{from}: {addr} needs a seq");
        };
        self.look_for_midi();
        let ports = match addr {
            GUI_MIDI_OUTPUTS => self.midi.outputs(),
            _ => self.midi.inputs(),
        };
        let names = json!(ports.unwrap_or_default());
        effects.push(HostEffect::Reply(app_reply(seq, Ok(names))));
    }
}
