//! X11 parent windows and bounded main-thread callback registrations.
use crate::format::EditorState;
use clausters_core::wire::plugin_shm::{Event, EventKind, EventList};
use std::ffi::CString;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use x11_dl::xlib;

pub(crate) const CALLBACKS: usize = 64;
/// The fastest timer a plugin gets; a shorter request, including zero, is raised to it.
const MIN_TIMER_MS: u64 = 10;
/// The default handler exits the process. A plugin's own X request failing must
/// fail that request, not the helper -- every caller here checks its results.
extern "C" fn x_error(_: *mut xlib::Display, event: *mut xlib::XErrorEvent) -> i32 {
    // SAFETY: Xlib passes a valid event for the duration of this call.
    let code = unsafe { (*event).error_code };
    eprintln!("clausters-plugin-host: X11 error {code} ignored");
    0
}
static X_ERRORS: std::sync::Once = std::sync::Once::new();
pub(crate) struct Window {
    x: xlib::Xlib,
    display: *mut xlib::Display,
    pub id: u64,
    delete: xlib::Atom,
    state: EditorState,
    resize_pending_until: Option<Instant>,
    resizable: (bool, bool),
}
pub(crate) enum WindowEvent {
    Close,
    Resize(u32, u32),
    /// The undo's key, or the redo's.
    Step(EventKind),
}

/// **The steps of the history asked for in the window**, from the main thread
/// that reads its keys to the audio thread that tells the server.
#[derive(Default)]
pub(crate) struct Steps {
    undo: AtomicU32,
    redo: AtomicU32,
}
impl Steps {
    pub fn ask(&self, kind: EventKind) {
        let asked = if kind == EventKind::Redo {
            &self.redo
        } else {
            &self.undo
        };
        asked.fetch_add(1, Ordering::Release);
    }
    /// What was asked, into `result`; what does not fit waits for the next.
    pub fn tell(&self, result: &mut EventList) {
        for (asked, kind) in [(&self.undo, EventKind::Undo), (&self.redo, EventKind::Redo)] {
            while asked.load(Ordering::Acquire) > 0 {
                let event = Event {
                    kind: kind as u32,
                    note_id: -1,
                    port: -1,
                    channel: -1,
                    key: -1,
                    ..Event::default()
                };
                if !result.push(event) {
                    return;
                }
                asked.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }
}

/// Caps Lock and Num Lock, which are modifiers to X: a grab names each state.
const LOCKS: [u32; 4] = [
    0,
    xlib::LockMask,
    xlib::Mod2Mask,
    xlib::LockMask | xlib::Mod2Mask,
];
impl Window {
    pub fn new(title: &str, width: u32, height: u32) -> Result<Self, String> {
        if !EditorState::valid_size(width, height) {
            return Err("invalid plugin editor size".into());
        }
        let title = CString::new(title).map_err(|_| "invalid plugin editor title")?;
        let x = xlib::Xlib::open().map_err(|e| e.to_string())?;
        // SAFETY: all Xlib objects below belong to this helper main thread.
        unsafe {
            X_ERRORS.call_once(|| {
                (x.XSetErrorHandler)(Some(x_error));
            });
            let display = (x.XOpenDisplay)(std::ptr::null());
            if display.is_null() {
                return Err("native plugin editor requires an X11/XWayland display".into());
            }
            let root = (x.XDefaultRootWindow)(display);
            let id = (x.XCreateSimpleWindow)(display, root, 0, 0, width, height, 0, 0, 0);
            (x.XStoreName)(display, id, title.as_ptr());
            (x.XSelectInput)(display, id, xlib::StructureNotifyMask);
            let delete = (x.XInternAtom)(display, c"WM_DELETE_WINDOW".as_ptr(), 0);
            (x.XSetWMProtocols)(display, id, &delete as *const _ as *mut _, 1);
            // The plugin attaches over its own connection: the parent must
            // exist on the server before its id is handed over.
            (x.XSync)(display, 0);
            let window = Self {
                x,
                display,
                id,
                delete,
                resize_pending_until: None,
                resizable: (true, true),
                state: EditorState {
                    open: true,
                    width,
                    height,
                },
            };
            window.take_history_keys();
            Ok(window)
        }
    }
    /// **Ctrl+Z and Ctrl+Shift+Z are taken from the plugin**: what an editor
    /// moves is its owner's edit, so its undo is too. A grab on the parent is
    /// looked at before the window that has the keyboard, so it holds
    /// whatever the plugin's own window asks for.
    fn take_history_keys(&self) {
        // SAFETY: live main-thread window and display.
        unsafe {
            (self.x.XUngrabKey)(self.display, xlib::AnyKey, xlib::AnyModifier, self.id);
            let code = (self.x.XKeysymToKeycode)(self.display, x11_dl::keysym::XK_z.into());
            if code == 0 {
                return;
            }
            for shift in [0, xlib::ShiftMask] {
                for lock in LOCKS {
                    (self.x.XGrabKey)(
                        self.display,
                        i32::from(code),
                        xlib::ControlMask | shift | lock,
                        self.id,
                        0,
                        xlib::GrabModeAsync,
                        xlib::GrabModeAsync,
                    );
                }
            }
            (self.x.XFlush)(self.display);
        }
    }
    pub fn resize_hints(&mut self, horizontal: bool, vertical: bool) {
        self.resizable = (horizontal, vertical);
        // SAFETY: hints and all Xlib objects remain on their owning main thread.
        unsafe {
            let mut hints: xlib::XSizeHints = std::mem::zeroed();
            hints.flags = xlib::PMinSize | xlib::PMaxSize;
            hints.min_width = if horizontal {
                1
            } else {
                self.state.width as i32
            };
            hints.max_width = if horizontal {
                16384
            } else {
                self.state.width as i32
            };
            hints.min_height = if vertical {
                1
            } else {
                self.state.height as i32
            };
            hints.max_height = if vertical {
                16384
            } else {
                self.state.height as i32
            };
            (self.x.XSetWMNormalHints)(self.display, self.id, &mut hints);
        }
    }
    pub fn show(&self) {
        // SAFETY: live main-thread window and display.
        unsafe {
            (self.x.XMapRaised)(self.display, self.id);
            (self.x.XFlush)(self.display);
        }
    }
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), String> {
        if !EditorState::valid_size(width, height) {
            return Err("invalid plugin editor size".into());
        }
        self.resize_pending_until = Some(Instant::now() + Duration::from_millis(500));
        self.state.width = width;
        self.state.height = height;
        self.resize_hints(self.resizable.0, self.resizable.1);
        // SAFETY: live main-thread window and display.
        unsafe {
            (self.x.XResizeWindow)(self.display, self.id, width, height);
            (self.x.XFlush)(self.display);
        }
        Ok(())
    }
    pub fn state(&self) -> EditorState {
        self.state
    }
    pub fn events(&mut self) -> Vec<WindowEvent> {
        let mut events = Vec::new();
        // SAFETY: XPending makes XNextEvent nonblocking; union access follows its tag.
        unsafe {
            for _ in 0..256 {
                if (self.x.XPending)(self.display) == 0 {
                    break;
                }
                let mut event: xlib::XEvent = std::mem::zeroed();
                (self.x.XNextEvent)(self.display, &mut event);
                match event.get_type() {
                    xlib::ClientMessage
                        if event.client_message.data.get_long(0) as u64 == self.delete =>
                    {
                        events.push(WindowEvent::Close)
                    }
                    // only the keys grabbed come here
                    xlib::KeyPress => {
                        let shifted = event.key.state & xlib::ShiftMask != 0;
                        events.push(WindowEvent::Step(if shifted {
                            EventKind::Redo
                        } else {
                            EventKind::Undo
                        }));
                    }
                    // another keyboard: the letter may be on another key
                    xlib::MappingNotify => {
                        (self.x.XRefreshKeyboardMapping)(&mut event.mapping);
                        self.take_history_keys();
                    }
                    xlib::ConfigureNotify => {}
                    _ => {}
                }
            }
            // Queued ConfigureNotify events may describe an older resize.
            // Read current geometry once, instead of replaying stale sizes back
            // into the plugin and oscillating between old and new dimensions.
            let mut attributes: xlib::XWindowAttributes = std::mem::zeroed();
            if (self.x.XGetWindowAttributes)(self.display, self.id, &mut attributes) != 0 {
                let (width, height) = (attributes.width as u32, attributes.height as u32);
                if width == self.state.width && height == self.state.height {
                    self.resize_pending_until = None;
                }
                let awaiting_wm = self
                    .resize_pending_until
                    .is_some_and(|until| Instant::now() < until);
                if !awaiting_wm
                    && EditorState::valid_size(width, height)
                    && (width != self.state.width || height != self.state.height)
                {
                    self.state.width = width;
                    self.state.height = height;
                    events.push(WindowEvent::Resize(width, height));
                }
            }
        }
        events
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: plugin detaches before this parent is freed, on the same thread.
        unsafe {
            (self.x.XDestroyWindow)(self.display, self.id);
            (self.x.XCloseDisplay)(self.display);
        }
    }
}

pub(crate) struct Timer<T> {
    pub id: T,
    period: Duration,
    next: Instant,
}
impl<T> Timer<T> {
    pub fn new(id: T, milliseconds: u64) -> Result<Self, String> {
        let period = Duration::from_millis(milliseconds.max(MIN_TIMER_MS));
        let next = Instant::now()
            .checked_add(period)
            .ok_or("invalid plugin timer period")?;
        Ok(Self { id, period, next })
    }
    pub fn due(&mut self) -> bool {
        let now = Instant::now();
        if now < self.next {
            return false;
        }
        // Coalesce missed ticks: callbacks must not starve administrative requests.
        self.next = now + self.period;
        true
    }
}
pub(crate) fn fd_ready(fd: i32, events: i16) -> i16 {
    let mut descriptor = libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    // SAFETY: one valid descriptor, zero timeout, main thread only.
    if unsafe { libc::poll(&mut descriptor, 1, 0) } > 0 {
        descriptor.revents
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_asked_are_told_once_and_wait_for_room() {
        let steps = Steps::default();
        steps.ask(EventKind::Undo);
        steps.ask(EventKind::Undo);
        steps.ask(EventKind::Redo);
        let kinds = |list: &EventList| -> Vec<u32> {
            list.values[..list.count as usize]
                .iter()
                .map(|e| e.kind)
                .collect()
        };
        let mut told = EventList::default();
        steps.tell(&mut told);
        assert_eq!(kinds(&told), [11, 11, 12]);
        let mut full = EventList::default();
        while full.push(told.values[0]) {}
        steps.ask(EventKind::Undo);
        steps.tell(&mut full);
        let mut next = EventList::default();
        steps.tell(&mut next);
        assert_eq!(kinds(&next), [11], "it waited");
    }

    /// The keys, pressed in a child window that asks for every key itself, as
    /// the plugin toolkits' do.
    #[test]
    #[ignore = "opens a native window; run by hand with --ignored"]
    fn the_history_s_keys_are_taken_before_the_plugin_s_window() {
        let mut window = Window::new("undo keys", 200, 100).unwrap();
        window.show();
        let test = x11_dl::xtest::Xf86vmode::open().unwrap();
        // SAFETY: a second connection of this test's own, as a plugin's is.
        unsafe {
            let x = xlib::Xlib::open().unwrap();
            let display = (x.XOpenDisplay)(std::ptr::null());
            let child = (x.XCreateSimpleWindow)(display, window.id, 0, 0, 200, 100, 0, 0, 0);
            (x.XSelectInput)(display, child, xlib::KeyPressMask | xlib::KeyReleaseMask);
            (x.XMapRaised)(display, child);
            (x.XSync)(display, 0);
            std::thread::sleep(Duration::from_millis(400));
            (x.XSetInputFocus)(display, child, xlib::RevertToParent, xlib::CurrentTime);
            (x.XSync)(display, 0);
            let code = |sym: u32| u32::from((x.XKeysymToKeycode)(display, u64::from(sym)));
            let (ctrl, shift, z, a) = (
                code(x11_dl::keysym::XK_Control_L),
                code(x11_dl::keysym::XK_Shift_L),
                code(x11_dl::keysym::XK_z),
                code(x11_dl::keysym::XK_a),
            );
            for keys in [&[ctrl, z][..], &[ctrl, shift, z], &[ctrl, a], &[z]] {
                for &key in keys {
                    (test.XTestFakeKeyEvent)(display, key, 1, 0);
                }
                for &key in keys.iter().rev() {
                    (test.XTestFakeKeyEvent)(display, key, 0, 0);
                }
            }
            (x.XSync)(display, 0);
            std::thread::sleep(Duration::from_millis(200));
            let mut plugin = Vec::new();
            while (x.XPending)(display) > 0 {
                let mut event: xlib::XEvent = std::mem::zeroed();
                (x.XNextEvent)(display, &mut event);
                if event.get_type() == xlib::KeyPress && event.key.keycode != ctrl {
                    plugin.push(event.key.keycode);
                }
            }
            (x.XCloseDisplay)(display);
            let steps: Vec<_> = window
                .events()
                .into_iter()
                .filter_map(|event| match event {
                    WindowEvent::Step(kind) => Some(kind),
                    _ => None,
                })
                .collect();
            assert_eq!(steps, [EventKind::Undo, EventKind::Redo]);
            assert!(plugin.contains(&a), "the other keys are the plugin's");
            assert_eq!(plugin.iter().filter(|&&key| key == z).count(), 1);
        }
    }
}
