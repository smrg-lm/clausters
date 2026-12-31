//! The shared configuration model: one TOML schema for the server and every
//! client.
//!
//! Configuration is **read-only** to the programs (the user edits the files;
//! machine-written state lives elsewhere -- the def store, `boot.json`,
//! `midi.json`). It comes from two layers, the lower overridden by the higher:
//!
//! 1. **user** -- `$CLAUSTERS_CONFIG`, else `clausters/config.toml` in the
//!    platform's configuration folder (`folders::config`: `$XDG_CONFIG_HOME` or
//!    `~/.config` on Linux, `%APPDATA%` on Windows, `~/Library/Application
//!    Support` on macOS).
//! 2. **project** -- the nearest `clausters.toml` walking up from where the
//!    program starts ([`super::project::Place`]: its project, else the folder
//!    of the file it is launched over, else the working directory).
//!
//! A relative path in a file (`data_dir`, `font`) is read from that file's own
//! folder, so a program started in a folder under it finds what it names.
//!
//! A program then applies its own CLI flags on top, so the full precedence is
//! **CLI flag > project file > user file > compiled default**. Every field is an
//! [`Option`]: `None` means "not set at this layer", so [`Config::merge`] is a
//! plain field-by-field "higher layer wins if present". The compiled defaults
//! are not encoded here -- each program keeps its own, applied last when a field
//! is still `None`.
//!
//! The structs are platform-agnostic and compile on `wasm32`; only the path
//! resolution and file reading (which a browser host never does) are gated to
//! native targets, like the rest of the platform seam.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

#[cfg(feature = "cli")]
pub mod cli;

/// The whole configuration tree: one section per audience. Unknown keys are
/// ignored (forward compatibility), and every field is optional.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The audio server (`[server]`).
    pub server: ServerConfig,
    /// The Python (and future) client (`[client]`).
    pub client: ClientConfig,
    /// The GUI host (`[gui]`).
    pub gui: GuiConfig,
    /// The standalone app launch (`[standalone]`).
    pub standalone: StandaloneConfig,
}

/// `[server]` -- defaults for the audio server's CLI options.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    /// The base OSC port (`--port`), default 57110: UDP binds it and TCP
    /// follows it. Moving UDP alone is a CLI matter (`--udp`) -- in a config
    /// file, write the base here and give `tcp` a number of its own.
    pub port: Option<u16>,
    /// DSP worker threads (`--workers`); 0 lets the server choose.
    pub workers: Option<usize>,
    /// The seed the server's random generators start from (`--seed`), so a
    /// booted server is the same take every time; unset draws one from
    /// entropy, and the server reports it.
    pub seed: Option<u64>,
    /// Imposed output rate in Hz (`--sample-rate`); 0 follows the device.
    pub sample_rate: Option<u32>,
    /// Audio bus count (`--audio-buses`).
    pub audio_buses: Option<usize>,
    /// Control bus count (`--control-buses`).
    pub control_buses: Option<usize>,
    /// Audio-tap ring count (`--taps`); 0 disables the tap region.
    pub taps: Option<usize>,
    /// Per-tap ring capacity in samples (`--tap-frames`), a power of two.
    pub tap_frames: Option<usize>,
    /// Hardware output channels (`--outputs`); unset follows the device default.
    pub outputs: Option<usize>,
    /// Hardware input channels (`--inputs`); unset/0 opens no input device.
    pub inputs: Option<usize>,
    /// The audio host to use (`--host`): `jack`, `alsa`, `pipewire`,
    /// `coreaudio`, `wasapi` -- whatever this build has. Unset takes the
    /// platform default.
    pub host: Option<String>,
    /// The output device by name (`--device`); unset takes the default.
    pub device: Option<String>,
    /// The input device by name (`--input-device`); unset takes the default.
    pub input_device: Option<String>,
    /// What this server calls itself to the audio graph (`--client-name`), so
    /// its ports come back under the same name after a restart and a patchbay
    /// can reconnect them.
    pub client_name: Option<String>,
    /// Node slab capacity, root included (`--max-nodes`).
    pub max_nodes: Option<usize>,
    /// Buffer pool size (`--max-buffers`).
    pub max_buffers: Option<usize>,
    /// Per-group child capacity (`--max-graph-children`).
    pub max_graph_children: Option<usize>,
    /// Accepted inputs per UGen when compiling a def (`--max-ugen-inputs`).
    pub max_ugen_inputs: Option<usize>,
    /// Independent transports (`--transports`).
    pub transports: Option<usize>,
    /// Event buses (`--event-buses`).
    pub event_buses: Option<usize>,
    /// Whether to persist/reload defs; `false` is the `--no-persist` default.
    pub persist: Option<bool>,
    /// Data directory for the def store (`--data-dir`).
    pub data_dir: Option<String>,
    /// Shared-memory segment path (`--shm`).
    pub shm: Option<String>,
    /// TCP transport (`--tcp`/`--no-tcp`): on by default at the base `port`;
    /// `false` disables it, a number moves it.
    pub tcp: Option<PortSetting>,
    /// WebSocket transport (`--ws`): `true` for the base `port` + 10, or a
    /// number.
    pub ws: Option<PortSetting>,
    /// Largest OSC frame accepted/sent on the stream transports (TCP and
    /// WebSocket), in bytes (`--max-frame`). A DoS guard, not a protocol
    /// limit; UDP keeps the datagram cap regardless.
    pub max_frame: Option<usize>,
    /// Ceiling for concurrent stream clients, TCP + WebSocket combined
    /// (`--max-clients`). UDP is connectionless and unaffected.
    pub max_clients: Option<usize>,
    /// Bus indices one `/bus_stream` subscription may list
    /// (`--max-stream-buses`). A client's own ceiling is this clamped by what
    /// its carrier delivers in one packet, and `/server_query.reply` reports
    /// that number rather than this one.
    pub max_stream_buses: Option<usize>,
    /// The MIDI input ports (`--midi`): `true` for the default one, how many,
    /// or their names.
    pub midi: Option<MidiSetting>,
}

/// `[client]` -- connection defaults for the Python (and future) client.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ClientConfig {
    /// The server host the client talks to.
    pub host: Option<String>,
    /// The server's port (one number serves UDP and TCP alike).
    pub port: Option<u16>,
    /// Seconds added to each event's timetag (scheduling latency).
    pub latency: Option<f64>,
    /// The command carrier: `"tcp"` (the default), `"udp"` or `"ws"`. The
    /// boot-or-attach probe always rides UDP.
    pub transport: Option<String>,
    /// The clock timebase a real-time session anchors to: `"sample"` (the
    /// default -- the server's own sample clock, sample-accurate and drift-free)
    /// or `"monotonic"` (wall-clock OSC timetags). Read by the client only; a
    /// `"sample"` session falls back to wall-clock gracefully if no master
    /// answers. Both `Session.live()` (UDP tracker) and `Session.embed()`
    /// (direct in-process read) honour it; `render`/`nrt` stay on wall-clock
    /// (a score server has no live clock).
    pub clock: Option<String>,
}

/// `[gui]` -- defaults for the GUI host's CLI options.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct GuiConfig {
    /// UDP port for the host's script-facing server front (`--port`).
    pub host_port: Option<u16>,
    /// TCP leg of the script front (`--tcp`/`--no-tcp`): on by default at the
    /// host port; `false` disables it, a number moves it.
    pub tcp: Option<PortSetting>,
    /// WebSocket leg of the script front (`--ws`): `true` for `host_port` +
    /// [`WS_PORT_OFFSET`], or a number. The browser's carrier into a native
    /// host.
    pub ws: Option<PortSetting>,
    /// Largest OSC frame accepted on the stream legs (TCP and WebSocket), in
    /// bytes (`--max-frame`).
    pub max_frame: Option<usize>,
    /// `host:port` of the audio server to attach the client leg to (`--server`).
    pub server: Option<String>,
    /// Shared-memory segment to map for meters/scopes (`--shm`).
    pub shm: Option<String>,
    /// Data directory for the GuiDef store (`--data-dir`).
    pub data_dir: Option<String>,
    /// Show no window: draw each one offscreen, or with no adapter run the
    /// protocol alone (`--headless`).
    pub headless: Option<bool>,
    /// Path to the typeface the host draws text with (`--font`). Read only by a
    /// GUI host built with a rasterizer (the `font-atlas` feature); any other
    /// build draws with its embedded bitmap face and ignores this. With the
    /// feature and no path, the host looks for one of the system's own faces.
    pub font: Option<String>,
    /// Antialiasing of the host's windows (`--msaa`): the MSAA sample count of
    /// each window's render pass. `1` (the default) draws the flat picture;
    /// `4` is the usual smoothing. It costs one multisampled attachment per
    /// window and nothing per widget, and a count the GPU does not offer for
    /// the surface format falls back to `1` with a warning.
    pub msaa: Option<u32>,
    /// How much recorded audio a picture waits for before it re-reads its
    /// summary, in **seconds** (`--follow-block`, default 0 -- every frame).
    ///
    /// A take being recorded grows continuously and nothing announces it: the
    /// host reads the buffer's write frontier and re-summarizes what appeared.
    /// That costs the span it names rather than the take, so the default is to
    /// follow every frame; a larger block is cheaper and choppier, and neither
    /// the sound nor any playhead over it reads this.
    pub follow_block: Option<f64>,
    /// Whether what opens over a window comes in (`--no-motion` turns it
    /// off): a list, a tip, a hover card and a dialog fading in and growing
    /// over a tenth of a second rather than appearing at once. On by
    /// default; nothing is drawn for it once each stands.
    pub motion: Option<bool>,
    /// `[gui.theme]` -- color-role overrides for the host's look, each entry
    /// `role = "#rrggbb[aa]"`. A partial table: unlisted roles keep the
    /// default theme. The role names are the GUI host's `Theme` fields
    /// (`accent`, `text`, `field`, ...); unknown names are warned about and
    /// skipped by the host, never fatal. A sub-table is an application's --
    /// `[gui.theme.editor]` -- and holds in the windows that name that scope,
    /// as a sub-table of `[gui.keys]` does.
    pub theme: Option<BTreeMap<String, Scoped<String>>>,
    /// `[gui.metrics]` -- size-role overrides for the host's sizing, each entry
    /// `role = <number>` in device pixels (glyph scales for the text roles).
    /// A partial table, like `[gui.theme]`: unlisted roles keep their generated
    /// default, and the role names are the GUI host's `Metrics` fields (`pad`,
    /// `gap`, `control_h`, `text_scale`, ...). The reserved key
    /// `scale = <number>` is the density multiplier: it regenerates the whole
    /// table at that density before the explicit roles apply. Unknown names and
    /// unusable numbers are warned about and skipped by the host, never fatal.
    /// A sub-table is an application's, as in `[gui.theme]`.
    pub metrics: Option<BTreeMap<String, Scoped<Number>>>,
    /// `[gui.keys]` -- the GUI host's key bindings, each entry
    /// `verb = "chord"` or `verb = ["chord", ...]` (`"Ctrl+Shift+Z"`), and
    /// `[]` to unbind. A partial table, like `[gui.theme]`: unlisted verbs keep
    /// their default chords. A verb the host does not perform is the
    /// application's, reported to the window's owner when its chord is
    /// pressed; a chord that cannot be read is warned about and skipped by the
    /// host, never fatal. A sub-table is a **scope** -- `[gui.keys.note_entry]`
    /// -- whose bindings hold only in a window that names it.
    pub keys: Option<BTreeMap<String, Chords>>,
}

/// An entry of `[gui.theme]` or `[gui.metrics]`: a role's value, or, for a
/// sub-table, a scope's own entries -- and in `[gui.theme.dark]` and
/// `[gui.theme.light]`, what holds in that look alone, scopes among it.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Scoped<V> {
    One(V),
    Scope(BTreeMap<String, Scoped<V>>),
}

impl<V> Scoped<V> {
    /// The role's value; none for a scope, whose entries are its own.
    pub fn one(&self) -> Option<&V> {
        match self {
            Scoped::One(v) => Some(v),
            Scoped::Scope(_) => None,
        }
    }
}

/// The chords a `[gui.keys]` entry binds: one, or a list of them -- or, for
/// a sub-table, a scope's own entries.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Chords {
    One(String),
    Many(Vec<String>),
    Scope(BTreeMap<String, Chords>),
}

impl Chords {
    /// The chords as a list, whichever way the entry spelled them; none for
    /// a scope, whose entries are its own.
    pub fn as_strs(&self) -> Vec<&str> {
        match self {
            Chords::One(s) => vec![s.as_str()],
            Chords::Many(v) => v.iter().map(String::as_str).collect(),
            Chords::Scope(_) => Vec::new(),
        }
    }
}

/// `[standalone]` -- the self-contained app launch (GUI + embedded server).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct StandaloneConfig {
    /// The saved GuiDef name to open when `--standalone` is given no name.
    pub gui: Option<String>,
    /// Whether to run the GuiDef's `boot` messages and the `boot.json` preset.
    pub boot: Option<bool>,
    /// Data directory for the bundle (`--data-dir`).
    pub data_dir: Option<String>,
}

/// A transport toggle that may also carry a bind: `tcp = true` (default port
/// on the default interface), `tcp = false` (off), `tcp = 57110` (a port), or
/// `tcp = "0.0.0.0:57110"` (an address, a port, or both -- the spelling the
/// command-line flags take, see [`PortChoice::parse`]).
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum PortSetting {
    /// `true`/`false`: on at the program's default port, or off.
    Enabled(bool),
    /// A concrete port number (implies on).
    Port(u16),
    /// `[addr:]port` as a string (implies on): `"0.0.0.0:57110"`,
    /// `"0.0.0.0"` (the port still follows the base), `"[::1]:57110"`.
    Bind(String),
}

/// The interface a carrier binds when nothing names one: **loopback**.
///
/// Choosing a carrier is not consenting to the network. A `--tcp` or a `--ws`
/// asked for on behalf of a client on this machine used to open the port to
/// the LAN, so the widening is now something written down -- `--ws
/// 0.0.0.0:57120` -- rather than a side effect of picking a transport.
pub const DEFAULT_BIND: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// How far a WebSocket front sits from its program's base port when it is given
/// no number of its own. It shares the TCP namespace, so it cannot share the
/// TCP number: 57110 -> 57120 for the audio server, 57210 -> 57220 for the GUI
/// host.
pub const WS_PORT_OFFSET: u16 = 10;

/// What a transport was asked to do with its bind, before the base port is
/// known.
///
/// Both programs here bind several fronts around one **base** port -- UDP or the
/// script-facing front binds it, TCP follows it, WebSocket sits
/// [`WS_PORT_OFFSET`] above -- and both accept the same answers per transport:
/// follow the base, sit at a number, stay off, on whichever interface was named
/// or on [`DEFAULT_BIND`] when none was. The answer cannot be turned into an
/// address as it is read, because `--tcp` may come before the `--port` it
/// follows, so it is recorded here and resolved once the whole command line
/// (and the config beneath it) is in.
///
/// This is the shared half of what used to be two copies of the same rule, one
/// per binary, the second of which encoded "follow the base" as a port-zero
/// sentinel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortChoice {
    /// Bind the base port this transport is measured from, on this interface.
    Follow(Option<IpAddr>),
    /// Bind this number, wherever the base ended up, on this interface.
    At(Option<IpAddr>, u16),
    /// Do not bind at all.
    Off,
}

impl TryFrom<PortSetting> for PortChoice {
    type Error = String;

    fn try_from(setting: PortSetting) -> Result<Self, String> {
        Ok(match setting {
            PortSetting::Enabled(true) => PortChoice::Follow(None),
            PortSetting::Enabled(false) => PortChoice::Off,
            PortSetting::Port(port) => PortChoice::At(None, port),
            PortSetting::Bind(text) => PortChoice::parse(&text)?,
        })
    }
}

impl PortChoice {
    /// Reads the one spelling every carrier's flag and config value takes,
    /// `[addr:]port`: a bare port (`57110`), an address and a port
    /// (`0.0.0.0:57110`, `[::1]:57110`), or an address alone (`0.0.0.0`), which
    /// leaves the port following the base. Addresses are literals -- a hostname
    /// is not resolved here, since a name can answer with several.
    pub fn parse(token: &str) -> Result<Self, String> {
        if let Ok(port) = token.parse::<u16>() {
            return Ok(PortChoice::At(None, port));
        }
        if let Ok(addr) = token.parse::<SocketAddr>() {
            return Ok(PortChoice::At(Some(addr.ip()), addr.port()));
        }
        if let Ok(addr) = token.parse::<IpAddr>() {
            return Ok(PortChoice::Follow(Some(addr)));
        }
        Err(format!(
            "{token:?} is not [addr:]port (a port, an address, or both: 57110, \
             0.0.0.0:57110, 0.0.0.0, [::1]:57110)"
        ))
    }

    /// The address to bind, or `None` when this transport stays off. `base` is
    /// what [`PortChoice::Follow`] means for *this* transport -- the program's
    /// base port, already offset for a WebSocket front -- and an unnamed
    /// interface is [`DEFAULT_BIND`].
    pub fn resolve(self, base: u16) -> Option<SocketAddr> {
        match self {
            PortChoice::Follow(addr) => Some(SocketAddr::new(addr.unwrap_or(DEFAULT_BIND), base)),
            PortChoice::At(addr, port) => Some(SocketAddr::new(addr.unwrap_or(DEFAULT_BIND), port)),
            PortChoice::Off => None,
        }
    }

    /// The choice a transport ends up with, in the precedence every option
    /// here follows: a command-line flag wins, else the config file's setting,
    /// else `default` (what the program does when nobody says anything). The
    /// error is a config value that is not `[addr:]port`; the caller names the
    /// key it came from.
    pub fn pick(
        flag: Option<PortChoice>,
        setting: Option<PortSetting>,
        default: PortChoice,
    ) -> Result<Self, String> {
        match (flag, setting) {
            (Some(flag), _) => Ok(flag),
            (None, Some(setting)) => PortChoice::try_from(setting),
            (None, None) => Ok(default),
        }
    }
}

/// A configured number that may be written as an integer or a float -- TOML
/// keeps the two apart, while a size role reads either (`pad = 6` and
/// `pad = 6.0` mean the same thing).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Number {
    /// An integer literal (`pad = 6`).
    Int(i64),
    /// A float literal (`scale = 1.25`).
    Float(f64),
}

impl Number {
    /// The value as an `f64`.
    pub fn as_f64(self) -> f64 {
        match self {
            Number::Int(n) => n as f64,
            Number::Float(v) => v,
        }
    }
}

/// Merges two partial role tables per key: the higher layer's entries win, its
/// unlisted keys fall through to the lower one, and so in each scope's table.
fn merge_table<V: Layered>(
    lower: Option<BTreeMap<String, V>>,
    higher: Option<BTreeMap<String, V>>,
) -> Option<BTreeMap<String, V>> {
    match (lower, higher) {
        (Some(mut lower), Some(higher)) => {
            for (name, over) in higher {
                let entry = match lower.remove(&name) {
                    Some(under) => under.under(over),
                    None => over,
                };
                lower.insert(name, entry);
            }
            Some(lower)
        }
        (lower, higher) => higher.or(lower),
    }
}

/// An entry of a table two layers may both write.
trait Layered: Sized {
    /// This entry with the higher layer's over it.
    fn under(self, higher: Self) -> Self;
}

impl<V> Layered for Scoped<V> {
    fn under(self, higher: Self) -> Self {
        match (self, higher) {
            (Scoped::Scope(lower), Scoped::Scope(higher)) => {
                Scoped::Scope(merge_table(Some(lower), Some(higher)).unwrap_or_default())
            }
            (_, higher) => higher,
        }
    }
}

impl Layered for Chords {
    fn under(self, higher: Self) -> Self {
        match (self, higher) {
            (Chords::Scope(mut lower), Chords::Scope(higher)) => {
                lower.extend(higher);
                Chords::Scope(lower)
            }
            (_, higher) => higher,
        }
    }
}

/// **The most MIDI input ports a server has**: each is a group of 16 channels
/// of the 256 a binding names.
pub const MIDI_PORTS: usize = 16;

/// **The MIDI input ports a server boots with**: `midi = true` (one, of the
/// default name), `midi = false` (none), `midi = 2` (as many, numbered after
/// the default name from the second on), `midi = "name"` or `midi = ["a", "b"]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum MidiSetting {
    /// `true`/`false`: one with the program's default name, or none.
    Enabled(bool),
    /// How many.
    Count(usize),
    /// One, of this name.
    Name(String),
    /// These, in order.
    Names(Vec<String>),
}

impl MidiSetting {
    /// **What a command line's `--midi`s say**, each a name, a number of
    /// ports, or nothing for the default one; none of them says nothing.
    ///
    /// # Errors
    /// A number beside a name.
    pub fn of_flags(flags: &[String]) -> Result<Option<MidiSetting>, String> {
        let count = |flag: &String| flag.parse::<usize>().ok();
        match flags {
            [] => Ok(None),
            [one] if one.is_empty() => Ok(Some(MidiSetting::Enabled(true))),
            [one] => Ok(Some(match count(one) {
                Some(count) => MidiSetting::Count(count),
                None => MidiSetting::Name(one.clone()),
            })),
            many if many.iter().any(|flag| count(flag).is_some()) => {
                Err("--midi takes a number of ports or their names, not both".into())
            }
            many => Ok(Some(MidiSetting::Names(many.to_vec()))),
        }
    }

    /// The names of the ports to open, in order. `default_name` is the
    /// program's own, which an empty name stands for.
    ///
    /// # Errors
    /// More ports than there are channels for, or two of one name.
    pub fn resolve(&self, default_name: &str) -> Result<Vec<String>, String> {
        let names: Vec<String> = match self {
            MidiSetting::Enabled(true) => vec![default_name.to_string()],
            MidiSetting::Enabled(false) => Vec::new(),
            MidiSetting::Count(count) => (1..=(*count).min(MIDI_PORTS + 1))
                .map(|n| match n {
                    1 => default_name.to_string(),
                    n => format!("{default_name} {n}"),
                })
                .collect(),
            MidiSetting::Name(name) => vec![name.clone()],
            MidiSetting::Names(names) => names.clone(),
        };
        let named = |name: String| match name.is_empty() {
            true => default_name.to_string(),
            false => name,
        };
        let names: Vec<String> = names.into_iter().map(named).collect();
        if names.len() > MIDI_PORTS {
            return Err(format!("a server has at most {MIDI_PORTS} MIDI ports"));
        }
        for (i, name) in names.iter().enumerate() {
            if names[..i].contains(name) {
                return Err(format!("two MIDI ports called \"{name}\""));
            }
        }
        Ok(names)
    }
}

/// Picks `b` over `a` whenever `b` is set -- the per-field merge rule.
fn pick<T>(a: Option<T>, b: Option<T>) -> Option<T> {
    b.or(a)
}

impl Config {
    /// Merges `higher` over `self`, field by field: a value set in `higher`
    /// wins, otherwise `self`'s is kept. Used to layer the project file over the
    /// user file.
    #[must_use]
    pub fn merge(self, higher: Config) -> Config {
        Config {
            server: self.server.merge(higher.server),
            client: self.client.merge(higher.client),
            gui: self.gui.merge(higher.gui),
            standalone: self.standalone.merge(higher.standalone),
        }
    }
}

impl ServerConfig {
    fn merge(self, h: ServerConfig) -> ServerConfig {
        ServerConfig {
            port: pick(self.port, h.port),
            workers: pick(self.workers, h.workers),
            seed: pick(self.seed, h.seed),
            sample_rate: pick(self.sample_rate, h.sample_rate),
            audio_buses: pick(self.audio_buses, h.audio_buses),
            control_buses: pick(self.control_buses, h.control_buses),
            taps: pick(self.taps, h.taps),
            tap_frames: pick(self.tap_frames, h.tap_frames),
            outputs: pick(self.outputs, h.outputs),
            inputs: pick(self.inputs, h.inputs),
            host: pick(self.host, h.host),
            device: pick(self.device, h.device),
            input_device: pick(self.input_device, h.input_device),
            client_name: pick(self.client_name, h.client_name),
            max_nodes: pick(self.max_nodes, h.max_nodes),
            max_buffers: pick(self.max_buffers, h.max_buffers),
            max_graph_children: pick(self.max_graph_children, h.max_graph_children),
            max_ugen_inputs: pick(self.max_ugen_inputs, h.max_ugen_inputs),
            transports: pick(self.transports, h.transports),
            event_buses: pick(self.event_buses, h.event_buses),
            persist: pick(self.persist, h.persist),
            data_dir: pick(self.data_dir, h.data_dir),
            shm: pick(self.shm, h.shm),
            tcp: pick(self.tcp, h.tcp),
            ws: pick(self.ws, h.ws),
            max_frame: pick(self.max_frame, h.max_frame),
            max_clients: pick(self.max_clients, h.max_clients),
            max_stream_buses: pick(self.max_stream_buses, h.max_stream_buses),
            midi: pick(self.midi, h.midi),
        }
    }
}

impl ClientConfig {
    fn merge(self, h: ClientConfig) -> ClientConfig {
        ClientConfig {
            host: pick(self.host, h.host),
            port: pick(self.port, h.port),
            latency: pick(self.latency, h.latency),
            transport: pick(self.transport, h.transport),
            clock: pick(self.clock, h.clock),
        }
    }
}

impl GuiConfig {
    fn merge(self, h: GuiConfig) -> GuiConfig {
        GuiConfig {
            host_port: pick(self.host_port, h.host_port),
            tcp: pick(self.tcp, h.tcp),
            ws: pick(self.ws, h.ws),
            max_frame: pick(self.max_frame, h.max_frame),
            server: pick(self.server, h.server),
            shm: pick(self.shm, h.shm),
            data_dir: pick(self.data_dir, h.data_dir),
            headless: pick(self.headless, h.headless),
            font: pick(self.font, h.font),
            msaa: pick(self.msaa, h.msaa),
            follow_block: pick(self.follow_block, h.follow_block),
            motion: pick(self.motion, h.motion),
            // The theme and metrics tables merge per key (the overlay
            // semantics): the higher layer's roles win, its unlisted roles fall
            // through.
            theme: merge_table(self.theme, h.theme),
            metrics: merge_table(self.metrics, h.metrics),
            keys: merge_table(self.keys, h.keys),
        }
    }
}

impl StandaloneConfig {
    fn merge(self, h: StandaloneConfig) -> StandaloneConfig {
        StandaloneConfig {
            gui: pick(self.gui, h.gui),
            boot: pick(self.boot, h.boot),
            data_dir: pick(self.data_dir, h.data_dir),
        }
    }
}

/// The file of the project layer, searched for walking up.
pub const FILE: &str = "clausters.toml";

// ---- Native file resolution and loading (a browser host never reads files) ----

#[cfg(not(target_arch = "wasm32"))]
mod load {
    use super::Config;
    use std::path::{Path, PathBuf};

    /// Env var pointing at the user config file directly (highest priority for
    /// the user layer).
    const CONFIG_ENV: &str = "CLAUSTERS_CONFIG";

    /// The user config path: `$CLAUSTERS_CONFIG`, then `clausters/config.toml`
    /// in the platform's configuration folder (`crate::platform::folders::config`).
    /// `None` if the platform names none.
    pub fn user_config_path() -> Option<PathBuf> {
        if let Ok(p) = std::env::var(CONFIG_ENV)
            && !p.is_empty()
        {
            return Some(PathBuf::from(p));
        }
        crate::platform::folders::config().map(|dir| dir.join("clausters/config.toml"))
    }

    /// The nearest `clausters.toml` at or above `start`, or `None` if none.
    pub fn find_project_config(start: &Path) -> Option<PathBuf> {
        crate::formats::project::nearest(start, super::FILE)
    }

    /// `config` with the relative paths it names read from the folder of the
    /// file at `path` it was read from.
    fn placed(mut config: Config, path: &Path) -> Config {
        let folder = path.parent().unwrap_or(Path::new(""));
        for named in [
            &mut config.server.data_dir,
            &mut config.gui.data_dir,
            &mut config.gui.font,
            &mut config.standalone.data_dir,
        ] {
            if let Some(path) = named.as_mut().filter(|path| !path.is_empty()) {
                // an absolute path joined is itself
                *path = crate::formats::project::absolute(&folder.join(&*path))
                    .to_string_lossy()
                    .into_owned();
            }
        }
        config
    }

    /// Parses one TOML config file. An absent file yields `None`; a malformed
    /// one yields `None` and a warning on stderr (so the user notices the typo
    /// rather than silently getting defaults).
    pub fn read_config_file(path: &Path) -> Option<Config> {
        let text = std::fs::read_to_string(path).ok()?;
        match toml::from_str::<Config>(&text) {
            Ok(cfg) => Some(placed(cfg, path)),
            Err(e) => {
                eprintln!(
                    "clausters: ignoring malformed config {}: {e}",
                    path.display()
                );
                None
            }
        }
    }

    impl Config {
        /// Loads and merges the user and project config layers (project over
        /// user), the project file found by walking up from `start`, where the
        /// program is ([`crate::formats::project::Place`]). `None` skips the
        /// project layer. Missing or malformed files fall back to defaults.
        pub fn load_from(start: Option<&Path>) -> Config {
            let user = user_config_path()
                .and_then(|p| read_config_file(&p))
                .unwrap_or_default();
            let project = start
                .and_then(find_project_config)
                .and_then(|p| read_config_file(&p))
                .unwrap_or_default();
            user.merge(project)
        }

        /// Loads a single config file, used by a `--config <path>` override. The
        /// error is the file/parse failure verbatim.
        pub fn from_path(path: &Path) -> Result<Config, String> {
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("cannot read config {}: {e}", path.display()))?;
            toml::from_str(&text)
                .map(|config| placed(config, path))
                .map_err(|e| format!("invalid config {}: {e}", path.display()))
        }
    }

    /// Reads a theme's file (`--theme <path>`, [`crate::formats::theme`]).
    /// The error is the file/parse failure verbatim.
    pub fn read_theme_file(path: &Path) -> Result<crate::formats::theme::Theme, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read theme {}: {e}", path.display()))?;
        crate::formats::theme::Theme::parse(&text)
            .map_err(|e| format!("invalid theme {}: {e}", path.display()))
    }

    /// Reads a free-standing key file (`--keys <path>`): a flat TOML table of
    /// `verb = "chord"` or `verb = ["chord", ...]` entries, the same shape as
    /// `[gui.keys]`. The error is the file/parse failure verbatim.
    pub fn read_keys_file(path: &Path) -> Result<super::BTreeMap<String, super::Chords>, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read keys {}: {e}", path.display()))?;
        toml::from_str(&text).map_err(|e| format!("invalid keys {}: {e}", path.display()))
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use load::{
    find_project_config, read_config_file, read_keys_file, read_theme_file, user_config_path,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transport_follows_the_base_port_it_is_measured_from() {
        // The rule both binaries bind by: follow the base, sit at a number, or
        // stay off -- and the WebSocket front's base is the program's, offset.
        // An unnamed interface is loopback, in all three.
        let base = 57130;
        let local = |port| Some(SocketAddr::new(DEFAULT_BIND, port));
        assert_eq!(PortChoice::Follow(None).resolve(base), local(57130));
        assert_eq!(PortChoice::At(None, 57145).resolve(base), local(57145));
        assert_eq!(PortChoice::Off.resolve(base), None);
        assert_eq!(
            PortChoice::Follow(None).resolve(base + WS_PORT_OFFSET),
            local(57140)
        );
    }

    #[test]
    fn a_carrier_binds_loopback_until_an_address_says_otherwise() {
        // The one spelling every flag and every config value takes. A port
        // alone stays on loopback -- asking for a transport is not asking for
        // the network -- and the widening is the address written down.
        let base = 57110;
        let at = |text: &str| PortChoice::parse(text).unwrap().resolve(base).unwrap();
        assert_eq!(at("57120"), "127.0.0.1:57120".parse().unwrap());
        assert_eq!(at("0.0.0.0:57120"), "0.0.0.0:57120".parse().unwrap());
        // An address alone leaves the port where the base put it.
        assert_eq!(at("0.0.0.0"), "0.0.0.0:57110".parse().unwrap());
        assert_eq!(at("[::1]:57120"), "[::1]:57120".parse().unwrap());
        assert_eq!(at("::"), "[::]:57110".parse().unwrap());
        // A hostname is not an address here: a name can answer with several.
        assert!(PortChoice::parse("localhost:57120").is_err());
        assert!(PortChoice::parse("").is_err());
    }

    #[test]
    fn a_flag_wins_over_the_config_and_the_config_over_the_default() {
        // The precedence every option here follows, in the one place that now
        // states it for a port.
        let off = || Some(PortSetting::Enabled(false));
        let pick = |flag, setting| PortChoice::pick(flag, setting, PortChoice::Follow(None));
        assert_eq!(
            pick(Some(PortChoice::At(None, 9)), off()),
            Ok(PortChoice::At(None, 9))
        );
        assert_eq!(pick(None, off()), Ok(PortChoice::Off));
        assert_eq!(pick(None, None), Ok(PortChoice::Follow(None)));
        // A configured number, a configured `true` and a configured bind are
        // the three shapes the file can take.
        assert_eq!(
            PortChoice::pick(None, Some(PortSetting::Port(57145)), PortChoice::Off),
            Ok(PortChoice::At(None, 57145))
        );
        assert_eq!(
            PortChoice::pick(None, Some(PortSetting::Enabled(true)), PortChoice::Off),
            Ok(PortChoice::Follow(None))
        );
        assert_eq!(
            pick(None, Some(PortSetting::Bind("0.0.0.0:57145".into()))),
            Ok(PortChoice::At(Some("0.0.0.0".parse().unwrap()), 57145))
        );
        // A config value that is not [addr:]port is reported, not ignored.
        assert!(pick(None, Some(PortSetting::Bind("nowhere".into()))).is_err());
    }

    #[test]
    fn gui_keys_table_takes_a_chord_or_a_list_and_merges_per_verb() {
        let user: Config = toml::from_str(
            r#"
            [gui.keys]
            split = "S"
            redo = ["Ctrl+Y", "Ctrl+Shift+Z"]
            [gui.keys.note_entry]
            pitch_c = "K"
            "#,
        )
        .unwrap();
        let project: Config = toml::from_str(
            r#"
            [gui.keys]
            split = "E"
            export = []
            "#,
        )
        .unwrap();
        let merged = user.merge(project).gui.keys.unwrap();
        assert_eq!(merged["split"].as_strs(), ["E"], "higher wins");
        assert_eq!(merged["redo"].as_strs(), ["Ctrl+Y", "Ctrl+Shift+Z"]);
        assert!(
            merged["export"].as_strs().is_empty(),
            "an unbinding is kept"
        );
        // a sub-table is a scope's entries
        let Chords::Scope(scope) = &merged["note_entry"] else {
            panic!("a scope: {:?}", merged["note_entry"]);
        };
        assert_eq!(scope["pitch_c"].as_strs(), ["K"]);
    }

    /// An application's table merges role by role, as the host's own does: a
    /// project that sets one color of an editor keeps the user's others.
    #[test]
    fn an_application_s_table_merges_per_role() {
        let user: Config = toml::from_str(
            r##"
            [gui.theme]
            accent = "#ff0000"
            [gui.theme.editor]
            look = "dark"
            accent = "#00ff00"
            [gui.metrics.audio]
            scale = 1.25
            [gui.keys.audio]
            view_wave = "1"
            "##,
        )
        .unwrap();
        let project: Config = toml::from_str(
            r##"
            [gui.theme.editor]
            accent = "#0000ff"
            [gui.metrics.audio]
            pad = 4
            [gui.keys.audio]
            view_both = "3"
            "##,
        )
        .unwrap();
        let gui = user.merge(project).gui;
        let theme = serde_json::to_value(gui.theme).unwrap();
        assert_eq!(
            theme,
            serde_json::json!({"accent": "#ff0000",
                "editor": {"look": "dark", "accent": "#0000ff"}})
        );
        let metrics = serde_json::to_value(gui.metrics).unwrap();
        assert_eq!(
            metrics,
            serde_json::json!({"audio": {"scale": 1.25, "pad": 4}})
        );
        let Chords::Scope(keys) = &gui.keys.unwrap()["audio"] else {
            panic!("a scope");
        };
        assert_eq!(keys.len(), 2);
    }

    #[test]
    fn gui_theme_table_parses_and_merges_per_key() {
        let user: Config = toml::from_str(
            r##"
            [gui.theme]
            accent = "#ff0000"
            text = "#eeeeee"
            "##,
        )
        .unwrap();
        let project: Config = toml::from_str(
            r##"
            [gui.theme]
            accent = "#00ff00"
            field = "#101010"
            "##,
        )
        .unwrap();
        let merged = user.merge(project).gui.theme.unwrap();
        assert_eq!(merged["accent"].one().unwrap(), "#00ff00", "higher wins");
        assert_eq!(
            merged["text"].one().unwrap(),
            "#eeeeee",
            "lower falls through"
        );
        assert_eq!(merged["field"].one().unwrap(), "#101010");
    }

    #[test]
    fn gui_metrics_table_takes_ints_and_floats_and_merges_per_key() {
        let user: Config = toml::from_str(
            r#"
            [gui.metrics]
            pad = 6
            gap = 8
            "#,
        )
        .unwrap();
        let project: Config = toml::from_str(
            r#"
            [gui.metrics]
            scale = 1.25
            pad = 5.5
            "#,
        )
        .unwrap();
        let merged = user.merge(project).gui.metrics.unwrap();
        assert_eq!(merged["pad"].one().unwrap().as_f64(), 5.5, "higher wins");
        assert_eq!(
            merged["gap"].one().unwrap().as_f64(),
            8.0,
            "an integer entry reads as a number, and falls through"
        );
        assert_eq!(merged["scale"].one().unwrap().as_f64(), 1.25);
    }

    #[test]
    fn parses_a_full_config() {
        let cfg: Config = toml::from_str(
            r#"
            [server]
            sample_rate = 44100
            audio_buses = 64
            outputs = 1
            inputs = 2
            max_nodes = 2048
            max_ugen_inputs = 16
            persist = false
            tcp = true
            ws = 9000
            midi = "synth"

            [client]
            host = "192.168.1.2"
            port = 57111

            [standalone]
            gui = "drone"
            boot = true
            "#,
        )
        .unwrap();
        assert_eq!(cfg.server.sample_rate, Some(44100));
        assert_eq!(cfg.server.audio_buses, Some(64));
        assert_eq!(cfg.server.outputs, Some(1));
        assert_eq!(cfg.server.inputs, Some(2));
        assert_eq!(cfg.server.max_nodes, Some(2048));
        assert_eq!(cfg.server.max_ugen_inputs, Some(16));
        assert_eq!(cfg.server.persist, Some(false));
        let bind = |setting: PortSetting, base| {
            PortChoice::try_from(setting)
                .unwrap()
                .resolve(base)
                .unwrap()
        };
        assert_eq!(
            bind(cfg.server.tcp.unwrap(), 57110),
            "127.0.0.1:57110".parse().unwrap()
        );
        assert_eq!(
            bind(cfg.server.ws.unwrap(), 57120),
            "127.0.0.1:9000".parse().unwrap()
        );
        assert_eq!(
            cfg.server.midi.unwrap().resolve("clausters").unwrap(),
            ["synth"]
        );
        assert_eq!(cfg.client.host.as_deref(), Some("192.168.1.2"));
        assert_eq!(cfg.client.port, Some(57111));
        assert_eq!(cfg.standalone.gui.as_deref(), Some("drone"));
    }

    #[test]
    fn project_overrides_user_field_by_field() {
        let user: Config = toml::from_str(
            r#"
            [server]
            sample_rate = 48000
            audio_buses = 128
            "#,
        )
        .unwrap();
        let project: Config = toml::from_str(
            r#"
            [server]
            sample_rate = 96000
            "#,
        )
        .unwrap();
        let merged = user.merge(project);
        // The project's value wins where set; the user's is kept where absent.
        assert_eq!(merged.server.sample_rate, Some(96000));
        assert_eq!(merged.server.audio_buses, Some(128));
    }

    #[test]
    fn port_and_midi_toggles_resolve() {
        let read = |text: &str| {
            let table: Config = toml::from_str(&format!("[server]\nmidi = {text}")).unwrap();
            table.server.midi.unwrap().resolve("clausters")
        };
        assert_eq!(read("false").unwrap(), Vec::<String>::new());
        assert_eq!(read("true").unwrap(), ["clausters"]);
        assert_eq!(read("2").unwrap(), ["clausters", "clausters 2"]);
        assert_eq!(read("\"x\"").unwrap(), ["x"]);
        assert_eq!(read("[\"keys\", \"pads\"]").unwrap(), ["keys", "pads"]);
        assert!(read("[\"keys\", \"keys\"]").is_err());
        assert!(read("17").is_err());
        let flags = |flags: &[&str]| {
            let flags: Vec<String> = flags.iter().map(|flag| (*flag).to_string()).collect();
            MidiSetting::of_flags(&flags)
        };
        assert!(flags(&[]).unwrap().is_none());
        let named = |given: &[&str]| flags(given).unwrap().unwrap().resolve("clausters");
        assert_eq!(named(&[""]).unwrap(), ["clausters"]);
        assert_eq!(named(&["3"]).unwrap().len(), 3);
        assert_eq!(named(&["", "pads"]).unwrap(), ["clausters", "pads"]);
        assert!(flags(&["2", "pads"]).is_err());
    }

    #[test]
    fn an_empty_config_is_all_none() {
        let cfg = Config::default();
        assert!(cfg.server.sample_rate.is_none());
        assert!(cfg.client.host.is_none());
        assert!(cfg.standalone.gui.is_none());
    }

    /// A relative path a file names is read from the file's folder, wherever
    /// under it the program starts; an absolute one is itself.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn a_relative_path_is_read_from_the_folder_of_its_file() {
        let dir = std::env::temp_dir().join(format!("clausters-placed-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("under")).unwrap();
        std::fs::write(
            dir.join("clausters.toml"),
            "[server]\ndata_dir = \"store\"\n[gui]\nfont = \"../face.ttf\"\ndata_dir = \"/own\"\n",
        )
        .unwrap();
        let config = Config::load_from(Some(&dir.join("under")));
        let at = |path: &str| Some(dir.join(path).to_string_lossy().into_owned());
        assert_eq!(config.server.data_dir, at("store"));
        let face = dir.parent().unwrap().join("face.ttf");
        assert_eq!(config.gui.font.as_deref(), face.to_str());
        assert!(config.gui.data_dir.unwrap().ends_with("own"));
        let alone = Config::from_path(&dir.join("clausters.toml")).unwrap();
        assert_eq!(alone.server.data_dir, at("store"));
        std::fs::remove_dir_all(dir).ok();
    }
}
