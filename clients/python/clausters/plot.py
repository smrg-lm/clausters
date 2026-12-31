"""The free-standing ``plot`` -- one verb for looking at a signal.

`plot` is the visual sibling of `clausters.play`: it plots whatever you hand
it, resolving the ambient context so you never spell out a host or a renderer
for a quick look. Each call opens its **own window** on the GUI host (booted
lazily on first use; plots ride the bulk file path, so no audio server is
involved unless the object itself needs one). It dispatches by kind:

- a **def** -- a `clausters.defs.SynthDef`, `clausters.defs.FaustDef` or
  `clausters.defs.GraphDef` -- is **rendered offline** (an ephemeral NRT
  session: the def is sent, instanced with ``controls``, freed at ``dur``) and
  its output plotted, every channel in its own lane. The way to eyeball what a
  def actually produces without a server or an audio device.
- a bare **expression** -- a `clausters.defs.Ugen` graph, a
  `clausters.defs.ChannelList` of them, a Faust `clausters.defs.Signal` or
  `clausters.defs.Box` -- takes the same offline path through the
  ephemeral-def coercion `play` uses (`clausters.defs.asdef.as_def`), so
  ``plot(sine(440) * 0.5)`` shows the signal directly. It plots as wide as it
  writes: one lane, unless a channel list or a `Box` brings its own width, or
  ``channels`` says otherwise.
- an `clausters.defs.Env` is rendered through the server's own ``EnvGen`` (a
  one-node NRT render, gate-released at its sustain point when it has one), so
  the drawn curve is exactly what the engine plays -- not a client-side
  re-evaluation. A `clausters.defs.Bpf` plots the same way -- it is the same
  envelope in absolute coordinates.
- a `clausters.defs.Buffer` (or a buffer number) is fetched from the ambient
  **live** server (`clausters.base.main.Main.resolve_server`) with its shape
  and sample rate, and plotted -- the way to check a buffer's contents.
- any other **iterable of numbers** -- a list, a stdlib ``array``, a
  `clausters.seq.pattern.Pattern` (``pseq``, ``pwhite``, ...) or any stream -- is
  read (up to ``n`` values for the endless ones) and plotted as a
  sequence: index counts on the x axis and the value axis **auto-fitted** to
  the data, whatever its range. A list of per-channel lists plots multichannel.
- **notes**, a `clausters.seq.EventSequence` or a `clausters.seq.Timeline`,
  open on a roll nobody edits, or with ``view="score"`` on the page they are
  read into, in the continuous layout and not edited either; a
  `clausters.notation.Score` opens on its page the same way. Those are the notes and the score editors, opened
  through `clausters.gui.editing.edit`, which is what returns.

A signal's window is the audio editor's view of it: the wheel zooms and pans
its time axis and the rulers follow, and hovering reads out the exact sample
under the cursor. Audio (a def, an expression, a buffer) is drawn on full
scale, with what leaves it marked; an envelope or a sequence is drawn on a
value axis fitted to it, with neither marks nor a curve reconstructed between
its values, which are audio's. ``view="spectrum"`` plots the averaged
magnitude spectrum instead: dB against frequency on ``freq_scale`` (log,
linear, mel or bark), analyzed host-side with the same shared-core FFT the
spectrogram uses. Every bin it measured is drawn, as a waveform draws its
samples: the decibels fit the levels the analysis reached, the wheel zooms
and a drag pans the frequency axis, the same over the dB ruler zooms and pans
the decibels, ``R`` shows both whole again, and hovering reads out the bin
under the cursor.

```python
from clausters import plot
from clausters.seq import pseq, pwhite

plot(my_synthdef, dur=2.0)                  # a def's rendered output
plot(Env.adsr(), label="adsr")              # an envelope, engine-evaluated
plot(pwhite(40.0, 4700.0), n=200)           # a sequence, range auto-fitted
plot(my_graphdef, view="spectrum")          # its averaged spectrum
plot(melody)                                # an EventSequence on a roll
plot(melody, view="score")                  # the same notes on a page
```
"""

import itertools
from collections.abc import Sized
from typing import TYPE_CHECKING, overload

from .defs.buffer import Buffer
from .defs.node import Synth

if TYPE_CHECKING:
    from .gui.editing.events import NotesEditor
    from .gui.editing.score import ScoreEditor
    from .notation.engraver import Score
    from .seq import EventSequence, Timeline

__all__ = ["plot", "PlotWindow", "PatchWindow", "ViewWindow"]

#: The module-level GUI host the ambient verbs (`plot`, `clausters.scope`)
#: boot lazily when no session brought one, and the server its client leg
#: points at (``None`` for the leg-less host `plot` alone needs).
_own_host = None
_own_host_server = None
class ViewWindow:
    """**A window opened for one view** -- a plot, a scope, a def's patch: its
    GUI ``host``, the window ``id`` and the view widget's ``widget_id``, and
    what every such window answers: `on_closed`, `closed`, `wait` and
    `close`, the verbs `clausters.gui.handle.WindowHandle` carries too."""

    def __init__(self, host, window_id: int, widget_id: int):
        self.host = host
        self.id = window_id
        self.widget_id = widget_id

    def on_closed(self, func):
        """Call ``func()`` when the user closes this window (a ``/gui_closed``).
        It fires on the host's event-loop thread, which opening the window
        started; ``None`` clears it. Returns ``self``."""
        self.host._set_closed_handler(int(self.id), func)
        return self

    @property
    def closed(self) -> bool:
        """Whether this window is gone -- closed by a hand or by `close`."""
        return int(self.id) not in self.host._open

    def wait(self, timeout: "float | None" = None) -> bool:
        """Hold the calling thread until this window is closed.

        What a **script** ends with, so the view is still on screen when the
        eye gets to it; a ``# %%`` notebook calls nothing and goes on to the
        next cell. ``True`` when it closed, ``False`` on ``timeout``. The same
        verb `clausters.gui.handle.WindowHandle.wait` and
        `clausters.gui.editing.Editor.wait` carry."""
        return self.host._wait_while(lambda: not self.closed, timeout)

    def close(self):
        """Close the window (``/gui_free``)."""
        self.host.close(self.id)


class PlotWindow(ViewWindow):
    """One open plot window: its GUI ``host``, the window ``id`` and the plot
    widget's id, so the display stays adjustable after the fact::

        win = plot(seq)
        win.set(view="spectrum", freq_scale="mel")   # /gui_set, live
        win.close()
    """

    def set(self, **props):
        """Live-set plot props (``view``, ``min``/``max`` -- a number, or
        ``"auto"`` to refit, and so are ``db_floor``/``db_ceil`` --
        ``freq_scale``,
        ``ruler``/``ruler_y``, ``label``...) via ``/gui_set``."""
        self.host.set(self.widget_id, **props)
        return self

    def __repr__(self):
        return f"PlotWindow(id={self.id})"


@overload
def plot(obj: "EventSequence | Timeline | Score", *, view: str | None = None,
         label: str | None = None, title: str | None = None,
         host=None) -> "NotesEditor | ScoreEditor": ...


@overload
def plot(obj, *, dur: float = 1.0, controls=None, defs=(), n: int = 1024,
         sample_rate: float = 48_000.0, channels: int | None = None,
         view: str | None = None, overlay: bool = False,
         min: float | None = None, max: float | None = None,
         freq_scale: str | None = None, fft_size: int | None = None,
         db_floor: float | None = None, db_ceil: float | None = None,
         ruler: str | None = None, ruler_y: str | None = None,
         label: str | None = None, title: str | None = None,
         w: int = 760, h: int | None = None, host=None) -> PlotWindow: ...


def plot(obj, *, dur: float = 1.0, controls=None, defs=(), n: int = 1024,
         sample_rate: float = 48_000.0, channels: int | None = None,
         view: str | None = None, overlay: bool = False,
         min: float | None = None, max: float | None = None,
         freq_scale: str | None = None, fft_size: int | None = None,
         db_floor: float | None = None, db_ceil: float | None = None,
         ruler: str | None = None, ruler_y: str | None = None,
         label: str | None = None, title: str | None = None,
         w: int = 760, h: int | None = None, host=None):
    """Plot ``obj`` in its own window on the ambient GUI host.

    Args:
        obj: what to plot -- a def (`SynthDef`/`FaustDef`/`GraphDef`, rendered
            offline) or a bare expression (`Ugen`/`ChannelList`/`Signal`/
            `Box`, coerced to an ephemeral def first), an `Env` or a `Bpf`
            (rendered through ``EnvGen``), a `Buffer` or buffer number (fetched from
            the ambient live server), or an iterable of numbers / of
            per-channel number lists, read up to ``n`` values; or notes, an
            `EventSequence` or a `Timeline`, or a `clausters.notation.Score`.
        dur: seconds a def is held before it is freed -- the rendered length.
        controls: ``{name: value}`` controls (ports, for a `GraphDef`) the
            instance is started with.
        defs: extra defs the render needs first -- a `GraphDef`'s **member
            defs** (the ephemeral offline session starts empty, so they must
            ride along), or any def ``obj``'s graph references.
        n: how many values to take from an endless sequence (`pwhite` and
            friends).
        sample_rate: the offline render's rate; also places a fetched buffer's
            time axis when the server reports none.
        channels: how many channels to show. ``None`` derives it -- a bare
            expression is as wide as it writes (`clausters.defs.expr_channels`),
            an already-built def defaults to 2. Ignored for the other kinds (a
            buffer brings its own; sequences infer it).
        view: ``"signal"`` (default) or ``"spectrum"``; for notes, ``"roll"``
            (default) or ``"score"``.
        overlay: draw channels as overlaid color traces instead of lanes.
        min: value-axis sides of the signal view; ``None`` auto-fits that side
            to the data.
        max: see ``min``.
        freq_scale: spectrum frequency axis -- ``"log"`` (default),
            ``"linear"``, ``"mel"``, ``"bark"``.
        fft_size: spectrum analysis size (a power of two, default 2048).
        db_floor: the spectrum's decibel axis; ``None`` fits that side to
            the levels the analysis reached.
        db_ceil: see ``db_floor``.
        ruler: the signal view's time (x) unit -- ``"time"`` (clock seconds,
            the default when the data has a sample rate), ``"samples"``
            (plain sample counts, the default for rate-less sequences) or
            ``"off"`` to hide the strip. Live-switchable later via
            ``win.set(ruler=...)``.
        ruler_y: ``"off"`` hides the value-axis strip (shown by default); a
            unit of the audio editor's (``"norm"``, ``"db"``...) rules audio
            in it.
        label: the plot's label strip (defaults to something sensible per
            kind -- the def's name, ``expr``, ``buffer <n>``, ``env``,
            ``sequence``).
        title: the window title (defaults to the label).
        w: window width in px.
        h: window height (default sized to the channel count).
        host: an explicit `clausters.gui.GuiHost`; ``None`` resolves the
            ambient one -- the current (or default) session's `Session.gui`
            host if one is up, else a host `plot` boots and owns.

    Returns:
        A `PlotWindow` -- ``.set(...)`` retunes the display live (e.g.
        ``view="spectrum"``), ``.close()`` closes it. For notes, the editor
        `clausters.gui.editing.edit` opened, which answers the same
        ``close``, ``closed``, ``wait`` and ``on_closed``.
    """
    from .gui.editing.edit import edit
    from .gui.editing.events import is_events
    from .gui.editing.score import is_score

    if is_events(obj) and view != "score":
        return edit(obj, editable=False, title=title or label or "plot", host=host)
    if is_events(obj) or is_score(obj):
        page = edit(obj, view="score", editable=False, title=title or label or "plot",
                    host=host)
        page.layout = "continuous"
        return page
    samples, chans, rate, kind_label, values = _resolve(
        obj, dur=dur, controls=controls, defs=defs, n=n,
        sample_rate=sample_rate, channels=channels)
    label = label if label is not None else kind_label
    host = host if host is not None else _ambient_host()
    from .gui import guidef

    # Widget ids live in the host's one global namespace (all windows, all
    # scripts on it), so each plot's widget takes a fresh unique id -- a
    # repeated id would be skipped at define time and /gui_set would hit
    # whichever widget registered it first.
    widget_id = host.alloc_id()
    # **Values are not audio**: a value axis says so, and the strip it rules
    # is what `ruler_y="off"` hides, not the unit.
    axes = None
    if values and ruler_y in (None, "off"):
        axes = {"y": {"strip": 0}} if ruler_y == "off" else None
        ruler_y = "value"
    props: dict = {"channels": chans, "view": view, "overlay": overlay or None,
                   "min": min, "max": max, "freq_scale": freq_scale,
                   "fft_size": fft_size, "db_floor": db_floor,
                   "db_ceil": db_ceil, "ruler": ruler, "ruler_y": ruler_y,
                   "label": label, "axes": axes}
    if rate > 0.0:
        props["sample_rate"] = float(rate)
    elif ruler is None:
        # No rate: clock time is meaningless, so the x axis reads in counts.
        props["ruler"] = "samples"
    props = {k: v for k, v in props.items() if v is not None}
    spilled = None
    if len(samples) <= guidef.INLINE_MAX:
        widget = guidef.plot(id=widget_id, data=[float(x) for x in samples],
                             navigable=True, **props)
    else:
        # The bulk path's one implementation, shared with `guidef.Source`: the
        # samples spill to a temp raw-f32 file the host reads, removed when the
        # window goes.
        spilled = guidef.spill(samples)
        widget = guidef.plot(id=widget_id, path=spilled,
                             navigable=True, **props)
    if h is None:
        h = 260 if chans <= 1 else 160 + 140 * chans
    tree = guidef.window(widget, title=title or label or "plot", w=w, h=h)
    window_id = host.open(tree)
    if spilled is not None:
        host._spilled[int(window_id)] = spilled
    return PlotWindow(host, window_id, widget_id)


class PatchWindow(ViewWindow):
    """One open patcher window -- a def's **structure** (not its sound): its GUI
    ``host``, the window ``id`` and the `patch` widget's id::

        win = my_graphdef.plot_def()
        win.close()
    """

    def set(self, **props):
        """Live-set the patch widget's props (``label``, ``boxes``, ``cords``...)
        via ``/gui_set``."""
        self.host.set(self.widget_id, **props)
        return self

    def __repr__(self):
        return f"PatchWindow(id={self.id})"


def _open_patch_view(model, *, label=None, w: int = 1000, h: int = 700,
                     title=None, host=None) -> PatchWindow:
    """Open a `clausters.defs.GraphPatch` or `clausters.defs.DefPatch` as a
    directed `patch` view in its own window on the ambient GUI host -- the
    structure opener behind the `plot_def` methods. One window per call, the
    `plot` posture: the patch sits in a `scroll` workspace (pan/zoom), no audio
    server involved. The **host lays the boxes out** and sizes the scrollable
    canvas from the graph's own extent (never below the window), so the model
    carries no geometry: a small graph centres in the window, a large one fills
    the content and pans."""
    host = host if host is not None else _ambient_host()
    from .gui import guidef

    widget_id = host.alloc_id()
    view = guidef.patch(id=widget_id, **model.to_widget(), label=label)
    workspace = guidef.scroll(view, id=host.alloc_id())
    tree = guidef.window(workspace, title=title or label or "patch", w=w, h=h)
    window_id = host.open(tree)
    return PatchWindow(host, window_id, widget_id)


# ---- dispatch: turning the object into interleaved samples ----

def _resolve(obj, *, dur, controls, defs, n, sample_rate, channels):
    """Resolves ``obj`` to ``(samples, channels, sample_rate, label,
    values)``: interleaved floats; ``sample_rate`` 0 marks an index
    (sequence) axis, and ``values`` samples that are not audio."""
    from .defs.asdef import as_def, expr_channels
    from .defs.buffer import Buffer
    from .defs.expr import Expr
    from .defs.faustdef import FaustDef
    from .defs.graphdef import GraphDef
    from .defs.synthdef import SynthDef
    from .defs.ugens import Bpf, Env

    if isinstance(obj, Env):
        return (*_render_env(obj, sample_rate), True)
    if isinstance(obj, Bpf):
        return (*_render_env(obj.to_env(), sample_rate), True)
    if isinstance(obj, Expr):
        # A bare expression: the same ephemeral-def coercion play uses. Plot
        # configures its render for what is being looked at, so the expression
        # is as wide as it writes -- `expr_channels` is the one place that
        # knows (a channel list's non-sinks, a Box's own arity, else one). An
        # expression that routes itself entirely (only sinks) says 0, and
        # there is nothing to infer: fall back to a stereo look.
        if channels is None:
            channels = expr_channels(obj) or 2
        samples = _render_def(as_def(obj), dur, controls, defs, sample_rate,
                              channels)
        return samples, channels, sample_rate, "expr", False
    if isinstance(obj, (SynthDef, FaustDef, GraphDef)):
        chans = channels if channels is not None else 2
        samples = _render_def(obj, dur, controls, defs, sample_rate, chans)
        return samples, chans, sample_rate, obj.name, False
    if isinstance(obj, Buffer):
        return (*_fetch_buffer(obj.bufnum, sample_rate), False)
    return (*_sequence(obj, n), True)


def _render_def(obj, dur, controls, defs, sample_rate, channels):
    """A def's offline samples -- `clausters.render.bounce_def`, the shared
    change of state (`render` delivers it, `plot` draws it)."""
    from .render import bounce_def

    return bounce_def(obj, dur, controls, defs, sample_rate, channels).samples


def _render_env(env, sample_rate):
    """Renders an `Env` through the engine's own ``EnvGen`` -- what you plot is
    what an ``EnvGen`` plays. A sustained envelope (``release_node``) has its
    gate closed at the sustain point, so the release segments show too."""
    from .defs import SynthDef, control, env_gen, out
    from .session import Session

    times = [float(t) for t in env.times]
    total = sum(times) or 1.0
    session = Session.nrt()
    server = session.server
    gate = control("gate", 1.0)
    sdef = SynthDef("_plot_env", out(0.0, env_gen(env, gate=gate)))
    sdef.send(server)
    node = Synth("_plot_env", server=server)
    release_node = getattr(env, "release_node", None)
    if release_node is not None:
        sustain_at = sum(times[: int(release_node)])
        server.send_bundle_after(sustain_at, ("/node_set", node.id, "gate", 0.0))
    server.send_bundle_after(total, ("/node_free", node.id))
    samples = session.render(sample_rate=sample_rate, channels=1).samples
    return samples, 1, sample_rate, "env"


def _fetch_buffer(bufnum, fallback_rate):
    """Fetches a buffer's interleaved samples and shape from the ambient live
    server (the running/default session's) -- the buffer-contents check."""
    from .base.main import main

    server = main.resolve_server(None)
    buf = Buffer(bufnum, server=server)
    buf.info()
    samples = buf.get_samples()
    rate = buf.sample_rate if buf.sample_rate > 0.0 else fallback_rate
    return samples, max(1, buf.channels), rate, f"buffer {bufnum}"


def _sequence(obj, n):
    """Reads an iterable of numbers (or of per-channel number lists,
    interleaved): **whole** when it has a length, which a list, a tuple or an
    ``array`` has, and up to ``n`` values when it may not end (a pattern, a
    stream). The rate is 0: the x axis reads in index counts and the value
    range auto-fits."""
    if isinstance(obj, (list, tuple)) and obj and _is_sequence(obj[0]):
        chans = [_read(ch, n) for ch in obj]
        frames = min(len(c) for c in chans)
        interleaved = [c[f] for f in range(frames) for c in chans]
        return interleaved, len(chans), 0.0, "sequence"
    return _read(obj, n), 1, 0.0, "sequence"


def _read(obj, n) -> list:
    """The values of ``obj``: all of them when it has a length, else the first
    ``n``, since only something that may not end needs a bound."""
    if isinstance(obj, Sized):
        return [float(x) for x in obj]
    return [float(x) for x in itertools.islice(iter(obj), n)]


def _is_sequence(x) -> bool:
    """A per-channel row: iterable but not a plain number."""
    if isinstance(x, (int, float)):
        return False
    try:
        iter(x)
        return True
    except TypeError:
        return False


# ---- the ambient GUI host ----

def _ambient_host(server=None):
    """The GUI host the ambient visual verbs open windows on: one registered
    through `clausters.gui.set_ambient_host` if there is one, else the current
    (else default) session's `gui` host when one is already up, else a
    standalone host booted once and owned by this module -- or, where the
    environment names a host (an editor's, `clausters.gui.host.named_host`),
    that one attached to.

    A registered host wins outright, ``server`` included: it is a front this
    module cannot boot, reconnect or point elsewhere (that is the whole reason
    it was registered), so its client leg is whoever registered it's business.

    ``server`` is the audio server the caller needs the host to be a client
    of -- `clausters.scope` passes the resolved live server so the owned host
    boots with its address and shared-memory segment (the tap/bus read path);
    `plot` passes nothing (plot data rides files, no client leg). An
    owned host booted leg-less is **pointed at** ``server`` when a leg is
    first needed (``/gui_server``, as a host attached to is), and keeps
    every window open on it: an application opened before a `scope` is
    still there after it."""
    global _own_host, _own_host_server
    from .base.main import main, default_session
    from .gui import ambient_host

    registered = ambient_host()
    if registered is not None:
        return registered
    for session in (main.current_session, default_session):
        gui = getattr(session, "_gui", None)
        if gui is not None:
            return gui
    if _own_host is not None and (server is None or server is _own_host_server):
        return _own_host
    addr = None if server is None else f"{server.target.host}:{server.target.port}"
    if _own_host is not None:
        # The owned host lacks the client leg this call needs (or points at
        # another server): pointed at `server`, as a host attached to is, and
        # kept: the windows on it, an application's among them, stay open.
        _own_host.server(addr, shm=server.shm, id_share=server.split_share())
        _own_host_server = server
        return _own_host
    from .gui import GuiHost
    from .gui.host import NAMED_HOST_TIMEOUT, named_host

    named = named_host()
    if named is not None:
        # the host the environment names (an editor's): attached to, and
        # pointed at the server, never booted
        _own_host = GuiHost(host=named[0], port=named[1]).attach(
            timeout=NAMED_HOST_TIMEOUT, adopt_ambient=False)
        if server is not None:
            _own_host.server(addr, shm=server.shm, id_share=server.split_share())
    elif server is None:
        _own_host = GuiHost().boot(server=None, adopt_ambient=False)
    else:
        _own_host = GuiHost().boot(server=addr, shm=server.shm,
                                   adopt_ambient=False)
    _own_host_server = server
    return _own_host

