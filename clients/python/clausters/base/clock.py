"""TempoClock (port of ``sc3/base/clock.py``, native-backed).

The seam between the native core and the host language. The clock owns the
scheduling queue and the beat/second arithmetic -- the latter delegated to
``clausters-core`` through `clausters._native`, so timing matches the
server's sample clock. The queue holds **routines** (and one-shot callables);
resuming a routine (the ``yield`` driver) stays in Python.

One clock, two drives:

- `run` / `start` -- real time: a background thread sleeps between
  events using a **monotonic** pacing clock; the logical beat still advances
  only by the routines' ``yield``s, so inter-event timing is exact and the OSC
  timetags (stamped from a separate wall clock) carry that exactness.
- `render` -- non-real time: wake whatever is due next with no sleeping,
  on a `LogicalTimebase` that stands in for physical time; used to build a
  score. Every clock sharing that timebase is driven together, so a script
  with several clocks runs offline exactly as it runs live.

The clock does **not** talk to the server: it only schedules and exposes the
current time (`beats`, `beats2secs`, `start_time`). Sending
events belongs to `clausters.defs.server.Server`, which owns the
destination/communication interface and reads the time from the clock of the
routine being resumed (the clock sets ``routine.clock`` and
``main.current_routine`` around each wake). Swapping that interface (RT/NRT/MIDI) is
the seam -- and it lives on the Server, not here.
"""

import atexit
import json as _json
import sys
import threading
import time
import weakref
from typing import Any

from .. import _native
from .stream import resume
from .timebase import LogicalTimebase, MonotonicTimebase, SampleClockTimebase

#: Every clock alive in the process, so that a panic reaches the ones nobody
#: kept: a clock made with no session ambient belongs to the default session,
#: which holds no list of them (see `clausters.base.environment.Environment.panic`).
_ALIVE = weakref.WeakSet()


class TempoClock:
    """A scheduler that keeps musical time in beats and resumes routines on it.

    A clock has a `tempo` (beats per second) and a queue of scheduled items --
    routines and one-shot callables. Two drives share that queue:

    - real time (`start` / `run`): a background thread sleeps between items,
      pacing against the `timebase`, and fires them live.
    - non-real time (`render`): whatever is due next is woken with no
      sleeping, on a `LogicalTimebase` that is the run's physical time --
      used to build a score offline.

    The defining property is that the **logical beat advances only by the
    routines' ``yield``s**, never by wall-clock drift: a routine that yields
    ``0.25`` is resumed exactly a quarter-beat later, whichever drive is running
    and whatever the OS scheduler does. That is what makes inter-event timing
    exact -- and, with a `SampleClockTimebase`, sample-accurate.

    The clock does not talk to the server. It only schedules and reports time
    (`beats`, `beats2secs`, `start_time`); a `Server` reads the clock of the
    routine it is resuming and emits from there. Choosing where events go (real
    time, offline, MIDI) is the Server's job, not the clock's.

    Args:
        tempo: beats per second.
        timebase: the physical time this clock reads and waits against, and
            **fixed for the clock's life** -- a clock never changes mode.
            ``None`` takes the active session's (a live or embedded session is
            on the server's sample clock, an offline one on its
            `LogicalTimebase`), and with no session active the OS monotonic
            clock. A clock made while a session is active is kept in that
            session, and a timebase other than the session's raises. A clock
            on the server's samples is made with
            `clausters.defs.Server.sample_timebase`.
        tempo_map: a `clausters._native.TempoMap` to **read** instead of
            building one. Every clock builds its own, so this is only for the
            case where two clocks are reading one map.
        name: a label. Says *what* this clock is (``"lead"``, ``"canon 3"``),
            never which one it is -- the same rule a document node's name
            follows. It is what a saved clock is recognised by when an
            multitrack is written against it.
    """

    def __init__(self, tempo: float = 1.0, timebase=None, tempo_map=None, name=None):
        #: What this clock is called, or ``None``. A label, not an identity.
        self.name = name
        #: The beat->second map (`clausters._native.TempoMap`), and the
        #: clock's whole relation to time. It starts as one constant-tempo
        #: segment, which computes exactly the affine expression this clock
        #: always used; `set_tempo` records a breakpoint on it instead of
        #: overwriting the one anchor there used to be, so what a tempo change
        #: moved stays knowable afterwards.
        #:
        #: Every clock builds its own, so nothing has to be passed for the
        #: ordinary case; `tempo_map=` hands it one to **read** instead, which
        #: is how two clocks come to be reading one map.
        self._map = tempo_map if tempo_map is not None else _native.TempoMap(float(tempo))

        # Deferred, like the one in `_wake`: `main` reaches back here through
        # `get_default_clock`.
        from .main import main as _main

        ambient = _main._ambient_session()
        if ambient is not None:
            timebase = ambient._timebase_for_clock(timebase)
        #: The physical time this clock paces against, fixed when the clock is
        #: made: the OS monotonic clock, the server's sample clock, or an
        #: offline run's logical time. The Server reads it to choose how to
        #: stamp events (NTP timetag vs ``/sched_at`` absolute sample).
        self._timebase: Any = timebase if timebase is not None else MonotonicTimebase()
        self._now = self._timebase
        if isinstance(self._timebase, LogicalTimebase):
            self._timebase.join(self)

        #: the beat-ordered queue lives in the native core (`clausters-core`'s
        #: `Scheduler`); only beats and flat ids cross, and `_items` maps each
        #: id back to its routine (holding the strong reference while queued).
        self._queue = _native.Scheduler()
        self._items = {}              # id -> [item, pending_count]
        self._cond = threading.Condition()
        self._mode = "stopped"        # 'rt' | 'nrt' | 'stopped'
        self._logical_beat = 0.0      # current beat while driving (yield-exact)
        self._mono_start = None       # pacing origin (monotonic)
        self._unix_start = None       # wall-clock origin for OSC timetags
        self._running = False
        #: on a `LogicalTimebase`, whether `stop` has halted the clock: a render
        #: drives a clock that is started and not halted.
        self._halted = False
        #: the beat a `locate` made from inside this clock's own wake moved to,
        #: so the waking routine is requeued from there (see `_wake`).
        self._located = None
        #: the item taken off the queue and running now, with the thread that
        #: runs it: it is in no queue, so what drops it from another thread
        #: says so here, and it is not requeued (see `_wake`).
        self._waking = None
        self._thread = None
        #: whether anything ever drove this clock (`start`, `run` or `render`).
        #: A queued routine on a clock nobody drives never runs and says
        #: nothing, which looks exactly like silence -- see `_warn_if_undriven`.
        self._driven = False
        #: Whether a play onto this clock, stopped, has been said once.
        self._said_stopped = False
        self._exit_hook = False
        self._transport = None        # joined shared beat grid, set by join_transport()
        #: The timebase reading at which `freeze` stopped the beat, or ``None``
        #: while the clock runs normally. See `freeze`.
        self._frozen_at = None
        #: the session this clock belongs to, so a play running on it resolves
        #: that session's server/rng (``current_routine.clock.session``).
        #:
        #: **A clock built while a session is ambient adopts it**, and the
        #: session keeps it and closes it. That is not a convenience: a routine
        #: runs on its clock's thread, and `Session.activate` is thread-local,
        #: so this back-reference is the *only* thing an ambient play can follow
        #: from inside a routine. A clock built with no session ambient has
        #: ``None`` here and resolves against the default session.
        self.session: Any = None
        if ambient is not None:
            ambient.adopt(self)
        _ALIVE.add(self)

    @property
    def timebase(self):
        """The physical time this clock paces against. Read-only: a clock's
        timebase is fixed when it is made, since a clock that changed mode
        would have its queued beats measured against two times."""
        return self._timebase

    # ---- beat/second math (native) ----

    @property
    def tempo(self) -> float:
        """Beats per second **at the beat the clock is on** -- the tempo that is
        sounding, read from the map (`map.tempo_at(beats())`). Inside a routine
        this clock is waking, that beat is the routine's logical one (`beats`).

        Under a constant tempo, and after a ramp has finished, this is the last
        change's tempo. *Inside* a ramp it is the tempo reached so far, not the
        one being ramped to: the destination is `map.last()`, and a map whose
        map has changes still ahead of the playhead has not reached them.

        It is a reading, and assigning it raises `AttributeError`: a tempo
        change is written at a place on the map, and `set_tempo` is the verb
        that says where (the beat the clock is on, unless ``at`` says
        otherwise).
        """
        return self._map.tempo_at(self.beats())

    @tempo.setter
    def tempo(self, tempo: float):
        raise AttributeError(
            "TempoClock.tempo is read-only: it is the tempo sounding at the beat "
            f"the clock is on. Change it with clock.set_tempo({tempo!r})"
        )

    @property
    def map(self):
        """The clock's `clausters._native.TempoMap` -- the beat<->second
        function, readable without a clock running and shared with whatever
        draws the structure, so a line and the sound come from one map.

        Assigning it hands the clock a tempo written elsewhere -- a timeline's
        map, a multitrack's -- and the map is **adopted, not copied**: a second
        clock assigned the same map is reading the same map, and a gesture
        written on either is written on both. Pass ``m.copy()`` to fork instead.

        Do it before `start` -- replacing the map under a running clock moves
        every beat that has not fired yet, which is a seek and not a tempo
        change.

        **What a shared map costs, and it is one thing.** The driver recomputes
        every wait from the map on each pass, so an edit made anywhere is
        *read* correctly with nothing to invalidate. What a clock cannot see is
        an edit made through another holder while it sleeps: it wakes on the
        wait it had already computed, and only then reads the new map. Its own
        gesture (`set_tempo`) wakes it at once; for an edit written
        from elsewhere, call `resync` on the clocks reading it -- or compare
        `map.version`, which is what it is there for.
        """
        return self._map

    @map.setter
    def map(self, tempo_map):
        self._map = tempo_map
        self._wake_driver()

    def dump(self) -> str:
        """The clock as JSON: its name and its tempo map.

        **Only these two are worth keeping.** Its position is transport, its
        queue is what happens to be scheduled, and its `timebase` is a choice of
        the *run* -- whether it paces against the OS clock or the server's
        sample counter says nothing about the tempo. `load` reads it back.

        A structure that holds a tempo saves its own map rather than a clock: a
        `Timeline` its `map`, a `Multitrack` its tempo entries.
        """
        return _json.dumps({"name": self.name, "map": _json.loads(self._map.dump())})

    @classmethod
    def load(cls, json: str, timebase=None) -> "TempoClock":
        """A clock rebuilt from what `dump` wrote: the same name, the same
        tempo map, and a `timebase` that is this run's rather than the saved
        one's (there is no saved one -- see `dump`). Raises `ValueError` on
        anything this client could not have written.
        """
        try:
            data = _json.loads(json)
            name, points = data["name"], data["map"]
        except (TypeError, KeyError, ValueError) as exc:
            raise ValueError(f"not a saved clock: {exc}") from exc
        clock = cls(timebase=timebase, tempo_map=_native.TempoMap.load(_json.dumps(points)))
        clock.name = name
        return clock

    def resync(self):
        """Wake the driver so it re-reads the map -- after an edit written
        through another holder of a **shared** map.

        A clock's own gesture (`set_tempo`) does this for you. This is the call
        for the other direction: a document's map edited by an editor, or by a
        second clock, and this one still asleep on a wait computed before the
        edit.
        """
        self._wake_driver()
        return self

    def _wake_driver(self):
        """Wakes the driver after an edit to the map: it may be asleep on a wait
        the edit just moved."""
        with self._cond:
            self._cond.notify_all()

    def beats2secs(self, beats: float) -> float:
        """Convert a beat position to seconds through the structure's time map
        (computed in the native core, so it matches the server's own
        arithmetic). Under one tempo this is the affine conversion it has always
        been; across a tempo change it is the integral, so a beat before the
        change still reports the second it actually fell on."""
        return self._map.secs_at(beats)

    def secs2beats(self, secs: float) -> float:
        """Convert seconds to a beat position through the structure's time map (the
        inverse of `beats2secs`; native core, server-matching)."""
        return self._map.beats_at(secs)

    def _woken_for(self) -> float:
        """Now, on this clock's monotonic axis -- or, from inside a routine
        this clock is waking, the instant that wake is for."""
        from .main import main

        routine = main.current_routine
        if getattr(routine, "clock", None) is self:
            beat = getattr(routine, "_logical_beat", None)
            if beat is not None:
                return self._mono_start + self.beats2secs(float(beat))
        return self._now()

    def beats(self) -> float:
        """The clock's current beat.

        **Inside a routine this clock is waking, the routine's logical beat**:
        the yield-exact instant the wake is for, which `Moment` stamps on what
        it emits and `set_tempo` writes at -- not wherever physical time has got
        to by the time the code reads it. That is sclang's rule, and it is what
        makes a routine read the same numbers live and offline.

        Anywhere else, the paced elapsed beat while running in RT (what
        scheduling relative to "now" reads), else the yield-driven logical beat
        -- while rendering, before the first `start`, and after a `stop`, which
        holds the beat it reached."""
        from .main import main

        routine = main.current_routine
        if getattr(routine, "clock", None) is self:
            beat = getattr(routine, "_logical_beat", None)
            if beat is not None:
                return float(beat)
        if isinstance(self.timebase, LogicalTimebase):
            return self._offline_beats()
        if self._mode == "nrt" or not self._running or self._mono_start is None:
            return self._logical_beat
        if self._frozen_at is not None:
            return self.secs2beats(self._frozen_at - self._mono_start)
        return self.secs2beats(self._now() - self._mono_start)

    def _offline_beats(self) -> float:
        """`beats` on a `LogicalTimebase`: the exact beat while this clock is
        being woken, the held beat while it is not placed or halted, and
        otherwise the run's current second read through the map."""
        tb = self.timebase
        if tb.waking is self or self._halted or self._mono_start is None:
            return self._logical_beat
        if self._frozen_at is not None:
            return self.secs2beats(self._frozen_at - self._mono_start)
        return self.secs2beats(tb.now() - self._mono_start)

    def locate(self, beat: float):
        """Move the clock's logical beat to ``beat`` without moving physical
        time: from here, ``beat`` falls on the physical now.

        A stopped clock holds ``beat`` and the next `start` resumes there. A
        running one places its origins so that ``beat`` is now, and the rest
        follows from that rule rather than being prevented:

        - what is queued keeps its absolute beat, so a locate forward wakes
          every item due before ``beat`` at once, late, and a locate back makes
          each wait the difference;
        - bundles already sent inside the server's latency sound where they
          were -- nothing recalls them;
        - the tempo map does not change: a locate back before a tempo change
          replays it, a locate forward enters the tempo there;
        - `quant` on the clock's own grid follows the new beat (a joined grid is
          the server's and does not), and timetags follow the origins;
        - a frozen clock stays frozen, at ``beat``;
        - from inside a routine on this clock, that routine's beat jumps and
          its next ``yield`` counts from ``beat`` -- and ``beat`` falls on the
          instant the routine was woken for, not on however late the code got
          to run: the rule `beats` answers by there. A loop that locates back
          to its start on every pass would otherwise start each pass a wake's
          lateness after the last, and drift.

        Offline it is the same operation on the run's `LogicalTimebase`.
        Returns ``self``.
        """
        from .main import main

        beat = float(beat)
        with self._cond:
            secs = self.beats2secs(beat)
            tb = self.timebase
            if isinstance(tb, LogicalTimebase):
                if self._mono_start is not None and not self._halted:
                    now = self._frozen_at if self._frozen_at is not None else tb.now()
                    self._mono_start = now - secs
            elif self._running and self._mono_start is not None:
                now = self._frozen_at if self._frozen_at is not None else self._woken_for()
                self._mono_start = now - secs
                self._unix_start = time.time() - (self._now() - now) - secs
            self._logical_beat = beat
            routine = main.current_routine
            if getattr(routine, "clock", None) is self:
                routine._logical_beat = beat
                self._located = beat
            self._cond.notify_all()
        return self

    @property
    def queued(self) -> int:
        """How many items are in the schedule queue right now.

        What `clear` empties and `unsched` shrinks -- read for the same reason
        the web client's tests read it: to say a routine actually left the
        queue, rather than that it stopped producing."""
        return len(self._queue)

    @property
    def rolling(self) -> bool:
        """Whether the beat advances **by itself**: the real-time driver is
        running (`start`, not yet `stop`ped).

        False before the first `start` and during an offline `render`, whose
        beat is the queue's position and not the wall's -- the distinction a
        caller needs before treating `beats` as a thing that moves while it
        waits (a transport sweeping a cursor over the last item's tail).
        Freezing does not change it: a frozen clock is rolling and held."""
        return self._running and self._mode == "rt"

    # ---- the freeze gate (a server transport's pause, reaching the clock) ----

    @property
    def frozen(self) -> bool:
        """Whether the beat is held where `freeze` left it."""
        return self._frozen_at is not None

    def freeze(self):
        """Hold the logical beat where it is, without stopping the clock.

        This is how a server transport's pause reaches a client. The sample
        timebase only decides how long to sleep between events and how to stamp
        one, so a client whose server froze would otherwise keep advancing beats
        and scheduling events ahead -- running away from a transport that is not
        moving. Freezing stops the beat instead of stopping the playhead: what
        was already scheduled stays scheduled, and the server's frozen queue
        holds it.

        The client's reaction does not have to be precise. Between the server's
        stop and this call, a little look-ahead has already gone out; it lands
        in the server's frozen queue and fires on resume in its exact relative
        place. The exactness is the engine's, not the client's.

        Idempotent: freezing an already frozen clock keeps the first freeze's
        position."""
        with self._cond:
            if self._frozen_at is None:
                self._frozen_at = self._now()
        return self

    def thaw(self):
        """Resume from where `freeze` left the beat.

        The pacing origin shifts by the time spent frozen, so those seconds are
        not part of the music: the beat picks up where it stopped rather than
        jumping forward by the length of the pause. The wall-clock origin shifts
        with it, so the timetags stamped after the resume are not early by the
        pause either."""
        with self._cond:
            if self._frozen_at is not None:
                held = self._now() - self._frozen_at
                if self._mono_start is not None:
                    self._mono_start += held
                if self._unix_start is not None:
                    self._unix_start += held
                self._frozen_at = None
            self._cond.notify_all()
        return self

    @property
    def start_time(self):
        """Wall-clock origin (Unix seconds) of the current beat axis -- the
        instant beat 0 falls on -- or ``None`` before the first `start`. The
        Server uses it to turn a logical beat into a wall-clock OSC timetag:
        the **wall** clock, kept separate from the monotonic pacing source so
        timetags stay valid Unix time. A `stop` leaves it in place (it is the
        axis a later `start` resumes); a `start` re-places it so the held beat
        keeps mapping to now."""
        return self._unix_start

    @property
    def pacing_origin(self):
        """The timebase value (seconds) of the current beat axis' zero, placed
        by `start`. For a sample-clock timebase this is
        ``sample_origin / sample_rate``, which the Server turns into the
        absolute sample for ``/sched_at``."""
        return self._mono_start

    def set_tempo(self, tempo, over=None, unit="beats", curve="linear", at=None):
        """**The tempo gesture**, from the beat the clock is on.

        With no ``over`` it is a **step**: the tempo changes from here, pinning
        the current instant, so the beat the clock is on keeps mapping to the
        second it already mapped to and nothing already scheduled jumps.

        With ``over`` it is a **shape written over a stretch** -- an accelerando
        or a ritardando reaching ``tempo`` and holding it. And ``tempo`` may be
        an `Env` (or any object with ``levels``, ``times`` and ``curves``), in
        which case the whole envelope is written in one call and ``over`` is
        not needed: its own times are the extents.

        Args:
            tempo: the tempo to reach, in beats per second -- or an envelope of
                them, which must be of **finite duration** (no sustain and no
                loop: those are a gate's ideas, and a tempo has no
                gate).
            over: how far the change is spread. ``None`` is the step.
            unit: what ``over`` (or an envelope's times) measures --
                ``"beats"``, or ``"seconds"`` (``"secs"``). In seconds the width
                in beats is solved exactly, so an accelerando can be asked for
                by how long it lasts rather than by how many beats it covers.
            curve: the shape -- ``"linear"`` (``"lin"``), ``"exponential"``
                (``"exp"``) or a numeric curvature (0 is linear, positive starts
                slow, negative starts fast). An envelope carries its own and
                this is ignored.
            at: the beat to write at. ``None`` is *here* -- see below, which is
                not quite the same as `beats`.

        A change is **recorded** rather than overwriting what came before, so
        the beats before it stay convertible afterwards.

        **Where "here" is.** With no ``at``, a gesture made from inside a
        routine on this clock is written at the routine's own **logical** beat --
        the yield-exact instant every event of that wake already shares -- and
        anywhere else at `beats`. The two differ by however far the driver has
        paced past the wake, which is inaudible and is not nothing: it is what
        writes a breakpoint at 3.00034 instead of 3, and a map that will be
        **saved as a document's tempo** carries that forever. Pass ``at`` to say
        where explicitly, in beats, which is also how a tempo is written for a
        document before any clock has run.

        **Against a map that was written ahead of the clock** -- a document's tempo
        track, a shared map, anything with breakpoints still in front of the
        playhead -- the gesture says *from here on*, and what was planned after
        this beat is dropped. That is what a live change means: the past is
        untouched and stays convertible, and the future is the one being played
        now. A rehearsal that must not rewrite the document runs on
        ``clock.map = timeline.map.copy()`` -- adopting is authoring, forking is
        performing.
        """
        at = self.beats() if at is None else float(at)
        # A gesture is anchored where it is written, so anything the map still
        # holds past that beat is a plan this gesture replaces. The map itself
        # stays append-only -- refusing to go backwards is right for a value;
        # saying "from here on" is the *gesture's* job, and it is the one thing
        # that lets an RT change land on an NRT-written map.
        self._map.truncate_from(at)
        levels = getattr(tempo, "levels", None)
        if levels is not None:
            self._write_env(at, tempo, unit)
        elif over is None:
            self._map.push(at, float(tempo))
        else:
            # The tempo the shape departs from is the one sounding at `at`, not
            # the affine cache's, which is the last segment's and would be a
            # shape's destination.
            self._map.env(at, [self._map.tempo_at(at), float(tempo)],
                          [float(over)], curve, unit)
        self._wake_driver()
        return self

    def _write_env(self, at: float, env, unit):
        """An `Env` as a tempo envelope. Its levels are tempos and its times are
        extents in ``unit``; a sustain or a loop point is refused rather than
        ignored, because an envelope of tempo has no gate to hold."""
        if getattr(env, "release_node", None) is not None or \
                getattr(env, "loop_node", None) is not None:
            raise ValueError(
                "a tempo envelope is of finite duration: it has no gate, so a "
                "release_node or a loop_node has nothing to mean"
            )
        self._map.env(at, env.levels, env.times, list(env.curves), unit)

    def bar(self, quant: float, beats: float | None = None) -> float:
        """The bar index the clock's current beat (or an explicit ``beats``
        position) falls in on a grid of ``quant`` beats per bar (0-based;
        ``quant <= 0`` -> 0). The read complement of the ``quant`` argument
        `play` takes -- computed in the native core, so a GUI ruler in beats
        shows the same bar:beat this returns."""
        pos = self.beats() if beats is None else beats
        return _native.bar(pos, quant)

    def beat_in_bar(self, quant: float, beats: float | None = None) -> float:
        """The beat within its bar for the clock's current beat (or an
        explicit ``beats`` position) on a grid of ``quant`` beats per bar
        (0-based, in ``[0, quant)``; ``quant <= 0`` returns the position)."""
        pos = self.beats() if beats is None else beats
        return _native.beat_in_bar(pos, quant)

    def close(self):
        """Stop the clock. A sample-clock reader it reads belongs to the server,
        which releases it on `clausters.defs.Server.close`."""
        self.stop()

    # ---- shared transport (phase alignment) ----

    def join_transport(self, server):
        """Adopt a master ``server``'s shared `/transport_set` beat grid as this
        clock's tempo and grid, so a `quant`-ed routine starts on the **same**
        beat as every other client joined to it.

        Reads the transport once; if the server has none defined, the clock
        keeps its own grid (no-op). A clock on the server's sample clock aligns
        **sample-exactly**; a plain wall-clock clock aligns to beats through the
        server's OSC-time anchor (drift-bounded). Returns ``self``.

        **Blocking -- call it before `start`/`run`, never from a routine.**
        """
        info = server.transport()
        if info is None:
            return self
        origin_sample, tempo = info
        # The shared grid is affine by construction (`/transport_set` is an
        # origin and one tempo), so joining one *declares the map affine*: the
        # map is replaced by that single segment rather than gaining a
        # breakpoint. A map with a tempo curve phase-aligns by sample instead.
        self._map = _native.TempoMap(float(tempo))
        self._wake_driver()
        if isinstance(self.timebase, SampleClockTimebase):
            # in seconds, which another rate of the server's leaves where they are
            origin = _native.samples_to_secs(int(origin_sample), self.timebase.sample_rate)
            self._transport = ("sample", origin, tempo)
        else:
            # Map the sample-defined origin to OSC time via the /clock_query anchor,
            # so a wall-clock client quantizes on the same grid (the offset is
            # the core's samples->seconds conversion, shared with the server).
            _, args = server.request("/clock_query", expect=("/clock_query.reply",))
            sample0, rate, osc0 = int(args[0]), float(args[1]), float(args[2])
            origin_osc = osc0 + _native.samples_to_secs(int(origin_sample) - sample0, rate)
            self._transport = ("wall", origin_osc, tempo)
        return self

    def leave_transport(self):
        """Stop following a joined transport; `quant` returns to the clock's own
        grid. Returns ``self``."""
        self._transport = None
        return self

    @property
    def joined(self) -> bool:
        """Whether this clock is following a shared transport grid
        (`join_transport`)."""
        return self._transport is not None

    def grid_beat(self) -> float:
        """Current position, in beats, on the grid `quant` snaps to: the shared
        transport grid when joined, else the clock's own elapsed beats.

        The two are different axes on purpose. The clock's own beat starts when
        *it* starts; the shared one is the conductor's, running whether this
        client is playing or not -- which is what makes two clients started
        seconds apart agree on where the next bar falls."""
        if self._transport is None:
            return self.beats()
        kind, origin, tempo = self._transport
        if kind == "sample":
            return (self.timebase.now() - origin) * tempo
        return (time.time() - origin) * tempo

    def _quant_delay(self, quant) -> float:
        """Beats to wait so a routine starts on the next ``quant`` boundary of
        the grid (``None``/``0`` -> now; the snapping rule is the core's
        ``quant_delay``, shared by every client)."""
        if not quant:
            return 0.0
        return _native.quant_delay(self.grid_beat(), quant)

    # ---- scheduling ----

    def _push(self, beat: float, item):
        key = id(item)
        entry = self._items.get(key)
        if entry is None:
            self._items[key] = [item, 1]
        else:
            entry[1] += 1
        self._queue.push(beat, key)

    def _take(self, key):
        """The item for a popped ``key``, dropping the strong reference once no
        queued entry needs it."""
        entry = self._items[key]
        entry[1] -= 1
        if entry[1] == 0:
            del self._items[key]
        self._waking = (entry[0], threading.get_ident())
        return entry[0]

    def _drop_waking(self, item=None):
        """Keep the item that is running now from being requeued: ``item``, or
        whichever it is. From another thread only: a routine that clears its own
        clock goes on, as its next delay says."""
        if self._waking is None or self._waking[1] == threading.get_ident():
            return
        if item is None or self._waking[0] is item:
            self._waking = None

    def _watch_for_an_undriven_clock(self):
        """Arms the exit warning the first time something is queued on a clock
        nobody has driven yet.

        Queueing before the drive starts is the **normal** shape -- an offline
        score is built and then `render`ed, and a live one may be scheduled and
        then `start`ed -- so there is nothing to say at `sched` time. What is
        always a mistake is reaching the end of the program with a queue and no
        drive: the routines never ran, no exception was raised and nothing was
        logged, which is indistinguishable from silence.

        Only a **session's** clock is watched. That is the one a score is
        played onto (`Routine(f).play(session.clock)`), and the one whose
        lifecycle ends with the program; a bare `TempoClock` belongs to
        whoever built it -- a transport, a test, another library object -- and
        leaving items on its queue is that owner's business."""
        if self._driven or self._exit_hook or self.session is None:
            return
        self._exit_hook = True
        atexit.register(self._warn_if_undriven)

    def _ready_to_play(self):
        """This clock, made ready for an ambient play to sound on it.

        **A play sounds.** A live clock nobody has started yet is started here
        -- the guarantee the default clock already gives, extended to the clock
        of a session that was activated and never started, where a play used
        to schedule onto a clock that was not running, return a healthy
        handle, and never sound. Two clocks are left as they are: an offline
        one, which its render drives, and one stopped on purpose, which keeps
        its place until the session starts again -- and there a play says
        once, now, that it is queued rather than sounding."""
        if isinstance(self.timebase, LogicalTimebase) or self._running:
            return self
        if not self._driven:
            return self.start()
        if not self._said_stopped:
            self._said_stopped = True
            print(
                "clausters: played onto a stopped clock -- it is queued, and sounds "
                "when the clock starts again (session.start())",
                file=sys.stderr,
            )
        return self

    def _warn_if_undriven(self):
        if self._driven or self._queue.peek_time() is None:
            return
        print(
            "clausters: this program ends with routines queued on a clock that was "
            "never started -- `Routine(f).play(clock)` only schedules; a session runs "
            "them with session.start(), session.run(seconds) or, offline, "
            "session.render()",
            file=sys.stderr,
        )

    def sched(self, delay_beats: float, item):
        """Schedule ``item`` to run ``delay_beats`` from the current beat.

        ``item`` is a `Routine` (or any `Stream`), or a plain callable for a
        one-shot. When resumed, a routine is rescheduled by whatever delay it
        yields; a callable that returns a number is rescheduled by that number,
        and one returning ``None`` runs once. Safe to call from another thread
        or from inside a running routine.
        """
        with self._cond:
            self._push(self.beats() + delay_beats, item)
            self._cond.notify()
        self._watch_for_an_undriven_clock()

    def sched_abs(self, beat: float, item):
        """Schedule ``item`` at an absolute ``beat``, rather than relative to
        the current beat as `sched` does."""
        with self._cond:
            self._push(beat, item)
            self._cond.notify()
        self._watch_for_an_undriven_clock()

    def play(self, routine, quant=None):
        """Schedule a routine (or callable), snapping its start to a beat grid.

        Args:
            routine: a `Routine`, any `Stream`, or a one-shot callable.
            quant: start quantization -- the routine starts on the next beat
                that is a multiple of ``quant`` (e.g. ``4`` = the next bar in
                4/4). ``None`` or ``0`` starts immediately. The grid is the
                clock's own elapsed beats, or a shared one when the clock has
                joined a transport (`join_transport`); for multi-client
                alignment start the clock before playing the quantized routine.
        """
        self.sched(self._quant_delay(quant), routine)
        return routine

    def clear(self):
        """Drop every item currently in the schedule queue, and the one that is
        running on the clock's thread: it runs to its next ``yield`` and is not
        scheduled again."""
        with self._cond:
            self._drop_waking()
            self._queue.clear()
            self._items.clear()

    def unsched(self, item):
        """Remove a specific scheduled ``item`` from the queue (by identity),
        leaving the rest in order. Used to cancel one routine -- e.g. a
        `clausters.seq.Timeline` stopping or seeking -- without clearing
        everything else `clear` would drop."""
        with self._cond:
            self._drop_waking(item)
            key = id(item)
            if key in self._items:
                removed = self._queue.remove(key)
                entry = self._items[key]
                entry[1] -= removed
                if entry[1] <= 0:
                    del self._items[key]
            self._cond.notify()

    # ---- driving ----

    def _wake(self, item, beat):
        """Resume ``item`` at ``beat``; reschedule if it asks for more time.

        The resumption itself is `clausters.base.stream.resume`, shared with the
        `clausters.base.appclock.AppClock` -- what is this clock's is the beat
        the routine is woken on and the requeue."""
        self._located = None
        delta = resume(item, self, logical=beat)
        located, self._located = self._located, None
        with self._cond:
            kept, self._waking = self._waking is not None, None
            if delta is not None and kept:
                base = beat if located is None else located
                self._push(base + float(delta), item)
                self._cond.notify()

    def render(self, until_beat: float | None = None, max_steps: int | None = None):
        """NRT drive: wake whatever is due next, without sleeping.

        Offline, physical time is a `LogicalTimebase` and every clock on it has
        its origin there, as a live clock has its origin on the monotonic
        clock. Rendering drives **every** clock of that time that is started --
        this one is started by rendering it, at the run's current second -- in
        the order their items fall in seconds, so a script with several clocks
        renders as it plays. A clock on any other timebase raises: a clock
        never changes mode, so offline is a clock made on a `LogicalTimebase`
        -- which every clock of an offline session is.

        Returns when nothing is due (or the next item falls after
        ``until_beat``, a beat of this clock). Whatever the routines emit
        (through a Server) lands in that Server's interface -- here we only
        advance time and resume them.

        ``max_steps`` bounds the number of **resumes**, raising once it is
        passed. It defaults to no bound, which is the right default: a long
        offline render of a real score is meant to run for a long time. It is
        for the caller who knows its source might never end -- a render of an
        endless event pattern (`clausters.render`) -- because a
        routine cannot report that itself: a routine that raises loses its own
        place and nothing else (see `_wake`), so a guard inside one is
        swallowed by design."""
        tb = self.timebase
        if not isinstance(tb, LogicalTimebase):
            raise RuntimeError(
                f"TempoClock.render drives a clock on a LogicalTimebase, and this "
                f"one is on a {type(tb).__name__}: a clock's timebase is fixed "
                f"when it is made, so it cannot be switched to offline time for a "
                f"render. Make the clock in an offline session (Session.nrt()), or "
                f"with TempoClock(timebase=LogicalTimebase())"
            )
        if self._mono_start is None or self._halted:
            self.start()
        until = None if until_beat is None else self._mono_start + self.beats2secs(until_beat)
        _drive_offline(tb, until, max_steps)
        return self

    def start(self):
        """Begin the real-time driver on a background thread.

        A restart **resumes** at the beat `stop` left the clock on, so what is
        still queued keeps its place in the music: `stop`/`start` is a
        transport, not a reset (`clear` is the reset). Both origins are placed
        accordingly -- a beat's position in seconds is measured from the clock's
        own zero, so resuming at beat *b* puts the origins ``beats2secs(b)``
        seconds in the past."""
        if isinstance(self.timebase, LogicalTimebase):
            # Offline: no thread. The clock is placed on the run's current
            # second, and a render drives it from there.
            if self._mono_start is None or self._halted:
                self._mono_start = self.timebase.now() - self.beats2secs(self._logical_beat)
            self.timebase.join(self)
            self._halted = False
            self._running = True
            self._driven = True
            return self
        if self._running:
            return self
        self._mode = "rt"
        self._driven = True
        self._running = True
        held = self.beats2secs(self._logical_beat)
        self._mono_start = self._now() - held    # pacing origin (monotonic)
        self._unix_start = time.time() - held    # wall-clock origin (timetags)
        self._thread = threading.Thread(target=self._run_rt, name="TempoClock", daemon=True)
        self._thread.start()
        return self

    def stop(self):
        """Stop the real-time driver and join its background thread; returns
        ``self``.

        The beat the clock reached is **held**: `beats` keeps reporting it
        while stopped, and a later `start` resumes from it. What is queued
        stays queued (`clear` drops it)."""
        if isinstance(self.timebase, LogicalTimebase):
            with self._cond:
                self._logical_beat = self.beats()
                self._halted = True
                self._running = False
            return self
        with self._cond:
            # Freeze the beat first: from here `beats()` reports it, because
            # the clock is no longer running. The two origins are deliberately
            # *not* cleared -- `_wake` runs outside this lock, and a Server
            # emitting there reads them; they stay the correct origins of the
            # beat axis a later `start` resumes.
            self._logical_beat = self.beats()
            self._running = False
            self._cond.notify_all()
        if self._thread is not None:
            self._thread.join(timeout=1.0)
            self._thread = None
        self._mode = "stopped"
        return self

    def run(self, seconds: float):
        """Convenience: run the RT driver for ``seconds`` then stop."""
        self.start()
        time.sleep(seconds)
        return self.stop()

    def _run_rt(self):
        while True:
            with self._cond:
                if not self._running:
                    break
                beat = self._queue.peek_time()
                # A frozen clock wakes nothing: its beat is held, so nothing
                # queued falls due until `thaw` moves the origin and notifies.
                if beat is None or self._frozen_at is not None:
                    self._cond.wait(timeout=0.05)
                    continue
                wait = self.beats2secs(beat) - (self._now() - self._mono_start)
                if wait > 0.0:
                    self._cond.wait(timeout=wait)
                    continue
                _, key = self._queue.pop_due(beat)
                item = self._take(key)
            # Outside the lock: emitting/sending must not block the queue.
            self._wake(item, beat)


def _drive_offline(tb, until, max_steps):
    """Wakes, in order of seconds, whatever is due across the clocks of the
    logical time ``tb``: the one routine a non-real-time run has, from which
    every clock's time is derived. Stops when nothing is due, or at the first
    item after ``until`` seconds."""
    steps = 0
    try:
        while True:
            best = None
            for clock in list(tb.clocks):
                if clock._halted or clock._mono_start is None or clock._frozen_at is not None:
                    continue
                beat = clock._queue.peek_time()
                if beat is None:
                    continue
                at = clock._mono_start + clock.beats2secs(beat)
                if best is None or at < best[0]:
                    best = (at, clock, beat)
            if best is None or (until is not None and best[0] > until):
                break
            steps += 1
            if max_steps is not None and steps > max_steps:
                raise RuntimeError(
                    f"render: still going after {max_steps} resumes -- "
                    f"the source does not end on its own"
                )
            at, clock, beat = best
            tb.advance_to(at)
            _, key = clock._queue.pop_due(beat)
            clock._mode = "nrt"
            clock._driven = True
            clock._logical_beat = beat
            waking, tb.waking = tb.waking, clock
            try:
                clock._wake(clock._take(key), beat)
            finally:
                tb.waking = waking
    finally:
        for clock in tb.clocks:
            if clock._mode == "nrt":
                clock._mode = "stopped"
