# The server's configuration

Every key of the configuration file's **`[server]`** section, with its type, its
default and the command-line flag that overrides it. The reader is the
`clausters` binary — including the one a `Session.live()` or `Session.embed()`
boots for you — so these keys shape the server behind your session even though
the Python side never reads most of them.

Where the file lives, how the user and project layers merge and which keys the
Python client itself reads are on the [Configuration](../configuration.md) page.
The precedence for everything below is:

```
command-line flag  >  project clausters.toml  >  user config.toml  >  built-in default
```

Every key is optional, and an unknown key is ignored — a file written for a
newer build stays readable by an older one.

## `[server]`

| Key | Type | Default | Flag | What it sets |
| --- | --- | --- | --- | --- |
| `port` | integer | `57110` | `--port` | The base OSC port: UDP binds it and TCP follows it |
| `workers` | integer | `0` (the server chooses) | `--workers` | DSP worker threads for `/group_parallel` groups |
| `sample_rate` | integer (Hz) | `48000`; `0` follows the device | `--sample-rate` | The output rate the server imposes on the audio backend |
| `audio_buses` | integer | `1024` | `--audio-buses` | Audio bus count, a power of two; buses `0..outputs` are the hardware outs, and the top half is private to GraphDef instances |
| `control_buses` | integer | `16384` | `--control-buses` | Control bus count, a power of two; the top half is private to GraphDef instances |
| `taps` | integer | `8`; `0` disables the tap region | `--taps` | Audio-tap rings in the shared segment — what `/bus_tap` routes an audio bus into, and what an oscilloscope reads |
| `tap_frames` | integer (samples) | `16384`, rounded up to a power of two | `--tap-frames` | Per-tap ring capacity |
| `outputs` | integer | the device's own channel count | `--outputs` | Hardware output channels |
| `inputs` | integer | `0` (no input device) | `--inputs` | Hardware input channels; `> 0` opens the input device, readable with `In` on buses `outputs..outputs+inputs` |
| `host` | string | the platform's | `--host` | The audio host/backend: `jack`, `alsa`, `pipewire`, `coreaudio`, `wasapi` — whatever the build has |
| `device` | string | the host's default | `--device` | Output device by name (exact, or a substring). Under JACK it is also the client name the ports carry |
| `input_device` | string | the host's default | `--input-device` | Input device by name. Capture belongs to whoever holds this device |
| `client_name` | string | cpal's own | `--client-name` | What the server calls itself to the audio graph, so its ports come back under the same name after a restart and a patchbay can reconnect them |
| `max_nodes` | integer | `8192` | `--max-nodes` | Node slab capacity, the root group included |
| `max_buffers` | integer | `4096` | `--max-buffers` | Buffer pool size |
| `max_graph_children` | integer | `512` | `--max-graph-children` | Per-group child capacity |
| `max_ugen_inputs` | integer | `32` (also the maximum) | `--max-ugen-inputs` | Accepted inputs per UGen when a def is compiled |
| `persist` | boolean | `true` | `--no-persist` | Reload the def store on boot and write new defs to it |
| `data_dir` | string (path) | `$CLAUSTERS_DATA_DIR`, else the XDG data dir | `--data-dir` | Where the user's def store (`defs/`, `midi.json`, `boot.json`) lives; a project's goes over it, and the flag names the only one |
| `shm` | string (path) | off | `--shm` | The shared-memory segment local clients map (put it on `/dev/shm`). One that already exists is attached to, never truncated: the first server on a segment owns its command plane and its buffers, a later one plays what the owner published |
| `tcp` | boolean, port or bind | `true` — on at the base `port`, beside UDP, on loopback | `--tcp [[addr:]port]` / `--no-tcp` | Length-prefixed OSC over TCP |
| `ws` | boolean, port or bind | off; `true` means the base `port` + 10, on loopback | `--ws [[addr:]port]` | OSC over WebSocket, reachable from a browser |
| `max_frame` | integer (bytes) | `16777216` (16 MiB) | `--max-frame` | Largest OSC frame on the stream transports (TCP and WebSocket) |
| `max_clients` | integer | `64` | `--max-clients` | Concurrent stream clients, TCP and WebSocket combined |
| `midi` | boolean, string, integer or list of strings | `true`, named `"clausters"` | `--midi [name\|n]` / `--no-midi` | The MIDI input ports, by name or how many, up to 16: the ones the server has until it ends. `Server.midi_bind` counts their channels on, 16 to a port |

Three keys are **toggles that may carry a value** — `tcp`, `ws` and `midi`:
`true` enables the transport at its default port (or name), `false` disables it,
and a number (a string, for `midi`) enables it at that specific port (name). For
`midi` a number is how many ports there are and a list is their names. TCP
and the MIDI port are on by default, so their meaningful setting is `false`.

`tcp` and `ws` also take a **bind** as a string — `"0.0.0.0:57110"`,
`"0.0.0.0"` (the port still follows the base), `"[::1]:57110"` — because every
carrier binds **loopback** until one says otherwise. Choosing a transport is not
consenting to the network: a browser on this machine reaches `ws://127.0.0.1`
either way, so the address is what a server on the LAN says out loud. The same
`[addr:]port` spelling is what `--udp`, `--tcp` and `--ws` take, and
`ServerOptions(ws="0.0.0.0:57120")` is how the client passes one on.

`port` is the **base** the others are measured from, which is what lets several
servers share a machine: one number moves UDP and TCP together, and WebSocket
sits ten above it. UDP alone cannot be turned off — it is the door a client
probes to find a server — and the MIDI port's default name follows the
port too, so a second server opens `clausters:<port>` instead of a second
`clausters`. On the command line `--udp [addr:]port` moves the UDP front by itself;
in a file, write the base in `port` and give `tcp` a number of its own.

Two keys size a **slab built once at boot** rather than a live limit:
`max_nodes` and `max_buffers` fix what the server can hold for its whole run, and
raising them costs memory whether or not you use it.

## Flags with no configuration key

| Flag | What it does |
| --- | --- |
| `--pin <where>` | Where the DSP runs (Linux, `rtprio` builds only): `fast`, the default, keeps the audio thread and the workers on the fastest cores of a hybrid CPU; `off` leaves them to the kernel; `<cpu[,cpu…]>` pins the audio callback thread to the first CPU and the workers round-robin to the rest |
| `-v` / `-vv` / `-vvv` / `-q` | Log verbosity: warn (the default) → info → debug → trace, `-q` for errors only. `RUST_LOG` overrides it, and a client retunes it live with `/server_verbosity` |

The offline renderer is a separate mode with its own flags and no configuration
section, since a render is described by its invocation:

```sh
clausters --nrt score.osc out.wav --rate 48000 --channels 2 --format float --workers 0
```

`--format` is `int16`, `int24` or `float` (the default). From Python the same
render is `Session.nrt()`, which never shells out to these flags.

## What the Python client takes from this section

`ServerOptions()` reads `audio_buses`, `control_buses`, `sample_rate`, `outputs`,
`inputs`, `max_nodes`, `max_buffers`, `max_graph_children` and `max_ugen_inputs`
as its own defaults — they size the client's bus allocators as well as the
server it launches. The behavior keys (`workers`, `tcp`, `ws`, `midi`, `persist`,
`max_frame`, `max_clients`) have no client-side counterpart: `ServerOptions`
carries them as `None`, emits no flag, and lets the server's own precedence
stand. Set one explicitly and it becomes a flag, which wins over the file.

```python
from clausters import Session, ServerOptions

Session.live()                                    # every key above from the file
Session.live(options=ServerOptions(ws=True))      # ...except --ws, forced on here
```

## A worked file

```toml
# ~/.config/clausters/config.toml — the machine's defaults
[server]
sample_rate = 48000
outputs = 2
inputs = 2               # a duplex card: In reads buses 2..4
taps = 16                # room for eight stereo oscilloscopes
shm = "/dev/shm/clausters"
midi = "studio"          # the MIDI port shows up under this name
```

```toml
# ./clausters.toml — this project, overlaying the above
[server]
control_buses = 4096     # a small share; the rest of the machine's file stands
persist = false          # this project's defs are built from source every run
```
