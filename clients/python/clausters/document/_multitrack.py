# pyright: basic
"""The multitrack: tracks, take lanes, regions, automation and markers.

Private: the names are `clausters.document`'s, which says what they are.
"""

import weakref
from dataclasses import dataclass, field
from typing import Any, overload

from .. import _native
from ._format import _read, _unknown_fields, _write
from ._timeline import Meter, Span, Tempo


def strip_ports() -> list:
    """**The channel strip's ports** and what each is: a list of ``{"name",
    "domain", "unit", "min", "max", "initial"}`` (and ``"values"`` on a stepped
    port), in the order a header shows them -- gain, pan, width, mute.

    Every port of a track's or a region's strip is a curve target
    (`Curves.add`): ``domain`` says what a curve of it may be (a ``"toggle"``'s
    only steps), and ``min`` and ``max`` the range a control of it turns
    through. One table, the shared core's, which every client reads."""
    return _native.mixer_ports()



@dataclass
class Effect:
    """**One effect of a chain**: a def, the values of its controls and
    whether it is bypassed -- on a track, a region or the master.

    To the server a def is a plugin, so ``def_name`` names a SynthDef, a
    FaustDef, a GraphDef or a hosted plugin's def by its name in the def
    store, whatever its family. ``values`` are its controls' values by name;
    a control not there is at the def's default. A bypassed effect is heard
    as what it is given, faded so it does not click, and paused. ``id``
    names it **in its chain**, so a curve over one of its controls
    (``owner="fx/<id>"``) still names it after a reorder; ``0`` is a new one,
    which a chain written gives the next free id. ``state`` is a plugin's own
    state, opaque, and ``plugin``, where the def is a hosted plugin's, what
    makes the def again (its binary, id, ports and starting state), so a
    multitrack opened where the def was never made makes it. ``sidechain`` is
    the id of the bus its def's second input of audio listens to, where it has
    one; without it the effect listens to what it is given."""

    def_name: str
    values: "dict[str, float]" = None  # type: ignore[assignment]
    bypass: bool = False
    name: "str | None" = None
    id: int = 0
    state: Any = None
    plugin: "dict | None" = None
    sidechain: "int | None" = None

    def __post_init__(self) -> None:
        self.values = {k: float(v) for k, v in (self.values or {}).items()}

    def write(self) -> dict:
        out: dict = {"id": int(self.id), "def": self.def_name}
        if self.name is not None:
            out["name"] = self.name
        if self.values:
            out["values"] = dict(self.values)
        if self.bypass:
            out["bypass"] = True
        if self.sidechain is not None:
            out["sidechain"] = int(self.sidechain)
        if self.state is not None:
            out["state"] = self.state
        if self.plugin is not None:
            out["plugin"] = self.plugin
        return out

    @classmethod
    def read(cls, written: dict) -> "Effect":
        return cls(def_name=written["def"], values=dict(written.get("values", {})),
                   bypass=bool(written.get("bypass", False)), name=written.get("name"),
                   id=int(written.get("id", 0)), state=written.get("state"),
                   plugin=written.get("plugin"), sidechain=written.get("sidechain"))


def _chain(effects) -> list:
    """**A chain as the multitrack is told it**: each effect written, a new
    one (``id`` ``0``) given the next id the chain has free."""
    effects = list(effects)
    next_id = max((int(e.id) for e in effects), default=0) + 1
    out = []
    for effect in effects:
        written = effect.write()
        if not written["id"]:
            written["id"] = next_id
            effect.id = next_id
            next_id += 1
        out.append(written)
    return out


def _effects_of(written: "list | None") -> list:
    return [Effect.read(e) for e in written or []]


@dataclass
class Bus:
    """**A bus of the session**: what tracks' outputs and sends write and a
    track fed by it reads -- a bus track, a return. ``id`` names it wherever it
    is read or written; ``channels`` is its width, and a track fed by it is
    as wide."""

    id: int
    channels: int = 2
    name: "str | None" = None

    def write(self) -> dict:
        out: dict = {"id": int(self.id), "channels": int(self.channels)}
        if self.name is not None:
            out["name"] = self.name
        return out

    @classmethod
    def read(cls, written: dict) -> "Bus":
        return cls(id=int(written["id"]), channels=int(written.get("channels", 2)),
                   name=written.get("name"))


@dataclass
class Send:
    """**One send of a track**: its signal carried to the bus ``to`` (a bus
    id) at its own ``level``, ``pan`` and mute. ``tap`` is where it reads the
    track: ``"pre_effects"``, ``"pre_fader"`` or ``"post_fader"`` (the
    default). ``id`` names it in its track, which a curve over one of its
    ports names (``owner="send/<id>"``); ``0`` is a new one, which the track
    gives its next free id."""

    to: int
    tap: str = "post_fader"
    level: float = 1.0
    pan: float = 0.0
    muted: bool = False
    id: int = 0

    def write(self) -> dict:
        out: dict = {"id": int(self.id), "to": int(self.to)}
        if self.tap != "post_fader":
            out["tap"] = self.tap
        if self.level != 1.0:
            out["level"] = float(self.level)
        if self.pan != 0.0:
            out["pan"] = float(self.pan)
        if self.muted:
            out["muted"] = True
        return out

    @classmethod
    def read(cls, written: dict) -> "Send":
        return cls(to=int(written["to"]), tap=written.get("tap", "post_fader"),
                   level=float(written.get("level", 1.0)), pan=float(written.get("pan", 0.0)),
                   muted=bool(written.get("muted", False)), id=int(written.get("id", 0)))


@dataclass
class LinkSet:
    """**A link set**: tracks that share attributes -- an edit link, a mix
    link or a VCA. ``members`` are track ids. ``edit`` shares the selection,
    so a box held on one member holds the boxes of the others over the same
    time, ``height`` their rows' height in a window and ``lanes`` their take
    lanes shown in a window; ``mix`` names what a
    member moved moves on the others (``"gain"``, ``"pan"``, ``"mute"``,
    ``"solo"``, ``"sends"``, a send's level and mute onto the members' sends
    to the same bus, and ``"inserts"``, a control of an effect onto the
    effect at the same place of each member's chain when it is of the same
    def), by the same offset when ``relative`` and to the same value when
    not, a control always to the same value. ``vca`` names the track of its VCA, whose
    fader, mute and curve scale the members' gain without moving their
    faders. ``active`` off keeps the set and stops what it shares."""

    id: int
    members: list = field(default_factory=list)
    edit: bool = False
    mix: list = field(default_factory=list)
    relative: bool = True
    vca: "int | None" = None
    active: bool = True
    name: "str | None" = None
    height: bool = False
    lanes: bool = False

    def write(self) -> dict:
        out: dict = {"id": int(self.id), "members": [int(m) for m in self.members]}
        if self.name is not None:
            out["name"] = self.name
        edit = ((["selection"] if self.edit else []) + (["height"] if self.height else [])
                + (["lanes"] if self.lanes else []))
        if edit:
            out["edit"] = edit
        if self.mix:
            out["mix"] = list(self.mix)
        if not self.relative:
            out["relative"] = False
        if self.vca is not None:
            out["vca"] = int(self.vca)
        if not self.active:
            out["active"] = False
        return out

    @classmethod
    def read(cls, written: dict) -> "LinkSet":
        return cls(id=int(written["id"]), members=[int(m) for m in written.get("members", [])],
                   edit="selection" in written.get("edit", []), mix=list(written.get("mix", [])),
                   relative=bool(written.get("relative", True)), vca=written.get("vca"),
                   active=bool(written.get("active", True)), name=written.get("name"),
                   height="height" in written.get("edit", []),
                   lanes="lanes" in written.get("edit", []))


@dataclass
class Section:
    """**A section**: a named span of the timeline (an intro, a verse), in
    seconds from ``start`` to ``end``. What it is for is rearranging: copied
    with everything it covers (`MultitrackEditor.copy_section`), deleted with
    it, and played in an order by the multitrack's ``chain``."""

    id: int
    start: float
    end: float
    name: "str | None" = None

    def write(self) -> dict:
        out: dict = {"id": int(self.id),
                     "span": {"start": float(self.start), "end": float(self.end)}}
        if self.name is not None:
            out["name"] = self.name
        return out

    @classmethod
    def read(cls, written: dict) -> "Section":
        span = written.get("span", {})
        return cls(id=int(written["id"]), start=float(span.get("start", 0.0)),
                   end=float(span.get("end", 0.0)), name=written.get("name"))


@dataclass
class Snapshot:
    """**A mix snapshot**: what each strip was set to when it was taken --
    ``strips`` a list of ``{track, level, pan, width, muted, soloed, sends,
    effects}``, ``master`` the master's ``{level, pan, effects}`` -- recalled
    whole or by attribute as one edit (`MultitrackEditor.recall_snapshot`)."""

    id: int
    name: "str | None" = None
    strips: list = field(default_factory=list)
    master: dict = field(default_factory=dict)

    def write(self) -> dict:
        out: dict = {"id": int(self.id), "strips": [dict(s) for s in self.strips],
                     "master": dict(self.master or {"level": 1.0})}
        if self.name is not None:
            out["name"] = self.name
        return out

    @classmethod
    def read(cls, written: dict) -> "Snapshot":
        return cls(id=int(written["id"]), name=written.get("name"),
                   strips=[dict(s) for s in written.get("strips", [])],
                   master=dict(written.get("master", {})))


@dataclass
class CurveRegion:
    """**A curve region**: a span of a track's curve that is an object, from
    ``start`` to ``end`` in seconds. The points are the curve's; a region
    names the span they are in. Regions with the same ``link`` share the
    hand's edits of their points; ``None`` is independent."""

    id: int
    start: float
    end: float
    link: "int | None" = None
    name: "str | None" = None

    @classmethod
    def read(cls, written: dict) -> "CurveRegion":
        return cls(id=int(written["id"]), start=float(written.get("start", 0.0)),
                   end=float(written.get("end", 0.0)), link=written.get("link"),
                   name=written.get("name"))


def _sends(sends) -> list:
    """**Sends as a track is told them**: a new one (``id`` ``0``) given the
    next id the track has free."""
    sends = list(sends)
    next_id = max((int(s.id) for s in sends), default=0) + 1
    out = []
    for send in sends:
        if not send.id:
            send.id = next_id
            next_id += 1
        out.append(send.write())
    return out


class Master:
    """**The multitrack's master**: what every track's output sums into, its
    fader, its balance and its chain of effects -- a view of the
    multitrack's, never a copy."""

    __slots__ = ("_multitrack",)

    def __init__(self, multitrack: "Multitrack") -> None:
        self._multitrack = multitrack

    def _written(self) -> dict:
        return dict(self._multitrack._mt.call("state").get("master", {}))

    @property
    def level(self) -> float:
        """**Its fader**, as a linear gain: the last stage of every track."""
        return float(self._written().get("level", 1.0))

    @level.setter
    def level(self, value: float) -> None:
        self._multitrack._set_parameter("master/gain", value, "set the master's level")

    @property
    def pan(self) -> float:
        """Its balance, ``-1`` to ``1``, over a stereo master."""
        return float(self._written().get("pan", 0.0))

    @pan.setter
    def pan(self, value: float) -> None:
        self._multitrack._set_parameter("master/pan", value, "set the master's pan")

    @property
    def effects(self) -> "list[Effect]":
        """**Its effects**, in the order they process it. Setting the list is
        one edit, which one undo puts back."""
        return _effects_of(self._multitrack._mt.call("state").get("master", {}).get("effects"))

    @effects.setter
    def effects(self, effects) -> None:
        self._multitrack._edit({"intent": "seteffects", "owner": "master",
                                "effects": _chain(effects)}, "set the master's effects")


@dataclass
class Fade:
    """**A region's fade**: how long it lasts, in seconds, and the shape of the
    one envelope segment it is.

    A region's two fades make a trapezoid over its box -- from silence to full
    level, full level, back to silence -- and each sloped side is a segment like
    any other envelope's: ``shape`` is one of the names an `Env` segment takes
    (``"lin"``, ``"exp"``, ``"sin"``, ``"wel"``, ``"curve"`` ...) and ``curve``
    the curvature for ``"curve"``. The default is ``"wel"``, **equal power**:
    quick at first and slow at the end of a rise, so a fade out against a fade
    in of the same length keeps the summed power constant.
    """

    length: float
    shape: str = "wel"
    curve: float = 0.0
    #: Whether the fade is the half of a **crossfade** the multitrack made
    #: where two regions overlap, rather than one a person drew.
    crossfade: bool = False
    #: Whether the fade is the edge a **cut** left, a butt edge while
    #: the other half reads on beside it and gone once it does not.
    cut: bool = False

    def write(self) -> dict:
        return _write("fade", {"length": self.length, "shape": self.shape,
                               "curve": self.curve, "crossfade": self.crossfade,
                               "cut": self.cut})

    @classmethod
    def read(cls, written: dict) -> "Fade":
        whole = _read("fade", written)
        return cls(length=whole["length"], shape=whole["shape"], curve=whole["curve"],
                   crossfade=whole["crossfade"], cut=whole["cut"])

@dataclass
class Content:
    """What fills a region: a **window** onto a source.

    Not the clipboard's content, which is what was *copied*. Two nouns in two
    modules, each the right word where it stands: this one is a region's
    ``content`` field, and the format tags it ``fill``.

    One class with a `fill` saying which shape it is, because that is how the
    format writes it. A window is the one fill this build knows; any other is
    carried whole and written back as it came, so a file a newer writer
    saved is not lost by passing through here.

    A window carries its `playrate` (a property of *this* placement: two regions
    over one source may play it at two rates) and the `args` of **this**
    evaluation, for a window onto something generated -- a function placed twice
    is two evaluations, possibly with different arguments, and the document
    carries them without reading them.
    """

    fill: str
    window: "dict | None" = None
    playrate: float = 1.0
    args: "dict | None" = None
    other: "dict | None" = None
    #: Whether the window **wraps**: past the end of the source it begins
    #: again, and before the beginning it shows the source's own tail. What a
    #: box longer than what it reads means -- the alternative being that it
    #: simply stops, which is what a box that does not loop does. A property of
    #: *this* placement, like `playrate`: two regions over one recording may
    #: loop and not loop.
    looping: bool = False

    @classmethod
    def onto(cls, window: dict, *, playrate: float = 1.0,
             args: "dict | None" = None, looping: bool = False) -> "Content":
        """A window onto a source: `{"source": ..., "start": ..., "duration":
        ...}`, the source being one of the file's table.

        `duration` is how much of the source the window **reaches** -- the whole
        take, or the sum of a join's segments -- and not how much the region
        shows: the region's own `length` says that, and a trim that hides part
        of the source leaves `duration` alone so the edge can be pulled back."""
        return cls(fill="window", window=window, playrate=playrate, args=args,
                   looping=looping)

    def write(self) -> dict:
        if self.fill == "window" and self.other is None:
            out: dict = {"fill": "window", "window": self.window,
                         "playrate": self.playrate, "loop": self.looping}
            if self.args is not None:
                out["args"] = self.args
            return _write("content", out)
        # A fill this build does not know, carried whole.
        return _write("content", dict(self.other or {}))

    @classmethod
    def read(cls, written: dict) -> "Content":
        answer = _native.document_value({"read": "content", "value": written})
        whole = answer["value"]
        if answer.get("unknown"):
            # A fill this build does not know, or a window the crate cannot
            # read: carried whole.
            return cls(fill=str(whole.get("fill")), other=dict(whole))
        return cls(fill="window", window=whole["window"], playrate=whole["playrate"],
                   args=whole.get("args"), looping=whole["loop"])

def crate_points(points, curve=None) -> list:
    """A break-point list as the **document's** points: ``{"at", "value",
    "data"}``, with the segment's shape in the point's own ``data``.

    The one place the two vocabularies meet in this direction. Reads every
    spelling `clausters.defs.ugens.quads` does, curve names included, and the
    crate carries the ``data`` without ever reading it -- which is what lets a
    shape survive an undo instead of coming back straight.
    """
    from ..defs.ugens import quads

    return [{"at": at, "value": value,
             "data": {"shape": shape, "curve": curvature}}
            for at, value, shape, curvature in quads(points, curve)]


def flat_points(points) -> list:
    """The document's points back as the flat ``[t, v, shape, curve, ...]``
    quads the ``bpf`` view and a curve both speak -- the other direction.

    A point that says nothing about its segment is linear, which is what a curve
    drawn somewhere that has no shapes means.
    """
    out: list = []
    for point in points:
        data = point.get("data") or {}
        out += [float(point.get("at", 0.0)), float(point.get("value", 0.0)),
                int(data.get("shape", 1)), float(data.get("curve", 0.0))]
    return out


def _points(points) -> list:
    """Points as the document writes them: a ``{"at", "value", ...}`` dict is
    taken as it is, and an ``(at, value)`` pair becomes one."""
    out = []
    for point in points:
        if isinstance(point, dict):
            out.append(dict(point))
        else:
            at, value = point
            out.append({"at": float(at), "value": float(value)})
    return out


class Automation:
    """A curve over one parameter, in its holder's time.

    `target` says **what this automates** in the client's terms and is never
    read here -- a control name, a bus, a plugin's parameter index -- the same
    door a leaf's configuration is, and for the same reason. The points are
    `{"at": t, "value": v, "data": ...}`, the shape `clausters.document`'s
    points vocabulary already carries; ``(at, value)`` pairs are read as
    such points. What ``at`` counts is the holder's: seconds on a `Track`,
    seconds from the region's start on a `Region`, beats on a
    `clausters.seq.EventSequence`, beats from the note's start on one of its
    events.

    **One class, free or held.** Built by a script, a curve is a **value**
    that nothing holds. Added to a holder -- a sequence or one of its events
    (``seq.automation.add``, ``event.automation.add``), a track or a region of
    a multitrack (``track.automation.add``, ``region.automation.add``) -- it is
    a **live view** of the curve the holder keeps: reading a field asks the
    holder, so it reads what an editor left there, writing one writes the
    curve back, and the same curve read twice is the same object. A curve its
    holder no longer keeps -- removed, or undone away -- is **detached**:
    `held` is ``False`` and reading it raises `ValueError`, until an undo
    brings it back.
    """

    _FIELDS = ("id", "target", "name", "points", "visible", "enabled", "trim", "regions",
               "extra")

    def __init__(self, target=None, points=(), name: "str | None" = None, *,
                 visible: bool = False, enabled: bool = True, trim: bool = False,
                 extra: "dict | None" = None, id: int = 0):
        #: ``(holder, scope)`` while something holds it: a sequence and the
        #: event id or ``None``, or a multitrack and ``("track"|"region", id)``.
        self._holder = None
        self._id = int(id)
        self._value = {"target": target, "name": name, "points": _points(points),
                       "visible": bool(visible), "enabled": bool(enabled),
                       "trim": bool(trim), "extra": dict(extra or {})}

    @classmethod
    def _held_by(cls, holder, scope, id: int) -> "Automation":
        """The view of curve ``id`` that ``holder`` keeps in ``scope``."""
        curve = cls.__new__(cls)
        curve._bind(holder, scope, id)
        return curve

    def _bind(self, holder, scope, id: int) -> None:
        """Become the view of curve ``id`` the holder now keeps."""
        self._holder = (holder, scope)
        self._id = int(id)
        self._value = None

    def _lane(self) -> dict:
        """This curve as a lane of an `Area`: a track's curve only."""
        if self._holder is None or self._holder[1][0] != "track":
            raise ValueError("a lane of an area is a track's content or one of its curves")
        return {"track": int(self._holder[1][1]), "curve": self._id}

    # ---- the fields ----

    def _written(self) -> dict:
        """The curve as its holder writes it: the value, or what the sequence
        holds now."""
        if self._holder is None:
            out = {"id": self._id, **self._own()}
            out["points"] = list(out["points"])
            return out
        holder, scope = self._holder
        written = holder._curve(scope, self._id)
        if written is None:
            raise ValueError("its holder no longer keeps this curve")
        return written

    @property
    def _history_owner(self):
        """The structure that holds the curve -- a sequence, a multitrack --
        whose history it shares (`clausters.document.Editing.of`), or ``None``
        for a free value."""
        return None if self._holder is None else self._holder[0]

    @property
    def held(self) -> bool:
        """Whether something holds the curve: ``False`` for a free value, and
        for a view whose curve was removed."""
        if self._holder is None:
            return False
        try:
            self._written()
        except ValueError:
            return False
        return True

    @property
    def id(self) -> int:
        """The curve's identity in its holder; ``0`` for a value nothing holds
        yet."""
        return self._id

    @id.setter
    def id(self, value: int) -> None:
        if self._holder is not None:
            raise AttributeError("a held curve keeps the id its holder gave it")
        self._id = int(value)

    def _own(self) -> dict:
        """The value of a curve no holder keeps: it holds its own."""
        assert self._value is not None, "a curve with no holder holds its value"
        return self._value

    def _field(self, name: str) -> Any:
        written = self._written()
        if name == "extra":
            if self._holder is None:
                return written["extra"]
            return {k: v for k, v in written.items() if k not in self._FIELDS}
        if self._holder is not None:
            # Held, the curve is read whole: only what says none is left out.
            written = _read("automation", written)
        return written.get(name)

    def _write(self, name: str, value) -> None:
        """Write one field: into the value, or -- for a held curve -- the
        whole curve back into its holder, which keeps its id."""
        if self._holder is None:
            self._own()[name] = value
            return
        written = dict(self._written())
        if name == "extra":
            written = {k: v for k, v in written.items() if k in self._FIELDS}
            written.update(value)
        else:
            written[name] = value
        holder, scope = self._holder
        holder._write_curve(scope, written, "edit a curve")

    def remove(self) -> None:
        """Remove the curve from what holds it. This object is left detached,
        and an undo that brings the curve back brings it back too. A free curve
        is held by nothing, so there is nothing to remove it from:
        `ValueError`."""
        if self._holder is None:
            raise ValueError("a free curve is held by nothing")
        self._written()
        holder, scope = self._holder
        holder._remove_curve(scope, self._id)

    @property
    def target(self):
        """What the curve drives, in its holder's vocabulary."""
        return self._field("target")

    @property
    def port(self) -> "str | None":
        """**The port the curve drives**, on a track or a region: ``"gain"``,
        ``"pan"``, ``"width"``, ``"mute"`` (`strip_ports`) -- the target's
        ``port``, or ``None`` for a target that names none."""
        target = self.target
        return target.get("port") if isinstance(target, dict) else None

    @target.setter
    def target(self, value) -> None:
        self._write("target", value)

    @property
    def name(self) -> "str | None":
        """What a reader calls the curve."""
        return self._field("name")

    @name.setter
    def name(self, value: "str | None") -> None:
        self._write("name", value)

    @property
    def points(self) -> list:
        """The points, ``{"at", "value", "data"}``, in order. A copy: change a
        curve by assigning its points, or with `set_points`."""
        return list(self._field("points"))

    @points.setter
    def points(self, value) -> None:
        self._write("points", _points(value))

    @property
    def visible(self) -> bool:
        """Whether the curve is shown. The **view's**, and kept here because
        which curves a person had open is part of reopening the work as they
        left it."""
        return bool(self._field("visible"))

    @visible.setter
    def visible(self, value: bool) -> None:
        self._write("visible", bool(value))

    @property
    def enabled(self) -> bool:
        """Whether the curve is being applied. A curve can be kept and switched
        off without being deleted, which is what an arm or a bypass is."""
        return bool(self._field("enabled"))

    @enabled.setter
    def enabled(self, value: bool) -> None:
        self._write("enabled", bool(value))

    @property
    def trim(self) -> bool:
        """**Whether it is a trim curve**: its values are added to the curve
        of the same target -- in decibels over a gain, as an offset
        otherwise -- so a level is adjusted over existing automation without
        rewriting it (`MultitrackEditor.coalesce_trims` folds it in)."""
        return bool(self._field("trim"))

    @trim.setter
    def trim(self, value: bool) -> None:
        self._write("trim", bool(value))

    @property
    def regions(self) -> "list[CurveRegion]":
        """**Its curve regions**: spans of it that are objects, made, copied,
        linked and dissolved by `MultitrackEditor`'s curve region verbs."""
        return [CurveRegion.read(r) for r in (self._field("regions") or [])]

    @property
    def extra(self) -> dict:
        """Fields a newer writer wrote, carried as they are."""
        return dict(self._field("extra"))

    @extra.setter
    def extra(self, value: dict) -> None:
        self._write("extra", dict(value))

    # ---- the curve protocol ----

    def to_points(self) -> list:
        """The curve as the flat ``[t, v, shape, curve, ...]`` break points the
        ``bpf`` view and a ``"points"`` event speak -- the curve protocol
        `clausters.gui.edit` opens a curve by, shared with
        `clausters.defs.ugens.Env` and `clausters.defs.ugens.Bpf`.

        A point that says nothing about its segment is linear, which is what a
        curve drawn somewhere that has no shapes means."""
        return flat_points(self.points)

    def set_points(self, points, curve=None) -> "Automation":
        """Take the curve's break points from a break-point list, in place --
        the other half of `to_points`, and what an editor writes back through.
        Reads every spelling `clausters.defs.ugens.quads` does, curve names
        included.

        The shape of each segment travels in the point's own ``data``, which the
        document crate carries and never reads."""
        self.points = crate_points(points, curve)
        return self

    # ---- as a channel's curve ----

    def play(self, destination=None) -> "Automation":
        """**Play it as a channel's curve** on ``destination`` (the ambient
        server when ``None``): from now on it sets the control its `target`
        names on the notes of its channel -- ``{"control": "amp", "channel":
        0}``, or every channel without one -- those sounding and those to
        come, its points counted in beats from this moment, and it holds its
        last value past its end (`clausters.defs.Server.play_automation`).

        The timeline-item protocol, so a curve is placed on a
        `clausters.seq.Timeline` like an event. A note's own curve is not
        played: it is the event's (``Event(automation=[curve])``). Returns the
        curve, whose `stop` ends it."""
        if destination is None:
            from ..base.main import main

            destination = main.resolve_server()
        handler = getattr(destination, "play_automation", None)
        if handler is None:
            raise TypeError(
                f"a curve plays on a server, where it sets a control of the notes "
                f"of its channel; {type(destination).__name__} does not play one")
        if self.enabled:
            self.stop()
            self._playing = (destination, handler(self))
        return self

    def stop(self) -> None:
        """Stop it as a channel's curve: the notes it reached keep the last
        value it set. Nothing when it is not playing."""
        playing, self._playing = getattr(self, "_playing", None), None
        if playing is not None and playing[1] is not None:
            playing[0].curves.stop(playing[1])

    # ---- as data ----

    def write(self) -> dict:
        written = dict(self._written())
        if self._holder is None:
            written.update(written.pop("extra"))
        return _write("automation", {**written, "id": self._id})

    @classmethod
    def read(cls, written: dict) -> "Automation":
        whole = _read("automation", written)
        known = ("id", "name", "target", "points", "visible", "enabled")
        return cls(
            id=whole["id"],
            target=whole.get("target"),
            name=whole.get("name"),
            points=whole["points"],
            visible=whole["visible"],
            enabled=whole["enabled"],
            extra=_unknown_fields(whole, *known),
        )

    def __eq__(self, other) -> bool:
        if not isinstance(other, Automation):
            return NotImplemented
        if self._holder is not None or other._holder is not None:
            return self is other
        return self.write() == other.write()

    __hash__ = object.__hash__

    def __repr__(self) -> str:
        if self._holder is not None and not self.held:
            return "<Automation, detached>"
        written = self._written()
        name = f" {written['name']!r}" if written.get("name") else ""
        count = len(written.get("points") or ())
        return (f"<Automation{name} {written.get('target')!r}, "
                f"{count} point{'' if count == 1 else 's'}>")


class _Held:
    """**An object that stands for one structure of a multitrack**: the
    multitrack and the structure's id, never a copy. Reading a field asks the
    multitrack, so it reads what an editor left there; writing one is an edit
    in the multitrack's vocabulary. The same structure read twice is the same
    object (`Multitrack` keeps an identity map), and one the multitrack no
    longer holds -- removed, or undone away -- is **detached**: `held` is
    ``False`` and reading it raises `ValueError`, until an undo brings it
    back."""

    __slots__ = ("_multitrack", "_id", "__weakref__")

    #: The door's verb that reads one of these, and what it is called.
    _verb = ""
    _noun = ""

    @classmethod
    def _of(cls, multitrack, id: int):
        held = cls.__new__(cls)
        held._multitrack = multitrack
        held._id = int(id)
        return held

    def _found(self, whole: bool = False) -> dict:
        """What the door answers for this structure; `ValueError` when the
        multitrack no longer holds it. ``whole`` answers it with every field
        whose default is a value written out, which is what a field is read
        from, so nothing here defaults one."""
        where = {"whole": True} if whole else {}
        found = self._multitrack._mt.call(self._verb, id=self._id, **where)
        if found is None:
            raise ValueError(f"the multitrack no longer holds this {self._noun}")
        return found

    @property
    def held(self) -> bool:
        """Whether the multitrack still holds it."""
        return self._multitrack._mt.call(self._verb, id=self._id) is not None

    @property
    def multitrack(self) -> "Multitrack":
        """The multitrack it belongs to."""
        return self._multitrack

    @property
    def _history_owner(self):
        """The multitrack, whose history it shares
        (`clausters.document.Editing.of`)."""
        return self._multitrack


class Region(_Held):
    """**One placed thing on a take lane**: a span of the timeline, and what
    fills it -- a view of a region the multitrack holds, made by
    ``lane.regions.add``.

    `position` and `length` are the region's own, in seconds. They are **not**
    the content's: a region may show part of what it holds, and trimming moves
    these without touching the source. Each field is written through the
    multitrack's own verb: the position and the layer are where it is placed,
    the length and the content what it shows, the fades its fades, and the rest
    a rewrite of its take lane.
    """

    __slots__ = ()
    _verb = "region"
    _noun = "region"

    def _region(self) -> dict:
        return self._found()["region"]

    def _fields(self) -> dict:
        """The region whole, for reading a field."""
        return self._found(whole=True)["region"]

    @property
    def take_lane(self) -> "TakeLane":
        """The take lane it sits on."""
        return self._multitrack._view(TakeLane, self._found()["takeLane"])

    @property
    def track(self) -> "Track":
        """The track it belongs to."""
        return self._multitrack._view(Track, self._found()["track"])

    @property
    def position(self) -> float:
        """Where it starts on the timeline, in seconds."""
        return float(self._fields()["position"])

    @position.setter
    def position(self, value: float) -> None:
        self.place(position=value)

    @property
    def layer(self) -> int:
        """Which of the overlapping regions on its take lane is on top --
        higher is nearer the front."""
        return int(self._fields()["layer"])

    @layer.setter
    def layer(self, value: int) -> None:
        self.place(layer=value)

    def place(self, take_lane: "TakeLane | None" = None, *,
              position: "float | None" = None, layer: "int | None" = None) -> None:
        """**Place it**: on ``take_lane`` -- of this track or of another --
        at ``position``, on ``layer``, each left as it is when not given. One
        edit, whatever moved, so it undoes in one step."""
        found = self._found(whole=True)
        region = found["region"]
        lane = found["takeLane"] if take_lane is None else take_lane._id
        track = found["track"] if take_lane is None else take_lane._found()["track"]
        self._multitrack._edit({
            "intent": "placeregion", "region": self._id, "track": int(track),
            "take_lane": int(lane),
            "position": float(region["position"] if position is None else position),
            "layer": int(region["layer"] if layer is None else layer),
        }, "move a region")

    @property
    def length(self) -> float:
        """How long it occupies, in seconds -- not the content's length."""
        return float(self._fields()["length"])

    @length.setter
    def length(self, value: float) -> None:
        self.trim(length=value)

    @property
    def content(self) -> Content:
        """What fills it, as a value: change it by assigning one."""
        return Content.read(self._fields()["content"])

    @content.setter
    def content(self, value: Content) -> None:
        self.trim(content=value)

    def trim(self, *, position: "float | None" = None, length: "float | None" = None,
             content: "Content | None" = None) -> None:
        """**How much of it shows, and from where**: a right-hand trim moves the
        length, a left-hand one the position, the length and the window into the
        source -- which is why the content is part of it. What is not given is
        left as it is."""
        region = self._fields()
        intent = {"intent": "trimregion", "region": self._id,
                  "position": float(region["position"] if position is None else position),
                  "length": float(region["length"] if length is None else length)}
        if content is not None:
            intent["content"] = content.write()
        self._multitrack._edit(intent, "trim a region")

    @property
    def fade_in(self) -> "Fade | None":
        """Its fade in, as a value, or ``None``."""
        fade = self._fields().get("fade_in")
        return None if fade is None else Fade.read(fade)

    @fade_in.setter
    def fade_in(self, value: "Fade | None") -> None:
        self._fades(value, self.fade_out)

    @property
    def fade_out(self) -> "Fade | None":
        """Its fade out, as a value, or ``None``."""
        fade = self._fields().get("fade_out")
        return None if fade is None else Fade.read(fade)

    @fade_out.setter
    def fade_out(self, value: "Fade | None") -> None:
        self._fades(self.fade_in, value)

    def _fades(self, fade_in, fade_out) -> None:
        intent = {"intent": "faderegion", "region": self._id}
        if fade_in is not None:
            intent["fade_in"] = fade_in.write()
        if fade_out is not None:
            intent["fade_out"] = fade_out.write()
        self._multitrack._edit(intent, "fade a region")

    def _parameter(self, port: str, value, label: str) -> None:
        """Sets ``port`` of its strip, alone."""
        self._multitrack._set_parameter(f"region/{self._id}/{port}", value, label)

    @property
    def name(self) -> "str | None":
        """What a reader calls it -- a label, never a second identity."""
        return self._fields().get("name")

    @name.setter
    def name(self, value: "str | None") -> None:
        self._write("name", value, "rename a region")

    @property
    def muted(self) -> bool:
        """Silenced without being removed. The region's own, not its track's."""
        return bool(self._fields()["muted"])

    @muted.setter
    def muted(self, value: bool) -> None:
        self._parameter("mute", bool(value), "mute a region")

    @property
    def level(self) -> float:
        """**Its level**, as a linear gain: before the track's fader, so the
        two multiply. Unity by default."""
        return float(self._fields().get("level", 1.0))

    @level.setter
    def level(self, value: float) -> None:
        self._parameter("gain", value, "set a region's level")

    @property
    def effects(self) -> "list[Effect]":
        """**Its effects**, in the order they process it, before its track's.
        Setting the list is one edit, which one undo puts back."""
        return _effects_of(self._fields().get("effects"))

    @effects.setter
    def effects(self, effects) -> None:
        self._multitrack._edit({"intent": "seteffects", "owner": {"region": self._id},
                                "effects": _chain(effects)}, "set a region's effects")

    @property
    def processes(self) -> "list[Effect]":
        """**The processes rendered into what it reads**, in the order they
        were applied over the source it read before the first: an offline
        process applied to it (`MultitrackEditor.process`), which a render
        sets, never an edit of the list. Empty when none was."""
        processed = self._fields().get("processed") or {}
        return _effects_of(processed.get("processes"))

    @property
    def pan(self) -> float:
        """**Its pan**, -1 (left) to 1 (right), before the track's."""
        return float(self._fields().get("pan", 0.0))

    @pan.setter
    def pan(self, value: float) -> None:
        self._parameter("pan", value, "pan a region")

    @property
    def color(self) -> "str | None":
        """The color its box is drawn in, as a CSS color; `None` is the
        track's."""
        return self._fields().get("color")

    @color.setter
    def color(self, value: "str | None") -> None:
        self._write("color", value, "color a region")

    @property
    def snap(self) -> float:
        """**Its snap point**, in seconds from its start: the instant of it a
        move and a quantize put on the grid, rather than its start. ``0`` is
        the start."""
        return float(self._fields().get("snap", 0.0))

    @snap.setter
    def snap(self, value: float) -> None:
        self._write("snap", float(value) or None, "set the snap point")

    @property
    def lock(self) -> dict:
        """**What its lock holds**: ``position``, ``length`` and
        ``everything``, each a bool. A held position or length refuses an
        edit that would move it; everything refuses any edit but the lock's
        own."""
        lock = self._fields().get("lock") or {}
        return {key: bool(lock.get(key, False))
                for key in ("position", "length", "everything")}

    @lock.setter
    def lock(self, value: dict) -> None:
        lock = {key: True for key in ("position", "length", "everything")
                if value.get(key)}
        self._write("lock", lock or None, "lock" if lock else "unlock")

    @property
    def timebase(self) -> "str | None":
        """**What a tempo change does to it**: ``"time"`` (nothing),
        ``"beats"`` (it moves with its beat) or ``"beats_stretched"`` (it moves
        and stretches), or ``None`` for fixed in time, the default."""
        return self._fields().get("timebase")

    @timebase.setter
    def timebase(self, value: "str | None") -> None:
        self._write("timebase", value, "set the timebase")

    @property
    def reverse(self) -> bool:
        """**Whether it reads its source backwards.** Changed by the
        editor's ``reverse``, which keeps what it shows."""
        return bool(self._fields().get("reverse", False))

    @property
    def keep_pitch(self) -> bool:
        """**Whether it is kept at its pitch**: its playrate changes how long
        it lasts and not how high it sounds. Changed by the editor's
        ``keep_pitch`` and ``stretch``."""
        return bool(self._fields().get("keep_pitch", False))

    @property
    def pitch(self) -> float:
        """**Its transposition**, in semitones, over what its playrate does
        to its pitch. Changed by the editor's ``transpose``."""
        return float(self._fields().get("pitch", 0.0))

    @property
    def formants(self) -> bool:
        """**Whether its formants are kept** when it is transposed. Changed
        by the editor's ``keep_formants``."""
        return bool(self._fields().get("formants", False))

    @property
    def midi_output(self) -> "str | None":
        """**The MIDI output a box of notes plays out of**, by its name, in
        place of its track's (`Track.midi_output`); ``None`` for the track's.
        Changed by the editor's ``region_midi_output``."""
        return self._fields().get("midi_output")

    @property
    def matrix(self):
        """**How its source's channels reach its outputs**, or ``None`` for
        as recorded: a list of source channels per output (``-1`` silent), or
        a list of gains per output (a negative gain inverts the polarity).
        Changed by the editor's ``channels`` and ``polarity``."""
        return self._fields().get("matrix")

    @property
    def group(self) -> "int | None":
        """The group it is acted on whole with, or ``None``
        (`Multitrack.group`)."""
        group = self._fields().get("group")
        return None if group is None else int(group)

    @property
    def link(self) -> "int | None":
        """The copies it is linked with, or ``None`` (`Multitrack.link`)."""
        link = self._fields().get("link")
        return None if link is None else int(link)

    @property
    def extra(self) -> dict:
        """Fields a newer writer wrote, carried as they are."""
        return _unknown_fields(self._fields(), *_REGION_FIELDS)

    @property
    def automation(self) -> "Curves":
        """**The curves that act on this placement alone**, as a live
        collection: drawn inside the region, their points in seconds from its
        start."""
        return Curves(self._multitrack, ("region", self._id))

    @property
    def end(self) -> float:
        """Where it ends: its position plus its length."""
        region = self._region()
        return float(region["position"]) + float(region["length"])

    def overlaps(self, other: "Region") -> bool:
        """Whether the two occupy any of the same time.

        Half-open, so a region ending exactly where the next begins does not
        overlap it -- which is what makes a cut into two regions not a crossfade.
        """
        return self.position < other.end and other.position < self.end

    def _write(self, field: str, value, label: str) -> None:
        """One field written by rewriting its take lane, which keeps every
        region's identity."""
        lane = self._found()["takeLane"]
        regions = self._multitrack._mt.call("takeLane", id=int(lane))["takeLane"].get("regions", [])
        for region in regions:
            if int(region["id"]) == self._id:
                if value is None:
                    region.pop(field, None)
                else:
                    region[field] = value
        self._multitrack._edit({"intent": "settakelane", "take_lane": int(lane),
                                "regions": regions}, label)

    def remove(self) -> None:
        """Take it off its take lane. This object is left detached, and an undo
        that brings the region back brings it back too."""
        lane = self._found()["takeLane"]
        regions = self._multitrack._mt.call("takeLane", id=int(lane))["takeLane"].get("regions", [])
        self._multitrack._edit({"intent": "settakelane", "take_lane": int(lane),
                                "regions": [r for r in regions if int(r["id"]) != self._id]},
                               "remove a region")

    def write(self) -> dict:
        """The region as the crate writes it."""
        return dict(self._region())

    def __repr__(self) -> str:
        if not self.held:
            return "<Region, detached>"
        region = self._region()
        name = f" {region['name']!r}" if region.get("name") else ""
        return (f"<Region{name} at {float(region['position']):g} s, "
                f"{float(region['length']):g} s>")


_REGION_FIELDS = ("id", "position", "length", "content", "name", "layer",
                  "fade_in", "fade_out", "muted", "level", "pan", "color",
                  "automation", "snap", "lock", "timebase", "reverse", "matrix",
                  "group", "link", "effects", "processed", "keep_pitch", "pitch",
                  "formants", "midi_output")


class Regions:
    """**The regions a take lane holds, as a live collection**, in position
    order: iterate it, index it, and ``add`` one."""

    __slots__ = ("_lane",)

    def __init__(self, lane: "TakeLane"):
        self._lane = lane

    def _ids(self) -> list:
        ids = self._lane._multitrack._ids("regions", takeLane=self._lane._id)
        if ids is None:
            raise ValueError("the multitrack no longer holds this take lane")
        return ids

    def __len__(self) -> int:
        return len(self._ids())

    def __iter__(self):
        return iter([self._lane._multitrack._view(Region, i) for i in self._ids()])

    @overload
    def __getitem__(self, i: int) -> Region: ...

    @overload
    def __getitem__(self, i: slice) -> "list[Region]": ...

    def __getitem__(self, i):
        ids = self._ids()
        if isinstance(i, slice):
            return [self._lane._multitrack._view(Region, n) for n in ids[i]]
        return self._lane._multitrack._view(Region, ids[i])

    def add(self, position: float, length: float, content: Content, *,
            name: "str | None" = None, layer: int = 0, fade_in: "Fade | None" = None,
            fade_out: "Fade | None" = None, muted: bool = False) -> Region:
        """**Place a region** at ``position`` for ``length`` seconds, filled with
        ``content``, and answer it. The multitrack names it."""
        multitrack = self._lane._multitrack
        (id,) = multitrack._mint(1)
        written: dict = {"id": id, "position": float(position), "length": float(length),
                         "content": content.write()}
        if name is not None:
            written["name"] = str(name)
        if layer:
            written["layer"] = int(layer)
        if fade_in is not None:
            written["fade_in"] = fade_in.write()
        if fade_out is not None:
            written["fade_out"] = fade_out.write()
        if muted:
            written["muted"] = True
        regions = self._lane._lane().get("regions", [])
        multitrack._edit({"intent": "settakelane", "take_lane": self._lane._id,
                          "regions": [*regions, written]}, "add a region")
        return multitrack._view(Region, id)

    def __repr__(self) -> str:
        return f"<{len(self)} regions>"


class TakeLane(_Held):
    """**One of a track's several contents**: an ordered list of regions -- a
    view of a take lane the multitrack holds, made by ``track.take_lanes.add``
    (a track starts with one).
    """

    __slots__ = ()
    _verb = "takeLane"
    _noun = "take lane"

    def _lane(self) -> dict:
        return self._found()["takeLane"]

    @property
    def track(self) -> "Track":
        """The track that holds it."""
        return self._multitrack._view(Track, self._found()["track"])

    @property
    def name(self) -> "str | None":
        """What a reader calls it."""
        return self._found(whole=True)["takeLane"].get("name")

    @name.setter
    def name(self, value: "str | None") -> None:
        track = self._found()["track"]
        self._multitrack._rewrite_track(track, lambda t: _set_lane_field(
            t, self._id, "name", value), "rename a take lane")

    @property
    def regions(self) -> Regions:
        """Its regions, as a live collection in position order."""
        return Regions(self)

    @property
    def end(self) -> float:
        """Where its last region ends, or zero when there are none."""
        return max((float(r["position"]) + float(r["length"])
                    for r in self._found(whole=True)["takeLane"]["regions"]), default=0.0)

    def remove(self) -> None:
        """Take it off its track, with its regions. This object is left
        detached."""
        track = self._found()["track"]
        self._multitrack._rewrite_track(track, lambda t: t.update(
            take_lanes=[lane for lane in t.get("take_lanes", [])
                        if int(lane["id"]) != self._id]), "remove a take lane")

    def write(self) -> dict:
        """The take lane as the crate writes it."""
        return dict(self._lane())

    def __repr__(self) -> str:
        if not self.held:
            return "<TakeLane, detached>"
        lane = self._lane()
        name = f" {lane['name']!r}" if lane.get("name") else ""
        return f"<TakeLane{name}, {len(lane.get('regions', []))} regions>"


def _set_lane_field(track: dict, lane: int, field: str, value) -> None:
    for written in track.get("take_lanes", []):
        if int(written["id"]) == lane:
            if value is None:
                written.pop(field, None)
            else:
                written[field] = value


class TakeLanes:
    """**The take lanes a track holds, as a live collection**: iterate it,
    index it, and ``add`` one."""

    __slots__ = ("_track",)

    def __init__(self, track: "Track"):
        self._track = track

    def _ids(self) -> list:
        ids = self._track._multitrack._ids("takeLanes", track=self._track._id)
        if ids is None:
            raise ValueError("the multitrack no longer holds this track")
        return ids

    def __len__(self) -> int:
        return len(self._ids())

    def __iter__(self):
        return iter([self._track._multitrack._view(TakeLane, i) for i in self._ids()])

    @overload
    def __getitem__(self, i: int) -> TakeLane: ...

    @overload
    def __getitem__(self, i: slice) -> "list[TakeLane]": ...

    def __getitem__(self, i):
        ids = self._ids()
        if isinstance(i, slice):
            return [self._track._multitrack._view(TakeLane, n) for n in ids[i]]
        return self._track._multitrack._view(TakeLane, ids[i])

    def add(self, name: "str | None" = None) -> TakeLane:
        """**Add an empty take lane** under the others, and answer it."""
        multitrack = self._track._multitrack
        (id,) = multitrack._mint(1)
        written: dict = {"id": id}
        if name is not None:
            written["name"] = str(name)
        multitrack._rewrite_track(self._track._id, lambda t: t.update(
            take_lanes=[*t.get("take_lanes", []), written]), "add a take lane")
        return multitrack._view(TakeLane, id)

    def __repr__(self) -> str:
        return f"<{len(self)} take lanes>"


class Track(_Held):
    """**A row of the multitrack**: several take lanes, one of them playing, the
    curves over it, and whatever the client says it is -- a view of a track the
    multitrack holds, made by ``mt.tracks.add``.

    **What a track *is* -- an instrument, a bus, a folder -- is not here.** That
    is `config`, carried and never interpreted, for the reason a leaf is opaque:
    a def is code in the language of whoever wrote it. What the document owns is
    the structure: which take lanes, which one plays, what is placed on them.
    """

    __slots__ = ()
    _verb = "track"
    _noun = "track"

    def _lane(self) -> dict:
        """This track's content as a lane of an `Area`."""
        return {"track": self._id}

    def _field(self, name: str) -> Any:
        """One field, read from the track whole: only what says none is
        absent."""
        return self._found(whole=True).get(name)

    def _set(self, name: str, value, label: str) -> None:
        def write(track: dict) -> None:
            if value is None:
                track.pop(name, None)
            else:
                track[name] = value
        self._multitrack._rewrite_track(self._id, write, label)

    def _parameter(self, port: str, value, label: str) -> None:
        """Sets ``port`` of its strip, alone."""
        self._multitrack._set_parameter(f"track/{self._id}/{port}", value, label)

    @property
    def name(self) -> "str | None":
        """What a reader calls it."""
        return self._field("name")

    @name.setter
    def name(self, value: "str | None") -> None:
        self._set("name", value, "rename a track")

    @property
    def comment(self) -> "str | None":
        """**What is written about it**: free text, of as many lines as it
        takes, saved with the multitrack and read by nothing that sounds.
        ``None``, or an empty text, is nothing."""
        return self._field("comment")

    @comment.setter
    def comment(self, value: "str | None") -> None:
        intent = {"intent": "setcomment", "track": self._id}
        if value:
            intent["comment"] = str(value)
        self._multitrack._edit(intent, "comment on a track")

    @property
    def muted(self) -> bool:
        """Silenced."""
        return bool(self._field("muted"))

    @muted.setter
    def muted(self, value: bool) -> None:
        self._parameter("mute", bool(value), "mute a track")

    @property
    def soloed(self) -> bool:
        """Marked as soloed. Whether a solo anywhere silences everything else is
        the mixer's rule and not the document's."""
        return bool(self._field("soloed"))

    @soloed.setter
    def soloed(self, value: bool) -> None:
        self._set("soloed", bool(value), "solo a track")

    @property
    def level(self) -> float:
        """Where its fader is, as a linear gain."""
        return float(self._field("level"))

    @level.setter
    def level(self, value: float) -> None:
        self._parameter("gain", value, "set a track's level")

    @property
    def feed(self) -> "int | None":
        """**The bus it is fed by**, by id, for a bus track or a return; ``None``
        for a track that plays its regions."""
        feed = self._field("feed")
        return int(feed["bus"]) if isinstance(feed, dict) and "bus" in feed else None

    @feed.setter
    def feed(self, bus: "int | None") -> None:
        self._set("feed", None if bus is None else {"bus": int(bus)}, "set a track's feed")

    @property
    def output(self) -> "int | str | None":
        """**Where its output goes**: a bus, by id; ``None``, its parent (the
        group that sums it, or the master); ``"master"``, the master past the
        group; or ``"none"``, nowhere, the track heard by its sends alone."""
        return self._field("output")

    @output.setter
    def output(self, to: "int | str | None") -> None:
        self._set("output", to if to is None or isinstance(to, str) else int(to),
                  "set a track's output")

    @property
    def sends(self) -> "list[Send]":
        """**Its sends**, each its signal at one tap carried to a bus. Setting
        the list is one edit."""
        return [Send.read(s) for s in self._field("sends") or []]

    @sends.setter
    def sends(self, sends) -> None:
        self._set("sends", _sends(sends) or None, "set a track's sends")

    @property
    def children(self) -> "list[Track]":
        """**The tracks it contains**, a folder's: for display, selection and
        edits. Containment carries no signal."""
        return [self._multitrack._view(Track, int(i)) for i in self._field("children") or []]

    @children.setter
    def children(self, tracks) -> None:
        ids = [int(t._id) for t in tracks]
        self._set("children", ids or None, "set a folder's tracks")

    @property
    def folder(self) -> bool:
        """**A folder**, whether it holds tracks yet or not: what keeps a
        folder made empty, or emptied, one. A track that holds tracks is a
        folder whatever this says."""
        return bool(self._field("folder")) or bool(self._field("children"))

    @folder.setter
    def folder(self, value: bool) -> None:
        self._set("folder", True if value else None, "make a track a folder")

    @property
    def route_children(self) -> bool:
        """**Whether its children go to the bus it is fed by**, those that
        name no output of their own: a folder that sums them."""
        return bool(self._field("route_children"))

    @route_children.setter
    def route_children(self, value: bool) -> None:
        self._set("route_children", True if value else None, "route a folder's tracks")

    @property
    def solo_safe(self) -> bool:
        """**Never silenced by a solo** elsewhere."""
        return bool(self._field("solo_safe"))

    @solo_safe.setter
    def solo_safe(self, value: bool) -> None:
        self._set("solo_safe", True if value else None, "make a track solo safe")

    @property
    def hidden(self) -> bool:
        """**Out of sight**: no row and no strip in a mixer, nor for what it
        holds. It sounds as it did."""
        return bool(self._field("hidden"))

    @hidden.setter
    def hidden(self, value: bool) -> None:
        self._set("hidden", True if value else None,
                  "hide tracks" if value else "show tracks")

    @property
    def meter_tap(self) -> str:
        """**Where its meter reads it**: ``"post_fader"`` (the default),
        ``"pre_fader"`` or ``"pre_effects"``, the taps a send reads at. What
        it sounds like is not changed."""
        return str(self._field("meter_tap") or "post_fader")

    @meter_tap.setter
    def meter_tap(self, tap: str) -> None:
        if tap not in ("pre_effects", "pre_fader", "post_fader"):
            raise ValueError(f"no tap {tap!r}")
        self._set("meter_tap", None if tap == "post_fader" else tap,
                  "set where a track is metered")

    @property
    def frozen(self) -> bool:
        """**Whether it plays a render of itself** in place of its regions
        and its effects (`MultitrackEditor.freeze`), which a render sets."""
        return self._field("frozen") is not None

    @property
    def timebase(self) -> "str | None":
        """**Which axis its regions are fixed on** when the tempo map
        changes, each that states none of its own: ``"time"``, ``"beats"``
        or ``"beats_stretched"``; ``None`` is time."""
        return self._field("timebase")

    @timebase.setter
    def timebase(self, value: "str | None") -> None:
        self._set("timebase", value, "set a track's timebase")

    @property
    def record_inputs(self) -> "list[int]":
        """**The device's input channels it records**, in order, counted from
        zero: as many as what it records is wide. Empty records the first
        ones, as many as the track plays."""
        return [int(i) for i in (self._field("record_inputs") or [])]

    @record_inputs.setter
    def record_inputs(self, value) -> None:
        inputs = [int(i) for i in value]
        self._set("record_inputs", inputs or None, "set a track's record inputs")

    @property
    def midi_input(self) -> "str | None":
        """**The MIDI input it records and is heard from**, by its name
        (`clausters.gui.GuiHost.midi_inputs`), connected or not; ``None`` for
        every one."""
        return self._field("midi_input")

    @midi_input.setter
    def midi_input(self, name: "str | None") -> None:
        self._set("midi_input", str(name) if name else None, "set a track's MIDI input")

    @property
    def midi_output(self) -> "str | None":
        """**The MIDI output its notes go out of**, by its name
        (`clausters.gui.GuiHost.midi_outputs`), connected or not, in place of
        its instrument; ``None`` for the instrument. A note that names an
        instrument of its own keeps it, and a render of the multitrack has
        none of what goes out."""
        return self._field("midi_output")

    @midi_output.setter
    def midi_output(self, name: "str | None") -> None:
        self._set("midi_output", str(name) if name else None, "set a track's MIDI output")

    @property
    def record_safe(self) -> bool:
        """**Never recorded on**: a window refuses to arm it."""
        return bool(self._field("record_safe"))

    @record_safe.setter
    def record_safe(self, value: bool) -> None:
        self._set("record_safe", True if value else None, "make a track record safe")

    @property
    def monitor(self) -> str:
        """**Whether its input is heard**, through its level and pan:
        ``"off"`` (the default), ``"auto"``, while it is armed and does not
        play what it holds, or ``"on"``, always."""
        return str(self._field("monitor") or "off")

    @monitor.setter
    def monitor(self, way: str) -> None:
        if way not in ("off", "auto", "on"):
            raise ValueError(f"no way to monitor {way!r}")
        self._set("monitor", None if way == "off" else way,
                  "set how a track is monitored")

    @property
    def automation_mode(self) -> "str | None":
        """**What its curves do while the transport rolls**: ``"off"``
        (ignored), ``"read"``, or a mode a hand on a control writes in --
        ``"touch"``, ``"latch"``, ``"write"``, ``"trim"``. ``None`` is
        read."""
        return self._field("automation_mode")

    @automation_mode.setter
    def automation_mode(self, value: "str | None") -> None:
        self._set("automation_mode", value, "set a track's automation mode")

    @property
    def instrument(self) -> "str | Effect | None":
        """**What plays its notes**, those that name no instrument of their
        own or the ``"default"``: a def's name, or an `Effect` where it holds more than that. A
        synth's def is made for each note, the effect's ``values`` being the
        controls a note does not say; a hosted plugin (an effect with its
        ``plugin``) is one node of the track's, which every note is given.
        ``None`` is the default instrument."""
        held = self._field("instrument")
        return Effect.read(held) if isinstance(held, dict) else held

    @instrument.setter
    def instrument(self, value: "str | Effect | None") -> None:
        written = {**value.write(), "id": 0} if isinstance(value, Effect) else value
        self._set("instrument", written, "set a track's instrument")

    @property
    def effects(self) -> "list[Effect]":
        """**Its effects**, in the order they process it: inserts on its
        strip, before its fader. Setting the list is one edit, which one undo
        puts back."""
        return _effects_of(self._field("effects"))

    @effects.setter
    def effects(self, effects) -> None:
        self._multitrack._edit({"intent": "seteffects", "owner": {"track": self._id},
                                "effects": _chain(effects)}, "set a track's effects")

    @property
    def pan(self) -> float:
        """Where its image sits, ``-1`` (left) to ``1`` (right): a pan over a
        mono track and a balance over a stereo one. Centred unless it says
        otherwise."""
        return float(self._field("pan"))

    @pan.setter
    def pan(self, value: float) -> None:
        self._parameter("pan", value, "set a track's pan")

    @property
    def width(self) -> float:
        """How wide its stereo image is: ``1`` as recorded, ``0`` mono, ``2``
        as wide as the strip makes it."""
        return float(self._field("width"))

    @width.setter
    def width(self, value: float) -> None:
        self._parameter("width", value, "set a track's width")

    @property
    def color(self) -> "str | None":
        """The color it is drawn in, as a CSS color string: its header, and
        the boxes on it that state none. ``None`` is the theme's."""
        return self._field("color")

    @color.setter
    def color(self, value: "str | None") -> None:
        self._set("color", None if value is None else str(value), "color a track")

    @property
    def channels(self) -> int:
        """How wide it is, in channels -- two unless it says otherwise."""
        return int(self._field("channels"))

    @channels.setter
    def channels(self, value: int) -> None:
        self._set("channels", int(value), "set a track's width")

    @property
    def config(self) -> "dict | None":
        """What the client says the track is, carried and never read."""
        return self._field("config")

    @config.setter
    def config(self, value: "dict | None") -> None:
        self._set("config", value, "configure a track")

    @property
    def extra(self) -> dict:
        """Fields a newer writer wrote, carried as they are."""
        return _unknown_fields(self._found(whole=True), *_TRACK_FIELDS)

    @property
    def take_lanes(self) -> TakeLanes:
        """Its take lanes, as a live collection."""
        return TakeLanes(self)

    @property
    def active(self) -> int:
        """Which take lane plays, as an index into `take_lanes`. Setting it is
        comping's one verb."""
        return int(self._field("active"))

    @active.setter
    def active(self, index: int) -> None:
        self.active_take_lane = self.take_lanes[int(index)]

    @property
    def active_take_lane(self) -> "TakeLane | None":
        """The take lane that plays, or ``None`` when `active` names one that
        is not there."""
        ids = self.take_lanes._ids()
        at = self.active
        return self._multitrack._view(TakeLane, ids[at]) if 0 <= at < len(ids) else None

    @active_take_lane.setter
    def active_take_lane(self, lane: TakeLane) -> None:
        self._multitrack._edit({"intent": "setactivetakelane", "track": self._id,
                                "take_lane": lane._id}, "choose a take")

    @property
    def automation(self) -> "Curves":
        """**The curves over the track**, as a live collection: drawn in rows
        beside it, their points in the multitrack's seconds."""
        return Curves(self._multitrack, ("track", self._id))

    @property
    def end(self) -> float:
        """Where its last region ends, across **every** take lane -- what it
        spans rather than what it plays, since an alternate take is still part
        of the multitrack."""
        return max((float(r["position"]) + float(r["length"])
                    for lane in self._found(whole=True)["take_lanes"]
                    for r in lane["regions"]), default=0.0)

    def remove(self) -> None:
        """Take it out of the multitrack, with everything on it. This object is
        left detached."""
        tracks = self._multitrack._tracks_written()
        self._multitrack._edit({"intent": "settracks", "tracks": [
            t for t in tracks if int(t["id"]) != self._id]}, "remove a track")

    def write(self) -> dict:
        """The track as the crate writes it."""
        return dict(self._found())

    def __repr__(self) -> str:
        if not self.held:
            return "<Track, detached>"
        track = self._found()
        name = f" {track['name']!r}" if track.get("name") else ""
        return f"<Track{name}, {len(track.get('take_lanes', []))} take lanes>"


_TRACK_FIELDS = ("id", "name", "comment", "take_lanes", "active", "automation", "muted",
                 "soloed", "level", "pan", "width", "color", "channels", "config",
                 "effects", "feed", "output", "sends", "children", "folder", "route_children",
                 "solo_safe", "hidden", "instrument", "frozen", "timebase", "record_inputs",
                 "midi_input", "midi_output", "record_safe", "monitor", "automation_mode")


class Tracks:
    """**The multitrack's tracks, as a live collection** in the order shown:
    iterate it, index it, and ``add`` one."""

    __slots__ = ("_multitrack",)

    def __init__(self, multitrack: "Multitrack"):
        self._multitrack = multitrack

    def _ids(self) -> list:
        return self._multitrack._ids("tracks") or []

    def __len__(self) -> int:
        return len(self._ids())

    def __iter__(self):
        return iter([self._multitrack._view(Track, i) for i in self._ids()])

    @overload
    def __getitem__(self, i: int) -> Track: ...

    @overload
    def __getitem__(self, i: slice) -> "list[Track]": ...

    def __getitem__(self, i):
        ids = self._ids()
        if isinstance(i, slice):
            return [self._multitrack._view(Track, n) for n in ids[i]]
        return self._multitrack._view(Track, ids[i])

    def add(self, name: "str | None" = None, *, muted: bool = False,
            soloed: bool = False, level: float = 1.0, channels: int = 2,
            config: "dict | None" = None) -> Track:
        """**Add a track** under the others, with one empty take lane, and
        answer it."""
        track_id, lane_id = self._multitrack._mint(2)
        written: dict = {"id": track_id, "take_lanes": [{"id": lane_id}]}
        if name is not None:
            written["name"] = str(name)
        if muted:
            written["muted"] = True
        if soloed:
            written["soloed"] = True
        if level != 1.0:
            written["level"] = float(level)
        if channels != 2:
            written["channels"] = int(channels)
        if config is not None:
            written["config"] = config
        self._multitrack._edit({"intent": "settracks", "tracks": [
            *self._multitrack._tracks_written(), written]}, "add a track")
        return self._multitrack._view(Track, track_id)

    def __repr__(self) -> str:
        return f"<{len(self)} tracks>"


class Marker(_Held):
    """**A named point on the timeline**, at a second -- a view of a marker the
    multitrack holds, made by ``mt.markers.add``."""

    __slots__ = ()
    _verb = "marker"
    _noun = "marker"

    @property
    def at(self) -> float:
        """Where it is, in seconds."""
        return float(self._found()["at"])

    @at.setter
    def at(self, value: float) -> None:
        self._set(float(value), self.name, self.color)

    @property
    def name(self) -> "str | None":
        """What it is called."""
        return self._found().get("name")

    @name.setter
    def name(self, value: "str | None") -> None:
        self._set(self.at, value, self.color)

    @property
    def color(self) -> "str | None":
        """Its colour, as ``"#rrggbb"``; ``None`` for the one its place on
        the ruler gives it."""
        return self._found().get("color")

    @color.setter
    def color(self, value: "str | None") -> None:
        self._set(self.at, self.name, value)

    def _set(self, at: float, name, color) -> None:
        intent = {"intent": "setmarker", "marker": self._id, "at": float(at)}
        if name is not None:
            intent["name"] = str(name)
        if color is not None:
            intent["color"] = str(color)
        self._multitrack._edit(intent, "set a marker")

    def remove(self) -> None:
        """Take it off the timeline. This object is left detached."""
        self._found()
        self._multitrack._edit({"intent": "removemarker", "marker": self._id},
                               "remove a marker")

    def write(self) -> dict:
        """The marker as the crate writes it."""
        return dict(self._found())

    def __repr__(self) -> str:
        if not self.held:
            return "<Marker, detached>"
        found = self._found()
        name = f" {found['name']!r}" if found.get("name") else ""
        return f"<Marker{name} at {float(found['at']):g} s>"


class Markers:
    """**The multitrack's markers, as a live collection** in position order:
    iterate it, index it, and ``add`` one. Several may share an instant: unlike
    a tempo, two names for one moment is a thing people do."""

    __slots__ = ("_multitrack",)

    def __init__(self, multitrack: "Multitrack"):
        self._multitrack = multitrack

    def _ids(self) -> list:
        return self._multitrack._ids("markers") or []

    def __len__(self) -> int:
        return len(self._ids())

    def __iter__(self):
        return iter([self._multitrack._view(Marker, i) for i in self._ids()])

    @overload
    def __getitem__(self, i: int) -> Marker: ...

    @overload
    def __getitem__(self, i: slice) -> "list[Marker]": ...

    def __getitem__(self, i):
        ids = self._ids()
        if isinstance(i, slice):
            return [self._multitrack._view(Marker, n) for n in ids[i]]
        return self._multitrack._view(Marker, ids[i])

    def add(self, at: float, name: "str | None" = None,
            color: "str | None" = None) -> Marker:
        """**Place a marker** at ``at`` seconds, named ``name`` and coloured
        ``color`` (``"#rrggbb"``) when given, and answer it."""
        (id,) = self._multitrack._mint(1)
        intent = {"intent": "setmarker", "marker": id, "at": float(at)}
        if name is not None:
            intent["name"] = str(name)
        if color is not None:
            intent["color"] = str(color)
        self._multitrack._edit(intent, "add a marker")
        return self._multitrack._view(Marker, id)

    def __repr__(self) -> str:
        return f"<{len(self)} markers>"


class Curves:
    """**Curves a track or a region holds, as a live collection** of
    `Automation` views: iterate it, index it, and ``add`` one."""

    __slots__ = ("_multitrack", "_scope")

    def __init__(self, multitrack: "Multitrack", scope: tuple):
        self._multitrack = multitrack
        self._scope = scope

    def _ids(self) -> list:
        kind, id = self._scope
        ids = self._multitrack._ids("automation", **{kind: id})
        if ids is None:
            raise ValueError(f"the multitrack no longer holds this {kind}")
        return ids

    def __len__(self) -> int:
        return len(self._ids())

    def __iter__(self):
        return iter([self._multitrack._curve_view(self._scope, i) for i in self._ids()])

    def __getitem__(self, i):
        ids = self._ids()
        if isinstance(i, slice):
            return [self._multitrack._curve_view(self._scope, n) for n in ids[i]]
        return self._multitrack._curve_view(self._scope, ids[i])

    def find(self, port: str) -> "Automation | None":
        """**The curve over ``port``** of its holder's strip (``"pan"``), or
        ``None`` when it has none: a curve is named by its owner and port."""
        for curve in self:
            target = curve.target
            if isinstance(target, dict) and target.get("port") == port \
                    and not target.get("owner"):
                return curve
        return None

    def add(self, target, points=(), name: "str | None" = None, *,
            visible: bool = False, enabled: bool = True) -> "Automation":
        """**Add a curve** and answer it, held: ``target`` says what it moves,
        in the client's terms (``{"port": "gain"}``), ``points`` are ``(second,
        value)`` pairs or the document's points, ``name`` labels it. Or
        ``target`` is a free `Automation`, which is added as it is and becomes
        the view.

        **A port's name alone** (``"pan"``) is a curve over that port of the
        holder's strip: with ``points`` it is those, and with none it is the
        curve a hand's menu makes, shown and with no points yet: it drives
        nothing, its lane draws the value the port stands at as a resting
        line, and the first point put on it starts the automation -- or,
        where the holder has one over that port already, that one, shown."""
        if isinstance(target, str) and not points:
            kind, id = self._scope
            asked = self._multitrack._mt.call("curve", owner=int(id), port=target)
            if asked.get("intent") is not None:
                self._multitrack._edit(asked["intent"], "add a curve")
            found = self.find(target)
            if found is None:
                raise ValueError(f"the strip has no port {target!r}")
            return found
        if isinstance(target, str):
            target = {"port": target}
        if isinstance(target, Automation):
            curve = target
            if curve._holder is not None:
                raise ValueError("this curve is held already: add a copy of it "
                                 "(Automation.read(curve.write()))")
            written = curve.write()
        else:
            curve = None
            written = {"target": target, "points": _points(points)}
            if name is not None:
                written["name"] = str(name)
            if visible:
                written["visible"] = True
            if not enabled:
                written["enabled"] = False
        (id,) = self._multitrack._mint(1)
        written["id"] = id
        self._multitrack._add_curve(self._scope, written)
        if curve is None:
            return self._multitrack._curve_view(self._scope, id)
        curve._bind(self._multitrack, self._scope, id)
        self._multitrack._objects[("curve", id)] = curve
        return curve

    def __repr__(self) -> str:
        return f"<{len(self)} curves>"


_RIPPLES = ("off", "track", "all")
_OVERLAPS = ("layer", "replace", "crossfade")
_MODES = ("merge", "overwrite", "insert")


def _policies(ripple: str = "off", follows: bool = False, overlap: "str | None" = None,
              mode: str = "merge") -> dict:
    """The policies a verb of the multitrack is told, as its door reads them."""
    if ripple not in _RIPPLES:
        raise ValueError(f"ripple is one of {', '.join(_RIPPLES)}, not {ripple!r}")
    if overlap is not None and overlap not in _OVERLAPS:
        raise ValueError(f"overlap is one of {', '.join(_OVERLAPS)}, not {overlap!r}")
    if mode not in _MODES:
        raise ValueError(f"mode is one of {', '.join(_MODES)}, not {mode!r}")
    out = {"ripple": ripple, "follows": bool(follows), "paste": mode}
    if overlap is not None:
        out["overlap"] = overlap
    return out


class Area:
    """**An area of a multitrack**: spans of time on its lanes (a track's
    content, the take lane that plays, or one of its curves), which the
    multitrack's area verbs act on (`Multitrack.delete`, `Multitrack.insert`,
    `Multitrack.crop`, `Multitrack.copy`).

    ``Area(start, end)`` is a **time range** over every lane of every track,
    its curves included, and ``tracks=`` names the tracks it covers;
    `Area.of` is the area some regions make, each its span on its track's
    content; `Area.lanes` names the lanes one by one. Times are seconds.
    """

    def __init__(self, start: float, end: float, *, tracks=None):
        self._named: dict = {"span": [float(start), float(end)],
                             "tracks": [int(t._id) for t in (tracks or [])]}

    @classmethod
    def of(cls, regions) -> "Area":
        """The area `regions` make: each one's span on its track's
        content."""
        area = cls.__new__(cls)
        area._named = {"regions": [int(r._id) for r in regions]}
        return area

    @classmethod
    def lanes(cls, start: float, end: float, lanes) -> "Area":
        """``[start, end]`` on each of `lanes`: a `Track` for its content, a
        track's `Automation` for that curve alone."""
        area = cls.__new__(cls)
        area._named = {"rects": [{**lane._lane(), "start": float(start), "end": float(end)}
                                 for lane in lanes]}
        return area

    def __repr__(self) -> str:
        return f"Area({self._named!r})"


class Multitrack:
    """**The tracks, and the timeline they are placed on** -- a handle over the
    multitrack the shared crate holds, which is the window's while the
    multitrack application has it open (`clausters.gui.edit`).

    What is here rather than on a track is what the **multitrack** has one of: the
    tempo map, the meter map, the markers, the loop. A track has none of them
    and never disagrees with another track about them, which is the whole
    argument for where they live.

    **What a script reads and writes is objects**: `tracks`, a track's
    `Track.take_lanes`, a take lane's `TakeLane.regions`, the curves of a track
    or a region and the `markers` are live collections whose ``add`` answers the
    object it made, and every object is a view of what the multitrack holds --
    so a change is made through the object it changes (``region.position =
    2.0``, ``track.muted = True``, ``region.remove()``), and no call takes or
    answers an id. A tempo entry, a meter entry, a span, a fade and a region's
    content have no identity of their own: they are read as values and written
    whole through what holds them.

    Args:
        channels: how wide the multitrack is -- the master's own width.
    """

    def __init__(self, *, channels: int = 2):
        data = {} if int(channels) == 2 else {"channels": int(channels)}
        self._mt: Any = _native.MultitrackHandle(data)

    @classmethod
    def read(cls, written: dict) -> "Multitrack":
        """A multitrack from the crate's JSON -- what `write` and a multitrack
        file hold."""
        multitrack = cls.__new__(cls)
        multitrack._mt = _native.MultitrackHandle(dict(written or {}))
        return multitrack

    def write(self) -> dict:
        """The multitrack as the crate's JSON. Nothing said is nothing
        written."""
        return self._mt.call("state")

    def _whole(self) -> dict:
        """The multitrack whole, for reading a field: every field whose
        default is a value written out."""
        return self._mt.call("state", whole=True)

    @property
    def master(self) -> Master:
        """**The master**: what every track sums into, and its effects."""
        return Master(self)

    @property
    def buses(self) -> "list[Bus]":
        """**The session's buses**: what outputs and sends write and a bus
        track reads. Setting the list is one edit."""
        return [Bus.read(b) for b in self._mt.call("state").get("buses", [])]

    @buses.setter
    def buses(self, buses) -> None:
        self._edit({"intent": "setbuses", "buses": [b.write() for b in buses]},
                   "set the buses")

    @property
    def links(self) -> "list[LinkSet]":
        """**The link sets**: edit links, mix links and VCAs. Setting the
        list is one edit."""
        return [LinkSet.read(s) for s in self._mt.call("state").get("links", [])]

    @links.setter
    def links(self, links) -> None:
        self._edit({"intent": "setlinks", "links": [s.write() for s in links]},
                   "set the link sets")

    @property
    def sections(self) -> "list[Section]":
        """**The sections**: named spans of the timeline, in position order.
        Setting the list is one edit, which keeps the chain."""
        return [Section.read(s) for s in self._mt.call("state").get("sections", [])]

    @sections.setter
    def sections(self, sections) -> None:
        self._edit({"intent": "setsections", "sections": [s.write() for s in sections],
                    "chain": [int(c) for c in self.chain]}, "set the sections")

    @property
    def chain(self) -> "list[int]":
        """**The chain**: section ids, in the order they play, a section as
        many times as it is listed (`MultitrackEditor.flatten_chain` makes it
        the timeline). Setting it is one edit."""
        return [int(c) for c in self._mt.call("state").get("chain", [])]

    @chain.setter
    def chain(self, chain) -> None:
        self._edit({"intent": "setsections",
                    "sections": [s.write() for s in self.sections],
                    "chain": [int(getattr(c, "id", c)) for c in chain]}, "set the chain")

    def add_section(self, start: float, end: float, name: "str | None" = None) -> Section:
        """**A new section** from ``start`` to ``end`` seconds, named
        ``name``. One edit. Answers it, with the id it took."""
        (id,) = self._mint(1)
        section = Section(id=id, start=float(start), end=float(end), name=name)
        self.sections = [*self.sections, section]
        return section

    @property
    def snapshots(self) -> "list[Snapshot]":
        """**The mix snapshots**, in the order they were taken. Setting the
        list is one edit; taking and recalling one are the editor's
        (`MultitrackEditor.take_snapshot`, `recall_snapshot`)."""
        return [Snapshot.read(s) for s in self._mt.call("state").get("snapshots", [])]

    @snapshots.setter
    def snapshots(self, snapshots) -> None:
        self._edit({"intent": "setsnapshots", "snapshots": [s.write() for s in snapshots]},
                   "set the snapshots")

    def add_link(self, tracks, *, edit: bool = True,
                 mix=("gain", "pan", "mute", "solo", "sends", "inserts"),
                 relative: bool = True, vca=None, name: "str | None" = None,
                 height: bool = True, lanes: bool = True) -> LinkSet:
        """**A new link set over** ``tracks``, at the end of the
        multitrack's: an edit link and a mix link sharing every attribute
        by default, or a VCA's set with ``vca`` (the VCA's track). One edit.
        Answers it, with the id it took."""
        (id,) = self._mint(1)
        link = LinkSet(id=id, members=[int(t._id) for t in tracks], edit=bool(edit),
                       mix=list(mix), relative=bool(relative),
                       vca=None if vca is None else int(vca._id), name=name,
                       height=bool(height), lanes=bool(lanes))
        self.links = [*self.links, link]
        return link

    def add_bus(self, channels: int = 2, name: "str | None" = None) -> Bus:
        """**A new bus**, ``channels`` wide, at the end of the session's: one
        edit. Answers it, with the id it took."""
        (id,) = self._mint(1)
        bus = Bus(id=id, channels=int(channels), name=name)
        self.buses = [*self.buses, bus]
        return bus

    # ---- the identity map, and the door ----

    @property
    def _objects(self) -> "weakref.WeakValueDictionary":
        """``(kind, id) ->`` the one object that stands for that structure,
        while anything holds it."""
        objects = self.__dict__.get("_identity")
        if objects is None:
            objects = self.__dict__["_identity"] = weakref.WeakValueDictionary()
        return objects

    def _view(self, cls, id: int):
        """The object of the structure ``id`` is, of class ``cls`` -- the same
        one every time."""
        key = (cls.__name__, int(id))
        found = self._objects.get(key)
        if found is None:
            found = cls._of(self, int(id))
            self._objects[key] = found
        return found

    def _curve_view(self, scope: tuple, id: int) -> "Automation":
        """The object of curve ``id``, held by ``scope`` -- the same one every
        time."""
        found = self._objects.get(("curve", int(id)))
        if found is None:
            found = Automation._held_by(self, scope, int(id))
            self._objects[("curve", int(id))] = found
        return found

    def _ids(self, of: str, **where) -> "list | None":
        ids = self._mt.call("ids", of=of, **where).get("ids")
        return None if ids is None else [int(i) for i in ids]

    def _mint(self, count: int) -> list:
        """``count`` ids nothing in the multitrack names."""
        return [int(i) for i in self._mt.call("mint", count=int(count))["ids"]]

    def _apply(self, intent: dict, *, inverse: bool = True) -> dict:
        """Apply one edit in the multitrack's vocabulary and answer
        ``{"applied", "current"?, "reason"?, "version"}``. The door the objects write
        through."""
        return self._mt.call("apply", intent=intent, inverse=bool(inverse))

    def _edit(self, intent: dict, label: str) -> dict:
        """**One change a script makes through an object**: applied, and
        answered as `_apply` answers; `ValueError` with the multitrack's reason
        when it refuses. ``label`` is what an undo would call it.

        A multitrack the multitrack application has open is the window's:
        the change is an edit of the window's, recorded in its history. One
        with a history of this script's -- one a script asked for `history`
        -- takes the change as a turn of it: recorded, and every view over it
        redrawn. One with none just changes."""
        from ._history import ATTR

        window = self._window()
        context = getattr(self, ATTR, None)
        if window is not None:
            answer = window._edit(intent, label)
        elif context is None:
            answer = self._apply(intent, inverse=False)
        else:
            answer = context.script_edit(self, intent, label)
        if not answer.get("applied") and answer.get("reason"):
            raise ValueError(answer["reason"])
        return answer

    def _set_parameter(self, name: str, value, label: str) -> None:
        """One parameter set to ``value``, by its name in the document
        (``"track/10/gain"``, ``"region/7/pan"``, ``"master/gain"``): what
        each holds and nothing else of its owner, as a hand on its control
        sets it."""
        self._edit({"intent": "setparameters", "values": {name: float(value)}}, label)

    def _window(self):
        """The multitrack editor whose window has this multitrack open, or
        ``None``."""
        editor = getattr(self._mt, "_editor", None)
        if editor is None:
            return None
        if editor.closed:
            editor._settle()
            return None
        return editor

    # ---- what a history asks of it ----

    def _script_key(self) -> tuple:
        """The key and the domain it joins a history under -- a multitrack
        editor's, so the two are one structure."""
        return f"multitrack:{id(self)}", _native.MULTITRACK

    # ---- the area's verbs ----

    def delete(self, area: Area, *, ripple: str = "off", follows: bool = False) -> None:
        """**Delete what is in `area`**, one entry of the history. A region
        across an edge is cut there, its piece outside keeping its id and
        reading on from where it was cut; a curve keeps every value outside
        the area. ``ripple`` says what closes up: ``"off"`` leaves the gap,
        ``"track"`` closes each lane's own (and, with ``follows``, the curves
        of a track whose content is in the area with it), ``"all"`` closes the
        area's whole span on every lane of every track and moves the markers
        after it."""
        self._area_verb("delete", area, _policies(ripple, follows), "delete the area")

    def insert(self, area: Area, *, ripple: str = "off", follows: bool = False) -> None:
        """**Insert time over `area`**: on each of its lanes, as much time as
        it is long opens at its start, a region across that instant cut there
        and what is after it moved on; with ``follows`` the curves of a track
        whose content is in it open too, and with ``ripple="all"`` every lane
        and the markers."""
        self._area_verb("insert", area, _policies(ripple, follows), "insert time")

    def crop(self, area: Area) -> None:
        """**Crop to `area`**: on each of its lanes what is outside goes, a
        region across an edge cut there; nothing moves."""
        self._area_verb("crop", area, _policies(), "crop")

    def copy(self, what, *, follows: bool = False) -> dict:
        """**A copy of `what`**, as a clipboard holds it: an `Area` (its
        regions cut at its edges and its curves' spans, each named by its
        port) or regions, each whole, with (``follows``) the spans of their
        tracks' curves under them. What `paste` takes."""
        named = getattr(what, "_named", None)
        if named is None:
            named = {"regions": [int(r._id) for r in what]}
        answer = self._mt.call("copy", area=named, follows=bool(follows))
        if "error" in answer:
            raise ValueError(answer["error"])
        return answer["copied"]

    def paste(self, copied: dict, at: float, *, track: "Track | None" = None,
              mode: str = "merge", ripple: str = "off",
              overlap: "str | None" = None) -> list:
        """**Paste `copied`** (`copy`'s) with its start at ``at`` seconds and
        its topmost row on ``track`` (the one it came from, with none), one
        entry of the history. Each region is pasted whole with a new id, and
        each curve row is written over its span on the curve of the same
        port of its track. ``mode`` says what happens to what is under it:
        ``"merge"`` goes over it, ``"overwrite"`` clears the span first,
        ``"insert"`` opens time for it (on every lane, with ``ripple="all"``);
        ``overlap`` says what a region placed over another does to it
        (``"layer"``, ``"replace"``, ``"crossfade"``; the multitrack's own
        default, `crossfade`, with none). Answers the curve rows that found
        no curve of their port where they landed, in words: a row is never
        written onto another port."""
        onto = None
        if track is not None:
            onto = [t._id for t in self.tracks].index(track._id)
        answer = self._mt.call("paste", copied=copied, at=float(at), onto=onto,
                               policies=_policies(ripple, False, overlap, mode))
        if "error" in answer:
            raise ValueError(answer["error"])
        self._edits(answer["intents"], "paste")
        return list(answer.get("dropped", []))

    # ---- what regions are to each other ----

    def _relate(self, op: str, regions, label: str) -> None:
        ids = [int(r._id) for r in regions]
        answer = self._mt.call("relate", op=op, regions=ids)
        if "error" in answer:
            raise ValueError(answer["error"])
        self._edits(answer["intents"], label)

    def group(self, regions) -> None:
        """**Make ``regions`` one group**, acted on whole: a move, a copy, a
        delete or a selection of one member is of all of them. A member of
        another group leaves it. One edit."""
        self._relate("group", regions, "group")

    def ungroup(self, regions) -> None:
        """**Undo the groups ``regions`` belong to**: their members are
        regions of their own again. One edit."""
        self._relate("ungroup", regions, "ungroup")

    def link(self, regions) -> None:
        """**Link ``regions`` as copies of one another**: an edit to the
        content of one (reversed, its channels, its polarity, slipped, its
        source replaced) reaches the others. Copies are independent until
        linked. One edit."""
        self._relate("link", regions, "link the copies")

    def unique(self, regions) -> None:
        """**Make ``regions`` independent of the copies they were linked
        to.** One edit."""
        self._relate("unique", regions, "make unique")

    def _area_verb(self, op: str, area: Area, policies: dict, label: str) -> None:
        answer = self._mt.call("area", op=op, area=area._named, policies=policies)
        if "error" in answer:
            raise ValueError(answer["error"])
        self._edits(answer["intents"], label)

    def _edits(self, intents: list, label: str) -> None:
        """**Several changes a verb makes, as one**: one entry of the history
        the multitrack has, or of its window's."""
        if not intents:
            return
        from ._history import ATTR

        window = self._window()
        context = getattr(self, ATTR, None)
        if window is not None:
            block = window._block(label)
        elif context is not None:
            block = context.block(self, label)
        else:
            for intent in intents:
                self._edit(intent, label)
            return
        with block:
            for intent in intents:
                self._edit(intent, label)

    @property
    def history(self):
        """**The multitrack's history** (`clausters.document.UndoHistory`): the
        undo order its editors share, made on first ask. From then on every
        change made through the multitrack's objects is an entry of it, and a
        turn the windows over it see; ``with mt.history("tidy"):`` makes
        everything inside it one entry. While the multitrack application has
        it open it is the window's history, which its Ctrl+Z walks."""
        from ._history import UndoHistory

        window = self._window()
        if window is not None:
            return window._history
        return UndoHistory(self)

    def _tracks_written(self) -> list:
        return list(self.write().get("tracks", []))

    def _rewrite_track(self, id: int, change, label: str) -> None:
        """Rewrite one track with ``change`` -- a function over its written
        form -- as the tracks stated whole, which keeps every identity."""
        tracks = self._tracks_written()
        for track in tracks:
            if int(track["id"]) == int(id):
                change(track)
        self._edit({"intent": "settracks", "tracks": tracks}, label)

    # ---- the curve holder ----

    def _curve(self, scope: tuple, id: int) -> "dict | None":
        """Curve ``id`` as written, while ``scope`` holds it."""
        found = self._mt.call("automation", id=int(id))
        if found is None or found.get(scope[0]) != scope[1]:
            return None
        return found["automation"]

    def _curves(self, scope: tuple) -> list:
        kind, id = scope
        if kind == "track":
            return list(self._mt.call("track", id=int(id)).get("automation", []))
        return list(self._mt.call("region", id=int(id))["region"].get("automation", []))

    def _with_curves(self, scope: tuple, change, label: str) -> None:
        """Rewrite the curves ``scope`` holds with ``change``, through the edit
        that states their holder: the tracks for a track's, the take lane for a
        region's."""
        kind, id = scope
        if kind == "track":
            self._rewrite_track(id, lambda t: t.update(
                automation=change(list(t.get("automation", [])))), label)
            return
        found = self._mt.call("region", id=int(id))
        lane = found["takeLane"]
        regions = self._mt.call("takeLane", id=int(lane))["takeLane"].get("regions", [])
        for region in regions:
            if int(region["id"]) == int(id):
                region["automation"] = change(list(region.get("automation", [])))
        self._edit({"intent": "settakelane", "take_lane": int(lane),
                    "regions": regions}, label)

    def _add_curve(self, scope: tuple, written: dict) -> None:
        self._with_curves(scope, lambda curves: [*curves, written], "add a curve")

    def _write_curve(self, scope: tuple, written: dict, label: str) -> int:
        """Write a curve whole and answer its id. Its points alone are the
        multitrack's own curve verb, the one a curve drawn in a row is, and
        whether it is shown alone is the one a menu's check is."""
        current = self._curve(scope, written["id"])

        def without(curve: dict, key: str) -> dict:
            return {k: v for k, v in curve.items() if k != key}

        if current is not None and without(current, "visible") == without(written, "visible"):
            self._edit({"intent": "showautomation", "automation": int(written["id"]),
                        "visible": bool(written.get("visible", False))}, label)
            return int(written["id"])
        if current is not None and without(current, "points") == without(written, "points"):
            self._edit({"intent": "setautomation", "automation": int(written["id"]),
                        "points": list(written.get("points", []))}, label)
            return int(written["id"])
        self._with_curves(scope, lambda curves: [
            written if int(c["id"]) == int(written["id"]) else c for c in curves], label)
        return int(written["id"])

    def _remove_curve(self, scope: tuple, id: int) -> None:
        self._with_curves(scope, lambda curves: [
            c for c in curves if int(c["id"]) != int(id)], "remove a curve")

    # ---- reading ----

    @property
    def version(self) -> int:
        """What this multitrack is *at*, and the whole of what a stale edit is
        stale against."""
        return int(self._whole()["version"])

    @property
    def channels(self) -> int:
        """How wide the multitrack is, in channels -- the master's own width,
        and what a track's output is mixed into. Set like any edit, one to
        eight: a render writes that many, and a playback is made again over
        it."""
        return int(self._whole()["channels"])

    @channels.setter
    def channels(self, value: int) -> None:
        self._edit({"intent": "setchannels", "channels": int(value)},
                   "set the master's width")

    @property
    def extra(self) -> dict:
        """Fields a newer writer wrote, carried as they are."""
        return _unknown_fields(self.write(), "version", "tracks", "channels", "tempo", "meter",
                     "markers", "loop_span", "punch", "master", "buses", "links")

    @property
    def tracks(self) -> Tracks:
        """The tracks, as a live collection in the order shown."""
        return Tracks(self)

    @property
    def markers(self) -> Markers:
        """The named points, as a live collection in position order."""
        return Markers(self)

    @property
    def end(self) -> float:
        """Where the last region ends, across every track and every take lane --
        how long the multitrack is."""
        return max((float(r["position"]) + float(r["length"])
                    for track in self._whole()["tracks"]
                    for lane in track["take_lanes"]
                    for r in lane["regions"]), default=0.0)

    def regions(self):
        """Every region, in track then take lane then position order -- **every**
        take lane, not only the ones that play, because an alternate take still
        names the source it plays."""
        for track in self.write().get("tracks", []):
            for lane in track.get("take_lanes", []):
                for region in lane.get("regions", []):
                    yield self._view(Region, int(region["id"]))

    # ---- the timeline's own: the two maps and the two spans ----

    @property
    def tempo(self) -> list:
        """The tempo map's entries, in position order, as values. Change it with
        `set_tempo`."""
        return [Tempo.read(t) for t in self._whole()["tempo"]]

    @property
    def meter(self) -> list:
        """The meter map's entries, in position order, as values. Change it with
        `set_meter`."""
        return [Meter.read(m) for m in self._whole()["meter"]]

    def tempo_map(self):
        """The tempo map this multitrack holds, as a `clausters.base.TempoMap`:
        where its beats and bars fall over its seconds, with the reader's
        default of one beat a second where it states no tempo.

        It places nothing -- every position here is already seconds -- and is
        what a ruler draws from and what a script asks to put something on a
        bar. Built afresh on each call, so an edited tempo is the one read.
        """
        from .._native import TempoMap, editing_default_tempo

        return TempoMap.from_changes(
            [{"beats": t.at, "tempo": t.tempo, "ramp": bool(t.ramp)}
             for t in self.tempo],
            editing_default_tempo())

    def tempo_at(self, at: float) -> "Tempo | None":
        """The tempo entry in force at beat `at`, or ``None`` when the map says
        nothing.

        The **entry**, not a converted position; `tempo_map` is the map.
        """
        return next((t for t in reversed(self.tempo) if t.at <= at), None)

    def meter_at(self, at: float) -> "Meter | None":
        """The meter entry in force at `at`, or ``None``."""
        return next((m for m in reversed(self.meter) if m.at <= at), None)

    def set_tempo(self, tempo: Tempo) -> None:
        """Adds a tempo entry, in position order, replacing any already at that
        beat -- two tempos at one position is a state the map should not hold.
        The regions fixed on beats move with it, and those it brings one over
        another are crossfaded."""
        entries = [t for t in self.tempo if t.at != tempo.at] + [tempo]
        entries.sort(key=lambda t: t.at)
        # the regions fixed on beats move with it, in the same edit
        answer = self._mt.call("retempo", tempo=[t.write() for t in entries])
        self._edits(answer["intents"], "set the tempo")

    def set_meter(self, meter: Meter) -> None:
        """Adds a meter entry, on the same rule."""
        entries = [m for m in self.meter if m.at != meter.at] + [meter]
        entries.sort(key=lambda m: m.at)
        self._edit({"intent": "setmetermap", "meter": [m.write() for m in entries]},
                   "set the meter")

    @property
    def crossfade(self) -> bool:
        """**Whether an edit by hand that makes two regions overlap crossfades
        them**: on, the edit writes the crossfade into the earlier one's fade
        out and the later one's fade in; off, it writes none and the overlap is
        the two summed. It acts on the edits that follow: turning it off or on
        changes no region. A default of the multitrack, on unless turned off,
        and set like any edit -- recorded, and drawn by every window over it."""
        return bool(self._whole()["defaults"]["crossfade"])

    @crossfade.setter
    def crossfade(self, on: bool) -> None:
        defaults = dict(self._whole()["defaults"])
        defaults["crossfade"] = bool(on)
        self._edit({"intent": "setdefaults", "defaults": defaults},
                   "crossfade overlaps")

    @property
    def real_time_stretch(self) -> str:
        """**How a region whose pitch is not its speed is read while the
        multitrack plays**: ``"vocoder"``, the phase vocoder's real-time
        variant, or ``"wsola"``, WSOLA, a simpler algorithm at about half the
        cost and well below in quality. A render that reads as heard reads
        with it too; one read offline reads with the phase vocoder's offline
        variant whatever this says. The vocoder unless set; set like any
        edit -- recorded, and heard by every window over it (the Region
        menu's Stretch while playing)."""
        return str(self._whole()["defaults"]["real_time_stretch"])

    @real_time_stretch.setter
    def real_time_stretch(self, algorithm: str) -> None:
        if algorithm not in ("vocoder", "wsola"):
            raise ValueError(f"no real-time stretch {algorithm!r}: 'vocoder' or 'wsola'")
        defaults = dict(self._whole()["defaults"])
        defaults["real_time_stretch"] = algorithm
        self._edit({"intent": "setdefaults", "defaults": defaults},
                   f"stretch with {algorithm} while playing")

    @property
    def default_fade(self) -> "Fade | None":
        """**The fade every region's edge has unless the region states one**:
        15 ms of equal power when nothing was set, and ``None`` for none at all
        in this multitrack, where a region that states nothing meets the
        silence beside it as a step. A region's own `Region.fade_in` and
        `Region.fade_out` win over it; one left at ``None`` follows it, and so
        is an edge the crossfade writes over. Set like any edit."""
        fade = self._whole()["defaults"]["fade"]
        return None if fade is None else Fade.read(fade)

    @default_fade.setter
    def default_fade(self, fade: "Fade | None") -> None:
        defaults = dict(self._whole()["defaults"])
        defaults["fade"] = None if fade is None else fade.write()
        self._edit({"intent": "setdefaults", "defaults": defaults},
                   "set the default fade")

    @property
    def loop_span(self) -> "Span | None":
        """Where the loop is, or ``None``. Whether looping is *on* is the
        transport's; what the multitrack holds is where."""
        span = self._whole().get("loop_span")
        return None if span is None else Span.read(span)

    @loop_span.setter
    def loop_span(self, span: "Span | None") -> None:
        self._range("loop", span)

    @property
    def punch(self) -> "Span | None":
        """Where recording punches in and out, or ``None``."""
        span = self._whole().get("punch")
        return None if span is None else Span.read(span)

    @punch.setter
    def punch(self, span: "Span | None") -> None:
        self._range("punch", span)

    def _range(self, which: str, span: "Span | None") -> None:
        intent: dict = {"intent": "setrange", "range": which}
        if span is not None:
            intent["span"] = span.write()
        self._edit(intent, f"set the {which}")

    def __repr__(self) -> str:
        return f"<Multitrack, {len(self.tracks)} tracks>"

