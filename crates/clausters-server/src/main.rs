use clausters::server::render::{OscScore, RenderConfig, render_to_wav_with};

const USAGE: &str = "\
usage:
  clausters [--port <n>] [--workers <n>] [--seed <n>] [--shm <path>] [--data-dir <dir>] [--no-persist] [--prune-defs] [--udp [addr:]port] [--tcp [[addr:]port] | --no-tcp] [--ws [[addr:]port]] [--midi [name]] [--sample-rate <hz>]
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
    let mut verbosity: i8 = 0;
    let mut args: Vec<String> = Vec::new();
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "-v" | "--verbose" => verbosity += 1,
            "-vv" => verbosity += 2,
            "-vvv" => verbosity += 3,
            "-q" | "--quiet" => verbosity -= 1,
            _ => args.push(arg),
        }
    }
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

/// The value after `flag`, or the refusal that says what it needed.
fn flag_value<'a>(
    flag: &str,
    what: &str,
    it: &mut std::slice::Iter<'a, String>,
) -> Result<&'a String, String> {
    it.next()
        .ok_or_else(|| format!("{flag} needs {what}\n{USAGE}"))
}

/// The value after `flag`, parsed as a `T`.
fn flag_parse<T: std::str::FromStr>(
    flag: &str,
    what: &str,
    it: &mut std::slice::Iter<'_, String>,
) -> Result<T, String>
where
    T::Err: std::fmt::Display,
{
    flag_value(flag, what, it)?
        .parse()
        .map_err(|e| format!("{flag}: {e}"))
}

fn parse_workers(value: &str) -> Result<usize, String> {
    value.parse().map_err(|e| format!("--workers: {e}"))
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
fn power_of_two(flag: &str, value: &str) -> Result<usize, String> {
    let n: usize = value.parse().map_err(|e| format!("{flag}: {e}"))?;
    if !n.is_power_of_two() {
        return Err(format!(
            "{flag}: {n} is not a power of two (try {} or {})",
            n.next_power_of_two() / 2,
            n.next_power_of_two()
        ));
    }
    Ok(n)
}

/// Reads a carrier flag's optional `[addr:]port` argument: the next token,
/// unless the line has run out or the next token is another flag -- a bare
/// `--tcp` follows the base port on the default interface. A token that is
/// there and is not a bind is an error rather than a bare flag followed by a
/// stray argument, which is how a typo used to read.
#[cfg(feature = "realtime")]
fn bind_flag(
    flag: &str,
    it: &mut std::slice::Iter<'_, String>,
) -> Result<clausters_core::config::PortChoice, String> {
    use clausters_core::config::PortChoice;
    let Some(next) = it.clone().next() else {
        return Ok(PortChoice::Follow(None));
    };
    if next.starts_with("--") {
        return Ok(PortChoice::Follow(None));
    }
    let choice = PortChoice::parse(next).map_err(|e| format!("{flag}: {e}\n{USAGE}"))?;
    it.next();
    Ok(choice)
}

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
    let mut cfg = RenderConfig::default();
    let mut format = "float".to_string();
    let mut stats_json = false;
    let mut progress = false;
    let mut paths = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--rate" => cfg.sample_rate = flag_parse("--rate", "a value", &mut it)?,
            "--channels" => cfg.channels = flag_parse("--channels", "a value", &mut it)?,
            "--format" => format = flag_value("--format", "a value", &mut it)?.clone(),
            "--seed" => cfg.seed = Some(flag_parse("--seed", "a value", &mut it)?),
            "--workers" => {
                cfg.workers = parse_workers(flag_value("--workers", "a value", &mut it)?)?
            }
            "--stats" => stats_json = true,
            "--progress" => progress = true,
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            // A flag this does not know is a mistake, not a file name: taken
            // for the output path, `--help` once rendered a WAV called that.
            // `-` alone is an output (kept nowhere), not an option.
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option {other}\n{USAGE}"));
            }
            other => paths.push(other.to_string()),
        }
    }
    let [score_path, out_path] = paths.as_slice() else {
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
    use clausters_core::config::{MidiSetting, PortChoice, WS_PORT_OFFSET};

    use clausters::dsp::Limits;
    use clausters::server::defstore::{DefStore, resolve_data_dir};
    use clausters::server::engine::{DEFAULT_AUDIO_BUSES, DEFAULT_CONTROL_BUSES};
    use clausters::server::ipc::{IpcPeer, Regions, Role, Segment};

    // The config file (`[server]` of the user and project layers) supplies the
    // defaults; the CLI flags below override them, and a still-unset field falls
    // back to the compiled default. Precedence: flag > project > user > default.
    let cfg = clausters_core::config::Config::load().server;
    let mut workers = cfg.workers.unwrap_or(0);
    let mut seed: Option<u64> = cfg.seed;
    let mut shm_path: Option<String> = cfg.shm.clone();
    let mut data_dir: Option<String> = cfg.data_dir.clone();
    // `persist = false` in config is the same as `--no-persist`; the flag can
    // still force it off, there is no flag to force it back on.
    let mut no_persist = cfg.persist == Some(false);
    let mut prune_defs = false;
    // The base OSC port, which UDP binds and the other transports follow. Every
    // transport's port is settled in two steps -- the config and the flags record
    // *what was asked for* (follow the base, sit at a number, stay off) and the
    // base is only known once the whole line is read, since `--tcp` may come
    // before `--port` on it.
    let mut base_port: u16 = cfg.port.unwrap_or(DEFAULT_PORT);
    // `--udp [addr:]port`: the UDP front alone, off the base. There is no way
    // to turn it off -- it is the door `/server_status` answers on, so a client
    // can find this server at all.
    let mut cli_udp: Option<PortChoice> = None;
    // What the command line asks of each stream front, if it asks anything;
    // `None` leaves the answer to the config and then to the default, which
    // `PortChoice::pick` settles below in that order.
    let mut cli_tcp: Option<PortChoice> = None;
    let mut max_frame: usize = cfg.max_frame.unwrap_or(clausters::osc::DEFAULT_MAX_FRAME);
    let mut max_clients: usize = cfg
        .max_clients
        .unwrap_or(clausters::osc::DEFAULT_MAX_CLIENTS);
    let mut max_stream_buses: usize = cfg
        .max_stream_buses
        .unwrap_or(clausters::osc::DEFAULT_MAX_STREAM_BUSES);
    let mut cli_ws: Option<PortChoice> = None;
    // Enabled-ness now, the name later: the default name carries the port (see
    // `default_midi_name`), which the loop below can still move.
    let mut midi_setting = cfg.midi.clone();
    // The server imposes 48 kHz by default (PipeWire honors it per-app); `0`
    // means "follow the device's default rate". `None` => follow the device.
    let mut sample_rate: Option<u32> = match cfg.sample_rate {
        Some(0) => None,
        Some(hz) => Some(hz),
        None => Some(48_000),
    };
    let mut audio_buses = cfg.audio_buses.unwrap_or(DEFAULT_AUDIO_BUSES);
    let mut control_buses = cfg.control_buses.unwrap_or(DEFAULT_CONTROL_BUSES);
    let mut taps = cfg.taps.unwrap_or(clausters::server::ipc::DEFAULT_TAPS);
    let mut tap_frames = cfg
        .tap_frames
        .unwrap_or(clausters::server::ipc::DEFAULT_TAP_FRAMES);
    // Hardware I/O channel counts (scsynth `-o`/`-i`). `outputs = None` follows
    // the device default; `inputs = 0` opens no input device.
    let mut outputs: Option<usize> = cfg.outputs;
    let mut inputs: usize = cfg.inputs.unwrap_or(0);
    // **Which devices this server holds and what it calls itself.** An audio
    // application is routed by hand and expected to come back under the same
    // name; see `backend::Devices`.
    let mut devices = clausters::server::backend::Devices {
        host: cfg.host.clone(),
        output: cfg.device.clone(),
        input: cfg.input_device.clone(),
        client_name: cfg.client_name.clone(),
    };
    let mut list_devices = false;
    // `--pin`: CPU affinity list -- first CPU for the audio callback thread,
    // the rest round-robin over the DSP workers -- or `fast`, the fastest
    // cores for all of them. Experimental, Linux only, and only in `rtprio`
    // builds (see `server::rt`).
    #[cfg(feature = "rtprio")]
    let mut pin: Vec<usize> = Vec::new();
    #[cfg(feature = "rtprio")]
    let mut pin_fast = false;
    #[cfg(feature = "rtprio")]
    let mut pin_fast_set: Vec<usize> = Vec::new();
    // Boot-time pool sizes, config over the compiled defaults (clamped later in
    // the engine). Each is a slab built once at startup.
    let mut limits = Limits::default();
    if let Some(n) = cfg.max_nodes {
        limits.max_nodes = n;
    }
    if let Some(n) = cfg.max_buffers {
        limits.max_buffers = n;
    }
    if let Some(n) = cfg.max_graph_children {
        limits.max_group_children = n;
    }
    if let Some(n) = cfg.max_ugen_inputs {
        limits.max_ugen_inputs = n;
    }
    if let Some(n) = cfg.transports {
        limits.transports = n;
    }
    if let Some(n) = cfg.event_buses {
        limits.event_buses = n;
    }
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--port" => {
                base_port = flag_parse("--port", "a port", &mut it)?;
            }
            "--udp" => {
                // Optional bind, like --tcp; bare, UDP stays on the base port.
                cli_udp = Some(bind_flag("--udp", &mut it)?);
            }
            "--tcp" => {
                // Optional bind; bare, it follows the base port (a separate
                // namespace from UDP's, so sharing the number is fine).
                cli_tcp = Some(bind_flag("--tcp", &mut it)?);
            }
            "--no-tcp" => cli_tcp = Some(PortChoice::Off),
            "--max-frame" => {
                max_frame = flag_parse("--max-frame", "a byte count", &mut it)?;
            }
            "--max-clients" => {
                max_clients = flag_parse("--max-clients", "a count", &mut it)?;
            }
            "--max-stream-buses" => {
                max_stream_buses = flag_parse("--max-stream-buses", "a count", &mut it)?;
            }
            "--ws" => {
                // Optional bind; bare, it follows the base port offset by
                // WS_PORT_OFFSET, since both it and --tcp bind a TCP listener
                // and would collide on the same number.
                cli_ws = Some(bind_flag("--ws", &mut it)?);
            }
            "--midi" => {
                // Optional virtual-port name; the next token unless it's a flag.
                // Bare, the name is filled in once the port is known.
                let mut setting = MidiSetting::Enabled(true);
                if let Some(next) = it.clone().next()
                    && !next.starts_with("--")
                {
                    setting = MidiSetting::Name(next.clone());
                    it.next();
                }
                midi_setting = Some(setting);
            }
            "--workers" => {
                let value = flag_value("--workers", "a value", &mut it)?;
                workers = parse_workers(value)?;
            }
            "--seed" => seed = Some(flag_parse("--seed", "a value", &mut it)?),
            "--shm" => {
                let value = flag_value("--shm", "a path", &mut it)?;
                shm_path = Some(value.clone());
            }
            "--data-dir" => {
                let value = flag_value("--data-dir", "a path", &mut it)?;
                data_dir = Some(value.clone());
            }
            "--no-persist" => no_persist = true,
            "--prune-defs" => prune_defs = true,
            "--sample-rate" => {
                let hz: u32 = flag_parse("--sample-rate", "a value", &mut it)?;
                // 0 = follow the device default; otherwise impose the rate.
                sample_rate = (hz != 0).then_some(hz);
            }
            "--audio-buses" => {
                let value = flag_value("--audio-buses", "a value", &mut it)?;
                audio_buses = power_of_two("--audio-buses", value)?;
            }
            "--control-buses" => {
                let value = flag_value("--control-buses", "a value", &mut it)?;
                control_buses = power_of_two("--control-buses", value)?;
            }
            "--taps" => {
                taps = flag_parse("--taps", "a value", &mut it)?;
            }
            "--tap-frames" => {
                tap_frames = flag_parse("--tap-frames", "a value", &mut it)?;
            }
            "--host" => {
                devices.host = Some(flag_value("--host", "a name", &mut it)?.clone());
            }
            "--device" => {
                devices.output = Some(flag_value("--device", "a name", &mut it)?.clone());
            }
            "--input-device" => {
                devices.input = Some(flag_value("--input-device", "a name", &mut it)?.clone());
            }
            "--client-name" => {
                devices.client_name = Some(flag_value("--client-name", "a name", &mut it)?.clone());
            }
            "--list-devices" => list_devices = true,
            "--outputs" => {
                outputs = Some(flag_parse("--outputs", "a value", &mut it)?);
            }
            "--inputs" => {
                inputs = flag_parse("--inputs", "a value", &mut it)?;
            }
            "--max-nodes" => {
                limits.max_nodes = flag_parse("--max-nodes", "a value", &mut it)?;
            }
            "--max-buffers" => {
                limits.max_buffers = flag_parse("--max-buffers", "a value", &mut it)?;
            }
            "--max-graph-children" => {
                limits.max_group_children = flag_parse("--max-graph-children", "a value", &mut it)?;
            }
            "--max-ugen-inputs" => {
                limits.max_ugen_inputs = flag_parse("--max-ugen-inputs", "a value", &mut it)?;
            }
            "--transports" => {
                limits.transports = flag_parse("--transports", "a value", &mut it)?;
            }
            "--event-buses" => {
                limits.event_buses = flag_parse("--event-buses", "a value", &mut it)?;
            }
            #[cfg(feature = "rtprio")]
            "--pin" => {
                let value = flag_value("--pin", "a value", &mut it)?;
                if value == "fast" {
                    pin_fast = true;
                    pin.clear();
                    continue;
                }
                pin_fast = false;
                let cpus: Result<Vec<usize>, _> =
                    value.split(',').map(|c| c.trim().parse()).collect();
                pin = cpus.map_err(|e| format!("--pin: {e}"))?;
                if pin.is_empty() {
                    return Err(format!("--pin needs at least one CPU\n{USAGE}").into());
                }
            }
            #[cfg(not(feature = "rtprio"))]
            "--pin" => {
                return Err("--pin needs a build with the `rtprio` feature (see BUILD.md)".into());
            }
            // Wherever it stands on the line, as the offline render's and the
            // GUI host's take it: asking for the usage is not a mistake.
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => return Err(format!("unknown argument: {other}\n{USAGE}").into()),
        }
    }

    // Every flag is in: settle the binds against the base the line ended with.
    // Each carrier answers where it listens, interface included, and an unnamed
    // interface is loopback in all three -- asking for a transport is not asking
    // for the network.
    let udp_bind = PortChoice::pick(cli_udp, None, PortChoice::Follow(None))?
        .resolve(base_port)
        .expect("--udp never turns the front off");
    // TCP is on by default (the command plane for large payloads); the config's
    // `tcp = false` -- or `--no-tcp` -- turns it off. WebSocket is opt-in.
    let tcp_bind = PortChoice::pick(cli_tcp, cfg.tcp, PortChoice::Follow(None))
        .map_err(|e| format!("[server].tcp: {e}"))?
        .resolve(base_port);
    let ws_bind = PortChoice::pick(cli_ws, cfg.ws, PortChoice::Off)
        .map_err(|e| format!("[server].ws: {e}"))?
        .resolve(base_port.saturating_add(WS_PORT_OFFSET));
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
    // The ring must be a power of two of at least one block; round up quietly.
    let tap_frames = tap_frames.max(clausters::server::engine::BLOCK_SIZE);
    let tap_frames = tap_frames.next_power_of_two();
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
    let seed = seed.unwrap_or_else(clausters_core::rng::entropy_seed);
    if handle
        .send(clausters::server::engine::Cmd::Seed(seed))
        .is_err()
    {
        return Err("the engine's command queue is full at boot".into());
    }
    handle.generators().note_seed(seed);
    let mut osc = OscServer::bind(udp_bind, info, handle)?;
    // Before the listeners: the TCP/WS hubs capture the ceiling when they bind.
    osc.set_max_frame(max_frame);
    osc.set_max_clients(max_clients);
    osc.set_max_stream_buses(max_stream_buses);
    if !no_persist && let Some(dir) = resolve_data_dir(data_dir.as_deref()) {
        match DefStore::open(&dir) {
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
        let bound = osc.listen_tcp(bind)?;
        tracing::info!("OSC on TCP {bound} (length-prefixed)");
    }
    if let Some(bind) = ws_bind {
        let bound = osc.listen_ws(bind)?;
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
    use super::nrt_main;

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
