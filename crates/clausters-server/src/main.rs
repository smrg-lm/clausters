use clausters::server::render::{OscScore, RenderConfig, render_to_wav_with};
use clausters_core::formats::config::cli;

const USAGE: &str = "\
usage:
  clausters [--port <n>] [--workers <n>] [--seed <n>] [--shm <path>] [--project <dir> | --no-project] [--data-dir <dir>] [--no-persist] [--prune-defs] [--udp [addr:]port] [--tcp [[addr:]port] | --no-tcp] [--ws [[addr:]port]] [--midi [name]] [--sample-rate <hz>]
                                               real-time server (OSC on UDP + TCP 57110)
      --port <n>           the base OSC port, default 57110: UDP binds it and
                           TCP follows it, so one flag moves the whole server
                           and several can run side by side
      --seed <n>           the seed the random UGens' generators start from
                           (default: a fresh one each boot, printed at boot and
                           answered by /server_seed); the same seed and the
                           same commands at the same times give the same samples
      --sample-rate <hz>   imposed output rate, default 48000; 0 follows the
                           device (PipeWire honors it per-app; other hosts fall
                           back to the device rate if unsupported)
      --audio-buses <n>    audio buses, a power of two (default 1024); half of
                           them are private to GraphDef instances
      --control-buses <n>  control buses, a power of two (default 16384)
      --taps <n>           audio-tap rings for oscilloscopes (default 8;
                           0 disables): /bus_tap routes an audio bus into one,
                           read from the shared segment or via /bus_tapStream
      --tap-frames <n>     per-tap ring capacity in samples (default 16384;
                           rounded up to a power of two)
      --outputs <n>        hardware output channels (default: the device's);
                           audio buses 0..outputs are the hardware outs
      --inputs <n>         hardware input channels (default 0 = no input); opens
                           the input device, readable via In on audio
                           buses outputs..outputs+inputs
      --host <name>        audio host/backend to use (jack, alsa, pipewire,
                           coreaudio, wasapi -- whatever this build has);
                           default: the platform's
      --device <name>      output device by name (exact, or a substring of one);
                           default: the host's default. Under JACK this is also
                           the client name its ports carry
      --input-device <n>   input device by name; default: the host's default.
                           Capture belongs to whoever holds this device
      --client-name <name> what this server calls itself to the audio graph, so
                           its ports come back under the same name after a
                           restart and a patchbay can reconnect them (PipeWire;
                           under JACK use --device)
      --list-devices       print every host and device this build can see, with
                           the names the three flags above take, and exit
      --max-nodes <n>          node slab capacity, root included (default 8192)
      --max-buffers <n>        buffer pool size (default 4096)
      --max-graph-children <n> per-group child capacity (default 512)
      --max-ugen-inputs <n>    accepted inputs per UGen (default 256, the max)
      --transports <n>         independent transports, 0 to n-1 (default 16,
                               at most 64)
      --event-buses <n>        event buses, the notes a node's `notes` control
                               reads (default 64)
      --udp [addr:]port    move the UDP front alone, off the base port. UDP is
                           always on: it is the door a client boots against
      --tcp [[addr:]port]  length-prefixed OSC over TCP -- on by default at the
                           base port; the flag only moves it (RT only)
      --no-tcp             disable the TCP transport (UDP-only server)
      --max-frame <bytes>  largest OSC frame on the stream transports (TCP and
                           WebSocket; default 16 MiB). A DoS ceiling, not a
                           protocol limit; UDP keeps the ~64 KB datagram cap
      --max-clients <n>    concurrent stream clients, TCP + WebSocket combined
                           (default 64); a connection past the ceiling is
                           dropped at accept. UDP is connectionless, unaffected
      --max-stream-buses <n>
                           bus indices one /bus_stream subscription may list
                           (default 4096); a client's own ceiling is this
                           clamped by what its carrier carries in one packet,
                           and /server_query.reply reports that number
      --ws [[addr:]port]   also accept OSC over WebSocket, reachable from a
                           browser (RT only; default the base port + 10, so
                           57120; ws://host:port/)
                           Every carrier above binds **loopback** unless its
                           flag names an interface: `--ws 0.0.0.0:57120` opens
                           it to the network, `--tcp 0.0.0.0` opens TCP on the
                           base port. Choosing a carrier is not consenting to
                           the network, so the widening is written down
      --midi [name]        open a virtual MIDI input port (RT only; default
                           name \"clausters\"; connect with aconnect/qpwgraph)
      --pin <cpu[,cpu..]>  CPU affinity (Linux, experimental; needs a build
                           with the `rtprio` feature): first CPU for the audio
                           callback thread, the rest round-robin over the DSP
                           workers; `--pin fast` keeps the audio thread and
                           the workers on the fastest cores of a hybrid CPU
  clausters --nrt <score.osc> <out.wav> [opts] offline render of a binary score
                           (`-` for the output keeps none of it)
      --rate <hz>          sample rate (default 48000)
      --channels <n>       output channels (default 2)
      --format <fmt>       int8 | int16 | int24 | int32 | float | double (default float)
      --seed <n>           starting seed for noise UGens (default: a fresh one
                           each run; the seed used is reported, pass it back
                           here to replay that exact take)
      --stats              print the render's stats as one JSON line instead
                           of the human summary (for a client driving --nrt)
      --progress           print `progress <done> <total>` frames to stderr
                           after each second of the score
      --workers <n>        DSP threads for /group_parallel groups (default 0)
      --shm <path>         shared-memory segment for local clients (RT only;
                           put it on /dev/shm -- see docs/ipc.md). One that
                           already exists is attached to, never truncated: the
                           first server on a segment owns its command plane and
                           its buffers, a later one plays what the owner
                           published
      --project <dir>      the project this server is in: a folder that holds
                           a clausters-project.json (RT only; default
                           $CLAUSTERS_PROJECT, then the nearest one walking up
                           from the working directory)
      --no-project         be in no project, whatever folder it is run in
      --data-dir <dir>     where defs are persisted/reloaded (RT only;
                           default $CLAUSTERS_DATA_DIR or the XDG data dir)
      --no-persist         disable def persistence for this run (RT only)
      --prune-defs         drop the persisted defs that no longer load, instead
                           of warning about them (they warn at every boot, and
                           a UGen that grew an input makes every def written
                           against it unloadable). Only the families this build
                           has are pruned
  -v, -vv, -vvv            log verbosity: warn (default) -> info -> debug ->
                           trace; -q for errors only. RUST_LOG overrides it
                           (e.g. RUST_LOG=clausters::osc=trace); a client can
                           retune it live with /server_verbosity and /server_dumpOsc. Logs go
                           to stderr.

A score is the scsynth binary format: length-prefixed OSC bundles whose
timetags count seconds from the start; the render ends at the last bundle.

The flags above default to the `[server]` section of the config file
($CLAUSTERS_CONFIG / $XDG_CONFIG_HOME/clausters/config.toml, overridden by a
project clausters.toml); a flag on the command line wins over both.";

fn main() {
    // Verbosity flags are consumed here (anywhere on the line) and removed
    // before dispatch, so the subcommand parsers never see them. `RUST_LOG`
    // overrides the level; the `/server_verbosity` OSC command retunes it live.
    let (verbosity, args) = cli::verbosity(std::env::args().skip(1));
    clausters::logging::init(verbosity);

    match args.first().map(String::as_str) {
        Some("--nrt") => {
            if let Err(e) = nrt_main(&args[1..]) {
                tracing::error!("{e}");
                std::process::exit(1);
            }
        }
        Some("--help" | "-h") => println!("{USAGE}"),
        _ => {
            if let Err(e) = realtime_main(&args) {
                tracing::error!("{e}");
                std::process::exit(1);
            }
        }
    }
}

/// The offline render's line, after `--nrt`.
#[derive(clap::Parser)]
struct NrtLine {
    /// The score, then the output (`-` keeps none of it).
    paths: Vec<String>,
    #[arg(long, value_name = "hz")]
    rate: Option<f64>,
    #[arg(long, value_name = "n")]
    channels: Option<usize>,
    #[arg(long, value_name = "fmt", default_value = "float")]
    format: String,
    #[arg(long, value_name = "n")]
    seed: Option<u64>,
    #[arg(long, value_name = "n")]
    workers: Option<usize>,
    #[arg(long)]
    stats: bool,
    #[arg(long)]
    progress: bool,
}

/// The live server's line: the fronts every program here shares, and the
/// flags that are the server's alone.
#[cfg(feature = "realtime")]
#[derive(clap::Parser)]
struct LiveLine {
    #[command(flatten)]
    fronts: cli::Fronts,
    #[arg(long, value_name = "n")]
    workers: Option<usize>,
    #[arg(long, value_name = "n")]
    seed: Option<u64>,
    #[arg(long)]
    no_persist: bool,
    #[arg(long)]
    prune_defs: bool,
    #[arg(long, value_name = "n")]
    max_clients: Option<usize>,
    #[arg(long, value_name = "n")]
    max_stream_buses: Option<usize>,
    #[arg(long, value_name = "name", num_args = 0..=1)]
    midi: Option<Option<String>>,
    #[arg(long, value_name = "hz")]
    sample_rate: Option<u32>,
    #[arg(long, value_name = "n", value_parser = power_of_two)]
    audio_buses: Option<usize>,
    #[arg(long, value_name = "n", value_parser = power_of_two)]
    control_buses: Option<usize>,
    #[arg(long, value_name = "n")]
    taps: Option<usize>,
    #[arg(long, value_name = "n")]
    tap_frames: Option<usize>,
    #[arg(long, value_name = "name")]
    host: Option<String>,
    #[arg(long, value_name = "name")]
    device: Option<String>,
    #[arg(long, value_name = "name")]
    input_device: Option<String>,
    #[arg(long, value_name = "name")]
    client_name: Option<String>,
    #[arg(long)]
    list_devices: bool,
    #[arg(long, value_name = "n")]
    outputs: Option<usize>,
    #[arg(long, value_name = "n")]
    inputs: Option<usize>,
    #[arg(long, value_name = "n")]
    max_nodes: Option<usize>,
    #[arg(long, value_name = "n")]
    max_buffers: Option<usize>,
    #[arg(long, value_name = "n")]
    max_graph_children: Option<usize>,
    #[arg(long, value_name = "n")]
    max_ugen_inputs: Option<usize>,
    #[arg(long, value_name = "n")]
    transports: Option<usize>,
    #[arg(long, value_name = "n")]
    event_buses: Option<usize>,
    #[arg(long, value_name = "cpu[,cpu..]")]
    pin: Option<String>,
}

/// A bus count: a **power of two**, like every other sized resource here.
///
/// Only the live server takes bus counts on the command line -- a render is
/// sized by its score -- so this is gated the way its caller is.
///
/// The rule is not arithmetic convenience -- nothing here indexes by mask --
/// it is that a resource whose size is chosen at boot is chosen in the units
/// people reason about it in, and a request for 1000 buses is a request for
/// 1024 that someone typed by hand. Refusing it says so once, rather than the
/// server quietly running with a size nobody meant.
#[cfg(feature = "realtime")]
fn power_of_two(value: &str) -> Result<usize, String> {
    let n: usize = value.parse().map_err(|e| format!("{e}"))?;
    if !n.is_power_of_two() {
        let above = n.checked_next_power_of_two().unwrap_or(1 << 63);
        return Err(format!(
            "{n} is not a power of two (try {} or {above})",
            (above / 2).max(1)
        ));
    }
    Ok(n)
}

/// **A size asked for at launch, held to what the server can run with**, and
/// said when that is not what was asked for: `asked` for the option `name`
/// (its flag, or the same field of a configuration file), from `least` to
/// `most`.
fn held(name: &str, asked: usize, least: usize, most: usize) -> usize {
    let runs = asked.clamp(least, most);
    if runs != asked {
        tracing::warn!("{name} {asked} is not from {least} to {most}: running with {runs}");
    }
    runs
}

/// The most DSP helper threads a server starts.
const MOST_WORKERS: usize = 256;

/// The virtual MIDI port's default name. A server off the default OSC port
/// carries the port in the name, so two servers on one machine open two
/// distinguishable ports instead of two both called "clausters".
#[cfg(feature = "realtime")]
fn default_midi_name(port: u16) -> String {
    if port == clausters::osc::server::DEFAULT_PORT {
        "clausters".to_string()
    } else {
        format!("clausters:{port}")
    }
}

/// Offline render; works with or without the `realtime` feature (no cpal).
fn nrt_main(args: &[String]) -> Result<(), String> {
    let Some(line) = cli::parse::<NrtLine>(args, USAGE)? else {
        return Ok(());
    };
    let mut cfg = RenderConfig::default();
    if let Some(rate) = line.rate {
        cfg.sample_rate = rate;
    }
    if let Some(channels) = line.channels {
        cfg.channels = channels;
    }
    if let Some(workers) = line.workers {
        cfg.workers = held("--workers", workers, 0, MOST_WORKERS);
    }
    cfg.seed = line.seed.or(cfg.seed);
    let (format, stats_json, progress) = (line.format, line.stats, line.progress);
    let [score_path, out_path] = line.paths.as_slice() else {
        return Err(format!("expected a score file and an output file\n{USAGE}"));
    };

    let score = OscScore::load(score_path)?;
    let report = |done: u64, total: u64| {
        if progress {
            eprintln!("progress {done} {total}");
        }
    };
    // `-` keeps nothing of the output: a render whose work is what its
    // synths write (a `PeaksOut` measuring a file, a `DiskOut`).
    let stats = if out_path == "-" {
        clausters::server::render::render_discarding(&score, &cfg, report)?
    } else {
        render_to_wav_with(&score, &cfg, out_path, &format, report)?
    };
    if stats_json {
        // One machine-readable line, for a client driving `--nrt` as a
        // subprocess: it gets the render's stats without reading the file it
        // just asked the server to write.
        // Widened to f64 before printing: `{}` on an f32 gives the shortest
        // string that round-trips *as f32*, which a JSON reader parsing into
        // a double turns into a different number.
        let list = |v: &[f32]| {
            v.iter()
                .map(|x| format!("{}", *x as f64))
                .collect::<Vec<_>>()
                .join(",")
        };
        println!(
            "{{\"frames\":{},\"events\":{},\"channels\":{},\"sampleRate\":{},\
             \"seed\":{},\"peak\":[{}],\"rms\":[{}]}}",
            stats.frames,
            stats.events,
            cfg.channels,
            cfg.sample_rate,
            stats.seed,
            list(&stats.peak),
            list(&stats.rms),
        );
        return Ok(());
    }
    // The seed is on the human line too: without `--seed` this render was a
    // fresh take, and this is the only way back to it.
    println!(
        "rendered {} events into {out_path}: {} frames ({:.3} s) at {} Hz, {} channel(s), \
         {format}, seed {}",
        stats.events,
        stats.frames,
        stats.frames as f64 / cfg.sample_rate,
        cfg.sample_rate,
        cfg.channels,
        stats.seed,
    );
    Ok(())
}

#[cfg(feature = "realtime")]
fn realtime_main(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    use clausters::osc::server::{DEFAULT_PORT, OscServer, ServerInfo};
    use clausters_core::formats::config::MidiSetting;

    use clausters::dsp::Limits;
    use clausters::server::defstore::DefStore;
    use clausters::server::engine::{DEFAULT_AUDIO_BUSES, DEFAULT_CONTROL_BUSES};
    use clausters::server::ipc::{IpcPeer, Regions, Role, Segment};
    use clausters_core::formats::project::Data;

    let Some(line) = cli::parse::<LiveLine>(args, USAGE)? else {
        return Ok(());
    };
    // The config file (`[server]` of the user and project layers) supplies the
    // defaults; the flags on the line override them, and a still-unset field
    // falls back to the compiled default. Precedence: flag > project > user >
    // default. The project layer is searched from where this server is: its
    // project, else its working directory.
    let fronts = &line.fronts;
    let place = clausters_core::formats::project::Place::over(&fronts.project(), None)?;
    if let Some(project) = &place.project {
        match project.problem() {
            Some(problem) => tracing::warn!("{problem}"),
            None => tracing::info!("project: {}", project.root().display()),
        }
    }
    let cfg = clausters_core::formats::config::Config::load_from(place.start.as_deref()).server;
    let workers = line.workers.or(cfg.workers).unwrap_or(0);
    let workers = held("--workers", workers, 0, MOST_WORKERS);
    let seed: Option<u64> = line.seed.or(cfg.seed);
    let shm_path: Option<String> = fronts.shm().map(str::to_string).or(cfg.shm.clone());
    // `--data-dir` is the one folder there is; the config names the user's,
    // which a project's goes over.
    let data = Data {
        only: fronts.data_dir().map(str::to_string),
        user: cfg.data_dir.clone(),
    };
    // `persist = false` in config is the same as `--no-persist`; the flag can
    // still force it off, there is no flag to force it back on.
    let no_persist = line.no_persist || cfg.persist == Some(false);
    let prune_defs = line.prune_defs;
    // The base OSC port, which UDP binds and the other transports follow,
    // wherever on the line `--port` stood.
    let base_port: u16 = fronts.port().or(cfg.port).unwrap_or(DEFAULT_PORT);
    let max_frame: usize = fronts
        .max_frame()
        .or(cfg.max_frame)
        .unwrap_or(clausters::osc::DEFAULT_MAX_FRAME);
    let max_frame = held(
        "--max-frame",
        max_frame,
        clausters::osc::LEAST_MAX_FRAME,
        1 << 30,
    );
    let max_clients: usize = line
        .max_clients
        .or(cfg.max_clients)
        .unwrap_or(clausters::osc::DEFAULT_MAX_CLIENTS);
    let max_clients = held("--max-clients", max_clients, 0, 1 << 16);
    let max_stream_buses: usize = line
        .max_stream_buses
        .or(cfg.max_stream_buses)
        .unwrap_or(clausters::osc::DEFAULT_MAX_STREAM_BUSES);
    let max_stream_buses = held("--max-stream-buses", max_stream_buses, 0, 1 << 16);
    // Enabled-ness now, the name later: the default name carries the port (see
    // `default_midi_name`), which is only known once the binds are settled.
    let midi_setting = match &line.midi {
        Some(Some(name)) => Some(MidiSetting::Name(name.clone())),
        Some(None) => Some(MidiSetting::Enabled(true)),
        None => cfg.midi.clone(),
    };
    // The server imposes 48 kHz by default (PipeWire honors it per-app); `0`
    // means "follow the device's default rate". `None` => follow the device.
    let sample_rate: Option<u32> = match line.sample_rate.or(cfg.sample_rate) {
        Some(0) => None,
        Some(hz) => Some(hz),
        None => Some(48_000),
    };
    let audio_buses = line
        .audio_buses
        .or(cfg.audio_buses)
        .unwrap_or(DEFAULT_AUDIO_BUSES);
    let audio_buses = held("--audio-buses", audio_buses, 1, 1 << 16);
    let control_buses = line
        .control_buses
        .or(cfg.control_buses)
        .unwrap_or(DEFAULT_CONTROL_BUSES);
    let mut control_buses = held(
        "--control-buses",
        control_buses,
        1,
        clausters::dsp::MOST_BUSES,
    );
    let taps = line
        .taps
        .or(cfg.taps)
        .unwrap_or(clausters::server::ipc::DEFAULT_TAPS);
    let taps = held("--taps", taps, 0, 1024);
    let tap_frames = line
        .tap_frames
        .or(cfg.tap_frames)
        .unwrap_or(clausters::server::ipc::DEFAULT_TAP_FRAMES);
    // Hardware I/O channel counts (scsynth `-o`/`-i`). `outputs = None` follows
    // the device default; `inputs = 0` opens no input device.
    let outputs: Option<usize> = line.outputs.or(cfg.outputs);
    let outputs = outputs.map(|n| held("--outputs", n, 1, 1024));
    let inputs: usize = line.inputs.or(cfg.inputs).unwrap_or(0);
    let inputs = held("--inputs", inputs, 0, 1024);
    // **Which devices this server holds and what it calls itself.** An audio
    // application is routed by hand and expected to come back under the same
    // name; see `backend::Devices`.
    let devices = clausters::server::backend::Devices {
        host: line.host.clone().or(cfg.host.clone()),
        output: line.device.clone().or(cfg.device.clone()),
        input: line.input_device.clone().or(cfg.input_device.clone()),
        defer_input: false,
        client_name: line.client_name.clone().or(cfg.client_name.clone()),
    };
    let list_devices = line.list_devices;
    // `--pin`: CPU affinity list -- first CPU for the audio callback thread,
    // the rest round-robin over the DSP workers -- or `fast`, the fastest
    // cores for all of them. Experimental, Linux only, and only in `rtprio`
    // builds (see `server::rt`).
    #[cfg(feature = "rtprio")]
    let (pin, pin_fast): (Vec<usize>, bool) = match line.pin.as_deref() {
        None => (Vec::new(), false),
        Some("fast") => (Vec::new(), true),
        Some(value) => {
            let cpus: Result<Vec<usize>, _> = value.split(',').map(|c| c.trim().parse()).collect();
            let cpus = cpus.map_err(|e| format!("--pin: {e}"))?;
            if cpus.is_empty() {
                return Err(format!("--pin needs at least one CPU\n{USAGE}").into());
            }
            (cpus, false)
        }
    };
    #[cfg(feature = "rtprio")]
    let mut pin_fast_set: Vec<usize> = Vec::new();
    #[cfg(not(feature = "rtprio"))]
    if line.pin.is_some() {
        return Err("--pin needs a build with the `rtprio` feature (see BUILD.md)".into());
    }
    // Boot-time pool sizes, flag over config over the compiled defaults
    // (clamped later in the engine). Each is a slab built once at startup.
    let mut limits = Limits::default();
    type Size<'a> = (&'a str, usize, usize, Option<usize>, &'a mut usize);
    let sizes: [Size; 6] = [
        (
            "--max-nodes",
            1,
            1 << 18,
            line.max_nodes.or(cfg.max_nodes),
            &mut limits.max_nodes,
        ),
        (
            "--max-buffers",
            0,
            1 << 20,
            line.max_buffers.or(cfg.max_buffers),
            &mut limits.max_buffers,
        ),
        (
            "--max-graph-children",
            1,
            1 << 16,
            line.max_graph_children.or(cfg.max_graph_children),
            &mut limits.max_group_children,
        ),
        (
            "--max-ugen-inputs",
            1,
            clausters::dsp::MAX_UGEN_INPUTS,
            line.max_ugen_inputs.or(cfg.max_ugen_inputs),
            &mut limits.max_ugen_inputs,
        ),
        (
            "--transports",
            1,
            clausters_core::wire::shm::MAX_TRANSPORTS,
            line.transports.or(cfg.transports),
            &mut limits.transports,
        ),
        (
            "--event-buses",
            1,
            1 << 16,
            line.event_buses.or(cfg.event_buses),
            &mut limits.event_buses,
        ),
    ];
    for (name, least, most, asked, size) in sizes {
        if let Some(n) = asked {
            *size = held(name, n, least, most);
        }
    }

    // Every flag is in: settle the binds against the base the line ended with.
    // Each carrier answers where it listens, interface included, and an unnamed
    // interface is loopback in all three -- asking for a transport is not asking
    // for the network. TCP is on by default (the command plane for large
    // payloads); the config's `tcp = false` -- or `--no-tcp` -- turns it off.
    // WebSocket is opt-in.
    let binds = fronts.binds(base_port, cfg.tcp.clone(), cfg.ws.clone(), "server")?;
    let (udp_bind, tcp_bind, ws_bind) = (binds.udp, binds.tcp, binds.ws);
    let midi_port = midi_setting.and_then(|m| m.resolve(&default_midi_name(udp_bind.port())));

    // `--list-devices` answers and stops: it is a question about the machine,
    // not a way to start a server.
    if list_devices {
        devices.arm();
        for line in clausters::server::backend::Devices::list() {
            println!("{line}");
        }
        return Ok(());
    }
    // Each ring is a power of two of at least one block, and all of them
    // together are a quarter of a gigabyte at most.
    let most = ((1usize << 26) / taps.max(1)).next_power_of_two() / 2;
    let tap_frames = held(
        "--tap-frames",
        tap_frames,
        clausters::server::engine::BLOCK_SIZE,
        most.max(clausters::server::engine::BLOCK_SIZE),
    )
    .next_power_of_two();
    // Taps live in the segment. With `--shm` the mapped file carries them; a
    // server without `--shm` but with taps gets an in-memory segment so
    // `/bus_tapStream` still works (nothing else changes: the control buses just
    // live inside it, exactly as in the embed case).
    // The segment kept past the wiring below, so the control-plane claim can be
    // given back on the way out.
    let mut shared: Option<std::sync::Arc<Segment>> = None;
    // `--shm` **attaches** to a segment that is already there and creates one
    // only when it is not: the segment indexes the buffers now, so a server
    // that truncated it on the way in would take somebody's take with it.
    let mut segment_created = false;
    let regions = Regions {
        control_buses,
        audio_buses,
        taps,
        tap_frames,
    };
    let segment = match &shm_path {
        Some(path) => {
            let (seg, created) = Segment::open_or_create(std::path::Path::new(path), regions)?;
            if !created {
                // The shape of a segment belongs to whoever created it: a
                // server that attaches adopts the header's counts rather than
                // running the engine against sizes the memory does not have.
                let (adopted, was) = (seg.control_bus_count(), control_buses);
                if adopted != was {
                    tracing::info!(
                        "attached segment carries {adopted} control bus(es), not {was}: using the \
                         segment's"
                    );
                }
                control_buses = adopted;
            }
            segment_created = created;
            Some(seg)
        }
        None if taps > 0 => Some(Segment::in_memory_sized(regions)),
        None => None,
    };
    // `rtprio` builds promote the audio callback to real-time scheduling,
    // which puts it under RTKit's RLIMIT_RTTIME watchdog: arm the SIGXCPU
    // guard *before* the stream exists so a sustained overload degrades the
    // audio (demotion to SCHED_OTHER) instead of killing the server, and
    // hand the callback thread its --pin CPU (it pins itself on its first
    // callback -- the thread is spawned deep inside cpal).
    #[cfg(feature = "rtprio")]
    {
        clausters::server::rt::install_sigxcpu_guard();
        if pin_fast {
            match clausters::server::rt::fastest_cpus() {
                Some((fast, why)) => {
                    tracing::info!(
                        "--pin fast: {why}, CPUs {}",
                        clausters::server::rt::cpu_list(&fast)
                    );
                    clausters::server::rt::request_audio_pin(&fast);
                    pin_fast_set = fast;
                }
                None => tracing::info!("--pin fast: the CPUs do not differ; nothing pinned"),
            }
        } else if let Some(&cpu) = pin.first() {
            clausters::server::rt::request_audio_pin(&[cpu]);
        }
    }
    let (backend, mut handle) = clausters::server::backend::start(
        workers,
        segment.clone(),
        sample_rate,
        audio_buses,
        control_buses,
        limits,
        outputs,
        inputs,
        &devices,
    )?;
    // The workers exist now (spawned by the engine); pin them to the CPUs
    // after the audio thread's, and log the scheduling the callback actually
    // got once it has run.
    #[cfg(feature = "rtprio")]
    {
        if !pin_fast_set.is_empty() {
            if workers > 0 {
                clausters::server::rt::pin_workers_within(&pin_fast_set);
            }
        } else if pin.len() > 1 {
            clausters::server::rt::pin_workers(&pin[1..]);
        }
        clausters::server::rt::spawn_diag_report();
    }
    // Nominal = what we asked for; actual = what the device gave us. They differ
    // only when the host could not honor the requested rate (see backend.rs).
    let nominal = sample_rate.map_or(backend.sample_rate as f64, f64::from);
    let info = ServerInfo {
        nominal_sample_rate: nominal,
        actual_sample_rate: backend.sample_rate as f64,
    };
    if nominal != backend.sample_rate as f64 {
        tracing::warn!(
            "requested {nominal} Hz but the device runs at {} Hz",
            backend.sample_rate
        );
    }
    // The generators start from the configured seed, or from entropy -- and
    // either way the seed is said, so a take worth keeping can be had again.
    let seed = seed.unwrap_or_else(clausters_core::math::rng::entropy_seed);
    if handle
        .send(clausters::server::engine::Cmd::Seed(seed))
        .is_err()
    {
        return Err("the engine's command queue is full at boot".into());
    }
    handle.generators().note_seed(seed);
    // Which of the fronts could not open, and where: the system's own words
    // name no address.
    let taken = |front: &str, at: std::net::SocketAddr| {
        let front = front.to_string();
        move |e: std::io::Error| format!("cannot listen on {front} {at}: {e}")
    };
    let mut osc = OscServer::bind(udp_bind, info, handle).map_err(taken("UDP", udp_bind))?;
    // Before the listeners: the TCP/WS hubs capture the ceiling when they bind.
    osc.set_max_frame(max_frame);
    osc.set_max_clients(max_clients);
    osc.set_max_stream_buses(max_stream_buses);
    let folders = data.layers(place.project.as_ref());
    if !no_persist && let Some(dir) = folders.first() {
        match DefStore::over(&folders) {
            Ok(store) => {
                osc.prune_dead_defs(prune_defs);
                osc.attach_store(store);
                tracing::info!("persisting defs in {}", dir.display());
            }
            Err(e) => tracing::warn!(
                "def persistence disabled: cannot open {}: {e}",
                dir.display()
            ),
        }
    }
    // The command-plane ring peer only exists for a *mapped* segment (a local
    // client can reach it); the in-memory tap fallback has no ring client, so
    // attaching would only tighten the run-loop poll for nothing.
    if let (Some(segment), Some(path)) = (segment, shm_path.as_deref()) {
        let abi = clausters::server::ipc::ABI_VERSION;
        // **Two roles, and the claim decides which one this server has.** The
        // rings are SPSC and there is one pair, so the first server on a
        // segment serves the command plane and owns the buffers; a second one
        // -- the RT server in the editor's arrangement -- attaches to the data
        // plane, maps what the owner published, and serves its own clients
        // over its sockets.
        if segment.claim_control() {
            osc.attach_ipc(IpcPeer::new(std::sync::Arc::clone(&segment), Role::Server))?;
            osc.share_buffers_at(std::path::PathBuf::from(path));
            let verb = if segment_created {
                "created"
            } else {
                "adopted"
            };
            tracing::info!("shared segment {verb} at {path} (ABI v{abi}); this server owns it");
        } else {
            osc.attach_segment(std::sync::Arc::clone(&segment));
            let found = osc.attach_samples_at(std::path::PathBuf::from(path));
            tracing::info!(
                "attached to the shared segment at {path} (ABI v{abi}); pid {} owns it, {found} \
                 buffer(s) mapped -- commands over the sockets, /buffer_attach for later ones",
                segment.control_owner().unwrap_or(0),
            );
        }
        shared = Some(segment);
    }
    if let Some(bind) = tcp_bind {
        let bound = osc.listen_tcp(bind).map_err(taken("TCP", bind))?;
        tracing::info!("OSC on TCP {bound} (length-prefixed)");
    }
    if let Some(bind) = ws_bind {
        let bound = osc.listen_ws(bind).map_err(taken("WebSocket", bind))?;
        tracing::info!("OSC on WebSocket {bound} (ws://, browser-reachable)");
    }
    if let Some(name) = &midi_port {
        #[cfg(feature = "midi")]
        {
            osc.listen_midi(name)?;
            #[cfg(feature = "midi-jack")]
            tracing::info!("MIDI input on virtual JACK port \"{name}\" (connect with qpwgraph)");
            #[cfg(not(feature = "midi-jack"))]
            tracing::info!("MIDI input on virtual ALSA port \"{name}\" (connect with aconnect)");
        }
        #[cfg(not(feature = "midi"))]
        return Err(format!(
            "--midi \"{name}\": built without the `midi` feature: rebuild with --features midi"
        )
        .into());
    }
    println!(
        "clausters -- silent until /synth_new | {} Hz, {} out / {} in ch | {} DSP worker(s) | seed {} | OSC on {} | /server_quit or Ctrl-C to stop",
        backend.sample_rate,
        backend.channels,
        backend.input_channels,
        workers,
        seed,
        osc.local_addr()?
    );
    // The OSC server runs on the main thread; the audio runs in cpal's
    // callback thread until `backend` is dropped.
    osc.run()?;
    tracing::info!("received /server_quit, shutting down");
    // Give the command plane back, so the next server on this segment adopts
    // it rather than taking it over from a pid that is gone. An unclean exit
    // is covered too -- a claim nothing answers to is stale -- but a clean one
    // should not need that path.
    if let Some(segment) = &shared {
        segment.release_control();
    }
    Ok(())
}

#[cfg(not(feature = "realtime"))]
fn realtime_main(_args: &[String]) -> Result<(), String> {
    Err("built without the `realtime` feature: no audio backend (try --nrt)".into())
}

#[cfg(test)]
mod tests {
    use super::{held, nrt_main};

    /// A size out of range runs with the nearest one there is.
    #[test]
    fn a_size_is_held_to_its_range() {
        assert_eq!(held("--max-nodes", 0, 1, 1 << 18), 1);
        assert_eq!(held("--max-nodes", 1 << 33, 1, 1 << 18), 1 << 18);
        assert_eq!(held("--max-nodes", 1000, 1, 1 << 18), 1000);
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn an_unknown_flag_is_refused_before_anything_is_read() {
        let err = nrt_main(&args(&["score.osc", "out.wav", "--rte", "44100"])).unwrap_err();
        assert!(err.starts_with("unknown option --rte"), "{err}");
    }

    #[test]
    fn help_after_the_paths_prints_the_usage_and_renders_nothing() {
        nrt_main(&args(&["no-such-score.osc", "out.wav", "--help"])).unwrap();
    }

    /// The live server reads `--help` after another flag as the usage, not as
    /// an argument it does not know.
    #[cfg(feature = "realtime")]
    #[test]
    fn help_after_a_flag_prints_the_usage_and_boots_nothing() {
        super::realtime_main(&args(&["--port", "57999", "--help"])).unwrap();
        super::realtime_main(&args(&["--no-tcp", "-h"])).unwrap();
    }
}
