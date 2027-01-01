# Configuration

Clausters reads a single TOML configuration file, shared by the server and every
client. It is **read-only** to the programs: you edit the files; the programs
never write them. Machine-written state (the def store, `boot.json`, `midi.json`)
lives separately, under the data directory.

The file sets defaults only. A value passed on the command line — or to a client
constructor, or to a server launched with explicit flags — always wins over the
file.

## Where the files live

Two layers combine, the **project** layer overriding the **user** layer, as the
data folders do ([below](#runtime-paths-what-the-programs-write)):

1. **User** — the first of:
   - `$CLAUSTERS_CONFIG` (a direct path to the file),
   - `clausters/config.toml` in the platform's configuration folder:
     `$XDG_CONFIG_HOME` or `~/.config` on Linux, `%APPDATA%` on Windows,
     `~/Library/Application Support` on macOS.
2. **Project** — the nearest `clausters.toml` found by walking up from where
   the program is: the folder of the file it is launched over, else the current
   working directory. The first match wins; the search stops at the filesystem
   root. A relative path written in a file (`data_dir`, `font`) is read from
   that file's folder, so it names the same thing from any subfolder.

## The project a program is in

A **project** is a folder that holds a `clausters-project.json`. A client's
`Project.create` writes it, and it makes the folder a project whatever else is
in it; a `clausters.toml` is configuration and makes none. Every program finds
the one it is in by the same rule, the first that answers:

1. the folder it is told: `--project <dir>`, or a client's `project` argument;
2. the folder `$CLAUSTERS_PROJECT` names;
3. the nearest one walking up from where the program is, the same start the
   `clausters.toml` is searched from. A script is in the folder of its own file,
   and then in the working directory.

A folder that is named and is no project is refused, naming it. `--no-project`
is none, whatever folder the program is run in, and with no project nothing
changes. With a named one, `clausters.toml` is searched from its folder.

## Runtime paths (what the programs write)

The config file above is only read. Everything a program writes at runtime lives
elsewhere:

| What | Default path | Overrides |
| --- | --- | --- |
| Def store (`defs/`, `midi.json`, `boot.json`) | `clausters` in the platform's data folder: `$XDG_DATA_HOME` or `~/.local/share` on Linux, `%APPDATA%` on Windows, `~/Library/Application Support` on macOS | `--data-dir` / `[server].data_dir` / `$CLAUSTERS_DATA_DIR`; disable with `--no-persist` / `[server].persist = false` |
| Shared-memory segment | `/dev/shm/clausters_<pid>_<n>` (else `$TMPDIR/...`); removed on exit | `--shm` / `[server].shm` |
| Faust standard library (read only) | searched under `$FAUST_PREFIX/share/faust`, then `~/.local/share/faust`, then `/usr/local/share/faust` | `$FAUST_PREFIX` |

**In a project the defs are in the project.** The folder of the table is the
user's, and a [project](#the-project-a-program-is-in) goes over it: the server
and the GUI host read both and write the project's alone, in its own `defs/`,
made at the first def kept.

- **A name of the project hides the user's**, whatever kind of def each is, and
  the hidden one is not compiled. Outside the project the user's answers as
  ever.
- **Only the project's changes.** A def sent again, one whose kind changes, a
  `/def_free` and `--prune-defs` touch the project's folder and never the
  user's under it. A def freed in a project whose name the user also has is the
  user's again at the next start.
- **`midi.json` and `boot.json` come whole** from the project when it has one,
  else from the user's: bindings are learned against each other, so two tables
  are never merged.
- **`--data-dir` is the one folder there is**, read and written alone, in a
  project or out of it. `[server].data_dir`, `[gui].data_dir` and
  `$CLAUSTERS_DATA_DIR` name the user's.

What is the user's and not the work's is never in a project: the recent files,
the window sizes, what a plugin scan found.

Def persistence is **on by default**: a server — including one a Python session
launches — reloads its def store on boot and writes new defs to it, so the only
directory the library creates under your home is that one (`~/.local/share/clausters`
on Linux). Pass
`--no-persist` (or `persist = false`, or a throwaway `data_dir`) for a server
that writes nothing.

## Precedence

From highest to lowest:

```
command-line flag  >  project clausters.toml  >  user config.toml  >  built-in default
```

The merge is field by field: a key absent from the project file keeps the user
file's value, and a key absent from both falls back to the program's compiled
default. Unknown keys are ignored, so a newer file stays readable by an older
build.

## Schema

Every key is optional; an absent key takes the built-in default. Sections are
grouped by audience.

```toml
[server]
port = 57110             # base OSC port: UDP binds it, TCP follows it
workers = 0              # DSP worker threads; 0 lets the server choose
seed = 1956              # the random generators' seed; unset draws one (printed at boot)
sample_rate = 48000      # imposed output rate in Hz; 0 follows the device
audio_buses = 4096       # audio bus count
control_buses = 16384    # control bus count
taps = 8                 # audio-tap rings for oscilloscopes; 0 disables
tap_frames = 16384       # per-tap ring capacity in samples (a power of two)
persist = true           # persist/reload defs; false is like --no-persist
# data_dir = "/path"     # def store location (else the XDG data dir)
# shm = "/clausters"     # shared-memory segment path for local clients
# tcp = true             # TCP transport (on by default at the base port):
#                        # false disables it, a port number moves it, and a
#                        # string binds it ("0.0.0.0:57110")
# ws = 57120             # WebSocket transport: true = the base port + 10,
#                        # a number, or "0.0.0.0:57120" to reach it from
#                        # another machine
# max_frame = 16777216   # largest OSC frame on TCP/WebSocket, in bytes
# max_clients = 64       # concurrent stream clients, TCP + WebSocket combined
# max_stream_buses = 4096  # buses one /bus_stream subscription may list; a
#                        # client's own ceiling is this clamped by its carrier
# midi = "clausters"     # the MIDI input port's name; ["keys", "pads"] opens
#                        # several, 2 as many, false none

[client]                 # the Python (and future) client
host = "127.0.0.1"       # server host
port = 57110             # server UDP port
latency = 0.0            # seconds added to each event's timetag
clock = "sample"         # real-time session clock timebase: "sample" (default,
#                        # the server's sample clock — drift-free) or "monotonic"
#                        # (wall-clock timetags). Falls back to wall-clock if no
#                        # server answers; applies to Session.live() and
#                        # Session.embed(); render/nrt stay wall-clock.
# transport = "tcp"      # command carrier: "tcp" (default), "udp" or "ws"

[gui]                    # the GUI host
host_port = 57210        # port for the host's script-facing front (UDP + TCP)
# tcp = true             # the front's TCP leg (on by default at host_port):
#                        # false disables it, a port number moves it, and a
#                        # string binds it ("0.0.0.0:57210")
# ws = true              # the front's WebSocket leg (off by default): true for
#                        # host_port + 10 (57220), a port number, or a bind
#                        # string — the same toggle as the server's
# max_frame = 16777216   # largest OSC frame on the stream legs (TCP and
#                        # WebSocket), in bytes
# server = "127.0.0.1:57110"  # also attach the client leg to this audio server
# shm = "/clausters"          # map this segment for meters/scopes
# data_dir = "/path"          # GuiDef store location
# font = "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"
#                             # the typeface to draw text with, on a host built
#                             # with a rasterizer (its `font-atlas` feature)
# follow_block = 0.0          # seconds of recorded audio a picture waits for
#                             # before it re-reads its summary. 0 (the default)
#                             # follows every frame; larger is cheaper and
#                             # choppier. Neither the sound nor a playhead
#                             # reads it
# motion = true               # what opens over a window (a list, a tip, a
#                             # card, a dialog) fades in and grows over 100 ms;
#                             # false draws it at once (--no-motion)

[gui.theme]              # color-role overrides for the host's look (optional)
# accent = "#ff8c40"     # each entry is role = "#rrggbb" or "#rrggbbaa"; the
# text = "#e8e8ec"       # table is partial — unlisted roles keep the default
# field = "#20222a"      # theme. Role names are the host's Theme fields
#                        # (accent, text, field, background, selection, ...);
#                        # an unknown role warns and is skipped, never fatal
# [gui.theme.editor]     # an application's own, by the names the keys have
# look = "light"         # (audio, multitrack, notes, score, editor)
# [gui.theme.light]      # the colors of one look alone; dark, the other
# playhead = "#b45309"

[gui.metrics]            # size-role overrides for the host's sizing (optional)
# scale = 1.2            # the density: one multiplier regenerating the whole
#                        # table (above 1 roomier)
# pad = 6                # each entry is role = number, in logical pixels (glyph
# gap = 8                # scales for the text roles); the table is partial —
# control_h = 26         # unlisted roles keep their generated default. Role
#                        # names are the host's Metrics fields (pad, gap,
#                        # margin, control_h, track_thick, header_w, ruler_h,
#                        # point_radius, hit_slop, text_scale, caption_scale,
#                        # ...); an unknown role or an unusable number warns and
#                        # is skipped, never fatal

[gui.keys]               # key bindings (optional): verb = chord or [chords]
# split = "S"            # a verb the host performs, moved to another key
# redo = ["Ctrl+Shift+Z", "Ctrl+Y"]
# quantize = []          # [] unbinds; the table is partial — unlisted verbs
# export = "Ctrl+E"      # keep their defaults. A name the host does not
#                        # perform is the application's: its key reports it
#                        # to the window's owner. An unreadable chord warns and
#                        # is skipped, never fatal

[standalone]             # the self-contained app (GUI + embedded server)
gui = "drone"            # the saved GuiDef to open when --standalone has no name
boot = true              # run the GuiDef's boot messages and boot.json preset
# data_dir = "/path"     # bundle location
```

The `tcp`, `ws` and `midi` keys are toggles that may also carry a value:
`true` enables the transport at the program's default port or name, `false`
disables it, and a number (or, for `midi`, a string) enables it at that specific
port or name. `midi` also takes a list of names, one for each input port, or how
many there are, up to 16; they are the ones the server has until it ends, and a
binding counts their channels on, 16 to a port. TCP (at the base port, alongside UDP) and the MIDI input port are
**on by default**, so `true` is their implicit state and `false` (or `--no-tcp`,
`--no-midi`) is the meaningful override.

A transport key may also carry the **bind** its flag takes, as a string:
`tcp = "0.0.0.0:57110"`, `ws = "0.0.0.0"` (the port still follows the base),
`tcp = "[::1]:57110"`. Every carrier binds **loopback** until one of these says
otherwise — asking for a transport is not asking for the network — and the same
`[addr:]port` spelling is what `--udp`, `--tcp` and `--ws` accept on the command
line.

`port` is the **base** the others are measured from: UDP binds it, TCP follows
it and WebSocket sits ten above, so moving one number moves the whole server and
several run side by side, one per port. A transport that should sit somewhere
else says so with its own key (or `--udp`/`--tcp`/`--ws` on the command line);
UDP is the one that cannot be turned off, since it is the door a client probes
to find the server at all, and it binds loopback like the rest until `--udp`
names an address. The MIDI port's default name follows too — a
server off 57110 opens `clausters:<port>` rather than a second `clausters`.

## Per-program use

- **Server** — the `[server]` section supplies the defaults for every flag of
  `clausters` (`--port`, `--workers`, `--sample-rate`, `--audio-buses`,
  `--control-buses`, `--taps`, `--tap-frames`, `--tcp`/`--no-tcp`, `--ws`,
  `--max-frame`, `--max-stream-buses`, `--max-clients`, `--midi`/`--no-midi`,
  `--shm`,
  `--data-dir`,
  `--no-persist`). A flag on the command line overrides the file. `--udp` has no
  key of its own: in a file, write the base in `port` and give `tcp` a number.
- **GUI host** — the `[gui]` section supplies the defaults for `clausters-gui`
  (`--port`, `--tcp`/`--no-tcp`, `--ws`, `--max-frame`, `--server`, `--shm`,
  `--data-dir`, `--headless`, `--no-motion`); the `[standalone]`
  section supplies the standalone launch. The `[gui.theme]` table restyles the
  host's color roles; `--theme <path>` starts the host in a [theme's
  file](gui-protocol.md#a-theme-is-a-file) — its colors, its sizes, what differs
  by look — under it, so a look can be shared as one file and corrected in the
  section. The files of the `themes` folder beside the configuration are listed
  in the Theme menu of every window. Both are partial overlays over the
  look in force, a sub-table (`[gui.theme.editor]`) is one application's, and the
  same table goes on cascading over the wire: a GuiDef container may scope a
  further overlay to its subtree (a **theme group**, the `theme` prop) and any
  widget may re-seed its accent with the `color` prop — see [the GUI
  protocol](gui-protocol.md). A color reaches the screen **as written**: the
  host draws into a plain (non-sRGB) surface in a window and in every browser,
  so `#3dc770` is those three bytes on screen everywhere, and a blend or a
  gradient between two colors is taken on the written values. The
  `[gui.metrics]` table is the sizing
  counterpart: the same partial-overlay semantics over the host's **size roles**
  (spacings, control thicknesses, the chrome strips, the text scales), whose
  defaults are one compact scale around a line of control of 18 pixels. Its
  reserved `scale` key is the whole density surface — one multiplier
  regenerating the table, with nothing to set per widget; an application may
  have its own (`[gui.metrics.audio]`). Its numbers are
  **logical** pixels, like the wire's own: each window resolves the table to its
  display's physical pixels once, when its scale changes.
  The `[gui.keys]` table binds the host's keys the same way: `verb = "chord"`
  or a list of chords, partial over the defaults (Ctrl+Z, Space, `q`, `e`, …),
  where `Ctrl` is the platform's command key (Command on a Mac),
  and `--keys <path>` lays a free-standing file of the same table over it. A
  verb the host does not perform is the application's, so a program with no
  menu at all gives its commands keys by naming them here; the verbs, their
  defaults and the order a key reaches them are in [the GUI
  protocol](gui-protocol.md) ("The keys are a table").
  `clausters-gui --standalone` with no
  name opens `[standalone].gui`. A `--config <path>` flag reads one specific file
  instead of the user+project chain.
- **Python client** — the `[client]` section provides the defaults for
  `Session.live()` / `Server` (`host`, `port`, `latency`, `transport`, `clock`);
  the `[server]` section provides the `ServerOptions` defaults (`audio_buses`,
  `control_buses`, `sample_rate`). `clock` picks a real-time session's
  default timebase (`Session.live()` and `Session.embed()` alike) — `"sample"`
  anchors to the server's sample clock, `"monotonic"` keeps wall-clock timetags
  (offline stays wall-clock). See the Python client's own documentation.

## The standalone app

With a bundle saved under a data directory (a GuiDef plus its SynthDefs,
GraphDefs, FaustDefs and an optional `boot.json`), the GUI can launch the whole
thing with no language interpreter:

```sh
clausters-gui --standalone --data-dir /path/to/data
```

The embedded audio server loads the data directory's defs and `boot.json`, the
GuiDef's own `boot` messages run, and its window opens. Set `[standalone].gui` so
the name can be omitted, and `[standalone].data_dir` so `--data-dir` can be too —
then the launch is just `clausters-gui --standalone`.
