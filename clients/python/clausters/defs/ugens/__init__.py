"""UGen graph as composable, lowercase callables (port of the UGen side of
``sc3/synth``, adapted to Clausters' server format).

The UGen-graph counterpart of `clausters.defs.signals`: each function here
is a small **lowercase** callable that returns a `Ugen` node (one
output); composing nodes with Python operators or these functions builds the
graph a `SynthDef` serializes into the JSON
``SynthDefSpec`` the server's ``/def_send synth`` consumes (``{"controls": [...],
"ugens": [...]}`` -- see the server's ``synthdef`` module).

**Instance-based, no global build context.** Unlike sclang -- where ``SynthDef``
build relies on a thread-global "current graph" that every ``UGen.new`` mutates
(``UGen.buildSynthDef``) -- the graph here *is* the tree of composed objects: a
``Ugen``'s inputs hold its operands directly, and the `SynthDef` walks
that tree to emit the spec. Nothing is global, so several defs can be built
concurrently.

**The server's UGen set is deliberately focused**: oscillators/sources
(``sine``, ``impulse``, ``white_noise``, `rand`), the table oscillators and
waveshaper (``osc``/``oscn``/``vosc``, ``shaper``), bus and buffer I/O
(``in_``/``in_ctl``, ``out``/``replace_out``, ``play_buf``/``buf_rd``, the
``buf_*`` info queries), streaming disk I/O (``disk_in``/``disk_out``),
feedback (``local_in``/``local_out``), the ``env_gen`` envelope, the ``lag``/
``lag_ud``/``var_lag`` smoothers, the demand pair (``dseq``/``demand``), and the fused
``madd``/``sum3``/``sum4``. **Maths works**: ``+ - * /`` map to the
``Add``/``Sub``/``Mul``/``Div`` kinds and every other operator or method
(``%``, ``min``/``max``, comparisons, ``.sin()``, ``.midicps()``,
``.distort()`` ...) composes a generic ``BinaryOpUGen``/``UnaryOpUGen`` carrying
the operator name -- the same op the value side computes, so the two agree
bit-for-bit. Reach for a Faust def (`clausters.defs.signals`) only for genuinely
custom per-sample DSP (recursion, tables, sample-accurate feedback).

**Multichannel is an explicit container**, not implicit expansion: `dup` fans
a signal out into a `ChannelList` (by reference for a node, by evaluation for
a callable), operators broadcast/zip over it (wrapping the shorter side
modulo, the value side's rule), ``out(bus, chans)`` lays the channels on
consecutive buses, and `mix` folds a list back to one channel through the
fused sums. sclang-style per-argument expansion (``sine([440, 443])``) is
deliberately **not** implemented -- a channel list reaching a single-channel
input is a `TypeError` at serialization.

Each UGen output carries a **rate** (``ir``/``kr``/``ar``/``dr``); it defaults
per kind and can be set with `Ugen.at_rate`. Controls carry a **type** and an
optional **lag** -- see `control`/`Control`.

Envelopes are the `Env` breakpoint builder plus the `env_gen` callable, which
serialize to the ``EnvGen`` UGen's flat input list.

Reserved controls ``in`` and ``out`` (the input/output buses, set with
``/synth_new ... "in" b "out" b``) are added by the server, not declared here.

**Where things live.** The callables are grouped by family, one module each:
`graph` (the node, control and channel-list types, plus the fused arithmetic),
`osc`, `filter` (filters, delays, smoothers), `pan`, `io` (buses, replies, disk,
feedback), `buf`, `spectral`, `analysis`, `trig`, `demand` and `env`. Every name is
re-exported here, so `from clausters.defs.ugens import sine` -- and the `defs`
package's own re-export -- is what it always was: the split is navigational.
A builder that only mirrors a row of the server's catalog is generated from it,
into the private `_generated` module of its family, which the family module
re-exports; the ones that do more are written in the family module itself.

`ugen_input_names` stays in this file rather than in a family module because it
reads the **package's** namespace: it maps each server kind to the parameter
names of the callable that builds it, and only here are all the builders in one
`globals()`.
"""

# The private names other modules in the client import from here: the operator
# tables `pv_expr` reads and the curve resolver `gui.guidef` reaches for. They
# were importable when this was one module, so they stay importable.
from .graph import _BINOP_OPS as _BINOP_OPS, _UNOP_OPS as _UNOP_OPS
from .env import _resolve_curve as _resolve_curve

# **Every family's builders**, as each names them (its `__all__`). The
# modules are loaded first: two of them (`trig`, `demand`) share a builder's
# name, and loading a module binds its name here, so the builders are bound
# after.
from . import graph as _graph, osc as _osc, filter as _filter, pan as _pan, io as _io, buf as _buf, analysis as _analysis, spectral as _spectral, trig as _trig, demand as _demand, env as _env
from .graph import *  # noqa: F403
from .osc import *  # noqa: F403
from .filter import *  # noqa: F403
from .pan import *  # noqa: F403
from .io import *  # noqa: F403
from .buf import *  # noqa: F403
from .analysis import *  # noqa: F403
from .spectral import *  # noqa: F403
from .trig import *  # noqa: F403
from .demand import *  # noqa: F403
from .env import *  # noqa: F403

# ---- introspecting a UGen kind's input names (the client's own signature) ----
#
# The level-2 Def-view labels a UGen box's inlets from the client's own
# vocabulary: the parameter names of the callable that builds the kind. That
# callable *is* the client's mirror of the server registry (the /ugen_query
# contrast test keeps the two in line, see `tests/test_session.py`), so reusing
# it here means the patcher and the builder never disagree on an input's name.

#: Kinds whose builder's positional parameters do **not** line up with the wire
#: input order (variadic runs, static fields sitting between inputs) -- the
#: divergences the /ugen_query contrast test declares. For these the names would
#: mislabel the inlets, so the Def-view falls back to positional labels.
_INPUT_NAMES_MISALIGNED = frozenset(
    {"EnvGen", "IEnvGen", "Klang", "Klank", "TWindex", "SendReply", "SendPeakRMS", "Dseq", "Poll", "DiskIn", "VDiskIn", "DiskOut", "PV_Kernel", "ScopeOut", "LocalBuf", "SetBuf", "Dser", "Dwrand", "PackFFT"}
)

#: Lazily built {kind: [param name, ...]} -- see `ugen_input_names`.
_INPUT_NAMES: "dict[str, list[str]] | None" = None


def _build_input_names() -> dict:
    """Map each server UGen kind to its builder callable's positional parameter
    names, read from the ``Ugen("Kind", ...)`` literal in this module's source
    (the function name does not equal the kind: ``in_`` builds ``In``,
    ``oscn`` builds ``OscN``)."""
    import ast
    import inspect

    names: dict[str, list[str]] = {}
    for fname, fn in list(globals().items()):
        if fname.startswith("_") or not inspect.isfunction(fn):
            continue
        try:
            tree = ast.parse(inspect.getsource(fn).lstrip())
        except (OSError, SyntaxError):
            continue
        kind = None
        for node in ast.walk(tree):
            if (isinstance(node, ast.Call) and isinstance(node.func, ast.Name)
                    and node.func.id == "Ugen" and node.args
                    and isinstance(node.args[0], ast.Constant)):
                kind = node.args[0].value
                break
        if kind is None or kind in names:
            continue
        names[kind] = [
            p.name for p in inspect.signature(fn).parameters.values()
            if p.kind in (p.POSITIONAL_ONLY, p.POSITIONAL_OR_KEYWORD)
        ]
    return names


def ugen_input_names(kind: str) -> "list[str] | None":
    """The positional input names of the callable that builds UGen ``kind``, or
    ``None`` when no single callable maps to it cleanly -- the generic op UGens
    (``BinaryOpUGen``/``UnaryOpUGen``, built inline) and the kinds whose builder
    parameters do not line up with the wire order (`_INPUT_NAMES_MISALIGNED`).
    A ``None`` result means the caller labels the inlets positionally."""
    global _INPUT_NAMES
    if kind in _INPUT_NAMES_MISALIGNED:
        return None
    if _INPUT_NAMES is None:
        _INPUT_NAMES = _build_input_names()
    return _INPUT_NAMES.get(kind)


__all__ = ["ugen_input_names"]
__all__ += _graph.__all__
__all__ += _osc.__all__
__all__ += _filter.__all__
__all__ += _pan.__all__
__all__ += _io.__all__
__all__ += _buf.__all__
__all__ += _analysis.__all__
__all__ += _spectral.__all__
__all__ += _trig.__all__
__all__ += _demand.__all__
__all__ += _env.__all__
