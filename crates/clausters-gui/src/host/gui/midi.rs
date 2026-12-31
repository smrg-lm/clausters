//! The desktop's MIDI **ports**: the host's own and each device's
//! (native-only -- a port other programs route into is a platform device).
//!
//! The front's whole job is the ports: hold the ones the preferences name open
//! for as long as the host runs, so a patchbay finds them there and what is
//! wired to them stays wired, say which there are, send out what an
//! application plays out of one, and, while some window has an element that
//! reads live MIDI or an application hears or records it, hand what comes in
//! to the applications and to the shared walk
//! (`crate::host::midi`), which reads the messages and delivers the notes --
//! the same walk a page's inputs feed.

use std::sync::Arc;

use clausters_midi::live::{Names, Ports};

use super::app::App;
use crate::host::front::Front;
use crate::host::midi::PORT;
use crate::host::midi_ports::PortNames;

/// The host's names as the ports take them.
fn fixed(PortNames { inputs, outputs }: PortNames) -> Names {
    Names { inputs, outputs }
}

impl App {
    /// The ports, open from here on; a machine with no MIDI goes without.
    pub(super) fn open_midi(&mut self) {
        match Ports::open(PORT, fixed(self.host.midi_fixed()), self.host.app_waker()) {
            Ok(ports) => {
                let ports = Arc::new(ports);
                let held = Arc::downgrade(&ports);
                self.host.set_midi_sender(Arc::new(move |to, at, bytes| {
                    if let Some(ports) = held.upgrade() {
                        ports.send(to, at, bytes);
                    }
                }));
                self.midi_ports = Some(ports);
            }
            Err(why) => tracing::info!("no MIDI: {why}"),
        }
    }

    /// The ports as the preferences now name them, and what came in, for whom
    /// takes it now.
    pub(super) fn turn_midi(&mut self, readers: &[(i32, i32)]) {
        let Some(ports) = &self.midi_ports else {
            return;
        };
        if let Some(names) = self.host.take_midi_fixed() {
            ports.keep(fixed(names));
        }
        if let Some(Names { inputs, outputs }) = ports.news() {
            for def in (self.host).midi_ports_are(Ok(PortNames { inputs, outputs })) {
                self.redraw(def);
            }
        }
        let wanted = !readers.is_empty() || self.host.applications_take_midi();
        ports.want(wanted);
        if wanted {
            self.drain_midi(readers);
        }
    }

    /// Drain the ports and deliver each note to every element that
    /// reads live MIDI, reporting whatever comes back the way a gesture's edit
    /// is reported.
    fn drain_midi(&mut self, readers: &[(i32, i32)]) {
        if let Some(ports) = &self.midi_ports {
            while let Some(msg) = ports.poll() {
                self.host
                    .midi_to_applications(&msg.from, &msg.bytes, msg.at);
                self.midi.feed(&msg.from, &msg.bytes);
            }
        }
        let notes = self.midi.notes();
        let effects = self.host.deliver_midi(readers, &notes, self.shm.as_deref());
        self.apply_gesture_effects(effects);
    }
}
