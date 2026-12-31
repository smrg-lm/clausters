//! **The widget protocol's vocabulary**: who a request came from
//! ([`ClientId`]), the `/gui_*` addresses, what a scripted pointer event is,
//! and the readers of a message's arguments. What every layer that speaks
//! the protocol names, and nothing that runs it: the dispatch is the host's.

use clausters_core::wire::osc::OscType;
use serde_json::Value;
use std::net::{Ipv4Addr, SocketAddr};

/// Where a request reached the host and where its replies go. The `/gui_*`
/// *encoding* is transport-independent, so client identity is too: every
/// carrier is a variant here, and a new one is added without the protocol
/// dispatch changing. It lives in the agnostic core, not in any one front, so
/// that dispatch names it on every platform.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ClientId {
    /// A UDP datagram source (the native server front).
    Udp(SocketAddr),
    /// A TCP connection on the native server front, by connection id --
    /// length-prefixed frames, replies routed back on the same connection.
    Tcp(u64),
    /// A WebSocket connection on the native server front (`--ws`), by
    /// connection id -- one OSC packet per binary message, replies routed back
    /// on the same connection. The browser's carrier into a native host.
    Ws(u64),
    /// The browser's in-page binding surface (the wasm front feeds OSC packets
    /// in and drains events out through it; there is no socket address), by
    /// the page's number for the client: `0` the page's own script, any other
    /// a client the page linked to the host from another realm or module (a
    /// session's worker, an application of the page's), so a reply reaches
    /// the client that asked and an event the client whose window it is.
    Web(u32),
    /// **An application in the host's own process**, linked to it natively
    /// (`gui::run_local`): the editor's application, which speaks the protocol
    /// a script speaks, with no socket between the two.
    Local,
}

impl ClientId {
    /// **The origin of what the host sends itself**: nobody's address, so
    /// no reply reaches anyone.
    #[must_use]
    pub fn own() -> ClientId {
        ClientId::Udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
    }
}

impl std::fmt::Display for ClientId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientId::Udp(addr) => write!(f, "{addr}"),
            ClientId::Tcp(id) => write!(f, "tcp client {id}"),
            ClientId::Ws(id) => write!(f, "ws client {id}"),
            ClientId::Web(0) => write!(f, "web"),
            ClientId::Web(peer) => write!(f, "web client {peer}"),
            ClientId::Local => write!(f, "local application"),
        }
    }
}

// The `/gui_*` vocabulary (canonical tables in crates/clausters-gui/PLAN.md).
pub const GUI_DEF: &str = "/gui_def";
pub const GUI_SET: &str = "/gui_set";
pub const GUI_FREE: &str = "/gui_free";
pub const GUI_QUERY: &str = "/gui_query";
/// `/gui_ack <seq> <docVersion> [<source> <generation>...] [<reason>]` -- the
/// owner's answer to the edits this host emitted.
///
/// The reply `/gui_event` never had. Everything else the host asks has one
/// (`/gui_query` -> `/gui_info`), and without this an edit the owner refused or
/// transformed was indistinguishable from one it took: the host went on drawing
/// what the hand did, forever.
///
/// It is a verb rather than a property because it is scoped to the
/// **conversation** and not to the tree -- `seq` is per client, so two clients
/// driving one window would collide on a single prop -- and because it does not
/// round-trip, which is what a property has to do here. It rides in the same
/// bundle as the value pushes it accompanies, after them, and it is sent
/// **always**, including when nothing changed: that is exactly what a refusal
/// is.
pub const GUI_ACK: &str = "/gui_ack";
pub const GUI_BIND: &str = "/gui_bind";
pub const GUI_LOAD: &str = "/gui_load";
/// `/gui_font <blob>` -- the typeface every window draws text with, handed over
/// after launch.
///
/// A face is bytes on both fronts -- a native host maps a file, a page fetches a
/// URL -- so *reaching* them is the platform's and *when they may be handed
/// over* is not. Without this verb the browser could change its face at runtime
/// through the raw binding and a window could only take one at launch
/// (`--font`), which is a wasm export growing surface the protocol never had.
///
/// It carries no id: a face is a property of the **host**, not of a window (the
/// size table never followed the typeface), which is also what makes a late
/// hand-over safe -- nothing relayouts, every open window simply redraws.
pub const GUI_FONT: &str = "/gui_font";
/// `/gui_theme <json>` -- the colors this **host** draws its chrome from, handed
/// over after launch.
///
/// The same partial `{"role": "#rrggbb[aa]"}` table a container's `theme` prop
/// takes, scoped to the host instead of to a subtree: the base every theme
/// group is resolved over. It carries no id for that reason -- a look is a
/// property of the host, exactly as a typeface is.
///
/// Without it the browser front could re-theme at runtime through the raw
/// binding while a native one could only take a table at launch (`--theme
/// file.toml`, `[gui.theme]`), which is a wasm export growing surface the
/// protocol never had -- the case `/gui_font` already answered once.
pub const GUI_THEME: &str = "/gui_theme";
/// `/gui_style <seq> [json]`: **the tables in force, read, and a whole theme
/// laid** ([`themes`](super::themes)). `{"scope": name}` reads one
/// application's, and nothing the host's own; `{"lay": theme}` first puts a
/// theme in force there, in place of the one that was: the JSON of a theme's
/// file, the name of one the reader keeps, or null for the reader's own
/// choice again. Answered by [`GUI_APP_REPLY`] with `{"ok": {"look", "theme",
/// "metrics", "name", "themes", "warnings"}}`, every role with its value.
pub const GUI_STYLE: &str = "/gui_style";
/// `/gui_metrics <json>` -- the sizes this **host** lays out with, handed over
/// after launch.
///
/// The theme's counterpart for lengths: a partial `{"role": number}` table over
/// the metrics every widget reads its paddings, strips and hit slop from, with
/// the reserved `scale` key regenerating the whole set at a density. Same
/// reasoning, same shape, same absence before this verb.
pub const GUI_METRICS: &str = "/gui_metrics";
/// `/gui_keys <json>` -- which chord performs which verb in this **host**,
/// handed over after launch.
///
/// The key table's third level, after the config's `[gui.keys]` and a
/// `--keys <file>`: a partial `{"verb": "chord" | ["chord", ...]}` object
/// overlaying the table, `[]` unbinding a verb. A page has no file, so this is
/// how a tab sets its keys -- and how a script gives its application's verbs
/// a key without the user editing anything.
pub const GUI_KEYS: &str = "/gui_keys";
/// `/gui_motion <0|1>` -- whether what opens over a window in this **host**
/// comes in ([`motion`](super::motion)): a list, a tip, a hover card and a dialog fading
/// in and growing over a tenth of a second, or appearing at once.
///
/// A host-wide verb for the reason the others are: a native host says it at
/// launch (`--no-motion`, `[gui] motion`) and a page could not say it at
/// all. On by default.
pub const GUI_MOTION: &str = "/gui_motion";
/// `/gui_headClock <"device"|"transport">` -- which of the engine's counters every
/// playhead in this **host** is drawn from.
///
/// The third of the host-wide verbs, and here for the reason the other two
/// are: a native host could say it at launch (`--clock`) and a page could not
/// say it at all, so a script driving a multitrack had no way to ask for the
/// only counter that means anything to an editor.
///
/// `device` is the sample clock, which never stops -- what a host watching a
/// live server wants, since its meters, scopes and taps are all on that axis.
/// `transport` is the transport's **position**: it holds while it is
/// stopped, jumps wherever `/transport_locate` puts it and wraps at a loop's
/// end, all in the engine. A window drawing it needs no anchor of its own
/// (`playhead_at` of `0`) and no message per frame, which is what lets a client
/// hand playback to the transport and stop computing time.
pub const GUI_CLOCK: &str = "/gui_headClock";
/// `/gui_verb <window> <verb>` -- perform a verb on a window, as its key, its
/// menu entry or its tool would.
///
/// **The window's verbs are an API, and this is its door.** A key, a menu
/// entry and a tool all end in the one dispatch the gesture machine has --
/// offered to the focused element, the window's `main` view, the window, and
/// the window's owner -- and this reaches the same dispatch with no pointer,
/// the hand being nowhere on the window: what a tool does. So a verb a script
/// asks for does exactly what the same verb from the window does, and a verb
/// added to the table is reachable from here without touching the protocol.
/// What the verb edits reaches the owner as the same `/gui_event` the window
/// would send, so the answer arrives the way a gesture's does.
///
/// **The asker is answered [`GUI_PERFORMED`] once the verb is done**: on a
/// window an application holds, once the application has answered it and
/// the work it started (a render) has landed; on a client's window, once
/// the host has performed it and sent what it sends the owner.
pub const GUI_VERB: &str = "/gui_verb";
/// `/gui_capture <window> <path>` -- write the window's picture to `path` as
/// a PNG, and answer [`GUI_CAPTURED`] once the file is whole.
///
/// **The picture is the screen's, by construction**: the frame is drawn with
/// the one `frame::render` the window is drawn with, into a texture of the
/// window's size rather than into its surface, and read back. A capture path
/// of its own would be a second picture to keep in agreement with the first.
/// The frame is a whole one whatever the window last drew, and the live
/// layers in it -- a meter, a playhead -- are where they are at the moment
/// the capture is handled.
///
/// It is drawn after everything the host has received before it, so a
/// script that asked for a verb and then for a picture gets the picture of
/// the verb done -- as far as the host is concerned. An edit that goes to the
/// window's owner comes back as corrections, and waiting for those is the
/// client's: its `capture` waits until the turns it has outstanding are
/// answered before it asks.
///
/// A **path** means what it means to every verb that takes one: a path on the
/// disk natively, relative to the host's working directory unless absolute,
/// and a path in the page's own storage in a tab.
pub const GUI_CAPTURE: &str = "/gui_capture";
/// `/gui_pointer <window> <kind> <x> <y> [mods]` -- a hand played to a
/// window: a press, a move or a release of the primary button at `(x, y)`,
/// or a press of the secondary one, handed to the window's gesture machine
/// as the front's own pointer input is -- the same press, drag and release a
/// mouse reaches, so a scripted drag *is* the drag.
///
/// `kind` is `"press"`, `"move"` or `"release"`, or `"context"` for the
/// secondary button, which opens the context menu of what is under it; a
/// move with the button pressed drags and one without hovers, exactly as the
/// pointer's do. The
/// point is in the window's **device pixels** -- the pixels of its
/// framebuffer, which are a capture's ([`GUI_CAPTURE`]) -- so a script finds
/// what to point at in the picture and points there. `mods` names the
/// modifiers held for that one event, `+`-separated (`"shift"`,
/// `"ctrl+alt"`); none are held otherwise, whatever the keyboard holds.
pub const GUI_POINTER: &str = "/gui_pointer";
/// `/gui_keypress <window> <key> [mods]`: a key pressed on a window, handed to
/// its one keyboard dispatch as the front's own keyboard hands it: the
/// popup layer, the focus ring, the focused element, then the key table and
/// the verb it names.
///
/// `key` is spelled as a key table spells it: one character (`"a"`,
/// `"?"`), or a named key (`"space"`, `"Enter"`, `"Backspace"`, `"Delete"`,
/// `"Left"`, `"Home"`, `"Escape"`, `"Tab"`, `"F5"`). `mods` names the
/// modifiers held for that one press, as [`GUI_POINTER`]'s do. A letter is
/// what the keyboard would give: upper case under Shift alone, lower case
/// under Ctrl or Alt, as written otherwise.
pub const GUI_KEYPRESS: &str = "/gui_keypress";
/// `/gui_text <window> <text>`: text typed into a window, each character
/// pressed in turn with no modifier held, as the front types what an input
/// method or a compose sequence committed. A newline is Enter and a tab is
/// Tab; any other control character makes the whole text refused.
pub const GUI_TEXT: &str = "/gui_text";
/// `/gui_clipboard <json> [blob...]` -- an owner puts a document on the
/// host-wide clipboard: what a copy over a view it copies for left there (a
/// span of a take copied on the server, named by the buffer it is in).
/// `json` is the typed clipboard document and the blobs are the payloads it
/// names, as a paste carries them.
pub const GUI_CLIPBOARD: &str = "/gui_clipboard";
/// `/gui_captured <window> <path> [reason]` -- the answer to a
/// [`GUI_CAPTURE`]: the file is whole, or, with a reason, it was not written.
pub const GUI_CAPTURED: &str = "/gui_captured";
/// `/gui_performed <window> <verb> [reason]` -- the answer to a
/// [`GUI_VERB`]: the verb is done, or, with a reason, the window refused it
/// -- the first refusal the window said while the verb was out (not
/// available now, no such verb, the owner's own reason, a render that
/// failed), which is what its status bar shows.
pub const GUI_PERFORMED: &str = "/gui_performed";
pub const GUI_INFO: &str = "/gui_info";
pub const GUI_EVENT: &str = "/gui_event";
pub const GUI_CLOSED: &str = "/gui_closed";
/// `/gui_app_open <seq> <app> <json>`: **open an application this host
/// owns**. `app` names which (`"audio"`, the audio editor) and `json` its
/// options (`{"path", "title"}`). Answered by [`GUI_APP_REPLY`] with the
/// window it opened in, `{"ok": {"window": id}}`, which is the handle every
/// later call names, once its file is open. The window is the host's: its gestures are answered
/// here and reach no client, and the client that opened it is told
/// [`GUI_CLOSED`] when it goes.
pub const GUI_APP_OPEN: &str = "/gui_app_open";
/// `/gui_engine <seq>`: **the applications' engine, as a client reaches it**.
/// Answered by [`GUI_APP_REPLY`] with the file of the segment the engine is
/// served at and the share of its ids a client allocates from,
/// `{"ok": {"shm": path, "share": [index, of]}}`, or why there is none. A
/// host on a display opens the engine as it starts; a headless one opens it
/// here, and answers once it is open.
pub const GUI_ENGINE: &str = "/gui_engine";
/// `/gui_app_call <seq> <window> <json>`: **one call to the application
/// open in `window`**, the door a client is the application's handler
/// through: `{"member": {"verb", ...}}` asks its editor something or sets
/// something on it and is answered at once; `{"do": {"verb", ...}}` is one
/// of its actions (a save, a reverse), carried to its end and answered
/// when it ends, renders and all; `{"read": {}}` reads what the window
/// holds now, whole, with the editing context's version; `{"query": name}`
/// reads its state (`transport`, `version`, `actions`, and `history`: the
/// undo order of the file in focus).
/// Answered by [`GUI_APP_REPLY`].
pub const GUI_APP_CALL: &str = "/gui_app_call";
/// `/gui_app_list <seq>`: **the applications' windows this host holds**,
/// answered by [`GUI_APP_REPLY`] with one `{"window", "app", "title",
/// "held"}` each, `held` whether a client holds it. A window no client
/// holds is taken by its id with [`GUI_APP_OPEN`]'s `{"window": id}`.
pub const GUI_APP_LIST: &str = "/gui_app_list";
/// `/gui_midi_inputs <seq>`: **the MIDI inputs there are**, answered by
/// [`GUI_APP_REPLY`] with the list of their names: the devices connected and,
/// on the desktop, the fixed ports the preferences name. A track or a roll
/// listens to one by its name.
pub const GUI_MIDI_INPUTS: &str = "/gui_midi_inputs";
/// `/gui_midi_outputs <seq>`: **the MIDI outputs there are**, as
/// [`GUI_MIDI_INPUTS`] answers the inputs. A track, a box of notes, a roll or
/// a score plays out of one by its name.
pub const GUI_MIDI_OUTPUTS: &str = "/gui_midi_outputs";
/// `/gui_app_release <seq> <window>`: **the client holding application
/// window `window` lets go of it**: the window goes on as the host's own,
/// asking before a close loses work, until a client takes it by its id.
/// Answered by [`GUI_APP_REPLY`] with `{"left", "snapshot"}`, what the
/// window would leave if it closed now, in the shapes [`GUI_CLOSED`]
/// carries. The program the host runs in may let go of any.
pub const GUI_APP_RELEASE: &str = "/gui_app_release";
/// `/gui_app_renew`: **the client still holds its applications' windows**.
/// A client on UDP says nothing when it goes, so it holds them for a time
/// (`LEASE`, thirty seconds) after it last renewed, and renews every ten
/// while it holds any; once the time is out they are let go of, as its
/// [`GUI_APP_RELEASE`] of each would. Not answered. A connection's close
/// says when a client on TCP or a WebSocket goes, and it holds for as long
/// as it is connected.
pub const GUI_APP_RENEW: &str = "/gui_app_renew";
/// `/gui_app_changed <window> <version>`: **what an application's window
/// holds moved by a hand**, told the client that holds it, in every
/// application: a gesture, a verb or a step in the window (or in a roll a
/// multitrack opened) moved the editing context to `version`, an edit that
/// renders once its render lands. A recording is told as it lands on its
/// tracks, whoever began it. A client that keeps a copy brings it to
/// the window's; one that reads the window at every read has nothing to do.
/// Its own calls are not told: it already knows them.
pub const GUI_APP_CHANGED: &str = "/gui_app_changed";
/// `/gui_app_released <window> <json>`: **an application's window let go
/// of the document it was opened over**, told the client that holds it:
/// the hand opened another, made a new one or closed it, and `json` is what
/// the window left it as, in the shape a [`GUI_APP_OPEN`] `snapshot` takes.
/// The client's structure holds that from then on, and the client goes on
/// holding the window: its [`GUI_CLOSED`] carries nothing.
pub const GUI_APP_RELEASED: &str = "/gui_app_released";
/// `/gui_app_reply <seq> <json>`: the answer to a [`GUI_APP_OPEN`] or a
/// [`GUI_APP_CALL`] with the same `seq`: `{"ok": value}`, or
/// `{"error": {"type", "message"}}` with the kind the application raised
/// (`value`, `command`, `runtime`).
pub const GUI_APP_REPLY: &str = "/gui_app_reply";
/// `/gui_dock <seq> <json>`: **one call to the dock** ([`dock::call`](super::dock::call)):
/// its layout read (`{"verb": "layout"}`) or put back (`restore`), a pane
/// shown, moved among another's tabs or beside it (`select`, `join`,
/// `split`), a hand on its surface (`pointer`) or its picture (`capture`).
/// Answered by [`GUI_DOCK_REPLY`]; a host with no dock answers an error.
pub const GUI_DOCK: &str = "/gui_dock";
/// `/gui_dock_reply <seq> <json>`: the answer to a [`GUI_DOCK`] with the
/// same `seq`: `{"ok": state}`, the dock as it stands after the call, or
/// `{"error": {"type", "message"}}`.
pub const GUI_DOCK_REPLY: &str = "/gui_dock_reply";
/// `/gui_dock_quit <json>`: **what the client that quits the application
/// does of the quit** (`{"verb": "own_quit"}` on [`GUI_DOCK`]), once the
/// host's question is answered: `{"do": "save", "window", "title"}` saves
/// that document of its own and answers `{"verb": "saved", "saved": bool}`; `{"do": "quit"}` ends
/// the application, as its own end needs ([`quit`](super::quit)).
pub const GUI_DOCK_QUIT: &str = "/gui_dock_quit";
/// `/gui_dock_unsaved <json>`: **what the applications this host holds
/// would lose**, told to the client that quits the application when it says
/// so and whenever it changes: `{"unsaved": [{"window", "title"}...]}`, the
/// documents whose window is their only holder and holds unsaved work.
pub const GUI_DOCK_UNSAVED: &str = "/gui_dock_unsaved";
/// `/gui_dock_left <json>`: **what the client that quits the application is
/// handed back** of what it kept (`{"verb": "own_kept"}` on [`GUI_DOCK`]) in a
/// run that ended without its end: `{"kept": [...]}`, each as it was handed
/// over. Said once, after `own_quit`, when there is any; its next `own_kept`
/// says what it keeps from then on.
pub const GUI_DOCK_LEFT: &str = "/gui_dock_left";
/// `/gui_server <host:port> [shm] [i/of]`: **points a running host at an
/// audio server** -- its client leg, the shared segment it maps (an empty
/// string for none) and its share of the server's ids -- what `--server`,
/// `--shm` and `--id-share` give a host at boot. How a session attaches to a
/// host it did not boot (an editor's) and wires it to its own server. The
/// address `engine` names the applications' engine in the host's own
/// process ([`GUI_ENGINE`]): a session playing on it points the host there,
/// and the host is then the engine's client in its process, its segment
/// mapped for the buses.
pub const GUI_SERVER: &str = "/gui_server";
/// `/gui_project <seq> [folder]`: **the project a running host is in**
/// ([`project`](super::project)). With a folder it goes to that project, and
/// with an empty one to none, what `--project` and `--no-project` say at
/// start; the applications' windows close, and unsaved work in them is asked
/// about as a quit asks. Answered by [`GUI_APP_REPLY`] with
/// `{"ok": {"root": folder or null}}`, the folder the host is in once that
/// is settled, which is the one it was in when the question was cancelled.
pub const GUI_PROJECT: &str = "/gui_project";
/// `/gui_keep <seq> <key> [json]`: **what an owner keeps of the project the
/// host is in**, under its own key, among the user's data and never in the
/// project's folder ([`remember::Projects`](super::remember::Projects)).
/// With no `json` it reads the entry, answered by [`GUI_APP_REPLY`] with
/// `{"ok": {"entry": value or null}}`; with one it keeps it (`null` keeps
/// nothing more), answered with `{"ok": {}}`. Refused where the host is in
/// no project. The key `host` is the host's own: the applications' windows
/// it opens again when it goes into the project.
pub const GUI_KEEP: &str = "/gui_keep";
/// `/gui_preferences <seq> [json]`: **the reader's preferences**, by
/// application ([`preferences`](super::preferences)). With no `json` they
/// are read; with one, `{"audio": {"rms": false}}`, what it names is chosen
/// and kept, a null giving a preference back to the application's own, whole
/// or not at all. Answered by [`GUI_APP_REPLY`] with `{"ok": {...}}`, every
/// preference in force after it, or with why it was refused.
pub const GUI_PREFERENCES: &str = "/gui_preferences";

/// What a scripted pointer event is ([`GUI_POINTER`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKind {
    /// The primary button goes down.
    Press,
    /// The pointer moves: a drag step with the button down, a hover without.
    Move,
    /// The primary button comes up.
    Release,
    /// The secondary button goes down: the context menu of what is there.
    Context,
}

impl PointerKind {
    /// The kind a [`GUI_POINTER`] names, or `None` for a word it does not.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "press" => Some(Self::Press),
            "move" => Some(Self::Move),
            "release" => Some(Self::Release),
            "context" => Some(Self::Context),
            _ => None,
        }
    }
}

/// The modifiers held for one scripted pointer event ([`GUI_POINTER`]) or
/// key ([`GUI_KEYPRESS`]):
/// the three the gesture machine reads. `ctrl` is the host's command key,
/// as a key table's `Ctrl` is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerMods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl PointerMods {
    /// Reads `"shift+ctrl"`-style names; an empty string holds none, and a
    /// name it does not know is `Err` with that name.
    pub fn parse(names: &str) -> Result<Self, String> {
        let mut mods = Self::default();
        for name in names.split('+').map(str::trim).filter(|n| !n.is_empty()) {
            match name.to_ascii_lowercase().as_str() {
                "shift" => mods.shift = true,
                "ctrl" | "cmd" | "command" => mods.ctrl = true,
                "alt" | "option" => mods.alt = true,
                _ => return Err(name.to_string()),
            }
        }
        Ok(mods)
    }
}

/// Collects the trailing OSC blob arguments of a `/gui_def` (the bulk data, e.g.
/// waveform samples) into a list a `Widget` can index by `"blob"`.
pub fn blob_args(args: &[OscType]) -> Vec<Vec<u8>> {
    args.iter()
        .filter_map(|a| match a {
            OscType::Blob(b) => Some(b.clone()),
            _ => None,
        })
        .collect()
}

/// The i-th argument as an `i32`, if present, integer-typed and within what
/// an `i32` counts: a long past it is no `i32`, rather than one wrapped.
pub fn int_arg(args: &[OscType], i: usize) -> Option<i32> {
    match args.get(i) {
        Some(OscType::Int(n)) => Some(*n),
        Some(OscType::Long(n)) => i32::try_from(*n).ok(),
        _ => None,
    }
}

/// **A position or a span in frames, as it crosses the wire**: a whole frame
/// as a long, and a fraction of one (a window's edge) as a double. Never
/// narrower: a float holds a whole frame only up to 2^24 of them, under six
/// minutes at 48 kHz, and an int only up to 2^31, under twelve hours.
pub fn frames_arg(frames: f64) -> OscType {
    if frames.fract() == 0.0 && frames.abs() < 9.0e15 {
        OscType::Long(frames as i64)
    } else {
        OscType::Double(frames)
    }
}

/// The i-th argument as a number, whichever width or kind it was sent as --
/// a coordinate a client may write as `3` or as `3.0`.
pub fn number_arg(args: &[OscType], i: usize) -> Option<f64> {
    match args.get(i) {
        Some(OscType::Float(v)) => Some(f64::from(*v)),
        Some(OscType::Double(v)) => Some(*v),
        Some(OscType::Int(n)) => Some(f64::from(*n)),
        Some(OscType::Long(n)) => Some(*n as f64),
        _ => None,
    }
}

/// The i-th argument as a string slice, if present and string-typed.
pub fn string_arg(args: &[OscType], i: usize) -> Option<&str> {
    match args.get(i) {
        Some(OscType::String(s)) => Some(s.as_str()),
        _ => None,
    }
}

/// One argument read as a JSON **object** -- what the two host-wide tables
/// cross as, the way every other structured value on this wire does.
pub fn json_table(
    args: &[OscType],
    i: usize,
) -> Option<serde_json::Map<String, serde_json::Value>> {
    let bytes = json_arg(args, i)?;
    match serde_json::from_slice::<serde_json::Value>(bytes) {
        Ok(serde_json::Value::Object(table)) => Some(table),
        _ => None,
    }
}

/// The i-th argument as JSON bytes: a string or a blob (both accepted, as
/// `/def_send synth` accepts a SynthDef either way).
pub fn json_arg(args: &[OscType], i: usize) -> Option<&[u8]> {
    match args.get(i) {
        Some(OscType::String(s)) => Some(s.as_bytes()),
        Some(OscType::Blob(b)) => Some(b.as_slice()),
        _ => None,
    }
}

/// Turns a flat `k, v, k, v, ...` OSC tail into `(String, Value)` pairs,
/// preserving the int/float distinction (an OSC `Int` stays an integer JSON
/// number, a `Float` a floating one). A trailing unpaired key is ignored.
pub fn key_value_pairs(tail: &[OscType]) -> Vec<(String, Value)> {
    let mut pairs = Vec::new();
    let mut it = tail.iter();
    while let (Some(k), Some(v)) = (it.next(), it.next()) {
        if let OscType::String(key) = k
            && let Some(value) = osc_to_value(v)
        {
            pairs.push((key.clone(), value));
        }
    }
    pairs
}

/// A **blob** in a value slot is bulk samples -- the same raw little-endian
/// `f32` a `/gui_def`'s trailing blobs carry, and the one payload a scalar wire
/// cannot spell out.
///
/// It expands to the array the inline `data` prop would have held, so nothing
/// downstream learns a second shape: a live view's samples are replaced by the
/// path that already replaces them. This is what lets a client past the inline
/// ceiling change what a widget draws without redefining the window -- a native
/// one rewrites the file it spilled to, and a page has no file.
pub fn blob_to_samples(bytes: &[u8]) -> Option<Value> {
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    Some(Value::Array(
        clausters_core::wire::osc::blob_samples(bytes)
            .map(Value::from)
            .collect(),
    ))
}

/// One OSC primitive as a JSON value, keeping integers and floats apart -- and
/// a blob as the sample array it carries (see [`blob_to_samples`]).
pub fn osc_to_value(arg: &OscType) -> Option<Value> {
    match arg {
        OscType::Int(n) => Some(Value::from(*n)),
        OscType::Long(n) => Some(Value::from(*n)),
        OscType::Float(x) => Some(Value::from(*x)),
        OscType::Double(x) => Some(Value::from(*x)),
        OscType::String(s) => Some(Value::from(s.clone())),
        OscType::Blob(b) => blob_to_samples(b),
        _ => None,
    }
}

/// One scalar JSON value as an OSC primitive for a `/gui_info` reply, keeping
/// integers (`Int`, or `Long` past it) and fractions (`Double`) apart; `None`
/// for structural values.
pub fn scalar_arg(v: &Value) -> Option<OscType> {
    match v {
        Value::Bool(b) => Some(OscType::Int(*b as i32)),
        // An integer past what an `int32` counts -- a frame of a take of
        // hours -- goes as a long rather than wrapping negative.
        Value::Number(n) if n.is_i64() || n.is_u64() => {
            let n = n.as_i64()?;
            Some(i32::try_from(n).map_or(OscType::Long(n), OscType::Int))
        }
        // and a fraction as a double: a float holds a frame of a take of
        // minutes only, and a reply is no place to lose one
        Value::Number(n) => Some(OscType::Double(n.as_f64()?)),
        Value::String(s) => Some(OscType::String(s.clone())),
        _ => None,
    }
}
