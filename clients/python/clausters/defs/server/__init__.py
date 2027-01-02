"""Server facade: the running Clausters server, its resources and comms.

This is the **server-application** side of the client: it owns the
**communication interface** (RT over UDP by default; an ``OscNrtInterface`` for
offline; shared-memory/embed would be further interfaces), the client-side
resource allocators (`node`/`bus`/`buffer`), builds the OSC and
handles the async replies (``/done`` / ``/fail``) and notifications.

Timing is **not** here and not in the clock-as-sender: the clock
(`clausters.base.clock.TempoClock`) only schedules and tells time; the
Server emits, reading the logical time from the clock of the routine in flight.
A routine sequences events by calling `send_bundle`; swapping the
Server's interface retargets every routine from live RT to an NRT score without
touching clock or routine.

Where things live: this module holds the `Server` itself -- the interface, the
allocators, the raw OSC paths and the server's own lifecycle. Beside it,
`options` (the configuration it is booted with and the configuration it
reports), `queries` (what a running server holds), `transport` (the shared beat
grid), `streams` (the subscriptions the server pushes) and `midi` (what the
server's MIDI plays).
"""

import json
import time
from dataclasses import replace
from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:                       # `render` returns one; importing it at
    from ...render import RenderStats   # runtime would close an import cycle

from ... import _native
from ..._paths import sent
from ...config import client_config
from ...log import log as _package_log
from ...base import _osclib
from ...errors import CommandError, ReplyTimeout, ServerError
from ...base.main import main
from ...base.moment import Moment
from ...base.netaddr import NetAddr
from ...base._oscinterface import (OscNrtInterface, OscTcpInterface, OscUdpInterface,
                                   OscWsInterface)
from ...base.timebase import LogicalTimebase, SampleClockTimebase

#: What this client sent the audio server and what came back
#: (`clausters.log`). Silent unless asked.
log = _package_log.getChild("server")
from ..bus import AudioBusAllocator, ControlBusAllocator, EventBusAllocator
from ..buffer import BufferAllocator
from ..node import NodeIdAllocator, ROOT_NODE_ID
from ...base.ids import WHOLE as WHOLE_SHARE, IdShare
from .options import (
    DEFAULT_AUDIO_BUSES,
    DEFAULT_CONTROL_BUSES,
    DEFAULT_EVENT_BUSES,
    DEFAULT_MAX_BUFFERS,
    DEFAULT_MAX_GRAPH_CHILDREN,
    DEFAULT_MAX_NODES,
    DEFAULT_MAX_UGEN_INPUTS,
    DEFAULT_SAMPLE_RATE,
    DEFAULT_TAPS,
    DEFAULT_TAP_FRAMES,
    DEFAULT_TRANSPORTS,
    Load,
    Profile,
    ProfileRow,
    ServerInfo,
    ServerStatus,
    ServerOptions,
    _profile_difference,
    format_load,
    format_profile,
)
from .midi import MidiBinding, ServerMidi
from .recording import ServerRecording
from .queries import ServerQueries
from .streams import ServerStreams
from .transport import ServerTransport, Transport

# The package's public surface: `Server` plus what its configuration is made
# of. The names re-exported here are the ones the module answered to before it
# became a package, so `from clausters.defs.server import ...` is unchanged.
__all__ = [
    "Server",
    "Load",
    "format_load",
    "Profile",
    "ProfileRow",
    "format_profile",
    "ServerInfo",
    "ServerStatus",
    "ServerOptions",
    "MidiBinding",
    "ServerMidi",
    "ServerQueries",
    "ServerStreams",
    "ServerTransport",
    "Transport",
    "DEFAULT_AUDIO_BUSES",
    "DEFAULT_CONTROL_BUSES",
    "DEFAULT_SAMPLE_RATE",
    "DEFAULT_MAX_NODES",
    "DEFAULT_MAX_BUFFERS",
    "DEFAULT_MAX_GRAPH_CHILDREN",
    "DEFAULT_MAX_UGEN_INPUTS",
    "DEFAULT_TAPS",
    "DEFAULT_TAP_FRAMES",
    "DEFAULT_TRANSPORTS",
]


def _score_secs(when) -> float:
    """The second of a score a moment falls on.

    A clock's moment is its beat through the map, from the clock's origin on
    the run's `LogicalTimebase`. A clockless one (``send_bundle_after``) is a
    delay from the run's current second: the second the routine sending it was
    woken on, or 0 outside any routine.

    Never before the run's current second: a beat a `TempoClock.locate` has
    left behind wakes late, and a live server plays a past timetag now, so a
    score places it now too."""
    clock = when.clock
    if clock is None:
        running = getattr(main.current_routine, "clock", None)
        tb = getattr(running, "timebase", None)
        return (tb.now() if isinstance(tb, LogicalTimebase) else 0.0) + when.beat
    tb = clock.timebase
    if not isinstance(tb, LogicalTimebase):
        return when.secs()
    return max((clock.pacing_origin or 0.0) + when.secs(), tb.now())


def _answers(addr: str, reply: str, args) -> bool:
    """Whether a ``/done`` closes **this** command.

    A ``/done`` names the command it is about in its first argument, so one
    that names another command is another request's and is not this wait's to
    take. Anything else -- an ordinary reply address, and ``/fail`` -- is
    matched by address alone, as it always was: an error is **reported to
    whoever is waiting** rather than filtered, which is what lets a batched
    write close on one barrier and still raise (see `Server._barrier`).
    """
    if reply != "/done":
        return True
    named = str(args[0]) if args else ""
    return not named.startswith("/") or named == addr


class Server(ServerQueries, ServerStreams, ServerTransport, ServerMidi, ServerRecording):
    """A handle on a Clausters server: what the client sends through.

    It owns the communication interface and the allocators of the server's
    nodes, buses and buffers, and every command, query and def send goes
    through it. Building one starts nothing: `boot` starts a server and
    attaches to it, `attach` takes a server that is already running, and
    `quit` stops it. Swapping `interface` retargets everything sent through
    the handle, live or into an offline score.

    Args:
        host: the server's address; the config file's ``[client]`` section,
            then ``127.0.0.1``, when not given.
        port: the server's port; the config file, then 57110.
        interface: a communication interface to use instead of building one
            (an offline score's, for instance); `transport` is ignored then.
        latency: seconds added to real-time timetags so events land on time;
            0.1 on a real-time interface and 0.0 on a score by default.
        options: the server's configuration, which sizes the allocators;
            `ServerOptions()` by default.
        transport: ``"tcp"`` (the default), ``"udp"`` or ``"ws"``.
        timeout: seconds a blocking round trip waits for its reply.
        share: the slice of the server's id spaces this handle allocates from,
            when several clients share one server; the whole of them by default.
    """

    def __init__(self, host: "str | None" = None, port: "int | None" = None, interface=None,
                 latency: "float | None" = None, options: "ServerOptions | None" = None,
                 transport: "str | None" = None, timeout: float = 5.0,
                 share=None):
        # An explicit argument wins; otherwise the config file's ``[client]``
        # section provides the default, then the built-in fallback. This is the
        # client end of the same config the server reads.
        cfg = client_config()
        host = host if host is not None else cfg.get("host", "127.0.0.1")
        port = port if port is not None else cfg.get("port", 57110)
        latency = latency if latency is not None else cfg.get("latency", None)
        self.target = NetAddr(host, port)
        #: whether this handle reaches a GUI host's applications' engine
        #: (`on_engine`); set by `clausters.Session.live`.
        self._on_engine = False
        #: the communication interface (RT/TCP by default, NRT/score, ...). The
        #: Server owns it; swapping it is the RT/NRT seam. ``transport`` picks
        #: the default carrier when no explicit ``interface`` is given:
        #: ``"tcp"`` (the command plane -- reliable, and a def or a bulk read is
        #: not bounded by a datagram; the connection opens lazily on first
        #: use), ``"udp"`` (each packet must fit a datagram) or ``"ws"``. UDP
        #: remains the *discovery* protocol: `boot` probes over it before
        #: connecting.
        #: Whether this handle built its own interface, and may therefore have
        #: a process behind it that `boot` can start.
        self._own_carrier = interface is None
        #: The carrier, whichever the transport made it: what a score or a
        #: socket alone has is asked of it by whoever knows which it is.
        self.interface: Any
        if interface is not None:
            self.interface = interface
        else:
            transport = transport if transport is not None else cfg.get("transport", "tcp")
            if transport == "tcp":
                # Not started here: it connects on first send, so a handle may
                # be built before (or without) a reachable server.
                self.interface = OscTcpInterface(host, port)
            elif transport == "udp":
                self.interface = OscUdpInterface().start()
            elif transport == "ws":
                self.interface = OscWsInterface(host)
            else:
                raise ValueError(f"unknown transport {transport!r} (tcp, udp or ws)")
        #: seconds added to RT timetags so they land in the (near) future,
        #: sample-accurate, instead of "as soon as possible" (scsynth latency).
        #: When neither the argument nor the config sets it, the default is
        #: transport-aware: a real-time interface (UDP/TCP/WS/embed, all
        #: wall-clock timetagged) gets 0.1 s of lead so events land on time
        #: instead of late, while an NRT/score interface keeps 0.0 (an offline
        #: score has no real deadline).
        if latency is None:
            latency = 0.0 if getattr(self.interface, "time_mode", None) == "score" else 0.1
        self.latency = latency
        #: seconds a blocking round trip waits for its reply before raising
        #: `clausters.errors.ReplyTimeout`. Every query, every ``wait=True``
        #: command and every barrier reads it, so a slow machine (or a
        #: deliberately impatient script) is one assignment away rather than an
        #: argument repeated at each call site. A ``timeout=`` argument still
        #: wins wherever one is passed.
        self.timeout = timeout
        #: the client-owned server configuration; sizes the allocators below so
        #: they never hand out a bus the server does not have. Override it to
        #: match a server launched with `--audio-buses`/`--control-buses`, or
        #: reconcile it from a running server with `query_info`.
        self.options = options if options is not None else ServerOptions()
        # Allocators are registries of the server's finite boot-time resources,
        # sized from the options so client and server agree by construction.
        # The node-id range comes from the shared partition formula
        # (`--max-nodes` scales every range); in score (NRT) mode it is
        # unbounded -- an offline render has no live `/node_end` stream to recycle
        # from, and no real-time bound on ids over the score's length.
        #: which slice of the server's client id space this handle allocates
        #: from -- the whole of it unless a second client shares the server
        #: (`clausters.base.IdShare`). Every space is sliced the same way, so a
        #: handle is one share of everything rather than of one pool.
        self.share = WHOLE_SHARE if share is None else share
        score = getattr(self.interface, "time_mode", "unix") == "score"
        self._build_allocators(score)
        #: the `/node_end` side-channel that returns node ids to the registry
        #: (an `OscReceiver` + `/server_notify`), started lazily by `_ensure_recycler`.
        self._recycler = None
        #: the rate the server said it runs at (`_rate`), once it has.
        self._nominal: "float | None" = None
        #: what sends the curves of the events this server plays (`curves`),
        #: made on first use.
        self._curves = None
        #: the last note id `play_event` gave a note on a node.
        self._last_note = 0
        #: the one sample-clock reader every clock locked to this server shares
        #: (`sample_clock`), built on first use and released by `close`. There
        #: is a single counter to model, so there is a single model of it.
        self._sample_clock = None
        self._sync_counter = 0      # ids for /server_sync -> /server_sync.reply round-trips
        #: the previous `load` reading -- ``(uptime, {(role, index): busy})``
        #: -- so each client differences its own interval out of the server's
        #: cumulative counters instead of resetting a shared window.
        self._last_load: "tuple[float, dict[tuple[str, int], float]] | None" = None
        #: the server's stream-frame ceiling, queried lazily by `_bulk_chunk`.
        self._max_frame: "int | None" = None
        #: the server *process* this handle started and owns (`boot`), if any;
        #: stopped by `close`. ``None`` when attached to a server it did not
        #: start.
        self._process = None

    def boot(self, *, shm="auto", verbose: int = 0, workers: "int | None" = None,
             data_dir=None, project=None, server_args=(),
             ready_timeout: float = 10.0, adopt_default: bool = True) -> "Server":
        """Start the server **this handle is for**, and return ``self``.

        A `Server` is a handle: constructing one runs nothing and reaches
        nothing, which is what makes it cheap to build one before there is
        anything to talk to. This is the verb that brings up what it points at,
        and what that means is the carrier's to say --

        - the default carriers (TCP/UDP/WS) have a process behind them, so this
          spawns the standalone ``clausters`` server and waits until it answers
          -- which it does only once its audio device is sounding, so a note
          played on the next line is placed on a stream already running --
          at **this handle's own address** -- the process is told to bind it, so
          several servers run side by side, one per port;
        - an offline or in-process carrier has nothing to start, and this is a
          no-op rather than an error -- an NRT score is already "up".

        Booting is for a server that is **not there yet**: if something already
        answers on the port, this raises rather than adopting it, because a
        handle that did not start a process must not stop one either. `attach`
        is the verb for a server already running.

        Pair it with `close`, which stops a process this booted. The server's
        *configuration* belongs to the constructor (``options=``), since it
        sizes this handle's allocators too; what belongs here is the launch
        itself.

        Args:
            shm: the shared-memory segment -- ``"auto"`` picks one, a path
                forces it, ``None`` launches without one. Remembered for a GUI
                to map (`shm`).
            verbose: server log verbosity (``1``/``2``/``3`` -> ``-v``/``-vv``/
                ``-vvv``; negative -> ``-q``).
            workers: shortcut for ``options.workers`` (DSP worker threads for
                parallel groups); it wins over a value set there. ``None``
                emits no flag.
            data_dir: the server's ``--data-dir`` for its def store.
            project: the project the server is in: a `clausters.project.Project` or its
                folder, ``False`` for none, ``None`` for the one this program is
                in (`clausters.project.Project.find`).
            server_args: extra CLI tokens, appended last.
            ready_timeout: seconds to wait for the server to answer.
            adopt_default: make this the default session's server when there is
                none, so the free-standing verbs resolve it. A server already
                adopted is not displaced.

        Returns: ``self``, so ``Server(...).boot()`` reads as one expression.
        """
        if not self._own_carrier:
            # an offline or in-process carrier: nothing to start, but a handle
            # closed on one says so rather than seeming to be up again
            check = getattr(self.interface, "check_open", None)
            if check is not None:
                check()
            return self
        from ...launch import ServerProcess

        # The address this handle was built with is the address it keeps, and the
        # process is told to bind it (`--port`). The host is the half that cannot
        # be honored: booting starts a process *here*, so a handle pointing at
        # another machine names a server no boot of ours can produce.
        if self.target.host != ServerProcess.host:
            raise ValueError(
                f"this handle points at {self.target.host}, and booting starts a "
                f"process on this machine ({ServerProcess.host}). Point the handle "
                "at a local port to boot one, or `attach()` to the server already "
                "running there.")
        extra = list(server_args)
        if workers is not None:
            extra = ["--workers", str(workers)] + extra
        # Whatever this handle was connected to is not what is about to be
        # started, and a stream carrier holds a connection that only *looks*
        # alive once its peer is gone (`quit` says the rest). So the new server
        # gets a new connection, whether the old one was stopped from here or
        # died on its own.
        self._drop_connection()
        self._process = ServerProcess(
            self.options, shm=shm, verbose=verbose, port=self.target.port,
            data_dir=data_dir, project=project, extra_args=extra,
            ready_timeout=ready_timeout).start()
        if adopt_default and main.server is None:
            main.server = self
        return self

    def attach(self, *, timeout: float = 0.3, reconcile: bool = True,
               adopt_default: bool = True) -> "Server":
        """Connect this handle to a server **already running** at its address,
        and return ``self``.

        The other half of `boot`, for the server nobody here started: one left
        behind by a client that crashed (still holding the audio device, quite
        possibly still sounding), one launched from a terminal, one another
        process owns. Ownership is the difference, and it runs through the whole
        pair -- this handle did not start the process, so `close` releases the
        connection and leaves the server standing. Stopping it is `quit`, which
        the server obeys over the wire, and cutting only its sound is `free_all`.

        Unlike a bare `Server(...)`, this **verifies**. A handle pointing where
        nobody answers raises here, instead of dropping every later message into
        a UDP void that reports nothing back.

        Args:
            timeout: seconds to wait for the ``/server_status`` probe.
            reconcile: resize this handle's allocators from the server's own
                capacities (`query_info`). Worth leaving on: a server this client
                did not launch may have been booted with other flags, and
                allocators sized from the wrong numbers hand out node ids and
                buses the server does not have.
            adopt_default: make this the default session's server when there is
                none, exactly as `boot` does.

        Returns: ``self``, so ``Server(...).attach()`` reads as one expression.
        """
        from ...launch import server_is_up

        if not self._own_carrier:
            # an offline or in-process carrier: nothing to start, but a handle
            # closed on one says so rather than seeming to be up again
            check = getattr(self.interface, "check_open", None)
            if check is not None:
                check()
            return self
        if not server_is_up(self.target.host, self.target.port, timeout=timeout):
            raise ServerError(
                f"no server answers at {self.target.host}:{self.target.port} -- "
                "`boot()` one there, or point this handle where one is running")
        # The server answering now is not necessarily the one this handle last
        # spoke to, and a stream carrier cannot tell the difference by itself
        # (`quit`). Attaching is a new conversation, so it gets a new
        # connection.
        self._drop_connection()
        if reconcile:
            self.reconcile(timeout=max(timeout, 1.0))
        if adopt_default and main.server is None:
            main.server = self
        return self

    def reconcile(self, timeout: "float | None" = None) -> "Server":
        """Resize this handle's allocators from what the running server reports
        (`query_info`), and return ``self``.

        The constructor sizes them from `options`, which is the client's *own*
        picture of the server -- right by construction for a server this handle
        booted, a guess for any other. This replaces the guess with the answer.
        `attach` calls it for you.
        """
        self._take_info(self.query_info(timeout=timeout))
        self._build_allocators(False)
        return self

    def _take_info(self, info: "ServerInfo") -> None:
        """What the server says it is, as this handle goes by it."""
        self._nominal = info.nominal_sample_rate
        self.options = replace(
            self.options,
            audio_buses=info.audio_buses,
            control_buses=info.control_buses,
            max_nodes=info.max_nodes,
            max_buffers=info.max_buffers,
            max_graph_children=info.max_graph_children,
            max_ugen_inputs=info.max_ugen_inputs,
            taps=info.taps,
            tap_frames=info.tap_frames,
            outputs=info.channels,
            inputs=info.input_channels,
            transports=info.transports,
            event_buses=info.event_buses,
        )

    def _rate(self) -> float:
        """The rate the server runs at: asked once, and what it says it is
        from there on (`_on_notice`), an application's engine being booted
        again at another."""
        self._ensure_recycler()
        self._hear()
        if self._nominal is None:
            self._nominal = float(self.query_info().nominal_sample_rate)
        return self._nominal

    @property
    def shm(self) -> "str | None":
        """The shared-memory segment path of the server this handle `boot`-ed
        or reaches over its ring, or ``None`` (attached over a socket, or
        booted without a segment). A GUI maps this."""
        path = getattr(self.interface, "path", None)
        if path is not None:
            return path
        return getattr(self._process, "shm", None)

    @property
    def on_engine(self) -> bool:
        """Whether this handle reaches **a GUI host's applications' engine**
        (`clausters.Session.live` with ``engine``): the host is then pointed
        at its own engine rather than at an address."""
        return self._on_engine

    # ---- raw OSC: immediate and timed ----

    def _sent(self, path) -> str:
        """``path`` as a command to this server names a file
        (`clausters._paths.sent`)."""
        return sent(path, self.interface, self.target.host)

    def send_msg(self, addr, *args):
        """Send one message. **A message has no time**: in a bundle it would
        carry the immediate timetag, and alone it means exactly that.

        The interface is the same one in real time and offline, and so is this --
        immediate is immediate. Logical time belongs to the **bundle** path:
        `send_bundle`, `Event.play`, and the patterns built on them. So creating
        a node with `send_msg` from inside a routine is an **error**, not
        something that behaves differently offline. Use it for what has no place
        in a timeline: sending defs, allocating buffers, opening the groups a
        session is built on."""
        log.debug("-> %s %s", addr, args)
        self.interface.send_msg(self.target, addr, *args)

    def send_bundle(self, *messages, delay_beats: float = 0.0, clock=None, at=None):
        """Emit a timetagged bundle of ``(addr, *args)`` messages at ``at``
        (default: the ambient `Moment`) plus ``delay_beats``, plus this
        server's `latency`.

        Inside a routine the moment is the routine's **exact logical beat** --
        the yield-accumulated one, not wall-clock now -- so inter-event timing
        stays exact. Outside any routine it is wall-clock now, and the delay
        reads as seconds.

        What this adds to a plain OSC bundle is what belongs to *this* server:
        its `latency`, scheduling by absolute sample when the clock is anchored
        to the server's own, and accumulating into a score offline. For any
        other application, `clausters.base.OscDestination` sends standard
        bundles with the same logical timing."""
        when = (at if at is not None else Moment.current(clock)).at(delay_beats)
        log.debug("-> bundle at beat %s: %s", getattr(when, "beat", when),
                  [m[0] if m else m for m in messages])
        self._send_at(when, messages)

    def _send_at(self, when, messages, *, keep: bool = True, pin=None):
        """`send_bundle` at the moment ``when``, already resolved. ``keep``
        is whether a transport's player is told what was queued: it keeps the
        bundles of a pass to send back the releases of what sounds on a
        re-cue, and the values of a curve are none of those. ``pin`` is the
        wall-clock instant a clockless moment counts from, read once by a
        caller that sends several bundles about one thing -- a note, its
        release and its curves -- so they keep their distances to the sample
        rather than to however long the code between them took."""
        axis = getattr(when.clock, "sched_axis", None)
        if axis is not None:
            # The moment's clock names the **transport** axis: a timeline
            # playing on a server transport stamps every bundle on the
            # transport clock, so a pause freezes the queue with the souce and
            # a locate clears it (`sched_clear("transport")`). It is asked
            # first because it is the one axis a caller states outright.
            sample = axis(when.secs() + self.latency)
            self._send_sched_transport(sample, messages,
                                       getattr(when.clock, "sched_transport", 0))
            # The player keeps what it queued: a re-cue clears the queue and
            # sends back the releases of the nodes already sounding.
            kept = getattr(when.clock, "sched_keep", None) if keep else None
            if kept is not None:
                kept(sample, messages)
            return

        if getattr(self.interface, "time_mode", "unix") == "score":
            # NRT: seconds of the run's logical time -- the moment's beat put
            # through its clock, from that clock's origin on that time.
            secs = _score_secs(when) if pin is None else float(pin) + when.secs()
            self.interface.send_bundle(self.target, secs, *messages)
            return

        timebase = getattr(when.clock, "timebase", None)
        if isinstance(timebase, SampleClockTimebase):
            # Anchored to the server's sample clock: schedule by absolute sample,
            # drift-free and sample-accurate, via /sched_at. The seconds->sample
            # rounding is the core's (shared with the server).
            origin = when.clock.pacing_origin or 0.0  # seconds in the sample timebase
            sample = timebase.sample_at(origin + when.secs() + self.latency)
            self._send_sched(sample, messages)
        else:
            # Wall clock: an NTP-timetagged bundle.
            instant = when.instant() if pin is None else float(pin) + when.secs()
            self.interface.send_bundle(self.target, instant + self.latency, *messages)

    def play_event(self, event):
        """Play an `Event` as OSC: a note as `/synth_new` then `/node_free` (or
        `gate 0`) after the sustain, an ``"osc"`` event as its message. The OSC
        side of the double dispatch -- a MIDI destination renders the same event
        as note on/off. Returns the synth node id (or None for a rest or a
        message). A ``"midi"`` event is refused: it has no OSC spelling.

        Release is by ``gate 0`` when the event sets ``has_gate`` **or** the
        instrument is the built-in ``"default"`` (which carries a gated,
        self-freeing envelope); otherwise it is a direct ``/node_free``.

        One timing path, whatever the context. Both messages go out as
        timetagged bundles at the ambient `Moment`: inside a routine that is
        its exact logical beat, so a sequence stays sample-tight; outside any
        clock it is wall-clock now, and the sustain reads as seconds
        (tempo 1.0) -- so a bare ``Event().play()`` sounds now and frees itself
        without a `TempoClock`."""
        kind = event.get("type", "note")
        if kind == "rest":
            return None
        if kind == "osc":
            self.send_bundle((event["addr"], *(event.get("args") or ())))
            return None
        if kind == "midi":
            raise ValueError("a midi event plays on a MIDI destination (a MidiServer), "
                             "not on one that carries OSC")
        keys = event.keys_data()
        if isinstance(keys.get("instrument"), dict):
            return self._play_node_note(event, keys)
        # A note of a voice that `continues` a node sets it rather than starting
        # one (`clausters.seq.patterns.eventpatterns.pvoice`).
        continued = event.get("continues")
        node_id = int(continued) if continued is not None else self._node_id()
        # The messages are the core's render of the event, so every client
        # starts and ends a note with the same ones.
        synth = _native.event_synth(keys, node_id)
        when = Moment.current()
        # Outside any clock the wall is read once, for the note, its release
        # and its curves alike.
        pin = self.curves.wall() if when.clock is None else None
        # **Its curves' first values go in the bundle that makes it**, so a
        # control a curve drives never sounds the value the event was written
        # with; the rest follow from the emitter, a stretch at a time.
        first = self.curves.note(node_id, when, event, synth["sustain"], pin)
        start = _native.tagged_message(synth["start"])
        log.debug("-> note at beat %s: %s", when.beat, start[:3])
        self._send_at(when, (start, *first), pin=pin)
        # A `held` note has no release: the next note of its voice continues it.
        if synth["release"]:
            self._send_at(when.at(synth["sustain"]),
                          (_native.tagged_message(synth["release"]),), pin=pin)
        self.curves.follow(node_id)
        return node_id

    def _play_node_note(self, event, keys) -> int:
        """A note whose instrument is a node (``{"node": id}``, a `Voices`
        node or a plugin's): its note-on given to that node, identified by a
        note id of this handle's, and its note-off at its sustain -- the
        core's render, as for a synth. The id is written on the event as
        ``note_id``, which is what a voice's next note joins and what `free`
        and `release` end; the node is returned."""
        if event.get("automation"):
            raise ValueError("a note on a node carries no curves: a curve sets a control "
                             "of a synth, and the node's voices are not one")
        self._last_note = self._last_note % 0x7FFFFFFF + 1
        note_id = self._last_note
        rendered = _native.event_node_note(keys, note_id)
        when = Moment.current()
        pin = self.curves.wall() if when.clock is None else None
        self._send_at(when, (_native.tagged_message(rendered["start"]),), pin=pin)
        if rendered["release"]:
            self._send_at(when.at(rendered["sustain"]),
                          (_native.tagged_message(rendered["release"]),), pin=pin)
        event["note_id"] = note_id
        return int(keys["instrument"]["node"])

    def bus_event(self, bus: int, *events: dict):
        """Write events on event bus ``bus`` (``/bus_event``): whatever reads
        it -- a `clausters.defs.Voices` node or a plugin's node whose
        ``notes`` names it -- plays them. Each event is a dict:
        ``{"kind": "note_on", "channel": 0, "key": 60, "velocity": 0.8,
        "note_id": 1}``, then ``note_off``, ``choke``, ``expression``,
        ``controller``, ``bend``, ``pressure`` and ``program``; a note-on that
        ``joins`` a sounding note's id goes on in its voice.
        They go out at the ambient moment, so inside a routine at its logical
        beat. Returns ``self``."""
        payload = events[0] if len(events) == 1 else list(events)
        self.send_bundle(("/bus_event", int(bus), json.dumps(payload)))
        return self

    @property
    def curves(self):
        """**What sends the curves of the events this server plays** -- a
        `clausters.seq.curves.CurveEmitter`, made on first use. `play_event`
        hands it every note and `play_automation` a channel's curve; a script
        reads nothing off it."""
        if self._curves is None:
            from ...seq.curves import CurveEmitter

            self._curves = CurveEmitter(self)
        return self._curves

    def play_automation(self, curve):
        """Play a `clausters.document.Automation` as **a channel's curve**:
        from now on it sets the control it names (``{"control": "amp"}``, or
        ``{"bend": True}`` for the pitch) on the notes of its channel
        (``"channel"`` in its target, counted from 0; without it, every
        channel) -- those sounding and those to come -- and holds its last
        value past its end. Its points are in beats from the moment it is
        played.

        A note's own curve over the same control wins, and a bend adds to the
        note's own. It reaches the notes played on **the clock it is played
        on**: inside a routine that is the routine's clock, and outside any
        the default one, the clock a pattern plays on.

        Returns what `clausters.seq.curves.CurveEmitter.stop` takes;
        `clausters.document.Automation.stop` is the door a script uses."""
        when = Moment.current()
        if when.clock is None:
            clock = main.play_clock()
            when = Moment(clock, clock.beats())
        written = curve.write()
        return self.curves.play(written.get("target"),
                                written.get("points") or (), when)

    def send_bundle_after(self, delay_secs: float, *messages):
        """Emit a timetagged bundle of ``(addr, *args)`` messages at wall-clock
        now + ``delay_secs`` (+ `latency`), ignoring whatever clock is in
        flight -- the **clockless** entry point to `send_bundle`, for a delay
        that is a duration in seconds rather than a position in the music. In
        score (NRT) mode the delay is seconds from the render start."""
        self.send_bundle(*messages, at=Moment(None, delay_secs))

    def _send_sched(self, sample: int, messages):
        inner = _osclib.immediate_bundle(*[_osclib.message(*m) for m in messages])
        self.send_msg("/sched_at", _osclib.Int64(sample), inner)

    def _send_sched_transport(self, sample: int, messages, transport: int = 0):
        """`/sched_atTransport` without waiting for its ``/done``: a plan is
        many bundles, and a round trip each would pace the planning by the
        network (`sched_at_transport` is the waiting spelling)."""
        inner = _osclib.immediate_bundle(*[_osclib.message(*m) for m in messages])
        self.send_msg("/sched_atTransport", int(transport), _osclib.Int64(int(sample)), inner)

    def sched_clear(self, axis: "str | None" = None, transport: "int | None" = None):
        """Drop what is queued: with no ``axis`` every pending timed bundle on
        this server (``/sched_clear``, the panic button), and with
        ``axis="transport"`` **one transport's queue alone** -- ``transport``,
        or this handle's own (0 on a server, see `transport_at`).

        The scoped form is what re-cueing after a locate needs: a transport's
        clock does not jump, so bundles queued for the position that was left
        would sound at it, while the bare form would take every other client's
        score with them. Returns ``self``."""
        if axis is None:
            self.send_msg("/sched_clear")
        elif axis == "transport":
            which = self.transport_id if transport is None else int(transport)
            self.send_msg("/sched_clear", "transport", which)
        else:
            raise ValueError(f'sched_clear: axis is None or "transport", not {axis!r}')
        return self

    def request(self, addr, *args, timeout: "float | None" = None, expect=None, match=None):
        """Sends a message and returns the first matching reply ``(addr, args)``
        (RT only; the interface must reply). ``expect`` filters reply addresses,
        and ``match``, a predicate over a reply's arguments, filters the replies
        ``expect`` lets through -- for an answer whose address other messages
        share, like the transport pushes.

        This and `_request_batch` are the two places a ``timeout`` is finally
        read, which is why they are the only two that resolve ``None`` against
        the handle's `timeout` -- everything above just passes the argument down
        untouched."""
        timeout = self.timeout if timeout is None else timeout
        self.send_msg(addr, *args)
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            packet = self.interface.recv(timeout)
            if packet is None:
                continue
            raddr, rargs = _osclib.decode(packet)
            log.debug("<- %s %s", raddr, rargs)
            if raddr == "/fail" and expect is not None and "/fail" not in expect \
                    and rargs and str(rargs[0]) == addr:
                # **A refused query is an error, not a silence**: the server
                # said why, and waiting out the timeout would only lose it.
                raise CommandError(f"{addr} failed: {rargs[1] if len(rargs) > 1 else rargs}")
            if expect is not None and raddr in expect and not _answers(addr, raddr, rargs):
                # Somebody else's completion. A ``/done`` names the command it
                # closes, and taking one that names another is how a wait
                # returns before its own command ran -- a buffer written into
                # before the alloc that was still in flight, and no error
                # anywhere to say why.
                continue
            if expect is not None and raddr in expect and raddr not in ("/done", "/fail") \
                    and match is not None and not match(rargs):
                continue
            if expect is None or raddr in expect:
                return raddr, rargs
            self._overhear(raddr, rargs)
        raise ReplyTimeout(f"no reply to {addr}")

    def _request_batch(self, addr, *args, reply: str, timeout: "float | None" = None):
        """Sends `addr` and collects every `reply` message until the batch's
        ``/done`` terminator (the shape the introspection queries use, whose
        result is a variable number of messages). Returns a list of arg lists.

        Blocking, RT only -- like every query here, never call it from a
        routine."""
        timeout = self.timeout if timeout is None else timeout
        self.send_msg(addr, *args)
        out = []
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            packet = self.interface.recv(timeout)
            if packet is None:
                continue
            raddr, rargs = _osclib.decode(packet)
            log.debug("<- %s %s", raddr, rargs)
            if raddr == "/done" and rargs and str(rargs[0]) == addr:
                return out
            if raddr == "/fail" and rargs and str(rargs[0]) == addr:
                raise CommandError(f"{addr} failed: {rargs}")
            if raddr == reply:
                out.append(rargs)
            else:
                self._overhear(raddr, rargs)
        raise ReplyTimeout(f"no reply to {addr}")


    # ---- definitions ----

    def free_def(self, *names: str):
        """Removes defs from the server's def table by name (``/def_free``).

        A def is not freed by itself: in use it is *overwritten* by sending
        another under the same name. This is the table's own command, for
        reclaiming what a session no longer names."""
        self.send_msg("/def_free", *names)

    # ---- nodes ----

    def _node_id(self) -> int:
        """A free node id from the registry, with the recycling side-channel
        up: every id stays tracked until its ``/node_end`` returns it to the
        pool, so the client range never exhausts while nodes keep dying."""
        self._ensure_recycler()
        self._hear()
        return self.nodes.alloc()

    def split_share(self) -> "IdShare":
        """**Splits this handle's id share with a second client** and returns
        the half the other client takes.

        What a launcher does when it starts a client that allocates on this
        server too -- `clausters.Session.gui` gives the GUI host its half with
        ``--id-share``. This handle keeps the first half of its share of every
        space (node ids, buses, buffers) and every id it already holds keeps
        its number; the other client takes the second half.

        Raises:
            ValueError: when something this handle holds lies in the half it
                gives away, which would be a collision; nothing changes then.
        """
        index, of = 2 * self.share.index, 2 * self.share.of
        self.ids.narrow(index, of)
        self.share = IdShare(index, of)
        return IdShare(index + 1, of)

    def _build_allocators(self, score: bool) -> None:
        """**One id space for this client of this server**, and the four
        allocators as views of it.

        The shape is the core's (`_native.IdSpaces`): the node table's client
        range, the audio buses above the server's own outputs and inputs, both
        bus spaces clear of their GraphDef windows, the buffers, and the transports a
        sequence played on its own takes one of -- each sliced by this
        handle's share. The channels are the server's; until the server has
        said (a booted server with no ``outputs`` flag follows its device), two
        is assumed, which is the page client's same assumption before its own
        query.
        """
        self.ids = _native.IdSpaces(
            **self._shape(), index=self.share.index, of=self.share.of, score=score)
        self.nodes = NodeIdAllocator(self.ids)
        self.audio_buses = AudioBusAllocator(self.ids)
        self.control_buses = ControlBusAllocator(self.ids)
        self.buffers = BufferAllocator(self.ids)
        self.event_buses = EventBusAllocator(self.ids)

    def _shape(self) -> dict:
        """The server's shape the id spaces are sized from."""
        opts = self.options
        return {
            "max_nodes": opts.max_nodes, "audio_buses": opts.audio_buses,
            "outputs": opts.outputs if opts.outputs is not None else 2,
            "inputs": opts.inputs, "control_buses": opts.control_buses,
            "buffers": opts.max_buffers,
            "transports": (opts.transports if opts.transports is not None
                           else DEFAULT_TRANSPORTS),
            "event_buses": (opts.event_buses if opts.event_buses is not None
                            else DEFAULT_EVENT_BUSES),
        }

    def _ensure_recycler(self):
        """Starts the notification listener once per server handle: a
        dedicated `OscReceiver` registered with ``/server_notify 1`` **from its
        own socket**, so the server's pushes land here whatever transport the
        command path uses (UDP, TCP, WS -- notify registration is per source).
        What it does with them is `_on_notice`. **A server reached over a ring**
        (in this process, or an application's engine) has no socket to push
        to: its pushes come over the ring, read with the replies there
        (`_overhear`) and before an id is handed out (`_hear`). Score (NRT)
        interfaces skip this: their registry is unbounded and an offline score has no live
        notifications -- an offline render fails on a fault instead."""
        if self._recycler is not None or \
                getattr(self.interface, "time_mode", "unix") == "score":
            return
        from ...base._oscinterface import OscReceiver, OscRingInterface

        if isinstance(self.interface, OscRingInterface):
            self._recycler = self.interface
            self.send_msg("/server_notify", 1)
            return
        recv = OscReceiver().start()
        recv.add(self._on_notice)
        recv.send(self.target, "/server_notify", 1)
        self._recycler = recv

    def _hear(self):
        """Takes in what the server pushed over a ring since it was last read;
        what is no notice waits there for whoever asked for it."""
        ring = self.interface
        if self._recycler is ring and hasattr(ring, "sift"):
            ring.sift(self._overhear)

    def _overhear(self, addr, args) -> bool:
        """Takes in one message off a ring that answers nobody here; whether
        it was a notice."""
        refused = addr == "/fail" and len(args) >= 3 and isinstance(args[2], int)
        heard = self._recycler is self.interface and (addr in self._NOTICES or refused)
        if heard:
            self._on_notice(addr, args)
        return heard

    #: what `_on_notice` takes in off a ring that carries every reply too,
    #: beside the ``/fail`` of a node. A node's start says nothing here and is
    #: taken all the same: nobody waits for it, and kept it would be read again
    #: before every id handed out.
    _NOTICES = frozenset(("/node_start", "/node_end", "/node_fault", "/server_device",
                          "/server_query.reply"))

    def _on_notice(self, addr, args, when=None, src=None):
        """One notification from the server.

        - ``/node_end``: the node's id returns to the registry. Ids outside the
          client range (the server's auto/MIDI ranges, other clients) are
          ignored by `NodeIdAllocator.free`.
        - ``/fail`` of a node: an engine rejection (duplicate id, full table)
          is async and the node never existed, so no ``/node_end`` will come --
          the in-flight id is reconciled here instead of lost.
        - ``/node_fault``: a UGen refused what it was given and plays silence
          (a convolution kernel it cannot use whole, a combiner over two
          windows). The server's sentence is logged as a warning, since the
          server's console is not where a script looks.
        - ``/server_device``: the audio device was lost, and another plays or
          none does. The server's sentence is logged, as an error where there
          is none.
        - ``/server_query.reply``: the server is not what it was, an
          application's engine having been booted again. Its rate and its
          shape are the new ones from here, the clocks on its samples follow
          it, and what this client holds keeps its number.
        """
        if addr == "/node_end" and args:
            self.nodes.free(int(args[0]))
            if self._recorder is not None:
                self._recorder.heard(addr, args)
            if self._curves is not None:
                self._curves.forget(int(args[0]))
        elif addr == "/fail" and len(args) >= 3 and isinstance(args[2], int):
            self.nodes.free(int(args[2]))
            if self._recorder is not None:
                self._recorder.heard(addr, args)
        elif addr == "/node_fault" and len(args) >= 4:
            log.warning("node %s: %s", args[0], args[3])
        elif addr == "/server_device" and len(args) >= 2:
            (log.warning if args[0] else log.error)("%s", args[1])
        elif addr == "/server_query.reply" and len(args) >= 6:
            self._take_info(self._info_of(args))
            try:
                self.ids.reshape(**self._shape())
            except ValueError as refused:
                log.warning("%s, which stay as they were", refused)
            if self._sample_clock is not None:
                self._sample_clock.refresh()

    # ---- buffers ----

    def _bulk_chunk(self, timeout: "float | None" = None) -> int:
        """Samples per bulk round-trip for this interface: datagram-bounded
        transports keep the classic 1024; a stream transport uses the frame
        ceiling from ``/server_query`` (queried once and cached), minus headroom
        for the reply's OSC envelope."""
        if not getattr(self.interface, "stream", False):
            return 1024
        if self._max_frame is None:
            try:
                self._max_frame = self.query_info(timeout=timeout).max_frame
            except ReplyTimeout:
                return 1024  # no reply: stay conservative, retry next call
        return max(1024, (self._max_frame - 256) // 4)

    # ---- offline render (NRT interface only) ----

    def render(self, sample_rate: float = 48_000.0, channels: int = 2,
               workers: int = 0, path=None, seed: int | None = None,
               sample_format: str = "float") -> "RenderStats":
        """Renders the accumulated score (the interface must be an
        `OscNrtInterface`). Schedule a closing bundle (e.g. ``/node_free 0``)
        so the render has a defined duration. ``workers`` adds DSP threads
        for the score's parallel groups -- bit-identical, only faster.

        Always returns a `clausters.render.RenderStats`. **``path`` chooses
        where the audio goes, not whether there is any**:

        - without it the samples come back in ``stats.samples``, interleaved;
        - with it the **server** writes the file and ``stats.samples`` is
          ``None``. Read it back with `clausters.SoundFile`.

        The file is written by the server, not here: the score goes to the
        ``clausters --nrt`` renderer, which streams straight to disk. That is
        why nothing has to cross into Python -- a long bounce never
        builds millions of floats just to be written out -- and why
        ``sample_format`` (``"float"``, ``"double"``, ``"int32"``,
        ``"int24"``, ``"int16"``, ``"int8"``) is
        available at all. It also means the binary must be findable, the same
        way `clausters.launch` finds it.

        ``seed`` starts the render's stochastic UGens. Left ``None`` the
        render draws a fresh one, so a score with noise in it is a new take
        every time -- a random process is unpredictable first. The seed it used
        comes back in ``stats.seed``; pass that back here to replay exactly
        that take.
        """
        if not isinstance(self.interface, OscNrtInterface):
            raise RuntimeError("render() needs a Server with an OscNrtInterface")
        return self.interface.render(sample_rate=sample_rate, channels=channels,
                                     workers=workers, path=path, seed=seed,
                                     sample_format=sample_format)

    # ---- server control ----

    def notify(self, flag: bool = True, timeout: "float | None" = None):
        """Registers (or drops) this handle's command socket for the server's
        pushes (``/server_notify``) -- ``/node_end`` node deaths,
        ``/node_trigger`` triggers, ``/node_fault`` refusals,
        ``/server_device`` for an audio device lost, the transport
        broadcasts -- for a responder of your own to read. The handle already
        listens on a socket of its own once it allocates a node: that is what
        recycles node ids and warns each ``/node_fault`` on the
        ``clausters.server`` logger."""
        return self.request("/server_notify", 1 if flag else 0, timeout=timeout, expect=("/done",))

    def status(self, timeout: "float | None" = None) -> ServerStatus:
        """The live counters (``/server_status``) as a `ServerStatus`: what is
        playing, what is loaded, and what the audio thread is spending.

        Structured, like every other reply this client hands back: the field
        order is the protocol's business, not the caller's.
        ``print(status)`` reads it out. Blocking, RT only.

        The peak DSP load is the worst block **since the previous call**, so two
        readers polling the same server each reset the other's window.

        A server with no clock -- an engine in a page -- reports the three
        timed figures as ``None``: it cannot say what a block cost, and zero
        would read as idle."""
        _, args = self.request("/server_status", timeout=timeout, expect=("/server_status.reply",))
        late = args[8] if len(args) > 8 else 0
        return ServerStatus(
            ugens=int(args[0]),
            synths=int(args[1]),
            groups=int(args[2]),
            defs=int(args[3]),
            avg_cpu=None if args[4] is None else float(args[4]),
            peak_cpu=None if args[5] is None else float(args[5]),
            nominal_sample_rate=float(args[6]),
            actual_sample_rate=float(args[7]),
            late_blocks=None if late is None else int(late),
            starved_samples=int(args[9]) if len(args) > 9 else 0,
            output_latency=float(args[10]) if len(args) > 10 and args[10] is not None else None,
            input_latency=float(args[11]) if len(args) > 11 and args[11] is not None else None,
        )

    def load(self, timeout: "float | None" = None) -> "list[Load]":
        """Where the server's time is going (``/server_load``): one `Load` per
        role -- the audio block, each DSP worker, the serving turn, the NRT
        job queue and the Faust compiler.

        `status` answers *is the server keeping up*; this answers *on what*,
        which is the question a session that has grown heavy actually asks.

        The server reports seconds **since it booted**, and the ``share`` of
        each row is computed here against this `Server`'s previous call -- so
        two clients polling at once each measure their own interval, unlike
        the peak in `status`. The first call has no interval and leaves
        ``share`` at ``None``; call it twice, a second or so apart, to read a
        load. ``print(format_load(rows))`` reads the list out.

        Blocking, RT only. A server with no clock -- an engine in a page --
        reports no seconds at all: every row's ``busy`` and ``share`` are
        ``None``, and ``calls`` is what it still knows.
        """
        _, args = self.request("/server_load", timeout=timeout,
                               expect=("/server_load.reply",))
        uptime = None if args[0] is None else float(args[0])
        rows: "list[Load]" = []
        previous = self._last_load
        for i in range(int(args[1])):
            role, index, busy, calls = args[2 + 4 * i:6 + 4 * i]
            row = Load(role=str(role), index=int(index),
                       busy=None if busy is None else float(busy),
                       calls=int(calls))
            if previous is not None and uptime is not None and row.busy is not None:
                elapsed = uptime - previous[0]
                was = previous[1].get((row.role, row.index))
                if elapsed > 0.0 and was is not None:
                    row.share = (row.busy - was) / elapsed
            rows.append(row)
        # A reading with no clock is no baseline for the next one.
        self._last_load = None if uptime is None else (
            uptime, {(r.role, r.index): r.busy for r in rows if r.busy is not None})
        return rows

    def profile(self, seconds: float = 5.0, timeout: "float | None" = None) -> "Profile":
        """What the server spent its time on over the next ``seconds``, in
        detail (``/server_profile``): which phase of the block and of the
        serving turn, which synth and which def, which command, what every
        reply carried and how long every NRT job ran and waited.

        `load` says which role is busy; this says what inside it, without
        anybody watching the server while it happens -- start what should be
        measured, call this, and read the `Profile`.
        ``print(format_profile(profile))`` reads it out.

        It asks the server to time every synth for the window and gives the
        request back at the end; the timing costs the audio thread two clock
        reads per synth per block, which is why the server does it only while
        some client asks. Everything else is counted all along, and the window
        is the difference between two cumulative reports, so several clients
        can profile one server at once.

        Blocking for ``seconds``, RT only. A server with no clock -- an engine
        in a page -- reports no seconds: every ``busy`` is ``None`` and the
        counts are what it still knows.
        """
        self.request("/server_profile", 1, timeout=timeout, expect=("/done", "/fail"))
        try:
            _, first = self.request("/server_profile", timeout=timeout,
                                    expect=("/server_profile.reply",))
            time.sleep(seconds)
            _, second = self.request("/server_profile", timeout=timeout,
                                     expect=("/server_profile.reply",))
        finally:
            self.request("/server_profile", 0, timeout=timeout, expect=("/done", "/fail"))
        return _profile_difference(first, second)

    def _barrier(self, timeout: "float | None" = None) -> None:
        """`sync`, but a ``/fail`` from the work being waited on ends the wait
        instead of being dropped.

        This is what a **batched** async send needs. Waiting for each command's
        own ``/done`` costs one round trip per command, which is what makes a
        chunked bulk write (`clausters.defs.Buffer.set_samples`) slow in
        proportion to its length rather than to its size; firing the batch and
        closing it with one barrier costs one round trip for the whole of it.
        What that would otherwise give up is the error, since a chunk's
        ``/fail`` arrives while nobody is listening -- so the barrier listens for
        both, and the first one wins.
        """
        self._sync_counter += 1
        addr, args = self.request("/server_sync", self._sync_counter, timeout=timeout,
                                  expect=("/server_sync.reply", "/fail"))
        if addr == "/fail":
            raise CommandError(f"{args[0] if args else 'a command'} failed: {args[1:]}")

    def seed(self, value: "int | None" = None, timeout: "float | None" = None) -> "int | None":
        """**The server's seed**: with ``value``, reseeds the server's random
        generators from it (``/server_seed``), so the same seed and the same
        commands at the same times give the same samples; without, asks for
        the seed in force -- the one a server booted from entropy printed, and
        the way to have that take again. Returns the seed.

        Reseeding does not wait for an answer, so it is safe from a routine;
        asking does (RT only). In a timed bundle the reseed happens at the
        bundle's time, and in a score at the event's. A seed is a 64-bit
        integer and travels as a decimal string."""
        if value is not None:
            self.send_msg("/server_seed", str(int(value)))
            return int(value)
        _, args = self.request("/server_seed", timeout=timeout, expect=("/server_seed.reply",))
        return int(args[0])

    def sync(self, timeout: "float | None" = None) -> int:
        """The async barrier (scsynth ``/server_sync``): sends ``/server_sync id`` and blocks
        until the server answers ``/server_sync.reply id``, which it does only once every
        async command sent earlier -- Faust/SynthDef compiles, buffer jobs --
        has completed. Use it after a ``wait=False`` def send or
        buffer alloc. RT only (in NRT the renderer
        already serializes async work at time 0). Returns the id used.

        **Blocking -- never call from a routine.** This (and any ``wait=True``)
        blocks the calling thread on a reply: fine on your own thread, but it
        would freeze the clock thread if called from inside a routine generator
        (see `Routine`). It also polls the socket
        synchronously; a non-blocking, notification-driven barrier you can
        ``yield`` from a routine is future work (``OSCFunc``)."""
        self._sync_counter += 1
        sync_id = self._sync_counter
        self.request("/server_sync", sync_id, timeout=timeout, expect=("/server_sync.reply",))
        return sync_id

    def free_all(self):
        """Free every node on the server, leaving it running and empty
        (``/group_deepFree`` on the root group) -- sclang's ``CmdPeriod``.

        The panic button, and the one that keeps the most: whatever is sounding
        stops, while the server holds on to its defs, buffers and MIDI bindings.
        `quit` is the heavier one (the server stops), `close` the client-side one
        (this end lets go)."""
        self.send_msg("/group_deepFree", ROOT_NODE_ID)

    def panic(self):
        """**Silence the server**, leaving it running: every transport
        stopped, every timed bundle still queued dropped (`sched_clear`), every
        node freed (`free_all`), and the curves this handle was sending
        forgotten. Returns ``self``.

        `free_all` alone is not silence: a bundle already queued -- the
        `latency` ahead of every played event, a ``/sched_at``, a transport's
        plan -- makes a node a moment later, and a rolling transport goes on
        making them. Like `free_all` it reaches the whole server, so another
        client's sound stops too. What plays from this client's clocks is the
        session's to stop: `clausters.Session.panic` does both."""
        if self._curves is not None:
            self._curves.clear()
        if getattr(self.interface, "time_mode", "unix") == "score":
            return self     # an offline score has nothing sounding to stop
        transports = (self.options.transports if self.options.transports is not None
                      else DEFAULT_TRANSPORTS)
        for transport in range(transports):
            self.send_msg("/transport_stop", transport)
        self.sched_clear()
        self.free_all()
        return self

    def quit(self):
        """Stop the server (``/server_quit``).

        **The server's answer is waited for**: one that will not stop -- the
        engine a GUI host's applications play on (`on_engine`), which runs as
        long as its host -- answers ``/fail``, and this raises
        `clausters.errors.CommandError` with its reason, leaving the server
        and this handle as they were. No answer within the timeout is taken as
        stopping.

        The wire command, so it is the server that stops rather than this end
        of it -- `close` is the other half, releasing the interface and any
        process this handle booted.

        What getting another one costs depends on where it was: a launched
        process is booted again from here -- and this **waits for it to be
        gone** before returning, so that `boot` on the next line is not racing
        the old server for the port.

        **The connection goes with it.** A stream carrier cannot find out on
        its own that its peer has stopped -- the first send after the close
        lands in the kernel's buffer and succeeds, and only the *second* one
        raises -- so a handle that kept it would answer the next command with a
        reply timeout naming nothing, and the one after that with a broken
        pipe. Since this is the one moment the handle *knows*, it says so
        (`clausters.base.OscInterface.disconnect`) and the next send opens a
        fresh connection. Nothing to call by hand, and `boot` on this same
        handle just works.
        """
        from ...seq.playback import NotesPlayback

        if getattr(self.interface, "time_mode", "unix") == "score":
            self.send_msg("/server_quit")
        else:
            # The answer is waited for: a server that will not stop says so
            # with `/fail`, raised here as a `CommandError`, where a quit sent
            # and forgotten would have read as one that worked. No answer is
            # taken as stopping.
            try:
                self.request("/server_quit", expect=("/done",))
            except ReplyTimeout:
                pass
        NotesPlayback.forget_all(self)
        if self._process is not None:
            # A process this handle launched: wait for it to be gone before
            # returning, so a `boot` on the next line finds its port free
            # rather than racing the old server's exit. `close` then drops the
            # exit hooks for a process that has already stopped -- and stops
            # one that ignored the command.
            self._process.wait_exit()
            self._process.close()
            self._process = None
        # After the wait rather than before it: a server still shutting down
        # writes its last replies, and a connection closed under it makes it
        # log a broken pipe on its way out -- an error message for an orderly
        # stop, which is exactly what a reader should not have to discount.
        self._drop_connection()

    def _drop_connection(self) -> None:
        """Ask the carrier to drop its connection, so the next send opens a new
        one (`clausters.base.OscInterface.disconnect`).

        Asked rather than required, the way the event loop asks a source
        whether its peer is `gone`: a carrier with nothing to drop says
        nothing, and one this module never heard of is not broken by being
        handed a verb it does not have.
        """
        drop = getattr(self.interface, "disconnect", None)
        if drop is not None:
            drop()

    def sample_clock(self, window: int = 64, timeout: float = 2.0):
        """**This server's** sample-clock reader: an `EmbedSampleClock` when the
        server is in-process (the embed interface exposes the counter directly --
        no socket, no round trips), otherwise a `UdpSampleClock` tracking it
        over UDP. Pass its ``.timebase()`` to a `clausters.base.TempoClock` to
        anchor timing to the server and schedule by ``/sched_at``.

        **One reader per server, built on the first call and returned by every
        one after it.** There is a single sample counter to model, so a second
        model of it is not a second opinion -- it is another socket, another
        thread re-anchoring the same number, and another warmup. Ten clocks
        locked to one server used to cost ten of each and two seconds of
        warmup; they now share this one.

        It belongs to the server and is released by `close`. Do not close it
        yourself: `clausters.base.TempoClock.unlock` deliberately does not,
        because other clocks may still be reading it. ``window`` and ``timeout``
        configure the reader the **first** call builds; later calls return that
        one and ignore them.
        """
        from ...base._oscinterface import OscEmbedInterface, OscShmInterface
        from ..clocksync import EmbedSampleClock, UdpSampleClock

        if self._sample_clock is None:
            # a counter in this process, or in a segment mapped here, is read
            # directly; one across a socket is tracked
            self._sample_clock = (
                EmbedSampleClock(self.interface.server)
                if isinstance(self.interface, (OscEmbedInterface, OscShmInterface))
                else UdpSampleClock(self, window=window, timeout=timeout)
            )
        return self._sample_clock

    def release_sample_clock(self):
        """Close this server's shared sample-clock reader, if it built one, and
        forget it -- the next `sample_clock` builds a fresh one.

        Called by `close`, and by `sample_timebase` when the reader turns out
        to have no master to anchor against, so a failed probe does not leave a
        dead reader for the next clock to read."""
        if self._sample_clock is not None:
            self._sample_clock.close()
            self._sample_clock = None

    def sample_timebase(self, warmup: bool = True, timeout: float = 2.0):
        """The server's sample clock as a timebase a clock is made on:
        ``TempoClock(timebase=server.sample_timebase())`` schedules on the
        server's own sample counter (``/sched_at``), drift-free.

        It is what `clausters.Session.live` and `clausters.Session.embed` make
        their clocks on by default. The reader it reads is this server's
        `sample_clock`, probed, warmed up and tracking; an in-process embedded
        server is read directly, with no round trip.

        **Blocking over UDP** (it does `/clock_query` round trips) -- call it
        before `start`/`run`, never from inside a routine.

        Raises `RuntimeError` for an offline server, which has no sample clock,
        and when no server answers: a clock's timebase is fixed when it is
        made, so there is no falling back to wall-clock time afterwards.
        """
        if getattr(self.interface, "time_mode", "unix") == "score":
            raise RuntimeError(
                "an offline server has no sample clock: its clocks are on a "
                "LogicalTimebase"
            )
        sc = self.sample_clock(timeout=timeout)
        if not sc.tracking:
            try:
                sc.anchor()
            except (TimeoutError, OSError, RuntimeError) as exc:
                self.release_sample_clock()
                raise RuntimeError(
                    f"no server answered the sample clock at "
                    f"{self.target.host}:{self.target.port} within {timeout} s. A "
                    f"clock's timebase is fixed when it is made, so it cannot fall "
                    f"back to wall-clock time afterwards: start the server first, "
                    f"or make the session with timebase=MonotonicTimebase()"
                ) from exc
            if warmup:
                sc.warmup(n=4)
            sc.track()
        return sc.timebase()

    def close(self):
        """Close the communication interface (and the ``/node_end`` recycling
        listener), release the shared sample-clock reader every locked clock was
        using, and, if this handle `boot`-ed a server process, stop it too. The
        transports its sequences took go with the handle."""
        from ...seq.playback import NotesPlayback

        NotesPlayback.forget_all(self)
        self.release_sample_clock()
        if self._recycler is not None:
            if self._recycler is not self.interface:
                self._recycler.close()
            self._recycler = None
        self.interface.close()
        if self._process is not None:
            self._process.close()
            self._process = None

