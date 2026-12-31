//! **The MIDI ports of a program**, open for as long as it holds them: the
//! fixed ones, which it names and other programs are routed to by hand, and
//! one for each device connected, there while the device is.
//!
//! A message is known by the port it came in at, and is sent to a port by its
//! name: what is wired to a fixed one on its other side is the reader's own
//! routing, which nothing here looks at. A device's port is called as the
//! device is ([`crate::inputs::names`]), and nobody has to wire it.
//!
//! On Linux they are the ports of one client of ALSA's sequencer, so a
//! patchbay shows the program once with its ports in it, a device's already
//! wired. Elsewhere each is a connection of its own.
//!
//! One thread owns them all, whatever is asked of them: it reads what comes
//! in, sends what goes out at the instant it is due, and follows the devices.

use std::cmp::{Ordering as Order, Reverse};
use std::collections::{BTreeSet, BinaryHeap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};

use clausters_core::platform::threads::{Spawned, spawn};
use clausters_core::platform::unix_now;

/// **One message**, as raw bytes: the port it came in at, and at which Unix
/// second.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub from: Arc<str>,
    pub at: f64,
    pub bytes: Vec<u8>,
}

/// **Port names**, those messages come in at and those they go out of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

/// What the holder and the thread of the ports share.
struct Shared {
    names: Mutex<Names>,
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
        let heard = Heard {
            from: Arc::clone(from),
            at: unix_now(),
            bytes: bytes.to_vec(),
        };
        let tx = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        if tx.send(heard).is_ok() {
            (self.woken)();
        }
    }

    /// The ports there are now.
    fn listed(&self, now: Names) {
        let mut names = self.names.lock().unwrap_or_else(|e| e.into_inner());
        if *names != now {
            *names = now;
            drop(names);
            self.news.store(true, Ordering::Release);
            (self.woken)();
        }
    }
}

/// What the holder asks of the thread.
enum Ask {
    /// The fixed ports are these.
    Keep(Names),
    /// A message for the output `to`, at the Unix second `at`.
    Send { to: String, at: f64, bytes: Vec<u8> },
}

/// **The program's MIDI ports, open.** Dropping it ends the notes it left
/// sounding and closes every one.
pub struct Ports {
    heard: Mutex<Receiver<Heard>>,
    shared: Arc<Shared>,
    asks: Option<Sender<Ask>>,
    wake: system::Wake,
    thread: Option<Spawned>,
}

impl Ports {
    /// Opens the ports of the program called `client`: the fixed ones, `fixed`,
    /// and each device's. `woken` is called on the ports' thread as a message
    /// is queued and as a port comes or goes.
    ///
    /// # Errors
    /// What the system says where it offers no MIDI.
    pub fn open(
        client: &str,
        fixed: Names,
        woken: impl Fn() + Send + Sync + 'static,
    ) -> Result<Ports, String> {
        let (tx, heard) = channel();
        let shared = Arc::new(Shared {
            names: Mutex::default(),
            news: AtomicBool::new(false),
            wanted: AtomicBool::new(false),
            tx: Mutex::new(tx),
            woken: Box::new(woken),
        });
        let (mut held, wake) = system::Held::open(client, &shared)?;
        let mut fixed = fixed;
        held.keep(&mut fixed);
        shared.listed(ordered(held.look(&fixed), &fixed));
        let (asks, asked) = channel();
        let told = Arc::clone(&shared);
        let thread = spawn("midi-ports", move || {
            run(held, fixed, &asked, &told);
        })
        .map_err(|e| e.to_string())?;
        Ok(Ports {
            heard: Mutex::new(heard),
            shared,
            asks: Some(asks),
            wake,
            thread: Some(thread),
        })
    }

    fn ask(&self, ask: Ask) {
        if let (Some(asks), Some(thread)) = (&self.asks, &self.thread)
            && asks.send(ask).is_ok()
        {
            self.wake.wake(thread);
        }
    }

    /// **The fixed ports are `fixed` from here on**: those not there yet are
    /// made, those there and not named are closed, and the rest stay with what
    /// is wired to them.
    pub fn keep(&self, fixed: Names) {
        self.ask(Ask::Keep(fixed));
    }

    /// **`bytes` out of the port `to` at the Unix second `at`**, or at once
    /// where that is past; a port that is not there sends nothing.
    pub fn send(&self, to: &str, at: f64, bytes: &[u8]) {
        let (to, bytes) = (to.to_string(), bytes.to_vec());
        self.ask(Ask::Send { to, at, bytes });
    }

    /// The next message, if one waits.
    #[must_use]
    pub fn poll(&self) -> Option<Heard> {
        let heard = self.heard.lock();
        heard.unwrap_or_else(|e| e.into_inner()).try_recv().ok()
    }

    /// **The ports there are**, by name: the fixed ones, then each device's.
    #[must_use]
    pub fn names(&self) -> Names {
        let names = self.shared.names.lock();
        names.unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// [`Self::names`], where they changed since this was last asked.
    #[must_use]
    pub fn news(&self) -> Option<Names> {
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

impl Drop for Ports {
    fn drop(&mut self) {
        self.asks = None;
        if let Some(thread) = self.thread.take() {
            self.wake.wake(&thread);
            thread.join();
        }
    }
}

/// The ports' thread, until the holder lets go of them.
fn run(mut held: system::Held, mut fixed: Names, asked: &Receiver<Ask>, shared: &Arc<Shared>) {
    let mut out = Outbox::default();
    loop {
        let mut moved = false;
        loop {
            match asked.try_recv() {
                Ok(Ask::Send { to, at, bytes }) => out.put(to, at, bytes),
                Ok(Ask::Keep(names)) => {
                    let gone = (fixed.outputs.iter()).filter(|name| !names.outputs.contains(name));
                    for name in gone {
                        out.close(name, |bytes| held.send(name, bytes));
                    }
                    fixed = names;
                    held.keep(&mut fixed);
                    moved = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    for name in out.sounding() {
                        out.close(&name, |bytes| held.send(&name, bytes));
                    }
                    return;
                }
            }
        }
        while let Some(due) = out.due(unix_now()) {
            held.send(&due.to, &due.bytes);
        }
        if moved {
            shared.listed(ordered(held.look(&fixed), &fixed));
        }
        if held.wait(out.next(), shared) {
            shared.listed(ordered(held.look(&fixed), &fixed));
        }
    }
}

/// `names` with the fixed ones first, in the order they are given.
fn ordered(mut names: Names, fixed: &Names) -> Names {
    let by = |fixed: &[String], name: &String| {
        let at = fixed.iter().position(|one| one == name);
        at.unwrap_or(fixed.len())
    };
    names.inputs.sort_by_key(|name| by(&fixed.inputs, name));
    names.outputs.sort_by_key(|name| by(&fixed.outputs, name));
    names
}

/// A message on its way out, in the order it is due and then in the order it
/// was asked for.
#[derive(Debug, PartialEq)]
struct Due {
    at: f64,
    nth: u64,
    to: String,
    bytes: Vec<u8>,
}

impl Eq for Due {}

impl PartialOrd for Due {
    fn partial_cmp(&self, other: &Self) -> Option<Order> {
        Some(self.cmp(other))
    }
}

impl Ord for Due {
    fn cmp(&self, other: &Self) -> Order {
        (self.at.total_cmp(&other.at)).then(self.nth.cmp(&other.nth))
    }
}

/// **What is to be sent, and the notes what was sent left sounding**, by
/// port, channel and key: a port that closes ends its own.
#[derive(Default)]
struct Outbox {
    waiting: BinaryHeap<Reverse<Due>>,
    nth: u64,
    on: BTreeSet<(String, u8, u8)>,
}

impl Outbox {
    fn put(&mut self, to: String, at: f64, bytes: Vec<u8>) {
        self.nth += 1;
        let nth = self.nth;
        self.waiting.push(Reverse(Due { at, nth, to, bytes }));
    }

    /// When the next one is due.
    fn next(&self) -> Option<f64> {
        self.waiting.peek().map(|Reverse(due)| due.at)
    }

    /// The next one, where it is due by `now`.
    fn due(&mut self, now: f64) -> Option<Due> {
        self.next().filter(|at| *at <= now)?;
        let Reverse(due) = self.waiting.pop()?;
        if let [status, key, velocity] = due.bytes[..] {
            let note = (due.to.clone(), status & 15, key);
            match status >> 4 {
                9 if velocity > 0 => drop(self.on.insert(note)),
                8 | 9 => drop(self.on.remove(&note)),
                _ => {}
            }
        }
        Some(due)
    }

    /// The ports with a note sounding.
    fn sounding(&self) -> BTreeSet<String> {
        self.on.iter().map(|(to, ..)| to.clone()).collect()
    }

    /// The port `to` closes: what waits for it is dropped, and each note it
    /// left sounding ended by `send`.
    fn close(&mut self, to: &str, mut send: impl FnMut(&[u8])) {
        self.waiting.retain(|Reverse(due)| due.to != to);
        self.on.retain(|(port, channel, key)| {
            let stays = port != to;
            if !stays {
                send(&[0x80 | channel, *key, 64]);
            }
            stays
        });
    }
}

/// ALSA's sequencer.
#[cfg(target_os = "linux")]
mod system {
    use std::ffi::CString;
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::time::Duration;

    use alsa::Direction;
    use alsa::poll::{Descriptors, poll, pollfd};
    use alsa::seq::{
        Addr, ClientIter, EventType, MidiEvent, PortCap, PortInfo, PortIter, PortSubscribe,
        PortType, Seq,
    };

    use super::{Names, Shared, unix_now};

    /// What wakes the thread.
    pub struct Wake(UnixStream);

    impl Wake {
        pub fn wake(&self, _: &super::Spawned) {
            // full, it is awake already
            let _ = (&self.0).write(&[0]);
        }
    }

    /// Which way a port's messages go.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Way {
        In,
        Out,
    }

    /// A port of the program's.
    struct Port {
        way: Way,
        name: Arc<str>,
        /// Its number in the client.
        number: i32,
        /// The device it is wired to; none for a fixed one.
        device: Option<Addr>,
    }

    pub struct Held {
        seq: Seq,
        client: i32,
        /// Where the system says what came and went.
        news: i32,
        ports: Vec<Port>,
        coder: Coder,
        woken: UnixStream,
    }

    /// The encoder and decoder, which one thread at a time holds.
    struct Coder(MidiEvent);

    // SAFETY: a plain allocation with no tie to the thread that made it.
    unsafe impl Send for Coder {}

    fn said(e: alsa::Error) -> String {
        e.to_string()
    }

    impl Held {
        pub fn open(client: &str, _: &Arc<Shared>) -> Result<(Held, Wake), String> {
            let seq = Seq::open(None, None, true).map_err(said)?;
            let called = CString::new(client).map_err(|e| e.to_string())?;
            seq.set_client_name(&called).map_err(said)?;
            let coder = MidiEvent::new(4096).map_err(said)?;
            coder.enable_running_status(false);
            let (wake, woken) = UnixStream::pair().map_err(|e| e.to_string())?;
            for end in [&wake, &woken] {
                end.set_nonblocking(true).map_err(|e| e.to_string())?;
            }
            let client = seq.client_id().map_err(said)?;
            let mut held = Held {
                seq,
                client,
                news: 0,
                ports: Vec::new(),
                coder: Coder(coder),
                woken,
            };
            held.news = held.made("news", PortCap::WRITE | PortCap::NO_EXPORT)?;
            held.wire(Addr::system_announce(), held.own(held.news));
            Ok((held, Wake(wake)))
        }

        fn own(&self, port: i32) -> Addr {
            Addr {
                client: self.client,
                port,
            }
        }

        fn made(&self, name: &str, caps: PortCap) -> Result<i32, String> {
            let mut info = PortInfo::empty().map_err(said)?;
            info.set_name(&CString::new(name).map_err(|e| e.to_string())?);
            info.set_capability(caps);
            info.set_type(PortType::MIDI_GENERIC | PortType::APPLICATION);
            info.set_midi_channels(16);
            self.seq.create_port(&info).map_err(said)?;
            Ok(info.get_port())
        }

        /// Makes a port; a system that has room for no more makes none.
        fn add(&mut self, way: Way, name: &str, device: Option<Addr>) {
            let caps = match way {
                Way::In => PortCap::WRITE | PortCap::SUBS_WRITE,
                Way::Out => PortCap::READ | PortCap::SUBS_READ,
            };
            let Ok(number) = self.made(name, caps) else {
                return;
            };
            match (device, way) {
                (Some(device), Way::In) => self.wire(device, self.own(number)),
                (Some(device), Way::Out) => self.wire(self.own(number), device),
                (None, _) => {}
            }
            self.ports.push(Port {
                way,
                name: Arc::from(name),
                number,
                device,
            });
        }

        /// The ports `stays` says yes to, and no other.
        fn retain(&mut self, stays: impl Fn(&Port) -> bool) {
            let seq = &self.seq;
            self.ports.retain(|port| {
                let stays = stays(port);
                if !stays {
                    let _ = seq.delete_port(port.number);
                }
                stays
            });
        }

        /// `from` sends to `to`.
        fn wire(&self, from: Addr, to: Addr) {
            let Ok(wire) = PortSubscribe::empty() else {
                return;
            };
            wire.set_sender(from);
            wire.set_dest(to);
            let _ = self.seq.subscribe_port(&wire);
        }

        pub fn keep(&mut self, fixed: &mut Names) {
            for (way, names) in [(Way::In, &mut fixed.inputs), (Way::Out, &mut fixed.outputs)] {
                super::told_apart(names);
                self.retain(|port| {
                    let ours = port.way == way && port.device.is_none();
                    !ours || names.iter().any(|name| **name == *port.name)
                });
                for name in names.iter() {
                    if !self.named(way, name) {
                        self.add(way, name, None);
                    }
                }
            }
        }

        fn named(&self, way: Way, name: &str) -> bool {
            let mut fixed = self.ports.iter().filter(|port| port.device.is_none());
            fixed.any(|port| port.way == way && *port.name == *name)
        }

        /// **A port for each device there is now**, and the names of all.
        pub fn look(&mut self, fixed: &Names) -> Names {
            let mut found: Vec<(Addr, PortCap, String)> = Vec::new();
            for client in ClientIter::new(&self.seq) {
                let number = client.get_client();
                let called = client.get_name().unwrap_or_default().to_string();
                for port in PortIter::new(&self.seq, number) {
                    if number != self.client && port.get_type().contains(PortType::HARDWARE) {
                        let name = port.get_name().unwrap_or_default();
                        let at = port.addr();
                        let raw = format!("{called}:{name} {number}:{}", at.port);
                        found.push((at, port.get_capability(), raw));
                    }
                }
            }
            let listed: Vec<String> = found.iter().map(|(.., raw)| raw.clone()).collect();
            let taken: Vec<String> = (fixed.inputs.iter().chain(&fixed.outputs))
                .cloned()
                .collect();
            let names = crate::inputs::names(&listed, &taken);
            let mut wanted: Vec<(Way, Addr, String)> = Vec::new();
            for ((at, caps, _), name) in found.iter().zip(names) {
                let Some(name) = name else { continue };
                if caps.contains(PortCap::READ | PortCap::SUBS_READ) {
                    wanted.push((Way::In, *at, name.clone()));
                }
                if caps.contains(PortCap::WRITE | PortCap::SUBS_WRITE) {
                    wanted.push((Way::Out, *at, name));
                }
            }
            let of = |port: &Port, (way, at, name): &(Way, Addr, String)| {
                port.way == *way && port.device == Some(*at) && *port.name == **name
            };
            self.retain(|port| port.device.is_none() || wanted.iter().any(|one| of(port, one)));
            for one in &wanted {
                if !self.ports.iter().any(|port| of(port, one)) {
                    self.add(one.0, &one.2, Some(one.1));
                }
            }
            let names = |way| {
                let of = self.ports.iter().filter(move |port| port.way == way);
                of.map(|port| port.name.to_string()).collect()
            };
            Names {
                inputs: names(Way::In),
                outputs: names(Way::Out),
            }
        }

        pub fn send(&mut self, to: &str, bytes: &[u8]) {
            let mut outs = self.ports.iter().filter(|port| port.way == Way::Out);
            let Some(port) = outs.find(|port| *port.name == *to) else {
                return;
            };
            self.coder.0.reset_encode();
            let mut left = bytes;
            while !left.is_empty() {
                let Ok((read, event)) = self.coder.0.encode(left) else {
                    return;
                };
                if let Some(mut event) = event {
                    event.set_source(port.number);
                    event.set_subs();
                    event.set_direct();
                    let _ = self.seq.event_output_direct(&mut event);
                }
                if read == 0 {
                    return;
                }
                left = &left[read..];
            }
        }

        /// Reads what comes in until something is asked or `until`; whether a
        /// device may have come or gone.
        pub fn wait(&mut self, until: Option<f64>, shared: &Shared) -> bool {
            let rest = until.map(|at| (at - unix_now()).max(0.0));
            // the system counts whole milliseconds: the rest is slept
            if let Some(rest) = rest.filter(|rest| *rest < 1e-3) {
                std::thread::sleep(Duration::from_secs_f64(rest));
            }
            let timeout = rest.map_or(-1, |rest| (rest * 1e3).min(6e4) as i32);
            let Ok(mut fds) = (&self.seq, Some(Direction::Capture)).get() else {
                return false;
            };
            fds.push(pollfd {
                fd: self.woken.as_raw_fd(),
                events: 1,
                revents: 0,
            });
            if poll(&mut fds, timeout).is_err() {
                return false;
            }
            if fds.last().is_some_and(|fd| fd.revents != 0) {
                let mut woken = [0u8; 64];
                while (&self.woken).read(&mut woken).is_ok_and(|n| n > 0) {}
            }
            let mut moved = false;
            let mut buffer = [0u8; 256];
            let mut input = self.seq.input();
            while let Ok(mut event) = input.event_input() {
                let at = event.get_dest().port;
                if at == self.news {
                    moved |= matches!(
                        event.get_type(),
                        EventType::PortStart
                            | EventType::PortExit
                            | EventType::PortChange
                            | EventType::ClientExit
                            | EventType::ClientChange
                    );
                    continue;
                }
                let Some(port) = self.ports.iter().find(|port| port.number == at) else {
                    continue;
                };
                if let Ok(len) = self.coder.0.decode(&mut buffer, &mut event) {
                    shared.took(&port.name, &buffer[..len]);
                }
            }
            moved
        }
    }
}

/// `names` with no two alike and none empty, the first of each kept.
fn told_apart(names: &mut Vec<String>) {
    let mut seen = BTreeSet::new();
    names.retain(|name| !name.trim().is_empty() && seen.insert(name.clone()));
}

/// A connection to each device and one for each fixed port, over `midir`.
#[cfg(not(target_os = "linux"))]
mod system {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use midir::os::unix::{VirtualInput, VirtualOutput};
    use midir::{MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};

    use super::{Names, Shared, told_apart, unix_now};

    /// How often the devices are looked for.
    const LOOKS: Duration = Duration::from_secs(1);

    /// What wakes the thread.
    pub struct Wake;

    impl Wake {
        pub fn wake(&self, thread: &super::Spawned) {
            thread.unpark();
        }
    }

    /// A port, its device's own name for it (none for a fixed one) and its
    /// connection.
    type Port<C> = (String, Option<String>, C);

    pub struct Held {
        client: String,
        shared: Arc<Shared>,
        ins: Vec<Port<MidiInputConnection<()>>>,
        outs: Vec<Port<MidiOutputConnection>>,
        looked: Instant,
    }

    impl Held {
        pub fn open(client: &str, shared: &Arc<Shared>) -> Result<(Held, Wake), String> {
            MidiInput::new(client).map_err(|e| e.to_string())?;
            let held = Held {
                client: client.to_string(),
                shared: Arc::clone(shared),
                ins: Vec::new(),
                outs: Vec::new(),
                looked: Instant::now(),
            };
            Ok((held, Wake))
        }

        fn input(&self) -> Option<MidiInput> {
            MidiInput::new(&self.client).ok()
        }

        fn output(&self) -> Option<MidiOutput> {
            MidiOutput::new(&self.client).ok()
        }

        /// What a message that comes in at `name` does.
        fn took(&self, name: &str) -> impl FnMut(u64, &[u8], &mut ()) + Send + 'static {
            let (from, to): (Arc<str>, _) = (Arc::from(name), Arc::clone(&self.shared));
            move |_, bytes, ()| to.took(&from, bytes)
        }

        pub fn keep(&mut self, fixed: &mut Names) {
            told_apart(&mut fixed.inputs);
            told_apart(&mut fixed.outputs);
            let stays = |names: &[String], name: &str, device: &Option<String>| {
                device.is_some() || names.iter().any(|one| one == name)
            };
            (self.ins).retain(|(name, device, _)| stays(&fixed.inputs, name, device));
            (self.outs).retain(|(name, device, _)| stays(&fixed.outputs, name, device));
            for name in &fixed.inputs {
                let held = |(one, device, _): &Port<_>| one == name && device.is_none();
                if !self.ins.iter().any(held) {
                    let took = self.took(name);
                    let made = self
                        .input()
                        .and_then(|i| i.create_virtual(name, took, ()).ok());
                    self.ins.extend(made.map(|made| (name.clone(), None, made)));
                }
            }
            for name in &fixed.outputs {
                let held = |(one, device, _): &Port<_>| one == name && device.is_none();
                if !self.outs.iter().any(held) {
                    let made = self.output().and_then(|o| o.create_virtual(name).ok());
                    self.outs
                        .extend(made.map(|made| (name.clone(), None, made)));
                }
            }
        }

        pub fn look(&mut self, fixed: &Names) -> Names {
            self.looked = Instant::now();
            if let Some(lists) = self.input() {
                let ports = lists.ports();
                let raw = ports.iter().map(|p| lists.port_name(p).unwrap_or_default());
                let now = devices(raw.collect(), &fixed.outputs, &fixed.inputs);
                (self.ins).retain(|(name, device, _)| still(&now, name, device));
                for (port, one) in ports.iter().zip(now) {
                    let Some((raw, name)) = one else { continue };
                    if self.ins.iter().any(|(held, ..)| *held == name) {
                        continue;
                    }
                    let took = self.took(&name);
                    let made = self
                        .input()
                        .and_then(|i| i.connect(port, &name, took, ()).ok());
                    self.ins.extend(made.map(|made| (name, Some(raw), made)));
                }
            }
            if let Some(lists) = self.output() {
                let ports = lists.ports();
                let raw = ports.iter().map(|p| lists.port_name(p).unwrap_or_default());
                let now = devices(raw.collect(), &fixed.inputs, &fixed.outputs);
                (self.outs).retain(|(name, device, _)| still(&now, name, device));
                for (port, one) in ports.iter().zip(now) {
                    let Some((raw, name)) = one else { continue };
                    if self.outs.iter().any(|(held, ..)| *held == name) {
                        continue;
                    }
                    let made = self.output().and_then(|o| o.connect(port, &name).ok());
                    self.outs.extend(made.map(|made| (name, Some(raw), made)));
                }
            }
            Names {
                inputs: self.ins.iter().map(|(name, ..)| name.clone()).collect(),
                outputs: self.outs.iter().map(|(name, ..)| name.clone()).collect(),
            }
        }

        pub fn send(&mut self, to: &str, bytes: &[u8]) {
            if let Some((.., port)) = self.outs.iter_mut().find(|(name, ..)| name == to) {
                let _ = port.send(bytes);
            }
        }

        /// Rests until something is asked, `until`, or it is time to look for
        /// the devices again, which it answers.
        pub fn wait(&mut self, until: Option<f64>, _: &Shared) -> bool {
            let looks = LOOKS.saturating_sub(self.looked.elapsed());
            let due = until.map(|at| Duration::from_secs_f64((at - unix_now()).clamp(0.0, 60.0)));
            std::thread::park_timeout(due.map_or(looks, |due| due.min(looks)));
            self.looked.elapsed() >= LOOKS
        }
    }

    /// What the devices a system lists are called, each with the system's own
    /// name for it: the program's own ports, `own`, are on the list too and
    /// are no device.
    fn devices(
        listed: Vec<String>,
        own: &[String],
        fixed: &[String],
    ) -> Vec<Option<(String, String)>> {
        let ours = |raw: &String| own.contains(raw);
        let raw: Vec<String> = (listed.iter())
            .map(|raw| {
                if ours(raw) {
                    String::new()
                } else {
                    raw.clone()
                }
            })
            .collect();
        let names = crate::inputs::names(&raw, fixed);
        (listed.into_iter().zip(names))
            .map(|(raw, name)| Some((raw, name?)))
            .collect()
    }

    /// Whether the port `name` is a fixed one or its device is still there.
    fn still(now: &[Option<(String, String)>], name: &str, device: &Option<String>) -> bool {
        device.as_ref().is_none_or(|device| {
            let mut there = now.iter().flatten();
            there.any(|(raw, now)| raw == device && now == name)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_out_goes_when_it_is_due_and_a_port_that_closes_ends_its_notes() {
        let mut out = Outbox::default();
        out.put("a".into(), 2.0, vec![0x80, 60, 0]);
        out.put("a".into(), 1.0, vec![0x90, 60, 100]);
        out.put("b".into(), 1.0, vec![0x91, 40, 100]);
        out.put("a".into(), 1.0, vec![0x90, 64, 100]);
        assert_eq!(out.next(), Some(1.0));
        assert_eq!(out.due(0.5), None);
        let sent: Vec<_> = std::iter::from_fn(|| out.due(1.0)).collect();
        let order: Vec<_> = sent.iter().map(|due| (&*due.to, due.bytes[1])).collect();
        assert_eq!(order, [("a", 60), ("b", 40), ("a", 64)]);
        out.put("b".into(), 3.0, vec![0x91, 41, 100]);
        let ended = std::cell::RefCell::new(Vec::new());
        out.close("b", |bytes| ended.borrow_mut().push(bytes.to_vec()));
        assert_eq!(ended.take(), [[0x81, 40, 64]]);
        assert_eq!(out.next(), Some(2.0), "what waited for it is gone");
        out.due(2.0);
        assert_eq!(out.on.len(), 1, "a note ended is no more");
        assert_eq!(out.sounding().into_iter().collect::<Vec<_>>(), ["a"]);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod live {
    use std::time::{Duration, Instant};

    use midir::{MidiInput, MidiOutput};

    use super::*;

    fn until(what: &dyn Fn() -> bool) {
        let begun = Instant::now();
        while !what() {
            assert!(begun.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn named(inputs: &[&str], outputs: &[&str]) -> Names {
        let owned = |names: &[&str]| names.iter().map(|name| (*name).to_string()).collect();
        Names {
            inputs: owned(inputs),
            outputs: owned(outputs),
        }
    }

    /// **What another program routes into a fixed port is heard under the
    /// port's name, and what goes out of one reaches who is routed to it**,
    /// and a port closed is gone with the others as they were. A machine with
    /// no sequencer has nothing to test.
    #[test]
    fn a_fixed_port_hears_and_sends_until_it_is_closed() {
        let client = format!("ports-test-{}", std::process::id());
        let Ok(ports) = Ports::open(&client, named(&["one", "two"], &["out"]), || {}) else {
            return;
        };
        let now = ports.names();
        assert_eq!(now.inputs[..2], ["one", "two"]);
        assert_eq!(now.outputs[0], "out");
        let other = MidiOutput::new("ports-test-other").unwrap();
        let find = |name: &str| {
            let mut all = other.ports().into_iter();
            all.find(|to| {
                let said = other.port_name(to).unwrap_or_default();
                said.contains(&client) && said.contains(name)
            })
        };
        let two = find("two").expect("the port is offered");
        assert!(find("news").is_none(), "what is its own is not");
        let mut sent = MidiOutput::new("ports-test-in")
            .unwrap()
            .connect(&two, "to")
            .unwrap();
        // unwanted, it is dropped
        sent.send(&[0x90, 60, 100]).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        ports.want(true);
        assert_eq!(ports.poll(), None);
        for message in [&[0xF8][..], &[0x90, 61, 100], &[0xE0, 1, 64]] {
            sent.send(message).unwrap();
        }
        let mut heard = Vec::new();
        while heard.len() < 2 {
            heard.extend(ports.poll());
        }
        assert!(heard.iter().all(|heard| &*heard.from == "two"));
        assert_eq!(heard[0].bytes, [0x90, 61, 100]);
        assert_eq!(heard[1].bytes, [0xE0, 1, 64]);

        let listens = MidiInput::new("ports-test-out").unwrap();
        let from = listens.ports().into_iter().find(|from| {
            let said = listens.port_name(from).unwrap_or_default();
            said.contains(&client)
        });
        let (tx, got) = channel();
        let took = move |_, bytes: &[u8], (): &mut ()| drop(tx.send((unix_now(), bytes.to_vec())));
        let _reads = listens.connect(&from.unwrap(), "from", took, ()).unwrap();
        let wait = || got.recv_timeout(Duration::from_secs(5)).unwrap();
        let at = unix_now() + 0.05;
        ports.send("out", at, &[0x90, 72, 90]);
        ports.send("nowhere", 0.0, &[0x90, 1, 1]);
        ports.send("out", 0.0, &[0xC0, 5]);
        assert_eq!(wait().1, [0xC0, 5], "what is past goes at once");
        let (came, bytes) = wait();
        assert_eq!(bytes, [0x90, 72, 90]);
        assert!((-0.001..0.02).contains(&(came - at)), "{}", came - at);

        ports.keep(named(&["two"], &["new"]));
        assert_eq!(wait().1, [0x80, 72, 64], "the note it left is ended");
        until(&|| ports.names().inputs[0] == "two" && ports.names().outputs[0] == "new");
        assert!(find("one").is_none());
        sent.send(&[0x90, 62, 1]).unwrap();
        until(&|| ports.poll().is_some_and(|heard| heard.bytes[1] == 62));
        assert!(ports.news().is_some());
        drop(ports);
        assert!(find("two").is_none(), "and they close with their program");
    }
}
