//! Live MIDI input over the OS's standard MIDI, via `midir` (transport).
//!
//! On Linux `midir` speaks the **ALSA sequencer** -- the same system MIDI any
//! controller or DAW uses -- so [`MidiHub::open`] creates the **virtual input
//! ports** the server boots with; anything routed into one (a keyboard through
//! the kernel, `aconnect`, a DAW) drives the engine. (Network MIDI is a separate
//! idea, deliberately out of scope here.)
//!
//! Threading mirrors the TCP transport ([`clausters_net::tcp`]): `midir` runs the
//! input callback on **its own thread**, which hands each channel-voice
//! message's bytes to the single-threaded command loop over an
//! [`mpsc`](std::sync::mpsc) channel; a **zero-length UDP datagram** to the
//! server's own address wakes the loop so the message is acted on at once,
//! without waiting for the periodic GC tick. The loop translates it on the
//! network thread (`CmdTranslator::translate_midi_bytes`, which runs it through
//! the MPE zones' decoder first); the audio thread is never touched.

use std::net::{SocketAddr, UdpSocket};
use std::sync::mpsc::{Receiver, Sender, channel};

use midir::os::unix::VirtualInput;
use midir::{MidiInput, MidiInputConnection};

/// The server side of the live MIDI transport: the decoded-message stream the
/// command loop drains. Holds the `midir` connections open (dropping it closes
/// the virtual ports and stops their threads).
pub struct MidiHub {
    events: Receiver<Came>,
    _ports: Vec<MidiInputConnection<()>>,
}

/// A message's bytes, when it came, in Unix seconds, and the number of the
/// port it came in at.
pub type Came = ([u8; 3], f64, u8);

impl MidiHub {
    /// Opens a virtual MIDI input port by each of `names`. `wake_target` is the
    /// server's own UDP address; an input thread pings it with a zero-length
    /// datagram whenever a message is queued, to wake the command loop.
    ///
    /// # Errors
    /// What the system says of a port it does not make.
    pub fn open(names: &[String], wake_target: SocketAddr) -> Result<Self, String> {
        let (tx, events) = channel();
        let ports = (0u8..)
            .zip(names)
            .map(|(port, name)| Self::port(port, name, wake_target, tx.clone()))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            events,
            _ports: ports,
        })
    }

    fn port(
        port: u8,
        name: &str,
        wake_target: SocketAddr,
        tx: Sender<Came>,
    ) -> Result<MidiInputConnection<()>, String> {
        let input = MidiInput::new("clausters").map_err(|e| e.to_string())?;
        // A throwaway socket the input thread uses only to send wake bytes.
        let wake = UdpSocket::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
        let took = move |_, bytes: &[u8], (): &mut ()| {
            let Some(&status) = bytes.first() else { return };
            // Only channel-voice messages reach the loop; system
            // messages (SysEx, clock, ...) are dropped here.
            if !(0x80..0xF0).contains(&status) {
                return;
            }
            let d1 = bytes.get(1).copied().unwrap_or(0);
            let d2 = bytes.get(2).copied().unwrap_or(0);
            let came = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64();
            if tx.send(([status, d1, d2], came, port)).is_ok() {
                let _ = wake.send_to(&[], wake_target);
            }
        };
        (input.create_virtual(name, took, ())).map_err(|e| e.to_string())
    }

    /// The next message, or `None` when the queue is drained.
    pub fn try_next(&self) -> Option<Came> {
        self.events.try_recv().ok()
    }
}
