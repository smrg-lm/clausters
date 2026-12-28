"""Session: an explicit, isolated environment (server + clocks).

A `Session` is the unit of isolation: it bundles a `Server` and a `TempoClock`
into one handle with ``play`` / ``render`` / ``run``, and the ``nrt`` / ``live``
/ ``embed`` factories pick sensible defaults. Because each session owns its own
state, **several coexist** -- e.g. one offline NRT session for plotting next to a
live RT one -- in the same script without touching each other.

The counterpart is the **default session**, `clausters.default_session` (the
`clausters.base.main.Main` singleton, also reachable as ``main``): the ambient
environment used whenever no session was named. Booting a server free-standing
(``Server().boot()``) adopts it there, so ``Event().play()`` and `clausters.play`
work with no `Session` at all. An explicit `Session` is simply a *named*
environment that never touches the default one.

```python
s = Session.nrt()
s.play(pbind(instrument="default", freq=pseq([440, 550, 660]), dur=0.5))
stats = s.render()                  # drains the clock, renders the score
```
"""

import weakref
from contextlib import contextmanager

from .base import OscDestination, OscEmbedInterface, OscNrtInterface, TempoClock
from .base.timebase import LogicalTimebase, MonotonicTimebase
from .base.environment import Environment
from .base.main import main
from .defs import Server

__all__ = ["Session"]


class Session(Environment):
    """One `Server` plus one `TempoClock`, bundled into a single handle.

    This is the client's ergonomic entry point. Rather than wiring a server, a
    clock and (optionally) a timebase together yourself, you take a `Session`
    that owns both and drives them as a unit -- `play` a pattern on it,
    `render` it offline, or `run` it for some seconds live.

    Prefer the factories to the constructor: `nrt` builds an offline,
    score-accumulating session and `live` a real-time one over UDP, each with
    sensible defaults. The constructor is for the uncommon case of supplying
    your own `Server` and clock.

    Which factory you call is the *only* thing that differs between an offline
    render and a live take: that difference lives in the `Server`'s
    communication interface, not in the pattern or the clock. So the same
    `play` drives either kind, and an offline and a live session can run side
    by side in one script.

    It is an `clausters.base.environment.Environment` -- the same base the default
    session (`clausters.default_session`) extends -- so a named session and the
    default one are the same kind of thing. That makes it its **own random
    context** (`seed` / ``rng``): ``session.seed(n)`` reproduces *this* session's
    events without touching another's, so two sessions -- even both offline --
    stay reproducible independently. Anything created while the session drives
    (``play`` / ``render``) or inside a ``with`` block draws from this root.

    Args:
        server: the `Server` to drive -- a live one, or one holding an
            `OscNrtInterface` for offline rendering.
        clock: the `TempoClock` that sequences it; a fresh one at tempo 1.0,
            on the session's timebase, is made when omitted. A clock that
            already belongs to another session, or is on another timebase than
            ``timebase``, raises.
        timebase: the physical time every clock of this session paces
            against, fixed for the session's life. ``None`` takes ``clock``'s
            when one is given, else `LogicalTimebase` for an offline server --
            the only one an offline session can have -- and the OS monotonic
            clock otherwise (`live` and `embed` default to the server's sample
            clock).
        gui: a `clausters.gui.GuiHost` this session drives instead of booting
            one -- the visual half of taking a `Server` the session did not
            start, and the way a session adopts a host reached with
            `clausters.gui.GuiHost.attach`. `gui` then returns it rather than
            launching anything.

    Closing the session closes its server, so the common shape is a context
    manager:

    ```python
    with Session.live(latency=0.1) as s:
        s.play(pbind(instrument="default", degree=pseq([0, 2, 4]), dur=0.5))
        s.run(3.0)
    ```
    """

    def __init__(self, server: Server, clock: TempoClock | None = None, gui=None,
                 timebase=None):
        super().__init__()          # Environment: its own RNG root + server slot
        self.server = server
        if clock is not None:
            if timebase is not None and timebase is not clock.timebase:
                raise ValueError(
                    f"this clock is on a {type(clock.timebase).__name__} and the "
                    f"session was asked for a {type(timebase).__name__}: every "
                    f"clock of a session is on the session's timebase, and a "
                    f"clock's is fixed when it is made"
                )
            timebase = clock.timebase
        if getattr(server.interface, "time_mode", "unix") == "score":
            if timebase is None:
                timebase = LogicalTimebase()
            elif not isinstance(timebase, LogicalTimebase):
                raise ValueError(
                    f"an offline session is on a LogicalTimebase, and this one "
                    f"was given a {type(timebase).__name__}: an offline run has "
                    f"no physical time to wait on, so logical time is the only "
                    f"time its clocks can have"
                )
        elif timebase is None:
            timebase = MonotonicTimebase()
        #: the physical time every clock of this session paces against; see
        #: `timebase`.
        self._timebase = timebase
        #: every clock this session owns, in the order it took them. A session
        #: with several independent tempos has several clocks, and they belong
        #: to the session the same way its server does: kept here, and closed
        #: with it.
        self._clocks = []
        #: the session's **default clock** -- the one `play`, `start`, `run` and
        #: the ambient `Routine.play` mean when no clock is named. The first of
        #: `clocks`, and it stays the default however many others are adopted.
        if clock is None:
            # Made with this session in force, so it takes the session's
            # timebase and is kept here -- whatever session is active around
            # this constructor.
            with self._active():
                clock = TempoClock()
        self.clock = self.adopt(clock)
        #: the session's GUI host: the one handed to the constructor, or the one
        #: `gui` boots lazily. Stopped with the session -- and `GuiHost.stop`
        #: stops the ``clausters-gui`` process only if that host booted it, so a
        #: host reached with `clausters.gui.GuiHost.attach` is left standing.
        #: The server works the same way (see `Server.boot` / `Server.attach`),
        #: stopped via ``server.close``.
        self._gui = gui
        #: Whether this session made its host (`gui`), and so stops it on
        #: `close`: a host it was given is the giver's, and stays.
        self._own_gui = False
        # what `live` was told of the project, for the host `gui` launches
        self._project = None
        #: external OSC destinations opened by `destination`, closed with the
        #: session.
        self._destinations = []
        _OPEN.add(self)

    # ---- the session's clocks ----

    @property
    def timebase(self):
        """The physical time every clock of this session paces against, fixed
        for the session's life: the server's sample clock for a live or
        embedded session, `LogicalTimebase` for an offline one.

        A `TempoClock` made while this session is active is made on it and
        kept here, so the clocks of one session never disagree about what
        "now" is."""
        return self._timebase

    def _timebase_for_clock(self, timebase):
        """The timebase a clock made while this session is active is made on:
        the session's, which is the only one it may ask for."""
        if timebase is None or timebase is self._timebase:
            return self._timebase
        raise ValueError(
            f"a clock made while a session is active is on the session's "
            f"timebase ({type(self._timebase).__name__}), and this one asked for "
            f"a {type(timebase).__name__}; make it with no timebase, or with no "
            f"session active"
        )

    @property
    def clocks(self) -> tuple:
        """Every clock this session owns, the default (`clock`) first.

        A session is one server and *as many clocks as the music has tempos*.
        `adopt` is what puts one here, and a clock built while this session is
        ambient adopts it by itself, so ten hand-made clocks are already the
        session's without a line saying so.
        """
        return tuple(self._clocks)

    def adopt(self, clock):
        """Take ``clock`` into this session and return it.

        Sets the clock's `session` back-reference, which is what an ambient
        play follows from inside a routine -- a routine runs on its clock's
        thread, and `activate` is thread-local, so the thread-local answer is
        not available there. A clock already held by another session leaves that
        one first; a clock this session already holds is not taken twice.

        Called for you: a `TempoClock` made while this session is active is
        adopted at construction. Call it by hand for a clock made with no
        session active, on this session's timebase.

        A clock that belongs to another session raises, and so does one on
        another timebase: a clock's timebase is fixed when it is made, so it
        cannot join a session that paces against another time.
        """
        previous = getattr(clock, "session", None)
        if previous is not None and previous is not self:
            raise ValueError(
                "this clock already belongs to another session; a clock is kept "
                "by the session it was made in"
            )
        if clock.timebase is not self._timebase:
            raise ValueError(
                f"this clock is on a {type(clock.timebase).__name__} and the "
                f"session on a {type(self._timebase).__name__}: every clock of a "
                f"session is on the session's timebase"
            )
        clock.session = self
        if not any(held is clock for held in self._clocks):
            self._clocks.append(clock)
        return clock

    def release(self, clock):
        """Drop ``clock`` from this session: it is no longer closed with it and
        no longer answers an ambient play. Returns the clock.

        The **default clock cannot be released** -- a session without one has no
        answer for `play` -- so releasing it is refused rather than leaving the
        session in a state nothing checks for.
        """
        if clock is getattr(self, "clock", None):
            raise ValueError(
                "the default clock belongs to its session: adopt another clock "
                "and stop this one, rather than releasing it"
            )
        self._clocks = [held for held in self._clocks if held is not clock]
        if clock.session is self:
            clock.session = None
        return clock

    # ---- factories (the "defaults", explicit) ----

    @classmethod
    def nrt(cls, clock: "TempoClock | None" = None, timebase=None) -> "Session":
        """Build an offline (non-real-time) session.

        Its `Server` holds an `OscNrtInterface`, so playing a pattern
        accumulates a timetagged score instead of sending anything; `render`
        then turns that score into samples through the bundled embedded
        renderer. No server process and no audio device are involved.

        Its timebase is a `LogicalTimebase`, and it is the only one it can
        have: every clock made while it is active is on that logical time.

        Args:
            clock: the session's clock, made on a `LogicalTimebase`; ``None``
                makes one at tempo 1.0 on the session's.
            timebase: the session's `LogicalTimebase`; ``None`` makes one, and
                any other kind raises.

        Returns:
            A `Session` whose `render` produces the audio.
        """
        return cls(Server(interface=OscNrtInterface()), clock=clock, timebase=timebase)

    @classmethod
    def live(cls, host: "str | None" = None, port: "int | None" = None, *,
             clock: "TempoClock | None" = None, timebase=None,
             latency: "float | None" = None,
             boot: bool = True, options=None, shm="auto", transport: "str | None" = None,
             verbose: int = 0, workers: "int | None" = None,
             data_dir=None, project=None, server_args=(), ready_timeout: float = 10.0,
             engine=None) -> "Session":
        """Build a real-time session, **starting a server if none is up**.

        The probe (and the boot handshake) ride UDP -- discovery stays
        zero-config -- and the session's command interface then connects over
        **TCP by default** (``transport="udp"``/``"ws"`` opt across), so defs
        and bulk reads are not bounded by a datagram.

        This is the everyday live-coding entry point. By default (``boot=True``)
        it ensures a server the way `nrt` ensures a renderer: if one already
        answers at the target address it attaches to it, and if none does it
        **launches a separate ``clausters`` process** -- choosing a shared-memory
        segment for you -- and connects to that. Either way you get a session you
        drive the same. A server the session started is stopped when the session
        is closed or the interpreter exits, so a REPL or script leaves nothing
        running; a server it merely attached to is left alone.

        Pass ``boot=False`` for the plain attach-only behavior (never start a
        process): connect to a server you launched yourself, possibly remote.

        **A GUI host's engine.** Every application a GUI host opens plays on
        one engine of the host's, and that engine is a server too
        (`clausters.gui.GuiHost.engine`). ``engine=host`` makes the session on
        it, over its shared-memory segment and on its sample clock, so what
        the script plays and what the applications play sound through one
        engine; the session's `gui` is then that host. **Where the
        environment names an engine** (``CLAUSTERS_ENGINE_SHM``, which an
        editor sets for the sessions it runs) and the call names no server
        (no ``host``, ``port`` or ``engine``), the session is made on it the
        same way: an editor's script plays on the editor's engine by default.
        Naming a server, or ``boot=False`` with an address, reaches that one
        instead; this is a default and never a restriction.

        Args:
            host: the server's host; ``None`` takes the config file's
                ``[client].host`` (default ``127.0.0.1``). Booting is local.
            port: the server's UDP port; ``None`` takes ``[client].port`` (the
                Clausters default is 57110).
            clock: the session's clock, on the session's timebase; ``None``
                makes one at tempo 1.0.
            latency: seconds added to each event's timetag so it reaches the
                server slightly ahead of its play time and sounds on time
                instead of late; a small value such as 0.1 is typical for a
                live take. ``None`` takes the config file's ``[client].latency``,
                falling back to 0.1 (the real-time default for a networked
                transport) when the config sets none.
            timebase: the session's timebase, which every clock of it is made
                on. Left unset (and with no ``clock``), it is **the server's
                sample clock** (config ``[client].clock``, default
                ``"sample"``) -- sample-accurate and drift-free -- and a server
                that does not answer it raises, since a clock's timebase is
                fixed when it is made and there is nothing to fall back to
                afterwards. Pass ``timebase=MonotonicTimebase()`` (or set
                ``[client].clock = "monotonic"``) for wall-clock OSC
                timetags.
            boot: start a server if none is already answering (default). ``False``
                attaches only, never launching a process.
            options: a `clausters.defs.ServerOptions` -- the enumeration of
                **every** option a launched server takes (sizing *and*
                behavior -- transports, MIDI, persistence, workers, ...) --
                sizing this client's allocators alike; ``None`` uses the
                defaults.
            shm: the shared-memory segment for a launched server -- ``"auto"``
                picks one, a path forces it, ``None`` launches without one. The
                path is remembered so `gui` maps the same segment.
            transport: the command carrier -- ``"tcp"`` (default), ``"udp"`` or
                ``"ws"``; ``None`` takes ``[client].transport`` from the config.
            verbose: launched-server log verbosity (``1``/``2``/``3`` -> ``-v``/
                ``-vv``/``-vvv``; negative -> ``-q``).
            workers: shortcut for ``options.workers`` (a launched server's DSP
                worker threads for parallel groups); it wins over a value set
                there. Like every launch option, it only affects a server this
                call boots -- an attach never reconfigures a running server.
            data_dir: a launched server's ``--data-dir``; ``None`` uses default.
            project: the project a launched server is in, and the host `gui`
                launches: a `clausters.project.Project` or its folder, ``False``
                for none, ``None`` for the one this program is in
                (`clausters.project.Project.find`). It reaches nothing that was
                already running.
            server_args: raw CLI tokens appended **last** (they win over
                everything above) -- an escape hatch for flags newer than this
                client; prefer `clausters.defs.ServerOptions` fields.
            ready_timeout: seconds to wait for a launched server to answer.
            engine: a `clausters.gui.GuiHost`, or what its `engine` answered
                (``{"shm": path, "share": [index, of]}``): the session is made
                on that host's applications' engine, booting nothing.

        Returns:
            A `Session` you drive with `run` (or `start` / `stop`).
        """
        from .launch import server_is_up

        made_host = False
        if engine is None and host is None and port is None:
            engine = named_engine()
            if engine == "host":
                # **the editor's host is asked for its engine**: it opens it
                # if it has not, and answers once it is open
                from .base.ids import IdShare
                from .gui.host import NAMED_HOST_TIMEOUT, GuiHost, named_host

                named = named_host()
                index, of = _engine_share()
                engine = GuiHost(host=named[0], port=named[1], transport="tcp",
                                 share=IdShare(index, of)).attach(timeout=NAMED_HOST_TIMEOUT)
                made_host = True
        if engine is not None:
            session = cls._on_engine(engine, clock=clock, timebase=timebase,
                                     latency=latency, options=options)
            # a host it attached to for the engine is the session's to let go
            session._own_gui = made_host
            return session

        server = Server(host, port, latency=latency, options=options, transport=transport)
        if boot and not server_is_up(server.target.host, server.target.port):
            # The handle is already the right one; booting re-points it at the
            # address the launcher picks. An explicit session is not the default.
            server.boot(shm=shm, verbose=verbose, workers=workers,
                        data_dir=data_dir, project=project, server_args=server_args,
                        ready_timeout=ready_timeout, adopt_default=False)
        session = cls(server, clock=clock, timebase=_live_timebase(server, clock, timebase))
        session._project = project
        return session

    @classmethod
    def _on_engine(cls, engine, *, clock, timebase, latency, options) -> "Session":
        """`live` on a GUI host's applications' engine: ``engine`` is the
        host, or what its `clausters.gui.GuiHost.engine` answered."""
        from .base._oscinterface import OscShmInterface
        from .base.ids import IdShare

        host = None
        if not isinstance(engine, dict):
            host = engine
            engine = host.engine()
        index, of = engine.get("share", (0, 1))
        server = Server(interface=OscShmInterface(str(engine["shm"])), latency=latency,
                        options=options, share=IdShare(int(index), int(of)))
        server._on_engine = True
        # sized from the engine, as `attach` sizes a server it did not boot:
        # its transports above all, which a panic stops by that count
        server.reconcile()
        # told when the reader has the engine run otherwise (`/gui_preferences`)
        server._ensure_recycler()
        session = cls(server, clock=clock, timebase=_live_timebase(server, clock, timebase),
                      gui=host)
        if host is not None:
            # the host is the engine's client too, in its own process: its
            # bound widgets and meters reach the engine the script plays on
            host.server("engine", shm=server.shm, id_share=server.split_share())
        return session

    @classmethod
    def embed(cls, clock: "TempoClock | None" = None, latency: "float | None" = None,
              workers: int = 0, timebase=None, server=None) -> "Session":
        """Build a real-time session backed by an in-process embedded server.

        The whole server -- audio device and engine -- runs in this process
        through the bundled native library; there is no socket and no separate
        server process. Otherwise it is identical to `live`: the same routines,
        patterns and defs drive it, because only the `Server`'s communication
        interface differs (an `OscEmbedInterface` instead of UDP). So an
        embedded, a live and an offline session can run side by side in one
        script.

        Args:
            clock: the session's clock, on the session's timebase; ``None``
                makes one at tempo 1.0.
            latency: seconds added to each event's timetag so it lands a touch
                in the future and sounds on time. The embedded server is
                wall-clock timetagged like a networked one, so ``None`` takes
                the config's ``[client].latency`` and then the same 0.1 real-time
                default; a smaller value such as 0.05 is fine in-process.
            workers: engine worker threads for parallel node processing (0 lets
                the server choose).
            timebase: the session's timebase, which every clock of it is made
                on. Left unset (and with no ``clock``), it is **the server's
                sample clock**, exactly like `live` (config ``[client].clock``,
                default ``"sample"``) -- and in-process it is a direct read of
                the shared counter, with no tracker, socket or timeout at all.
                Pass ``timebase=MonotonicTimebase()`` (or set
                ``[client].clock = "monotonic"``) for wall-clock OSC timetags.
            server: an existing `clausters.ipc.Clausters` handle to reuse; when
                omitted the session opens and owns a fresh embedded server and
                closes it on `close`.

        Returns:
            A `Session` you drive with `run` (or `start` / `stop`), exactly like
            `live`.
        """
        iface = OscEmbedInterface(server, workers=workers)
        server = Server(interface=iface, latency=latency)
        return cls(server, clock=clock, timebase=_live_timebase(server, clock, timebase))

    def gui(self, *, port: "int | None" = None, transport: str = "tcp",
            verbose: int = 0, data_dir=None, project=None,
            extra_args=(), ready_timeout: float = 10.0):
        """Launch (once) a ``clausters-gui`` visual server wired to this session's
        server, and return a `clausters.gui.GuiHost` connected to it.

        The GUI parallel of `live` booting a server: one call and the visual
        server is up, its client leg pointed at this session's server and -- when
        that server was launched with a shared-memory segment -- mapping the same
        segment, so meters, scopes and playheads read the engine with no
        per-frame messages. You never spell out an address or a segment path:
        they come from the session. The host is owned by the session and stopped
        on `close` (or interpreter exit).

        **Where the environment names a host** (``CLAUSTERS_GUI_HOST``, which an
        editor sets for the sessions it runs) this attaches to it instead of
        launching one, and points it at this session's server: the session's
        windows open in the editor's window. ``port``, ``verbose``,
        ``data_dir``, ``project`` and ``extra_args`` then have nothing to
        start.

        Idempotent: repeated calls return the same `GuiHost` (the ``port`` and
        other options of the first call stand). A session **given** a host (the
        constructor's ``gui``) is already settled: this returns that host and
        launches nothing, so the arguments below are ignored -- the same way
        `Server` is taken rather than booted when the constructor is used.

        The host booted here also becomes the **ambient** one if none is
        registered yet (`clausters.gui.GuiHost.boot`'s ``adopt_ambient``), so
        ``view.open()``, `clausters.plot` and `clausters.scope` land on this
        session's host instead of booting a second one. First-wins, as the
        default session adopts the first free-standing ``Server.boot()``; a host
        registered by hand keeps its place.

        Args:
            port: the GUI host's own port (script -> host, UDP and TCP alike);
                ``None`` uses the host default (57210).
            transport: the carrier this session talks to the host over --
                ``"tcp"`` (default; a ``/gui_def`` tree is not bounded by a
                datagram) or ``"udp"``.
            verbose: host log verbosity (``1``/``2``/``3`` -> ``-v``/``-vv``/``-vvv``).
            data_dir: the host's ``--data-dir`` for its GuiDef store.
            project: the project the host is in, as `live`'s; ``None`` takes the
                one the session was made with.
            extra_args: extra host CLI tokens.
            ready_timeout: seconds to wait for the host to answer.

        Returns:
            A started `clausters.gui.GuiHost`. Open a view on it with
            `clausters.gui.guidef.View.open`, edit it with ``set`` and close it
            with `clausters.gui.GuiHost.close`.
        """
        if self._gui is not None:
            return self._gui
        from .gui import GuiHost

        # a session on a host's engine points the host at its own engine
        server_addr = ("engine" if self.server.on_engine
                       else f"{self.server.target.host}:{self.server.target.port}")
        from .gui.host import DEFAULT_PORT

        # The session's share of the host's widget ids is the one it has on
        # its server: a session that is one of two clients on a server is one
        # of two on its host as well.
        widgets = self.server.share
        # **The host allocates on this server too** -- its voices, its take
        # monitor, the multitrack it plays -- so the session's ids are split with
        # it: the session keeps the first half and the host takes the second.
        from .gui.host import NAMED_HOST_TIMEOUT, named_host

        named = named_host()
        if named is not None:
            # **A host the environment names is attached to, not booted**:
            # an editor running this session, whose window the session's
            # windows open in. It is pointed at this session's server as a
            # booted one is at boot.
            self._gui = GuiHost(
                host=named[0], port=named[1], transport=transport, share=widgets,
            ).attach(timeout=NAMED_HOST_TIMEOUT)
            self._own_gui = True
            self._gui.server(server_addr, shm=self.server.shm,
                             id_share=self.server.split_share())
            return self._gui
        self._own_gui = True
        self._gui = GuiHost(
            port=DEFAULT_PORT if port is None else port, transport=transport,
            share=widgets,
        ).boot(
            server=server_addr, shm=self.server.shm, verbose=verbose,
            data_dir=data_dir, project=self._project if project is None else project,
            id_share=self.server.split_share(),
            extra_args=extra_args, ready_timeout=ready_timeout,
        )
        return self._gui

    @property
    def gui_host(self):
        """The GUI host this session drives, or ``None`` when it has none yet.

        The read-only half of `gui`: it says what the session already has
        without opening anything, which is what a caller that must not launch a
        process asks. `gui` is the verb that builds one.
        """
        return self._gui

    def activate(self):
        """Make this the ambient session on the calling thread, and leave it
        there; returns ``self``.

        The unscoped form of ``with session:``. A block is the right shape when
        the session's life is the block's, and the wrong one for an environment
        that outlives every statement that uses it -- a REPL, a driver whose
        cells each run on their own -- where there is no block to be inside of.
        After this, anything created with no session named (`clausters.play`, a
        bare `clausters.Synth`) resolves to *this* session's server, clock and
        random root.

        Thread-local, like the ambient session itself: another thread is
        unaffected, and so is a ``with`` block on this one, which saves and
        restores whatever was in force around it.
        """
        main.current_session = self
        return self

    def deactivate(self):
        """Give up being the ambient session on the calling thread; returns
        ``self``.

        The counterpart of `activate`, and a no-op when some *other* session is
        ambient -- giving up a slot one does not hold would silently unseat the
        session that does.
        """
        if main.current_session is self:
            main.current_session = None
        return self

    # ---- driving ----

    @contextmanager
    def _active(self):
        """Mark this session active on the calling thread for the duration of a
        driving call, so anything created in it (a played routine, a top-level
        draw) resolves to *this* session's server/clock/rng -- not the default
        session's. Save/restore, so nesting and other threads are unaffected."""
        prev = main._session_context
        main.current_session = self
        try:
            yield
        finally:
            main._session_context = prev

    def play(self, pattern, quant=None):
        """Play an event pattern on this session's clock and server.

        Args:
            pattern: an `EventPattern`, e.g. a `pbind`. A value pattern does
                not play, and is refused.
            quant: optional quantization handed to the player -- the beat grid
                the routine starts on; ``None`` starts immediately.

        Returns:
            The `EventStreamPlayer` driving the pattern.
        """
        from .play import play

        with self._active():
            return play(pattern, server=self.server, clock=self.clock, quant=quant)

    def render(self, sample_rate: float = 48_000.0, channels: int = 2,
               until: float | None = None, workers: int = 0, path=None,
               seed: int | None = None, sample_format: str = "float",
               tail: float = 0.0):
        """Drain the clock and render the accumulated score (offline only).

        Advances the clock logically with no real-time waiting, so every
        scheduled event lands in the score, then renders that score through the
        embedded renderer -- going on ``tail`` seconds after the last event, as
        `clausters.render` does.

        Args:
            sample_rate: render sample rate, in Hz.
            channels: number of interleaved output channels.
            until: stop draining the clock at this beat (see
                `TempoClock.render`); ``None`` drains everything scheduled --
                required for an endless source (an infinite pattern never
                drains on its own).
            workers: DSP worker threads for the score's parallel groups
                (``0`` renders sequentially). Bit-identical either way -- the
                workers only change how long the render takes.
            path: where the audio goes. Without it the samples come back in
                ``stats.samples``; with it the **server** writes the file and
                ``stats.samples`` is ``None``. See `Server.render`.
            seed: starting seed for the render's stochastic UGens. ``None``
                draws a fresh one, so a score with noise in it is a new take
                every time; ``stats.seed`` reports the one used, and passing
                it back replays that take.
            sample_format: ``"float"``, ``"double"``, ``"int32"``,
                ``"int24"``, ``"int16"`` or ``"int8"`` -- only
                meaningful with ``path``, since only the file has a format.
            tail: seconds the take goes on **after its last event**, so what
                that event set going is heard to its end -- the last note's
                release, an echo. A score otherwise ends on its last bundle,
                which for a pattern is the gate closing on its final note,
                and with none that is where the take ends. How long is the
                caller's to say, as with `clausters.render`.

        Returns:
            A `clausters.render.RenderStats`: ``frames``, ``channels``,
            ``sample_rate``, ``events``, per-channel ``peak`` and ``rms``,
            ``seed``, ``path``, and ``samples`` when the render kept them.
        """
        with self._active():
            self.clock.render(until)
        # Only a score has an end to move; a live server refuses the render
        # below, with its own reason.
        close = getattr(self.server.interface, "close_score", None)
        if close is not None:
            close(tail)
        return self.server.render(sample_rate=sample_rate, channels=channels,
                                  workers=workers, path=path, seed=seed,
                                  sample_format=sample_format)

    def join_transport(self):
        """Join this session's server's shared transport, so a ``quant``-ed
        pattern starts on the same beat as every other client on it (see
        `TempoClock.join_transport`). Returns ``self`` for chaining:
        ``Session.live(...).join_transport()``. No-op if the
        server has no transport defined."""
        self.clock.join_transport(self.server)
        return self

    def run(self, seconds: float):
        """Run the clock in real time for ``seconds``, then stop (live only).

        Args:
            seconds: how long to advance the clock, in wall-clock seconds.

        Returns:
            ``self``, so calls chain.
        """
        self.clock.run(seconds)
        return self

    def start(self):
        """Start **every** clock the session owns, so scheduled events fire in
        real time; returns ``self``. Pair with `stop`, or use `run` to start,
        wait and stop in one call. A restart **resumes** at the beat `stop` left
        each clock on.

        A session with one clock reads exactly as it always did. One with
        several starts them together, which is what makes them start together --
        starting ten clocks in a Python loop staggers them by whatever the loop
        costs."""
        for clock in self._clocks:
            clock.start()
        return self

    def stop(self):
        """Stop **every** clock the session owns; returns ``self``. Nothing
        further fires while they are stopped, but each schedule is kept and each
        beat is held: this is a transport, and a later `start` picks the music
        up where it was (``session.clock.clear()`` is what drops what is
        queued)."""
        for clock in self._clocks:
            clock.stop()
        return self

    def destination(self, host: str = "127.0.0.1", port: int = 57120) -> OscDestination:
        """An external OSC application as a destination, living as long as this
        session (`close` closes it).

        What it sends is standard OSC -- a message, or a bundle timetagged at
        the ambient `Moment`, so a sequence sent to another application keeps
        the same logical timing as one sent to the server. What it does not
        send is anything of ours: no `Server.latency`, no sample-accurate
        ``/sched_at``, no offline score."""
        dest = OscDestination(host, port)
        self._destinations.append(dest)
        return dest

    def close(self):
        """Close the underlying `Server` (which releases its sample-clock
        reader) and every clock the session owns. Also stops the GUI host and, if
        `live` launched a server, that process too -- so nothing this session
        started is left running. What it did **not** start it leaves standing:
        `clausters.gui.GuiHost.stop` ends a ``clausters-gui`` process only when
        that host booted it, so an attached host keeps its windows. Done automatically when the session is used as a context manager
        and, for launched processes, on interpreter exit."""
        self.deactivate()      # a closed session is nobody's ambient one
        _OPEN.discard(self)
        if self._gui is not None and self._own_gui:
            self._gui.stop()   # its process too, if that host booted one
                               # (and gives up the ambient registration)
        self._gui = None
        for dest in self._destinations:
            dest.close()
        self._destinations.clear()
        for clock in self._clocks:
            clock.close()      # every clock the session owns, not just the default
        self._clocks.clear()
        self.server.close()    # stops a launched server process too

    def __enter__(self):
        # Activate for the whole block, so anything created inside (patterns,
        # routines, top-level draws) resolves to this session's server/clock/rng.
        self._prev_session = main._session_context
        main.current_session = self
        return self

    def __exit__(self, *exc):
        main._session_context = getattr(self, "_prev_session", (None, None))
        self.close()


#: Every session not closed yet, for what stops them all at once: the editor's
#: interrupt key (`clausters._editor.interrupt`).
_OPEN = weakref.WeakSet()


#: The environment variable an editor names its host's applications' engine
#: in, for the sessions it runs: the segment's file. `Session.live` makes a
#: session that names no server on it.
ENGINE_VARIABLE = "CLAUSTERS_ENGINE_SHM"
#: Beside it, the share of the engine's ids a client allocates from,
#: ``index/of``.
ENGINE_SHARE_VARIABLE = "CLAUSTERS_ENGINE_SHARE"


def _engine_share() -> "tuple[int, int]":
    """The share of the engine's ids the environment says a client takes
    (`ENGINE_SHARE_VARIABLE`), the first half when it says none."""
    import os

    index, _, of = os.environ.get(ENGINE_SHARE_VARIABLE, "0/2").partition("/")
    try:
        return int(index), int(of)
    except ValueError:
        return 0, 2


def named_engine() -> "dict | str | None":
    """The engine the environment names (`ENGINE_VARIABLE`): ``"host"`` when
    it also names the host that holds it (`clausters.gui.host.named_host`),
    which is then asked for it -- it opens its engine if it has not, which a
    headless editor's has not -- or, with no host named, what
    `clausters.gui.GuiHost.engine` would answer, while the segment is there.
    ``None`` when it names none."""
    import os

    from .gui.host import named_host

    shm = os.environ.get(ENGINE_VARIABLE, "")
    if not shm:
        return None
    if named_host() is not None:
        return "host"
    if not os.path.exists(shm):
        return None
    return {"shm": shm, "share": list(_engine_share())}


def _live_timebase(server, clock, timebase):
    """The timebase a real-time session is made on when nothing names one:
    the server's sample clock, unless the config (``[client].clock``) says
    ``"monotonic"``. A given ``clock`` or ``timebase`` is kept as it is."""
    if clock is not None or timebase is not None:
        return timebase
    from .config import client_config

    if client_config().get("clock", "sample") == "sample":
        return server.sample_timebase()
    return MonotonicTimebase()
