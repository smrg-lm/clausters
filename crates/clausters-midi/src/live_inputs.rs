//! **The MIDI input a program offers and the devices it listens to**, held for
//! as long as it runs: one port other programs route into, and every keyboard
//! or controller connected, those plugged in later included, each message with
//! the name of what sent it ([`crate::inputs::names`]).
//!
//! On Linux they are one port of ALSA's sequencer, which each device is
//! subscribed to: a patchbay shows the program once, with its devices wired to
//! it, and one that a hand wires too is the same wire. Elsewhere a system tells
//! a port nothing of who sends to it, so each device is a connection of its own.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// **One message**, as raw bytes: where it came in, and at which Unix second.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub from: Arc<str>,
    pub at: f64,
    pub bytes: Vec<u8>,
}

/// What the holder and the thread of the input share.
struct Shared {
    names: Mutex<Vec<String>>,
    /// Whether the names are others than when they were last read.
    news: AtomicBool,
    /// Whether anybody wants the messages: unread, they are dropped as they
    /// come and nobody is woken.
    wanted: AtomicBool,
    tx: Mutex<Sender<Heard>>,
    woken: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    /// A message handed over, where it is wanted. A clock and an active sensing
    /// come many times a second and play nothing.
    fn took(&self, from: &Arc<str>, bytes: &[u8]) {
        let idle = matches!(bytes.first(), None | Some(0xF8 | 0xFE));
        if idle || !self.wanted.load(Ordering::Relaxed) {
            return;
        }
        let at =
            (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0.0, |since| since.as_secs_f64());
        let heard = Heard {
            from: Arc::clone(from),
            at,
            bytes: bytes.to_vec(),
        };
        let tx = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        if tx.send(heard).is_ok() {
            (self.woken)();
        }
    }

    /// The inputs there are now.
    fn listed(&self, now: Vec<String>) {
        let mut names = self.names.lock().unwrap_or_else(|e| e.into_inner());
        if *names != now {
            *names = now;
            drop(names);
            self.news.store(true, Ordering::Release);
            (self.woken)();
        }
    }
}

/// **The program's MIDI input, open.** Dropping it closes the port and lets go
/// of the devices.
pub struct Inputs {
    events: Receiver<Heard>,
    shared: Arc<Shared>,
    _running: system::Running,
}

impl Inputs {
    /// Opens the port `name` and listens to every device. `woken` is called on
    /// the input's thread as a message is queued and as a device comes or goes.
    ///
    /// # Errors
    /// What the system says of a port it does not make.
    pub fn open(name: &str, woken: impl Fn() + Send + Sync + 'static) -> Result<Inputs, String> {
        let (tx, events) = channel();
        let shared = Arc::new(Shared {
            names: Mutex::default(),
            news: AtomicBool::new(false),
            wanted: AtomicBool::new(false),
            tx: Mutex::new(tx),
            woken: Box::new(woken),
        });
        let running = system::Running::start(name, Arc::clone(&shared))?;
        Ok(Inputs {
            events,
            shared,
            _running: running,
        })
    }

    /// The next message, if one waits.
    #[must_use]
    pub fn poll(&self) -> Option<Heard> {
        self.events.try_recv().ok()
    }

    /// **The inputs there are**, by name: the devices connected and what is
    /// routed into the port.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        let names = self.shared.names.lock();
        names.unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// [`Self::names`], where they changed since this was last asked.
    #[must_use]
    pub fn news(&self) -> Option<Vec<String>> {
        let changed = self.shared.news.swap(false, Ordering::Acquire);
        changed.then(|| self.names())
    }

    /// Whether what comes in is handed over or dropped, with what waits.
    pub fn want(&self, wanted: bool) {
        self.shared.wanted.store(wanted, Ordering::Relaxed);
        if !wanted {
            while self.poll().is_some() {}
        }
    }
}

/// ALSA's sequencer.
#[cfg(target_os = "linux")]
mod system {
    use std::collections::HashMap;
    use std::ffi::CString;
    use std::io::Write;
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;

    use alsa::Direction;
    use alsa::poll::{Descriptors, poll, pollfd};
    use alsa::seq::{
        Addr, ClientIter, EventType, MidiEvent, PortCap, PortInfo, PortIter, PortSubscribe,
        PortSubscribeIter, PortType, QuerySubsType, Seq,
    };

    use super::Shared;

    /// The thread that reads the port, until this is dropped.
    pub struct Running {
        stop: UnixStream,
    }

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.stop.write_all(&[0]);
        }
    }

    /// The port and who sends to it.
    struct Port {
        seq: Seq,
        /// Where the messages come.
        port: Addr,
        /// Where the system says what came and went.
        news: Addr,
        senders: HashMap<Addr, Arc<str>>,
    }

    fn said(e: alsa::Error) -> String {
        e.to_string()
    }

    impl Port {
        fn open(name: &str) -> Result<Port, String> {
            let seq = Seq::open(None, None, true).map_err(said)?;
            // the client is called as the port, so that a patchbay says whose
            // it is: a server's beside it is another
            let client = CString::new(name).map_err(|e| e.to_string())?;
            seq.set_client_name(&client).map_err(said)?;
            let made = |name: &str, caps: PortCap| {
                let mut info = PortInfo::empty().map_err(said)?;
                let name = CString::new(name).map_err(|e| e.to_string())?;
                info.set_name(&name);
                info.set_capability(caps);
                info.set_type(PortType::MIDI_GENERIC | PortType::APPLICATION);
                info.set_midi_channels(16);
                seq.create_port(&info).map_err(said)?;
                Ok::<_, String>(Addr {
                    client: seq.client_id().map_err(said)?,
                    port: info.get_port(),
                })
            };
            let port = made(name, PortCap::WRITE | PortCap::SUBS_WRITE)?;
            let news = made("news", PortCap::WRITE | PortCap::NO_EXPORT)?;
            let port = Port {
                seq,
                port,
                news,
                senders: HashMap::new(),
            };
            port.wire(Addr::system_announce(), port.news);
            Ok(port)
        }

        /// `from` sends to `to`; one that does already goes on.
        fn wire(&self, from: Addr, to: Addr) {
            let Ok(wire) = PortSubscribe::empty() else {
                return;
            };
            wire.set_sender(from);
            wire.set_dest(to);
            let _ = self.seq.subscribe_port(&wire);
        }

        /// **Every device wired to the port**, but `gone`, and the names of
        /// all that sends to it.
        fn look(&mut self, wires: bool) -> Vec<String> {
            let routed: Vec<Addr> =
                PortSubscribeIter::new(&self.seq, self.port, QuerySubsType::WRITE)
                    .map(|wire| wire.get_sender())
                    .collect();
            let mut found: Vec<(Addr, String)> = Vec::new();
            for client in ClientIter::new(&self.seq) {
                let number = client.get_client();
                let called = client.get_name().unwrap_or_default().to_string();
                for port in PortIter::new(&self.seq, number) {
                    let at = port.addr();
                    let read = PortCap::READ | PortCap::SUBS_READ;
                    let device = port.get_type().contains(PortType::HARDWARE)
                        && port.get_capability().contains(read);
                    if device || routed.contains(&at) {
                        let name = port.get_name().unwrap_or_default();
                        found.push((at, format!("{called}:{name} {number}:{}", at.port)));
                        if device && wires && !routed.contains(&at) {
                            self.wire(at, self.port);
                        }
                    }
                }
            }
            let listed: Vec<String> = found.iter().map(|(_, raw)| raw.clone()).collect();
            let names = crate::inputs::names(&listed);
            self.senders = (found.iter().zip(&names))
                .filter_map(|((at, _), name)| Some((*at, Arc::from(name.as_deref()?))))
                .collect();
            names.into_iter().flatten().collect()
        }
    }

    impl Running {
        pub fn start(name: &str, shared: Arc<Shared>) -> Result<Running, String> {
            let mut port = Port::open(name)?;
            let coder = MidiEvent::new(256).map_err(said)?;
            coder.enable_running_status(false);
            let (stop, stopped) = UnixStream::pair().map_err(|e| e.to_string())?;
            shared.listed(port.look(true));
            // the coder is the thread's own from here on
            let coder = Coder(coder);
            clausters_core::platform::threads::spawn("midi-input", move || {
                let coder = coder;
                read(&mut port, &coder, &stopped, &shared);
            })
            .map_err(|e| e.to_string())?;
            Ok(Running { stop })
        }
    }

    /// The decoder, which one thread at a time holds.
    struct Coder(MidiEvent);

    // SAFETY: a plain allocation with no tie to the thread that made it.
    unsafe impl Send for Coder {}

    /// Reads the port until `stopped` has something to say.
    fn read(port: &mut Port, coder: &Coder, stopped: &UnixStream, shared: &Shared) {
        let mut buffer = [0u8; 256];
        loop {
            let Ok(mut fds) = (&port.seq, Some(Direction::Capture)).get() else {
                return;
            };
            fds.push(pollfd {
                fd: stopped.as_raw_fd(),
                events: 1,
                revents: 0,
            });
            if poll(&mut fds, -1).is_err() {
                continue;
            }
            if fds.last().is_some_and(|fd| fd.revents != 0) {
                return;
            }
            // what came, whether a port came or went, and whether one started
            let (mut moved, mut started) = (false, false);
            {
                let mut input = port.seq.input();
                while let Ok(mut event) = input.event_input() {
                    if event.get_dest().port == port.news.port {
                        moved = true;
                        started |= event.get_type() == EventType::PortStart;
                        continue;
                    }
                    if matches!(
                        event.get_type(),
                        EventType::PortSubscribed | EventType::PortUnsubscribed
                    ) {
                        moved = true;
                        continue;
                    }
                    let Some(from) = port.senders.get(&event.get_source()) else {
                        moved = true;
                        continue;
                    };
                    if let Ok(len) = coder.0.decode(&mut buffer, &mut event) {
                        shared.took(from, &buffer[..len]);
                    }
                }
            }
            if moved {
                // a wire a hand took away stays away until its device starts
                shared.listed(port.look(started));
            }
        }
    }
}

/// A connection to each device, over `midir`.
#[cfg(not(target_os = "linux"))]
mod system {
    use std::sync::Arc;
    use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
    use std::time::Duration;

    use midir::os::unix::VirtualInput;
    use midir::{MidiInput, MidiInputConnection};

    use super::Shared;

    /// How often the devices are looked for.
    const LOOKS: Duration = Duration::from_secs(1);

    /// The thread that follows the devices, until this is dropped.
    pub struct Running {
        _stop: Sender<()>,
        _port: MidiInputConnection<()>,
    }

    type Device = (String, Arc<str>, MidiInputConnection<()>);

    fn client(name: &str) -> Result<MidiInput, String> {
        MidiInput::new(name).map_err(|e| e.to_string())
    }

    /// The devices of now, those already held as they are.
    fn follow(held: &mut Vec<Device>, client_: &MidiInput, port: &Arc<str>, shared: &Arc<Shared>) {
        let ports = client_.ports();
        let raw: Vec<String> = (ports.iter())
            .map(|port| client_.port_name(port).unwrap_or_default())
            .collect();
        let names = crate::inputs::names(&raw);
        held.retain(|(id, name, _)| {
            (ports.iter().zip(&names))
                .any(|(port, now)| port.id() == *id && now.as_deref() == Some(&**name))
        });
        for (device, name) in ports.iter().zip(names) {
            // the port of its own is no device
            let Some(name) = name.filter(|name| **name != **port) else {
                continue;
            };
            if held.iter().any(|(id, ..)| *id == device.id()) {
                continue;
            }
            let (from, to): (Arc<str>, _) = (Arc::from(name), Arc::clone(shared));
            let sender = Arc::clone(&from);
            let made = client(port).ok().and_then(|client| {
                let took = move |_, bytes: &[u8], (): &mut ()| to.took(&sender, bytes);
                client.connect(device, &from, took, ()).ok()
            });
            if let Some(made) = made {
                held.push((device.id(), from, made));
            }
        }
        let mut listed: Vec<String> = held.iter().map(|(_, name, _)| name.to_string()).collect();
        listed.push(port.to_string());
        shared.listed(listed);
    }

    impl Running {
        pub fn start(name: &str, shared: Arc<Shared>) -> Result<Running, String> {
            let port: Arc<str> = Arc::from(name);
            let (from, to) = (Arc::clone(&port), Arc::clone(&shared));
            let took = move |_, bytes: &[u8], (): &mut ()| to.took(&from, bytes);
            let own = client(name)?
                .create_virtual(name, took, ())
                .map_err(|e| e.to_string())?;
            let (stop, stopped) = channel();
            clausters_core::platform::threads::spawn("midi-input", move || {
                let Ok(looks) = client(&port) else { return };
                let mut held = Vec::new();
                loop {
                    follow(&mut held, &looks, &port, &shared);
                    if stopped.recv_timeout(LOOKS) != Err(RecvTimeoutError::Timeout) {
                        return;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
            Ok(Running {
                _stop: stop,
                _port: own,
            })
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::time::{Duration, Instant};

    use midir::MidiOutput;

    use super::*;

    /// **What another program routes in is heard, under its name, once it is
    /// wanted**, and the port says who is there. A machine with no sequencer
    /// has nothing to test.
    #[test]
    fn what_is_routed_into_the_port_is_heard_under_its_name() {
        let port = format!("clausters-test-{}", std::process::id());
        let Ok(inputs) = Inputs::open(&port, || {}) else {
            return;
        };
        let out = MidiOutput::new("inputs-test").unwrap();
        let to = (out.ports().into_iter())
            .find(|to| out.port_name(to).is_ok_and(|name| name.contains(&port)))
            .expect("the port is offered");
        let mut sent = out.connect(&to, "out").unwrap();
        let until = |what: &dyn Fn() -> bool| {
            let begun = Instant::now();
            while !what() {
                assert!(begun.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        until(&|| inputs.names().contains(&"inputs-test".to_string()));
        assert_eq!(inputs.news(), Some(inputs.names()));
        // unwanted, it is dropped
        sent.send(&[0x90, 60, 100]).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        inputs.want(true);
        assert_eq!(inputs.poll(), None);
        for message in [&[0xF8][..], &[0x90, 61, 100], &[0xE0, 1, 64]] {
            sent.send(message).unwrap();
        }
        let mut heard = Vec::new();
        while heard.len() < 2 {
            heard.extend(inputs.poll());
        }
        assert!(heard.iter().all(|heard| &*heard.from == "inputs-test"));
        assert_eq!(heard[0].bytes, [0x90, 61, 100]);
        assert_eq!(heard[1].bytes, [0xE0, 1, 64]);
        assert_eq!(inputs.news(), None, "the same inputs");
        drop(sent);
        until(&|| !inputs.names().contains(&"inputs-test".to_string()));
    }
}
