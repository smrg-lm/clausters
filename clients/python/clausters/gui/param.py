"""**A parameter**: one value that several widgets show and several writers set.

A control has a value of its own, which is enough while nothing else shows it.
When two widgets stand for one thing (a knob and a number, a row of tabs and the
pages under it), or a script sets what a hand also moves, the value gets an
object of its own and the widgets name it::

    level = param(0.5, min=0.0, max=1.0, label="level")
    win = view(knob(level), slider(level), waveform(take, max=level)).open()

    level.value = 0.8                   # every view of it moves
    level.on_change(lambda change: print(change.value))

The host keeps it and decides what is shown: what a hand puts there while it is
on one of its views, and then what its owner last said. The owner is this
object. It answers every report once the handlers have returned, **with the
value as they left it**, so a handler that writes another value is a snap and
one that raises is a refusal.
"""

from __future__ import annotations

import threading
from typing import NamedTuple

__all__ = ["Change", "Param", "param"]

#: What a parameter is beside its value, as the host takes it.
_PROPS = ("min", "max", "curve", "warp", "step", "default", "label", "reads")


class Change(NamedTuple):
    """What a `Param.on_change` handler is called with."""

    #: the value it has now.
    value: object
    #: ``"begin"`` as a hand takes it, ``"end"`` as the hand lets go, and
    #: ``"change"`` for a value: those of a gesture, and one with no gesture
    #: around it (a notch of the wheel, a script's).
    phase: str
    #: ``"hand"`` or ``"script"``.
    by: str


class Param:
    """One value, with the widgets that show it. Built by `param`."""

    def __init__(self, value, props: dict, control=None, id: "int | None" = None):
        self._value = value
        #: the id it was given, for a def written to a file; ``None``, and each
        #: host it is on assigns one.
        self.id = id
        self._props = props
        #: the def control it was made from, which `WindowHandle.bind` wires.
        self.control = control
        self._handlers: list = []
        #: host -> the id it goes by there.
        self._ids: dict = {}
        self._bound: "tuple | None" = None
        #: whether the handlers are running: a value written meanwhile is what
        #: they leave, and no change of its own.
        self._running = False
        #: held while the value is written or read together with what the hosts
        #: are told of it, so that what each is told last is what it is: a
        #: hand's turn runs in the host's loop and a script in its own thread.
        #: Never while a handler runs, which may wait for the other.
        self._said = threading.RLock()
        #: how a value is written where the prop takes more than one spelling.
        self._write = None

    # ---- the value ----

    @property
    def value(self):
        """The value. Writing it moves every view, under a hand that holds one
        until it lets go."""
        return self._value

    @value.setter
    def value(self, value):
        if self._write is not None:
            value = self._write(value)
        with self._said:
            before, self._value = self._value, value
            if self._running:
                return
            self._tell(value=value)
        self._run(Change(value, "change", "script"), before)

    def set(self, **props) -> "Param":
        """What it is beside its value (``min``, ``max``, ``curve``, ``warp``,
        ``step``, ``default``, ``label``, ``reads``), for every view that does
        not state its own; ``value`` too."""
        unknown = [name for name in props if name != "value" and name not in _PROPS]
        if unknown:
            raise TypeError(f"a parameter has no {', '.join(sorted(unknown))}")
        if "value" in props:
            self.value = props.pop("value")
        if props:
            self._props.update(props)
            self._tell(**props)
        return self

    def on_change(self, func) -> "Param":
        """Call ``func(change)`` with each `Change` of it, a hand's and a
        script's. The host is answered once every handler has returned, with
        the value as it stands then. Several may listen, in the order they were
        given; ``None`` clears them all."""
        if func is None:
            self._handlers.clear()
        else:
            self._handlers.append(func)
        return self

    # ---- where it goes ----

    def bind(self, node, *control) -> "Param":
        """Give it to the audio server: a hand writes control ``control`` of
        ``node`` (the one it was made from, when none is named), and what the
        node has is what it shows, whoever writes it::

            cutoff.bind(synth)              # param(sd["cutoff"])
            level.bind(synth, "amp")

        ``node`` is a `clausters.defs.node.Node` or a node id; or an
        **address**, with the arguments that go before the value, as
        `clausters.gui.handle.WidgetHandle.bind` takes one. The handlers hear
        no hand from then on."""
        if isinstance(node, str):
            self._bound = (node, *control)
        else:
            name = control or ((self.control.name,) if self.control is not None else ())
            if len(name) != 1:
                raise ValueError(
                    "a parameter is bound to one control of a node: name it, "
                    'level.bind(synth, "amp")')
            self._bound = ("/node_set", int(getattr(node, "id", node)), *name)
        for host, wid in self._ids.items():
            host.bind(wid, *self._bound)
        return self

    def unbind(self) -> "Param":
        """Remove its binding: the handlers hear the hand again."""
        self._bound = None
        for host, wid in self._ids.items():
            host.unbind(wid)
        return self

    def free(self):
        """Free it on every host that has it: each of its views is then a
        control of its own, where it stands."""
        for host, wid in list(self._ids.items()):
            host._forget_param(wid)
        self._ids.clear()

    # ---- the host's end ----

    def _written_as(self, write):
        """A prop that takes several spellings (a curve's ``points``) says the
        one the wire has."""
        self._write = write
        self._value = write(self._value)

    def _tell(self, _but=None, **props):
        for host, wid in self._ids.items():
            if host is not _but:
                host.set(wid, **props)

    def _run(self, change: Change, before):
        """Calls the handlers, which may write another value. One that raises
        refuses it: the value is what it was."""
        wrote = change.value
        self._running = True
        try:
            for func in list(self._handlers):
                func(change)
        except BaseException:
            self._value = before
            raise
        finally:
            with self._said:
                self._running = False
                if change.by == "script" and self._value != wrote:
                    self._tell(value=self._value)

    def _document(self, wid: int) -> dict:
        """What a def declares it with."""
        return {"id": wid, "value": self._value, **self._props}

    def _declared(self, host, wid: int):
        """A def that declares it as ``wid`` went to ``host``, which is told
        what no document carries: that its owner answers, and where it is
        bound."""
        host.set(wid, answers=True)
        if self._bound is not None:
            host.bind(wid, *self._bound)

    def _reported(self, host, wid: int, seq: int, payload):
        """One report of a hand: the handlers are called and it is answered."""
        before = self._value
        phase = _phase(payload)
        if phase == "change":
            self._value = _value_of(payload)
        reported = self._value
        try:
            self._run(Change(self._value, phase, "hand"), before)
        finally:
            with self._said:
                if self._value == reported and phase == "change":
                    # an answer that says no value took the one reported
                    host._send("/gui_ack", int(seq))
                else:
                    host._answer_param(seq, wid, self._value)
                if phase == "change":
                    self._tell(_but=host, value=self._value)

    def __repr__(self) -> str:
        return f"Param({self._value!r})"


def _phase(payload) -> str:
    """Which of a parameter's reports ``payload`` is."""
    if len(payload) == 2 and payload[0] in ("begin", "end") and isinstance(payload[1], int):
        return payload[0]
    return "change"


def _value_of(payload):
    """The value a report carries: its one argument, or the list after the tag
    of an edited structure (a curve's ``points``)."""
    return payload[0] if len(payload) == 1 else list(payload[1:])


def param(value=None, *, min: float | None = None, max: float | None = None,
          curve: float | None = None, warp: str | None = None,
          step: float | None = None, default=None, label: str | None = None,
          reads: int | None = None, id: int | None = None) -> Param:
    """**A parameter**: one value that any widget's prop may name.

    A control whose own value names it (`knob(level)`, ``choice(...,
    index=page)``, ``curve(points=shape)``) is a view of it: a hand there writes
    it, and what the control does not state itself (``min``, ``max``, ``curve``,
    ``warp``, ``step``, ``default``, ``label``, ``reads``) is the parameter's.
    Any other prop (a `stack`'s ``index``, a plot's ``max``) reads it.

    ``value`` is a number, a string or a list, as the prop takes; or a **def's
    control**, whose default, range and name it then takes, as `knob` does::

        cutoff = param(sd["cutoff"])
        win = view(knob(cutoff), number(cutoff)).open()
        win.bind(synth)

    It belongs to the windows that name it and goes when the last one does; the
    object outlives them, and a window opened later shows its value. ``id`` is
    left out but for a def serialized to a file (`clausters.gui.guidef.to_json`),
    whose ids are its author's.
    """
    from .guidef import _drop_none, _from_control

    given = _drop_none(min=min, max=max, curve=curve, warp=warp, step=step,
                       default=default, label=label, reads=reads)
    if value is None or isinstance(value, (bool, int, float, str, list, tuple)):
        return Param(0.0 if value is None else value, given, id=id)
    props = _from_control(value, given, {}, needs_range=False)
    name = props.pop("name")
    start = props.pop("value", 0.0)
    made = Param(start, props, control=value, id=id)
    made._props.setdefault("label", name)
    return made
