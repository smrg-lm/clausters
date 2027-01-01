"""GraphDef: a named node-graph "program" ready for ``/def_send graph``.

Where `SynthDef` and
`FaustDef` each describe a *single* synthesis
node, a `GraphDef` describes a whole **configuration of member nodes
wired by buses** -- an effect chain, a mixer, a layered instrument -- that the
server stores and instantiates as one unit. It exposes a **named parameter
surface**: ports that map to inner member controls, so the running instance is
driven through the port names, never the private member node ids (the same
encapsulation a composite SynthDef would give).

It is a thin JSON builder, like the other two def kinds: it composes a spec and
sends it with ``gdef.send(server)`` (``/def_send graph``). The server resolves the
member def names (SynthDef *or* FaustDef, identically), allocates the
instance's private buses and wires them.

```python
from clausters.defs import GraphDef, Group

g = GraphDef("chain")
mix = g.bus("mix")                          # a private internal audio bus
src = g.add("gsrc", out=mix, level=1.0)     # a member; `out` control -> the bus
g.add("gsink", {"in": mix, "out": "OUT"})   # `in` reads `mix`, `out` -> hardware
g.port("gain", src["level"], default=0.5)   # surface port -> the source's level
g.send(server)                       # /def_send graph (blocks on /done in RT)

inst = Group.graph("chain", {"gain": 0.8}, server=server)   # /graph_new
inst.set({"gain": 0.3})                 # resolves against the surface
inst.free()                             # frees the group + its private buses
```

The reserved control name ``"OUT"`` wires a member's output to hardware bus 0;
any other string value of a member control is the name of an internal bus.
"""

import json

from ._wire import resolve as _resolve, send_def


class GraphBusRef:
    """A reference to an internal GraphDef bus, returned by `GraphDef.bus`.
    Used as a member control value (it serializes to the bus name)."""

    def __init__(self, name: str):
        self.name = str(name)


class _Target:
    """One inner target of a surface port: a member's control with optional
    linear scaling (``mul``*v + ``add``)."""

    def __init__(self, member: int, control: str, mul: float = 1.0, add: float = 0.0,
                 port: str | None = None):
        self.member = member
        self.port = port
        self.control = control
        self.mul = mul
        self.add = add

    def scaled(self, mul: float = 1.0, add: float = 0.0) -> "_Target":
        """A copy of this target with linear scaling applied to incoming
        values, e.g. ``filt["cutoff"].scaled(7800, 200)`` maps a 0..1 port to
        200..8000 Hz."""
        return _Target(self.member, self.control, float(mul), float(add), self.port)

    def _as_dict(self) -> dict:
        d: dict = {"member": self.member}
        if self.port is not None:
            d["port"] = self.port
        else:
            d["control"] = self.control
        if self.mul != 1.0:
            d["mul"] = self.mul
        if self.add != 0.0:
            d["add"] = self.add
        return d


class MemberRef:
    """A handle to a member added with `GraphDef.add`. Index a name
    (``member["cutoff"]`` or ``member.cutoff``) to get a surface `_Target`.

    **What that name is follows from what the member is**, which is the point:
    on an ordinary member it is one of its def's controls, and on a nested graph
    (``kind="graph"``) it is one of *its* surface ports -- re-exporting a child's
    interface, which is written the same way whichever it turns out to be."""

    def __init__(self, index: int, kind: str = "def"):
        self.index = index
        self.kind = kind

    def __getitem__(self, name: str) -> _Target:
        if self.kind == "graph":
            return _Target(self.index, "", port=str(name))
        return _Target(self.index, str(name))

    def __getattr__(self, name: str) -> _Target:
        if name.startswith("_"):
            raise AttributeError(name)
        return self[name]


def _control_value(v):
    """Member control values: a bus reference serializes to its name, a plain
    string (e.g. ``"OUT"``) stays a string, anything else is a float."""
    if isinstance(v, GraphBusRef):
        return v.name
    if isinstance(v, str):
        return v
    return float(v)


class GraphDef:
    """A named node graph. Build it with `bus`, `add` and
    `port`, then send it with `send`."""

    def __init__(self, name: str):
        self.name = str(name)
        #: **What its author states it is**: ``{"kind": "effect", "tags":
        #: ["reverb"]}``, sent with it and read into the catalog of effects and
        #: instruments where its external ``in`` and ``out`` buses do not
        #: decide. ``"sidechain"`` says how many channels its ``sidechain``
        #: port reads, where the offsets of its targets do not. Empty by
        #: default.
        self.metadata: dict = {}
        self._buses: list[dict] = []
        self._members: list[dict] = []
        self._surface: dict[str, list[dict]] = {}
        self._defaults: dict[str, float] = {}

    def bus(self, name: str, *, rate: str = "audio", channels: int = 1,
            external: bool = False) -> GraphBusRef:
        """Declares a private internal bus (``rate`` ``"audio"`` or
        ``"control"``). Each instance allocates its own, so two instances never
        collide.

        ``external=True`` declares a bus **whoever instantiates the graph
        provides** -- how a nested graph says it does not decide where it goes.
        The parent names which of its own buses that is when it adds the member
        (`add`, ``kind="graph"``). A graph made on its own is given
        the bus among its ports, by the bus's name and as the first index of
        the run it is, or allocates one: one def works standalone and
        nested."""
        if rate not in ("audio", "control"):
            raise ValueError("bus rate must be 'audio' or 'control'")
        spec: dict = {"name": str(name), "rate": rate, "channels": int(channels)}
        if external:
            spec["external"] = True
        self._buses.append(spec)
        return GraphBusRef(name)

    def add(self, defname: str, controls: dict | None = None, *,
            maps: dict | None = None, voice: bool = False,
            slot: str | None = None, kind: str = "def", **control_kw) -> MemberRef:
        """Adds a member: an instance of the SynthDef/FaustDef ``defname``.
        Control values may be numbers, a `GraphBusRef` (to wire the
        control to an internal bus), or ``"OUT"`` (hardware bus 0). ``maps``
        binds controls to internal *control* buses via ``/node_map``. Pass
        controls as a dict (needed for reserved names like ``in``) and/or as
        keywords.

        ``kind="graph"`` makes the member **another GraphDef** rather than one
        node: it is instantiated as a subgroup with private buses of its own and
        freed with its parent, and its ``controls`` name which of *this* graph's
        buses each of its external buses is. That is what lets a track hold
        clips and a clip hold an effect chain without either being a second
        mechanism -- and an effect can itself be a GraphDef.

        ``slot="name"`` makes it a member there is a **changing number of**:
        instantiated on demand by `clausters.defs.Group.add_slot`, once per
        thing there is one of -- a clip on a track, an effect in a chain, a voice
        of an instrument. ``voice=True`` is the slot named ``"voice"``, spelled
        the way it was before slots had names, and it is what a MIDI note
        spawns."""
        if kind not in ("def", "graph"):
            raise ValueError("member kind must be 'def' or 'graph'")
        merged = dict(controls or {})
        merged.update(control_kw)
        member: dict = {"def": str(defname)}
        if kind != "def":
            member["kind"] = kind
        if merged:
            member["controls"] = {k: _control_value(v) for k, v in merged.items()}
        if maps:
            member["maps"] = {
                k: (v.name if isinstance(v, GraphBusRef) else str(v))
                for k, v in maps.items()
            }
        if voice:
            member["voice"] = True
        if slot is not None:
            member["slot"] = str(slot)
        index = len(self._members)
        self._members.append(member)
        return MemberRef(index, kind)

    def members(self) -> list[dict]:
        """The member specs in add order (read-only copies): each a def name and
        its control wiring. This is what reads a stored graph back into a patch
        view -- `clausters.defs.GraphPatch.from_graphdef`."""
        return [dict(m) for m in self._members]

    def port(self, name: str, *targets: _Target, default: float | None = None):
        """Defines a surface port mapping ``name`` to one or more member
        controls (each a `_Target`, optionally ``.scaled(...)``).
        ``default`` is applied at instantiation unless overridden.

        A port declares **no range**: like a SynthDef's control it is a name the
        server takes any float for, and the range a knob is drawn over belongs
        to the knob (``knob(gd["mix"], min=0.0, max=1.0)``)."""
        if not targets:
            raise ValueError(f"surface port {name!r} needs at least one target")
        self._surface[str(name)] = [t._as_dict() for t in targets]
        if default is not None:
            self._defaults[str(name)] = float(default)

    @property
    def controls(self) -> list:
        """This def's surface ports as `clausters.defs.info.ControlInfo`
        entries, in declaration order -- the shape all three def families answer
        with, so a GUI reads one of them the same way. ``targets`` names what
        each port drives inside."""
        from .info import ControlInfo

        out = []
        for name, targets in self._surface.items():
            out.append(ControlInfo(
                name=name, default=self._defaults.get(name, 0.0),
                targets=tuple((t.get("member"), t.get("port") or t.get("control", ""),
                               t.get("mul", 1.0), t.get("add", 0.0))
                              for t in targets)))
        return out

    def __getitem__(self, name: str):
        """One surface port by name, as a `clausters.defs.info.ControlInfo`."""
        for info in self.controls:
            if info.name == name:
                return info
        raise KeyError(
            f"{self.name!r} declares no port {name!r} "
            f"(it has: {', '.join(self._surface) or 'none'})")

    def spec(self) -> dict:
        """The ``GraphDefSpec`` dict the server's ``/def_send graph`` validates."""
        if not self._members:
            raise ValueError("a GraphDef needs at least one member")
        spec: dict = {"name": self.name, "members": self._members}
        if self._buses:
            spec["buses"] = self._buses
        if self._surface:
            spec["surface"] = self._surface
        if self._defaults:
            spec["defaults"] = self._defaults
        if any(self.metadata.get(key) for key in ("kind", "tags", "sidechain")):
            spec["metadata"] = dict(self.metadata)
        return spec

    def dump_def(self) -> str:
        """The def serialized to text -- the ``/def_send graph`` wire payload, the JSON
        ``GraphDefSpec`` (see `spec`). Useful to inspect the composition before
        sending it."""
        return json.dumps(self.spec())

    def send(self, server=None, *, wait: bool = True,
             timeout: float = 10.0) -> str:
        """Sends this def to the server via ``/def_send graph`` and returns its
        name.

        Loading a GraphDef is cheap on the server (no JIT -- it only validates
        and references the member defs), but it is still asynchronous, so the
        same barrier discipline applies. ``wait=True``
        (the default) blocks in RT until ``/done``/``/fail`` -- raising
        `clausters.errors.CommandError` on the failure, or
        `clausters.errors.ReplyTimeout` if the reply never lands. ``wait=False``
        returns immediately (fire-and-forget), to be sequenced with the
        server's ``sync`` before anything relies on the def (``yield`` it from
        a routine, never block in one). In NRT the send is always *scored* at
        time 0 -- the renderer loads the def before time advances -- so
        ``wait`` does not apply."""
        return send_def(_resolve(server), "graph", (self.dump_def(),),
                        self.name, wait, timeout)

    def plot_def(self, defs: dict | None = None, *, label: str | None = None,
                 w: int = 1000, h: int = 700, title: str | None = None, host=None):
        """Open this GraphDef's **structure** as a directed `patch` view in its
        own window on the ambient GUI host -- the level-1 patcher drawn from the
        def itself (the inverse of building it), the host laying the boxes out as
        an inverted tree. One window per call, the `clausters.plot` posture; this
        shows the def's *structure*, where `clausters.plot(self)` renders its
        *sound*.

        ``defs`` maps a member's def name to the `clausters.defs.SynthDef` it was
        built from, so a box's ports are typed (a control feeding an ``In`` is an
        inlet, one feeding an ``Out`` an outlet); a member whose def is not
        resolvable draws port-less (no cords). ``label`` captions the patch panel
        (defaults to ``"graphdef"`` -- the panel names *what* is drawn, not the
        def's name); ``host`` is an explicit `clausters.gui.GuiHost``, ``None``
        resolves the ambient one. Returns a `clausters.plot.PatchWindow`
        (``.close()``)."""
        from ..plot import _open_patch_view
        from .patch import GraphPatch

        model = GraphPatch.from_graphdef(self, defs)
        return _open_patch_view(model, label=label if label is not None else "graphdef",
                                w=w, h=h, title=title or self.name, host=host)
