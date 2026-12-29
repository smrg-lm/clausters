//! The desktop's MIDI **devices**: the host's port and what is wired to it
//! (native-only -- a port other programs route into is a platform device).
//!
//! The front's whole job is the port: hold it open for as long as the host
//! runs, so a patchbay finds it there and what is wired to it stays wired, say
//! which inputs there are, and, while some window has an element that reads
//! live MIDI or an application hears or records it, hand what comes out of it
//! to the applications and to the shared walk
//! (`crate::host::midi`), which reads the messages and delivers the notes --
//! the same walk a page's inputs feed.

use super::app::App;
use crate::host::front::Front;
use crate::host::midi::PORT;

impl App {
    /// The port, open from here on; a machine with no MIDI goes without.
    pub(super) fn open_midi(&mut self) {
        match clausters_midi::live::Inputs::open(PORT, self.host.app_waker()) {
            Ok(input) => self.midi_in = Some(input),
            Err(why) => tracing::info!("no MIDI input: {why}"),
        }
    }

    /// What came in at the port, for whom takes it now.
    pub(super) fn turn_midi(&mut self, readers: &[(i32, i32)]) {
        let Some(input) = &self.midi_in else { return };
        if let Some(names) = input.news() {
            self.host.midi_inputs_are(names);
        }
        let wanted = !readers.is_empty() || self.host.applications_take_midi();
        input.want(wanted);
        if wanted {
            self.drain_midi(readers);
        }
    }

    /// Drain the port and deliver each note to every element that
    /// reads live MIDI, reporting whatever comes back the way a gesture's edit
    /// is reported.
    fn drain_midi(&mut self, readers: &[(i32, i32)]) {
        if let Some(input) = &self.midi_in {
            while let Some(msg) = input.poll() {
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
