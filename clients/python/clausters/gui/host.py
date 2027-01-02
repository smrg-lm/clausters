"""`GuiHost`: the client object that drives a ``clausters-gui`` host.

The GUI host is a *sibling OSC front* of the audio server: it speaks the same
OSC encoding over the same transports, only the vocabulary is ``/gui_*`` instead
of the audio commands. So `GuiHost` reuses the existing OSC interfaces
(`clausters.base.OscTcpInterface` by default -- the host listens on TCP at the
same port, so a ``/gui_def`` tree is not bounded by a UDP datagram --
`clausters.base.OscUdpInterface` with ``transport="udp"``) pointed at the
host's port rather than the server's, and builds messages with the existing
encoder -- there is no parallel wire code here. Keep the split: building the
GuiDef tree (see `clausters.gui.guidef`) is host-agnostic; only this object
talks to the host.

This is the request/reply face used at the skeleton milestone: ``define`` sends
a whole tree, ``set``/``free`` mutate it, and ``query`` round-trips a widget's
state back through ``/gui_info``. Event streams (``/gui_event``/``/gui_closed``)
flow through the responder model (`clausters.responders.OscFunc`) and are wired
up as the interactive widgets land.
"""

import atexit
import collections
import json
import queue
import threading
import time
import weakref
from dataclasses import dataclass, field
from typing import Any

from .. import _native
from ..base import _osclib
from ..base._oscinterface import OscTcpInterface, OscUdpInterface, OscWsInterface
from ..config import gui_config
from .._paths import sent
from ..log import log as _package_log
from ..project import Project
from .guidef import to_json, view as _view
from .handle import WindowHandle
from .ids import GuiIdAllocator
from .param import Param, _phase
from .theme import Theme
from ..errors import CaptureError, CommandError, ReplyTimeout

#: What this client sent the GUI host and what came back (`clausters.log`).
#: Silent unless asked.
log = _package_log.getChild("gui")

__all__ = ["GuiHost", "WidgetInfo", "DEFAULT_PORT"]


def _prop_args(props) -> list:
    """A prop table as flat ``key value ...`` OSC arguments.

    The one place a prop becomes a wire value, and it exists because there were
    two: a `/gui_set` coerced a flag and a **correction** did not, so an undo of
    a clip over samples -- whose window carries a ``loop`` -- crashed the editor
    on the way out. The web client had the rule once, at its own wire
    (`wireValue`), which is where it belongs.

    A ``bool`` rides as ``1``/``0``: OSC's own boolean tags carry no argument,
    so a flag has always been an int there. A structure rides as the JSON
    **string** every non-scalar prop already travels as (`points`, `notes`), a
    tuple as the list it is. **A number is never narrowed**: a fraction rides
    as a double, since a float holds a frame of a take of minutes only, and
    an int past what an int32 counts as a long.
    """
    args = []
    for k, v in props.items():
        if isinstance(v, bool):
            v = int(v)
        elif isinstance(v, float):
            v = _osclib.Float64(v)
        elif isinstance(v, (dict, list, tuple)):
            v = json.dumps(list(v) if isinstance(v, tuple) else v)
        args += [k, v]
    return args


@dataclass
class WidgetInfo:
    """What a widget **is now**, as `GuiHost.query` reports it: its ``type`` and
    the props it carries.

    A record like the server's (`clausters.defs.info`), and for the same reason:
    two fields addressed by name read better than a pair unpacked by position,
    and the web client answers with exactly this shape. Printing follows the
    same rule too -- ``repr`` names every field, ``str`` is the readable line.

    An empty ``type`` means the host has no such widget: it still answers, the
    way the server replies even on a miss.
    """

    type: str
    props: dict = field(default_factory=dict)

    def __str__(self) -> str:
        if not self.type:
            return "(no such widget)"
        shown = " ".join(
            f"{k}={v:g}" if isinstance(v, (int, float)) and not isinstance(v, bool)
            else f"{k}={v}"
            for k, v in self.props.items())
        return f"{self.type}{' ' + shown if shown else ''}"

#: The GUI host's default port, UDP and TCP alike (the host's
#: ``transport::DEFAULT_PORT``), clear of the audio server's family
#: (UDP/TCP 57110, WebSocket 57120).
DEFAULT_PORT = 57210

#: The environment variable an application names its own host in, for the
#: sessions it starts: a client there attaches to that host rather than
#: booting one, so the session's windows open in the application's window
#: (`named_host`). It holds an address per carrier the host listens on,
#: separated by spaces -- ``udp://host:port`` (whose port takes TCP as well)
#: and ``ws://host:port`` -- and each client takes the one it speaks.
HOST_VARIABLE = "CLAUSTERS_GUI_HOST"

#: **How long an attach waits for the host the environment names**, in
#: seconds. That host is the application's that started this session, so it
#: is there: it may only be busy (starting up, reading a project) when the
#: session first asks, and the session waits for it rather than finding no
#: host. A host that went away is still told, after this long.
NAMED_HOST_TIMEOUT = 10.0


def _project_in(answer: dict) -> "Project | None":
    """The project a ``/gui_project`` answered."""
    return Project(answer["root"]) if answer["root"] is not None else None


def named_host():
    """The host the environment names (`HOST_VARIABLE`) as ``(host, port)``,
    or ``None`` when it names none.

    An editor that runs a session tells it where its own host listens, so
    `clausters.Session.gui` and the ambient verbs attach there instead of
    booting a host of their own: the session's windows open in the editor's
    window, an application on a page of its own.
    """
    import os

    for spec in os.environ.get(HOST_VARIABLE, "").split():
        scheme, _, address = spec.rpartition("://")
        if scheme not in ("", "udp", "tcp"):
            continue
        host, _, port = address.rpartition(":")
        if port.isdigit():
            return (host or "127.0.0.1", int(port))
    return None

#: How long a `GuiHost.wait` sleeps between looks at what it is waiting for.
#: It is not a poll of the socket -- the loop delivers on its own thread -- only
#: how sharply a script notices that the last window went away.
_WAIT_STEP = 0.05


class GuiHost:
    """A connection to a running ``clausters-gui`` host.

    ``transport`` picks the carrier: ``"tcp"`` (default -- reliable, and a
    ``/gui_def`` tree with its blobs can be as large as the host's frame
    ceiling) or ``"udp"`` (each message must fit a datagram; for constrained
    setups or a host started with ``--no-tcp``).

    ``share`` takes one slice of the widget-id space instead of all of it, for
    a host with more than one client naming widgets on it -- the same
    arrangement, and the same arithmetic, as the audio
    `clausters.defs.Server`'s (`clausters.base.IdShare`).

    ``interface`` supplies an already-built `clausters.base.OscInterface`
    instead, and then ``transport`` is not consulted -- the same seam
    `clausters.defs.Server` has, for a carrier this module does not know
    about (a host reached over a carrier of the caller's own, a test double). The
    interface only has to speak the `clausters.base.OscInterface` protocol;
    ``port`` left at ``None`` is the config file's ``[gui].host_port``, and the
    host's default (57210) with none. ``host``/``port`` are still recorded as `target` for the sake of anything
    that reports where this client points.
    """

    def __init__(self, host: str = "127.0.0.1", port: "int | None" = None,
                 transport: str = "tcp", interface=None, share=None):
        if port is None:
            port = int(gui_config().get("host_port", DEFAULT_PORT))
        self.target = (host, port)
        #: whether this handle built its own carrier -- a supplied ``interface``
        #: may reach a host over something that does not answer a UDP probe, so
        #: `attach` does not verify one (the audio `clausters.defs.Server` draws
        #: the same line).
        self._own_carrier = interface is None
        #: The carrier, whichever the transport made it (see `Server.interface`).
        self._osc: Any
        if interface is not None:
            self._osc = interface
        elif transport == "tcp":
            self._osc = OscTcpInterface(host, port)
        elif transport == "udp":
            self._osc = OscUdpInterface()
        else:
            raise ValueError(f"unknown transport {transport!r} (tcp or udp)")
        #: window ids opened through `open` and not yet `close`d.
        self._open: set[int] = set()
        #: the applications' windows this client holds -- opened, or taken by
        #: their id -- until it closes them or lets go of them: what `stop`
        #: and the interpreter's exit let go of.
        self._apps: set[int] = set()
        #: the thread that renews the hold on them (`_renew`), while there
        #: is one; and what tells it the handle stopped.
        self._renewing: "threading.Thread | None" = None
        self._renew_lock = threading.Lock()
        self._stopped = threading.Event()
        #: the one widget-id namespace for this host client -- recycling, so a
        #: freed subtree's ids return to the pool (the GUI sibling of the audio
        #: server's `NodeIdAllocator`). Windows and widgets share it.
        self._alloc = GuiIdAllocator(share=share)
        #: id -> its child ids, for every widget this client defined -- the
        #: subtree `free` walks to return the whole branch's ids to the pool.
        self._children: dict[int, list[int]] = {}
        #: id -> the `clausters.gui.guidef.Source` objects that widget draws, so
        #: a freed widget stops being one of the live ends a `Source.set`
        #: pushes to.
        self._sources: dict[int, list] = {}
        #: window id -> the handle handed out for it, so a redraw can
        #: refresh it in place instead of orphaning the caller's copy.
        self._handles: dict = {}
        #: This host's event loop and the clock over it, both built on first
        #: use (`loop`, `clock`) and never before: a script that drives its own
        #: poll loop must not find a second thread on its socket.
        self._loop = None
        self._app = None
        #: What the loop hands every inbound message to before the handle
        #: callbacks -- an open `clausters.gui.editing.Editor`, which applies
        #: the ones naming its own widgets.
        #:
        #: **Held strongly, and that is the editor's lifetime**: an open window
        #: is a resource this host owns until it closes, so `clausters.gui.edit`
        #: can be called for its effect (`edit(curve)` and nothing else) without
        #: the editor being collected out from under the window. What ends it is
        #: the window closing, which unsubscribes.
        self._listeners: list = []
        #: Where a reply waits while the loop owns the socket. A reply is not an
        #: event: it belongs to whoever asked, and dispatching it would both
        #: lose it and hand a query's answer to a widget callback.
        self._replies: "queue.Queue" = queue.Queue()
        #: The seq the next application call is answered by.
        self._app_seq = 0
        #: id -> event handler (a `WidgetHandle.on_event`) and window id ->
        #: closed handler (a `WindowHandle.on_closed`), dispatched by `pump`.
        #: The stamp of the last ``/gui_event`` seen -- what `ack` answers. The
        #: host numbers every edit it emits so an owner's reply can name which
        #: one it is about; zero means nothing has arrived yet.
        self.last_seq = 0
        #: The document version the last ``/gui_event`` was made against -- what
        #: the host had been told when the hand let go. Zero means the host
        #: cannot say, which is what an owner that never reports a version
        #: leaves it with, and which an owner reads as *apply unchecked*.
        self.last_version = 0
        self._on_event: dict = {}
        #: id -> `Param`, the parameters this host has of this client.
        self._params: dict = {}
        #: the messages read and not handed on yet (`_next`).
        self._inbox: "collections.deque" = collections.deque()
        #: widget id -> {tag: callback} for the interface events (`on_press`,
        #: `on_release`, `on_click`). Kept apart from `_on_event` because they
        #: are a different vocabulary, not a filter over the same one, and
        #: because both may be registered on one widget at once.
        self._on_interface: dict = {}
        self._on_closed: dict = {}
        # window id -> the file of its samples `clausters.plot` spilled
        self._spilled: dict = {}
        # what an application left each closed window as (`/gui_closed`'s
        # second argument), until its handler takes it
        self._left: dict = {}
        # what is told when a hand moves what each window holds
        self._on_app_changed: dict = {}
        self._on_quit = None
        self._on_left = None
        # the session snapshot each window let go of (`/gui_closed`'s third
        # argument, `/gui_app_released`'s second), until its handler takes it
        self._left_snapshot: dict = {}
        # who is told a window let go of the session it was opened over
        self._on_released: dict = {}
        #: the ``clausters-gui`` process this host started and owns (`boot`), if
        #: any; stopped by `stop`. ``None`` when connected to a host it did not
        #: start.
        self._process = None

    def boot(self, server: "str | None" = None, *, shm: "str | None" = None,
             verbose: int = 0, data_dir=None, project=None, id_share=None, extra_args=(),
             ready_timeout: float = 10.0, adopt_ambient: bool = True,
             dock: bool = False) -> "GuiHost":
        """Start the ``clausters-gui`` process **this handle is for**, connect
        to it, and return ``self``.

        A `GuiHost` is a handle: constructing one runs nothing, and this is the
        verb that brings up what it points at. Unlike the audio server's, this
        handle's address does not move -- the port is the one given to the
        constructor (57210 by default) and the process is told to use it -- so
        booting only launches, waits, and starts the connection.

        Pair it with `stop`, which closes the connection and stops a process
        this booted. `clausters.Session.gui` does all of it wired to the
        session's server; this is the way to it without one.

        Args:
            server: the audio server address as ``"host:port"``, or ``None`` for
                a host with no client leg.
            shm: the audio server's shared-memory segment path to map (Unix
                only), or ``None`` to skip it.
            verbose: host log verbosity, like `clausters.defs.Server.boot`.
            data_dir: the host's ``--data-dir`` for its GuiDef store.
            project: the project the host is in: a `clausters.project.Project` or its
                folder, ``False`` for none, ``None`` for the one this program is
                in (`clausters.project.Project.find`).
            id_share: the `clausters.base.ids.IdShare` of the audio server's
                node ids, buses and buffers the host allocates from, when a
                script allocates on the same server
                (`clausters.defs.Server.split_share`); ``None`` gives the host
                the whole space.
            extra_args: extra host CLI tokens.
            ready_timeout: seconds to wait for the host to answer.
            adopt_ambient: make this the **ambient** host when none is
                registered (`clausters.gui.set_ambient_host`), so ``view.open()``,
                `clausters.plot` and `clausters.scope` land here instead of
                booting a second host. First-wins, exactly as
                `clausters.defs.Server.boot`'s ``adopt_default``: an ambient host
                already registered is not displaced.
            dock: open every window as a pane of **one** window of the
                host's, side by side, instead of a window each. A pane keeps
                its def, its events and its picture; only where it is drawn
                changes. A page's host is given its one canvas with the web
                client's ``gui.dock(element)``.

        Returns: ``self``, so ``GuiHost().boot()`` reads as one expression.
        """
        from ..launch import GuiProcess

        if dock:
            extra_args = (*extra_args, "--dock")
        self._process = GuiProcess(
            server=server, shm=shm, port=self.target[1], verbose=verbose,
            data_dir=data_dir, project=project, id_share=id_share, extra_args=extra_args,
            ready_timeout=ready_timeout).start()
        self.start()
        if adopt_ambient:
            self._adopt_ambient()
        return self

    def _adopt_ambient(self):
        """Register as the ambient host when none is, first-wins -- the mirror of
        `clausters.defs.Server.boot`'s ``adopt_default``."""
        from . import ambient_host, set_ambient_host

        if ambient_host() is None:
            set_ambient_host(self)

    def attach(self, *, timeout: float = 0.3, adopt_ambient: bool = True) -> "GuiHost":
        """Connect this handle to a host **already running** at its address, and
        return ``self``.

        The other half of `boot`, for the host nobody here started: one left
        behind by a script that ended, one launched from a terminal, one another
        process owns. Ownership is the difference and it runs through the pair --
        this handle did not start the process, so `stop` closes the connection
        and leaves the host standing, windows and all.

        Unlike a bare ``GuiHost(...).start()``, this **verifies**: a handle
        pointing where nobody answers raises here, rather than sending every
        later ``/gui_def`` into a void that reports nothing back.

        The probe goes over UDP whatever carrier this handle then talks over
        (`clausters.launch.gui_is_up`), so it says the host's front is bound,
        not that its TCP leg is up -- a host started with ``--no-tcp`` answers the
        probe and then refuses a ``transport="tcp"`` connection.

        Args:
            timeout: seconds to wait for the ``/gui_query`` probe.
            adopt_ambient: make this the ambient host when none is registered,
                exactly as `boot` does.

        Returns: ``self``, so ``GuiHost(port=...).attach()`` reads as one
        expression.
        """
        from ..errors import ServerError
        from ..launch import gui_is_up

        if self._own_carrier and not gui_is_up(*self.target, timeout=timeout):
            raise ServerError(
                f"no GUI host answers at {self.target[0]}:{self.target[1]} -- "
                "`boot()` one there, or point this handle where one is running")
        self.start()
        if adopt_ambient:
            self._adopt_ambient()
        return self

    def start(self) -> "GuiHost":
        self._stopped.clear()
        self._osc.start()
        _started.add(self)
        return self

    def stop(self):
        """Close the connection and, if this host `boot`-ed a ``clausters-gui``
        process, stop it too. A host it attached to stays, and the
        applications' windows this client holds there are let go of first,
        as `release_app` lets one go and as they are when the interpreter
        exits: they go on as the host's own, with their work, for the next
        client to take. A host that was the ambient one stops being it,
        and its `loop` -- and the `clock` over it -- end with it: the loop exists
        to drain this carrier, so it has nothing to do once the carrier is
        closed."""
        from . import ambient_host, set_ambient_host

        if ambient_host() is self:
            set_ambient_host(None)
        self._stopped.set()
        self._let_go()
        if self._loop is not None:
            # Before the carrier, not after: the loop waits on that descriptor,
            # and a closed socket under a running selector is an error nobody
            # asked for.
            self._loop.close()
            self._loop = None
            self._app = None
        self._osc.close()
        if self._process is not None:
            self._process.close()
            self._process = None

    def _let_go(self) -> None:
        """**Let go of every application window this client holds** on a
        host it did not boot -- one it booted ends with it: a
        ``/gui_app_release`` of each, answered to nobody, since the client is
        going. A client on UDP is never heard going: the host lets go of
        them once it stops renewing them, which is later; a client on TCP is
        heard, and the host lets go of them itself."""
        held, self._apps = self._apps, set()
        if self._process is not None:
            return
        for window in sorted(held):
            try:
                self._send("/gui_app_release", 0, window)
            except OSError:
                return

    def _hold(self, window: int) -> None:
        """**``window`` is this client's** until it closes it or lets go of
        it, and the hold on it is renewed meanwhile (`_renew`)."""
        with self._renew_lock:
            self._apps.add(int(window))
            if self._renewing is None and self._renews():
                self._renewing = threading.Thread(
                    target=self._renew, name="clausters-gui-renew", daemon=True)
                self._renewing.start()

    def _renews(self) -> bool:
        """Whether the host has to be told this client still holds its
        windows: over a connection it hears it close, and over UDP it hears
        nothing, so it holds them for a time (`RENEW_EVERY`)."""
        return not isinstance(self._osc, (OscTcpInterface, OscWsInterface))

    def _renew(self) -> None:
        """**``/gui_app_renew`` every `RENEW_EVERY` seconds while this client
        holds an application's window**: the host lets go of the windows of a
        client on UDP that stopped renewing, as it does of a connection's
        that closed, so a process killed outright leaves nothing held for
        long. Ends when nothing is held or the handle stops."""
        while not self._stopped.wait(RENEW_EVERY):
            with self._renew_lock:
                if not self._apps:
                    self._renewing = None
                    return
            try:
                self._send("/gui_app_renew")
            except OSError:
                pass
        with self._renew_lock:
            self._renewing = None

    # ---- windows: open / close (the tree is a `window`-rooted GuiDef) ----

    def alloc_id(self) -> int:
        """A fresh id, unique across everything this host client names --
        windows and widgets share the host's one recycling id namespace, so a
        widget id must not repeat across windows (`open` draws its window ids
        from the same pool). A freed subtree's ids return to the pool."""
        return self._alloc.alloc()

    def _send(self, addr: str, *args):
        """Every command this client sends the host goes out here.

        One door so the wire can be watched (`clausters.log`): the library is
        one half of a conversation, and when a widget does not do what a script
        asked, what actually went out is the first thing worth knowing and the
        one thing nothing else says.
        """
        log.debug("-> %s %s", addr, args)
        self._osc.send_msg(self.target, addr, *args)

    @property
    def ids(self):
        """This host client's widget-id namespace
        (`clausters.gui.ids.GuiIdAllocator`).

        Exposed because a namespace is a **client-side resource**, not a verb of
        the protocol: an editor names its widgets in the host's table so that two
        editors on one host cannot pick the same number, and it reaches the table
        rather than asking the host to forward every call.
        """
        return self._alloc

    def open(self, tree: dict, *blobs: bytes, id: "int | None" = None) -> WindowHandle:
        """Open a window from a ``window``-rooted GuiDef and return its handle.

        A thin, id-managing wrapper over `define`: with ``id=None`` an id is
        assigned for you (and remembered so `close` / `close_all` can free it);
        pass an explicit ``id`` to name the root yourself. Id-less **widgets**
        inside ``tree`` are assigned too, in the copy that is sent -- the tree
        itself is untouched, so it can be opened again (see `define`). The returned
        `clausters.gui.handle.WindowHandle` **is** the window id (an ``int``) and
        also resolves the tree's ``name``d widgets: ``win["cutoff"].set(...)``.
        Editing the open window is `set`; closing it is `close`. Any trailing
        ``blobs`` ride along exactly as in `define`.

        **Any root opens.** A view with no parent is a window, so a root that is
        not one -- a `clausters.gui.guidef.layout`, a lone `clausters.gui.guidef.knob`
        -- is framed here in a window that **hugs** it: the frame is the client's,
        adds nothing but the OS window the wire needs (only a ``window``-rooted
        def becomes one), and is invisible to the handle, which goes on resolving
        the tree's names. Reach for `clausters.gui.guidef.view` when the window's
        own properties matter -- a title, a size, a theme -- since those are
        properties of a root nobody frames.

        **An open window is delivered to.** Opening starts this host's `loop`,
        so a `clausters.gui.handle.WidgetHandle.on_event` or an
        `clausters.gui.handle.WindowHandle.on_closed` fires from the moment it
        is registered, with nothing driving it -- the window is the thing that
        has events, so having one is what makes the loop necessary. `pump` and
        `poll` stand down from here on (see their notes), and a script that
        would rather drain the socket by hand builds its window with `define`,
        which opens nothing this client remembers."""
        if tree.get("type") != "window":
            tree = _view(tree, hug=True)
        if id is None:
            id = self.alloc_id()
        handle = self.define(id, tree, *blobs)
        self._open.add(int(id))
        _ = self.loop                   # an open window is delivered to
        return handle

    def server(self, server: str, *, shm: "str | None" = None, id_share=None):
        """``/gui_server`` -- point the host at the audio server it is a client
        of: its client leg to ``server`` (``"host:port"``), the shared-memory
        segment ``shm`` it maps where it can, and ``id_share``, its
        `clausters.base.ids.IdShare` of that server's ids.

        What `boot` gives a host it starts (``--server``, ``--shm``,
        ``--id-share``), for one this handle `attach`-ed to: how a session
        wires a host it did not boot, an editor's, to its own server.
        """
        share = "" if id_share is None else f"{id_share.index}/{id_share.of}"
        self._send("/gui_server", str(server), str(shm or ""), share)

    def close(self, id: int):
        """Close a window opened with `open` (or any widget subtree): ``/gui_free``
        frees the subtree and, for a ``window`` root, its OS window, and its ids
        return to the pool. The counterpart to `open`; `set` edits a window in
        between."""
        self.free(id)
        self._open.discard(int(id))

    def close_all(self):
        """Close every window still open through `open`. Handy at the end of a
        live session before dropping the host."""
        for id in list(self._open):
            self.close(id)

    def __enter__(self) -> "GuiHost":
        return self.start()

    def __exit__(self, *exc):
        self.stop()

    def define(self, id: int, tree: dict, *blobs: bytes) -> WindowHandle:
        """``/gui_def <id> <json> [blob...]`` -- build a whole widget tree in one
        message, returning its `clausters.gui.handle.WindowHandle`. Any trailing
        ``blobs`` (e.g. waveform samples from
        `clausters.gui.guidef.samples_to_blob`) ride alongside the JSON and are
        referenced by index from a widget's ``blob`` property.

        Widgets built **without an id** (`clausters.gui.guidef` builders take
        ``id=None``) get a fresh host-unique one here, in the **copy that is
        sent** -- the caller's tree is left as it was written. So one tree opens
        as many times as you like, each instance with its own ids, and the way
        to a widget is its name through the returned handle rather than an id
        read back out of the document. Ids you did pick are kept verbatim; they
        share one recycling namespace across every window on this host
        (allocation starts at 1000, so hand ids below 1000 never collide with
        assigned ones) -- and a hand-picked id on a subtree used **twice** in one
        tree is used twice, which the host answers by skipping the second.

        Any widget given a ``name`` is bound in the returned handle:
        ``define``/`open` walk the tree once, and ``win["cutoff"]`` resolves to
        that widget's `clausters.gui.handle.WidgetHandle`. Re-defining an
        existing id **redefines** it (the old subtree's ids return to the pool
        first, mirroring the host freeing the old subtree).

        **A redraw keeps a named widget's callback, and refreshes the handle you
        already hold** rather than handing back a second one. Both follow from
        what a name is for: the redefined tree gets fresh ids from the pool, so
        a handler kept under the old id would be orphaned (or, worse, fire for
        whatever widget inherited that number), and a `clausters.gui.handle.
        WindowHandle` captured before the redraw would resolve every name to an
        id that no longer means it. A callback belongs to the widget the name
        points at, not to the id it happened to have -- which is what lets an
        editor redraw its window (`clausters.gui.Editor.load`) without silently
        killing the transport bar beside it."""
        id = int(id)
        previous = self._handles.get(id)
        inherited: dict = {}
        inherited_hand: dict = {}
        root_handler = self._on_event.get(id)
        root_hand = self._on_interface.get(id)
        if id in self._children:
            if previous is not None:
                inherited = {name: self._on_event[wid]
                             for name, wid in previous._names.items()
                             if wid in self._on_event}
                # The interface handlers travel by name for the same reason:
                # `on_click` is a callback of the widget the name points at, and
                # a redrawn window that dropped them would look like a button
                # that stopped working.
                inherited_hand = {name: self._on_interface[wid]
                                  for name, wid in previous._names.items()
                                  if wid in self._on_interface}
            self._recycle_subtree(id, keep_root=True)
        names: dict = {}
        controls: dict = {}
        params: dict = {}
        doc = self._stamp(tree, id, names, controls, params)
        if params:
            doc["params"] = [document for _, document in params.values()]
        if root_handler is not None:
            self._on_event[id] = root_handler
        if root_hand is not None:
            self._on_interface[id] = root_hand
        for name, func in inherited.items():
            wid = names.get(name)
            if wid is not None:
                self._on_event[wid] = func
        for name, table in inherited_hand.items():
            wid = names.get(name)
            if wid is not None:
                self._on_interface[wid] = table
        self._send("/gui_def", id, to_json(doc), *blobs)
        for wid, (held_param, _) in params.items():
            if held_param is not None:
                held_param._declared(self, wid)
        if previous is not None:
            # Refreshed **in place**: one window is one handle, so every
            # reference the caller kept goes on resolving names correctly.
            previous._names.clear()
            previous._names.update(names)
            previous._controls.clear()
            previous._controls.update(controls)
            return previous
        handle = WindowHandle(self, id, names, controls)
        self._handles[id] = handle
        return handle

    def redefine(self, id: int, tree: dict, *blobs: bytes,
                 window: "int | None" = None) -> None:
        """``/gui_def <id> <json>`` on a widget **inside** an open window: build
        that subtree again and leave the rest of the window exactly as it is.

        `define` redefines a widget too -- the host frees the old subtree either
        way -- but it is written for a **window**: it replaces the handle's whole
        name map with the names of the tree it was handed, which for a subtree
        would leave the window resolving only that subtree's names. So this is
        the same message with the bookkeeping a part needs: the names under the
        old subtree go, the new ones join what the window already had, and the
        handle a script is holding stays the one it holds.

        Why it exists at all: a widget that appeared or went can only arrive by
        a definition, and doing that to the **window** rebuilds every widget in
        it -- so a clip dropped on one track took the zoom, the scroll and the
        selection of every other track with it. `/gui_def` names any widget, so
        the answer is to name the smallest one that changed.
        """
        id = int(id)
        held = self._handles.get(int(window)) if window is not None else None
        gone = self._subtree_ids(id)
        inherited = {name: self._on_event[wid]
                     for name, wid in (held._names.items() if held else ())
                     if wid in gone and wid in self._on_event}
        inherited_hand = {name: self._on_interface[wid]
                          for name, wid in (held._names.items() if held else ())
                          if wid in gone and wid in self._on_interface}
        root_handler = self._on_event.get(id)
        root_hand = self._on_interface.get(id)
        self._recycle_subtree(id, keep_root=True)
        names: dict = {}
        controls: dict = {}
        params: dict = {}
        doc = self._stamp(tree, id, names, controls, params)
        if params:
            doc["params"] = [document for _, document in params.values()]
        if root_handler is not None:
            self._on_event[id] = root_handler
        if root_hand is not None:
            self._on_interface[id] = root_hand
        for name, func in inherited.items():
            wid = names.get(name)
            if wid is not None:
                self._on_event[wid] = func
        for name, table in inherited_hand.items():
            wid = names.get(name)
            if wid is not None:
                self._on_interface[wid] = table
        self._send("/gui_def", id, to_json(doc), *blobs)
        for wid, (held_param, _) in params.items():
            if held_param is not None:
                held_param._declared(self, wid)
        if held is not None:
            # **Merged, not replaced**: what the window knows about the rest of
            # itself is not this subtree's to state.
            for name, wid in list(held._names.items()):
                if wid in gone:
                    held._names.pop(name, None)
            for wid in list(held._controls):
                if wid in gone:
                    held._controls.pop(wid, None)
            held._names.update(names)
            held._controls.update(controls)

    def _subtree_ids(self, id: int) -> set:
        """Every widget id under ``id``, itself included -- what a redefine is
        about to replace, read before it is replaced."""
        found = {int(id)}
        for cid in self._children.get(int(id), ()):
            found |= self._subtree_ids(cid)
        return found

    def load(self, name: str):
        """``/gui_load <name>`` -- instantiate a **persisted** GuiDef by name, the
        host replaying it as its saved ``/gui_def`` (it must have been started
        with a ``--data-dir``).

        The tree is the host's, not this client's: it carries the ids it was
        saved with, so nothing is allocated here and no `clausters.gui.handle.
        WindowHandle` comes back -- address its widgets with `set` / `free` by
        the ids the def declares.
        """
        self._send("/gui_load", name)

    def font(self, face: bytes, family: str | None = None):
        """``/gui_font <blob> [family]`` -- draw text with this typeface from now on.

        ``face`` is a raw TrueType/OpenType file (the host's rasterizer does not
        decompress WOFF2). A face is a property of the **host**, not of a
        window, so the call carries no id and every window it has open -- and
        every one it opens later -- draws with it.

        Loading one **relayouts nothing**: the size table never followed the
        typeface, so the same tree comes up the same size before and after and a
        face may be handed over at any point. What changes is that ``text_size``
        becomes continuous rather than quantized to half-steps of the cell,
        which a bitmap glyph's own pixels require.

        Until then the host draws with the faces it carries, a subset of
        DejaVu Sans and one of Noto Sans Devanagari under it, the same in a
        native window and in a page. The handed face replaces the first.
        Bytes it cannot read are logged and leave it on the face it had, and so
        does a host built without a rasterizer, which draws with its embedded
        bitmap face. Neither is an error here. The launch-time spelling is
        `clausters.launch.GuiProcess`'s
        ``font=`` (the host's ``--font``), for a face that should be in place
        before the first window opens.

        With a ``family`` the face draws that family instead of the
        interface: ``"mono"`` is code's face and ``"mono_bold"`` its bold
        weight, which the host otherwise draws in the JetBrains Mono it
        carries. An empty ``face`` gives that family the host's own face
        back.
        """
        if family is None:
            self._send("/gui_font", bytes(face))
        else:
            self._send("/gui_font", bytes(face), family)

    def theme(self, table: dict):
        """``/gui_theme <json>`` -- draw the chrome from these colors from now on.

        ``table`` is a partial ``{"role": "#rrggbb[aa]"}`` mapping: the same one
        a container's ``theme`` prop takes, scoped to the **host** rather than to
        a subtree. It carries no id for that reason -- a look is a property of the
        host, exactly as a typeface is -- and it is the base every theme group is
        resolved over, so handing one over re-resolves the groups in every open
        window and redraws them. A group overlays what it *inherits*, so moving
        the base moves what a group means.

        The reserved ``"look"`` key picks one of the host's two looks,
        ``"dark"`` (the default) or ``"light"``, under every role laid:
        ``theme({"look": "light"})`` is the light look with the colors the host
        was given before.

        A value that is itself a mapping is **an application's**, and holds in
        the windows that name it in their ``keys``:
        ``theme({"editor": {"look": "light"}, "audio": {"trace": "#4cc7f2"}})``.
        ``None`` gives a role, or an application's table, up: it goes back to
        what the configuration or the look says. The mappings named ``"dark"``
        and ``"light"`` hold the colors of that look alone. A whole theme, in
        place of the one in force, is `lay_theme`.

        Unknown roles and unreadable colors are logged by the host and skipped;
        nothing here is refused. The launch-time spelling is the host's own
        ``--theme <file.toml>`` (``[gui.theme]`` in the shared config), for a
        look that should be in place before the first window opens.
        """
        self._send("/gui_theme", json.dumps(dict(table)))

    def metrics(self, table: dict):
        """``/gui_metrics <json>`` -- lay out with these sizes from now on.

        `theme`'s counterpart for lengths: a partial ``{"role": number}`` mapping
        over the metrics every widget reads its paddings, strips and hit slop
        from. The reserved ``"scale"`` key generates the whole set at a density,
        under every role laid. An application's own sizes go in a mapping under
        its name and ``None`` gives one up, as in `theme`.

        Every window re-resolves the roles at its own scale and redraws. Same
        rules for what the host does not understand, and the launch-time spelling
        is the ``[gui.metrics]`` config table.
        """
        self._send("/gui_metrics", json.dumps(dict(table)))

    def style(self, scope: "str | None" = None, timeout: float = 5.0) -> dict:
        """``/gui_style``: **the tables in force**, whole, as the host draws
        from them: ``{"look", "theme", "metrics", "name", "themes",
        "warnings"}``.

        ``theme`` holds every color role with its ``"#rrggbb[aa]"`` and
        ``metrics`` every size role with its logical pixels, so a GuiDef may be
        built from them; ``look`` is ``"dark"`` or ``"light"``, ``name`` the
        name of the theme in force (``None`` for none) and ``themes`` the names
        of the ones the user keeps. ``scope`` reads an application's, by the
        name its windows give in their ``keys``: ``host.style("multitrack")``.
        """
        return self._app_request("/gui_style", json.dumps({"scope": scope}),
                                 timeout=timeout)

    def lay_theme(self, theme: "Theme | dict | str | None",
                  scope: "str | None" = None, timeout: float = 5.0) -> dict:
        """``/gui_style``: **put a whole theme in force**, in place of the one
        that was, in every window or in ``scope``'s alone; answers the tables
        in force after it (`style`), with a line in ``warnings`` for each role
        or color the host could not read, which it skipped.

        ``theme`` is a `clausters.gui.Theme`, its table, or the name of one the
        user keeps; ``None`` goes back to the one the user chose. What the
        user's configuration names, and what `theme` and `metrics` laid, stay
        over it. It holds for as long as the host runs: what a user chooses in
        the Theme menu is kept, and this is not.

        Raises `ValueError` for a name there is no theme by, or a table that is
        no theme.
        """
        laid = theme.data() if isinstance(theme, Theme) else theme
        request = {"lay": laid, "scope": scope}
        return self._app_request("/gui_style", json.dumps(request), timeout=timeout)

    def keys(self, table: dict):
        """``/gui_keys <json>`` -- perform these verbs on these keys from now on.

        ``table`` is a partial ``{"verb": "chord"}`` mapping, a value being one
        chord (``"Ctrl+Shift+Z"``, ``"Space"``, ``"F1"``) or a list of them, and
        ``[]`` unbinding the verb. It overlays the host's key table, and a chord
        means one verb: binding it here takes it from whatever had it. ``Ctrl``
        is the platform's command key -- Command on a Mac, where ``Cmd`` spells
        it too.

        A verb the host performs (``split``, ``copy``, ``play``, ...) moves to the
        new key. **Any other name is the application's**: pressing its chord
        reports ``<verb>`` from the window, or -- when the window's menu bar has
        an entry for that verb -- exactly the ``"menu" <verb>`` its pick reports,
        so a window with no chrome at all still has commands. A menu shows the
        chord beside every entry whose verb is bound.

        Chords that cannot be read are logged by the host and skipped. The
        launch-time spelling is the host's own ``--keys <file.toml>``
        (``[gui.keys]`` in the shared config), which is where a user changes
        them.
        """
        self._send("/gui_keys", json.dumps(dict(table)))

    def motion(self, on: bool):
        """``/gui_motion <0|1>`` -- whether what opens over a window comes in.

        On (the default), a list, a tip, a hover card and a dialog fade in and
        grow from 95 % of their size over a tenth of a second, a list or a tip
        sliding the last few pixels from the side it opens off; off, each
        appears at once. Nothing is drawn for it once each stands, and a
        capture always shows them standing.

        It is the host's, for every window. The launch-time spelling is the
        host's own ``--no-motion`` (``motion = false`` under ``[gui]`` in the
        shared config).
        """
        self._send("/gui_motion", 1 if on else 0)

    def verb(self, id, verb: str, timeout: "float | None" = None) -> None:
        """``/gui_verb <id> <verb>`` -- perform ``verb`` on window ``id`` (an id
        or a handle) as its key, its menu entry or its tool would, and return
        once it is done.

        The window's verbs are an API, and this is its door: the verb is
        offered to the focused element, the window's ``main`` view and the
        window, and one none of them performs goes to the window's owner as
        the window would tell it. What it edits reaches the owner as the same
        ``/gui_event`` a gesture sends. An editor calls it as
        ``editor.verb(name)``.

        **It returns once the host answers ``/gui_performed``**: on a window
        an application holds, once the application has answered the verb and
        the work it started (a render) has landed, so the next line of a
        script finds it done; on a window a client owns, once the host has
        performed it, the events it sent delivered. ``timeout`` bounds the
        wait, which has no limit by default, since a render takes as long as
        the take is.

        Raises `ValueError` with the reason when the window refused the verb
        -- not available now, a name it has no verb for, its owner's own
        reason -- which is what its status bar says;
        `clausters.errors.ReplyTimeout` past ``timeout``. Called from the
        event loop's own thread it would wait for what that thread has to
        deliver, so it raises `RuntimeError` instead.
        """
        if self._loop is not None and self._loop.is_current():
            raise RuntimeError(
                "verb() from the event loop's own thread would wait for what "
                "this thread is the one to deliver -- call it from the script")
        window = int(getattr(id, "id", id))
        self._send("/gui_verb", window, str(verb))
        while True:
            _, args = self._answer("/gui_performed", timeout)
            if args and int(args[0]) == window:
                break
        if len(args) > 2:
            raise ValueError(str(args[2]))

    def pointer(self, id, kind: str, x: float, y: float, mods: str = ""):
        """``/gui_pointer <id> <kind> <x> <y> [mods]`` -- a hand played to
        window ``id`` (an id or a handle): a ``"press"``, a ``"move"`` or a
        ``"release"`` of the primary button at ``(x, y)``, or a ``"context"``,
        the secondary button's press, which opens the context menu of what is
        there.

        The host hands it to the window's gesture machine as its own pointer
        input does, so a scripted drag *is* the drag: a move drags while the
        button is down and hovers otherwise, and what it edits reaches the
        owner as the gesture's ``/gui_event``. The point is in the window's
        device pixels, which are a capture's (`capture`): what is found in the
        picture is pointed at there. ``mods`` names the modifiers held for that
        one event, ``+``-separated (``"shift"``, ``"ctrl+alt"``); ``ctrl`` is
        the command key, as in a key table.
        """
        window = int(getattr(id, "id", id))
        args = [window, str(kind), float(x), float(y)]
        if mods:
            args.append(str(mods))
        self._send("/gui_pointer", *args)

    def press_key(self, id, key: str, mods: str = ""):
        """``/gui_keypress <id> <key> [mods]``: a key pressed on window ``id``
        (an id or a handle), with ``mods`` held for that one press.

        The host hands it to the window's one keyboard dispatch as its own
        keyboard does: an open list, the focus ring, the focused element, then
        the key table and the verb it names. ``key`` is spelled as a key table
        spells it, one character (``"a"``, ``"?"``) or a named key
        (``"space"``, ``"Enter"``, ``"Backspace"``, ``"Delete"``, ``"Left"``,
        ``"Home"``, ``"Escape"``, ``"Tab"``, ``"F5"``), and ``mods`` as
        `pointer`'s (``"shift"``, ``"ctrl+alt"``). A letter is what the
        keyboard would give: upper case under Shift alone, lower case under
        Ctrl or Alt. What it edits reaches the owner as the key's
        ``/gui_event``.
        """
        window = int(getattr(id, "id", id))
        args = [window, str(key)]
        if mods:
            args.append(str(mods))
        self._send("/gui_keypress", *args)

    def type_text(self, id, text: str):
        """``/gui_text <id> <text>``: ``text`` typed into window ``id`` (an
        id or a handle): each character pressed in turn with no modifier
        held, as the window types what an input method committed. A newline
        is Enter and a tab is Tab; a text holding any other control character
        is refused whole by the host.
        """
        self._send("/gui_text", int(getattr(id, "id", id)), str(text))

    def _hold_open(self, window: int) -> None:
        """``window``, which the host opened for this client without a
        ``/gui_app_open`` of its own (a box's roll), held open until its
        ``/gui_closed``."""
        self._open.add(int(window))
        self._hold(window)

    def capture(self, id, path, timeout: float = 5.0) -> str:
        """``/gui_capture <id> <path>`` -- write the picture of window ``id``
        (an id or a handle) to ``path`` as a PNG, and answer the path once the
        file is whole.

        The picture is the screen's: the host draws the window's frame with the
        same render the window is drawn with, into a texture of the window's
        size, and reads it back. Live views -- a meter, a playhead -- are where
        they are at the moment the host handles it.

        **It waits for the turns before it.** A verb or a gesture that edits
        goes to the window's owner, and the owner's corrections come back as
        ``/gui_set``s; a picture asked for at once could show the window before
        they arrived. So this first asks the host a question and waits for the
        answer, which comes after every event the host sent before it -- by
        then the owner has applied them all and sent what they answered -- and
        only then asks for the picture.

        A path means what it means to every verb that takes one: one of the
        host's disk, a relative one being this script's when the host is on
        this machine. Answers the path written. Raises `clausters.errors.CaptureError` when the host
        says it wrote nothing, and `clausters.errors.ReplyTimeout` when it does
        not answer within ``timeout`` seconds. Called from the event loop's own
        thread -- inside a callback -- it would wait for what that thread has to
        deliver, so it raises `RuntimeError` instead.
        """
        if self._loop is not None and self._loop.is_current():
            raise RuntimeError(
                "capture() from the event loop's own thread would wait for what "
                "this thread is the one to deliver -- call it from the script")
        window = int(getattr(id, "id", id))
        path = self._sent(path)
        # The turns before it: the answer to a question comes after every event
        # the host sent before, so once it is here the owner has had them all.
        self._send("/gui_query", window)
        self._answer("/gui_info", timeout)
        self._send("/gui_capture", window, path)
        _, args = self._answer("/gui_captured", timeout)
        if len(args) > 2:
            raise CaptureError(f"window {window}: {path}: {args[2]}")
        return path

    def activity(self, id, timeout: float = 1.0) -> dict:
        """``/gui_activity <window>`` -- **what window ``id`` costs**, and why.

        A dict of what the host did for the window since it opened: ``ticks``
        (frame ticks that reached it), ``whole``, ``live``, ``scroll``,
        ``parts`` and ``still`` (frames that drew the whole picture, only the
        live layers, the picture moved with a view that follows the cursor,
        the parts of it that changed, or found nothing to draw) with
        ``whole_us``, ``live_us``, ``scroll_us`` and ``parts_us`` (their
        time, in microseconds),
        ``clock_queries``, ``transport_queries``, ``read_backs`` and
        ``tree_queries`` (the questions a tick sent the server for it),
        ``fetches`` and ``fetched_bytes`` (what downloads brought it) and
        ``streamed`` (the buses and taps a page subscribes for it now), and
        what the drawn frames cost by phase in microseconds -- ``layout_us``
        (placing the tree), ``build_us`` (drawing it into meshes), ``upload_us``
        (writing them to the card), ``encode_us`` (recording the pass) and
        ``present_us`` (taking a drawable and presenting it) -- with
        ``uploaded_bytes`` and ``placed`` (widgets laid out). With
        them, ``visible`` (whether it can be seen) and ``demand``: the reasons
        it is ticking now -- ``"animated"``, ``"fed"``, ``"playhead"``,
        ``"recording"``, ``"fetching"``, ``"timer"``, ``"edge_scroll"``,
        ``"read_back"``, ``"node_tree"``, ``"midi"`` -- empty for a window with
        no recurring work. Two readings apart in time give what the window did
        in between.

        An empty dict means the host has no such window. Raises
        `clausters.errors.ReplyTimeout` when the host does not answer.
        """
        window = int(getattr(id, "id", id))
        self._send("/gui_activity", window)
        while True:
            _, args = self._answer("/gui_activity.reply", timeout)
            if args and int(args[0]) == window:
                break
        return _activity(args[1:])

    def profile(self, id, seconds: float = 5.0, timeout: float = 1.0) -> dict:
        """**What window ``id`` costs over the next ``seconds``**: two
        `activity` readings that far apart, and what moved between them.

        The host's counterpart of `clausters.defs.Server.profile`: start what
        should be measured, call this, and read where the window's time went
        -- its ticks, its frames by kind and each frame phase in
        microseconds, the bytes it uploaded and the queries and downloads it
        asked for. Every counter is the difference over the window, and
        ``seconds`` the window as this client measured it; ``visible`` and
        ``demand`` are as they stand at its end.
        ``print(format_window_profile(profile))`` reads it out.

        Blocking for ``seconds``. An empty dict means the host has no such
        window.
        """
        first = self.activity(id, timeout)
        if not first:
            return {}
        started = time.monotonic()
        time.sleep(seconds)
        second = self.activity(id, timeout)
        if not second:
            return {}
        return _difference(first, second, time.monotonic() - started)

    def _answer(self, want: str, timeout: "float | None"):
        """The next ``want`` reply as ``(addr, args)``, delivering every event
        that arrives before it; `clausters.errors.ReplyTimeout` past
        ``timeout``, and no limit with ``None``.

        With the loop running the replies come through its slot and the events
        are already being delivered; without it the socket is read here, and
        the events met on the way are delivered as the loop would."""
        deadline = None if timeout is None else time.monotonic() + timeout
        while True:
            left = _WAIT_STEP if deadline is None else deadline - time.monotonic()
            if left <= 0:
                raise ReplyTimeout(f"no {want} within {timeout}s")
            if self.looping:
                try:
                    addr, args = self._replies.get(timeout=left)
                except queue.Empty:
                    continue
            else:
                msg = self.poll(min(left, _WAIT_STEP))
                if msg is None:
                    continue
                addr, args = msg
            if addr == want:
                return addr, args
            if addr not in _HostSource.REPLIES:
                self.deliver(addr, args)

    def _sent(self, path) -> str:
        """``path`` as a message to this host names a file
        (`clausters._paths.sent`)."""
        return sent(path, self._osc, self.target[0])

    def open_app(self, app: str, options: "dict | None" = None,
                 timeout: "float | None" = None) -> int:
        """``/gui_app_open``: **open an application this host owns**, and
        answer the window it opened in, the handle `call_app` names.

        ``app`` names which (``"audio"``, the audio editor) and ``options`` how
        it opens (``{"path": ..., "title": ...}``). The window is the host's:
        its gestures are answered by the application, in the host's process,
        and reach no script; the script is told ``/gui_closed`` when it goes.
        A close of the window with unsaved work asks first, unless the
        options say ``"keeps": True``: the script keeps what the window edits.

        Raises the error the host answered with (`ValueError` for options it
        cannot take), and `clausters.errors.ReplyTimeout` past ``timeout``,
        which has no limit by default: the window is answered once its file is
        open, and a take nobody measured is read whole for that, as long as it
        is.
        """
        answer = self._app_request("/gui_app_open", str(app), json.dumps(dict(options or {})),
                                   timeout=timeout)
        window = int(answer["window"])
        # open until its `/gui_closed`, as a window this client opened is
        self._open.add(window)
        self._hold(window)
        return window

    def midi_inputs(self, timeout: float = 5.0) -> "list[str]":
        """``/gui_midi_inputs``: **the MIDI inputs there are**, by name: the
        devices connected and the fixed ports the preferences name
        (``set_preferences({"midi": {"inputs": [...]}})``). A track or a roll
        takes one by its name
        (`clausters.gui.editing.MultitrackEditor.midi_input`).

        Raises `clausters.errors.ReplyTimeout` past ``timeout``."""
        return list(self._app_request("/gui_midi_inputs", timeout=timeout) or [])

    def midi_outputs(self, timeout: float = 5.0) -> "list[str]":
        """``/gui_midi_outputs``: **the MIDI outputs there are**, by name, as
        `midi_inputs` lists the inputs. A track, a box of notes, a roll or a
        score plays out of one by its name
        (`clausters.gui.editing.MultitrackEditor.midi_output`).

        Raises `clausters.errors.ReplyTimeout` past ``timeout``."""
        return list(self._app_request("/gui_midi_outputs", timeout=timeout) or [])

    def app_windows(self, timeout: float = 5.0) -> list:
        """``/gui_app_list``: **the applications' windows this host holds**,
        whoever opened them -- this script, another client, a menu or a
        hand -- one ``{"window", "app", "title", "held", "path"}`` each,
        ``held`` whether a client holds it and ``path`` the file its
        document is in, or ``None``. One no client holds is taken by its id
        (`clausters.gui.editing.open_app` with ``window``).

        Raises `clausters.errors.ReplyTimeout` past ``timeout``."""
        return list(self._app_request("/gui_app_list", timeout=timeout) or [])

    def release_app(self, id, timeout: float = 5.0) -> dict:
        """``/gui_app_release``: **let go of the application's window
        ``id``** (an id or a handle) this script holds: it goes on as the
        host's own, asking before a close loses work, until a client takes it
        by its id. Answers ``{"left", "snapshot"}``, what the window would
        leave if it closed now, which the handler's structure settles from.

        Raises `ValueError` for a window that holds no application or that
        another client holds."""
        window = int(getattr(id, "id", id))
        answer = self._app_request("/gui_app_release", window, timeout=timeout) or {}
        # the window is no longer this script's: its close is not told here,
        # and what it would leave is kept as a close's is, for its handler
        self._open.discard(window)
        self._apps.discard(window)
        self._on_closed.pop(window, None)
        if answer.get("left") is not None:
            self._left[window] = answer["left"]
        if answer.get("snapshot") is not None:
            self._left_snapshot[window] = answer["snapshot"]
        return answer

    def engine(self, timeout: float = 10.0) -> dict:
        """``/gui_engine``: **the applications' engine, as a client reaches
        it** -- the engine every application this host opens plays on.

        Answers ``{"shm": path, "share": [index, of]}``: the shared-memory
        segment the engine is served at, which a session attaches to over
        its ring (`clausters.Session.live` with ``shm=path``), and the share
        of the engine's ids a client allocates from, beside the
        applications' own. A host on a display opens the engine as it
        starts; a headless host opens it at this call, and answers once it
        is open.

        Raises `clausters.errors.CommandError` when the engine could not be
        opened or has no segment, and `clausters.errors.ReplyTimeout` past
        ``timeout``.
        """
        return self._app_request("/gui_engine", timeout=timeout)

    def current_project(self, timeout: float = 5.0) -> "Project | None":
        """``/gui_project``: **the project this host is in**, or ``None``."""
        return _project_in(self._app_request("/gui_project", timeout=timeout))

    def open_project(self, project, timeout: "float | None" = None) -> "Project | None":
        """``/gui_project``: **put the running host in another project**, a
        `clausters.project.Project` or its folder, and answer the one it is in
        then. What an editor does, and a program that opens a project after its
        host started; a host is booted in one with `boot`'s ``project``.

        The applications' windows close, since they play on the one engine and
        its defs are the project's, and so do the documents of the client that
        quits the application (`dock_call` ``own_quit``), as an editor closes
        its files. With unsaved work in them the host asks, as a quit does, and this answers once a hand has: the project the host was
        in, when it was cancelled. ``timeout`` bounds that wait, which has no
        limit by default.

        Raises `ValueError` for a folder that is no project, and
        `clausters.errors.CommandError` while the host is asking already or
        when another program has the project open: a project is open in one
        program at a time, and that one is brought to the front.
        """
        folder = project.root if isinstance(project, Project) else self._sent(project)
        return _project_in(self._app_request("/gui_project", str(folder), timeout=timeout))

    def close_project(self, timeout: "float | None" = None) -> "Project | None":
        """``/gui_project``: **take the running host out of its project**, into
        none, by `open_project`'s rule. Answers the project it is in then:
        ``None``, or the same one when a hand cancelled."""
        return _project_in(self._app_request("/gui_project", "", timeout=timeout))

    def project_entry(self, key: str, timeout: float = 5.0):
        """``/gui_keep``: **what an owner keeps of the project this host is
        in**, under ``key``, or ``None`` where it keeps nothing yet.

        Each owner keeps one entry of a project under a key of its own (a
        program's name), as JSON the host never reads: what the person had
        open, how it was arranged. The host keeps it among the user's data,
        by the project's folder, never in the folder. The key ``"host"`` is
        the host's own: the applications' windows it opens again when it
        goes into the project, and where each application's panels stand.

        Raises `clausters.errors.CommandError` where the host is in no
        project.
        """
        return self._app_request("/gui_keep", key, timeout=timeout)["entry"]

    def keep_project_entry(self, key: str, entry, timeout: float = 5.0) -> None:
        """``/gui_keep``: **keep ``entry`` of the project this host is in**,
        under ``key`` (`project_entry`'s rule); ``None`` keeps nothing more.

        Raises `clausters.errors.CommandError` where the host is in no
        project.
        """
        self._app_request("/gui_keep", key, json.dumps(entry), timeout=timeout)

    def preferences(self, timeout: float = 5.0) -> dict:
        """``/gui_preferences``: **what the reader chose for each
        application**, ``{application: {key: value}}``, every preference in
        force: the audio editor's, the multitrack's, the notes editor's and
        the score editor's, by the name each is opened with, and
        ``"engine"``'s, the engine all of them play on: its ``output`` and
        ``input`` devices by name (empty for the machine's), ``rate`` in Hz,
        ``period`` in frames and ``channels`` (0 for the device's own), and
        ``workers``, the threads it computes on (-1 for as many as suit the
        machine), and ``buffers`` and ``nodes``, how many it has room for (0
        for its default), which are taken the next time the host starts.

        A preference is in force as it is chosen: every window of the
        application open then changes as its View menu would change it, and
        every window opened after starts with it. What a window's menu changes
        stays that window's until the preference is chosen again; what a
        document keeps goes over the preference, and what a script asks as it
        opens one goes over both. The host keeps them in a file
        of the user's configuration, or in a page's storage.
        """
        return self._app_request("/gui_preferences", timeout=timeout)

    def set_preferences(self, chosen: dict, timeout: float = 15.0) -> dict:
        """``/gui_preferences``: **choose what ``chosen`` names**,
        ``{"audio": {"rms": False}}``, ``None`` giving a preference back to
        the application's own, and keep it; answers every preference in force
        after it (`preferences`).

        Whole or not at all: ``ValueError`` names an application or a key
        none declares, or a value its preference does not take, and then
        nothing changes.

        A change of the ``"engine"``'s **boots it again** under what is open,
        and answers once it runs so: what plays stops, and the windows and a
        session on that engine go on from where they were. ``CommandError``
        says why it was not taken (the device refuses it, or something is
        being recorded), and the engine goes on as it was.
        """
        return self._app_request("/gui_preferences", json.dumps(chosen), timeout=timeout)

    def call_app(self, id, call: dict, timeout: "float | None" = None):
        """``/gui_app_call``: **one call to the application open in window
        ``id``** (an id or a handle), and its answer.

        ``{"member": {"verb": ...}}`` asks its editor something, or sets
        something on it; ``{"do": {"verb": ...}}`` is one of its actions,
        answered when it ends, renders and all, so a save of hours waits for
        the file to be whole; ``{"query": name}`` reads its state.

        Raises what the application raised: `ValueError` for a request it
        cannot take, `clausters.errors.CommandError` for an operation it
        refused, `RuntimeError` for a state it is not in any more (its window
        closed). ``timeout`` bounds the wait, which has no limit by default,
        since an action's render takes as long as the take is.
        """
        return self._app_request("/gui_app_call", int(getattr(id, "id", id)), json.dumps(dict(call)),
                         timeout=timeout)

    def dock_call(self, call: dict, timeout: float = 5.0):
        """``/gui_dock``: **one call to the dock** -- the one window every
        window opens in when the host was booted with ``dock=True`` -- and
        the dock as it stands after it.

        ``call`` names its ``verb``: ``{"verb": "layout"}`` reads the dock;
        ``{"verb": "restore", "layout": ...}`` puts back a layout it answered;
        ``{"verb": "select", "pane": id}`` shows a pane behind another's tab;
        ``{"verb": "join", "pane": id, "of": id, "at": index}`` puts a pane
        among the tabs of another's group (``at`` optional);
        ``{"verb": "split", "pane": id, "side": "left" | "right" | "top" |
        "bottom", "of": id}`` puts a pane beside another's group;
        ``{"verb": "pointer", "kind": "press" | "move" | "release" |
        "context", "x": ..., "y": ...}`` plays a hand on the dock's surface, on its tabs and
        dividers or, through them, on a pane, in the surface's device pixels;
        ``{"verb": "fold", "pane": id, "folded": True}`` folds the panel
        holding a pane to its bar, in a column, when its window says
        ``dock_fold``, and ``False`` opens it;
        ``{"verb": "capture", "path": ...}`` writes the dock's picture;
        ``{"verb": "undock", "pane": id}`` takes a pane out -- natively into a
        window of its own, in a page onto a page of the dock of its own, named
        after its title -- and ``{"verb": "dock", "pane": id}`` puts it back.
        **Pages**: ``{"verb": "page", "name": ...}`` shows a page (made if
        new); ``{"verb": "place", "pane": id}`` and ``{"verb": "leave",
        "pane": id}`` put a pane on the page shown or take it off;
        ``{"verb": "page_rename", "name": ..., "to": ...}`` and
        ``{"verb": "page_close", "name": ...}``. ``restore`` also takes
        ``{"pages": [...], "page": name}``, every page at once.

        The answer is the dock: ``layout`` (the layout as data, what
        ``restore`` takes), ``size``, ``panes`` (each with its ``id``,
        ``title``, whether it is ``shown``, its ``rect`` and its ``tab`` as
        ``[x, y, w, h]``), ``dividers``, ``focus``, ``out`` (the windows
        taken out), ``pages`` (each ``name`` with its ``layout``), ``page``
        (the one shown), ``page_tabs`` and ``members`` (every pane
        it holds, on whichever page). Raises `ValueError`
        for a call it cannot read, `clausters.errors.CommandError` for a move
        it cannot make, `RuntimeError` when the host has no dock open.
        """
        return self._app_request("/gui_dock", json.dumps(dict(call)), timeout=timeout,
                                 answers="/gui_dock_reply")

    def on_quit(self, quit, save=None, unsaved=None, left=None, timeout: float = 5.0):
        """Makes this client **the one that quits the application**: the
        close of the dock's window, from then on, is one quit and not a close
        of each pane, and the host asks about it once -- one question
        listing every document that would lose work, the applications' it
        holds and the ones this client declares with `own_unsaved`, each with
        a box to leave it out of the save -- whatever page the dock shows.

        The hooks are what this client's own end needs:

        - ``quit()`` ends the application (frees what it opened, `stop`),
          once nothing is left to lose or the question was answered Don't
          save.
        - ``save(document)`` saves one of this client's own documents, as it
          declared it -- ``{"window": id, "title": name}``, the window brought
          forward already and ``None`` where it named none -- and answers
          whether it is saved; a false answer calls the quit off. It is called
          for each one left ticked in the question, in turn. Without it, there
          is nothing of the client's to save.
        - ``unsaved(documents)``, when given, is called with what the host's
          applications would lose whenever that changes -- a list of
          ``{"window": id, "title": name}`` -- so a client knows at once
          (``dock_call({"verb": "unsaved"})`` asks the same).
        - ``left(kept)``, when given, is called once with what this client
          kept with `own_kept` in a run that ended without its end -- a crash,
          the machine gone, a page reloaded -- a list with what each such run
          kept last, as it was handed over. It is not called when there is
          nothing.

        From this call on, the host also keeps what its applications would
        lose, and opens it again in a later run, not saved, when this one ends
        without its end; a quit that went through the question leaves nothing.

        A close the client leaves unanswered is closed anyway at the second,
        so a script that stopped answering does not keep the dock open.
        """
        self._on_quit = (quit, save, unsaved)
        self._on_left = left
        return self.dock_call({"verb": "own_quit"}, timeout)

    def own_unsaved(self, documents) -> None:
        """Declares **this client's own documents that a quit would lose
        work in** -- the whole list, each time it changes -- for the host's
        one question (`on_quit`). Each is ``{"window": id, "title": name}``,
        the window that shows it, which the host brings forward as it is
        saved; or its title alone, for one no window shows. Sent without
        waiting, so a handler may call it."""
        call = {"verb": "own_unsaved", "unsaved": list(documents)}
        self._send("/gui_dock", 0, json.dumps(call))

    def own_kept(self, kept) -> None:
        """Hands the host **what this client wants back if the program ends
        without its end** -- anything JSON holds, such as the text of its
        unsaved files -- in place of what it handed before; ``None`` once
        there is nothing to lose. The next run's `on_quit` is told it by its
        ``left`` hook, and says with its first `own_kept` what it keeps of it.
        A host started ``--headless`` keeps nothing. Sent without waiting, so a
        handler may call it."""
        self._send("/gui_dock", 0, json.dumps({"verb": "own_kept", "kept": kept}))

    def dock_layout(self, timeout: float = 5.0) -> dict:
        """The dock's layout as data -- splits whose leaves are groups of
        tabs -- which `dock_restore` puts back. See `dock_call`."""
        return self.dock_call({"verb": "layout"}, timeout)["layout"]

    def dock_restore(self, layout: dict, timeout: float = 5.0) -> dict:
        """Puts back a layout `dock_layout` answered: a pane it names that
        the dock does not hold is left out, and one it does not name is added
        as a column of its own. Answers the dock, as `dock_call` does."""
        return self.dock_call({"verb": "restore", "layout": layout}, timeout)

    def dock_capture(self, path, timeout: float = 5.0) -> str:
        """Writes the dock's picture -- every shown pane, its tabs and its
        dividers -- to ``path`` as a PNG, and answers the path once the file
        is whole. A path means what it means to `capture`."""
        return self.dock_call({"verb": "capture", "path": self._sent(path)}, timeout)["path"]

    def _app_request(self, addr: str, *args, timeout: "float | None",
                     answers: str = "/gui_app_reply"):
        """One request of the application door (or the dock's, which answers
        the same way), and the value it answered."""
        if self._loop is not None and self._loop.is_current():
            raise RuntimeError(
                f"{addr} from the event loop's own thread would wait for what "
                "this thread is the one to deliver; call it from the script")
        self._app_seq += 1
        seq = self._app_seq
        self._send(addr, seq, *args)
        while True:
            _, reply = self._answer(answers, timeout)
            # an answer to a request that timed out before it is nobody's
            if int(reply[0]) == seq:
                break
        answer = json.loads(str(reply[1]))
        error = answer.get("error")
        if error is not None:
            raised = {"value": ValueError, "command": CommandError}.get(
                error.get("type"), RuntimeError)
            raise raised(error.get("message"))
        return answer.get("ok")

    def clipboard(self, doc: str):
        """``/gui_clipboard <json>`` -- put a clipboard document on the host's
        clipboard: what an owner copies when the host could not read the span
        itself (a take drawn from a summary, named by the takes it is made of)."""
        self._send("/gui_clipboard", str(doc))

    def head_clock(self, id, which: str, transport: int = 0):
        """``/gui_headClock <id> <which> [transport]`` -- which counter the
        playheads of ``id`` are drawn from: a window, or a widget and every view
        under it that names none of its own. ``id`` is an id or a handle.

        ``"device"`` is the engine's sample clock, which never stops: what a
        host watching a live server wants, since its meters, scopes and taps
        are all on that axis. ``"transport"`` is a **transport's position** --
        transport ``transport``, 0 unless named -- which holds while the
        transport is stopped, jumps wherever ``/transport_locate`` puts it and
        wraps at a loop's end, all inside the engine.

        That is the one an editor wants, and it changes what a script has to do:
        drawing it needs no anchor (``playhead_at=0``) and no message per
        frame, because seeking, looping and pausing become transport commands
        rather than a line the script keeps in step.

        **Per view.** A view draws from the counter named on it or on its
        nearest ancestor, then its window's, then the host's own default (its
        ``--clock``, and ``--multitrack`` implies ``transport``) -- so one window
        can hold two views that play two timelines, each on its own transport.
        A word the host does not know, or an id no window holds, is logged and
        ignored, so the line keeps drawing what it was drawing. It is
        ``head_clock`` and not ``clock`` because a host already has one -- its
        `clausters.base.appclock.AppClock` -- and this names a counter, not a
        scheduler.
        """
        target = int(getattr(id, "id", id))
        if which == "transport" and int(transport) != 0:
            self._send("/gui_headClock", target, str(which), int(transport))
        else:
            self._send("/gui_headClock", target, str(which))

    def _stamp(self, node: dict, node_id: int, names: dict, controls: dict,
               params: dict, _scope: "dict | None" = None) -> dict:
        """A **copy** of ``node`` with a fresh id on every id-less descendant:
        the document ``/gui_def`` is sent, plus ``name -> id`` collected into
        ``names`` and each id's children recorded (the subtree `free` recycles),
        and ``controls`` collecting ``widget id -> def control name`` for every
        widget built from a control (what
        `clausters.gui.handle.WindowHandle.bind` wires).

        The caller's tree is never written into. That is what makes a `View` a
        definition rather than an instance: the same tree opens twice, and the
        *same* sub-view nested twice in one tree gets two id runs, instead of
        both branches sharing one and the host skipping the second (its
        ``"widget id already in use"``). Ids identify a live widget, so they
        belong to what `open` hands back, not to the document.

        **A prop that names a parameter** (`clausters.gui.param`) holds a
        reference to its id here, and ``params`` collects what each one is
        declared with, ``id -> (param, document)``, for the root to list. One
        the node itself holds (a `clausters.gui.guidef.tabs`' page) belongs to
        this copy of it: nested twice, each has its own.

        The root carries no id in the tree -- it is the ``/gui_def`` argument --
        so its id is passed in. A **duplicate name is refused** here, as it is
        when a `clausters.gui.guidef.View` is built: the name is how the handle
        addresses a widget, and a silent last-wins would leave the shadowed one
        drawing and unreachable.
        """
        name = node.get("name")
        if isinstance(name, str) and name:
            if name in names:
                raise ValueError(
                    f"duplicate widget name {name!r} in one tree -- the handle "
                    "addresses a widget by name, so two widgets cannot share "
                    "one (the second would shadow the first, which would still "
                    "draw and be unreachable)")
            names[name] = node_id
        held_control = getattr(node, "_control", None)
        if held_control is not None:
            controls[node_id] = held_control.name
        for held in getattr(node, "_sources", ()):
            held._live.append((self, node_id))
            self._sources.setdefault(node_id, []).append(held)
        out = dict(node)
        child_ids: list[int] = []
        scope = dict(_scope or {})
        for own in getattr(node, "_params", ()):
            scope[id(own)] = wid = self.alloc_id()
            child_ids.append(wid)
            params[wid] = (None, own._document(wid))

        def named(value):
            if isinstance(value, dict):
                return {key: named(held) for key, held in value.items()}
            if not isinstance(value, Param):
                return value
            wid = scope.get(id(value))
            if wid is None:
                wid = self._param_id(value)
                params[wid] = (value, value._document(wid))
                if value.control is not None:
                    controls[wid] = value.control.name
            return {"param": wid}

        for key, value in node.items():
            if key == "axes" or isinstance(value, Param):
                out[key] = named(value)
        children = node.get("children")
        if children:
            stamped = []
            for child in children:
                cid = int(child["id"]) if "id" in child else self.alloc_id()
                child_ids.append(cid)
                sub = self._stamp(child, cid, names, controls, params, scope)
                sub["id"] = cid
                stamped.append(sub)
            out["children"] = stamped
        self._children[node_id] = child_ids
        return out

    def _param_id(self, param: Param) -> int:
        """The id ``param`` goes by on this host, taken the first time."""
        wid = param._ids.get(self)
        if wid is None:
            wid = param._ids[self] = self.alloc_id() if param.id is None else param.id
            self._params[wid] = param
        return wid

    def _forget_param(self, wid: int):
        """Free parameter ``wid`` and give its id back."""
        self._params.pop(wid, None)
        self._send("/gui_free", wid)
        self._alloc.free(wid)

    def _answer_param(self, seq: int, wid: int, value):
        """Answer a report of parameter ``wid`` with the value it has. It names
        no version: a parameter is no document."""
        self._osc.send_bundle(
            self.target, 0.0,
            ("/gui_set", int(wid), *_prop_args({"value": value})),
            ("/gui_ack", int(seq)))

    def _drop_spilled(self, id: int):
        """Remove the file of the samples window ``id`` drew, if it was spilled
        for it alone."""
        path = self._spilled.pop(id, None)
        if path is not None:
            from .guidef import unspill

            unspill(path)

    def _recycle_subtree(self, id: int, *, keep_root: bool):
        """Return ``id``'s subtree ids to the pool and forget its child map and
        event handlers. With ``keep_root`` the root id stays allocated (a
        redefine reuses it); a hand-picked id below the base was never allocated,
        so the pool ignores it."""
        for cid in self._children.pop(id, ()):
            self._recycle_subtree(cid, keep_root=False)
        for held in self._sources.pop(id, ()):
            held._live[:] = [end for end in held._live if end != (self, id)]
        self._on_event.pop(id, None)
        self._on_interface.pop(id, None)
        if keep_root:
            return
        self._on_closed.pop(id, None)
        self._drop_spilled(id)
        self._handles.pop(id, None)
        self._alloc.free(id)

    def set(self, id: int, **props):
        """``/gui_set <id> <k> <v> ...`` -- update one live widget.

        Property types are preserved: a Python ``int`` rides as an OSC int (a
        long past what an int32 counts), a ``float`` as an OSC double, so no
        number is narrowed on the way, a frame of a take of hours included. A **structural** value -- an ``axes`` pair, a
        ``theme`` table, a list of ``points`` or ``notes`` -- has no OSC type at
        all, so it rides as its JSON string; pass the object and it is
        serialized here, or pass the string yourself and it goes through
        untouched.

        A ``bool`` rides as ``1``/``0``, which is what a flag prop is on the
        wire: OSC's own boolean tags carry no argument, so a flag has always
        been an int there, and the builders emit one. Writing
        ``set(fills=False)`` is what a reader of ``fills=True`` in a `guidef`
        builder will type, so it means the same thing here.
        """
        self._send("/gui_set", id, *_prop_args(props))

    def ack(self, seq: int, doc_version: int = 0, generations=(), reason=None):
        """``/gui_ack <seq> <docVersion> [<source> <generation>...] [<reason>]`` --
        answer the edits this host emitted, up to ``seq``.

        The reply ``/gui_event`` never had. Without it the host cannot tell an
        edit the owner **refused** from one it took, so it goes on drawing what
        the hand did -- and cannot tell which of two gestures in flight an answer
        belongs to.

        There is no success flag, because there is nothing to branch on: the
        values the owner decided ride as ordinary `set` calls **in the same
        bundle** (see `push`), and *applied*, *applied transformed* and
        *refused* are the same message -- a refusal is simply the previous value
        pushed back. Send it **always**, including when nothing changed.

        Args:
            seq: the last stamp processed. Monotonic, so one number retires
                every edit at or below it and a lost acknowledgement is
                harmless.
            doc_version: the document's version after applying.
            generations: ``(source, generation)`` pairs for samples whose
                *content* changed -- the only thing that can tell a reader its
                copy is stale, since a destructive edit leaves the identity put.
            reason: why an edit was refused or transformed. Informational.
        """
        args = [int(seq), int(doc_version)]
        for source, generation in generations:
            args += [int(source), int(generation)]
        if reason is not None:
            args.append(str(reason))
        self._send("/gui_ack", *args)

    def push(self, seq: int, *sets, doc_version: int = 0, generations=(),
             reason=None):
        """The state the owner decided, plus the acknowledgement, as **one
        bundle**.

        Args:
            seq: the stamp being answered (see `ack`).
            sets: ``(id, props)`` pairs, each becoming a ``/gui_set``.
            doc_version, generations, reason: as in `ack`.

        The whole thing is one packet, which the host reads as a unit: the
        acknowledgement first, which takes what was reported, and then these
        values, which say what it is instead.
        """
        messages = []
        for id, props in sets:
            messages.append(("/gui_set", int(id), *_prop_args(props)))
        ack = [int(seq), int(doc_version)]
        for source, generation in generations:
            ack += [int(source), int(generation)]
        if reason is not None:
            ack.append(str(reason))
        messages.append(("/gui_ack", *ack))
        self._osc.send_bundle(self.target, 0.0, *messages)

    def focus(self, id: int, on: bool = True):
        """``/gui_set <id> focus 1`` -- point the keyboard at this widget
        (``on=False`` gives the focus up).

        The focused widget is the only one keys reach, and there is one focus
        per host. The user moves it by clicking or with Tab; this is the
        script's way, for a field that should be ready to type into the moment
        its window opens. A widget that reads no keyboard refuses it, and the
        move is reported back as a ``"focus"`` event on both the widget that
        gained it and the one that lost it.
        """
        self.set(id, focus=int(bool(on)))

    def free(self, id: int):
        """``/gui_free <id>`` -- free a widget and its subtree, returning its ids
        to the pool (the client-side mirror of the host freeing the subtree)."""
        self._send("/gui_free", id)
        self._recycle_subtree(int(id), keep_root=False)

    def bind(self, id: int, address: str, *prefix):
        """``/gui_bind <id> "server" <address> <prefix...>`` -- forward this widget's
        value **straight to the audio server**, bypassing this script.

        On every change the host sends ``address`` (an OSC path like ``/node_set``
        or ``/bus_set``) with the fixed ``prefix`` arguments followed by the
        widget's value -- e.g. ``bind(10, "/node_set", node_id, "freq")`` makes knob
        10 send ``/node_set <node_id> freq <value>`` to the server itself, so the
        control responds with no round-trip through Python (the low-latency
        path). A bound widget stops emitting ``/gui_event``; `unbind` restores it.
        The host must have been started with ``--server`` for the value to reach
        the audio server. ``prefix`` items keep their type (an ``int`` rides as an
        OSC int, a ``str`` as a string)."""
        self._send("/gui_bind", id, "server", address, *prefix)

    def unbind(self, id: int):
        """``/gui_bind <id>`` (no target) -- remove a widget's binding, so its value
        flows back to this script as ``/gui_event`` again."""
        self._send("/gui_bind", id)

    def query(self, id: int, timeout: "float | None" = 1.0):
        """``/gui_query <id>`` -> the ``/gui_info`` reply as a `WidgetInfo`.

        What the widget **is now**: the props it was defined with, with every
        edit the user has made since laid over them -- a dragged control's value,
        a moved clip's ``offset``/``dur``, an edited curve's ``points``. So this
        is how a script reads back what a gesture did without listening for the
        event that announced it.

        Scalars only, since the reply is flat OSC arguments: a structural prop
        nothing edits is not reported, while an edited one comes back as the
        JSON **string** its own ``set`` accepts, so what you read is what you
        could write.

        Raises `clausters.errors.ReplyTimeout` when the host does not answer
        within ``timeout`` seconds, as every other query here does -- a host
        that is up answers off its own event loop. ``None`` waits with no
        limit, as a query behind a script's step on an application's window
        does: that step's render takes as long as the take is. An empty ``type`` (``""``) means the host has no such
        widget: it still answers, the way the server replies even on a miss.
        """
        self._send("/gui_query", id)
        if self.looping:
            # The loop owns the socket, so the answer comes back through the
            # slot it puts replies in rather than off the wire here. This is
            # also the only shape of this call that is *correct*: reading the
            # socket directly takes whatever arrives next, so an event landing
            # between the question and the answer loses the reply even with no
            # loop running at all.
            try:
                addr, args = self._replies.get(timeout=timeout)
            except queue.Empty:
                raise ReplyTimeout(
                    f"no /gui_info for widget {id} within {timeout}s") from None
        else:
            data = self._osc.recv(timeout)
            if data is None:
                raise ReplyTimeout(f"no /gui_info for widget {id} within {timeout}s")
            addr, args = _osclib.decode(data)
        if addr != "/gui_info" or not args:
            raise ReplyTimeout(f"no /gui_info for widget {id} within {timeout}s")
        # args = [id, type, k, v, k, v, ...]
        kind = args[1] if len(args) > 1 else ""
        props = {args[i]: args[i + 1] for i in range(2, len(args) - 1, 2)}
        return WidgetInfo(str(kind), props)

    # ---- event routing to the handle callbacks ----

    def _set_event_handler(self, id: int, func):
        """Register (or, with ``func=None``, clear) a `clausters.gui.handle.
        WidgetHandle.on_event` callback for widget ``id``."""
        if func is None:
            self._on_event.pop(id, None)
        else:
            self._on_event[id] = func

    #: The interface events a widget reports -- what the **hand** did, as
    #: against what the widget is worth. They arrive as a one-string payload and
    #: are the only such payload, which is what tells them from a value.
    INTERFACE_EVENTS = ("press", "release", "click")

    def _set_interface_handler(self, id: int, tag: str, func):
        """Register (or clear) a `clausters.gui.handle.WidgetHandle.on_press` /
        ``on_release`` / ``on_click`` callback for widget ``id``."""
        table = self._on_interface.setdefault(id, {})
        if func is None:
            table.pop(tag, None)
            if not table:
                self._on_interface.pop(id, None)
        else:
            table[tag] = func

    def _closed_with(self, id: int):
        """What the application in window ``id`` left it as when it closed
        (the multitrack's, as the document's JSON), once; ``None`` when it
        said nothing."""
        return self._left.pop(int(id), None)

    def _closed_snapshot(self, id: int):
        """The session window ``id`` let go of, as a ``/gui_app_open``
        snapshot takes it (its contents, file and last save), once; ``None``
        when it said none."""
        return self._left_snapshot.pop(int(id), None)

    def _set_changed_handler(self, id: int, func):
        """Register (or clear) what is called when a hand moves what window
        ``id`` holds (``/gui_app_changed``)."""
        if func is None:
            self._on_app_changed.pop(int(id), None)
        else:
            self._on_app_changed[int(id)] = func

    def _set_released_handler(self, id: int, func):
        """Register (or clear) what is called when window ``id`` lets go of
        the session it was opened over (``/gui_app_released``)."""
        if func is None:
            self._on_released.pop(int(id), None)
        else:
            self._on_released[int(id)] = func

    def _set_closed_handler(self, id: int, func):
        """Register (or clear) a `clausters.gui.handle.WindowHandle.on_closed`
        callback for window ``id``."""
        if func is None:
            self._on_closed.pop(id, None)
        else:
            self._on_closed[id] = func

    # ---- the event loop ----

    @property
    def loop(self):
        """This host's `clausters.base.loop.EventLoop`, built on first use.

        One loop per host, because there is one inbound carrier per host and
        therefore one thing to drain. Reading this **builds and starts** it: the
        loop takes the socket over from that moment, and `poll` and `pump` stop
        touching it (see their notes). A script that would rather drain the
        socket itself simply never asks for this.
        """
        if self._loop is None:
            from ..base.loop import EventLoop

            loop = EventLoop(name=f"GuiHost{self.target}")
            loop.add_source(_HostSource(self))
            self._loop = loop
            loop.start()
        return self._loop

    @property
    def clock(self):
        """The `clausters.base.appclock.AppClock` over this host's loop -- the
        application's time, in seconds, on the thread the windows are drained
        on. `clausters.gui.app_clock` reaches the ambient host's."""
        if self._app is None:
            from ..base.appclock import AppClock

            self._app = AppClock(self.loop)
        return self._app

    @property
    def windows(self) -> list:
        """The ids of the windows this client opened and has not seen closed,
        in ascending order -- what a script that looks at every open window
        (`capture`) walks."""
        return sorted(self._open)

    @property
    def looping(self) -> bool:
        """Whether a loop of this host's own is draining the socket. What `poll`
        and `pump` answer to, and what a caller checks before writing a drain
        loop by hand."""
        return self._loop is not None and self._loop.running

    def wait(self, timeout: "float | None" = None) -> bool:
        """Hold the calling thread until every window this host opened is closed.

        The call a **script** ends with, and the whole of what a script needs to
        do about the loop: the windows are already being delivered to, and this
        only keeps the process alive long enough for a hand to use them. It
        returns ``True`` when the last one closed and ``False`` when ``timeout``
        ran out first; with no window open it returns at once.

        **A notebook calls nothing.** The loop runs whether or not anyone waits,
        so a ``# %%`` cell that opens a window is finished when it returns -- the
        next cell edits the window that is already there. Waiting is what a
        script does *instead of* exiting, and a cell has nothing to exit from.

        Waiting from the loop's own thread -- inside an `on_event`, a
        `WindowHandle.on_closed`, an `clausters.base.appclock.AppClock` routine
        -- would wait for a close the waiting thread is the one that has to
        deliver, so it raises `RuntimeError` rather than hang."""
        return self._wait_while(lambda: bool(self._open), timeout)

    def _wait_while(self, pred, timeout: "float | None" = None) -> bool:
        """Block while ``pred()`` is true, for at most ``timeout`` seconds.

        The shared body of `wait` and `clausters.gui.handle.WindowHandle.wait`.
        It drains the socket itself when nothing else is (a host that never
        opened a window still answers `pump`), so the call means the same thing
        either side of the loop existing."""
        if self._loop is not None and self._loop.is_current():
            raise RuntimeError(
                "wait() from the event loop's own thread would wait for what "
                "this thread is the one to deliver -- call it from the script")
        deadline = None if timeout is None else time.monotonic() + timeout
        while pred():
            step = _WAIT_STEP
            if deadline is not None:
                left = deadline - time.monotonic()
                if left <= 0:
                    break
                step = min(step, left)
            if self.looping:
                time.sleep(step)
            else:
                self.pump(timeout=step)
        return not pred()

    def subscribe(self, func):
        """Hand every inbound ``(addr, args)`` to ``func`` before the handle
        callbacks, and return it.

        This is the seam an owner of data plugs into -- an editor applies an edit
        here, ahead of the callbacks a script registered on the same window. The
        registration is **strong** and is dropped by `unsubscribe`, which is
        what an editor does when its window closes; see `_listeners`.
        """
        self._listeners.append(func)
        return func

    def unsubscribe(self, func):
        """Remove a `subscribe` registration. A ``func`` that is not registered
        is not an error -- an owner may unsubscribe on a close it already
        answered."""
        for entry in list(self._listeners):
            if entry == func:
                self._listeners.remove(entry)

    def deliver(self, addr, args) -> bool:
        """Act on one inbound message: the listeners, then `dispatch`.

        The loop's delivery, and the one door a message reaches this client
        through when a loop is running -- so an edit lands before the script's
        own callback sees the same event, and in one order.
        """
        did = False
        for func in list(self._listeners):
            try:
                did |= bool(func(addr, args))
            except Exception:
                import traceback

                traceback.print_exc()
        return bool(self.dispatch(addr, args)) or did

    def dispatch(self, addr, args) -> bool:
        """Route one inbound message to the handle callback registered for its id
        (`clausters.gui.handle.WidgetHandle.on_event` for ``/gui_event``,
        `WindowHandle.on_closed` for ``/gui_closed``). A ``/gui_closed`` also
        drops the window from the open set. Returns whether a callback ran."""
        if addr == "/gui_event" and args:
            # ``<id> <seq> <version> <payload...>``: the stamp and the version the
            # edit was made against are the second and third arguments of every
            # event, before any tag, so one rule reads them all. A callback is
            # handed the payload -- these two are the host's bookkeeping, and
            # `ack` is what answers them.
            self.last_seq = int(args[1]) if len(args) > 1 else 0
            self.last_version = int(args[2]) if len(args) > 2 else 0
            wid = int(args[0])
            payload = args[3:]
            shared = self._params.get(wid)
            if shared is not None and payload:
                shared._reported(self, wid, self.last_seq, payload)
                return True
            ran = False
            # The interface events first, and they are *also* handed to
            # `on_event`: that verb is the raw stream, so a script that reads
            # everything keeps reading everything.
            if len(payload) == 1 and payload[0] in self.INTERFACE_EVENTS:
                hand = self._on_interface.get(wid, {}).get(payload[0])
                if hand is not None:
                    hand()
                    ran = True
            func = self._on_event.get(wid)
            if func is not None:
                func(*payload)
                ran = True
            if ran:
                return True
        elif addr == "/gui_closed" and args:
            wid = int(args[0])
            if len(args) > 1:
                self._left[wid] = json.loads(str(args[1]))
            if len(args) > 2:
                self._left_snapshot[wid] = json.loads(str(args[2]))
            self._open.discard(wid)
            self._apps.discard(wid)
            self._on_released.pop(wid, None)
            self._drop_spilled(wid)
            func = self._on_closed.get(wid)
            if func is not None:
                func()
                return True
        elif addr == "/gui_dock_quit":
            hooks = self._on_quit
            if hooks is not None:
                quit, save, _ = hooks
                asked = json.loads(str(args[0])) if args else {}
                if asked.get("do") == "save":
                    document = {"window": asked.get("window"), "title": asked.get("title")}
                    saved = True if save is None else bool(save(document))
                    call = {"verb": "saved", "saved": saved}
                    self._send("/gui_dock", 0, json.dumps(call))
                elif asked.get("do") == "quit":
                    quit()
                return True
        elif addr == "/gui_dock_unsaved":
            hooks = self._on_quit
            if hooks is not None and hooks[2] is not None:
                said = json.loads(str(args[0])) if args else {}
                hooks[2](said.get("unsaved", []))
                return True
        elif addr == "/gui_dock_left":
            if self._on_left is not None:
                said = json.loads(str(args[0])) if args else {}
                self._on_left(said.get("kept", []))
                return True
        elif addr == "/gui_app_changed" and args:
            func = self._on_app_changed.get(int(args[0]))
            if func is not None:
                func()
                return True
        elif addr == "/gui_app_released" and len(args) > 1:
            # the window goes on, its handler's still: its opener is handed
            # what the window was opened over, and goes on hearing the
            # window, whose close it still hears
            wid = int(args[0])
            self._left_snapshot[wid] = json.loads(str(args[1]))
            func = self._on_released.get(wid)
            if func is not None:
                func()
                return True
        return False

    def pump(self, timeout: float = 0.0) -> int:
        """Drain the host's pending messages, routing each to the handle
        callbacks registered with `clausters.gui.handle.WidgetHandle.on_event` /
        `WindowHandle.on_closed`. Returns how many were dispatched. The
        event-driven counterpart to `poll` (the raw primitive): call it from the
        script's loop -- **never** the clock thread, which a routine must not
        block.

        **With this host's `loop` running there is nothing here to do**: the
        loop drains the socket and calls the same handlers, so this answers 0
        without touching the carrier. Two drains over one socket would race for
        every message and deliver half of them twice.
        """
        if self.looping:
            return 0
        n = 0
        while (msg := self.poll(timeout)) is not None:
            if self.dispatch(*msg):
                n += 1
            timeout = 0.0  # only the first wait blocks
        return n

    def poll(self, timeout: float = 0.0):
        """One inbound message as ``(addr, args)``, or ``None`` within ``timeout``.

        The receive side of the protocol: the host pushes ``/gui_event`` (a widget
        was interacted with) and ``/gui_closed`` (a window was closed) back to the
        script that built the window. Drive an interactive panel by polling this
        in a loop, wrap it with a `clausters.responders.OscFunc`-style dispatch,
        or -- for the handle callbacks -- `pump` it.

        **With this host's `loop` running this answers ``None``** and waits out
        ``timeout``: the socket is the loop's, and a second reader would take
        messages the loop is there to deliver. A script written around this call
        therefore keeps working beside a loop -- it simply stops being the one
        that drains.
        """
        if self.looping:
            if timeout:
                time.sleep(timeout)
            return None
        return self._next(timeout)

    #: how many messages one look at the carrier takes at most.
    _AT_ONCE = 512

    def _next(self, timeout: float):
        """The next message, or ``None`` within ``timeout``.

        **Everything waiting is read before any of it is handed on**, and a
        value of a parameter that a newer one waits behind is left out: a
        handler slower than the hand is given where the hand is, and not every
        place it was (`clausters._native.editing_moot`).
        """
        if not self._inbox:
            data = self._osc.recv(timeout)
            waiting = []
            while data is not None:
                addr, args = _osclib.decode(data)
                log.debug("<- %s %s", addr, args)
                waiting.append((addr, args))
                data = self._osc.recv(0.0) if len(waiting) < self._AT_ONCE else None
            self._inbox.extend(self._meant(waiting))
        return self._inbox.popleft() if self._inbox else None

    def _meant(self, waiting: list) -> list:
        """``waiting`` less what is moot."""
        if len(waiting) < 2 or not self._params:
            return waiting
        queue = []
        for addr, args in waiting:
            of = int(args[0]) if addr == "/gui_event" and args else None
            if of not in self._params:
                queue.append({"act": None})
            elif _phase(args[3:]) == "change":
                queue.append({"state": of})
            else:
                queue.append({"act": of})
        moot = _native.editing_moot(queue)
        return [item for item, left_out in zip(waiting, moot) if not left_out]

    def listen(self, duration: float, handler):
        """Polls events for ``duration`` seconds, calling ``handler(addr, args)``
        for each. A small convenience for scripts and demos; for anything richer,
        use `poll` with your own loop or the responder model."""
        import time

        deadline = time.monotonic() + duration
        while time.monotonic() < deadline:
            msg = self.poll(timeout=0.1)
            if msg is not None:
                handler(*msg)


class _HostSource:
    """A `GuiHost` as something an event loop can wait on.

    Three methods and no policy: the descriptor to wait on, one message when
    there is one, and what to do with it. What separates a **reply** from an
    **event** lives here because it is the loop's own question -- a reply is
    somebody's answer and goes to the slot they are waiting at, an event is news
    and goes to the subscribers and the callbacks.
    """

    #: The addresses that answer a question somebody asked, rather than
    #: reporting something that happened.
    REPLIES = ("/gui_info", "/gui_captured", "/gui_performed", "/gui_activity.reply",
               "/gui_app_reply", "/gui_dock_reply")

    def __init__(self, host):
        self.host = host

    def fileno(self):
        return self.host._osc.fileno()

    def gone(self) -> bool:
        """Whether the host process closed the connection -- what makes this
        source leave the loop instead of being woken on for ever."""
        gone = getattr(self.host._osc, "gone", None)
        return bool(gone()) if gone is not None else False

    def read(self, timeout: float = 0.0):
        return self.host._next(timeout)

    def deliver(self, item):
        addr, args = item
        if addr in self.REPLIES:
            self.host._replies.put(item)
            return
        self.host.deliver(addr, args)

    def __repr__(self):
        return f"_HostSource({self.host.target})"


def _difference(first: dict, second: dict, seconds: float) -> dict:
    """What moved between two `GuiHost.activity` readings ``seconds`` apart:
    every counter differenced, ``visible`` and ``demand`` as the second has
    them."""
    out = {"seconds": seconds}
    for key, value in second.items():
        if key in ("visible", "demand"):
            out[key] = value
        else:
            out[key] = value - first.get(key, 0)
    return out


def format_window_profile(profile: dict) -> str:
    """The readable report `GuiHost.profile`'s result prints as: the frames
    and their rate, what a drawn frame cost on average by phase, and the
    recurring work the window asked of the server."""
    if not profile:
        return "window profile: no such window"
    seconds = profile["seconds"]
    drawn = (
        profile["whole"] + profile["live"] + profile.get("scroll", 0) + profile.get("parts", 0)
    )
    rate = drawn / seconds if seconds > 0 else 0.0

    def per_frame(key):
        return f"{profile[key] / drawn / 1000:.2f}" if drawn else "-"

    phases = ("layout", "build", "upload", "encode", "present")
    wholes = profile["whole"]
    lines = [
        f"window profile over {seconds:.2f} s",
        f"  frames     {profile['whole']} whole, {profile['live']} live, "
        f"{profile.get('scroll', 0)} scrolled, {profile.get('parts', 0)} in parts, "
        f"{profile['still']} still "
        f"({rate:.1f} drawn per s), {profile['ticks']} ticks",
        "  per frame  " + ", ".join(f"{p} {per_frame(p + '_us')}" for p in phases) + " ms",
        f"  uploaded   {profile['uploaded_bytes']} bytes, "
        f"{profile['placed'] // wholes if wholes else 0} widgets placed per whole frame",
        f"  queries    clock {profile['clock_queries']}, transport "
        f"{profile['transport_queries']}, read-back {profile['read_backs']}, tree "
        f"{profile['tree_queries']}; fetched {profile['fetched_bytes']} bytes",
        f"  now        {'visible' if profile['visible'] else 'hidden'}, ticking for "
        f"{', '.join(profile['demand']) or 'nothing'}",
    ]
    return "\n".join(lines)


def _activity(pairs) -> dict:
    """A `/gui_activity.reply`'s key/value pairs as `GuiHost.activity`
    answers them: counters as ints, ``visible`` a bool, ``demand`` a list."""
    out = {}
    for key, value in zip(pairs[0::2], pairs[1::2]):
        key = str(key)
        if key == "demand":
            out[key] = [r for r in str(value).split(",") if r]
        elif key == "visible":
            out[key] = bool(value)
        else:
            out[key] = int(value)
    return out


#: Seconds between two of a handle's ``/gui_app_renew``: a third of the time
#: the host holds a client's windows on UDP after it last renewed, so a lost
#: datagram or two lets go of nothing.
RENEW_EVERY = 10.0


#: Every handle started in this process, for the exit to let go of what each
#: holds (`GuiHost._let_go`); weakly, so a handle dropped is not kept alive.
_started: "weakref.WeakSet[GuiHost]" = weakref.WeakSet()


@atexit.register
def _let_go_at_exit() -> None:
    """The interpreter exits: every handle lets go of the applications'
    windows it holds on a host it attached to, so a script that ends without
    `release` leaves them to the next client, not held by nobody."""
    for host in list(_started):
        host._let_go()
