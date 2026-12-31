//! **The MIDI ports as the host knows them**, whichever front holds them: the
//! ones there are, by name, which a menu lists and a client is told, and the
//! fixed ones the preferences ask for, which the front keeps open.
//!
//! The host opens none: a front with ports of its own (the desktop's) says
//! what it has with [`Host::midi_ports_are`] and takes what it is to keep
//! with [`Host::take_midi_fixed`], and a page's says the browser's devices,
//! which it asks for once something looks for them
//! ([`Host::midi_looked_for`]).

use std::cell::Cell;

use clausters_apps::preferences::{MIDI, Preferences, midi};
use clausters_core::wire::osc::OscType;
use serde_json::json;

use super::apps::app_reply;
use super::protocol::{GUI_MIDI_INPUTS, GUI_MIDI_OUTPUTS, int_arg};
use super::{ClientId, Host, HostEffect, diag};

/// Port names, those notes come in at and those they go out of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PortNames {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

/// What the host holds of them.
#[derive(Debug, Default)]
pub(super) struct MidiPorts {
    /// Those there are; none where the front has opened none.
    there: Option<PortNames>,
    /// The fixed ports asked for, until the front takes them.
    fixed: Option<PortNames>,
    /// Whether a list of them was opened, or one was asked for.
    looked_for: Cell<bool>,
}

impl MidiPorts {
    /// The inputs there are.
    pub(super) fn inputs(&self) -> Option<&[String]> {
        self.looked_for.set(true);
        self.there.as_ref().map(|there| &there.inputs[..])
    }

    /// The outputs there are.
    pub(super) fn outputs(&self) -> Option<&[String]> {
        self.looked_for.set(true);
        self.there.as_ref().map(|there| &there.outputs[..])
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
    /// **The MIDI ports there are**, as the front that holds them says them.
    pub fn midi_ports_are(&mut self, names: PortNames) {
        self.midi.there = Some(names);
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

    /// **Whether somebody looked for the MIDI ports**: a list of them opened,
    /// a client that asked, a message for one of them.
    #[must_use]
    pub fn midi_looked_for(&self) -> bool {
        self.midi.looked_for.get()
    }

    /// Somebody looks for them ([`Self::midi_looked_for`]).
    pub fn look_for_midi(&mut self) {
        self.midi.looked_for.set(true);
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
        let ports = match addr {
            GUI_MIDI_OUTPUTS => self.midi.outputs(),
            _ => self.midi.inputs(),
        };
        let names = json!(ports.unwrap_or_default());
        effects.push(HostEffect::Reply(app_reply(seq, Ok(names))));
    }
}
