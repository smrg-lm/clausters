"""Nodes (synths and groups) and client-side id allocation.

The server's node tree (`node`): the root group is id 0; clients allocate
positive ids. Add actions match the server: head/tail of a group, before/after
a node, or replace. `Synth` and `Group` hold an id and the server it lives on,
and own the commands addressed to it: **building one creates it** --
``Synth("beep")`` allocates an id and sends ``/synth_new``, ``Group()`` sends
``/group_new``, `Group.graph` instantiates a GraphDef -- and `Node.set`,
`Node.map`, `Node.run` and `Node.free` drive it, which is where `Node`, their
base, documents what every node can do. To name a node that already exists,
from an id a responder or a query reported, use `Synth.from_id` /
`Group.from_id`, which send nothing. The id pool itself belongs to the
`Server`.
"""

from enum import IntEnum

from .. import _native
from ..errors import AllocationError
from .info import NodeInfo, parse_n_info
from ._wire import resolve as _resolve

ROOT_NODE_ID = 0


class AddAction(IntEnum):
    """Where a new node goes, relative to the ``target`` it is added against.

    This is not bookkeeping -- it is **signal order**. The server processes the
    tree front to back within a block, so a node only hears what was written
    *earlier in the same pass*. Put an effect after its sources and it reads
    this block; put it before them and it reads last block's, one block late.
    A score with the right defs in the wrong order is one that sounds
    wrong, and nothing reports it.

    ```python
    from clausters import AddAction, Bus, Group, Server, Synth, SynthDef
    from clausters.defs import control, in_, out, sine

    s = Server().boot()
    SynthDef("voice",
             out(control("bus", 0.0), sine(control("freq", 440.0)) * 0.1)).send(s)
    SynthDef("wash", out(0, in_(control("bus", 0.0)) * 0.5)).send(s)

    bus = Bus.audio(server=s)
    g = Group(server=s)

    lead = Synth("voice", {"bus": bus.index}, target=g, server=s)  # TAIL: last in g
    Synth("voice", {"bus": bus.index, "freq": 110.0},              # HEAD: before it
          target=g, action=AddAction.HEAD, server=s)
    Synth("wash", {"bus": bus.index},                              # AFTER: reads
          target=lead, action=AddAction.AFTER, server=s)           # what lead wrote
    ```

    A ``target`` is any node, not only a group: `BEFORE`, `AFTER` and
    `REPLACE` take a `Synth` as readily as a `Group`. `HEAD` and `TAIL` are
    the two that need a group, and aiming one at a synth is **refused
    silently** -- the server drops the node and logs it, the client sees no
    error and gets back a handle to an id that was never created.

    `HEAD` and `TAIL` place a node *inside* a group; `BEFORE` and `AFTER` place
    it *beside* another node, which is how one node is aimed at another's
    output:

    Attributes:
        HEAD: first inside ``target``, which must be a group. Before
            everything already in it.
        TAIL: last inside ``target``, which must be a group -- the default,
            because a new voice usually wants to be heard by whatever the
            group already feeds.
        BEFORE: immediately before ``target``, as its sibling. Runs first, so
            ``target`` can read what it writes this block.
        AFTER: immediately after ``target``, as its sibling. Reads what
            ``target`` wrote this block -- the usual placement for an effect.
        REPLACE: takes ``target``'s exact place in the order, and frees it.
            The way to swap a running node without the gap a free-then-create
            would leave.
    """

    HEAD = 0
    TAIL = 1
    BEFORE = 2
    AFTER = 3
    REPLACE = 4


def _target_id(target) -> int:
    """A target is a `Node` or its raw id, so ``target=group`` and
    ``target=group.id`` are the same thing (the web client's ``nodeId``)."""
    return int(target.id if isinstance(target, Node) else target)


def _flatten_controls(controls) -> list:
    """Accepts a dict or a list of (name, value) pairs (so the reserved
    ``in``/``out`` controls, which are Python keywords, are expressible)."""
    if controls is None:
        return []
    items = controls.items() if isinstance(controls, dict) else controls
    flat = []
    for name, value in items:
        flat += [name, value]
    return flat


class Node:
    """One entry in the server's node tree, and the commands addressed to it.

    A node is an integer id on a particular server, and that is all a client
    holds: the sound, the state and the position in the tree live over there.
    What this class adds is that the id knows where to go -- `set`, `map`,
    `run`, `free` and `info` each send one command to the right server without
    being told which.

    The tree has two kinds of node and each has its own class: a `Synth` (a
    running def, making sound) and a `Group` (a container, and the thing you
    aim other nodes at). Build one of those; `Node` is what they share, and
    what you get back when something reports a bare id.

    Order is meaning here. The server processes the tree front to back, so a
    node's neighbours decide what it can hear: a reverb placed after the voices
    reads what they wrote, the same reverb placed before them reads last
    block's silence. That is what the `AddAction` on every constructor controls.

    The three structural pieces together -- a def to play, a group to hold the
    voices, and the synths themselves:

    ```python
    from clausters import Group, Server, Synth, SynthDef
    from clausters.defs import control, out, sine

    s = Server().boot()
    d = SynthDef("beep", out(0, sine(control("freq", 440.0)) * 0.2))
    d.send(s)

    g = Group(server=s)                 # one place to hold the voices
    n = Synth("beep", {"freq": 220.0}, target=g, server=s)
    Synth("beep", {"freq": 330.0}, target=g, server=s)

    n.set({"freq": 440.0})              # one voice
    g.set({"freq": 110.0})              # every voice in the group
    g.free()                            # and its members with it
    ```

    Attributes:
        id: the node's id on the server. Allocated by the client (the
            `Server`'s `NodeIdAllocator`), so it is known the moment the
            command is sent, with no reply to wait for.
        server: the `Server` this node lives on, or `None` for a handle built
            from an id someone else reported -- that one falls back to the
            ambient server, like `clausters.play`.
    """

    def __init__(self, node_id: int, server=None):
        """A handle on the node with this id. `Synth` and `Group` build one by
        *creating* the node; this is the bare form, for an id that arrived from
        somewhere else and whose kind is not known."""
        self.id = node_id
        #: the `Server` this node lives on (set when it was created), so its
        #: commands know where to go without being told.
        self.server = server

    def _server(self):
        """This node's server, or the ambient one -- a handle built from a
        reported id (a responder, the GUI, the multitrack) carries none."""
        return _resolve(self.server)

    def plugin_event(self, event: dict):
        """Send an event to this persistent plugin instance, without a new node.

        Kinds are `note_on`, `note_off`, `choke`, `expression` and `midi`.
        `source` separates note ownership; `port` is the native input port ID.
        `note_id` identifies a note within that source and port. Native note
        expressions use IDs 0-6 and `value` in native units. MIDI uses `bytes`.
        The message participates in the current scheduled OSC bundle.
        """
        import json
        self._server().send_msg("/plugin_event", self.id, json.dumps(event))
        return self

    def node_event(self, *events: dict):
        """Give events to this node, one that reads notes -- a `Voices` node
        or a plugin's (``/node_event``) -- as though they came from the event
        bus it reads. Each event is a dict as ``/bus_event`` writes one
        (``{"kind": "note_on", "key": 60, "velocity": 0.8, "note_id": 1}``),
        plus what only an event for one node says: ``{"kind": "control",
        "control": "cutoff", "value": 900, "note_id": 1}`` sets a control of
        that note's voice alone. They go out at the ambient moment, so inside
        a routine at its logical beat. Returns ``self``."""
        import json
        payload = events[0] if len(events) == 1 else list(events)
        self._server().send_bundle(("/node_event", self.id, json.dumps(payload)))
        return self

    def _plugin_editor(self, command, *payload, timeout=10.0):
        from ..errors import CommandError
        server = self._server()
        if getattr(server.interface, "time_mode", None) == "score":
            raise CommandError("native plugin editor unavailable in an OSC score")
        reply, args = server.request(command, self.id, *payload, timeout=timeout,
                                     expect=("/done", "/fail"))
        if reply == "/fail":
            raise CommandError(f"{command} failed: {args}")
        return args

    def open_plugin_editor(self, *, timeout: float = 10.0):
        """Open or raise the plugin's native editor on the server's machine.

        Blocking, live native servers only; audio keeps processing. The helper
        owns the window, including when a browser client opens it.
        """
        self._plugin_editor("/plugin_openEditor", timeout=timeout)
        return self

    def close_plugin_editor(self, *, timeout: float = 10.0):
        """Close the native editor and release its resources; audio continues."""
        self._plugin_editor("/plugin_closeEditor", timeout=timeout)
        return self

    def resize_plugin_editor(self, width: int, height: int, *, timeout: float = 10.0):
        """Resize the editor's client area in physical pixels.

        The plugin applies its size constraints. Fixed-size and plugin-managed
        floating editors reject host resizing. Dimensions must be 1-16384.
        """
        if (not isinstance(width, int) or not isinstance(height, int)
                or not 1 <= width <= 16384 or not 1 <= height <= 16384):
            raise ValueError("invalid plugin editor size")
        self._plugin_editor("/plugin_resizeEditor", width, height, timeout=timeout)
        return self

    def query_plugin_editor(self, *, timeout: float = 10.0) -> dict:
        """Return the editor's `open`, `width` and `height` on the native server."""
        import json
        from ..errors import CommandError
        args = self._plugin_editor("/plugin_queryEditor", timeout=timeout)
        if len(args) != 3 or args[1] != self.id or not isinstance(args[2], str):
            raise CommandError("invalid /plugin_queryEditor reply")
        return json.loads(args[2])

    def save_plugin_state(self, *, timeout: float = 10.0) -> bytes:
        """Capture this live plugin's opaque state for loading or recovery.

        Blocking, live servers only. The node keeps playing while it is
        captured, held notes included. State is independent of the def and
        other instances, and becomes this node's recovery image for
        `restart_plugin()`. Missing/duplicate chunks raise an error.
        """
        from ..errors import CommandError
        server = self._server()
        if getattr(server.interface, "time_mode", None) == "score":
            raise CommandError("live plugin state unavailable in an OSC score")
        rows = server._request_batch(
            "/plugin_saveState", self.id, reply="/plugin_saveState.reply", timeout=timeout)
        chunks = {}
        count = None
        for row in rows:
            if len(row) != 4 or row[0] != self.id:
                raise CommandError("invalid /plugin_saveState.reply")
            _, index, total, payload = row
            if (not isinstance(index, int) or not isinstance(total, int)
                    or total < 1 or total > 171 or index < 0 or index >= total
                    or index in chunks or (count is not None and total != count)
                    or not isinstance(payload, bytes) or len(payload) > 6144):
                raise CommandError("invalid /plugin_saveState.reply")
            count = total
            chunks[index] = payload
        if count is None or len(chunks) != count:
            raise CommandError("incomplete /plugin_saveState.reply")
        state = b"".join(chunks[index] for index in range(count))
        if len(state) > 1024 * 1024:
            raise CommandError("plugin state capacity exceeded")
        return state

    def load_plugin_state(self, state: bytes, *, timeout: float = 10.0):
        """Load opaque state into this live node, retaining routes and maps.

        Unmapped parameters take the loaded values. The node is silent during
        preparation, then a fresh helper is swapped at a block boundary with
        cleared held notes. A failed transaction requires `restart_plugin()`.
        """
        if not isinstance(state, bytes):
            raise TypeError("plugin state must be bytes")
        if len(state) > 1024 * 1024:
            raise ValueError("plugin state capacity exceeded")
        server = self._server()
        if getattr(server.interface, "time_mode", None) == "score":
            from ..errors import CommandError
            raise CommandError("live plugin state unavailable in an OSC score")
        reply, args = server.request(
            "/plugin_loadState", self.id, state, timeout=timeout, expect=("/done", "/fail"))
        if reply == "/fail":
            from ..errors import CommandError
            raise CommandError(f"/plugin_loadState failed: {args}")
        return self

    def restart_plugin(self, *, timeout: float = 10.0):
        """Restart this plugin node with a fresh helper and cleared held notes.

        Restore its last captured/loaded state (else initial state) and current controls. The server swaps the
        prepared generation at a block boundary; unsaved DSP history is lost.
        """
        server = _resolve(self.server)
        reply, args = server.request("/plugin_restart", self.id, timeout=timeout,
                                     expect=("/done", "/fail"))
        if reply == "/fail":
            from ..errors import CommandError
            raise CommandError(f"/plugin_restart failed: {args}")
        return self

    def set(self, controls):
        """Set controls by name (``/node_set``). On a GraphDef instance the names
        resolve against the graph's surface, not its private members."""
        self._server().send_msg("/node_set", self.id, *_flatten_controls(controls))

    def set_text(self, controls):
        """Set controls from text (``/node_setText``): ``{"cutoff": "880 Hz"}``.
        A plugin reads its own words for a value (``"Hall"``, ``"-6 dB"``); a
        SynthDef's or a FaustDef's control reads a number, with its unit or
        without. Text that is no value fails on the server and changes
        nothing."""
        pairs = [part for name, text in dict(controls).items() for part in (name, str(text))]
        self._server().send_msg("/node_setText", self.id, *pairs)

    def get_text(self, *controls, timeout: "float | None" = None) -> dict:
        """Each control's current value **as text** (``/synth_getText``, which
        answers with the ``/node_setText`` that would write it back), by the
        name or the index it was asked by: the plugin's own words for it, or
        the number with its unit. Blocking, RT only."""
        def ours(args):
            return args[0] == self.id or args[0] == "/synth_getText"
        reply, args = self._server().request("/synth_getText", self.id, *controls,
                                             timeout=timeout, match=ours,
                                             expect=("/node_setText", "/fail"))
        if reply == "/fail":
            from ..errors import CommandError
            raise CommandError(f"/synth_getText failed: {args}")
        return {args[i]: str(args[i + 1]) for i in range(1, len(args) - 1, 2)}

    def map(self, name, bus, *, audio=False):
        """Map a control to a bus (``/node_map``, or ``/node_mapAudio`` for an audio
        bus), so the control follows whatever the bus carries."""
        index = bus.index if hasattr(bus, "index") else bus
        self._server().send_msg("/node_mapAudio" if audio else "/node_map",
                                self.id, name, index)

    def info(self, timeout: "float | None" = None) -> NodeInfo:
        """This node as the server holds it **right now** (``/node_query`` ->
        ``/node_query.reply``): where it sits in the tree, and for a synth its def, its
        controls, its ``/node_map`` bindings and the buses it reads and writes.

        A photograph, not a state: a running envelope or a mapped control moves
        under the record's feet, so nothing caches it. A node that is gone --
        freed, or ended by a ``done_action`` -- comes back with ``exists``
        false rather than raising. Blocking, RT only."""
        _, args = self._server().request("/node_query", self.id, timeout=timeout,
                                         expect=("/node_query.reply",))
        return parse_n_info(args)

    def u_cmd(self, ugen_index: int, name: str, *args):
        """Sends a typed command to **one UGen instance** inside this synth
        (``/node_ugenCmd nodeID ugenIndex name args...``). The server hashes ``name`` to a
        stable selector and routes the numeric ``args`` to that UGen on the audio
        thread. The FFT chain uses it to swap a window live, e.g.
        ``synth.u_cmd(fft_index, "window", 4)`` for a Blackman window
        (a `clausters._native.Window` value); an unrecognized ``name`` is a
        no-op on the server."""
        self._server().send_msg("/node_ugenCmd", self.id, int(ugen_index), str(name),
                                *(float(a) for a in args))

    def free(self):
        """Free this node now (``/node_free``) -- the way to cut something whose
        life is long (a `play`'d expression, a slow take). Frees a GraphDef
        instance too, private buses included.

        The id is **not** returned to the registry here: it stays tracked until
        the server confirms the death with ``/node_end`` -- releasing at send time
        could re-hand an id whose node is still alive on the server."""
        self._server().send_msg("/node_free", self.id)

    def run(self, flag: bool = True):
        """Pauses (``flag=False``) or resumes (``flag=True``) this node -- a
        synth or a whole group -- with ``/node_run``. A paused node stays in the
        tree and keeps its state but is skipped (silent); this is what resumes
        a synth parked by ``DoneAction.PAUSE_SELF``."""
        self._server().send_msg("/node_run", self.id, 1 if flag else 0)

    def pause(self):
        """Pauses this node (``/node_run ... 0``). See `run`."""
        self.run(False)

    def resume(self):
        """Resumes this node (``/node_run ... 1``). See `run`."""
        self.run(True)

    def before(self, target) -> "Node":
        """Moves this node **immediately before** ``target``, as its sibling
        (``/node_before``). Answers this node.

        This is `AddAction.BEFORE` applied to a node that already exists: the
        constructor places a node when it is made, and this is how one is moved
        afterwards. Running earlier in the pass, it is now read by ``target``
        rather than reading it -- the same trade the placement always was.

        In an auto-sorted group (see `Group.auto_order`) the buses order the
        nodes, so a move that contradicts them replies ``/fail``.
        """
        self._server().send_msg("/node_before", self.id, _target_id(target))
        return self

    def after(self, target) -> "Node":
        """Moves this node **immediately after** ``target``, as its sibling
        (``/node_after``). Answers this node.

        `AddAction.AFTER` for a node that already exists, and the usual
        placement for an effect: running later in the pass, it reads what
        ``target`` wrote this block. Refused in an auto-sorted group
        (`Group.auto_order`) where the buses say otherwise.
        """
        self._server().send_msg("/node_after", self.id, _target_id(target))
        return self

    def order(self, *nodes, action: AddAction = AddAction.AFTER) -> "Node":
        """Moves several nodes to one place at once, **keeping the order they
        are given in** (``/node_order``), with this node as the target. Answers
        this node.

        The first node lands where ``action`` says relative to this one; each
        one after it lands right behind the previous, so a chain arrives as a
        chain rather than as a race between five commands:

        ```python
        voice.order(filter, reverb, limiter)   # in that order, after `voice`
        mixer.order(drums, bass, action=AddAction.HEAD)
        ```

        ``action`` takes the four placements a move admits -- `AddAction.HEAD`
        and `AddAction.TAIL` put them inside this node, which must then be a
        group, `AddAction.BEFORE` and `AddAction.AFTER` beside it.
        `AddAction.REPLACE` is not one of them: it frees what it replaces, and
        this command moves. In an auto-sorted group (`Group.auto_order`) it is
        allowed beside one of its nodes, where the buses leave the order open.
        """
        if AddAction(action) is AddAction.REPLACE:
            raise ValueError("order() moves nodes: REPLACE frees the target, "
                             "so it is not one of the four placements")
        ids = [_target_id(node) for node in nodes]
        if ids:
            self._server().send_msg("/node_order", int(action), self.id, *ids)
        return self

    def __repr__(self):
        return f"{type(self).__name__}(id={self.id})"


class Synth(Node):
    """One running instance of a def -- a voice, sounding now.

    A def is a recipe and a synth is one performance of it: several synths of
    the same def run at once, each with its own controls and its own envelope.
    **Both def families instantiate the same way**, because the server names a
    def rather than a kind -- a `SynthDef` (a UGen graph) and a `FaustDef`
    (JIT-compiled DSP) are peers, and a synth of either is the same node in the
    same tree, driven by the same `Node.set`. The def has to be installed
    first, so send it before naming it here.

    A synth's controls are its surface. Set them by name with `Node.set`, or
    hand one over to a `Bus` with `Node.map` so it follows whatever that bus
    carries -- that is how one modulator drives many voices with the client out
    of the loop.

    How it ends is usually not your call. A def with an envelope frees its own
    synth when the envelope finishes (`clausters.defs.DoneAction.FREE_SELF`),
    which is what makes a note a note; `Node.free` is for the ones with no end
    of their own -- a drone, a live effect, a take being cut short.

    A note that ends itself, and a drone that does not:

    ```python
    from clausters import FaustDef, Server, Synth, SynthDef
    from clausters.defs import (DoneAction, Env, boxes as box, control,
                                env_gen, out, sine)

    s = Server().boot()

    # a UGen graph
    SynthDef("note",
             out(0, sine(control("freq", 440.0)) * 0.2
                    * env_gen(Env.perc(),
                              done_action=DoneAction.FREE_SELF))).send(s)

    # the other family: Faust DSP the server JIT-compiles, here point-free
    # over its standard library
    d = FaustDef.from_box(
        "drone", box.faust("os.osc")(box.hslider("freq", 60.0, 20.0, 2000.0, 0.01)) * 0.1)
    d.send(s)

    Synth("note", {"freq": 660.0}, server=s)   # sounds, then frees itself
    n = Synth("drone", server=s)               # same call, other family
    n.set({"freq": 55.0})                      # and the same control surface
    n.free()
    ```

    Attributes:
        defname: the name of the def this synth is running.
        id: see `Node`.
        server: see `Node`.
    """

    def __init__(self, defname, controls=None, *, target=ROOT_NODE_ID,
                 action=AddAction.TAIL, server=None):
        """Starts a synth from a def already loaded on the server, by name
        (``/synth_new``). Building one *is* starting it: the id comes from the
        server's `NodeIdAllocator` and the command goes out here, so the synth
        is sounding by the time this returns.

        ```python
        g = Group(server=s)
        n = Synth("beep", {"freq": 440.0}, target=g, server=s)
        ```

        An unknown def name raises nothing here: the command is fire-and-forget,
        the server answers ``/fail`` on its own channel, and the handle you get
        back carries an id no node was ever created for -- `Node.info` reports
        ``exists`` false for it.

        Args:
            defname: the name of a def already installed on the server, of
                either family. Sending a def is asynchronous, but
                ``d.send(s)`` waits for the server's ``/done`` by default, so
                the def is there by the time you name it.
            controls: the controls to override the def's defaults with -- a
                dict of names to values, or a list of ``(name, value)`` pairs.
                Pairs are how you reach the reserved ``in`` and ``out``
                controls, which are Python keywords.
            target: the node this one is placed relative to -- a `Group`, a
                `Node`, or a bare id. Defaults to the root group.
            action: where relative to ``target``, an `AddAction`. Defaults to
                the tail, i.e. after everything already in the target group,
                so a new voice is heard by whatever comes later.
            server: the `Server` to start it on; ``None`` takes the ambient
                one (the running session, else the default session).
        """
        srv = _resolve(server)
        node_id = srv._node_id()
        srv.send_msg("/synth_new", defname, node_id, int(action), _target_id(target),
                     *_flatten_controls(controls))
        super().__init__(node_id, srv)
        self.defname = defname

    @classmethod
    def from_id(cls, node_id: int, defname: str, server=None) -> "Synth":
        """A handle on a synth that is **already** on the server, named by the
        id something else reported (a responder, a node-tree query, the GUI).
        Sends nothing."""
        synth = cls.__new__(cls)
        Node.__init__(synth, node_id, server)
        synth.defname = defname
        return synth


class Voices(Node):
    """**N voices of one def, given to notes**: one node of the tree holding
    ``voices`` instances of a SynthDef or a FaustDef, all built with it.

    A note reaching it -- from the event bus its ``notes`` control names
    (what `clausters.defs.Server.midi_bind` routes a channel to, or what
    `clausters.defs.Server.bus_event` writes), or given to it directly with
    `Node.node_event` -- takes a free voice, resets it on its own memory and
    starts it with the note's frequency and amplitude; the note's end closes
    its ``gate``, or frees the voice when the def has none. A voice whose def
    frees itself is free again, and with every voice busy a note takes the
    oldest released one, else the oldest held. So a note never makes a node:
    an `clausters.seq.Event` whose ``instrument`` is this node plays one of
    its voices.

    ```python
    from clausters import Server, Voices

    s = Server().boot()
    bus = s.event_buses.alloc()
    keys = Voices("default", 8, {"notes": bus}, server=s)  # reads the bus
    s.midi_bind(0, bus)                                    # MIDI channel 0 writes it
    ```

    It is a `Node`: `Node.set` reaches every voice (and the voices to come),
    `Node.free` frees them all.

    Attributes:
        defname: the def its voices are instances of.
        voices: how many voices it holds.
    """

    def __init__(self, defname, voices: int = 16, controls=None, *, target=ROOT_NODE_ID,
                 action=AddAction.TAIL, server=None):
        """Makes the node (``/voices_new``) with ``voices`` (1-256) instances
        of the def named ``defname``, already loaded on the server.
        ``controls`` are the def's, set on every voice, and ``notes``, the
        event bus it reads -- a dict, or a list of ``(name, value)`` pairs.
        ``target`` and ``action`` place it as `Synth` does. A plugin def (which
        plays its own voices), a GraphDef and a def holding a ``disk_in`` or
        ``disk_out`` are refused by the server with ``/fail``."""
        srv = _resolve(server)
        node_id = srv._node_id()
        srv.send_msg("/voices_new", str(defname), node_id, int(action), _target_id(target),
                     int(voices), *_flatten_controls(controls))
        super().__init__(node_id, srv)
        self.defname = defname
        self.voices = int(voices)

    def voice_map(self, selector: str, control: str = ""):
        """What a note sets on its voice (``/voices_map``): ``selector`` is
        ``"note"`` (the frequency, ``freq`` by default), ``"vel"`` (the
        amplitude, ``amp``), ``"gate"``, ``"bend"``, ``"pressure"``,
        ``"poly"`` (a note's own pressure), ``"timbre"``, ``"lift"`` (release
        velocity) or ``"ccN"``; ``control`` is one of the def's, empty to
        clear the entry. Returns ``self``."""
        self._server().send_msg("/voices_map", self.id, str(selector), str(control))
        return self


class Group(Node):
    """A node that holds other nodes: an order, a handle and a boundary.

    A group makes no sound of its own. What it gives you is the three things a
    script needs once it has more than one voice:

    - **A handle for many.** A group *is* a `Node`, so every command on `Node`
      applies to everything inside it at once -- `Node.set` reaches all the
      members that have that control, `Node.run` pauses them together, and
      `Node.free` frees the group and its contents in one command. That is one
      message instead of one per voice.
    - **A place in the order.** The server processes the tree front to back,
      so a group is where you say *when* a stage runs: sources in one group,
      the effect that reads them in another after it. Aim a node at a group
      with ``target=``, and place it inside with an `AddAction`.
    - **A lifetime.** Freeing the group ends everything it holds, which is how
      a section, a take or a voice with several nodes is cut as a unit.

    The root group (id ``0``, `ROOT_NODE_ID`) is always there and is what a
    node with no ``target`` is added to. Two constructors build a group that is
    *not* empty: `graph` instantiates a GraphDef -- a named configuration of
    several defs already wired to each other -- and `voice` spawns one more
    voice inside a running instance of one.

    Sources and an effect, ordered by their groups rather than by luck:

    ```python
    from clausters import AddAction, Bus, Group, Server, Synth, SynthDef
    from clausters.defs import control, in_, out, sine

    s = Server().boot()
    SynthDef("voice",
             out(control("bus", 0.0), sine(control("freq", 440.0)) * 0.2)).send(s)
    SynthDef("wash",
             out(0, in_(control("bus", 0.0)) * control("amp", 0.5))).send(s)

    bus = Bus.audio(server=s)                                 # where they meet
    src = Group(server=s)                                     # runs first
    fx = Group(target=src, action=AddAction.AFTER, server=s)  # reads what it wrote

    for freq in (220.0, 277.0, 330.0):
        Synth("voice", {"freq": freq, "bus": bus.index}, target=src, server=s)
    Synth("wash", {"bus": bus.index}, target=fx, server=s)

    src.set({"freq": 110.0})   # every voice at once; the wash has no freq
    src.free()                 # the three voices, one command
    fx.free()
    ```
    """

    def __init__(self, name=None, *, target=ROOT_NODE_ID,
                 action=AddAction.TAIL, server=None):
        """An empty group in the node tree (``/group_new``), optionally
        labelled. Building one *is* creating it, as with `Synth`; to name a
        group that already exists, use `from_id`.

        The label travels with the creation, in one message: a group is born
        knowing what it is. `rename` is for changing it afterwards. A name the
        server refuses (see `rename` for the rules) refuses the **creation**:
        no group appears, rather than an anonymous one you did not ask for.

        ```python
        src = Group(server=s)                                    # runs first
        fx = Group("reverb", target=src, action=AddAction.AFTER, server=s)
        ```

        Args:
            name: the group's label, unique among its siblings -- see `rename`
                for what a name is and what it is not. ``None`` leaves the
                group unnamed.
            target: the node this group is placed relative to -- a `Node` or a
                bare id. Defaults to the root group.
            action: where relative to ``target``, an `AddAction`. Defaults to
                the tail, so a new group runs after everything already there.
            server: the `Server` to create it on; ``None`` takes the ambient
                one.
        """
        srv = _resolve(server)
        node_id = srv._node_id()
        args = [node_id, int(action), _target_id(target)]
        if name:
            args.append(str(name))
        srv.send_msg("/group_new", *args)
        super().__init__(node_id, srv)

    def rename(self, name: str):
        """Relabels this group (``/group_name``), or clears the label with ``""``.

        A name does not replace the id: every command still addresses the group
        by id, and this one is no exception. What it adds is a way to *say*
        which group you mean -- the label comes back in every node report
        (`Node.info`, `clausters.defs.Server.query_tree`), and it names one
        segment of the group's path, which `clausters.defs.Server.group_at`
        resolves. That is what makes a mixer's channels, its busses and its
        master addressable by what they are instead of by the ids they happened
        to get.

        The server rejects a name already taken by a sibling, one that is all
        digits (an unnamed group answers to its id in a path, so a numeric name
        would be ambiguous) and one containing ``/`` (the server composes the
        path, the client does not)."""
        self._server().send_msg("/group_name", self.id, str(name))

    def auto_order(self, mode: bool = True) -> "Group":
        """Orders this group's children by **what they read and write**
        (``/group_sortMode``) instead of by the order they were added in, now
        and on every later change. Answers this group.

        The server infers the dependency from the buses each def touches: a
        node that reads a bus runs after the node that writes it. That is the
        bookkeeping `AddAction.BEFORE`/`AddAction.AFTER` are for, done by the
        side that already knows the graph -- add the members in any order and
        the chain comes out right, including after one is freed or retargeted
        (`Node.map`).

        What is left to say by hand there is what the buses leave open:
        `clausters.defs.Node.before`, `clausters.defs.Node.after` and
        `clausters.defs.Node.order` beside a node of the same group place two
        that nothing connects, or the inserts of a chain, which all replace
        one bus. A move the buses contradict, and any other into the group
        (`head`, `tail`), replies ``/fail``. Pass ``False`` to hand the order
        back.

        What the server inferred is readable, which is the point of a rule
        nobody typed: `clausters.defs.Server.query_tree` reports the order it
        chose and `clausters.defs.Server.dump_graph` the connections it read.
        """
        self._server().send_msg("/group_sortMode", self.id, 1 if mode else 0)
        return self

    def compensate(self, mode: bool = True) -> "Group":
        """Says that the order of this group's children, and of everything
        under them, **is the order the signal runs in**, so the server aligns
        its paths (``/group_sortMode`` with mode 2). Answers this group.

        A convolution, a spectral chain or a plugin gives what it is given
        some samples later, and says how many. Where its path meets one
        without it the server delays the other, so the two add up in time. It
        does so where it knows the order to be right: in a group that
        `auto_order` sorts, and in one that says so with this verb, which
        sorts nothing and refuses no manual move. The two are modes of one
        setting, so each takes the place of the other; pass ``False`` to say
        neither.

        `clausters.defs.Server.dump_graph` reports the delays the server
        planned, and what it left out and why.
        """
        self._server().send_msg("/group_sortMode", self.id, 2 if mode else 0)
        return self

    def parallel(self, mode: bool = True) -> "Group":
        """Runs this group's independent children **at the same time**
        (``/group_parallel``), on the server's DSP worker threads. Answers this
        group.

        It is the same dependency analysis `auto_order` uses, read for a
        different purpose: members that touch no bus in common cannot affect
        each other, so they are grouped into stages and a stage's members run
        on whatever workers are free. The result is **bit-identical** to running
        them one after another -- this asks for the same samples sooner, never
        for different ones -- and an offline render takes it too.

        Two things decide whether it does anything. The server needs worker
        threads (``clausters --workers N``, `clausters.defs.ServerOptions`,
        ``Session.live(workers=...)``); without them the flag is remembered and
        everything stays sequential. And the graph needs the width: a stage with
        fewer members than workers caps the gain at the member count, and a
        graph that already fits in one core gains nothing. Measure rather than
        assume.

        Pass ``False`` to return to strict order.
        """
        self._server().send_msg("/group_parallel", self.id, 1 if mode else 0)
        return self

    def head(self, *nodes) -> "Group":
        """Moves each node to the **head** of this group (``/group_head``) --
        first in the order, before everything already there. Answers this group.

        `AddAction.HEAD` for nodes that already exist, and the way a node is
        moved *into* a group rather than beside one. Each node is placed at the
        head in turn, so ``g.head(a, b)`` leaves ``b`` first; `order` is the
        verb that keeps a list's order instead. Refused when this group is
        auto-sorted (`auto_order`).
        """
        return self._move_into("/group_head", nodes)

    def tail(self, *nodes) -> "Group":
        """Moves each node to the **tail** of this group (``/group_tail``) --
        last in the order, after everything already there. Answers this group.

        `AddAction.TAIL` for nodes that already exist. Refused when this group
        is auto-sorted (`auto_order`).
        """
        return self._move_into("/group_tail", nodes)

    def _move_into(self, addr: str, nodes) -> "Group":
        """The shared body of `head` and `tail`: both send (groupID, nodeID)
        pairs, so one node or twenty is one message."""
        args = []
        for node in nodes:
            args += [self.id, _target_id(node)]
        if args:
            self._server().send_msg(addr, *args)
        return self

    @classmethod
    def from_id(cls, node_id: int, server=None) -> "Group":
        """A handle on a group that is **already** on the server, named by the
        id something else reported. Sends nothing."""
        group = cls.__new__(cls)
        Node.__init__(group, node_id, server)
        return group

    @classmethod
    def graph(cls, defname, ports=None, *, target=ROOT_NODE_ID,
              action=AddAction.TAIL, server=None) -> "Group":
        """Instantiates a GraphDef already loaded on the server, by name
        (``/graph_new``), as a wired group, with ``ports`` (a
        ``{name: value}`` dict) overriding the def defaults. The returned
        `Group` is the instance: drive it through the surface with `set`
        (``/node_set`` resolves names against the surface, not the private
        members) and tear it down with `free` (which also reclaims its private
        buses)."""
        srv = _resolve(server)
        node_id = srv._node_id()
        srv.send_msg("/graph_new", defname, node_id, int(action), _target_id(target),
                     *_flatten_controls(ports))
        return cls.from_id(node_id, srv)

    def add_slot(self, slot: str, ports=None, def_name: "str | None" = None) -> "Group":
        """Builds one more of a named **slot** (``/graph_addSlot``) inside this
        running GraphDef instance (a group from `graph`), wired to its shared
        private buses.

        A slot is a member there is a changing number of -- a clip on a track, an
        effect in a chain, a voice of an instrument -- so this is how many of them
        there are right now. ``ports`` overrides that slot's port defaults. An
        **open** slot (one whose member is ``"open": true``) holds the def
        ``def_name`` names, and answers that def's controls as its ports. What
        it returns is what was built, a group of the slot's members or the one
        member it has: drive it through its surface with `set` and free it with
        `free`."""
        srv = self._server()
        node_id = srv._node_id()
        held = () if def_name is None else (str(def_name),)
        srv.send_msg("/graph_addSlot", self.id, str(slot),
                     node_id, *held, *_flatten_controls(ports))
        return Group.from_id(node_id, srv)

    def move_slot(self, instance) -> "Group":
        """Moves this slot (a group from `add_slot`) into another running
        instance (``/graph_moveSlot``) -- a clip dragged to another track.

        The slot is not built again: the server re-wires it to the new
        instance's private buses, so its ports, whatever is mapped onto them and
        the slots nested inside it all stay. The new instance must declare the
        same slot with the same members, which two instances of one GraphDef
        always do. Answers this group."""
        self._server().send_msg("/graph_moveSlot", self.id, _target_id(instance))
        return self

    def voice(self, ports=None) -> "Group":
        """Spawns a per-voice sub-graph (``/graph_newVoice``) inside this running
        GraphDef instance, wired to its shared private buses -- the slot named
        ``"voice"``, spelled the way it was before slots had names, and what a
        MIDI note spawns. ``ports`` overrides the voice-port defaults."""
        srv = self._server()
        node_id = srv._node_id()
        srv.send_msg("/graph_newVoice", self.id, node_id, *_flatten_controls(ports))
        return Group.from_id(node_id, srv)


class NodeIdAllocator:
    """The client's node-id range: one space of the server's `_native.IdSpaces`.

    Node ids name slots of a finite boot-time resource (the server's node
    table), so the allocator is an occupancy map, not a counter: every id
    handed out stays tracked until the server reports the node's death
    (``/node_end``, fed in through `free`), which makes it allocatable again --
    the space never exhausts while nodes keep dying. A score's spaces are the
    unbounded variant (an offline score has no live ``/node_end`` stream to
    recycle from).

    It carries no range of its own: the client range and the share a second
    client takes of it are the core's (`clausters_core::wire::ids`), so a script, a
    page and the GUI host hand out node ids by one rule."""

    def __init__(self, spaces: "_native.IdSpaces"):
        self._spaces = spaces

    def alloc(self) -> int:
        """A free node id. Raises `RuntimeError` when the whole range is in
        flight -- allocation never wraps into ids that may still be alive."""
        node_id = self._spaces.alloc(_native.IdSpaces.NODES)
        if node_id is None:
            raise AllocationError(
                "out of node ids: the client range is fully in flight "
                "(nodes are recycled when their /node_end arrives)")
        return node_id

    def free(self, node_id: int):
        """Returns ``node_id`` to the pool -- called when its ``/node_end``
        arrives. Ids outside the client range (another owner's) and ids not
        currently allocated are ignored: every node death on the server is
        reported, not only those of nodes this client created."""
        self._spaces.node_ended(node_id)

    @property
    def in_use(self) -> int:
        """How many ids are allocated (alive or in flight) right now."""
        return self._spaces.in_use(_native.IdSpaces.NODES)
