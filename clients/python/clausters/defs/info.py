"""What the server reports about its resources: the records and their parsers.

One rule holds for every resource the server owns -- a node, a buffer, a def:

* an **Info** is a frozen-in-time record of **one** instance, identified by
  itself (``id``, ``bufnum``, ``name``), carrying no server and no commands,
* the **instance** asks about itself (`Node.info`, `Buffer.info`) and gets
  exactly that record,
* the **server** asks about every instance of a type (`Server.query_buffers`,
  `Server.query_defs`, `Server.query_tree`) and answers with a structure of
  those same records -- a list, or a `Tree`,
* and a resource that is **not there** is a state, not an error: the record
  comes back with ``exists = False`` rather than raising, so one dead id never
  aborts a query about the others.

The records live here rather than next to one resource because both ends need
them: `Server` builds them from the catalog replies, and `Node`/`Buffer` from
their own. A bus has no record at all -- the server does not model one (its
index and width are the client allocator's invention), which is why there is
no ``BusInfo``.

**Printing is two-faced**, as usual in Python, and every record here follows
it: ``repr`` is the dataclass form, which names every field and is what an
expression echoes; ``str`` is the readable line `print` shows. A record's
``str`` is what its container prints too -- a `Tree` draws a synth by printing
its `NodeInfo`, so the two can never disagree.
"""

from dataclasses import dataclass, field

from .. import _native


@dataclass
class ControlInfo:
    """One entry of a def's control surface, as `Server.query_defs` reports it.

    ``rate`` is the control type the def declared: ``"kr"`` (a plain control),
    ``"tr"`` (a one-block trigger) or ``"ir"`` (a scalar frozen at init) -- a
    different vocabulary from the calculation rates `UgenInfo` reports, which
    also include ``"ar"`` and ``"dr"``. Neither of those can be a control: an
    audio-rate value is mapped in from a bus, and a demand value is pulled by a
    driver rather than set.

    The rest says **how it is drawn**, the same in every family: ``min`` and
    ``max`` (``None`` where the def declares no range), ``step`` (zero or
    ``None`` is continuous), ``warp`` (``"exp"`` for equal ratios over equal
    travel, else linear) and ``unit``. A FaustDef's slider and a plugin's
    parameter bring their range; a SynthDef's control says it where it was
    declared (`clausters.defs.control`). A plugin parameter also has its own
    ``label``, the ``group`` (its module) it belongs to, its ``flags`` and, for a
    list, the ``labels`` of its steps. A control of an equalizer says what it is
    of a ``band`` (``"low freq low_shelf"``). On a GraphDef this describes a surface
    **port**, and ``targets`` lists the ``(member, control, mul, add)`` it
    drives inside -- the scaling included, so a patch can draw the port's real
    connections."""

    name: str
    default: float
    rate: str = "kr"
    min: "float | None" = None
    max: "float | None" = None
    step: "float | None" = None
    warp: "str | None" = None
    unit: "str | None" = None
    label: "str | None" = None
    group: str = ""
    flags: int = 0
    labels: tuple = ()
    band: "str | None" = None
    targets: tuple = ()

    @property
    def range(self) -> "tuple | None":
        """``(min, max)``, or ``None`` when this control declares no range."""
        return None if self.min is None else (self.min, self.max)

    def __str__(self) -> str:
        out = f"{self.name}={self.default:g} {self.rate}"
        if self.min is not None:
            step = f" step {self.step:g}" if self.step is not None else ""
            out += f" [{self.min:g}..{self.max:g}{step}]"
        for member, control, mul, add in self.targets:
            out += f" -> {member}.{control}"
            if (mul, add) != (1.0, 0.0):
                out += f"*{mul:g}+{add:g}"
        return out


@dataclass
class DefInfo:
    """A def the server holds: its name, its ``family`` (``"synth"``,
    ``"faust"``, ``"graph"`` or ``"plugin"``) and its control surface.

    A def the server does not hold comes back with ``exists`` false, an empty
    family and no controls, rather than raising -- one unknown name never fails
    a batch."""

    name: str
    family: str
    controls: "list[ControlInfo]"
    exists: bool = True
    #: How many channels of audio it reads (its ``in``), as the catalog reads
    #: a def.
    inputs: int = 0
    #: How many channels of audio it writes (its ``out``).
    outputs: int = 0
    #: What it is: ``"effect"``, ``"instrument"``, ``"note_effect"``,
    #: ``"analyzer"`` or ``"other"``; empty from a server that does not say.
    kind: str = ""
    #: What it does, in the catalog's vocabulary (``"reverb"``, ``"eq"``, ...).
    tags: "tuple[str, ...]" = ()
    #: Its second input of audio, ``(control, channels)``: the control that
    #: says its first bus and how many it reads; ``None`` for a def with none.
    sidechain: "tuple[str, int] | None" = None
    #: For how many channels it says its gain reduction, in decibels on the
    #: control buses its ``reduction`` control starts at; 0 for one that does not.
    reduction: int = 0

    def __str__(self) -> str:
        if not self.exists:
            return f"{self.name} (not loaded)"
        surface = ", ".join(str(c) for c in self.controls) or "no controls"
        return f"{self.name} ({self.family}): {surface}"


@dataclass
class BufferInfo:
    """A buffer the server holds: its slot and its shape.

    ``sample_rate`` is 0.0 while unknown -- a buffer this client allocated but
    has not asked about carries the shape it dictated and not the server's
    rate. A slot with nothing in it comes back with ``exists`` false."""

    bufnum: int
    frames: int
    channels: int
    sample_rate: float
    exists: bool = True

    def __str__(self) -> str:
        if not self.exists:
            return f"buffer {self.bufnum} (empty)"
        shape = f"{self.frames} frames x {self.channels} ch"
        rate = f" @ {self.sample_rate:g} Hz" if self.sample_rate else ""
        return f"buffer {self.bufnum}: {shape}{rate}"


@dataclass
class UgenInput:
    """One named input slot of a UGen, in **wire order**.

    The wire is positional -- a def lists input values, it never names them -- so
    this is what a palette labels an inlet with, and ``default`` is what to
    offer when the user leaves the slot alone."""

    name: str
    default: float

    def __str__(self) -> str:
        return f"{self.name}={self.default:g}"


@dataclass
class UgenInfo:
    """A UGen kind as `Server.query_ugens` reports it, straight from the
    server's catalog.

    This is a **type**, not an instantiated resource: there is no handle for it
    and so no ``exists``. ``arity`` is the input count, or ``-1`` for a variadic
    kind -- whose ``inputs`` then name only the fixed head (``EnvGen``'s five
    before the envelope array). ``rates`` are the rates the kind may be
    instantiated at and ``default_rate`` the one a def gets by omitting
    ``rate``. ``exec``, ``bus``, ``op_family`` and ``spectral`` expose the
    compiler's own classification; the ones that do not apply are empty
    strings."""

    name: str
    arity: int
    default_rate: str
    rates: "tuple[str, ...]"
    exec: str
    bus: str
    needs_path: bool
    op_family: str
    spectral: str
    inputs: "list[UgenInput]"

    @property
    def variadic(self) -> bool:
        return self.arity < 0

    def __str__(self) -> str:
        arity = ("variadic" if self.variadic
                 else f"{self.arity} input" + ("s" if self.arity != 1 else ""))
        slots = ", ".join(str(i) for i in self.inputs)
        # `normal` is the exec class of most kinds and the other three tags are
        # empty on most; only what sets a kind apart is worth a line.
        tags = " ".join(t for t in (self.exec, self.bus, self.op_family,
                                    self.spectral) if t and t != "normal")
        out = f"{self.name} {'/'.join(self.rates)} ({arity}"
        if slots:
            out += f": {slots}"
        out += ")"
        return out + (f"  {tags}" if tags else "")


@dataclass
class NodeMap:
    """One live ``/node_map``/``/node_mapAudio`` binding: the control follows the bus."""

    control: int
    bus: int
    audio: bool = False

    def __str__(self) -> str:
        return f"#{self.control}<-{'a' if self.audio else 'c'}{self.bus}"


@dataclass
class NodeInfo:
    """A node the server holds -- a synth or a group -- at one moment.

    Unlike a buffer's, this record goes stale on its own: an envelope runs, a
    mapped control follows its bus, a ``done_action`` frees the node. It is a
    photograph, which is why no handle keeps one.

    A **group** carries ``head``/``tail`` (``-1`` when empty), its ``name``
    (``""`` when it has none), the modes it runs under (``auto_order``,
    ``compensated``, ``parallel``) and its children are the `Tree`'s business; a
    **synth** carries ``defname``, its
    ``controls`` by name, its ``maps`` and the ``reads``/``writes`` bus lists
    the server infers (``"-"`` when none). A node that is gone comes back with
    ``exists`` false and nothing else filled in."""

    id: int
    parent: int = -1
    prev: int = -1
    next: int = -1
    is_group: bool = False
    exists: bool = True
    head: int = -1
    tail: int = -1
    name: str = ""
    #: A group's ``/group_sortMode``: the server keeps its children in the
    #: order the buses imply, and a move that contradicts them is refused
    #: there. Always ``False`` for a synth, and for a tree read below
    #: ``detail`` 2, which does not carry it.
    auto_order: bool = False
    #: Whether that mode is `clausters.defs.Group.compensate`'s: the order is
    #: the client's, and what each path is late by is compensated.
    compensated: bool = False
    #: A group's ``/group_parallel``, read the same way as ``auto_order``.
    parallel: bool = False
    defname: str = ""
    controls: dict = field(default_factory=dict)
    maps: "list[NodeMap]" = field(default_factory=list)
    reads: str = "-"
    writes: str = "-"

    def __str__(self) -> str:
        if not self.exists:
            return f"{self.id} (gone)"
        if self.is_group:
            named = f' "{self.name}"' if self.name else ""
            return (f"group {self.id}{named}{_group_modes(self)}"
                    + (" (empty)" if self.head < 0 else ""))
        mapped = {m.control: m for m in self.maps}
        parts = []
        for i, (name, value) in enumerate(self.controls.items()):
            m = mapped.get(i)
            parts.append(f"{name}<-{'a' if m.audio else 'c'}{m.bus}" if m
                         else f"{name}={value:g}")
        line = f"{self.id} {self.defname}"
        return line + ("  " + " ".join(parts) if parts else "")


@dataclass
class Tree:
    """The node tree from one group down: a `NodeInfo` plus its children.

    The structure is the only thing the tree adds -- every entry is the same
    record `Node.info` returns, so reading a tree needs no follow-up query.
    The queried group is the root, and its own ``parent``/``prev``/``next`` are
    unknown (``-1``): the reply starts at it, so it has no siblings to report.

    Printing is two-faced, as usual in Python: ``repr`` identifies the tree in
    one line, ``str`` draws it indented, which is what `print` shows."""

    info: NodeInfo
    children: "list[Tree]" = field(default_factory=list)

    @property
    def id(self) -> int:
        """The node this subtree is rooted at."""
        return self.info.id

    def walk(self):
        """Yields every `NodeInfo` in the tree, depth-first, this one first."""
        yield self.info
        for child in self.children:
            yield from child.walk()

    def find(self, node) -> "Tree | None":
        """The subtree rooted at `node` (an id or a handle), or ``None``."""
        wanted = node.id if hasattr(node, "id") else int(node)
        for sub in self._subtrees():
            if sub.info.id == wanted:
                return sub
        return None

    def _subtrees(self):
        yield self
        for child in self.children:
            yield from child._subtrees()

    def __repr__(self) -> str:
        kind = "group" if self.info.is_group else self.info.defname
        return f"Tree({self.info.id} {kind}, {len(self.children)} children)"

    def __str__(self) -> str:
        return "\n".join(self._lines(0))

    def _lines(self, depth: int) -> "list[str]":
        pad = "  " * depth
        info = self.info
        if info.is_group:
            named = f' "{info.name}"' if info.name else ""
            head = f"{pad}group {info.id}{named}{_group_modes(info)}"
            if not self.children:
                head += " (empty)"
            out = [head]
            for child in self.children:
                out.extend(child._lines(depth + 1))
            return out
        return [pad + str(info)]


def _maybe(value):
    return None if value is None else float(value)


def _control(record: dict) -> ControlInfo:
    return ControlInfo(
        name=record["name"], default=float(record["default"]), rate=record["rate"],
        min=_maybe(record["min"]), max=_maybe(record["max"]), step=_maybe(record["step"]),
        warp=record["warp"], unit=record["unit"], label=record["label"],
        group=record["group"], flags=record["flags"], labels=tuple(record["labels"]),
        band=record["band"],
        targets=tuple((t["member"], t["control"], float(t["mul"]), float(t["add"]))
                      for t in record["targets"]))


def parse_def_info(args) -> DefInfo:
    """One ``/def_query.reply`` reply: ``name, family, numControls`` then per control
    ``name, default, rate, min, max, step, warp, unit, label, group, flags,
    numLabels, label..., band`` -- ``min`` equal to ``max`` where no range is declared,
    an empty string where a text is not -- and for a graph port ``numTargets``
    and the target tuples after it; after the controls, the def as the
    catalog reads it: ``inputs, outputs, kind, numTags, tag...,
    sidechainControl, sidechainChannels, reductionChannels``. Read by the core
    (`clausters._native`)."""
    record = _native.reply_read("def", args)
    side = record["sidechain"]
    return DefInfo(name=record["name"], family=record["family"],
                   controls=[_control(c) for c in record["controls"]],
                   exists=record["exists"], inputs=record["inputs"],
                   outputs=record["outputs"], kind=record["kind"],
                   tags=tuple(record["tags"]),
                   sidechain=(side["control"], int(side["channels"])) if side else None,
                   reduction=int(record["reduction"]))


def parse_ugen_info(args) -> UgenInfo:
    """One ``/ugen_query.reply`` reply: ten fixed fields then ``(name, default)`` per
    named input. Read by the core."""
    record = _native.reply_read("ugen", args)
    return UgenInfo(
        name=record["name"], arity=record["arity"],
        default_rate=record["default_rate"], rates=tuple(record["rates"]),
        exec=record["exec"], bus=record["bus"], needs_path=record["needs_path"],
        op_family=record["op_family"], spectral=record["spectral"],
        inputs=[UgenInput(name=i["name"], default=float(i["default"]))
                for i in record["inputs"]])


def parse_buffer_list(args) -> "list[BufferInfo]":
    """A ``/buffer_query.reply`` reply, four args per buffer. ``frames`` -1 marks a slot
    with nothing in it (the argument-less listing form never reports one). Read
    by the core."""
    return [BufferInfo(bufnum=b["bufnum"], frames=b["frames"], channels=b["channels"],
                       sample_rate=float(b["sample_rate"]), exists=b["exists"])
            for b in _native.reply_read("buffers", args)]


def _group_modes(info) -> str:
    """The modes a group runs under, as the suffix its line carries:
    ``" (auto)"``, ``" (parallel)"``, ``" (auto, parallel)"`` or nothing at
    all. What is not said is the default -- a group ordered by hand, one stage
    at a time."""
    modes = [name for name, on in (("auto", info.auto_order),
                                   ("compensated", info.compensated),
                                   ("parallel", info.parallel)) if on]
    return f" ({', '.join(modes)})" if modes else ""


def _node(record: dict) -> NodeInfo:
    """A node's record as the core reads it. A control the server has no name
    for is keyed by its index."""
    fields = dict(record)
    fields["controls"] = {key: float(value) for key, value in record["controls"]}
    fields["maps"] = [NodeMap(**m) for m in record["maps"]]
    return NodeInfo(**fields)


def parse_n_info(args) -> NodeInfo:
    """``/node_query.reply`` -> one `NodeInfo` (see ``CmdTranslator::node_info``).
    ``is_group`` -1 is how the server says the node is not there. Read by the
    core."""
    return _node(_native.reply_read("node", args))


def _tree(record: dict) -> Tree:
    return Tree(info=_node(record["info"]),
                children=[_tree(child) for child in record["children"]])


def parse_query_tree(args) -> Tree:
    """``/group_queryTree.reply`` -> a `Tree` of `NodeInfo`: every entry is
    ``id, childCount, name`` (a child count of -1 is a synth), and the nesting
    gives each its parent, its siblings and a group's head and tail. Read by
    the core; a standalone function so it can be unit-tested without a
    server."""
    return _tree(_native.reply_read("tree", args))
