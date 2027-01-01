"""OSC destination interfaces (port of ``sc3/base/_oscinterface.py``).

The swap point that lets one clock + routine target real time **or** an NRT
score without changing the routine. Every interface speaks the same two calls --
``send_msg(target, addr, *args)`` and ``send_bundle(target, when, *messages)``
-- and declares a ``time_mode`` so the clock knows what ``when`` means:

- ``'unix'``  -- ``when`` is an absolute wall-clock instant (RT, sent now).
- ``'score'`` -- ``when`` is seconds from the render start (NRT, accumulated).

A *message* is a tuple ``(addr, arg1, ...)``. The timetag<->sample math lives in
the native core; this layer only encodes and routes.
"""

import collections
import socket
import threading
import time

from .._paths import loopback
from . import _osclib
from .loop import _call


class OscReceiver:
    """A UDP listener that demuxes incoming OSC to registered handlers -- the
    **input** counterpart of the output interfaces above, and the transport
    under `clausters.responders.OscFunc`.

    It binds its own socket (an ephemeral port by default, or a fixed ``port``
    so external apps can target it), runs a background thread that decodes each
    datagram through `clausters.base._osclib.decode_packet` (bundles unwrapped),
    and calls every registered handler with ``(addr, args, time, src)``. Each
    handler self-filters (by address, args, ...); the receiver itself stays a thin
    transport + demux, mirroring the server's single decode door.

    Dispatch threading:

    - With no ``clock``, handlers run **inline on the receiver thread** -- keep
      them quick and non-blocking (the golden rule), and to *sequence* in
      response, schedule a routine on a clock (non-blocking) rather than looping
      here.
    - With a ``clock``, each matched handler is dispatched via
      ``clock.sched(0.0, ...)`` so it runs on the clock thread with the running
      routine's logical time available. The same golden rule applies: a handler
      must not block the clock thread.

    A handler that raises loses that message, with its traceback on stderr, and
    nothing else: the thread goes on for every other one.
    """

    def __init__(self, port: int = 0, host: str = "127.0.0.1", clock=None):
        self._host = host
        self._port = port
        self.clock = clock
        self._sock = None
        self._thread = None
        self._running = False
        self._handlers = []
        self._lock = threading.Lock()

    @property
    def port(self) -> int:
        """The actually bound UDP port (resolves an ephemeral 0 once started)."""
        if self._sock is not None:
            return self._sock.getsockname()[1]
        return self._port

    def start(self):
        if self._running:
            return self
        self._sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self._sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self._sock.bind((self._host, self._port))
        self._sock.settimeout(0.1)
        self._running = True
        self._thread = threading.Thread(target=self._loop, name="OscReceiver", daemon=True)
        self._thread.start()
        return self

    def stop(self):
        self._running = False
        if self._thread is not None:
            self._thread.join(timeout=1.0)
            self._thread = None
        if self._sock is not None:
            self._sock.close()
            self._sock = None
        return self

    close = stop

    def send(self, target, addr, *args):
        """Send an OSC message out the receiver's own socket. Lets a responder
        reply on the port it listens on, and lets a client register ``/server_notify``
        from here so the server's pushes (e.g. ``/transport_query.reply``) come back to
        *this* socket and reach the responders. ``target`` is ``(host, port)``."""
        if self._sock is None:
            raise RuntimeError("OscReceiver.send before start()")
        self._sock.sendto(_osclib.message(addr, *args), target)

    def add(self, handler):
        """Register ``handler(addr, args, time, src)``; called for every
        decoded message. Returns ``handler`` so it can later be `remove`d."""
        with self._lock:
            self._handlers.append(handler)
        return handler

    def remove(self, handler):
        with self._lock:
            if handler in self._handlers:
                self._handlers.remove(handler)

    def _loop(self):
        while self._running:
            try:
                data, src = self._sock.recvfrom(65536)
            except (TimeoutError, OSError):
                continue
            if not data:
                continue
            try:
                messages = _osclib.decode_packet(data)
            except Exception:
                continue  # untrusted bytes: drop anything that won't decode
            for addr, args, when in messages:
                self._dispatch(addr, args, when, src)

    def _dispatch(self, addr, args, when, src):
        with self._lock:
            handlers = list(self._handlers)
        for handler in handlers:
            if self.clock is not None:
                self.clock.sched(0.0, lambda h=handler: h(addr, args, when, src))
            else:
                _call(lambda h=handler: h(addr, args, when, src))


class OscInterface:
    time_mode = "unix"

    #: Whether a packet on this carrier is free of the datagram ceiling. A
    #: stream (TCP, WebSocket, a kernel comm) frames its own packets, so a
    #: bulk round trip can use the server's whole frame ceiling; a datagram
    #: carrier must stay under `_UDP_MAX` and keeps the classic chunk. Read by
    #: `clausters.defs.Server._bulk_chunk`, which is why it is a capability
    #: here rather than a list of types there -- a carrier this module never
    #: heard of answers the question for itself.
    stream = False

    def send_msg(self, target, addr, *args):
        raise NotImplementedError(f"{type(self).__name__}.send_msg")

    def send_bundle(self, target, when, *messages):
        raise NotImplementedError(f"{type(self).__name__}.send_bundle")

    def recv(self, timeout):
        """One reply packet, or ``None``. Only real-time interfaces reply; the
        default (NRT/one-way) has nothing to return."""
        return None

    def shares_files(self, host) -> bool:
        """Whether the process at the other end, at ``host``, opens the files
        this one does: what decides that a relative path is sent absolute. A
        carrier over the network answers by the address."""
        return loopback(host)

    def fileno(self):
        """The descriptor an event loop can wait on, or ``None`` when this
        carrier has none (a ring buffer, an in-process double).

        What it is for: a `clausters.base.loop.EventLoop` waits on every source
        at once and reads with **no timeout of its own** once one is ready --
        which is also what keeps this interface's timeout juggling off the
        sending thread, since a zero-timeout read leaves the socket blocking
        again before a `send_msg` on another thread can see otherwise.
        """
        return None

    def disconnect(self):
        """**Drop the connection to the peer, keeping this interface usable.**

        Not `close`, which ends the interface: after this, the next send
        reconnects on its own. It is what a handle calls when it *knows* the
        server on the other side is going away -- `clausters.defs.Server.quit`
        sends ``/server_quit`` and then says so here -- because no socket can
        tell it: a stream whose peer has closed accepts one more send into the
        kernel's buffer and only then starts raising, so a handle that kept it
        would lose a command and get a reply timeout that names nothing.

        A carrier with no connection to drop (UDP, a score, an in-process
        engine) does nothing and is right to: a datagram socket outlives the
        server it addresses.
        """

    def close(self):
        pass


#: The most bytes one UDP datagram can carry (the IPv4 ceiling minus headers).
#: A packet over this cannot be sent at all -- the OS rejects it -- so the UDP
#: interface refuses it early with an error naming the transport that can.
_UDP_MAX = 65507


class OscUdpInterface(OscInterface):
    """Real-time UDP: messages and bundles go out the socket immediately, and
    the server's replies come back to the bound socket (so the Server can do
    request/reply over the same interface)."""

    time_mode = "unix"

    def __init__(self):
        self._sock = None

    def start(self):
        self._sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        # Bind so the server's replies have somewhere to return.
        self._sock.bind(("127.0.0.1", 0))
        return self

    def stop(self):
        if self._sock is not None:
            self._sock.close()
            self._sock = None

    close = stop

    def _ensure(self):
        if self._sock is None:
            self.start()

    def send_msg(self, target, addr, *args):
        self._ensure()
        self._sock.sendto(self._checked(_osclib.message(addr, *args), addr), target)

    def send_bundle(self, target, when, *messages):
        self._ensure()
        packets = [_osclib.message(*m) for m in messages]
        self._sock.sendto(self._checked(_osclib.bundle_at(when, *packets), "bundle"), target)

    @staticmethod
    def _checked(data: bytes, what) -> bytes:
        if len(data) > _UDP_MAX:
            raise ValueError(
                f"OSC packet ({what}) is {len(data)} bytes, over the "
                f"{_UDP_MAX}-byte UDP datagram cap; use the TCP transport "
                f"(the default) for payloads this large")
        return data

    def fileno(self):
        self._ensure()
        return self._sock.fileno()

    def recv(self, timeout):
        self._ensure()
        self._sock.settimeout(timeout)
        try:
            data, _ = self._sock.recvfrom(65536)
            return data
        except (TimeoutError, OSError):
            return None
        finally:
            # Blocking again on the way out: the timeout is the socket's, so
            # one left behind would govern `sendto` too. See the same `finally`
            # in `OscTcpInterface._recv_into_buf`, where it is what a resize
            # found.
            self._sock.settimeout(None)


class OscTcpInterface(OscInterface):
    """Real-time TCP, length-prefixed. Each OSC packet -- message or
    bundle -- goes out as a 4-byte big-endian length followed by the bytes, the
    same framing scsynth uses and the server's ``osc::tcp`` expects; replies
    arrive framed the same way over the one connection. A drop-in for
    `OscUdpInterface` (the ``target`` argument is ignored: the connection
    already knows its peer). The server listens on TCP by default, at the same
    port as UDP (``--no-tcp`` disables it)."""

    time_mode = "unix"
    stream = True

    def __init__(self, host: str = "127.0.0.1", port: int = 57110):
        self.host = host
        self.port = port
        self._sock = None
        self._buf = b""        # leftover bytes between framed reads
        #: Held over the socket's **timeout**, not over the wait. A timeout in
        #: Python belongs to the socket rather than to the call that set it, so
        #: a read on an event loop's thread and a send on the script's can see
        #: each other's: this makes the two atomic against one another. An
        #: event loop reads with ``timeout=0``, so it never holds this while
        #: waiting -- the waiting is the loop's, over `fileno`.
        self._io = threading.RLock()
        #: Whether the **peer** closed this connection. A stream socket at
        #: end-of-file is readable for ever, so a loop selecting on it and
        #: reading nothing spins a whole core -- which is what a host that
        #: crashed or was killed used to cost its client. It is remembered
        #: rather than answered by trying, because the only way to *ask* is to
        #: read, and by then the answer is gone.
        self._gone = False

    def start(self):
        self._sock = socket.create_connection((self.host, self.port))
        self._sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self._gone = False
        return self

    def stop(self):
        if self._sock is not None:
            self._sock.close()
            self._sock = None
        self._buf = b""

    close = stop
    #: Dropping the connection *is* closing the socket here; `_ensure` opens a
    #: new one on the next send, so the interface survives its server.
    disconnect = stop

    def gone(self) -> bool:
        """Whether the peer closed this connection.

        What an event loop asks before waiting on the descriptor again: a
        stream at end-of-file stays readable, so a source nobody drops is a
        source the loop wakes on for ever.
        """
        return self._gone

    def _ensure(self):
        if self._sock is None:
            self.start()

    @staticmethod
    def _frame(payload: bytes) -> bytes:
        return len(payload).to_bytes(4, "big") + payload

    def fileno(self):
        self._ensure()
        return self._sock.fileno()

    def send_msg(self, target, addr, *args):
        self._ensure()
        with self._io:
            self._sock.sendall(self._frame(_osclib.message(addr, *args)))

    def send_bundle(self, target, when, *messages):
        self._ensure()
        packets = [_osclib.message(*m) for m in messages]
        with self._io:
            self._sock.sendall(self._frame(_osclib.bundle_at(when, *packets)))

    def _recv_into_buf(self, timeout) -> bool:
        """Reads one chunk into ``_buf`` within ``timeout``; False on
        timeout/close.

        The socket goes back to **blocking** on the way out, and that is not
        housekeeping. A timeout in Python belongs to the *socket*, not to the
        call that set it, so one left behind governs the next ``sendall`` as
        well -- and `recv` walks this with a shrinking remainder, so a request
        that spends its budget leaves microseconds on it. The next send that
        cannot complete at once then raises instead of waiting, which is a
        send this client never gave a deadline to.
        """
        with self._io:
            self._sock.settimeout(timeout)
            try:
                chunk = self._sock.recv(65536)
            except (TimeoutError, OSError):
                return False
            finally:
                self._sock.settimeout(None)
        if not chunk:
            # **End of file: the peer is gone**, which is not the same answer
            # as "nothing yet" even though both read as no packet. Said out
            # loud (`gone`) so the loop drops this source instead of waking on
            # a descriptor that will be readable for ever.
            self._gone = True
            return False
        self._buf += chunk
        return True

    def recv(self, timeout):
        """One reply packet (the bytes inside a frame), or ``None``. Reassembles
        the 4-byte length prefix and payload across TCP segments."""
        self._ensure()
        deadline = time.monotonic() + timeout
        read = False
        while True:
            if len(self._buf) >= 4:
                length = int.from_bytes(self._buf[:4], "big")
                if len(self._buf) >= 4 + length:
                    packet = self._buf[4:4 + length]
                    self._buf = self._buf[4 + length:]
                    return packet
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                # **A zero timeout still reads once.** It means "whatever is
                # there now", which is exactly what an event loop asks for after
                # its own wait has said the socket is ready -- and answering it
                # by returning without touching the socket left such a loop
                # spinning on a readable descriptor it never drained.
                if read:
                    return None
                remaining = 0.0
            read = True
            if not self._recv_into_buf(max(0.0, remaining)):
                return None


class OscWsInterface(OscInterface):
    """Real-time WebSocket. Each OSC packet -- message or bundle -- goes out as one
    WebSocket binary message and replies arrive the same way, the framing the
    server's ``osc::ws`` expects (the frame *is* the packet boundary, so there is
    no length prefix, unlike `OscTcpInterface`). A drop-in for the other
    interfaces (the ``target`` argument is ignored: the connection already knows
    its peer). Start the server with ``--ws`` (a ``ws``-feature build).

    The handshake and framing live in the **native core**
    (`clausters._native.WsClient`, ``tungstenite``) -- the same WebSocket
    implementation the server uses, reached by ctypes like the shm/embed
    transports -- so there is no second implementation to maintain here. This is
    the transport a browser can reach (it cannot open raw UDP or map shared
    memory); the browser itself uses the native ``WebSocket`` API
    (`crates/clausters-server/examples/ws_ping.html`), not this class. ``wss://`` (TLS) is out of scope."""

    time_mode = "unix"
    stream = True

    def __init__(self, host: str = "127.0.0.1", port: int = 57120, path: str = "/"):
        self.host = host
        self.port = port
        self.path = path
        self._conn = None

    def start(self):
        from .._native import WsClient

        self._conn = WsClient(self.host, self.port, self.path)
        return self

    def stop(self):
        if self._conn is not None:
            self._conn.close()
            self._conn = None

    close = stop
    #: As in `OscTcpInterface`: the next send opens a new connection.
    disconnect = stop

    def _ensure(self):
        if self._conn is None:
            self.start()

    def send_msg(self, target, addr, *args):
        self._ensure()
        self._conn.send(_osclib.message(addr, *args))

    def send_bundle(self, target, when, *messages):
        self._ensure()
        packets = [_osclib.message(*m) for m in messages]
        self._conn.send(_osclib.bundle_at(when, *packets))

    def recv(self, timeout):
        """One reply packet (a binary message's bytes), or ``None`` on timeout."""
        self._ensure()
        return self._conn.recv(timeout)


class OscScore:
    """Accumulated NRT bundles, ordered by time, serialized to a binary score
    (`[i32 len][packet]...`) that the offline renderer consumes.

    An **OSC score**: timed messages for a render, not a symbolic score (the
    notation `Score` of `clausters.notation`), which shares the word and
    nothing else."""

    def __init__(self):
        self.bundles = []  # (time_seconds, packet_bytes)

    def add(self, time_seconds, packet_bytes):
        self.bundles.append((time_seconds, packet_bytes))

    @property
    def end(self) -> "float | None":
        """The time of the latest bundle, in seconds -- where a render of this
        score ends -- or ``None`` for an empty score."""
        return max((t for t, _ in self.bundles), default=None)

    def bytes(self) -> bytes:
        return _osclib.timed_score(self.bundles)


class OscNrtInterface(OscInterface):
    """Non-real-time: instead of sending, accumulate timetagged bundles into an
    `OscScore` for an offline render."""

    time_mode = "score"

    def shares_files(self, host) -> bool:
        return False  # rendered where it is run

    def __init__(self):
        self.score = OscScore()

    def send_msg(self, target, addr, *args):
        self.send_bundle(target, 0.0, (addr, *args))

    def send_bundle(self, target, when, *messages):
        packets = [_osclib.message(*m) for m in messages]
        self.score.add(when, _osclib.score_bundle(when, *packets))

    def close_score(self, tail: float) -> None:
        """**End the score ``tail`` seconds after its last bundle**, so what
        the last event set going -- a note's release, an echo -- is rendered to
        its end. A render ends a score on its last bundle, and an empty one is
        how a length is said without doing anything; ``0`` leaves the score
        ending where it does. What both `clausters.render` and
        `clausters.Session.render` end a take with."""
        if tail < 0:
            raise ValueError(f"tail is a duration, and {tail} is negative")
        end = self.score.end
        if end is not None and tail > 0:
            self.send_bundle(None, end + float(tail))

    def render(self, sample_rate: float = 48_000.0, channels: int = 2,
               workers: int = 0, path=None, seed: int | None = None,
               sample_format: str = "float"):
        """Renders the accumulated score, and reports what that did.

        This is where a score becomes audio -- `clausters.defs.Server.render`
        and `clausters.Session.render` are the surfaces, this is the one
        implementation, because the score is this interface's own.

        The render ends on the score's last bundle -- scsynth semantics (its
        commands do not sound); `close_score` is how a caller gives what the
        last event set going the time to ring out. ``workers`` adds DSP threads
        for the score's parallel groups.

        Returns a `clausters.render.RenderStats` either way. ``path`` chooses
        **where the audio goes, not whether there is a result**: without it the
        samples ride in ``stats.samples`` (through the embed transport); with
        it the server's own ``--nrt`` renderer writes the file and
        ``stats.samples`` is ``None``.

        ``seed`` starts the render's stochastic UGens; ``None`` draws a fresh
        one, so a score with noise in it is a new take every time. The seed
        used comes back in ``stats.seed`` -- hand it back to replay that take.
        """
        from .. import ipc
        from ..render import RenderStats, _render_to_file

        if path is not None:
            return _render_to_file(self.score.bytes(), path, sample_rate,
                                  channels, workers, seed, sample_format)
        samples, frames, events, used = ipc.render(
            self.score.bytes(), sample_rate=sample_rate, channels=channels,
            workers=workers, seed=seed)
        peak, rms = ipc._stats_per_channel(samples, channels)
        return RenderStats(frames=frames, channels=channels,
                           sample_rate=sample_rate, events=events, peak=peak,
                           rms=rms, seed=used, samples=samples)


class OscRingInterface(OscInterface):
    """What the two carriers whose replies come over a **ring** have in
    common (`OscShmInterface`, `OscEmbedInterface`): one ring brings the
    answers and what the server pushes, and it is polled, with nothing to
    wait on. ``server`` is the handle polled; ``None`` once closed."""

    server = None

    def __init__(self):
        self._reading = threading.Lock()
        #: packets read past while looking for the pushes (`sift`), still to be
        #: received.
        self._kept = collections.deque(maxlen=1024)

    def _poll(self):
        with self._reading:
            if self._kept:
                return self._kept.popleft()
            return self.server.poll() if self.server is not None else None

    def recv(self, timeout):
        """One reply packet off the ring, or ``None`` within ``timeout``.
        Polls: the ring has no signal to wait on."""
        deadline = time.monotonic() + timeout
        while self.server is not None:
            reply = self._poll()
            if reply is not None:
                return reply
            if time.monotonic() >= deadline:
                return None
            time.sleep(0.001)
        return None

    def sift(self, take):
        """Offers every message waiting on the ring to ``take(addr, args)``
        and keeps, in order, those it answers false to."""
        with self._reading:
            waiting, self._kept = list(self._kept), collections.deque(maxlen=1024)
            while self.server is not None and (packet := self.server.poll()) is not None:
                waiting.append(packet)
        kept = [packet for packet in waiting if not take(*_osclib.decode(packet))]
        with self._reading:
            self._kept.extendleft(reversed(kept))


class OscShmInterface(OscRingInterface):
    """Real-time, same machine: a server **served at a shared-memory
    segment**, reached over the segment's ring.

    It encodes exactly like `OscUdpInterface` -- the same wire bytes, the
    same NTP-timetagged bundles -- and delivers each packet through the
    segment's command ring (`clausters.ipc.ShmClient`), reading replies off its
    reply ring. Nothing is lost and nothing is reordered: a full ring is
    backpressure, raised as `clausters.errors.CommandRingFull`, not a dropped
    datagram. A packet is bounded as a datagram is, so ``stream`` is false.

    It is how a session reaches **a GUI host's applications' engine**
    (`clausters.gui.GuiHost.engine`), the server every application of that
    host plays on, which has a segment and no socket. ``interface.server`` is
    the `ShmClient`, whose sample clock and control buses are read and
    written in the mapping directly.

    **A segment's ring has one client.** Its rings are single-producer and
    single-consumer, so a second interface on the same segment, in this
    process or another, is refused with `RuntimeError` while the first is
    open (a lock on the segment's file, which the system lets go of when the
    process ends): the session that holds the ring is the one to use.
    """

    time_mode = "unix"

    def shares_files(self, host) -> bool:
        return True  # a segment is this machine's

    def __init__(self, path: str):
        import fcntl

        from .. import ipc

        super().__init__()
        #: the segment's file.
        self.path = path
        self._lock = open(path, "rb")
        try:
            fcntl.flock(self._lock.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            self._lock.close()
            raise RuntimeError(
                f"another client holds the ring of {path}: a segment's ring has "
                f"one client, so use the session that holds it, or play on another "
                f"server: `Session.live(host, port)` reaches one running, and "
                f"`Server(port=...).boot()` starts one") from None
        #: the `clausters.ipc.ShmClient` mapping it: the counter a sample
        #: clock reads, and the ring this interface sends on.
        self.server = ipc.ShmClient(path)

    def check_open(self):
        """Raise `OSError` once this interface is closed: a closed ring sends
        nothing more, and opening it again is a new session's."""
        if self.server is None:
            raise OSError(
                f"this handle's ring to {self.path} was closed (`Server.close` or "
                "`Session.close`), so it sends nothing more; the engine runs on, "
                "and a new session on it (`Session.live`) reaches it again")

    def _push(self, packet: bytes):
        self.check_open()
        if not self.server.send(packet):
            from ..errors import CommandRingFull

            raise CommandRingFull(f"the command ring of {self.path} is full")

    def send_msg(self, target, addr, *args):
        self._push(_osclib.message(addr, *args))

    def send_bundle(self, target, when, *messages):
        packets = [_osclib.message(*m) for m in messages]
        self._push(_osclib.bundle_at(when, *packets))

    def close(self):
        if self.server is not None:
            self.server.close()
            self.server = None
        if self._lock is not None:
            self._lock.close()   # the ring's lock goes with it
            self._lock = None


class OscEmbedInterface(OscRingInterface):
    """Real-time, in-process: the embedded server as just another OSC
    destination.

    It encodes exactly like `OscUdpInterface` -- same wire bytes, same
    NTP-timetagged bundles -- but instead of a socket it delivers each packet to
    an in-process `clausters.ipc.Clausters` server by function call, and reads
    replies by polling it. The embedded server decodes those bytes through the
    very same command path as the networked one, and (running in this process)
    shares the wall clock the timetags are written against, so the timing
    semantics match UDP exactly.

    The point is uniformity: a `Server` / `Session` driven through this
    interface behaves identically to one over UDP/TCP -- the same routines,
    patterns and defs -- because the only thing that changed is the transport.
    ``target`` is ignored, like `OscTcpInterface` (the handle already knows its
    server).

    Pass an existing `Clausters` handle to share one embedded server across
    interfaces, or leave ``server=None`` to open (and own) a fresh one;
    `close` shuts down only a handle this interface created.
    """

    time_mode = "unix"

    def shares_files(self, host) -> bool:
        return True  # the engine is this process's

    def __init__(self, server=None, *, workers: int = 0, lib_path: str | None = None):
        from .. import ipc

        super().__init__()
        #: the embedded `clausters.ipc.Clausters` server this interface drives;
        #: reach its sample clock / control buses through ``interface.server``.
        self.server = server if server is not None else ipc.Clausters(workers=workers, lib_path=lib_path)
        #: only close the handle if we opened it (a shared one outlives us).
        self._owned = server is None

    def send_msg(self, target, addr, *args):
        self.server.send(_osclib.message(addr, *args))

    def send_bundle(self, target, when, *messages):
        packets = [_osclib.message(*m) for m in messages]
        self.server.send(_osclib.bundle_at(when, *packets))

    def close(self):
        if self._owned and self.server is not None:
            self.server.close()
            self.server = None
