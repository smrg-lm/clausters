//! The `clausters-gui` host binary.
//!
//! Starts the GUI host's server front (UDP + TCP, one port) and, optionally,
//! its client leg to the audio server, then runs the `/gui_*` protocol. By default it opens windows
//! (winit + wgpu): a `window`-rooted GuiDef instantiates an OS window hosting the
//! renderers. With `--headless` it shows none: each window is drawn offscreen,
//! to be captured and played to, on any adapter a software one included --
//! and with none at all it runs the protocol alone, for tests, automation and
//! machines with no GPU. Drive it from a language client
//! over OSC -- see `clients/python/examples/panels/controls.py` (its windows)
//! and `hosts.py` (the host itself).

use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use clausters_core::formats::config::{Config, cli};
use clausters_core::formats::project::{Data, Place, Project};
use clausters_core::formats::theme::Theme;
use clausters_core::wire::ids::IdShare;
use clausters_gui::host::keymap::Keymap;
#[cfg(feature = "standalone")]
use clausters_gui::host::native::store::GuiStore;
use clausters_gui::host::native::transport::{self, DEFAULT_PORT};
use clausters_gui::host::recent::DiskKeep;
use clausters_gui::host::style::Layer;
use clausters_gui::host::{BusSource, Host, ServerLeg, gui};

// Feeding a window a GuiDef this binary built: the standalone boot does it.
#[cfg(feature = "standalone")]
use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};
#[cfg(feature = "standalone")]
use clausters_gui::host::ClientId;

// The standalone boot links the server crate directly (the `standalone`
// feature); these are only needed on that path.
#[cfg(feature = "standalone")]
use clausters_core::wire::osc::encode;
use clausters_gui::host::HeadClock;
#[cfg(feature = "standalone")]
use clausters_gui::host::ServerLink;
#[cfg(feature = "standalone")]
use clausters_gui::host::bundle;
#[cfg(feature = "standalone")]
use clausters_gui::host::native::embed::EmbedServer;
const USAGE: &str = "\
usage:
  clausters-gui [--port <n>] [--server <host:port>] [--shm <path>] [--headless]
                [--headless-scale <n>]
                [--udp [addr:]port] [--tcp [[addr:]port] | --no-tcp]
                [--ws [[addr:]port]] [--max-frame <bytes>]
                [--project <dir> | --no-project] [--data-dir <dir>]
                [--standalone [name]] [--config <path>]
                [--multitrack [file] [--save-to <file>]]
                [--score [file] [--save-to <file>]] [--audio [file]]
                [--roll [file] [--save-to <file>]]
                [--theme <path>] [--keys <path>] [--font <path>] [--msaa <n>]
                [--dock]
                [--follow-block <seconds>] [--id-share <i/of>] [--workers <n>]
      --port <n>            port for the GUI host's server front
                            (script -> host, UDP and TCP); default 57210
      --udp [addr:]port     move the UDP leg alone, off the host port. UDP is
                            always on: it is the door a script finds this host on
      --tcp [[addr:]port]   length-prefixed OSC over TCP -- on by default at the
                            host port; the flag only moves it
      --no-tcp              disable the TCP leg (UDP-only front)
      --ws [[addr:]port]    also accept /gui_* over WebSocket, reachable from a
                            browser (default the host port + 10, so 57220;
                            ws://host:port/) -- the same flag the audio server
                            takes
                            Every leg above binds **loopback** unless its flag
                            names an interface: `--ws 0.0.0.0:57220` opens it to
                            the network. Choosing a carrier is not consenting to
                            the network, so the widening is written down
      --max-frame <bytes>   largest OSC frame on the stream legs, TCP and
                            WebSocket alike (default 16 MiB). A DoS ceiling,
                            not a protocol limit; UDP keeps the ~64 KB
                            datagram cap
      --server <host:port>  also attach the client leg to a running audio
                            server (host -> audio server); default off.
                            Needed for waveform widgets that reference a
                            server buffer number, and for bound widgets
                            (/gui_bind) to forward their value to the server.
      --shm <path>          the shared-memory segment: zero-message
                            meters/scopes, and the **samples** -- a take is
                            drawn by mapping it and edited by storing into it,
                            with nothing sent either way. Point it at the audio
                            server's own --shm path. Unix only
      --id-share <i/of>     the share of the audio server's node ids, buses
                            and buffers this host allocates from: share i of
                            of. A script that launches a host keeps 0/2 and
                            passes 1/2; default the whole space
      --clock <which>       which counter every playhead is drawn from:
                            `device` (default) is the engine's sample clock,
                            what a host watching a live server wants;
                            `transport` is the transport's position, which
                            holds while stopped, jumps on a locate and wraps in
                            a loop -- what an editor wants. An application's
                            window draws its own transport's. The wire
                            spelling is /gui_headClock.
      --project <dir>       the project this host is in: a folder that holds a
                            clausters-project.json. Defaults to
                            $CLAUSTERS_PROJECT, then to the nearest one walking
                            up from the file the host opens, or from the
                            working directory when it opens none
      --no-project          start in no project, whatever folder it is run in
      --data-dir <dir>      data directory for the GuiDef store (named GuiDefs
                            persist there; /gui_load reads from it). Defaults to
                            the same place the server uses ($CLAUSTERS_DATA_DIR,
                            $XDG_DATA_HOME/clausters, ~/.local/share/clausters).
      --multitrack [file]   open the multitrack editor, over a multitrack's file or
                            a new one, with **this host as its owner**: its
                            takes are read from disk (their peaks kept in the
                            multitrack's peaks/ folder), edited, undone and played
                            here, on an engine this host opens on the machine's
                            output. The file is saved to --save-to, and is
                            read-only without it; a multitrack made or opened in
                            the window saves where its own file is
      --score [file]        open a score (MEI, MusicXML, ABC -- what the engraver
                            reads), or none, whose File menu makes or opens one,
                            in the score editor, with this host as its
                            owner: edited, played and saved here, on an engine
                            this host opens on the machine's output, and Ctrl+S
                            writes it as MEI to --save-to, asking where without
                            it. Built with the `score` feature, which links the
                            engraver (libverovio)
      --audio [file]        open the audio editor, over a sound file (a WAV,
                            W64 or RF64) or over none, with this host as its
                            owner: edited, played and saved here, on an engine
                            this host opens on the machine's output
      --roll [file]         open the notes editor, over the sequence a file
                            holds -- a MIDI file (Standard MIDI File or MIDI
                            2.0 Clip File), or a score the engraver reads (MEI,
                            MusicXML, ABC; built with the `score` feature) --
                            or over an empty one, with this host as its owner:
                            edited, played and saved here, on an engine this
                            host opens on the machine's output. A MIDI file
                            is edited and saved as MIDI, and anything else as
                            a sequence, in a file of its own (.clseq); Ctrl+S
                            writes it to --save-to, asking where without it
      --save-to <file>      where Ctrl+S writes the multitrack, the score or the
                            roll's sequence, and the close form's Save. The
                            file you opened is never written over unasked: a
                            multitrack without it is read-only, and a score or a
                            roll asks where
      --standalone [name]   boot the saved GuiDef <name> against an embedded
                            audio server (no separate server or language client):
                            the embedded server loads the data directory's
                            SynthDefs/FaustDefs/GraphDefs and boot.json, the
                            GuiDef's `boot` messages run, and its window opens.
                            A self-contained app. With no name, [standalone].gui
                            from the config is used.
      --config <path>       read configuration from this TOML file instead of
                            the user+project chain (see below).
      --theme <path>        start in the theme of this TOML file: the look it
                            is built on, its [theme] colors and [metrics]
                            sizes, an application's in a sub-table
                            ([theme.editor]), and what differs by look in
                            [dark] and [light]; or a flat table of role =
                            \"#rrggbb[aa]\". A partial one is fine --
                            unlisted roles keep the look's -- and [gui.theme]
                            in the config goes over it.
      --keys <path>         read the host's key bindings from this TOML file: a
                            flat table of verb = \"chord\" (or a list of
                            chords, [] to unbind) entries, laid over [gui.keys]
                            from the config. Ctrl is Command on a Mac.
                            A verb the host does not perform
                            is the application's: its chord reports it to the
                            window's owner.
      --font <path>         draw text with this typeface (TrueType/OpenType)
                            instead of the one the host carries. A host built
                            without `font-atlas` has no rasterizer: it warns
                            and draws with its bitmap face.
      --follow-block <s>    how much recorded audio a picture waits for
                            before it re-reads its summary, in seconds
                            (default 0, every frame). A take being recorded
                            grows with nothing announcing it, so the host
                            follows the buffer's write frontier and redraws
                            what appeared; larger is cheaper and choppier, and
                            neither the sound nor a playhead over it is
                            affected.
      --workers <n>         DSP threads the applications' engine runs its
                            parallel groups on (a multitrack's tracks), 0 for
                            none; by default half the machine's threads, at
                            most four. They are woken only while a callback's
                            load asks for them.
      --msaa <n>            antialias every window with n-sample multisampling
                            (4 is the default and the usual smoothing; 1 = off).
                            One multisampled attachment per window and nothing
                            per widget; a count this GPU does not offer for the
                            surface format falls back to 1 with a warning.
      --no-motion           draw what opens over a window (a list, a tip, a
                            hover card, a dialog) at once, instead of fading
                            it in and growing it over a tenth of a second
      --dock                open every window as a pane of one window, side
                            by side, instead of a window each; each keeps
                            its def, its replies and its picture
      --headless            show no window: draw each one offscreen, to be
                            captured and played to (/gui_capture, /gui_pointer,
                            /gui_keypress, /gui_text), on any adapter, a
                            software one included; with none,
                            run the protocol alone. The default opens windows
                            (winit + wgpu)
      --headless-scale <n>  the device pixels to a logical one of a headless
                            host's windows (default 1): what a display scaled
                            to 133 or 200 % draws, with no such display
  -v, -vv, -vvv             log verbosity: warn (default) -> info -> debug ->
                            trace; -q for errors only. RUST_LOG overrides it.

The options above default to the config file: the `[gui]` and `[standalone]`
sections of $CLAUSTERS_CONFIG / $XDG_CONFIG_HOME/clausters/config.toml, overridden
by a project clausters.toml; a command-line flag wins over both.

The host speaks the /gui_* widget protocol as JSON-in-OSC, the same encoding the
audio server uses. A window-rooted /gui_def opens an actual window; /gui_set,
/gui_free and /gui_query (replying /gui_info) drive and read the tree.";

/// **The host's look**, as the config file and the command line resolved it:
/// the color roles, the size roles and the antialiasing every window is drawn
/// with. The three travel together because they are resolved together and
/// applied together, on both launch paths.
struct Look {
    /// The `--theme` file and the theme it holds.
    theme_file: Option<(String, Theme)>,
    /// `[gui.theme]` and `[gui.metrics]`, as the wire's own tables.
    theme: Table,
    metrics: Table,
    /// The key table. Not a look either, and here for `follow_block`'s reason.
    keys: Keymap,
    msaa: u32,
    /// The scale a headless host draws its windows at.
    headless_scale: f32,
    /// Whether the windows open as panes of one dock (`--dock`).
    dock: bool,
    /// Seconds of recorded audio a picture waits for before re-reading its
    /// summary (`--follow-block`). Not a *look*, strictly -- it is here because
    /// it is resolved and applied with the rest, on both launch paths.
    follow_block: f64,
    /// The applications' engine's DSP workers (`--workers`), here for
    /// `follow_block`'s reason.
    workers: Option<usize>,
    /// Whether what opens over a window comes in (`--no-motion`).
    motion: bool,
    /// The typeface the command line or the config named, else `None` for
    /// the one the host carries -- loaded on every launch path, a session's
    /// and a score's as much as a script's ([`load_face`]).
    font: Option<String>,
    /// Whether nothing draws, so no face is read.
    headless: bool,
    /// Where data is kept: the defs, over a project's, and the files used
    /// recently, which are the user's alone. Not a look either, and here for
    /// `follow_block`'s reason.
    data: Data,
    /// The project this host starts in.
    project: Option<Project>,
}

impl Look {
    /// The look applied to `host`, and the project it starts in, which one
    /// another program holds refuses: that one comes to the front instead.
    fn apply(self, host: &mut Host) -> Result<(), String> {
        for w in host.lay_theme(Layer::Config, &self.theme) {
            tracing::warn!("{w} (config [gui.theme])");
        }
        for w in host.lay_metrics(Layer::Config, &self.metrics) {
            tracing::warn!("{w} (config [gui.metrics])");
        }
        host.keys = self.keys;
        host.msaa = self.msaa;
        host.headless_scale = self.headless_scale;
        host.dock = self.dock;
        host.follow_block = self.follow_block;
        host.engine_workers = self.workers;
        host.set_motion(self.motion);
        // a host that keeps what the project was left as holds it, one
        // program at a time; a headless one is a script's, and holds nothing
        if !self.headless
            && let Some(dir) = self.data.user()
        {
            host.hold_projects(Box::new(
                clausters_gui::host::native::holder::DiskHolders::under(&dir),
            ));
        }
        // and keeps what a client that quits it as its application would lose
        if !self.headless {
            let root = clausters_gui::host::workspace::root();
            host.keep_unsaved(Box::new(
                clausters_gui::host::recovery::DiskRecovery::under(root),
            ));
        }
        host.set_project(self.project)?;
        load_face(host, self.font, self.headless);
        // a window shown on a screen opens at the size it was left at; a
        // headless host's windows open at what they declare, every run
        if !self.headless
            && let Some(path) = clausters_gui::host::remember::default_path()
        {
            host.keep_memory(clausters_gui::host::remember::Remembered::at(path));
        }
        // and the themes the reader keeps are listed beside the looks, the
        // ones chosen in force, under the one this run was started with
        if let Some(folder) = clausters_core::formats::theme::folder() {
            host.keep_themes(Box::new(clausters_gui::host::themes::Folder(folder)));
        }
        if let Some((path, theme)) = self.theme_file {
            for w in host.launch_theme(theme) {
                tracing::warn!("{w} ({path})");
            }
        }
        // and so does each application, as its reader chose
        if !self.headless
            && let Some(path) = clausters_gui::host::preferences::default_path()
        {
            host.keep_preferences(Box::new(clausters_gui::host::remember::FileRecord(path)));
        }
        // and what a hand used is kept for the next run, as the sizes are:
        // a headless host's hand is a script's
        if !self.headless
            && let Some(dir) = self.data.user()
        {
            host.keep_recent(Box::new(DiskKeep::under(&dir)));
        }
        let user = self.data.user().filter(|_| !self.headless);
        host.keep_defs(
            self.data,
            Box::new(clausters_gui::host::native::store::open),
        );
        // what each project was left as, among the user's data: the
        // applications' windows open over the one it starts in open again,
        // with the defs they play in place
        if let Some(dir) = user {
            let path = dir.join(clausters_gui::host::remember::PROJECTS_FILE);
            host.keep_projects(clausters_gui::host::remember::Projects::at(path), true);
        }
        Ok(())
    }
}

/// A panic is logged before the process ends: on the log's own channel, with
/// its timestamp and beside whatever the host was doing, and then by the
/// standard hook, which is what prints the backtrace when one is asked for.
fn log_panics() {
    let standard = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        tracing::error!("the host panicked: {panic}");
        standard(panic);
    }));
}

fn main() -> ExitCode {
    log_panics();
    let (verbosity, rest) = cli::verbosity(std::env::args().skip(1));
    clausters_gui::logging::init("clausters_gui", verbosity);

    match run(&rest) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// The host's line: the fronts every program here shares, and the flags that
/// are the host's alone.
#[derive(clap::Parser)]
struct Line {
    #[command(flatten)]
    fronts: cli::Fronts,
    #[arg(long, value_name = "host:port")]
    server: Option<String>,
    #[arg(long, value_name = "i/of", value_parser = parse_share)]
    id_share: Option<IdShare>,
    #[arg(long, value_name = "which", value_parser = parse_clock)]
    clock: Option<HeadClock>,
    #[arg(long, value_name = "name", num_args = 0..=1)]
    standalone: Option<Option<String>>,
    #[arg(long, value_name = "file", num_args = 0..=1)]
    multitrack: Option<Option<String>>,
    #[arg(long, value_name = "file", num_args = 0..=1)]
    roll: Option<Option<String>>,
    #[arg(long, value_name = "file", num_args = 0..=1)]
    audio: Option<Option<String>>,
    #[arg(long, value_name = "file", num_args = 0..=1)]
    score: Option<Option<String>>,
    #[arg(long, value_name = "file")]
    save_to: Option<String>,
    #[arg(long, value_name = "path")]
    config: Option<String>,
    #[arg(long, value_name = "path")]
    theme: Option<String>,
    #[arg(long, value_name = "path")]
    keys: Option<String>,
    #[arg(long, value_name = "path")]
    font: Option<String>,
    #[arg(long, value_name = "n")]
    msaa: Option<u32>,
    #[arg(long, value_name = "seconds")]
    follow_block: Option<f64>,
    #[arg(long, value_name = "n")]
    workers: Option<usize>,
    #[arg(long)]
    headless: bool,
    #[arg(long, value_name = "n")]
    headless_scale: Option<f32>,
    #[arg(long)]
    dock: bool,
    #[arg(long)]
    no_motion: bool,
}

/// `--clock`, as the counter it names.
fn parse_clock(v: &str) -> Result<HeadClock, String> {
    match v {
        "device" => Ok(HeadClock::Device),
        "transport" => Ok(HeadClock::Transport(0)),
        other => Err(format!("takes device or transport, not {other}")),
    }
}

/// [`cli::held`], with what it says in the log.
fn held<N: PartialOrd + Copy + std::fmt::Display>(name: &str, asked: N, least: N, most: N) -> N {
    let (runs, said) = cli::held(name, asked, least, most);
    if let Some(said) = said {
        tracing::warn!("{said}");
    }
    runs
}

/// **What a line asks to open is one thing**, and `--save-to` is where one
/// that writes a file writes it.
fn one_front(line: &Line) -> Result<(), String> {
    let asked: Vec<&str> = [
        ("--audio", line.audio.is_some()),
        ("--score", line.score.is_some()),
        ("--multitrack", line.multitrack.is_some()),
        ("--roll", line.roll.is_some()),
        ("--standalone", line.standalone.is_some()),
    ]
    .into_iter()
    .filter_map(|(name, on)| on.then_some(name))
    .collect();
    if asked.len() > 1 {
        return Err(format!(
            "{} are each a program to open: name one",
            asked.join(" and ")
        ));
    }
    if line.save_to.is_some() && !matches!(asked[..], ["--score" | "--multitrack" | "--roll"]) {
        return Err("--save-to goes with --multitrack, --score or --roll".into());
    }
    Ok(())
}

fn run(args: &[String]) -> Result<(), String> {
    // The line's answers are `Option`s, resolved against the config file (the
    // compiled default is the last fallback). Precedence per option: flag >
    // project clausters.toml > user config.toml > default.
    let Some(line) = cli::parse::<Line>(args, USAGE)? else {
        return Ok(());
    };
    one_front(&line)?;
    let fronts = &line.fronts;
    let standalone_flag = line.standalone.is_some();
    // Where this host is: the folder of the file it is launched over, else
    // the working directory, with the project and the config found from there.
    let over = [&line.multitrack, &line.score, &line.audio, &line.roll]
        .into_iter()
        .find_map(|file| file.as_ref()?.as_deref());
    let place = Place::over(&fronts.project(), over.map(Path::new))?;
    let cfg = match &line.config {
        Some(p) => Config::from_path(Path::new(p))?,
        None => Config::load_from(place.start.as_deref()),
    };
    if let Some(project) = &place.project {
        match project.problem() {
            Some(problem) => tracing::warn!("{problem}"),
            None => tracing::info!("project: {}", project.root().display()),
        }
    }
    let port = fronts.port().or(cfg.gui.host_port).unwrap_or(DEFAULT_PORT);
    // Each leg answers where it listens, interface included, and an unnamed
    // interface is loopback in all three -- the audio server's rule, and the
    // reason `--ws` no longer opens the host to the LAN by picking a carrier.
    // The TCP leg is on by default at the host port; `--no-tcp` (or `tcp =
    // false` in the config) turns it off, a bind moves it. The WebSocket leg
    // is opt-in (`--ws`, or `ws = true`/a port in the config), the audio
    // server's own semantics; following the host port means a host moved off
    // 57210 takes its WS leg along instead of leaving it on the default's
    // neighbour.
    let binds = fronts.binds(port, cfg.gui.tcp.clone(), cfg.gui.ws.clone(), "gui")?;
    let (udp_bind, tcp_bind, ws_bind) = (binds.udp, binds.tcp, binds.ws);
    let max_frame = fronts
        .max_frame()
        .or(cfg.gui.max_frame)
        .unwrap_or(clausters_core::wire::osc::DEFAULT_MAX_FRAME);
    let max_frame = held("--max-frame", max_frame, 65536, 1 << 30);
    let server = line.server.clone().or_else(|| cfg.gui.server.clone());
    let shm = fronts
        .shm()
        .map(str::to_string)
        .or_else(|| cfg.gui.shm.clone());
    let headless = line.headless || cfg.gui.headless == Some(true);
    // The windows' antialiasing: a sample count the GPU is asked for and clamps
    // (see `Gpu::new`). 1 is no multisampling, which is what an oscilloscope
    // trace wants and what every build drew before this was a flag.
    let msaa = line
        .msaa
        .or(cfg.gui.msaa)
        .unwrap_or(clausters_gui::host::DEFAULT_MSAA);
    let msaa = held("--msaa", msaa, 1, 16);
    // The host's look, in the layers it is made of: a --theme file, then the
    // configuration's [gui.theme] and [gui.metrics] (whose reserved `scale`
    // key generates the sizes at another density). Unknown roles, bad colors
    // and unusable numbers warn and fall through, so a stale style file
    // degrades to the default look.
    let theme_file = match &line.theme {
        Some(path) => Some((
            path.clone(),
            clausters_core::formats::config::read_theme_file(Path::new(path))?,
        )),
        None => None,
    };
    let theme = cfg.gui.theme.as_ref().map(json_table).unwrap_or_default();
    let metrics = cfg.gui.metrics.as_ref().map(json_table).unwrap_or_default();
    // The key table: the defaults, overlaid by [gui.keys] from the config,
    // then by a --keys file. A chord that cannot be read warns and is skipped,
    // so a stale file loses one binding rather than the program's keys.
    let mut keys = Keymap::default();
    if let Some(table) = &cfg.gui.keys {
        for w in overlay_keys(&mut keys, table) {
            tracing::warn!("{w} (config [gui.keys])");
        }
    }
    if let Some(path) = &line.keys {
        let table = clausters_core::formats::config::read_keys_file(Path::new(path))?;
        for w in overlay_keys(&mut keys, &table) {
            tracing::warn!("{w} ({path})");
        }
    }
    // How much recorded audio a picture waits for before it re-reads its
    // summary. Zero means every tick, which is what it did before the
    // block existed and what a measurement wants.
    let follow_block = line.follow_block.or(cfg.gui.follow_block).unwrap_or(0.0);
    let follow_block = held("--follow-block", follow_block, 0.0, 3600.0);
    // The data folders: a flag, or the bundle's folder when one is booted,
    // names the only one there is; otherwise a project's goes over the user's,
    // which the gui section may name.
    let data = Data {
        only: fronts.data_dir().map(str::to_string).or_else(|| {
            standalone_flag
                .then(|| cfg.standalone.data_dir.clone())
                .flatten()
        }),
        user: cfg.gui.data_dir.clone(),
    };
    let look = Look {
        theme_file,
        theme,
        metrics,
        keys,
        msaa,
        headless_scale: held(
            "--headless-scale",
            line.headless_scale.unwrap_or(1.0),
            0.5,
            8.0,
        ),
        dock: line.dock,
        follow_block,
        workers: line.workers,
        motion: !line.no_motion && cfg.gui.motion != Some(false),
        font: line.font.or_else(|| cfg.gui.font.clone()),
        headless,
        data,
        project: place.project,
    };
    // The audio editor: the host opens it, owns it and holds its engine.
    if let Some(path) = line.audio {
        return run_audio(path.as_deref(), udp_bind, look);
    }

    // A score: the host opens it in the score editor and owns it. Only a build
    // with the engraver can read the file.
    if let Some(path) = line.score {
        #[cfg(feature = "score")]
        return run_score(path.as_deref(), line.save_to.as_deref(), udp_bind, look);
        #[cfg(not(feature = "score"))]
        return Err(format!(
            "--score {}: this clausters-gui was built without the engraver \
             (rebuild with `--features score`)",
            path.as_deref().unwrap_or("")
        ));
    }

    // A multitrack's file: the multitrack editor, with this host as its owner -- its
    // application, its engine and its takes' reading are in this process.
    if let Some(path) = line.multitrack {
        return run_multitrack(path.as_deref(), line.save_to.as_deref(), udp_bind, look);
    }

    // A sequence: the notes editor, with this host as its owner.
    if let Some(path) = line.roll {
        return run_roll(path.as_deref(), line.save_to.as_deref(), udp_bind, look);
    }

    // Standalone: boot a saved GuiDef against an embedded server, no separate
    // server process and no language client. Built only with the `standalone`
    // feature (it links the server crate); otherwise it is a friendly error.
    if standalone_flag {
        let name = line
            .standalone
            .flatten()
            .or_else(|| cfg.standalone.gui.clone())
            .ok_or_else(|| {
                "--standalone needs a GuiDef name: give it on the command line or set \
                 [standalone].gui in the config"
                    .to_string()
            })?;
        // `boot = false` in the config suppresses the GuiDef's own boot messages.
        let run_boot = cfg.standalone.boot != Some(false);
        #[cfg(feature = "standalone")]
        {
            let store = GuiStore::over(&look.data.layers(look.project.as_ref())).map_err(|e| {
                format!(
                    "--standalone: cannot open a GuiDef store (--data-dir, \
                         [standalone].data_dir, a project, or $CLAUSTERS_DATA_DIR): {e}"
                )
            })?;
            return run_standalone(&name, store, udp_bind, run_boot, look);
        }
        #[cfg(not(feature = "standalone"))]
        {
            let _ = (&name, udp_bind, run_boot, look);
            return Err("this clausters-gui was built without standalone support; \
                        rebuild with `--features standalone` (it links the embedded server)"
                .to_string());
        }
    }

    let socket =
        UdpSocket::bind(udp_bind).map_err(|e| format!("failed to bind UDP {udp_bind}: {e}"))?;
    let local = socket.local_addr().map_err(|e| e.to_string())?;

    let mut host = Host::new();
    host.set_id_share(line.id_share.unwrap_or(IdShare::WHOLE))
        .map_err(|e| e.to_string())?;
    host.set_head_clock(line.clock.unwrap_or_default());
    look.apply(&mut host)?;
    if let Some(spec) = server {
        let target = resolve(&spec)?;
        let leg = ServerLeg::connect(target).map_err(|e| format!("client leg: {e}"))?;
        tracing::info!("client leg ready: host -> audio server at {}", leg.target());
        host = host.with_server(leg);
        host.on_link_attached();
    }

    let mode = if headless { "headless" } else { "windowed" };
    tracing::info!("clausters-gui host listening on udp://{local} ({mode}; script -> host)");
    // **A headless host draws its windows offscreen** where an adapter
    // answers, a software one included: the same host as the windowed one,
    // whose windows are never shown and are captured and played to. With
    // none it runs the protocol alone, as it always did.
    let offscreen = headless
        && match gui::can_draw_offscreen() {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("headless: {e}; running the protocol and drawing nothing");
                false
            }
        };
    if headless && !offscreen {
        if shm.is_some() {
            tracing::warn!("--shm has no effect headless (meters need a window)");
        }
        // The TCP/WS legs' readers wake the serve loop through its own UDP
        // socket, and share one client ceiling.
        let slots = std::sync::Arc::new(clausters_net::ClientSlots::new(
            clausters_net::DEFAULT_MAX_CLIENTS,
        ));
        let hub = match tcp_bind {
            Some(bind) => {
                let hub =
                    transport::bind_tcp(&socket, bind, max_frame, std::sync::Arc::clone(&slots))
                        .map_err(|e| e.to_string())?;
                tracing::info!(
                    "clausters-gui host listening on tcp://{} (script -> host)",
                    hub.local_addr()
                );
                Some(hub)
            }
            None => None,
        };
        let ws_hub = match ws_bind {
            Some(bind) => {
                let hub =
                    transport::bind_ws(&socket, bind, max_frame, std::sync::Arc::clone(&slots))
                        .map_err(|e| e.to_string())?;
                tracing::info!(
                    "clausters-gui host listening on ws://{} (script -> host, browser-reachable)",
                    hub.local_addr()
                );
                Some(hub)
            }
            None => None,
        };
        transport::serve(host, socket, hub, ws_hub).map_err(|e| e.to_string())
    } else {
        // The segment carries two things this host wants and they come from
        // one path: the buses its meters read, and the **samples** it draws
        // and edits in place rather than fetching and sending back.
        #[cfg(unix)]
        let bus = {
            let (bus, buffers) = gui::open_shm_buffers(shm);
            if let Some(buffers) = buffers {
                host.set_shared_buffers(buffers);
            }
            bus
        };
        #[cfg(not(unix))]
        let bus = gui::open_shm(shm);
        let run = if offscreen {
            gui::run_headless
        } else {
            gui::run
        };
        run(
            host,
            Arc::new(socket),
            bus,
            tcp_bind.map(|bind| (bind, max_frame)),
            ws_bind.map(|bind| (bind, max_frame)),
        )
    }
}

/// Points the host at the typeface it draws with: the path the command line or
/// the config named, else the face the host carries. Only a build with a
/// rasterizer has one -- without the feature a named path is a warning, not
/// an error, since the bitmap face draws either way.
fn load_face(host: &mut Host, path: Option<String>, headless: bool) {
    #[cfg(feature = "font-atlas")]
    {
        // A headless host draws too -- offscreen, for its captures -- so it
        // reads its face like any other.
        let _ = headless;
        // the host's own first: it is what draws if the named one cannot
        host.load_default_face();
        if let Some(path) = &path {
            let face = clausters_gui::host::native::fontfile::FontFile::at(path);
            if host.load_face(&face) {
                tracing::info!("drawing text with the typeface at {path}");
            } else {
                tracing::warn!("{path} is not a typeface this host can read; drawing with its own");
            }
        }
    }
    #[cfg(not(feature = "font-atlas"))]
    {
        let _ = (host, headless);
        if path.is_some() {
            tracing::warn!(
                "--font needs a host built with `--features font-atlas`; \
                 drawing with the embedded bitmap face"
            );
        }
    }
}

/// Opens the audio editor, with this host as its **owner**: the editor's
/// coordinator, the take it reads and the engine it plays on are in this
/// process, on the machine's output, and the window is answered here. Saving
/// is the editor's own (File -> Save, over the file it opened).
fn run_audio(path: Option<&str>, udp_bind: SocketAddr, look: Look) -> Result<(), String> {
    let mut host = Host::new();
    let headless = look.headless;
    look.apply(&mut host)?;
    let title = path.map_or_else(|| "Audio".to_string(), file_name);
    host.open_audio(path, &title)
        .map_err(|e| format!("--audio: {e}"))?;
    serve(host, udp_bind, None, headless)
}

/// **Opens the notes editor over the sequence a file holds**, with this host
/// as its owner: a MIDI file or a score read here, edited and played on an
/// engine this host opens on the machine's output, and saved as the file of
/// its format where `--save-to` says, asking where without it.
fn run_roll(
    path: Option<&str>,
    save_to: Option<&str>,
    udp_bind: SocketAddr,
    look: Look,
) -> Result<(), String> {
    let mut host = Host::new();
    let headless = look.headless;
    look.apply(&mut host)?;
    let title = match (path.map(file_name), save_to) {
        (Some(name), Some(out)) => format!("{name} -> {out}"),
        (Some(name), None) => name,
        (None, _) => "Roll".to_string(),
    };
    host.open_roll_file(path, save_to, &title)
        .map_err(|e| format!("--roll: {e}"))?;
    serve(host, udp_bind, None, headless)
}

/// The name a window over the file at `path` is titled with.
fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// A host that owns what it opens, an application or a saved GuiDef: its
/// windows on the screen, or drawn offscreen with `headless`, and its script
/// front on the UDP leg at `udp_bind` alone. `bus` is where its meters read.
fn serve(
    host: Host,
    udp_bind: SocketAddr,
    bus: Option<Arc<dyn BusSource>>,
    headless: bool,
) -> Result<(), String> {
    let socket =
        UdpSocket::bind(udp_bind).map_err(|e| format!("failed to bind UDP {udp_bind}: {e}"))?;
    let run = if headless {
        gui::can_draw_offscreen().map_err(|e| format!("--headless: {e}"))?;
        gui::run_headless
    } else {
        gui::run
    };
    run(host, Arc::new(socket), bus, None, None)
}

/// **Opens the multitrack editor over a file**, with this host as its
/// owner: its application reads the multitrack's takes from disk and plays its
/// tracks on an engine this host opens on the machine's output; Save writes
/// where `--save-to` says, and nowhere without it.
fn run_multitrack(
    path: Option<&str>,
    save_to: Option<&str>,
    udp_bind: SocketAddr,
    look: Look,
) -> Result<(), String> {
    let mut host = Host::new();
    let headless = look.headless;
    look.apply(&mut host)?;
    let title = match path {
        None => "Multitrack".to_string(),
        Some(path) => {
            let name = file_name(path);
            match save_to {
                Some(_) => name,
                None => format!("{name} (read-only: no --save-to)"),
            }
        }
    };
    host.open_multitrack_saving_to(path, save_to, &title)
        .map_err(|e| format!("--multitrack: {e}"))?;
    serve(host, udp_bind, None, headless)
}

/// **Opens a score in the score editor**, with this host as its owner: the same
/// application a client's `edit(score)` opens, whose engraver reads the file,
/// and which plays on an engine this host opens on the machine's output. Save
/// writes as MEI where `--save-to` says, and asks where without it, so the file
/// opened is not written over unasked.
#[cfg(feature = "score")]
fn run_score(
    path: Option<&str>,
    save_to: Option<&str>,
    udp_bind: SocketAddr,
    look: Look,
) -> Result<(), String> {
    // a file that does not read is said here rather than by an empty host
    if let Some(path) = path {
        let data = std::fs::read_to_string(path).map_err(|e| format!("--score {path}: {e}"))?;
        clausters_verovio::open(&data, &clausters_verovio::EngraveOptions::default())
            .map_err(|e| format!("--score {path}: {e}"))?;
    }
    let mut host = Host::new();
    let headless = look.headless;
    look.apply(&mut host)?;
    let name = path.map(file_name);
    let title = match (name, save_to) {
        (Some(name), Some(out)) => format!("{name} -> {out}"),
        (Some(name), None) => format!("{name} (read-only: no --save-to)"),
        (None, _) => "Score".to_string(),
    };
    host.open_score_saving_to(path, save_to, &title)
        .map_err(|e| format!("--score: {e}"))?;
    tracing::info!("score: opened {}", path.unwrap_or("no document"));
    serve(host, udp_bind, None, headless)
}

/// `--id-share i/of`, as the share it names.
fn parse_share(v: &str) -> Result<IdShare, String> {
    let bad = || format!("takes i/of with i < of, not {v}");
    let (index, of) = v.split_once('/').ok_or_else(bad)?;
    IdShare::new(
        index.trim().parse().map_err(|_| bad())?,
        of.trim().parse().map_err(|_| bad())?,
    )
    .map_err(|_| bad())
}

/// Boots a saved GuiDef as a self-contained app: an embedded audio server, the
/// bundle's defs loaded into it, the GuiDef's `boot` messages run, then its
/// window opened. No separate server process and no language client.
#[cfg(feature = "standalone")]
fn run_standalone(
    name: &str,
    store: GuiStore,
    udp_bind: SocketAddr,
    run_boot: bool,
    look: Look,
) -> Result<(), String> {
    let (id, json) = store
        .load(name)
        .map_err(|e| format!("--standalone: loading GuiDef \"{name}\": {e}"))?;

    // what was saved with it is beside it, in whichever folder has it
    let data_dir = store
        .folder_of(name)
        .ok_or_else(|| format!("--standalone: GuiDef \"{name}\" is gone"))?;

    // A manifest that declares the component contract makes this bundle a
    // *template*: its symbols are allocated and its holes resolved, the same
    // pass a browser tab runs, so one directory behaves identically on both
    // legs. Without one -- or with a manifest written before the contract -- the
    // saved tree is opened verbatim, exactly as it always was.
    let manifest = bundle::read_manifest(data_dir).filter(bundle::is_symbolic);
    // The host exists before the mount, because the mount allocates from its
    // id tables: the ones its voices, its monitor and its own windows come
    // from afterwards, so nothing it plays later is handed a bundle's id.
    let mut host = Host::new();
    let mounted = match &manifest {
        Some(manifest) => {
            // The store hands back the record's two halves -- its id and its
            // tree -- so the template is put back together here rather than
            // re-parsed off disk.
            let template = bundle::Template {
                id,
                gui: serde_json::from_slice(&json)
                    .map_err(|e| format!("--standalone: GuiDef \"{name}\" is not a tree: {e}"))?,
            };
            let (ids, widgets) = host.mount_ids();
            let mount = bundle::mount(
                manifest,
                &template,
                &data_dir.to_string_lossy(),
                ids,
                widgets,
                &Default::default(),
            )
            .map_err(|e| format!("--standalone: mounting \"{name}\": {e}"))?;
            Some(mount)
        }
        None => None,
    };
    let (id, json) = match &mounted {
        Some(mount) => (mount.def_id, mount.tree.clone()),
        None => (id, json),
    };

    // The embedded server loads the bundle's defs itself from the data directory
    // (SynthDefs, FaustDefs with the `faust` feature, GraphDefs, MIDI bindings
    // and the boot.json preset) -- the same startup the standalone server binary
    // performs, so the GUI no longer replays specs by hand.
    let embed = EmbedServer::open_with_data(store.folders())?;
    tracing::info!(
        "standalone: embedded audio server started, defs loaded from {}",
        data_dir.display()
    );

    // Bring the instrument up: the GuiDef's own `boot` messages (e.g. an /synth_new),
    // unless the config disabled it. A mounted bundle's boot list came out of
    // the resolver with its ids already filled in.
    if run_boot {
        let boot = match &mounted {
            Some(mount) => mount.messages.clone(),
            None => bundle::boot_messages(&json),
        };
        for msg in &boot {
            send_osc(&embed, msg.clone())?;
        }
        tracing::info!("standalone: sent {} boot message(s)", boot.len());
    }

    // **The data plane, before the link takes the server.** A meter or a scope
    // reads the buses out of the segment, not out of a reply, and an embedded
    // server has one of its own -- the in-process twin of mapping `--shm`.
    // Without this the widgets that watch a bus draw an empty box forever,
    // while the same bundle's meter fills in a browser tab.
    let bus = embed.bus_source();
    if bus.is_none() {
        tracing::warn!("standalone: no data plane -- bus meters and scopes will stay empty");
    }

    // Register the GuiDef so the windowed front opens it on resume. The embed is
    // the host's server link, so bound widgets drive it directly.
    let mut host = host.with_server_link(ServerLink::Embed(Box::new(embed)));
    host.on_link_attached();
    let headless = look.headless;
    look.apply(&mut host)?;
    host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: "/gui_def".into(),
            args: vec![
                OscType::Int(id),
                OscType::String(String::from_utf8_lossy(&json).into_owned()),
            ],
        }),
        ClientId::own(),
    );

    tracing::info!("standalone: opening GuiDef \"{name}\" (id {id})");
    serve(host, udp_bind, bus, headless)
}

/// Encodes and sends one OSC message to the embedded server, warning if the ring
/// is momentarily full.
#[cfg(feature = "standalone")]
fn send_osc(embed: &EmbedServer, msg: OscMessage) -> Result<(), String> {
    let addr = msg.addr.clone();
    let bytes = encode(&OscPacket::Message(msg)).map_err(|e| e.to_string())?;
    if !embed.send(&bytes) {
        tracing::warn!("standalone: {addr} dropped (embed command ring full)");
    }
    Ok(())
}

/// Resolves a `host:port` (or bare `:port` / `port`) to a socket address.
fn resolve(spec: &str) -> Result<SocketAddr, String> {
    let spec = if spec.starts_with(':') {
        format!("127.0.0.1{spec}")
    } else if !spec.contains(':') {
        format!("127.0.0.1:{spec}")
    } else {
        spec.to_string()
    };
    spec.to_socket_addrs()
        .map_err(|e| format!("--server {spec}: {e}"))?
        .next()
        .ok_or_else(|| format!("--server {spec}: no address resolved"))
}

/// A table of the wire's, and of the configuration's in its terms.
type Table = serde_json::Map<String, serde_json::Value>;

/// The configuration's table as the wire carries one.
fn json_table<V: serde::Serialize>(
    table: &std::collections::BTreeMap<String, clausters_core::formats::config::Scoped<V>>,
) -> Table {
    match serde_json::to_value(table) {
        Ok(serde_json::Value::Object(table)) => table,
        _ => Table::new(),
    }
}

/// Overlays a `[gui.keys]` table on `keys`: its rows, and each sub-table into
/// the scope it names.
fn overlay_keys(
    keys: &mut Keymap,
    table: &std::collections::BTreeMap<String, clausters_core::formats::config::Chords>,
) -> Vec<String> {
    use clausters_core::formats::config::Chords;
    let mut warnings = keys.overlay(
        table
            .iter()
            .filter(|(_, v)| !matches!(v, Chords::Scope(_)))
            .map(|(k, v)| (k.as_str(), v.as_strs())),
    );
    for (scope, entries) in table {
        if let Chords::Scope(entries) = entries {
            warnings.extend(keys.overlay_in(
                Some(scope),
                entries.iter().map(|(k, v)| (k.as_str(), v.as_strs())),
            ));
        }
    }
    warnings
}
