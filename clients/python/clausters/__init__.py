"""Clausters Python client.

A high-level client for the Clausters audio server, ported selectively from
SuperCollider's class library (sc3). It covers both of the server's def
formats as peers: FaustDefs and UGen-graph SynthDefs.

What the top level holds is what you name while playing: the free
verbs (``play``, ``render``, ``plot``, ``scope``, ``edit``, ``open_app``), the three hosts (`Session`,
`Server`, `GuiHost`), the server's resources, the three def formats, the
timing types, the handful of grid and unit conversions beside them (``bar``,
``beat_in_bar``, ``quant_delay``, ``secs_to_samples``, ``samples_to_secs``,
``timecode``, ``timecode_secs``),
and the layer modules themselves. Everything enumerative -- the UGen and
signal callables, the value patterns, the GUI widgets, the sixty-odd numeric
builtins -- is named through its module (``defs.sine``, ``seq.pbind``,
``gui.knob``, ``builtins.midicps``): there are too many of them for a flat
namespace to stay readable. ``builtins`` is one of those modules and is named
at the top level for that reason -- it is `clausters.builtins`, which shadows
nothing, and not Python's own. The transports and the
process launchers are named through theirs (`clausters.ipc`,
`clausters.launch`), because you reach them as a return value or an argument
of the layer above, not by instantiating them.

The layers:

- `clausters.ipc` -- the low-level local transports (embedded server, shared
  memory, offline render), reached through `Session.embedded` and
  ``Server.shm`` rather than built by hand. The top-level ``render`` is the
  dispatching verb (`clausters.render`), whose ``bytes`` branch is exactly
  `clausters.ipc.render`.
- `clausters.log` -- what the client did, said out loud: every command sent to
  the audio server and to the GUI host, every reply, and the editing path's own
  joints. Silent unless asked (`clausters.log.watch`, or ``CLAUSTERS_LOG=1``),
  because the library is one half of a conversation and a traceback says
  nothing about the other half.
- `clausters._native` -- the ctypes binding over the shared native core
  (``clausters-ffi``): builtins, seeded white noise and clock/sample math, all
  matching the server by construction.
- `clausters.base` -- the server-agnostic base layer: builtins, absobject,
  stream, clock, netaddr, the OSC/MIDI destination interfaces and the OSC wire
  encoder.
- `clausters.seq` -- the sequencing layer: events, value patterns and ``pbind``,
  the event-stream player, and timelines that play themselves. `Event`,
  `rest`, `Timeline` and `EventSequence` are re-exported here; the ``P*`` patterns
  are not, and stay under `clausters.seq`.
- `clausters.defs` -- the definition layer and server resources: the
  ``signals``/`FaustDef` pair, the UGen-graph ``ugens``/`SynthDef` pair, the
  node/bus/buffer handles and the `Server`. Its core names -- `Server`,
  `ServerOptions`, `Synth`, `Voices`, `Group`, `AddAction`, `SynthDef`, `FaustDef`,
  `GraphDef`, `Bus`, `Buffer` -- are re-exported here; the UGen and signal
  callables are not, and stay under `clausters.defs`.
- `clausters.data` -- what the server keeps *sending*, because what is being
  watched changes faster than anything could ask: control buses
  (`clausters.data.BusStream`), an audio bus's samples
  (`clausters.data.TapStream`) and a take as it records
  (`clausters.data.RecordingStream`). The GUI host reads the same three paths
  itself; this is them opened to the script.
- `clausters.form` -- a **frozen** algebra of elements
  over the sequencing/def layers, for composing at any granularity.
- `clausters.notation` -- the symbolic score: notation as MEI, read, edited,
  written and engraved with no window.
- `clausters.segments` -- a **window onto contents** and a run of windows read
  as one: what a join assembles and a split takes apart, over samples
  (`BufferSegments`) or over a timeline of events (`NoteSegments`). A window is
  about the contents, not about where they sit in time, which is why it is
  here and not in the document.
- `clausters.responders` -- `OscFunc`/`MidiFunc`, callbacks on incoming OSC
  replies and live MIDI.
- `clausters.gui` -- the `GuiHost` and GuiDef building for the Clausters GUI
  host. The host is re-exported here; the widget callables are not.
- `clausters.play` -- the free-standing `play`, one verb for every playable,
  resolved against the ambient session.
- `clausters.render` -- the free-standing `render`, one verb for the change
  of state to sound: scores, defs and bare expressions, `clausters.form`
  elements, timelines, patterns and routines, bounced offline to samples or
  a WAV (or delegated to a live destination).
- `clausters.plot` / `clausters.scope` -- the free-standing visual verbs: one
  window per call on the ambient GUI host, for a rendered signal (`plot`) or
  a live bus through the server's audio taps (`scope`).
- ``edit`` / ``open_app`` -- the free-standing editing verbs, from
  `clausters.gui.editing`: a structure's view in an editor of its kind
  (``edit``), or the application with its menu bar, toolbar and status line
  (``open_app``), on the ambient GUI host.
- `clausters.session` -- `Session`, an explicit isolated environment; and the
  default session (`default_session`) it falls back to.
- `clausters.launch` -- launching and owning the server and GUI processes.
  You drive these through `Session.live` / `Session.gui` and `Server.boot` /
  ``GuiHost.boot``, which own the processes and read their choices back
  (``Server.shm`` is the segment ``shm="auto"`` picked).
- `clausters.config` -- the shared TOML configuration, read-only.
"""

from . import _native as _native  # the binding, loaded with the package
from . import log as log        # noqa: F401 -- arms CLAUSTERS_LOG on import
from . import (base, data, defs, document, errors, form, gui, ipc, launch,
               notation, segments, seq)
from .base import builtins
from .errors import ClaustersError
from .base.clock import TempoClock
from .base.time import (
    TempoMap,
    bar,
    beat_in_bar,
    quant_delay,
    samples_to_secs,
    secs_to_samples,
    timecode,
    timecode_secs,
)
from .base.main import default_session, main
from .base.rand import (
    Rng, betarand, bilinrand, cauchy, choose, coin, current_rng, exprand, gauss,
    hprand, irand, irand2, irrand, linrand, lprand, meanrand, poisson, rand,
    rand2, rrand, scramble, seed, spawn_rng, sputter, sum3rand, tablerand,
    wchoose,
)
from .base.stream import Routine
from .responders import MidiFunc, OscFunc, midifunc, oscfunc
from .seq.event import Event, rest
from .seq.timeline import Timeline
from .seq.sequence import EventSequence
from .defs import (
    AddAction,
    Buffer,
    Bus,
    FaustDef,
    Plugin,
    PluginCatalog,
    PluginDef,
    GraphDef,
    Group,
    Server,
    ServerOptions,
    Synth,
    SynthDef,
    Voices,
)
from .gui import GuiHost, app_windows, edit, open_app
from .panic import panic
from .play import play
from .plot import plot
from .project import Project
from .render import render
from .scope import scope
from .session import Session
from .soundfile import SoundFile

__all__ = [
    # the layers, for the names too many to spell out flat: the UGen and
    # signal callables (defs), the value patterns (seq), the widgets (gui) --
    # and the transports and process launchers (ipc, launch), which you reach
    # through Session and Server rather than by instantiating them.
    "base",
    "builtins",
    "data",
    "defs",
    "document",
    "errors",
    "form",
    "gui",
    "ipc",
    "launch",
    "log",
    "notation",
    "segments",
    "seq",
    # the hosts
    "Session",
    "Server",
    "ServerOptions",
    "GuiHost",
    "default_session",
    "main",
    # the work folder a program is in
    "Project",
    # the server's resources: nodes, definitions, buses, buffers
    "Synth",
    "Voices",
    "Group",
    "AddAction",
    "SynthDef",
    "FaustDef",
    "Plugin",
    "PluginCatalog",
    "PluginDef",
    "GraphDef",
    "Bus",
    "Buffer",
    # time
    "TempoClock",
    "TempoMap",
    "bar",
    "beat_in_bar",
    "quant_delay",
    "secs_to_samples",
    "samples_to_secs",
    "timecode",
    "timecode_secs",
    "Routine",
    "Event",
    "rest",
    "Timeline",
    "EventSequence",
    # the free verbs
    "play",
    "panic",
    "render",
    "plot",
    "scope",
    "edit",
    "open_app",
    "app_windows",
    # audio files on the client side
    "SoundFile",
    # incoming OSC and MIDI
    "OscFunc",
    "MidiFunc",
    "oscfunc",
    "midifunc",
    # the random context (one seedable source: `seed(n)` on the default
    # session, or `session.seed(n)` on a named one, and these draws from
    # whichever stream the context says, named as sclang names them)
    "Rng",
    "seed",
    "current_rng",
    "spawn_rng",
    "rand",
    "rand2",
    "rrand",
    "exprand",
    "linrand",
    "bilinrand",
    "sum3rand",
    "coin",
    "gauss",
    "irand",
    "irand2",
    "irrand",
    "choose",
    "wchoose",
    "tablerand",
    "scramble",
    "sputter",
    "lprand",
    "hprand",
    "meanrand",
    "betarand",
    "cauchy",
    "poisson",
    # the root of every error this package raises; the leaves are in `errors`
    "ClaustersError",
]
