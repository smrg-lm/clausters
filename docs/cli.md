# Command-line reference

Two binaries, both built by the workspace (`cargo build --release`, into
`target/release/`) and both bundled in the Python wheel, which puts them on your
`PATH`:

| Binary | What it is |
| --- | --- |
| `clausters` | The audio server. Real time by default; `--nrt` renders a score offline instead. |
| `clausters-gui` | The GUI host — the visual server that owns the windows and draws the widgets. |

Every flag below defaults to the configuration file, and a flag on the command
line wins over it; the keys, the file's locations and the merge order are in
[Configuration](configuration.md). `--help` prints the same tables the binary
carries.

The Python package installs a console script also called `clausters`, which runs
the bundled binary with whatever you pass it — so everything here applies —
**and adds three client-side verbs of its own** (`stop`, `panic`, `status`),
documented in [the Python client book](https://clausters-python.readthedocs.io/).

## `clausters` — the real-time server

```
clausters [--port <n>] [--workers <n>] [--shm <path>]
          [--project <dir> | --no-project] [--data-dir <dir>] [--no-persist] [--prune-defs]
          [--udp [addr:]port] [--tcp [[addr:]port] | --no-tcp] [--ws [[addr:]port]]
          [--midi [name|n] | --no-midi] [--sample-rate <hz>]
```

### Ports and transports

One **base** port carries the server: UDP binds it, TCP follows it, WebSocket
sits ten above. Moving that one number moves the whole server, which is what
lets several run side by side on one machine — see
[Configuration](configuration.md#schema) for the rule in full.

**Every carrier binds loopback**, and every carrier's flag takes an address:
`[addr:]port` is a port (`--ws 57120`), an address (`--tcp 0.0.0.0`, the port
still follows the base), or both (`--ws 0.0.0.0:57120`, `--tcp [::1]:57110`).
Choosing a carrier is not consenting to the network — a `--ws` for a browser on
this machine reaches `ws://127.0.0.1` either way — so reaching the server from
another machine is a decision written on the command line rather than a side
effect of picking a transport. Addresses are literals: a hostname is not
resolved here, since a name can answer with several.

| Flag | Value | Default | What it does |
| --- | --- | --- | --- |
| `--port` | port | `57110` | The base OSC port. |
| `--udp` | `[addr:]port` (optional) | the base port, loopback | Moves the UDP front alone. UDP cannot be turned off: it is the door a client probes to find the server. |
| `--tcp` | `[addr:]port` (optional) | the base port, loopback | Length-prefixed OSC over TCP — the command plane, on by default. Bare, it follows the base port. |
| `--no-tcp` | — | — | Disables TCP entirely (a UDP-only server). |
| `--ws` | `[addr:]port` (optional) | the base port + 10, loopback | Also accept OSC over WebSocket (`ws://host:port/`), reachable from a browser. Off unless asked for. |
| `--max-frame` | bytes | `16777216` | Largest OSC frame on the stream transports. A denial-of-service ceiling, not a protocol limit; UDP keeps its ~64 KB datagram cap regardless. |
| `--max-clients` | count | `64` | Concurrent stream clients, TCP and WebSocket combined. A connection past the ceiling is dropped at accept; UDP is connectionless and unaffected. |
| `--max-stream-buses` | count | `4096` | Bus indices one `/bus_stream` subscription may list. A subscription is one client's whole live picture — a page of many canvases asks for a bus per meter — so the ceiling scales with a document, not with a widget. What a given client may ask for is this clamped by what one reply carries over its carrier, and `/server_query.reply` reports **that** number to it. |

### Audio

| Flag | Value | Default | What it does |
| --- | --- | --- | --- |
| `--sample-rate` | Hz | `48000` | The output rate the server imposes on the backend; `0` follows the device. |
| `--outputs` | count | the device's | Hardware output channels. Audio buses `0..outputs` are the hardware outs. |
| `--inputs` | count | `0` | Hardware input channels; above zero it opens the input device, readable with `In` on buses `outputs..outputs+inputs`. |
| `--host` | name | the platform's | The audio host to use — `jack`, `alsa`, `pipewire`, `coreaudio`, `wasapi`, whatever this build has. |
| `--device` | name | the host's default | Output device, by exact name or a substring of one. Under JACK it is also the client name the ports carry. |
| `--input-device` | name | the host's default | Input device, by name. Capture belongs to whoever holds this device — an on-demand session cannot record. |
| `--client-name` | name | cpal's own | What the server calls itself to the audio graph, so its ports come back under the same name after a restart and a patchbay can reconnect them. PipeWire reads it from the environment (the only door cpal leaves open); under JACK use `--device`. |
| `--list-devices` | flag | off | Print every host and device this build can see — the names the three flags above take — and exit. |
| `--workers` | count | `0` | DSP worker threads for [parallel groups](parallel.md); `0` lets the server choose. Also accepted by `--nrt`. |
| `--pin` | `fast`, `off` or cpu[,cpu…] | `fast` | Where the DSP runs. `fast` keeps the audio thread and the workers on the fastest cores of a hybrid CPU (the performance cores), since the same block can take more than twice as long on an efficiency core; where the cores do not differ it does nothing. `off` leaves every thread to the kernel. A list pins the audio callback thread to its first CPU and the workers round-robin to the rest. The boot log (`-v`) says which CPU the audio thread is on. Linux, in builds with `rtprio` |

### Boot-time capacities

Each is a slab built once at startup, not a live limit. A client sizes its own
allocators from these, so a server launched with other numbers is worth
[querying](schemas.md) rather than assuming.

A size out of its range runs with the nearest one there is, and a line at boot says which: `--max-nodes 0 is not from 1 to 262144: running with 1`.

| Flag | Value | Default | What it does |
| --- | --- | --- | --- |
| `--audio-buses` | count | `128` | Audio buses; also the hard maximum. |
| `--control-buses` | count | `16384` | Control buses. |
| `--max-nodes` | count | `8192` | Node slab capacity, the root group included. It also scales the node-id partition every client allocates from. |
| `--max-buffers` | count | `4096` | Buffer pool size. |
| `--max-graph-children` | count | `512` | Per-group child capacity. |
| `--max-ugen-inputs` | count | `32` | Accepted inputs per UGen when a def is compiled; also the maximum. |
| `--transports` | count | `16` | Independent transports, `0` to the count minus one, at most 64. Transport 0 is the one addressed by number; everything that plays on its own — a multitrack, a sequence, an audio editor, the GUI host's take monitor — is allocated one of the rest from the client's id spaces, which two clients of one server split. A client that finds none left says so and names this flag. |
| `--taps` | count | `8` | Audio-tap rings for oscilloscopes; `0` disables the tap region. `/bus_tap` routes an audio bus into one. |
| `--tap-frames` | samples | `16384` | Per-tap ring capacity, rounded up to a power of two. |

### Storage, MIDI and logging

| Flag | Value | Default | What it does |
| --- | --- | --- | --- |
| `--shm` | path | off | The shared-memory segment local clients map — put it on `/dev/shm`. A segment that already exists is **attached to**, not truncated: the first server on it owns the command plane and the samples, and any later one plays what the owner published. See [Local transports & embedding](ipc.md). |
| `--id-share` | `i/of` | `0/1` (the whole space) | The share of the audio server's node ids, buses and buffers the host allocates from — its voices, its take monitor, the multitrack it plays. A script that launches a host on its own server keeps `0/2` and passes `1/2`, which is what `Session.gui` does; a host with no script beside it takes the whole space. |
| `--project` | dir | the nearest one | The [project](configuration.md#the-project-a-program-is-in) this program is in: a folder that holds a `clausters-project.json`. Without the flag it is `$CLAUSTERS_PROJECT`, then the nearest one walking up from the working directory. |
| `--no-project` | — | — | Be in no project, whatever folder the program is run in. |
| `--data-dir` | dir | the XDG data dir | The one folder defs are persisted in and reloaded from, in a project or out of it. Without it a [project](configuration.md#runtime-paths-what-the-programs-write)'s defs go over the user's. Several servers may share one. |
| `--no-persist` | — | — | Disables def persistence for this run. |
| `--prune-defs` | — | — | Drops the persisted defs that no longer load, instead of warning about them. Only the families this build has are pruned, so a build without a def family never eats its library. In a project only the project's are dropped; `--no-project` reaches the user's. |
| `--midi` | name or number (optional), repeatable | `clausters` | The name of the MIDI input port, open by default for as long as the server runs; once for each port, or how many there are, up to 16. The ports are fixed at boot, as the audio channels are, and no command makes one. `/midi_bind` counts their channels on: the first port's are 0-15, the second's 16-31. A server off the default OSC port carries the port in the default name (`clausters:57130`), so two on one machine stay distinguishable. Where the port cannot open the server goes on without it, unless the flag asked for it. |
| `--no-midi` | — | — | Offers no MIDI input port. |
| `-v`, `-vv`, `-vvv` | — | warn | Log verbosity: info, debug, trace. `-q` for errors only; `RUST_LOG` overrides both (`RUST_LOG=clausters::osc=trace`). A client retunes it live with `/server_verbosity` and `/server_dumpOsc`. Logs go to stderr. |

A running server stops on `/server_quit` or Ctrl-C.

## `clausters --nrt` — the offline render

```
clausters --nrt <score.osc> <out.wav> [options]
```

The score is the scsynth binary format: OSC packets back to back, each preceded
by its byte count as a big-endian `int32`, with timetags counting seconds from
the start of the render. The render ends at the **last** bundle, so close every
score with one that makes no sound (a final `/node_free`) to set the duration.
An output of `-` keeps nothing of the render's output, for a render whose work
is what its synths write: a `DiskOut`.

**A score drives a transport too, in part.** A render keeps no grid and has no
clients to tell, so of the transport commands it takes the ones the engine
carries out itself, each at its exact sample like the rest of the bundle:
`/transport_group` (the group it governs, which the score makes with
`/group_new`), `/transport_follow`, `/transport_play` with no position,
`/transport_stop`, `/transport_locateSample`, `/transport_loop`,
`/transport_chain`, `/transport_end` and `/transport_fade`. That is what a render playing a take
at the transport's position needs (`TransportDiskIn` over a buffer the
render's application feeds), and what a multitrack's playback sends, so a
render of a multitrack is the steps its playback answers; a play from a beat
is refused, since a beat needs a grid.
Offline the streams wait for what they read, so a take is read from its first
frame.

| Flag | Value | Default | What it does |
| --- | --- | --- | --- |
| `--rate` | Hz | `48000` | Sample rate. |
| `--channels` | count | `2` | Output channels. |
| `--format` | `int8`, `int16`, `int24`, `int32`, `float`, `double` | `float` | Output sample format. |
| `--seed` | integer | a fresh one each run | Starting seed for the noise UGens. The seed used is reported, so passing it back replays that exact take. |
| `--stats` | — | — | Print the render's statistics as one JSON line instead of the human summary — for a client driving `--nrt`. |
| `--workers` | count | `0` | DSP threads for parallel groups. Bit-identical output, only faster. |
| `--progress` | — | — | Print `progress <done> <total>` (frames) on stderr after each second of the score — for a client that shows how far a long render has got. |

## `clausters-gui` — the GUI host

```
clausters-gui [--port <n>] [--server <host:port>] [--shm <path>] [--headless]
              [--udp [addr:]port] [--tcp [[addr:]port] | --no-tcp]
              [--ws [[addr:]port]] [--max-frame <bytes>]
              [--project <dir> | --no-project] [--data-dir <dir>]
              [--standalone [name]] [--config <path>]
              [--theme <path>] [--font <path>] [--msaa <n>] [--dock]
              [--no-motion] [--headless-scale <n>]
              [--clock <device|transport>] [--follow-block <seconds>]
              [--id-share <i/of>] [--workers <n>]
```

The host has two legs: a **server front** a script sends `/gui_*` to, and an
optional **client leg** into a running audio server. What travels over each is
[The GUI protocol](gui-protocol.md).

| Flag | Value | Default | What it does |
| --- | --- | --- | --- |
| `--port` | port | `57210` | The host's own base port for the script-facing front (UDP and TCP). |
| `--udp` | `[addr:]port` (optional) | the host port, loopback | Moves the UDP leg alone. It cannot be turned off: it is the door a script finds this host on. |
| `--tcp` | `[addr:]port` (optional) | the host port, loopback | The front's TCP leg, on by default; the flag only moves it. |
| `--no-tcp` | — | — | Disables the TCP leg (a UDP-only front). |
| `--ws` | `[addr:]port` (optional) | the host port + 10, loopback | Also accept `/gui_*` over WebSocket, reachable from a browser. |

The host's legs bind by the server's rule above: loopback unless the flag names
an interface, so `--ws 0.0.0.0:57220` is what puts a host in reach of a browser
on another machine. Two things degrade over that distance and neither is a
bind — a source's `path` carrier writes a file the host maps, so one filesystem
is assumed, and `--data-dir` names the *host's* GuiDef store.
| `--max-frame` | bytes | `16777216` | Largest OSC frame on the stream legs. |
| `--server` | host:port | off | Also attach the client leg to a running audio server. Needed for widgets that reference a server buffer number, and for bound widgets (`/gui_bind`) to forward their value. |
| `--shm` | path | off | Map the audio server's shared-memory segment (its own `--shm` path) for meters and scopes with no per-frame messages. Unix only. |
| `--project` | dir | the nearest one | The [project](configuration.md#the-project-a-program-is-in) this program is in: a folder that holds a `clausters-project.json`. Without the flag it is `$CLAUSTERS_PROJECT`, then the nearest one walking up from the file the host opens, or from the working directory when it opens none. |
| `--no-project` | — | — | Be in no project, whatever folder the program is run in. |
| `--data-dir` | dir | the XDG data dir | The one folder of the host's store: named GuiDefs persist there, `/gui_load` reads from it, and the applications play its defs. Without it a project's go over the user's. |
| `--clock` | `device` \| `transport` | `device` | Which counter a playhead is drawn from where no window or view names one (`/gui_headClock` names it per window or per view). `device` is the engine's sample clock, which never stops — what a host watching a live server wants. `transport` is the transport's **position**: it holds while stopped, jumps on `/transport_locate` and wraps at a `/transport_loop`'s end, all in the engine, so an editor draws that time and computes none of it. |
| `--standalone` | name (optional) | — | Boot the saved GuiDef against an **embedded** audio server — no separate server, no language client. With no name, `[standalone].gui` from the configuration is used. |
| `--score` | [file] | — | Open a score — MEI, MusicXML, ABC, whatever the engraver reads — or, with no file, none, whose File menu makes or opens one, in the **score editor**, with this host as its owner: no server and no language client. It is the same application a script's `edit(score)` opens, edited and played here on an engine this host opens on the machine's output; an undo walks its edits, and **Ctrl+S**, like the File menu's Save, writes the score as MEI to `--save-to` (without one it asks for a file, as Save as does, so the file opened is not written over unasked); Open reads another document in place of the score, New an empty one, Close file leaves the window with no document, and Close closes the window; Close file and Close ask first when there is something to save, and what they let go goes only once the save is confirmed. Export MIDI and Export clip write the score's render as MIDI files. Needs a host built with the `score` feature, which links the engraver (libverovio); the host the Python package installs has it. |
| `--audio` | file (optional) | — | Open the **audio editor**, over a sound file (a WAV, a W64 or an RF64, read where it is) or over none, with this host as its owner: no server and no language client. It is the same application a script's `edit(file)` opens, run here, on an engine this host holds and opens on the machine's default output; its edits, renders and peaks are made in this process, and saving writes the file from the File menu as the editor does. |
| `--multitrack` | file (optional) | — | Open the **multitrack editor** over a **multitrack's file**, or over none, with this host as its owner: no server and no language client. It is the same application a script's `edit(multitrack)` opens, run here, on an engine this host opens on the machine's default output: the multitrack's takes are read where they are (relative paths against the multitrack's folder), their peaks kept in the multitrack's `peaks/` folder (its [project](configuration.md#the-project-a-program-is-in)'s, when the file is in one) and measured once when they are missing, each track's regions read and summed by the application as the transport plays, and a box of notes played from the sequence the multitrack holds, its roll opened by a double click in the same application. **Ctrl+S**, like the File menu's Save and the close form's Save, writes the multitrack to `--save-to`, every file inside its folder or its project named relative to it, and **Save as** (Ctrl+Shift+S) asks for another path, which every later save writes to; without `--save-to` the multitrack it opened is read-only. With no file the window opens over a new, untitled multitrack, as its File menu's New makes one; that menu also opens one (Open...) or closes the one it holds (Close File); a multitrack made or opened there saves where its own file is, and `--save-to` names where the first one is written. |
| `--roll` | file (optional) | — | Open the **notes editor** (the roll) over the sequence a file holds, or over an empty MIDI 1.0 one, with this host as its owner: no server and no language client. A MIDI file — a Standard MIDI File or a MIDI 2.0 Clip File, told apart by its header — is read as the sequence it holds, as a client's `from_smf` and `from_clip` read it, and so is the file of a sequence for the server; any other file is read as a score — MEI, MusicXML, ABC, whatever the engraver reads, in a build with the `score` feature — as the sequence it plays as. A MIDI file is edited as MIDI, and everything else as a sequence, a score's in notation mode; the File menu's conversions open a copy of one as the other in a window of its own. **Ctrl+S**, like the File menu's Save and the close form's Save, writes the roll's own kind of file — a Standard MIDI File for MIDI 1.0 and MPE, a Clip File for MIDI 2.0, and for a sequence a file of its own, `.clseq` — to `--save-to`, and asks where without it or when that names another kind (Save as, Ctrl+Shift+S), so the file opened is not written over unasked; a close with changes the file does not hold asks first. File > New, Open... and Close file change the window's file. |
| `--config` | path | the user+project chain | Read the configuration from this TOML file instead. |
| `--theme` | path | — | Start in the theme of this TOML file ([its shape](gui-protocol.md#a-theme-is-a-file)): its look, colors, sizes and what differs by look, laid under `[gui.theme]`. A flat table of `role = "#rrggbb[aa]"` reads too. |
| `--keys` | path | — | Read the key bindings from this TOML file, laid over `[gui.keys]`. A flat, partial table of `verb = "chord"` or `verb = ["chord", ...]`, `[]` unbinding a verb; a sub-table (`[note_entry]`) is a scope, whose bindings hold in a window that names it. A verb the host does not perform is the application's: its key reports it to the window's owner. |
| `--font` | path | the host's own | Draw text with this typeface (TrueType/OpenType) instead of the one the host carries (a subset of DejaVu Sans, compiled in). A file it cannot read is a warning, and the host draws with its own. A host built without the rasterizer (`font-atlas`, on by default) warns and draws with its bitmap face. |
| `--follow-block` | seconds | `0` | How much recorded audio a picture waits for before it re-reads its summary. A take being recorded grows with nothing announcing it, so the host follows the buffer's **write frontier** (see [`ipc.md`](ipc.md)) and re-summarizes what appeared. The default follows **every frame**, which is what the picture should do: the work is the block's and not the take's — summarizing a span touches the buckets over it and their parents — so a step costs about five microseconds a channel whatever the take's length. A larger block is cheaper and choppier, and neither the sound nor a playhead over it is affected. |
| `--workers` | count | half the machine's threads, at most four | DSP threads the applications' engine runs its [parallel groups](parallel.md) on (a multitrack's tracks), `0` for none. It goes over the `workers` of the [preferences](gui-protocol.md). They are woken only while a callback's load asks for them, so a light multitrack costs the CPU of one thread whatever the count. |
| `--msaa` | count | `4` | Antialias every window with n-sample multisampling; `4` is the usual smoothing and `1` turns it off. It is the render pass's attachment that is multisampled, so it costs one attachment per window and nothing per widget; a count this GPU does not offer for the surface format falls back to `1` with a warning. |
| `--no-motion` | — | — | Draw what opens over a window — a list, a tip, a hover card, a dialog — at once, instead of fading it in and growing it from 95 % of its size over 100 ms. Motion costs frames only while something comes in; this is for whoever would rather nothing moved. `/gui_motion 0` says the same after launch. |
| `--dock` | — | — | Open every window as a **pane** of one window, instead of a window each. A pane opens as a column of its own and the others make room for it; each keeps its def, its replies and its picture, and a press or a key reaches the pane it lands in. Every pane has a tab: a tab dragged onto another pane joins its tabs or stands beside it, and the line between two panes is dragged to move it (`/gui_dock` makes the same moves by name). A page's host is given its one canvas through `GuiBridge.dock(canvas)`. |
| `--headless` | — | — | Show no window. Each one is drawn offscreen, on any adapter a software one included, so a script can capture it (`/gui_capture`), play a hand to it (`/gui_pointer`) and type into it (`/gui_keypress`, `/gui_text`) with nothing on the screen; with no adapter at all the host runs the protocol and its applications and draws nothing, for tests and machines with no GPU. The default opens windows. |
| `--headless-scale` | number | `1` | The device pixels to a logical one of a headless host's windows: what a display scaled to 133 % (`1.3333`) or 200 % (`2`) draws, with no such display. From 0.5 to 8. |
| `-v`, `-vv`, `-vvv` | — | warn | Log verbosity, as the server's. |

A number out of its range runs with the nearest one there is, and a line at boot
says which. `--audio`, `--score`, `--multitrack`, `--roll` and `--standalone` are
each a program to open, so a line names one of them; `--save-to` goes with
`--multitrack`, `--score` or `--roll`.
