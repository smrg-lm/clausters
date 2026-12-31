//! The page's MIDI **devices**: the browser's own inputs and outputs (Web
//! MIDI).
//!
//! The desktop front holds ports other programs route into, beside every
//! device's; a page has no port to offer, and what it has is every one the
//! browser can see. So while some canvas holds an element that reads live
//! MIDI the page listens to all of them, and what arrives goes through the
//! shared walk (`crate::host::midi`) -- the reader and the delivery the desktop
//! front feeds from its port, which is what makes a roll paint the same note
//! on both.
//!
//! **The one part with no desktop twin is the permission.** The browser asks
//! the person before it hands a page its MIDI devices, so the access is asked
//! for only once a def holds an element that listens, or a list of the ports
//! is opened, or an application plays out of one -- a page that never does is
//! never prompted -- and a refusal is said once and leaves the roll exactly as
//! editable by hand as it was. The list says where it stands while it is open
//! ([`NoPorts`]), and opened again after a refusal it asks again.
//!
//! What an application plays goes out here too: its thread is a worker, which
//! a page's MIDI cannot be reached from, so it leaves its messages for the
//! main thread ([`Sent`]) with the instant each is due, which the browser
//! keeps.
//!
//! Bytes that come from somewhere other than a device have a door of their own
//! ([`GuiBridge::midi`]): the page's stand-in for routing into the desktop's
//! virtual port.

use wasm_bindgen_futures::JsFuture;
use web_sys::{MidiAccess, MidiInput, MidiMessageEvent, MidiOutput};

use super::*;
use crate::host::front::Front;
use crate::host::midi::PORT;
use crate::host::midi_ports::{NoPorts, PortNames};

/// Where this instance stands with the browser's MIDI inputs.
#[derive(Default)]
pub(super) enum MidiDevice {
    /// Nothing listens, so nothing was asked for.
    #[default]
    Closed,
    /// The access was asked for and the browser -- or the person -- has not
    /// answered.
    Asking,
    /// Every input is listened to, which dropping it stops, and the outputs
    /// are sent to -- by an application, which a build without them has none of.
    #[cfg_attr(not(feature = "apps"), allow(dead_code))]
    Open(Devices),
    /// The access was refused, or this browser has none to give. Kept apart
    /// from `Closed` so a tree change does not ask again while the same
    /// elements wait.
    Refused,
}

/// **What an application's thread sent**, until the page's takes it: the
/// port, the Unix second it is due and the message.
#[cfg(feature = "apps")]
pub(super) type Sent = std::sync::Arc<std::sync::Mutex<Vec<(String, f64, Vec<u8>)>>>;

/// The inputs being listened to, the two handlers that do it, and what reaches
/// the outputs. Dropping this stops listening: the handlers are taken off
/// before the closures go.
pub(super) struct Devices {
    access: MidiAccess,
    on_message: Closure<dyn FnMut(MidiMessageEvent)>,
    _on_state: Closure<dyn FnMut(JsValue)>,
}

/// The Unix second of `stamp`, a reading of the page's own clock in
/// milliseconds.
fn unix_at(stamp: f64) -> f64 {
    let performance = web_sys::window().and_then(|window| window.performance());
    let ago = performance.map_or(0.0, |p| (p.now() - stamp).max(0.0));
    (js_sys::Date::now() - ago) / 1000.0
}

/// Every input `access` has now.
fn inputs(access: &MidiAccess) -> impl Iterator<Item = MidiInput> {
    access
        .inputs()
        .values()
        .into_iter()
        .filter_map(Result::ok)
        .map(JsCast::unchecked_into::<MidiInput>)
}

/// The outputs `access` has connected now, by the names they are chosen by.
fn outputs(access: &MidiAccess) -> Vec<(String, MidiOutput)> {
    let there: Vec<MidiOutput> = (access.outputs().values().into_iter())
        .filter_map(Result::ok)
        .map(JsCast::unchecked_into::<MidiOutput>)
        .filter(|output| output.state() == web_sys::MidiPortDeviceState::Connected)
        .collect();
    let listed: Vec<String> = (there.iter())
        .map(|output| output.name().unwrap_or_default())
        .collect();
    let names = clausters_midi::inputs::names(&listed, &[]);
    (names.into_iter().zip(there))
        .filter_map(|(name, output)| Some((name?, output)))
        .collect()
}

/// What each input of `access` is called, by the browser's id for it.
type Called = Rc<RefCell<Vec<(String, String)>>>;

/// **Every input of `access` listened to by `handler`**, its name noted in
/// `called` and the names told to instance `host`, the outputs' with them. An input unplugged is still
/// among the browser's for a while, and is not one there is.
fn listen_all(access: &MidiAccess, handler: &js_sys::Function, called: &Called, host: HostId) {
    let there: Vec<MidiInput> = inputs(access)
        .filter(|input| input.state() == web_sys::MidiPortDeviceState::Connected)
        .collect();
    let listed: Vec<String> = (there.iter())
        .map(|input| input.name().unwrap_or_default())
        .collect();
    let names = clausters_midi::inputs::names(&listed, &[]);
    let mut now = Vec::new();
    for (input, name) in there.iter().zip(names) {
        // setting the same handler again changes nothing
        let Some(name) = name else { continue };
        input.set_onmidimessage(Some(handler));
        now.push((input.id(), name));
    }
    if let Some(proxy) = web_proxy() {
        let names = PortNames {
            inputs: now.iter().map(|(_, name)| name.clone()).collect(),
            outputs: outputs(access).into_iter().map(|(name, _)| name).collect(),
        };
        let _ = proxy.send_event(HostEvent::To(host, WebEvent::MidiPorts(names)));
    }
    *called.borrow_mut() = now;
}

impl Devices {
    /// `bytes` out of the output called `to` at the Unix second `at`, or at
    /// once where that is past; one that is not there sends nothing.
    #[cfg(feature = "apps")]
    fn send(&self, to: &str, at: f64, bytes: &[u8]) {
        let Some((_, output)) = outputs(&self.access).into_iter().find(|(n, _)| n == to) else {
            return;
        };
        let clock = web_sys::window().and_then(|window| window.performance());
        let ahead = (at * 1000.0 - js_sys::Date::now()).max(0.0);
        let due = clock.map_or(0.0, |clock| clock.now() + ahead);
        let bytes = js_sys::Uint8Array::from(bytes);
        let _ = output.send_with_timestamp(&bytes, due);
    }

    /// Listens to every input of `access` for instance `host`, the ones
    /// plugged in later included.
    fn listen(access: MidiAccess, host: HostId) -> Self {
        let called = Called::default();
        let names = Rc::clone(&called);
        let on_message = Closure::<dyn FnMut(MidiMessageEvent)>::new(move |e: MidiMessageEvent| {
            let (Ok(bytes), Some(proxy)) = (e.data(), web_proxy()) else {
                return;
            };
            let came = unix_at(e.time_stamp());
            let input = e.current_target().map(JsCast::unchecked_into::<MidiInput>);
            let id = input.map(|input| input.id()).unwrap_or_default();
            let named = |(held, name): &(String, String)| (*held == id).then(|| name.clone());
            let from = names.borrow().iter().find_map(named).unwrap_or_default();
            let _ = proxy.send_event(HostEvent::To(host, WebEvent::Midi { from, bytes, came }));
        });
        let handler: js_sys::Function = on_message
            .as_ref()
            .unchecked_ref::<js_sys::Function>()
            .clone();
        listen_all(&access, &handler, &called, host);
        // a device plugged in after the access was given is a new input
        let on_state = {
            let access = access.clone();
            Closure::<dyn FnMut(JsValue)>::new(move |_| {
                listen_all(&access, &handler, &called, host);
            })
        };
        access.set_onstatechange(Some(on_state.as_ref().unchecked_ref()));
        Self {
            access,
            on_message,
            _on_state: on_state,
        }
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        self.access.set_onstatechange(None);
        let ours: &JsValue = self.on_message.as_ref();
        for input in inputs(&self.access) {
            // Only what this instance set: a second host on the page listens
            // to the same inputs through its own access object, but a page
            // may have put a handler of its own on one of them since.
            if input
                .onmidimessage()
                .is_some_and(|f| JsValue::from(f) == *ours)
            {
                input.set_onmidimessage(None);
            }
        }
    }
}

/// Asks the browser for its MIDI devices and hands the answer back through the
/// proxy.
async fn ask(host: HostId) {
    let result = async {
        let navigator = web_sys::window().ok_or(NoPorts::Unsupported)?.navigator();
        // A browser without Web MIDI has no such method, which arrives here as
        // the exception calling it raises.
        let promise = navigator
            .request_midi_access()
            .map_err(|_| NoPorts::Unsupported)?;
        let access = JsFuture::from(promise)
            .await
            .map_err(|_| NoPorts::Refused)?;
        Ok::<_, NoPorts>(access.unchecked_into::<MidiAccess>())
    }
    .await;
    if let Some(proxy) = web_proxy() {
        let _ = proxy.send_event(HostEvent::To(host, WebEvent::MidiAccess(result)));
    }
}

impl WebApp {
    /// Whether any canvas holds an element that reads live MIDI, an
    /// application hears or records it, or somebody looked for the ports.
    fn midi_wanted(&self) -> bool {
        if self.host.midi_looked_for() {
            return true;
        }
        #[cfg(feature = "apps")]
        if self.host.applications_take_midi() {
            return true;
        }
        let readers = self.host.midi_readers(self.canvases.keys().copied());
        !readers.is_empty()
    }

    /// The devices are asked for once something looks for them, whatever the
    /// trees hold: a list of them opened just now, after a refusal too.
    pub(super) fn midi_sought(&mut self) {
        self.host.note_midi_lists();
        if self.host.midi_looked_for() {
            self.sync_midi();
        }
    }

    /// The ports there are, or why there are none, for the lists of them.
    pub(super) fn midi_there(&mut self, there: Result<PortNames, NoPorts>) {
        for def in self.host.midi_ports_are(there) {
            self.redraw(def);
        }
    }

    /// Brings the device in step with the trees: asked for when the first
    /// element that listens appears, let go when the last one is freed.
    pub(super) fn sync_midi(&mut self) {
        // a refusal ended every look there was, so this one is new
        if matches!(self.midi_device, MidiDevice::Refused) && self.host.midi_looked_for() {
            self.midi_device = MidiDevice::Closed;
        }
        match (&self.midi_device, self.midi_wanted()) {
            (MidiDevice::Closed, true) => {
                self.midi_device = MidiDevice::Asking;
                self.midi_there(Err(NoPorts::Asked));
                wasm_bindgen_futures::spawn_local(ask(self.id));
            }
            (MidiDevice::Open(_) | MidiDevice::Refused, false) => {
                self.midi_device = MidiDevice::Closed;
            }
            _ => {}
        }
    }

    /// **What the applications sent goes out**, or is dropped where no output
    /// is open yet, which is then asked for.
    #[cfg(feature = "apps")]
    pub(super) fn send_midi(&mut self) {
        let sent = std::mem::take(&mut *self.midi_sent.lock().unwrap_or_else(|e| e.into_inner()));
        if sent.is_empty() {
            return;
        }
        if let MidiDevice::Open(devices) = &self.midi_device {
            for (to, at, bytes) in &sent {
                devices.send(to, *at, bytes);
            }
        } else if !self.host.midi_refused() {
            self.host.look_for_midi();
        }
    }

    /// The browser answered. The elements that asked may be gone by now -- the
    /// person can take as long as they like over a permission -- and then the
    /// access is let go unused.
    pub(super) fn on_midi_access(&mut self, result: Result<MidiAccess, NoPorts>) {
        if let Err(why) = &result {
            self.midi_there(Err(*why));
        }
        let wanted = self.midi_wanted();
        self.midi_device = match result {
            Ok(access) if wanted => {
                log("listening to the browser's MIDI inputs");
                MidiDevice::Open(Devices::listen(access, self.id))
            }
            Ok(_) => MidiDevice::Closed,
            Err(why) => {
                if !self.midi_warned {
                    log(&format!("no MIDI devices: {}", why.said()));
                    self.midi_warned = true;
                }
                if wanted {
                    MidiDevice::Refused
                } else {
                    MidiDevice::Closed
                }
            }
        };
    }

    /// The bytes of one message, from the input `from` or from the page: read into
    /// notes and delivered to every element that listens, reporting whatever
    /// comes back the way a gesture's edit is reported; and handed, with the
    /// Unix second it `came` at, to the applications that take it.
    pub(super) fn on_midi(&mut self, from: &str, bytes: &[u8], came: f64) {
        #[cfg(feature = "apps")]
        self.host.midi_to_applications(from, bytes, came);
        #[cfg(not(feature = "apps"))]
        let _ = came;
        self.midi.feed(from, bytes);
        let notes = self.midi.notes();
        let readers = self.host.midi_readers(self.canvases.keys().copied());
        let effects = self
            .host
            .deliver_midi(&readers, &notes, Some(self.buses.as_ref()));
        self.apply_gesture_effects(effects);
    }
}

#[wasm_bindgen]
impl GuiBridge {
    /// Feeds the bytes of one MIDI message to the host, as a device would
    /// deliver them: every element that reads live MIDI (a roll with
    /// `midi_in`) takes the note, and so does an application that hears or
    /// records it.
    ///
    /// The host listens to the browser's own inputs by itself, so a page
    /// calls this only for MIDI that comes from somewhere else -- another
    /// program's output arriving over a socket, a keyboard drawn on the page.
    /// It is the page's form of routing into the desktop host's port, and a
    /// roll or a track that chose one input does not hear it.
    pub fn midi(&self, bytes: &[u8]) {
        self.send(WebEvent::Midi {
            from: PORT.to_string(),
            bytes: bytes.to_vec(),
            came: js_sys::Date::now() / 1000.0,
        });
    }
}
