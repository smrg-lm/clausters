"""The graph itself: a UGen node, a control, a channel list.

The types every other module in this package builds on -- `Ugen` (one node, one
output), `Control` (a def's parameter) and `ChannelList` (multichannel as an
explicit container, never implicit expansion) -- plus the fused arithmetic the
server has dedicated kinds for.
"""

import math as _math

from ...base import builtins as _builtins
from ...base.absobject import AbstractObject
from ..expr import SynthExpr


#: The four arithmetic selectors keep their dedicated alias kinds, so existing
#: defs and their serialized graphs are unchanged.
_BINOP_UGEN = {"add": "Add", "sub": "Sub", "mul": "Mul", "div": "Div"}

#: Every other operator/method selector composes a generic ``BinaryOpUGen``/
#: ``UnaryOpUGen`` whose ``op`` is the operator **name** -- the same name
#: the server's `clausters_core::math::builtins` table resolves, and the same op the
#: value side (`clausters.base.builtins`) computes, so a graph op and an off-RT
#: value agree. The selector *is* the wire name (no numeric index crosses the
#: wire); these sets say which selectors have a server op.
_BINOP_OPS = frozenset({
    "mod", "pow", "min", "max", "atan2", "gt", "lt", "ge", "le", "eq", "ne",
    "bitand", "bitor", "bitxor", "lshift", "rshift", "hypot", "ring1", "ring2",
    "ring3", "ring4", "sumsqr", "difsqr", "sqrsum", "sqrdif", "absdif",
    "thresh", "clip2", "excess", "round", "trunc", "fold2", "wrap2", "gcd",
    "lcm", "hypotapx", "idiv", "roundup", "urshift", "amclip", "scaleneg",
    "firstarg",
})
#: The range maps (`clausters_core::math::warp`), composed as a ``RangeMapUGen``
#: whose ``op`` is the map's name -- the **same** function
#: `clausters.base.builtins` computes a value with, so a signal mapped in a def
#: and a fader position mapped in the script land in the same place. The two
#: bipolar maps (``range``/``exprange``) are deliberately absent: they read the
#: input's own polarity, which sclang knows per UGen and this graph does not
#: track, so the map is written with its input range instead.
_MAP_OPS = frozenset({
    "linlin", "linexp", "explin", "expexp", "lincurve", "curvelin",
})
_UNOP_OPS = frozenset({
    "neg", "abs", "sin", "cos", "tan", "asin", "acos", "atan", "exp", "exp10",
    "log",
    "log10", "log2", "sqrt", "floor", "ceil", "rint", "asint", "asfloat",
    "squared", "cubed", "recip", "frac", "sign", "sinh", "cosh", "tanh",
    "distort", "softclip", "midicps", "cpsmidi", "midiratio", "ratiomidi",
    "dbamp", "ampdb", "octcps", "cpsoct", "bitnot", "rectwindow",
    "hanwindow", "welwindow", "triwindow", "ramp", "scurve",
})
#: The operators with two bounds, each its own UGen kind as sclang names it
#: (``Clip.ar(in, lo, hi)``) -- the same function `clausters.base.builtins`
#: clips, wraps or folds a value with.
_BOUND_UGEN = {"clip": "Clip", "wrap": "Wrap", "fold": "Fold"}
#: The random draws over a signal, composed as a ``RandOpUGen`` whose ``op`` is
#: the distribution's name (``clausters_core::math::rng::Draw``) -- sclang's
#: ``sig.rand``, ``sig.rrand(hi)`` ... -- one new value every sample.
_DRAW_OPS = frozenset({
    "rand", "rand2", "linrand", "bilinrand", "sum3rand", "coin", "rrand",
    "exprand",
})


#: The value functions a graph writes with the operators it has: an angle's
#: unit is a product, a blend the line between two signals.
_COMPOSED = {
    "degrad": lambda x: x * (_math.pi / 180.0),
    "raddeg": lambda x: x * (180.0 / _math.pi),
    "blend": lambda x, other, frac=0.5: x + (other - x) * frac,
}


def _map_ugen(node, selector, args, clip):
    """One ``RangeMapUGen`` over ``node``. The clip rides as static config and
    is omitted when it is the wire's own default, so a def that says nothing
    about trimming carries nothing about it. ``clip``/``wrap``/``fold`` are the
    two-bound UGen of that name instead, and the random draws a
    ``RandOpUGen``; neither has a clip mode of its own."""
    kind = _BOUND_UGEN.get(selector)
    if kind is not None:
        return Ugen(kind, [node, *args])
    composed = _COMPOSED.get(selector)
    if composed is not None:
        return composed(node, *args)
    if selector in _DRAW_OPS:
        # One-argument draws leave the declared tail off the wire.
        return Ugen("RandOpUGen", [node, *args], op=selector)
    if selector not in _MAP_OPS:
        raise TypeError(
            f"no UGen computes {selector!r}: it is a value function, which a "
            f"pattern or a stream composes and a signal does not")
    static = None if clip == "minmax" else {"clip": str(clip)}
    return Ugen("RangeMapUGen", [node, *args], op=selector, static=static)


class _Node(SynthExpr):
    """Shared operator dispatch for graph leaves (`Ugen`, `Control`): `+ - * /`
    compose the dedicated alias kinds; every other operator and math method
    (`%`, `min`, comparisons, `.sin()`, `.midicps()`, ...) composes a generic
    `BinaryOpUGen`/`UnaryOpUGen` carrying the operator name."""

    def _compose_binop(self, selector, other):
        if isinstance(other, (ChannelList, list, tuple)):
            return ChannelList(other)._rcompose_binop(selector, self)
        kind = _BINOP_UGEN.get(selector)
        if kind is not None:
            return Ugen(kind, [self, other])
        if selector not in _BINOP_OPS:
            raise TypeError(f"no binary UGen for operator {selector!r}")
        return Ugen("BinaryOpUGen", [self, other], op=selector)

    def _rcompose_binop(self, selector, other):
        if isinstance(other, (ChannelList, list, tuple)):
            return ChannelList(other)._compose_binop(selector, self)
        kind = _BINOP_UGEN.get(selector)
        if kind is not None:
            return Ugen(kind, [other, self])
        if selector not in _BINOP_OPS:
            raise TypeError(f"no binary UGen for operator {selector!r}")
        return Ugen("BinaryOpUGen", [other, self], op=selector)

    def _compose_unop(self, selector):
        if selector not in _UNOP_OPS:
            raise TypeError(f"no unary UGen for operator {selector!r}")
        return Ugen("UnaryOpUGen", [self], op=selector)

    def _compose_narop(self, selector, *args, clip="minmax"):
        return _map_ugen(self, selector, args, clip)

    def dup(self, n=2) -> "ChannelList":
        """This node repeated (by reference) as ``n`` channels -- see `dup`."""
        return ChannelList([self] * n)


class Ugen(_Node):
    """One UGen node (one output). ``kind`` is a server UGen name; ``inputs``
    is a list of operands, each a `Ugen`, a `Control`, or a plain
    number (a constant). Build them with the lowercase callables below rather
    than directly.

    ``rate`` is the optional output calculation rate (``"ir"``/``"kr"``/
    ``"ar"``/``"dr"``); ``None`` lets the server pick the kind's default (``ar``
    for signal UGens). Set it fluently with `at_rate`. ``op`` is the operator
    **name** carried by the generic ``BinaryOpUGen``/``UnaryOpUGen``, e.g.
    ``"mul"`` / ``"midicps"``; ``None`` for every other kind. ``label`` is the
    string tag the side-effect UGens carry -- ``send_reply``'s command name and
    ``poll``'s label; ``None`` for every other kind. ``static`` is a dict of any
    other non-signal fields (the spectral UGens' ``fft_size``/``hop``/
    ``wintype``); it merges verbatim into the serialized UGen spec."""

    def __init__(self, kind: str, inputs, rate=None, op=None, label=None, static=None):
        self.kind = kind
        self.inputs = list(inputs)
        given = [(f"input {i}", x) for i, x in enumerate(self.inputs)]
        for name, x in [*given, *(static or {}).items()]:
            if isinstance(x, float) and not _math.isfinite(x):
                raise TypeError(
                    f"{name} of {kind} is {x}: a constant is a finite number")
        self.rate = None if rate is None else str(rate)
        self.op = None if op is None else str(op)
        self.label = None if label is None else str(label)
        self.static = dict(static) if static else None

    def at_rate(self, rate: str) -> "Ugen":
        """Set this UGen's output rate (``"ir"``/``"kr"``/``"ar"``/``"dr"``) and
        return it, e.g. ``sine(5.0).at_rate("kr")`` for a control-rate LFO."""
        self.rate = str(rate)
        return self

    def __repr__(self):
        return f"Ugen({self.kind!r}, {self.inputs!r})"


#: Control types the server accepts (with their spellings). ``None`` = default
#: (``kr``). See ``docs/schemas.md`` "Control types".
_CONTROL_RATES = {"kr", "control", "tr", "trigger", "ir", "scalar"}


class Control(_Node):
    """A named control (a ``/synth_new``/``/node_set`` parameter) with a default and an
    optional **type** and **lag** (S2), mirroring the server's control types:

    - ``rate="tr"`` -- a **trigger**: a ``/node_set`` holds for one block, then the
      server resets it to 0 (drives an `env_gen` gate, a sample-and-hold).
    - ``rate="ir"`` -- a **scalar**: read once at init and frozen; a later
      ``/node_set`` is ignored. As ``ir`` it may feed an ``ir`` input (`rand`,
      buffer-info UGens).
    - ``lag`` (seconds) -- smooth a ``kr`` control's changes with an implicit
      one-pole (a `lag`/`lag_ud` UGen the server inserts); ``lag_down`` gives a
      separate downward time.

    It may also say **how it is drawn**: a ``min`` and a ``max`` (both or
    neither), a ``step``, a ``warp`` (``"linear"``, or ``"exp"`` for equal
    ratios over equal travel, a positive range) and a ``unit`` (``"Hz"``). They
    are ``display``, what `clausters.gui.edit` opens a node of the def with and
    what a widget built from the control starts from; they never limit the
    control itself, which a ``/node_set`` outside the range still sets.

    A control of an equalizer says what it is of a **band** with ``band``: the
    band's name, the part, and on one of them the band's shape
    (``band="low freq low_shelf"``, ``band="low gain"``). The parts are ``freq``
    (Hz), ``gain`` (dB), a width in one of ``q``, ``rq``, ``octaves`` and ``rs``
    (a shelf's slope, as `b_low_shelf` takes it), ``shape`` (which one it is, by
    number) and ``on``; the shapes ``peak`` (the one meant by none),
    ``low_shelf``, ``high_shelf``, ``low_pass``, ``high_pass``, ``band_pass``,
    ``notch`` and ``mid`` (`mid_eq`'s). A view of the def then draws the curve of
    its bands, a point for each.

    Used as a UGen input it serializes to a ``{"control": index}`` reference;
    the `SynthDef` gathers the controls a graph references, in first-seen
    order."""

    def __init__(self, name, default=0.0, rate=None, lag=None, lag_down=None, *,
                 min=None, max=None, step=None, warp=None, unit=None, band=None):
        given = {"min": min, "max": max, "step": step, "warp": warp, "unit": unit,
                 "band": band}
        #: How it is drawn: the keys of ``min``, ``max``, ``step``, ``warp``,
        #: ``unit`` and ``band`` that were given, as the def's JSON spells them.
        self.display = {key: value for key, value in given.items() if value is not None}
        self.name = str(name)
        self.default = float(default)
        self.rate = None if rate is None else str(rate)
        self.lag = None if lag is None else float(lag)
        self.lag_down = None if lag_down is None else float(lag_down)
        if self.rate is not None and self.rate not in _CONTROL_RATES:
            raise ValueError(
                f"unknown control type {self.rate!r}; use one of "
                f"{sorted(_CONTROL_RATES)}"
            )
        if self.lag_down is not None and self.lag is None:
            raise ValueError("lag_down requires lag (the up time)")

    def _signature(self):
        """The full identity used to detect conflicting reuses of a name."""
        return (self.default, self.rate, self.lag, self.lag_down,
                tuple(sorted(self.display.items())))

    def __repr__(self):
        return f"Control({self.name!r}, {self.default!r})"


def control(name, default=0.0, rate=None, lag=None, lag_down=None, *,
            min=None, max=None, step=None, warp=None, unit=None, band=None) -> Control:
    """A named control (``/synth_new``/``/node_set`` parameter). ``rate`` is its type
    (``"tr"`` trigger, ``"ir"`` scalar, or the default ``kr``); ``lag`` (with an
    optional ``lag_down``) smooths a ``kr`` control.

    ``min``, ``max``, ``step``, ``warp`` and ``unit`` say how it is drawn
    (``control("freq", 440, min=20, max=20000, warp="exp", unit="Hz")``): a
    node's generic editor draws it so, and so does a widget built from it. They
    never limit the control. ``band`` says which part of an equalizer's band it
    is (``band="low freq low_shelf"``).
    See `Control`.
    """
    return Control(name, default, rate=rate, lag=lag, lag_down=lag_down,
                   min=min, max=max, step=step, warp=warp, unit=unit, band=band)


def _channel(m):
    """Validates one channel-list member: a graph leaf or a plain number."""
    if isinstance(m, ChannelList):
        raise TypeError(
            "nested channel lists are not supported: mix() the inner one down "
            "or build a flat list"
        )
    if isinstance(m, bool) or not isinstance(m, (_Node, int, float)):
        raise TypeError(f"not a UGen graph node: {m!r}")
    return m


def _channel_unop(m, selector):
    if isinstance(m, _Node):
        return m._compose_unop(selector)
    return _builtins.UNARY[selector](m)


def _channel_binop(a, selector, b):
    if isinstance(a, _Node):
        return a._compose_binop(selector, b)
    if isinstance(b, _Node):
        return b._rcompose_binop(selector, a)
    return _builtins.BINARY[selector](a, b)


class ChannelList(SynthExpr):
    """An ordered list of channels -- the client's multichannel container.

    Members are graph leaves (`Ugen`/`Control`) or plain numbers. Operators
    and math methods map over the members and return a new `ChannelList`: a
    scalar operand **broadcasts** to every channel, a list operand **zips**
    channel-wise, and unequal lengths wrap the shorter one modulo -- the same
    rule the value side applies to plain lists (`clausters.base.builtins`).
    Plain Python lists/tuples are accepted anywhere a `ChannelList` is (they
    coerce), but the class is the one with graph operators -- ``[a, b] * 2``
    is Python list repetition, ``chans(a, b) * 2`` is a graph.

    The container never crosses the wire: `out` and friends unroll it onto
    consecutive buses, and the `SynthDef` serialization flattens it -- the
    server only ever sees single-channel UGens. Feeding one to a
    single-channel input (``env_gen(gate=chans(...))``) is an error: index it
    or `mix` it down. Build one with `dup`, a literal list at an accepting
    argument, or `chans`."""

    def __init__(self, items):
        if isinstance(items, ChannelList):
            items = items.items
        members = [_channel(m) for m in items]
        if not members:
            raise ValueError("a channel list needs at least one channel")
        self.items = members

    def __iter__(self):
        return iter(self.items)

    def __len__(self):
        return len(self.items)

    def __getitem__(self, i):
        got = self.items[i]
        return ChannelList(got) if isinstance(i, slice) else got

    def __repr__(self):
        return f"ChannelList({self.items!r})"

    def _pairs(self, other):
        """Channel pairs for a binary op: broadcast a scalar, zip a list
        (wrapping the shorter side modulo)."""
        if isinstance(other, (ChannelList, list, tuple)):
            o = ChannelList(other).items
            n = max(len(self.items), len(o))
            return [(self.items[i % len(self.items)], o[i % len(o)]) for i in range(n)]
        return [(m, other) for m in self.items]

    def _compose_unop(self, selector):
        return ChannelList([_channel_unop(m, selector) for m in self.items])

    def _compose_binop(self, selector, other):
        return ChannelList(
            [_channel_binop(a, selector, b) for a, b in self._pairs(other)]
        )

    def _rcompose_binop(self, selector, other):
        return ChannelList(
            [_channel_binop(b, selector, a) for a, b in self._pairs(other)]
        )

    def _compose_narop(self, selector, *args, clip="minmax"):
        return ChannelList(
            [_map_ugen(m, selector, args, clip) for m in self.items]
        )

    def at_rate(self, rate: str) -> "ChannelList":
        """Sets every member's output rate (see `Ugen.at_rate`)."""
        for m in self.items:
            if isinstance(m, Ugen):
                m.at_rate(rate)
        return self

    def mix(self):
        """This list folded to one channel -- see `mix`."""
        return mix(self)


def chans(*items) -> ChannelList:
    """A `ChannelList` from the arguments (``chans(a, b)``) or from a single
    iterable (``chans([a, b])``)."""
    if len(items) == 1 and isinstance(items[0], (ChannelList, list, tuple)):
        return ChannelList(items[0])
    return ChannelList(items)


def dup(x, n=2) -> ChannelList:
    """``x`` as ``n`` channels.

    A graph node (or a number) is repeated **by reference** -- the graph
    serializes it once, fanned out to every channel, so ``dup(sine(440))`` is
    a cheap mono->stereo: identical channels. A **callable** is evaluated ``n``
    times -- ``dup(white_noise, 8)`` (or ``dup(lambda: sine(rand(438, 442)),
    8)``) builds ``n`` *distinct* UGens, which is what a decorrelated or
    detuned bank needs; duplicating a `white_noise` by reference would give
    ``n`` copies of the *same* noise. This mirrors sclang's ``ugen.dup`` vs
    ``{ }.dup``. Also available as a method: ``sine(440).dup(8)`` (always by
    reference)."""
    if isinstance(n, bool) or not isinstance(n, int) or n < 1:
        raise ValueError(f"dup needs a positive channel count, got {n!r}")
    if isinstance(x, (int, float)) or isinstance(x, AbstractObject):
        return ChannelList([x] * n)
    if callable(x):
        return ChannelList([x() for _ in range(n)])
    raise TypeError(f"cannot dup {x!r}: expected a graph node, a number or a callable")


def mix(x):
    """``x`` folded to one channel by summing.

    The inverse gesture of `dup`: a `ChannelList` (or plain list) becomes one
    signal, folded with the fused sum kinds -- `sum4`/`sum3` chunks instead of
    an `Add` chain, so an 8-channel mix costs 2 UGens + 1, not 7. A scalar or
    single node passes through; a list of plain numbers folds to a number."""
    if not isinstance(x, (ChannelList, list, tuple)):
        return x
    items = ChannelList(x).items
    if all(not isinstance(m, _Node) for m in items):
        total = items[0]
        for m in items[1:]:
            total = _builtins.BINARY["add"](total, m)
        return total
    while len(items) > 1:
        folded = []
        for k in range(0, len(items), 4):
            chunk = items[k:k + 4]
            if len(chunk) == 4:
                folded.append(sum4(*chunk))
            elif len(chunk) == 3:
                folded.append(sum3(*chunk))
            elif len(chunk) == 2:
                folded.append(_channel_binop(chunk[0], "add", chunk[1]))
            else:
                folded.append(chunk[0])
        items = folded
    return items[0]


# The fused arithmetic that mirrors the wire, generated. Imported last: the
# generated module builds on `Ugen`, defined above.
from ._generated.graph import *  # noqa: E402, F403 -- the builders that mirror the wire
from ._generated.graph import sum3, sum4  # noqa: E402 -- `mix` folds through them

from ._generated import graph as _wire  # noqa: E402 -- its list, read below

#: **What this family names**: the builders written here, then the ones
#: generated from the server's catalog (`_generated`).
__all__ = [
    "Ugen",
    "Control",
    "control",
    "ChannelList",
    "chans",
    "dup",
    "mix",
]
__all__ += _wire.__all__
