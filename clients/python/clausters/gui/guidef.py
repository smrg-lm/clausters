"""Building GuiDefs the way defs are built.

A GuiDef is the GUI analogue of a ``SynthDef``/``GraphDef``: a tree of
``{id, type, ...props, children}`` nodes serialized to JSON and carried inside
one OSC argument. These helpers compose that tree as plain ``dict``s -- they are
**host-agnostic**, just like building a ``SynthDef`` is server-agnostic; only
`clausters.gui.host.GuiHost` knows how to send one. The root node carries no
``id`` (it comes from the ``/gui_def <id>`` argument); every child carries an
integer id on the wire, but a script never has to write one.

**What a `type` names is the model, not a widget.** A GuiDef has three kinds of
node: a **container** owning 0, 1 or 2 axes (`layout`, `plane`, `field`, and
the `window` root), an **element** drawn against those axes (`signal`, `notes`,
`curve`, `score`, `keys`, `nodes`, `meter`, `canvas`, `label`), and a
**control**, which is an element with a value and no axis (`slider`, `knob`,
`number`, `button`, `toggle`, `text`, `choice`). The chrome of an axis -- its
ruler, its navigation window, the selection, the playhead, the value range --
belongs to the **container's** ``axes``, not to each element drawn against it.

The builders named after widgets (`panel`, `stack`, `scroll`, `waveform`,
`plot`, `scope`, `timeruler`, ...) are **shortcuts**: each builds a model
node with the props of one common case, and takes its axis chrome as flat
keywords (``ruler=``, ``link=``, ``min=``) which it packs into the pair for
you. `layout`, `plane` and `signal` are the general builders beside them, for
the cases no shortcut names -- a plane that is neither a scroll view nor a
patcher, a presentation over a source the shortcuts do not pair. A `field` is
only a free-standing ruler, so it has no general builder: `timeruler` writes
one, and `node` writes any other.

**Address a widget by name, not by id.** Pass ``name="cutoff"`` to any builder
and `GuiHost.open` hands back a window handle you index by that name --
``win["cutoff"].set(value=...)``, ``win["cutoff"].on_event(fn)``. The name is a
**client-only** key: it labels the widget for the ``name -> handle`` map and is
stripped from the JSON, so it never rides the wire. Unlike the assigned id
(which recycles across redraws), a name is stable, which is what an edit-back or
a live `set` addresses against.

**The id is a keyword argument on every builder, and never the first one.** The
positional slot belongs to what the widget is made of -- a container's children
(``panel(knob(), slider())``), a label's text (``label("hello")``), a meter's
bus (``meter(4)``), a choice's options -- so an ordinary tree mentions no ids at
all. `GuiHost.open` / `GuiHost.define` then assigns each widget a fresh
host-unique id **in the document it sends**, leaving the tree you wrote as you
wrote it. An id names a live widget, so it belongs to the instance `open` hands
back, not to the definition: the way to a widget is its ``name`` through that
handle (``win["cutoff"]``), and one tree opens as many times as you like.

Passing ``id=`` explicitly stays supported for the cases that need a fixed
number (small ints are fine -- the host client allocates from 1000 up, so hand
ids below 1000 never collide with assigned ones). **Widget ids live in one
namespace per host**, across *all* windows, like the server's node ids: two
windows must not reuse an id, which is the bookkeeping the assigned ids and the
names exist to spare you.

The int/float distinction is the user's to make and is preserved end to end:
write ``480`` for an integer property and ``480.0`` for a float -- ``json.dumps``
keeps them apart in the JSON text and the host's serde parse keeps them apart on
the wire (ids stay integers, control values stay floats).

**Every widget takes the generic place props**, applied by the container's
layout (all optional, all live via ``set``). A length is a number of
**logical** pixels, or the name of a size role of the host's table
(``h="button_h"``), or a list of names, which is their sum: a number is yours,
and a role follows the density and the sizes in force:

- ``w``/``h`` -- a fixed main-axis size in a ``row``/``col`` (``w`` in a row,
  ``h`` in a col); in ``free``, the widget's size.
- ``weight`` -- the share of the leftover a child takes in a ``row``/``col``,
  and the way to stretch a control past the size it asks for.
- ``x``/``y`` -- the position inside a ``free`` container; a free child with
  none of these props overlays the whole container area.
- ``max_w``/``max_h`` -- the most the widget takes of the room it is given,
  and ``anchor`` -- where it then stands in its cell: ``"center"`` (the
  default), ``"top"``, ``"bottom"``, ``"left"``, ``"right"``,
  ``"top_left"``, ``"top_right"``, ``"bottom_left"``, ``"bottom_right"``.
- ``min_w``/``min_h`` -- a floor larger than the widget's own.
- ``shown`` -- off, the widget takes no room at all: its container leaves it
  out, with the gap beside it, and it is neither drawn nor hit. On by
  default; a status line with nothing to say yet starts off.

A ``row``/``col`` resolves its main axis in **one order**: a fixed ``w``/``h``,
else an explicit ``weight``, else the widget's **natural size** -- how big that
kind of widget wants to be, which the host knows -- else a share of the
leftover at weight 1. The cross axis fills, as a ``grid`` cell does, unless a
maximum keeps the widget smaller. So a control (a ``button``,
a ``knob``, a single-line ``text``, a ``label``) stacked in a ``col`` is one
control-high row rather than half the window, while views (a ``waveform``, a
``pianoroll``) have no natural size and split the rest between them.

**No widget is placed under its floor** -- the smallest size it still reads
at (a control's box one line high, a caption cut to an ellipsis, a knob's
disc and number, a slider's grip and some travel, a number's widest value).
A container's floor is its children's, a declared ``w``/``h`` or a maximum
under the floor resolves to it, and a window's floor is the smallest the
window can be made.

A **container** is one of those views -- it takes what it is given -- unless it
carries ``hug``, and then it wants exactly what it holds: a ``row`` adds its
children up along its axis and takes the tallest of them across it, a ``col``
the other way round, a ``grid`` counts its cells. That is how a strip of
controls under a work surface says how tall it is without anybody computing a
number: ``panel(choice(...), toggle(...), layout="row", hug=True)``. The question
reaches the whole subtree under it, so a plain panel nested inside a hugging one
is measured too; an axis a child leaves elastic (a plane, a lane, a heavy view)
is one the container hands back to the layout.

What a size may read is fixed by **where the value is resolved**: a prop that
settles when you build or ``set`` it (a label's text, a choice's options) may size
a container that hugs, and a *value* -- a number being turned, a field being
typed into, a scope's samples -- never sizes anything, so no stream of values
ever moves a layout. Outside a ``hug`` nothing reads the content at all.

Those numbers are **logical**, not the screen's: the host multiplies every
declared length (and ``text_size``, a glyph scale) by the display's own scale,
one number per window, resolved when the scale changes and never per frame. So a
``h=28`` strip looks like a 28-pixel strip everywhere, and a script never asks
what it is running on. The one exception is a ``scroll`` workspace's content
plane -- its ``content_w``/``content_h``, its ``view_x``/``view_y`` and its
children's place props are content units, physical pixels on the plane, because
the plane carries a zoom of its own.

Containers (``window``/``panel``/``scroll``) additionally take ``margin`` (the
inset before their children, default 6), ``gap`` (between children, default 6)
and ``cols`` (a fixed ``grid`` column count; default near-square);
``window``/``panel``/``stack`` also take ``hug``. A
fixed-height menu bar over a weighted content area over a fixed status bar --
the application shell -- is just ``window(bar(h=28), content(), status(h=20),
layout="col")``.

When the content does not fit its container, `scroll` is the container that
pans and zooms: its children live in a **virtual content area** seen through a
2D window, and the constrained forms (a vertical scroll view, a horizontal
strip) are that same widget configured down.

**Every widget also takes the style props**, both live via ``set``:

- ``color`` -- one ``"#rrggbb[aa]"``, or the name of a theme role
  (``"series_2"``), which follows the theme, that re-seeds the roles carrying the
  widget's function: the accent family (a slider's handle and fill, a button
  face, a meter's bar), the trace, the first series color of a multichannel
  view, a clip's body. An empty string clears it.
- ``theme`` -- on a container (`window`/`panel`/`scroll`), a partial
  color-role table (``{"role": "#rrggbb[aa]"}``, the same shape as the host's
  TOML style file) overlaying the parent's theme for the whole subtree -- a
  **theme group**, recursive by construction. On a window root it persists
  with a named def. An empty table clears the group.
- ``opacity`` -- how opaque the widget draws, ``0.0``-``1.0``. Like ``theme`` it
  is a **group's** property: it multiplies down the whole subtree, so a control
  inside a panel at ``0.5`` that is itself at ``0.5`` draws at ``0.25``. A
  negative number clears it. It fades the flat drawing -- the chrome, the
  controls and the text; a heavy view's picture (a waveform's trace, a
  spectrogram's texture, a ``canvas`` shader) is drawn by its own pipeline and
  keeps its own.
- ``radius`` -- the corner radius of the boxes this widget draws, in logical
  pixels. Unlike ``opacity`` it applies to the widget alone: a rounded panel
  says nothing about the controls in it. Each box clamps it to half its shorter
  side, so a widget's own frame rounds while the hairlines inside it (a
  divider, a tick, a track edge) keep their shape. A negative number clears it.

**Every widget also takes what a hand reads off it**, all live via ``set``:

- ``enabled`` -- ``False`` takes the widget out of the hand's reach: it draws in
  quieter roles, takes no press and is no stop on the tab ring. On a container
  it disables the whole subtree.
- ``tip`` -- a short text shown over the widget once the pointer has rested
  on it. It goes when the pointer leaves, on a press and on a key. On a
  button that performs a ``verb`` the host adds the key bound to that verb
  after the text, so a tip never states a key itself.
- ``shortcut`` -- the verb whose key the tip shows, for a widget a key presses
  that is no tool: a ``toggle`` that latches a state, a button read by its
  click. The host performs nothing for it; it only reads the key.
- ``context`` -- a `menu` the secondary button (or a press held still) opens
  at the pointer. The nearest ancestor that carries one answers, so a
  container's context menu serves everything inside it that has none.
- ``takes`` -- what the widget takes when it is dragged over it, anywhere
  over it: ``{"kind": "files", "filter": ["wav", "flac"]}`` takes files with
  those extensions (every file with no ``filter``), ``"except"`` names
  extensions none of them may have, and a list of such objects takes several
  kinds. The host marks the widget while something it
  takes is over it and reports ``("dropped", kind, items, None)`` when it is
  let go there, the items as JSON (for files, a list of paths). An element
  that takes a carry with a place of its own (a multitrack's tracks, a file
  tree's folders, a code editor's text) answers first. A window's ``takes``
  is also read over the tabs of the dock's panel that shows it: the gap where
  a tab would open is marked, and the place reported is ``{"tab": i}``, the
  gap's index among the panel's tabs.
- ``remember`` -- inside a window that names a key, the name this widget's
  state is kept under: ``"name"``, or ``{"name": ..., "with": "document"}``
  for a state its window's owner keeps with the document (``"application"``,
  kept by the host for every document, is the default). What is kept is
  what the element declares of its state and what every widget has (a
  view's zoom and scroll, a scroll's view, a panel's fold, a divider's
  size), restored as a set restores it the next time the window is defined.

**A menu is a tree of entries, and a prop.** `menu` builds the tree and three
props carry it: ``menu=`` on a `view` is the window's **menu bar**, ``menu=`` on
a `button` is the list that opens under it, and ``context=`` on any widget is
its context menu. A pick reports the entry's **verb** from the widget that
carries the menu, as the payload ``("menu", verb)`` -- with the new state after
it for an entry that holds one::

    bar = menu(entry("File", menu=menu(entry("Open", "open"), "-",
                                       entry("Loop", "loop", checked=False))),
               entry("Help", "help"))
    win = view(work, menu=bar).open()
    win.on_event(lambda tag, verb, *state: print(verb, state))

**A container also declares its gestures.** Panning, sweeping a selection and
locating the transport belong to the coordinate system a container gives its
contents, not to what is drawn in it -- which is why Shift+drag pans the same
way over a ``waveform``, a ``multitrack``, a ``pianoroll`` and a ``timeruler``.
A ``gestures`` prop replaces that mapping, keyed by modifier (``drag``
for the plain drag, ``shift``, ``ctrl``, ``alt``), each value an ordered plan
of steps: ``element`` (hand the press to whatever is under the cursor -- a clip,
a note, a box -- which may decline), ``pan``, ``select`` (sweep the time span),
``marquee`` (sweep the objects a rectangle covers -- a lane's clips, a patcher's
boxes -- and no span), ``select_box`` (the same sweep restricted to the band of
values it covered -- a rectangle, which declines where the picture measures only
time), ``sample`` (grab the sample under the pointer and drag it vertically,
declining below the zoom that draws each one as a disc), ``draw`` (write the
value under the pointer over every sample a stroke passes, refused out loud
until the samples are drawn one by one), ``lasso`` (a line drawn free-hand
that selects the cells inside it), ``brush`` (a stroke over a time-frequency
picture, which reports the cells it passed over and selects nothing),
``locate``, ``none``::

    waveform(data=take, gestures={"drag": "pan", "shift": "select"})
    waveform(data=take, gestures={"drag": "select", "ctrl": "select_box select"})

A plan that consumes nothing falls outward to the container around it. The
defaults are per kind (``{"drag": "element marquee", "shift": "pan"}`` on a
lane, ``{"drag": "select", "shift": "pan"}`` on the heavy views), a table names
only what it changes, and a press on a view's vertical strip always pans that
axis. Live via ``set`` (as JSON, the ``theme`` convention).
"""

import atexit
import json
from collections.abc import Sequence
from typing import Union

from ..base.bulk import samples_to_blob as _samples_to_blob
from ..defs.ugens import env_to_points, points_to_env  # re-exported; the Env <-> Bpf seam
from .param import Param, param

#: A length a def says: a number of logical pixels, the name of a size role of
#: the host's table (`"button_h"`), or several names, which is their sum.
Length = Union[float, str, Sequence[str]]

#: The size a text is written at: a glyph scale, or the name of a text role of
#: the host's table (`"caption_scale"`).
TextSize = Union[float, str]

__all__ = [
    "Length",
    "TextSize",
    "page_json",
    "score_view",
    "View",
    "Source",
    "source",
    "node",
    "view",
    "window",
    "layout",
    "dock",
    "plane",
    "signal",
    "curve",
    "nodes",
    "keys",
    "panel",
    "pane",
    "scroll",
    "stack",
    "label",
    "knob",
    "slider",
    "number",
    "overview",
    "button",
    "toggle",
    "text",
    "choice",
    "entry",
    "menu",
    "ICON",
    "separator",
    "progress",
    "post",
    "code",
    "docs",
    "tabs",
    "pager",
    "toolbar",
    "dialog",
    "row",
    "table",
    "files",
    "path_bar",
    "file_dialog",
    "waveform",
    "spectrogram",
    "piano",
    "meter",
    "scope",
    "phasescope",
    "spectrum",
    "nodetree",
    "bpf",
    "env_to_points",
    "points_to_env",
    "plot",
    "score",
    "timeruler",
    "valueruler",
    "patch",
    "canvas",
    "to_json",
    "CHOICE_VIEWS",
    "INLINE_MAX",
    "KEEP",
    "SCORE_PAGE",
    "SOURCE_PROPS",
    "STRUCTURE_PROPS",
    "peaks_cache_empty_file",
    "peaks_cache_stream_file",
    "peaks_cache_update_file",
    "samples_to_blob",
    "samples_to_file",
    "peaks_cache_file",
    "spectrogram_cache_file",
]


# ------------------------------------------------------------------ the object
#
# `View`: a GUI node as an object -- the AST a client builds and then opens.
#
# A `clausters.gui.guidef` builder used to return a bare ``dict``, which is why
# the *host* had to be the subject of the sentence (``host.open(tree)``) while
# every other resource is its own subject (``synthdef.send(server)``,
# ``clausters.plot(obj)``). A `View` closes that asymmetry: it is the GUI's
# counterpart of a `clausters.defs.SynthDef` -- a tree a program composes and
# sends, not a live widget. The live widget is what `View.open` gives back.
#
# `View` **is a ``dict``**, so the document it serializes is byte-identical to the
# one the builders always produced and nothing on the wire, in the host or in
# `to_json` changes. What it adds is behaviour: name lookup over the tree it
# carries, `to_json`, and `open`.
#
# **A name is the client's index, not an id.** The host never reads a widget's
# ``name`` -- `clausters.gui.guidef.to_json` strips it before the document goes out
# -- so ``view.find("cutoff")`` and ``win["cutoff"]`` are tables this client builds
# by walking the tree. Two rules follow, and both are enforced here:
#
# - **A duplicate name in one view is an error**, raised while the tree is being
#   built rather than silently resolving to whichever widget came last. A shadowed
#   widget still draws, so a silent last-wins leaves something on screen that no
#   name reaches.
# - **A nested view scopes its names.** A ``window``-typed node inside another
#   tree is a sub-view: its names stay its own, so ``osc1`` and ``osc2`` can both
#   hold a ``freq`` and neither reaches out. The sub-view is found by *its* name,
#   and the lookup continues inside it (``v.find("osc1").find("freq")``).


#: The node types that open a scope: a view of this type nested in another tree
#: keeps its names to itself. Today the wire has one such type; `view()` is its
#: client-side spelling.
_SCOPES = ("window",)


class View(dict):
    """One node of a GuiDef tree: a ``dict`` that also knows how to be opened.

    Built by the `clausters.gui.guidef` builders, never directly -- ``knob(...)``,
    ``layout(a, b)`` and ``window(...)`` all return one. Composition is nesting,
    exactly as before::

        v = window(layout(knob(name="freq"), slider(name="amp"), flow="col"))
        v.find("freq")["min"] = 110.0     # still a plain dict underneath
        w = v.open()                      # a live window
        w["freq"].set(value=440.0)

    ``v["type"]`` is the dict key, as it has always been; the *name* index is
    `find` / `names`, which keeps the two addressings from colliding on one
    bracket. On the live side the bracket is the name (``w["freq"]``), because a
    `clausters.gui.handle.WindowHandle` has no document to index.
    """

    __slots__ = ("_scope", "_sources", "_control", "_params")

    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        #: the `Source` objects feeding this node's props, so opening it can
        #: tell each which live widget draws it. Client-side only.
        self._sources: list = []
        #: the def control this widget was built from (`knob(freq)`), so
        #: `clausters.gui.handle.WindowHandle.bind` knows what it drives.
        #: Client-side only; the name is all that reaches the wire.
        self._control = None
        #: the parameters that are this view's own (`tabs`' page): each place
        #: it opens in has its copy of them. Client-side only.
        self._params: list = []
        #: ``name -> View`` for this view's own scope, built once at
        #: construction from the children's already-built scopes -- so composing
        #: a tree costs one pass over each node, not one per lookup.
        self._scope = _scope_of(self)

    # ---- the name index ----

    @property
    def type(self) -> str:
        """The node's widget type (its ``"type"`` key)."""
        return self["type"]

    @property
    def name(self):
        """The node's own name, or ``None`` -- the client-side label `find`
        resolves and the host never sees."""
        return self.get("name")

    def names(self) -> list:
        """The names reachable in this view's scope, in tree order. A nested
        view contributes its own name, not the names inside it."""
        return list(self._scope)

    def find(self, name: str) -> "View":
        """The named widget in this view's scope.

        Raises `KeyError` if nothing carries that name here -- including when the
        name is inside a nested view, which is a scope of its own::

            v.find("osc1").find("freq")

        """
        try:
            return self._scope[name]
        except KeyError:
            raise KeyError(
                f"no widget named {name!r} in this view "
                f"(names here: {', '.join(self.names()) or 'none'})") from None

    def __contains__(self, key) -> bool:
        # `key in view` keeps its dict meaning; use `name in view.names()` for
        # the index, so a props check never silently answers about a name.
        return super().__contains__(key)

    # ---- the document ----

    def to_json(self) -> str:
        """This view as the GuiDef document ``/gui_def`` takes (names stripped)."""
        from .guidef import to_json

        return to_json(self)

    # ---- opening ----

    def open(self, *blobs: bytes, id: "int | None" = None, host=None):
        """Open this view on a GUI host and return its
        `clausters.gui.handle.WindowHandle`.

        The resource is the subject: ``window(...).open()`` rather than
        ``host.open(window(...))``. ``host`` follows the ambient rule every other
        visual verb follows (`clausters.plot`, `clausters.scope`) -- the one
        registered with `clausters.gui.set_ambient_host`, else the current or
        default session's `gui` host, else a standalone host booted and owned by
        the ambient layer. Trailing ``blobs`` and an explicit ``id`` ride through
        to `clausters.gui.host.GuiHost.open` unchanged.

        **Leaving ``host`` out means the ambient one, always.** A program that
        holds a second handle which did not become the ambient one -- an
        ``attach(adopt_ambient=False)``, a host of its own -- names it here:
        nothing can tell which handle a window was meant for, and a window
        opened on the wrong one draws and answers like any other, with ids out
        of the other handle's share.
        """
        if host is None:
            from ..plot import _ambient_host

            host = _ambient_host()
        return host.open(self, *blobs, id=id)

    def __repr__(self) -> str:
        name = self.get("name")
        label = f" {name!r}" if name else ""
        kids = self.get("children") or ()
        count = f", {len(kids)} children" if kids else ""
        return f"<View {self.get('type', '?')}{label}{count}>"


def _scope_of(node: dict) -> dict:
    """``name -> View`` for one node's scope: every named descendant, stopping
    the descent at a nested view (which is registered by its own name and keeps
    the names inside it).

    The node's *own* name is not in its scope -- a view is not found inside
    itself; it is found in the scope of whatever contains it.
    """
    scope: dict = {}
    for child in node.get("children") or ():
        name = child.get("name")
        inner = child._scope if isinstance(child, View) else _scope_of(child)
        if isinstance(name, str) and name:
            _claim(scope, name, child)
        if child.get("type") in _SCOPES:
            continue                      # a nested view keeps its names
        for inner_name, inner_node in inner.items():
            _claim(scope, inner_name, inner_node)
    return scope


def _claim(scope: dict, name: str, node):
    """Record ``name -> node``, refusing a name already taken in this scope."""
    if name in scope:
        raise ValueError(
            f"duplicate widget name {name!r} in one view -- a name is how this "
            "client addresses a widget, so two widgets cannot share one. Rename "
            "one, or put them in nested views, which scope their names.")
    scope[name] = node


# ------------------------------------------------------------------ the source


#: Inline ``data`` ceiling: at most this many floats ride the GuiDef JSON.
#: Anything longer spills to a temp raw-``f32`` file the host reads -- the bulk
#: path, where the samples never touch OSC. The same number `clausters.plot`
#: has always used, now in one place.
INLINE_MAX = 2048

#: Temp sample files this module spilled, removed at interpreter exit.
_tmp_files: list[str] = []


def spill(samples) -> str:
    """Write `samples` to a temp raw little-endian ``f32`` file and return its
    path, remembering it so it is removed when the interpreter exits, or when
    `unspill` says nothing draws it any more.

    The bulk path's one implementation: `Source` and `clausters.plot` both take
    it, so "how large data reaches the host" is decided once.
    """
    import os
    import tempfile

    fd, path = tempfile.mkstemp(prefix="clausters_gui_", suffix=".f32")
    os.close(fd)
    samples_to_file(samples, path)
    _tmp_files.append(path)
    return path


def unspill(path: str):
    """Remove a file `spill` wrote, once nothing draws it."""
    import os

    if path not in _tmp_files:
        return
    try:
        os.remove(path)
    except FileNotFoundError:
        pass
    except OSError:
        return  # held open still: it goes when the interpreter exits
    _tmp_files.remove(path)


@atexit.register
def _remove_spilled():
    for path in list(_tmp_files):
        unspill(path)


class Source:
    """The payload a view draws, as something you hold -- and can change.

    A widget's heavy props are the ones that carry a **payload rather than a
    scalar**, and there are two families of them. The samples of a signal view,
    which the wire spells several ways -- ``data`` (a small list inline in the
    JSON), ``blob`` (an index into the message's trailing binary arguments),
    ``path`` (a raw-f32 file), ``cache`` (a prebuilt peak pyramid),
    ``buffer`` (a server buffer number) -- where which one is right is a question
    about **size and where the samples already are**, not about what you are
    drawing, and ``blob=0`` in particular is a correspondence kept by hand
    between the widget and the ``open`` call that had better pass that blob
    first. And the **structures**: a curve's ``points``, a roll's ``notes`` and
    ``osc``, a patcher's ``boxes`` and ``cords``, a score's ``display_list`` --
    each of which rides in its own prop and has exactly one way to travel.

    A `Source` answers it for you and stays addressable::

        sig = source(samples)
        v = view(waveform(name="wave", data=sig), title="a take")
        win = v.open()

        sig.set(other_samples)     # the definition and every open view follow

        env = source(points=[(0.0, 0.0), (1.0, 1.0, "exp")])
        view(bpf(points=env)).open()
        env.set([(0.0, 1.0), (1.0, 0.0)])          # the same, for a structure

    It is the same relation a `clausters.defs.control` has with a knob: the
    entry point named once, and referred to instead of copied. Pass it to the
    prop that names the input you mean; the object decides how it travels, so
    the view never mentions a carrier.

    One source in two views is **one payload and two references** -- which is
    what makes the blobs interchangeable, said by the program rather than by
    convention.

    **The carrier is decided once**, when the source is made. For samples it is
    decided from what it first holds: a short list stays inline, a long one
    spills to a temp raw-f32 file that the source keeps for its life; `set` then
    writes through that same carrier, because a widget already on screen was
    built around it -- inline samples are replaced with a ``/gui_set data``, and
    a file is **rewritten in place** and re-read with a ``/gui_set reload``,
    which is the host's own pair of doors for "the samples are now these" and
    "they are where they were, and they moved". For a structure the carrier is
    the **prop itself**: it is normalized to its flat wire form on the way into
    a definition and on the way out of `set`, which sends the whole list (or the
    engraved page) through the ``/gui_set`` door that prop already has.
    """

    __slots__ = ("_carrier", "_value", "_props", "_bound", "_live", "_structure")

    def __init__(self, samples=None, *, buffer: "int | None" = None,
                 path: "str | None" = None, cache: "str | None" = None,
                 points=None, notes=None, osc=None, boxes=None, cords=None,
                 display_list: "dict | None" = None,
                 channels: "int | None" = None, sample_rate: "float | None" = None,
                 base_bucket: "int | None" = None):
        held = _drop_none(points=points, notes=notes, osc=osc, boxes=boxes,
                          cords=cords, display_list=display_list)
        given = [x for x in (samples, buffer, path, cache) if x is not None]
        if len(given) + len(held) != 1:
            raise TypeError(
                "a source names its payload exactly one way: an iterable of "
                "floats (or buffer=/path=/cache= for samples that already live "
                "somewhere the host can reach), or one of "
                f"{'=/'.join(STRUCTURE_PROPS)}= for a structure that rides in "
                "its own prop")
        #: the fixed props every carrier carries alongside the samples.
        self._props = _drop_none(channels=channels, sample_rate=sample_rate,
                                 base_bucket=base_bucket)
        #: whether the payload is a structure (which rides in a prop of its
        #: own) rather than samples (which choose among carriers).
        self._structure = bool(held)
        if self._structure and self._props:
            raise TypeError(
                "channels/sample_rate/base_bucket describe samples, and this "
                f"source carries a {next(iter(held))} structure")
        #: ``(node, prop)`` for every node this source was placed in -- the
        #: definitions it feeds, rewritten by `set` so a later `open` sends the
        #: payload it holds now.
        self._bound: list = []
        #: ``(host, widget_id)`` for every live widget drawing it, so `set`
        #: reaches what is already on screen. An entry leaves when the host
        #: recycles the widget.
        self._live: list = []
        if self._structure:
            (self._carrier, self._value), = held.items()
            self.props()  # normalized now, so a malformed structure is caught here
        elif buffer is not None:
            self._carrier, self._value = "buffer", int(buffer)
        elif path is not None:
            self._carrier, self._value = "path", str(path)
        elif cache is not None:
            self._carrier, self._value = "cache", str(cache)
        else:
            values = [float(x) for x in samples]
            if len(values) <= INLINE_MAX:
                self._carrier, self._value = "data", values
            else:
                self._carrier, self._value = "path", spill(values)

    @property
    def carrier(self) -> str:
        """How this payload travels: for samples ``"data"``, ``"path"``,
        ``"cache"`` or ``"buffer"``; for a structure the **prop itself**
        (``"points"``, ``"notes"``, ``"osc"``, ``"boxes"``, ``"cords"``,
        ``"display_list"``), which is the only way it can travel. Decided when
        the source is made and fixed for its life."""
        return self._carrier

    def props(self) -> dict:
        """The wire props this source expands to -- what a builder puts into the
        node in place of the prop it was passed as. A structure is normalized
        here, so a definition carries the same flat form it would have carried
        written out by hand."""
        if self._structure:
            return _STRUCTURES[self._carrier][0](self._value)
        return {self._carrier: self._value, **self._props}

    def slots(self) -> tuple:
        """The node keys this source's expansion occupies, so a rewrite clears
        exactly what the last one wrote -- the five carriers for samples (they
        are one slot spelled five ways), the prop's own keys for a structure."""
        if self._structure:
            return _STRUCTURES[self._carrier][1]
        return SOURCE_PROPS

    def set(self, payload) -> "Source":
        """Point this source at another payload: the **definitions** that hold
        it are rewritten, and every widget already drawing it is told to
        redraw.

        A view open twice is updated twice -- the payload belongs to the
        definition, so both instances follow; the per-instance door stays
        ``win["wave"].set(...)``.

        A **structure** always takes this: it is normalized the way its builder
        would have normalized it, and rides out through the ``/gui_set`` door
        its prop already has (a flat list as the JSON string a scalar-only wire
        needs, an engraved page as the whole ``display_list``). Of the sample
        carriers only the two that *hold* the samples take it. One that names a
        server buffer or a cache is a reference to samples somebody else owns:
        change them where they live and call `reload`.
        """
        if self._structure:
            self._value = payload
            props = self.props()
            for node, _ in self._bound:
                _rewrite_source(node, props, self.slots())
            live = self._live_props()
            for host, wid in list(self._live):
                host.set(wid, **live)
            return self
        samples = payload
        if self._carrier not in ("data", "path"):
            raise TypeError(
                f"this source names a {self._carrier}, which it does not own -- "
                "change the samples where they live and call reload()")
        values = [float(x) for x in samples]
        if self._carrier == "data":
            if len(values) > INLINE_MAX:
                raise ValueError(
                    f"{len(values)} samples do not fit the inline carrier this "
                    f"source was made with (at most {INLINE_MAX}). A source's "
                    "carrier is fixed when it is made, because a widget on "
                    "screen was built around it -- make this one from a long "
                    "list, or from a path=, so it spills from the start")
            self._value = values
            for node, _ in self._bound:
                _rewrite_source(node, self.props(), self.slots())
            for host, wid in list(self._live):
                host.set(wid, data=values)
            return self
        # A file: rewritten **where it is**, so every widget re-reads the same
        # path. `reload` is the host's door for exactly this.
        samples_to_file(values, self._value)
        for host, wid in list(self._live):
            host.set(wid, reload=1)
        return self

    def reload(self) -> "Source":
        """Tell every widget drawing this source to read it again -- the samples
        are where they were and they moved (a file rewritten from outside, a
        server buffer recorded into, a cache rebuilt)."""
        if self._structure:
            raise TypeError(
                f"a {self._carrier} source holds its own payload, so there is "
                "nowhere for it to have moved -- call set() with the structure "
                "it should draw now")
        for host, wid in list(self._live):
            host.set(wid, reload=1)
        return self

    def _live_props(self) -> dict:
        """What a ``/gui_set`` carries for this structure. The same props a
        definition takes, except for an engraved page: the wire spells the page
        as five props in a definition and as the one ``display_list`` live,
        which is the host's door for replacing a drawing in place."""
        if self._carrier == "display_list":
            # `props()` is already the drawing layers, which is exactly what a
            # live page replaces -- the client-side keys of a display list (its
            # `notes`) never ride the wire, here or in a definition.
            return {"display_list": self.props()}
        return self.props()

    def __repr__(self) -> str:
        held = self._value if self._carrier in ("path", "cache", "buffer") else len(self._value)
        return f"<Source {self._carrier}={held!r}, {len(self._live)} live>"


#: **The samples the host is already drawing**, as a ``data=`` argument: what a
#: redraw says in place of re-sending them.
#:
#: A ``/gui_def`` names every widget in the subtree it redraws, and a clip's
#: samples are the largest payload in the system -- so a lane redrawn because one
#: clip moved would carry every other clip's audio with it. ``data=KEEP`` names
#: that audio instead: the widget is described in full, its bulk is not, and the
#: host carries the run it is already holding onto the widget that kept its
#: identity (which is what a widget id naming what it draws is for).
#:
#: It is only ever an answer about a widget the host **has**. A def that says it
#: about one that is new names bulk nobody holds, and the host says so and draws
#: an empty picture rather than inventing one::
#:
#:     lane.set(clip(id=clip_id, offset=beat, dur=length, data=KEEP))
KEEP = "keep"


def _samples_arg(data):
    """A ``data=`` argument as it goes into the node: a `Source` and `KEEP` pass
    through untouched (`node` expands a source into its carrier), anything else
    is read into a list here."""
    if data is None or isinstance(data, Source) or data is KEEP:
        return data
    return list(data)


#: The sample prop names a `Source` may stand in for: the logical one
#: (``data``, "the samples") and the carriers themselves, so a tree written the
#: long way can adopt a source without moving the keyword. The **structure**
#: props it may stand in for are `STRUCTURE_PROPS`, declared with the
#: normalizers that give each one its wire form.
SOURCE_PROPS = ("data", "blob", "path", "cache", "buffer")


def _rewrite_source(node: dict, props: dict, slots):
    """Put ``props`` into ``node`` in place of the keys the source it belongs to
    occupies -- its `Source.slots`, not every key a source could ever write, so
    one heavy prop's source never clears another's."""
    for key in slots:
        node.pop(key, None)
    node.update(props)


def source(samples=None, *, buffer: "int | None" = None, path: "str | None" = None,
           cache: "str | None" = None, points=None, notes=None, osc=None,
           boxes=None, cords=None, display_list: "dict | None" = None,
           channels: "int | None" = None, sample_rate: "float | None" = None,
           base_bucket: "int | None" = None) -> Source:
    """The payload a view draws, as a `Source` -- held, referred to, and changed
    in place of being copied into a prop.

    For **samples**, give it an iterable of floats, or name samples that already
    live somewhere the host can reach: ``buffer=`` (a server buffer number),
    ``path=`` (a raw little-endian f32 file it reads) or ``cache=`` (a prebuilt
    peak pyramid, see `peaks_cache_file`). ``channels`` de-interleaves it,
    ``sample_rate`` gives the time ruler its unit and ``base_bucket`` sizes the
    peak pyramid.

    For a **structure**, name the prop it is: ``points=`` (a `bpf`'s
    break-points), ``notes=`` / ``osc=`` (a roll's notes and markers),
    ``boxes=`` / ``cords=`` (a patcher's boxes and wires) or ``display_list=``
    (an engraved `score` page). It takes the same form the builder's own keyword
    takes, is normalized the same way, and `Source.set` replaces it live::

        page = source(display_list=page_json(dl))
        view(score(display_list=page, editable=True)).open()
        page.set(page_json(dl))     # after applying an edit
    """
    return Source(samples, buffer=buffer, path=path, cache=cache, points=points,
                  notes=notes, osc=osc, boxes=boxes, cords=cords,
                  display_list=display_list, channels=channels,
                  sample_rate=sample_rate, base_bucket=base_bucket)


# ------------------------------------------------------------------- the nodes

def node(type: str, *, children=None, id: int | None = None, **props) -> View:
    """A generic widget node ``{id?, type, ...props, children?}``, as a `View`.

    The building block every other helper wraps. ``children`` is an iterable of
    nodes for a container and any other keyword is a property (kept verbatim, so
    its int/float type is preserved). ``id`` is keyword-only here as it is in
    every builder -- normally left out, so the host assigns one.

    The value is a `clausters.gui.guidef.View` -- a ``dict`` subclass, so the
    document is exactly what it always was, and the tree can also be looked up by
    name (`View.find`) and opened (`View.open`). Building it is where a
    **duplicate name** is caught: two widgets sharing one name in a single view
    raise here rather than shadowing each other silently.
    """
    out: dict = {"type": type}
    sources = {}
    for key in SOURCE_PROPS + STRUCTURE_PROPS:
        held = props.get(key)
        if isinstance(held, Source):
            sources[key] = held
            props.pop(key)
    for key, value in props.items():
        if isinstance(value, Source):
            raise TypeError(
                f"{type}: a source names a view's payload, so it goes in a prop "
                f"that is one of {', '.join(SOURCE_PROPS + STRUCTURE_PROPS)} -- "
                f"not {key!r}")
    if id is not None:
        if not isinstance(id, int) or isinstance(id, bool):
            raise TypeError(
                f"widget id must be an int or None, got {id!r} -- omit the id "
                "to let GuiHost.open assign one")
        out["id"] = id
    out.update(props)
    if children:
        kids = list(children)
        for child in kids:
            if not isinstance(child, dict):
                raise TypeError(
                    f"{type}: a child must be a widget node, got {child!r} -- the "
                    "id is a keyword argument, so children come first: "
                    f"{type}(child, ..., id=...)")
        out["children"] = kids
    built = View(out)
    for key, held in sources.items():
        _rewrite_source(built, held.props(), held.slots())
        held._bound.append((built, key))
        built._sources.append(held)
    return built


# --------------------------------------------------------------- the model
#
# A GuiDef names three kinds of thing: a **container** owning 0, 1 or 2 axes,
# an **element** drawn against them, and a **control**, which is an element
# with a value and no axis. The builders below name that model; the ones
# further down (`panel`, `waveform`, `timeruler`, ...) are shortcuts that build
# the same nodes with a familiar name and the props of one common case.


def _group(title, frame, collapsed, modal, split, pack=None, divide=None,
           ground=None) -> dict:
    """The props a container shows of itself, as the wire takes them."""
    out = _drop_none(title=title, ground=ground)
    for key, flag in (("frame", frame), ("collapsed", collapsed), ("modal", modal),
                      ("split", split), ("pack", pack), ("divide", divide)):
        if flag is not None:
            out[key] = 1 if flag else 0
    return out


def layout(*children, flow: str | None = None, index: int | None = None,
           margin: "Length | None" = None, gap: "Length | None" = None, cols: int | None = None,
           hug: bool | None = None, title: str | None = None, frame: bool | None = None,
           collapsed: bool | None = None, modal: bool | None = None,
           split: bool | None = None, pack: bool | None = None, divide: bool | None = None,
           ground: str | None = None,
           theme: dict | None = None, color: str | None = None,
           id: int | None = None, **props) -> View:
    """A container with **no axes**, arranging its children by ``flow``.

    ``flow`` is ``"row"``, ``"col"`` (the default), ``"grid"``, ``"free"`` -- or
    ``"stack"``, which shows **one child at a time**, the one ``index`` names,
    and lays out and draws none of the others. A stack is not a different
    container: it is this one with a selection instead of an arrangement, which
    is why `stack` is a shortcut rather than a type.

    ``margin`` insets the children, ``gap`` separates them, ``cols`` fixes the
    ``grid`` column count. ``hug`` sizes the container to its content instead
    of to the share its own container offers: a ``row`` adds its children up
    along its axis and takes the tallest across it, a ``col`` the other way
    round, a ``grid`` counts its cells. The question reaches the whole subtree,
    and an axis a child leaves elastic (a plane, a lane, a heavy view) is one
    the container hands back. ``theme`` (a partial ``{"role": "#rrggbb[aa]"}``
    table) makes it a **theme group** over its whole subtree; ``color``
    re-seeds the accent family for itself.

    What the container **shows of itself** is four more props. ``title`` puts a
    strip along its top naming it, and ``frame`` a line around it. ``collapsed``
    makes a titled group a **section**: a press on the strip folds it to the
    strip and unfolds it, reported as ``("collapsed", 1|0)`` -- leave it out for
    a group that does not fold. ``split``, on a ``row`` or a ``col``, makes the
    gap between two children a **divider** a drag moves: the two trade room, and
    on release the container reports ``("split", size, ...)``, one size per
    child. ``modal`` makes it a **dialog** (see `dialog`).

    ``pack``, on a ``row`` or a ``col``, makes each child take **what its
    content wants** along the strip -- a button as wide as what it says -- so
    only a child that names a ``weight`` shares what is left. Without it the
    children with no size of their own share the strip evenly, which is right
    for a row of work surfaces and wrong for a row of tools (see `toolbar`).

    ``divide``, on a ``col``, makes it a **list of rows**: a line between each
    two, every row at least a list row tall, and no gap of their own -- with
    ``frame``, the design system's bordered list.

    ``ground`` is **what the group stands on**, with all it holds: a role of
    the theme (``"field"``) or a color, its corners rounded, so a section
    reads apart from what is beside it.
    """
    extra = _drop_none(flow=flow, index=index, margin=margin, gap=gap, cols=cols,
                       theme=theme, color=color)
    if hug is not None:
        extra["hug"] = 1 if hug else 0
    extra.update(_group(title, frame, collapsed, modal, split, pack, divide, ground))
    return node("layout", id=id, children=children, **extra, **props)


def dock(*children, dock_fold_last: bool | None = None, id: int | None = None,
         **props) -> View:
    """A **dock** inside a window: the work and its **panels** beside it, laid
    out as the dock of the host lays out windows.

    The first child is the work: it has no bar, and it neither folds nor
    closes. Each other child is a panel, under a **bar** that says its
    ``title`` and carries a grip, a menu and a close mark: a hand drags the
    line between two parts to move it, drags a panel by its grip onto
    another's bar to join its tabs or near an edge of another to stand
    beside it, and nothing leaves the dock. What a panel says of itself is
    its own props:

    - ``title``: what its bar says;
    - ``panel``: its kind, ``"beside"`` (the default), which takes its place
      in the layout, or ``"band"``, which takes no room: shown over the work
      from its edge, the work keeping its size under it, as tall as what it
      shows until a hand drags its inner edge. A panel moves only among the
      places of its kind, and the bands of one edge are tabs of one panel;
    - ``side``: the side of the work it stands on at first, ``"right"`` (a
      band's default is ``"bottom"``), ``"left"``, ``"top"`` or
      ``"bottom"``; the panels of one side stand one after another across it;
    - ``w`` (beside the work) or ``h`` (above or under it): how long it is
      across its side the first time it is laid out, in logical pixels;
    - ``dock_fold``: its panel may fold to its bar;
    - ``closable``: off, it has no close mark;
    - ``shown``: off, it is hidden; on again, it stands where it stood. A
      close mark hides it and reports ``("shown", 0)`` from it;
    - ``remember``: the name it is known by when the window is composed
      again, which keeps where a hand left it.

    ``dock_fold_last`` lets the last open panel of a column fold too, the
    room under the bars left empty; by default it stays open. A window
    composed again keeps the arrangement a hand left.
    """
    extra = {}
    if dock_fold_last is not None:
        extra["dock_fold_last"] = 1 if dock_fold_last else 0
    return node("dock", id=id, children=children, **extra, **props)


def plane(*children, flow: str | None = None, axis: str | None = None,
          zoom: bool | None = None, content_w: float | None = None,
          content_h: float | None = None, view_x: float | None = None,
          view_y: float | None = None, view_zoom: float | None = None,
          bars: bool | None = None, hug: bool | None = None,
          boxes=None, cords=None, margin: "Length | None" = None, gap: "Length | None" = None,
          cols: int | None = None, theme: dict | None = None, color: str | None = None,
          id: int | None = None, **props) -> View:
    """A container with **two axes locked to one scale**: a pannable, zoomable
    plane in content units.

    The children lay out into a content area larger than the widget, seen
    through a window that pans and zooms. ``axis`` (``"both"``/``"x"``/``"y"``)
    and ``zoom`` constrain it -- a plain vertical scroll view is
    ``axis="y", zoom=False`` -- and ``view_x``/``view_y``/``view_zoom`` are the
    window itself. See `scroll` for the whole of it.

    A plane that **flows** its children (``flow="col"`` or ``"row"``) is as
    long as they are along the flow, so a list scrolls with no ``content_h``
    named -- which a column of folding sections could not name anyway. With
    ``hug`` it also asks for that length, as a container that hugs does, and
    scrolls only where there is no room for all of it (see `scroll`).

    With ``boxes`` and ``cords`` the plane is a **patcher**: the boxes are what
    it places and the cords are the wires between them, which is all `patch`
    ever added to a plane. See `patch` for their shape.
    """
    extra = _drop_none(flow=flow, axis=axis, content_w=content_w, content_h=content_h,
                       view_x=view_x, view_y=view_y, view_zoom=view_zoom,
                       boxes=_held(boxes, _flat_boxes),
                       cords=_held(cords, _flat_cords),
                       margin=margin, gap=gap, cols=cols, theme=theme, color=color)
    if zoom is not None:
        extra["zoom"] = 1 if zoom else 0
    if bars is not None:
        extra["bars"] = 1 if bars else 0
    if hug is not None:
        extra["hug"] = 1 if hug else 0
    return node("plane", id=id, children=children, **extra, **props)

def _channel_list(channels):
    """A list of channel indices (``folded``, ``edited``), or ``None`` for unset."""
    return None if channels is None else [int(c) for c in channels]


def signal(*, view: str | None = None, data=None, blob: int | None = None,
           buffer: int | None = None, segments: dict | None = None, path: str | None = None, cache: str | None = None,
           bus: int | None = None, rate: str | None = None, channels: int | None = None,
           retention: float | None = None,
           base_bucket: int | None = None, navigable: bool | None = None,
           selectable: bool | None = None, editable: bool | None = None,
           overlay: bool | None = None, folded=None, edited=None, layers=None, measure: str | None = None,
           fills: bool | None = None,
           loudness_target: float | None = None, loudness_scale: float | None = None,
           loudness_ruler: bool | None = None, loudness_stats: bool | None = None,
           at: float | None = None, dur: float | None = None,
           start: float | None = None, loop: bool | None = None,
           axes: dict | None = None, label: str | None = None,
           color: str | None = None, id: int | None = None, **props) -> View:
    """**Every view of a signal**, as the one element they are: a presentation
    of a source, with the capabilities offered over it.

    - ``view`` -- the presentation: ``"trace"`` (the default; value against
      time), ``"spectrum"`` (magnitude against frequency), ``"spectrogram"``
      (the STFT, magnitude against time *and* frequency) or ``"phase"`` (the
      goniometer of a stereo pair).
    - ``layers`` -- **the stack the picture is**, back to front. A layer is
      named by what it draws: ``"peak"`` (the min/max envelope the signal
      reached), ``"rms"`` (the symmetric body of the level it held, in the body
      color role), ``"signal"`` (the band-limited reconstruction between the
      samples, drawn once they are separate points, with the peaks that leave
      full scale marked), ``"momentary"`` and ``"short"`` (the loudness curves),
      and ``"spectrogram"`` (the time-frequency texture). Two shapes: a
      space-separated string (``"peak rms"``) or a list, whose entries may be
      dicts saying what one layer does with itself --
      ``{"draw": "rms", "alpha": 0.5, "y": "box", "visible": False,
      "solo": True}``. The order is yours: ``"rms peak"`` draws the level under
      the envelope, ``"peak rms"`` over it. The default is the presentation's
      own -- ``"peak rms"`` for a trace, ``"spectrogram"`` for the
      time-frequency view. ``measure`` is the same prop under its older name.

      It is a factor of the view rather than a composition of widgets: one
      body, one axis, one ruler, one selection, one playhead and one upload,
      with a drawing per layer over them -- two views on one rectangle are not
      layers, the second paints its own field over the first. (The
      `multitrack`'s ``layers`` is the same idea one container down: a curve
      layered on a clip.)

      - ``alpha`` is the layer's own weight over what is under it, which is
        what reading one picture *through* another is made of. It is not the
        node's ``opacity``, which fades a whole widget, chrome included.
      - ``visible`` and ``solo`` are how a stack is read while you build it: a
        hidden layer keeps its place in the order, and where anything solos
        only the soloed layers are drawn.
      - ``y`` is which vertical the layer is read on. ``"axis"`` maps through
        the body's own -- the amplitude or frequency window a zoom opens -- and
        is what the y ruler and the cursor read-out report; ``"box"``
        normalizes into the rectangle with a scale of its own. The default
        follows what the layer measures, so a loudness curve is already in its
        box. **Two layers claiming the axis for different quantities is
        refused** (the def fails, a ``set`` is ignored): a spectrogram with a
        waveform over it says ``y="box"`` on one of the two, and the ruler
        follows the other.

      A source whose peak cache was built before the level measure existed
      draws no body rather than a flat line of zeros, and a source that is a
      summary and nothing else -- a peaks cache, a streamed overview -- draws no
      ``"spectrogram"`` layer, since an analysis is made from samples.

    - ``segments`` -- **a take that is a list of segments over files**, in
      place of ``buffer``: ``{"channels", "sample_rate", "parts"}``, each part
      a span of a sound file under the wire's names (``path``, absolute;
      ``start``, ``frames`` at the list's rate, ``fade_in``/``fade_out`` and
      their ``*_shape``, ``channels`` as the map, the file's
      ``source_channels``/``source_frames``/``source_rate``) and ``peaks``,
      the file's peaks, as an application measures them (absent, the host
      summarizes the file's samples), and ``version``, a number that is
      another once the file is written anew, which has the host read it
      again. The host draws it from the
      files themselves with no server -- the peaks its window resolves, and
      the samples only under a zoom -- natively from the disk and in a page
      from its storage. Setting a new list is the same take edited: the view
      keeps its picture until the new one has come whole.

    - ``folded`` -- the channel indices a stacked view draws folded: a strip one
      control tall with the channel's name and its peaks, the open rows sharing
      the rest. A press on a strip's name reports ``"unfold" channel``. An open
      row is never thinned past three controls tall: a stack that does not fit
      scrolls under the wheel over its vertical ruler (Ctrl zooms it).

    - ``edited`` -- the channel indices an edit acts on, the others drawn
      dimmed and outside the selection's band; every one when it is empty or
      absent. A click on a channel's ruler reports ``"edit_channel" channel
      beside``, ``beside`` true with Ctrl held.

    - the **source** -- ``bus`` (with ``rate``) is forward-only, read live;
      ``data``/``blob``/``buffer``/``path``/``cache`` are addressable samples,
      which is what lets a view navigate, slice and select. ``channels``
      de-interleaves it, ``base_bucket`` sizes the peak pyramid.
    ``fills`` says the buffer is **being written into as it is drawn** -- a
    take you are recording. The view then draws it up to the buffer's write
    frontier and leaves the axis past it empty, instead of drawing a flat line
    across the buffer's own zeros: past the frontier there is no silence, there
    is no samples yet. The host cannot infer this and does not try, because a
    frontier alone does not distinguish a recording from a loaded take that one
    write touched -- you allocated the buffer, so you are what knows. Clear it
    (``set(fills=False)``) when the take is finished and the whole of the
    samples is drawn again.

    - the **capabilities** -- ``navigable`` (zooms and pans its axes, and joins
      the navigation group its x axis names), ``selectable``, ``editable``.
      Over ``view="spectrum"`` it means the **frequency** axis instead: that x
      is not time, so it navigates on a window of its own
      (``axes={"x": {"start": ..., "len": ...}}``, normalized over
      ``[0, Nyquist]``, reported as ``"view_x"``) and joins no group. It is the
      one view where ``navigable`` is off unless asked for.
    - ``retention`` -- **seconds of history the host keeps of a ``bus``** (0 =
      none, the default). A forward-only source has no addressable past, which
      is what stops it being navigable: there is nothing behind the newest
      window to zoom out to. This is what supplies one, so
      ``signal(view="spectrogram", bus=0, retention=8.0, navigable=True)`` is a
      **waterfall** -- eight seconds of live spectrum you can zoom and pan like a
      file. It is a policy of the axis, not of the drawing: the same seconds
      mean the same seconds at any frame rate, FFT size or hop, and a
      `GuiHost.set` of it resizes the history live.

    So ``signal(view="trace", path=take)`` is the heavy waveform and
    ``signal(view="trace", bus=0)`` the oscilloscope: the same element over the
    two kinds of source. The presentation's own parameters (``fft_size`` /
    ``window_size``, ``hop``, ``db_floor``/``db_ceil``, ``freq_scale``,
    ``colormap``, ``window_ms``, ``trigger``, ``hold``, ``averaging``,
    ``peak_hold``) ride through as keywords; the shortcuts `waveform`, `plot`,
    `scope`, `spectrum`, `spectrogram` and `phasescope` name and document the
    six common points of the product.

    ``axes`` is the axis pair the rulers, the navigation window, the selection,
    the playhead and the value range belong to (see the module docstring).

    **Placed inside a container that measures time**, four more mean
    something: ``at`` and ``dur`` put this body on a **stretch** of that
    container's own axis, which is what makes it a **layer** of it rather than
    a view filling it, and ``start``/``loop`` are that body's own **window**
    onto its samples -- the frame it reads from, and whether it wraps past
    their end. A body that names none of them fills what holds it and reads
    through the window its container states, which is the ordinary one.
    """
    extra = _drop_none(view=view, data=_samples_arg(data),
                       blob=blob, buffer=buffer, segments=segments, path=path, cache=cache,
                       retention=retention, folded=_channel_list(folded),
                       edited=_channel_list(edited),
                       bus=bus, rate=rate, channels=channels, base_bucket=base_bucket,
                       layers=layers, measure=measure, at=at, dur=dur, start=start,
                       loudness_target=loudness_target, loudness_scale=loudness_scale,
                       label=label, color=color)
    for key, flag in (("navigable", navigable), ("selectable", selectable),
                      ("editable", editable), ("overlay", overlay), ("loop", loop),
                      ("fills", fills), ("loudness_ruler", loudness_ruler),
                      ("loudness_stats", loudness_stats)):
        if flag is not None:
            extra[key] = 1 if flag else 0
    extra.update(_axes(axes))
    return node("signal", id=id, **extra, **props)


def view(*children, title: str | None = None, w: int | None = None, h: int | None = None,
         flow: str | None = None, layout: str | None = None, margin: "Length | None" = None,
         gap: "Length | None" = None, cols: int | None = None, hug: bool | None = None,
         status: bool | None = None, status_items: list | None = None,
         plays: bool | None = None,
         keys: list | str | None = None, verbs: dict | None = None,
         ask_close: bool | None = None, answers: bool | None = None,
         activation: bool | None = None,
         history: bool | None = None, dock_page: str | None = None,
         dock_edge: str | None = None, dock_tab: bool | None = None,
         dock_fold: bool | None = None, dock_stay: bool | None = None,
         dock_tip: str | None = None, dock_icon: str | None = None,
         remember: str | None = None, kept: dict | None = None,
         document: int | None = None, header: int | None = None,
         closable: bool | None = None, modified: bool | None = None,
         progress: float | None = None, progress_label: str | None = None,
         split: bool | None = None, menu: list | None = None,
         main: int | None = None, glyphs: dict | None = None, metrics: dict | None = None,
         theme: dict | None = None, color: str | None = None, **props) -> View:
    """A view's **root**: a container that becomes an OS window when nothing
    holds it, and an ordinary component when something does. It takes no id.

    There is one node type, not two. A view with no parent is a window, so this
    is the container you reach for when the thing you are building is the whole
    of what a window shows; nested in another view it is a panel that **scopes
    its names** (`View.find`), which is what lets two copies
    of one strip each hold their own ``freq``.

    Any node opens (`clausters.gui.guidef.View.open`): ``knob(...).open()`` is a
    window that is a knob. Use ``view()`` when the window's own properties
    matter -- a title, a size, a theme -- since a root that is not one is framed
    in a window that hugs whatever it holds.

    ``w``/``h`` size the OS window; ``layout`` (``row``/``col``/``grid``/
    ``free``) places the children, tuned by ``margin``/``gap``/``cols`` (see
    the module docstring for the per-child place props).

    ``hug`` sizes the window to its content instead: the OS window opens as
    big as what it holds on the axes that settle, keeping the declared ``w``/
    ``h`` on the others -- a window with one control in it is that control,
    not a pane with a strip at the top. In a page there is no window to size,
    so a mounted GuiDef takes the box the element gives it and only the
    containers inside it hug.

    ``status`` is the host's **status bar**, a band along the window's bottom
    edge saying what it last did and what it last refused -- a stroke over
    samples the picture is not drawing one by one, an edit an owner answered
    with a reason.
    It is **on unless this turns it off**, and it is the host's: nothing here
    writes to it, because the host already knows what it did and sending that
    back over the wire would be telling it something it told us. It is one
    line: the last thing done between what the owner puts at its two ends,
    and a click on it opens the lines kept over the bar. A right click lists
    the bar's sections with a check each, and what a reader hides there stays
    hidden in every window.

    ``status_items`` is **what the owner puts on the bar**: a list of
    sections, each a dict with a ``key`` (what the list of sections hides it
    by), and any of a ``text``, an ``icon`` (a name of the icons the host
    carries), a ``dot`` (a role of the theme: ``"success"``, ``"warning"``,
    ``"destructive"``), a ``verb`` a click performs as the window's menu
    entry would, a ``tip``, and a ``side``, ``"left"`` or ``"right"`` (the
    default)::

        status_items=[
            {"key": "rate", "text": "48 kHz", "tip": "Sample rate"},
            {"key": "restart", "icon": "rotate-ccw", "verb": "restart",
             "tip": "Restart the session"},
        ]

    An owner sets it again as what it says changes
    (``host.set(window, status_items=[...])``).

    ``plays`` says **the window's owner plays it**: the space bar is then the
    window's own ``play`` verb, with the loop switch (``L``) beside it, whatever
    the pointer is over, and the host's own take monitor stays out -- what an
    application that sounds its take through its own playback says. Off by
    default.

    ``keys`` names the **key table's scopes** in force in the window: a scope
    is a sub-table of the host's keys (``[gui.keys.note_entry]``), and its
    chords are read before the table's own rows -- how an application's mode
    has keys of its own (``["score", "note_entry"]``). None by default. F1
    shows them -- every key in force in the window and what it does, on a
    sheet in the middle of it that its close mark or Escape takes down.

    ``verbs`` declares the **scopes the window's application brings**: a
    scope's name to its verbs, each verb's default chords (one, or a list) or
    ``{"keys": ..., "label": ...}`` with the words F1 shows it with. The host
    lays them into its key table under whatever the user bound, so a config's
    ``[gui.keys.note_entry]`` still wins.

    ``ask_close`` says **the window's owner is asked before it closes**: the
    close mark on its frame (and a desktop window's Escape, with nothing open)
    reports the window's ``close`` verb -- as its menu bar's entry for it,
    when the bar has one -- instead of closing it, and the owner frees the
    window once nothing is left to lose. Asked again before the owner has
    answered, it closes. Off by default.

    ``answers`` says **the window's owner answers every report** of its
    controls (`GuiHost.ack`, or `GuiHost.push` with what it has instead of the
    value reported): a control then keeps what the hand left until the answer
    comes, and an answer with no value took the one reported. Off by default,
    for a script that only listens: what the hand leaves is the value.

    ``activation`` says **the owner is told when the window comes back** --
    it gains or loses the platform's focus, or its page is shown or hidden --
    as the window's ``activated`` verb, ``1`` or ``0``. Off by default.

    ``history`` gives the window **an undo order of its own**, kept by the
    host: what a hand does to its controls is an entry per gesture (a hold, a
    run of steps on one control, a field's typing, a paste), whether the
    control is bound to the server (`GuiHost.bind`) or reports to the script,
    and ``undo`` and ``redo`` walk it instead of reaching the owner. The
    target of an entry is the parameter a binding writes, so two controls
    bound to one synth control are one target. A walk writes the value the
    entry stored, whatever the parameter holds by then; what reaches a
    control from elsewhere (a read-back, a ``host.set``) is no entry, and a
    node that ends takes its entries out of the walk. Two windows are two
    orders, a redefinition keeps one, and loading a stored def starts it
    afresh. For a panel of a synth's controls, which has no document to keep
    a history in; an application keeps its own. Off by default.

    ``dock_page`` says the window is **an application**, on a host booted
    with a dock: it opens on a new page of its own, named by it (and numbered
    when the name is taken), which holds it alone and goes as it closes. With
    none the window is a panel, on the page shown, or on the first that is no
    application's; a host with no dock reads nothing in it. Its page's tab
    says the file the window holds, as its ``dock_tip`` gives it, where it
    gives one: the file's name, the nearest folder that tells two of one
    name apart, and the application and the whole path under a resting
    pointer. ``dock_icon`` names an icon the host carries for that tab to
    lead with, so the kind still reads at a glance.

    ``dock_edge`` (``"top"`` or ``"bottom"``) puts the window **along that
    edge of the dock**, across its width, on every page and outside the
    panels, at the height ``h`` it declares: an application's bar or its
    footer, which no hand drags and a press on which leaves the keyboard
    where it was. Its ``menu`` then shares the row with its children, the
    titles first. With none the window is a panel; a host with no dock reads
    nothing in it.

    ``dock_tab`` says the window is **a document**: its panel shows it as a
    tab even when it is the panel's only window, as an editor shows a single
    file. Without it a panel of one window shows a bar with the window's
    title, as a tool's panel does, and tabs appear when the panel holds
    several. ``dock_tip`` is what its tab says under a resting pointer (a
    file's path). ``dock_fold`` lets its panel **fold to its bar** where it
    stands in a column of the dock, by a fold mark after the grip; off by
    default, so the panel's bar is what it always was. ``dock_stay`` keeps
    its panel **in the dock it is in**: no other page and no window of its
    own; off by default.

    ``remember`` names **the key the host keeps what the window was left as
    under**: a window that names one opens at the size it was last left at,
    closed and opened again or in the next run, over its ``w``/``h`` and its
    ``hug``, and its widgets that name themselves (their own ``remember``)
    find their state as it was left. It is the host's, kept beside its
    configuration; the key is what the window is (the applications name
    their kind, ``Audio``, ``Multitrack``, ``Score``...). With none the
    window opens at what it declares.

    ``kept`` hands the window **what its document kept** of the state of its
    widgets that keep with the document (``remember={"name": ...,
    "with": "document"}``), by their names: the ``"kept"`` event the
    window's owner was told last, as it wrote it with the document. It is
    laid over those widgets as a set lays it, and is not told back.

    ``document`` is **which document the window shows**, a number of the
    owner's that changes when it opens another. A window defined again keeps
    what a hand made of its views (the zoom, the scroll, the selection, the
    height of a row); defined with another ``document`` it keeps none of it,
    and what is the window's stays: its panels, its sections folded.

    ``header`` names the child whose **strip of tools is the window's
    header** -- a ``docs`` element's way back and find, a ``post`` with
    ``tools`` -- drawn in a band along the window's top rather than along
    the child's, and in a dock in its panel's bar, so a panel has one header;
    where the bar shows tabs, in a row under them. The panel's menu begins
    with the same tools.

    ``closable=False`` says a hand may not close the window (in a dock, no
    close mark on its tab or its bar), and ``modified`` that its work has
    changes not kept (in a dock, a dot on its tab).

    ``progress`` is **work the owner is doing for the window**, a fraction in
    ``0..1`` with ``progress_label`` naming it, drawn at the right end of the
    status bar while it is set; a negative value takes it away. An owner sets
    it as the work goes (``host.set(window, progress=...)``).

    ``theme`` is a partial color-role table (``{"role": "#rrggbb[aa]"}``, the
    same shape as the host's TOML style file) overlaying the host theme for
    the whole window -- a **theme group**. On the root it persists with a named
    def, so a standalone bundle ships its look. ``metrics`` is its counterpart
    for lengths: a partial ``{"role": number}`` table over the sizes the window
    is laid out with, the reserved ``"scale"`` a density under every role.

    ``menu`` is the window's **menu bar**: a `menu` tree whose first entries are
    the titles of a band the host draws along the top edge, each opening its
    list under it. It is chrome, like the status bar -- not a widget, and taken
    out of the area the children are laid out in. A pick is reported by the
    window itself, as ``("menu", verb)`` -- or, where the host performs the
    verb (``cut``, ``play``, ``select_all``...), performed as its key would
    be, and not reported. ``split`` makes the gaps between the window's own
    children dividers a drag moves, as on `layout`.

    ``main`` is the id of the **view the window's commands address** when
    nothing holds the focus -- a menu entry's verb, a tool's, a key's -- so a
    window's menu acts on what it edits before a hand has been in it.

    ``glyphs`` are **outlines for characters the window's text uses**: a
    codepoint in hex (``"E1D5"``) to the SVG path of its shape, in the font's
    units with ``y`` upward and 1000 to the em -- the form a `score`'s display
    list carries its own in. Such a character is then drawn as that shape
    wherever text is -- an ``icon``, a label, a `choice`'s option, a menu entry
    -- which is how a symbol of a music font is an icon on a machine with no
    face for it, at the ``text_size`` of the widget that shows it and as wide
    as its own shape. The table is the host's: the last outline sent for a
    character is the one drawn, in every window.
    """
    extra = _drop_none(title=title, w=w, h=h, flow=flow or layout, margin=margin, gap=gap,
                       cols=cols, theme=theme, color=color, menu=menu, main=main,
                       keys=[keys] if isinstance(keys, str) else keys,
                       verbs=None if verbs is None else dict(verbs),
                       glyphs=None if glyphs is None else dict(glyphs),
                       metrics=None if metrics is None else dict(metrics))
    if split is not None:
        extra["split"] = 1 if split else 0
    if hug is not None:
        extra["hug"] = 1 if hug else 0
    if status is not None:
        extra["status"] = 1 if status else 0
    if status_items is not None:
        extra["status_items"] = list(status_items)
    if plays is not None:
        extra["plays"] = 1 if plays else 0
    if ask_close is not None:
        extra["ask_close"] = 1 if ask_close else 0
    if answers is not None:
        extra["answers"] = 1 if answers else 0
    if activation is not None:
        extra["activation"] = 1 if activation else 0
    if history is not None:
        extra["history"] = 1 if history else 0
    if dock_page is not None:
        extra["dock_page"] = dock_page
    if dock_edge is not None:
        extra["dock_edge"] = dock_edge
    if dock_tab is not None:
        extra["dock_tab"] = 1 if dock_tab else 0
    if dock_fold is not None:
        extra["dock_fold"] = 1 if dock_fold else 0
    if dock_stay is not None:
        extra["dock_stay"] = 1 if dock_stay else 0
    if dock_tip is not None:
        extra["dock_tip"] = dock_tip
    if dock_icon is not None:
        extra["dock_icon"] = dock_icon
    if remember is not None:
        extra["remember"] = remember
    if kept is not None:
        extra["kept"] = kept
    if document is not None:
        extra["document"] = document
    if header is not None:
        extra["header"] = header
    if closable is not None:
        extra["closable"] = 1 if closable else 0
    if modified is not None:
        extra["modified"] = 1 if modified else 0
    if progress is not None:
        extra["progress"] = float(progress)
    if progress_label is not None:
        extra["progress_label"] = progress_label
    return node("window", children=children, **extra, **props)


#: The root's older spelling, from before a view and a window were one node. Kept
#: so existing trees go on reading; ``view`` is the name the documentation uses.
window = view


def pane(*children, axes: dict | None = None, layer: str | None = None,
         hidden: str | None = None, id: int | None = None, **props) -> View:
    """Bodies superimposed on one time axis, ruler, selection and playhead.

    `layer` names the edit body (`take`, `points`, or `points:1` for a second
    curve). `hidden` is a space-separated list of bodies excluded from drawing
    and editing. The signal body's visual `layers` stay inside that body.
    """
    return node("pane", id=id, children=children,
                **_drop_none(axes=axes, layer=layer, hidden=hidden), **props)


def panel(*children, flow: str | None = None, layout: str | None = None,
          margin: "Length | None" = None, gap: "Length | None" = None, cols: int | None = None,
          hug: bool | None = None, title: str | None = None, frame: bool | None = None,
          collapsed: bool | None = None, modal: bool | None = None,
          split: bool | None = None, pack: bool | None = None, divide: bool | None = None,
          ground: str | None = None,
          theme: dict | None = None, color: str | None = None,
          id: int | None = None, **props) -> View:
    """A nestable ``panel`` container; ``layout`` is ``row``/``col``/``grid``/``free``.

    ``margin`` insets the children, ``gap`` separates them, ``cols`` fixes the
    ``grid`` column count. As a child, a panel takes the same place props as
    any widget (``w``/``h``/``weight``, or ``x``/``y`` in a ``free`` parent).

    ``hug`` makes it want its content rather than its share of the leftover --
    a strip of controls that says how tall it is instead of being told (see
    the module docstring for what a size may read).

    ``theme`` (a partial ``{"role": "#rrggbb[aa]"}`` table) makes the panel a
    **theme group**: the overlay styles its whole subtree -- a transport bar
    dimmed, a recording strip warm -- recursively over the parent's theme.
    ``color`` re-seeds just the accent family for the panel itself.

    ``title``, ``frame``, ``collapsed``, ``split`` and ``modal`` are what the
    panel shows of itself -- a titled group, a section that folds, a strip whose
    gaps are dividers, a dialog -- ``pack`` sizes its children by their
    content along the strip, ``divide`` makes a column a list of rows, and ``ground``
    is what it stands on;
    see `layout`.
    """
    extra = _drop_none(flow=flow or layout, margin=margin, gap=gap, cols=cols,
                       theme=theme, color=color)
    if hug is not None:
        extra["hug"] = 1 if hug else 0
    extra.update(_group(title, frame, collapsed, modal, split, pack, divide, ground))
    return node("layout", id=id, children=children, **extra, **props)


def stack(*children, index: int | None = None, margin: "Length | None" = None,
          hug: bool | None = None, theme: dict | None = None, color: str | None = None,
          id: int | None = None, **props) -> View:
    """A ``stack`` container showing **one child at a time**: the one at ``index``.

    The shown page fills the container (``margin`` insets it); the hidden ones
    are not laid out and not drawn, so a page costs nothing while it is away --
    but they stay in the tree, so a heavy view keeps its GPU slot and its bus
    reads across a switch and comes back without re-uploading anything.

    ``index`` is live via ``set``, and it is the prop a `param` shares with a
    control: a toggle or a choice over the same one flips the page with no
    round-trip through this script -- which is what makes tabs, a pager and a
    waveform/spectrogram switch composition rather than widgets::

        page = param(0)
        view(choice(["wave", "spectrum"], index=page),
             stack(waveform(data=take), spectrogram(data=take), index=page))

    An ``index`` outside the children shows nothing -- a blank page rather than
    a clamped one, so a pager that runs off the end never shows the wrong
    child.

    ``hug`` sizes the stack to its **largest** page rather than to the shown
    one, so flipping a pager does not resize it.
    """
    extra = _drop_none(index=index, margin=margin, theme=theme, color=color)
    if hug is not None:
        extra["hug"] = 1 if hug else 0
    return node("layout", id=id, children=children, flow="stack", **extra, **props)


def scroll(*children, axis: str | None = None, zoom: "bool | str | None" = None,
           content_w: float | None = None, content_h: float | None = None,
           view_x: float | None = None, view_y: float | None = None,
           view_zoom: float | None = None, bars: bool | None = None,
           hug: bool | None = None,
           flow: str | None = None, layout: str | None = None,
           margin: "Length | None" = None, gap: "Length | None" = None, cols: int | None = None,
           theme: dict | None = None, color: str | None = None, id: int | None = None,
           **props) -> View:
    """A ``scroll`` container: a 2D workspace onto a virtual content area.

    The children lay out into a content area larger than the widget, seen
    through a window that pans and zooms -- dragging the empty plane pans it,
    the wheel zooms anchored at the cursor. The general case is the full 2D
    workspace; the constrained scroll views come from configuration, not from
    a different widget:

    - ``axis="y", zoom=False`` is a plain vertical scroll view (the wheel
      scrolls, x never moves),
    - ``axis="x", zoom=False`` a horizontal strip,
    - ``zoom="ctrl"`` keeps both: the wheel scrolls (Shift scrolls x) and Ctrl
      with the wheel zooms -- a page of text or of music,
    - the default (``axis="both"``, zoom on) is the free plane.

    ``layout`` arranges the children inside the content area and defaults to
    ``free`` here (the workspace's natural arrangement), so a child's ``x``/
    ``y``/``w``/``h`` place it in content units. The content area sizes from
    those placement extents unless ``content_w``/``content_h`` say otherwise.
    ``view_x``/``view_y`` (content units at the widget's top-left corner) and
    ``view_zoom`` (physical pixels per content unit) are the view state: live via
    ``/gui_set``, and emitted as ``"view" x y zoom`` when a gesture moves them.
    Leaving ``view_zoom`` out is not the same as passing ``1``: a plane with no
    zoom of its own starts at the **display's scale**, so one content unit is one
    logical pixel and the boxes come up the size they are meant to look. Pass a
    number (or turn the wheel) and it is literal from then on; ``set(view_zoom=0)``
    clears it again, which is how a script says "back to the default" for a
    number it cannot name.

    ``bars`` draws **scroll bars** along the axes the plane pans, each shown
    only where the content is larger than the view: a thumb a drag moves, and a
    groove a press on brings the thumb to.

    ``hug``, on a view that pans along one axis and flows its children, asks
    for as much room as they take and gives all of it back: it scrolls only
    where its container is short of it, as the fields of a dialog do in a
    small window.
    """
    extra = _drop_none(axis=axis, content_w=content_w, content_h=content_h,
                       view_x=view_x, view_y=view_y, view_zoom=view_zoom,
                       flow=flow or layout, margin=margin, gap=gap, cols=cols,
                       theme=theme, color=color)
    if zoom is not None:
        extra["zoom"] = 1 if zoom else 0
    if bars is not None:
        extra["bars"] = 1 if bars else 0
    if hug is not None:
        extra["hug"] = 1 if hug else 0
    return node("plane", id=id, children=children, **extra, **props)


def _built_from(widget: View, control) -> View:
    """Remember the control a widget was built from, so a handle can bind the
    whole surface at once (`clausters.gui.handle.WindowHandle.bind`). Nothing of
    it reaches the wire but the name it already took."""
    if control is not None and not isinstance(control, Param):
        widget._control = control
    return widget


def _flag(value):
    """A switch's state as the wire has it, ``1`` or ``0``; a parameter is named
    as it is."""
    return value if isinstance(value, Param) else (1 if value else 0)


def _from_control(control, given: dict, props: dict, *, needs_range: bool) -> dict:
    """A control's own props for a widget built from it: its name and its
    default, as the value and as what a double click puts back -- plus how it
    is drawn, where the control says.

    The **entry point named once**, for what a def actually knows: what the
    control is called (which is what ``/node_set`` addresses) and what it starts
    at. Anything with ``name`` and ``default`` is accepted -- the graph's own
    `clausters.defs.Control` object, or the `clausters.defs.info.ControlInfo`
    every def family answers with (``sd["freq"]``, ``fd["cutoff"]``,
    ``gd["mix"]``).

    **The range is the control's when it declares one** -- a FaustDef's slider
    brings it, a SynthDef's control may say it (``control("freq", 440,
    min=20, max=20000, warp="exp")``) -- and the widget's otherwise:
    ``knob(freq, min=110.0, max=880.0)``. A widget that needs a range and has
    none is refused rather than guessed at; the guessing is the generic node
    editor's (`clausters.gui.edit` of a node), which draws every control of a
    def and has to.

    Explicit keywords win: the control says what it is, the call says how to draw
    it. That includes ``name=``, which is the handle's index and is taken out of
    ``props`` here so it does not collide with the control's own -- the two are
    usually the same string and need not be.

    A `param` stands in the control's place: the widget is a view of it, and
    what the call does not say is the parameter's, which the host reads there.
    """
    if isinstance(control, Param):
        return {"value": control, **{k: v for k, v in given.items() if v is not None}}
    name = getattr(control, "name", None)
    if not isinstance(name, str):
        raise TypeError(
            f"not a def's control: {control!r} -- pass a control (from "
            "`clausters.defs.control`, or a def's `sd['freq']`), a `param`, or "
            "spell min=/max=/value= yourself")
    display = getattr(control, "display", None)
    if display is not None:
        # a graph's control: what it said about its drawing, if anything
        lo, hi = display.get("min"), display.get("max")
        step, warp = display.get("step"), display.get("warp")
    else:
        # a ControlInfo, whichever family reported it
        lo, hi = getattr(control, "range", None) or (None, None)
        step, warp = getattr(control, "step", None), getattr(control, "warp", None)
    if needs_range and lo is None and given.get("min") is None:
        raise ValueError(
            f"control {name!r} has no range to be drawn over -- spell one on the "
            f"widget (knob({name}, min=..., max=...)) or declare it on the "
            f"control (control({name!r}, ..., min=..., max=...))")
    given = dict(given)
    if "name" in props:
        given["name"] = props.pop("name")
    from_control = _drop_none(name=name, label=name,
                              value=getattr(control, "default", None),
                              default=getattr(control, "default", None),
                              min=lo, max=hi, step=step, warp=warp)
    from_control.update({k: v for k, v in given.items() if v is not None})
    return from_control


#: What a `label` may be (its ``variant``).
LABEL_VARIANTS = ("text", "caption", "help", "badge", "path", "code")

#: What a `button` may be for (its ``variant``).
BUTTON_VARIANTS = ("default", "outline", "secondary", "ghost", "destructive", "link")

#: How big a `button` is (its ``size``).
BUTTON_SIZES = ("default", "sm", "xs", "lg")


def label(text: str = "", *, text_size: "TextSize | None" = None, wrap: bool | None = None,
          align: str | None = None, live: bool | None = None, color: str | None = None,
          dot: str | None = None, muted: bool | None = None, variant: str | None = None,
          ruler: int | None = None, shows: str | None = None,
          widest: str | None = None,
          id: int | None = None, **props) -> View:
    """Static ``label`` text, passed positionally: ``label("hello")``.

    ``text_size`` is a text role of the host's sizes (``"caption_scale"``;
    without one it is ``"text_scale"``, so a density or a theme resizes the
    text) or a number, the glyph scale over the host's font -- every
    text-bearing widget takes it. A host drawing with its embedded
    bitmap face quantizes it to half-steps, so a glyph's own pixels stay
    equal; one built with a rasterizer takes it as sent. ``wrap=True``
    word-wraps the text to the label's width; off, a single line that
    overflows clips with an ellipsis. ``align`` places each line in the rect:
    ``"start"`` (the default left edge), ``"center"`` or ``"end"``.

    ``live=True`` makes the text a **reading** -- a clock, a counter,
    something a script sets many times a second. The host then draws it over
    the window's kept picture, so a ``set`` of its text redraws the label and
    not the window. A live label sizes nothing: give it a ``w``, a
    ``weight`` or a ``widest``, since a container fitted to its content does
    not follow it.

    ``widest`` is the widest text the label will show (``"-60.0 dB"``): it
    keeps that room whatever it says, and is drawn in the figures of one
    width, so a number that changes neither moves nor pushes what is beside
    it.

    ``dot`` draws a dot before the text in a role of the theme -- a state:
    ``"success"``, ``"warning"`` or ``"destructive"`` -- and ``muted=True``
    the text in the dimmed role, as a status line's is.

    ``variant`` says what the label is, as the design system's: ``"text"``
    (the default), ``"caption"`` (a field's caption over it, in the medium
    weight and flush with the field), ``"help"`` (the sentence under a field,
    smaller and quiet), ``"badge"`` (a small pill on the secondary fill),
    ``"path"`` (a value read and not typed, such as a folder: a field's box
    on the muted fill, in the code face) or ``"code"`` (a path or a command
    in a line of a list: the code face, small and quiet).

    ``shows`` with ``ruler``, the id of a `timeruler` or of any view with a
    time axis, reads that axis at its play cursor in place of ``text``:
    ``"tempo"`` (``120 BPM``) or ``"meter"`` (``4/4``, from the axis'
    ``meter_map``). The host keeps it current; it is a live label, so it takes a
    ``w``.
    """
    if variant is not None and variant not in LABEL_VARIANTS:
        raise ValueError(f"unknown label variant {variant!r}; use one of {LABEL_VARIANTS}")
    extra = _drop_none(text_size=text_size, align=align, color=color, dot=dot,
                       variant=variant, ruler=ruler, shows=shows, widest=widest)
    if muted is not None:
        extra["muted"] = 1 if muted else 0
    if wrap is not None:
        extra["wrap"] = 1 if wrap else 0
    if live is not None:
        extra["live"] = 1 if live else 0
    return node("label", id=id, text=text, **extra, **props)


def knob(control=None, *, label: str | None = None, min: float | None = None,
         max: float | None = None, curve: float | None = None, step: float | None = None,
         warp: str | None = None, value: float | None = None,
         default: float | None = None,
         size: str | None = None, readout: bool | None = None,
         suffix: str | None = None,
         text_size: "TextSize | None" = None, color: str | None = None,
         id: int | None = None, **props) -> View:
    """A rotary ``knob`` over a continuous range. ``text_size`` scales its
    label and value read-out.

    Pass a **def's control** positionally and the knob is built from it -- its
    name, its default as the value, and the range it declared::

        freq = control("freq", 220.0, min=110.0, max=880.0)
        knob(freq)                  # or knob(sd["freq"]), knob(fd["cutoff"])

    The keywords still win where you spell one, and a control with no range says
    so rather than being drawn over a guess.

    ``curve`` and ``step`` say how the travel becomes the value; see `slider`,
    which spells them out.

    ``size`` makes it a **dial in a line of controls**: ``"sm"`` (a strip's
    pan) or ``"xs"`` (a send's level) is a disc one line tall, in the theme's
    neutral ``dial``, with its value written beside it and no label drawn.
    ``readout=False`` writes no value, and the dial's tip says it after the
    label::

        knob(label="Pan", min=-1.0, max=1.0, size="sm")

    The ``"default"`` size is the knob of a panel. ``suffix`` is written after
    the value wherever the knob says it: ``"x"`` of a speed, ``1.25x``."""
    extra = _drop_none(label=label, min=min, max=max, curve=curve, step=step,
                       warp=warp, value=value, default=default,
                       size=size, readout=readout, suffix=suffix,
                       text_size=text_size, color=color)
    if control is not None:
        extra = _from_control(control, extra, props, needs_range=True)
    return _built_from(node("knob", id=id, **extra, **props), control)


def slider(control=None, *, label: str | None = None, min: float | None = None,
           max: float | None = None, curve: float | None = None, step: float | None = None,
           warp: str | None = None, value: float | None = None,
           default: float | None = None,
           vertical: bool = False,
           ruler: str | None = None, readout: bool | None = None,
           suffix: str | None = None,
           text_size: "TextSize | None" = None, color: str | None = None,
           id: int | None = None, **props) -> View:
    """A continuous ``slider`` over a range. ``vertical=True`` lays it out along
    the y axis (min at the bottom, max at the top) instead of horizontally.
    ``text_size`` scales its label and value read-out.

    Takes a def's control positionally, like `knob`.

    ``curve`` bends the range the handle travels: ``0`` (the default) is
    linear, negative spends most of the range on the first half of the travel,
    positive on the last half -- the fine-at-the-bottom feel a frequency or an
    amplitude control wants. It is the same bend `lincurve` runs, and the host
    reads it out of the shared core, so a control feels the way the value it
    produces was computed::

        slider(amp, min=0.0, max=1.0, curve=4.0)

    ``warp="exp"`` travels by **ratios** instead -- halfway between 20 and
    20000 is 632, what a frequency or a time wants -- over a positive range,
    and wins over ``curve``. ``warp="fader"`` makes it a **fader** over a gain
    from 0 up to ``max``: a decibel takes the same travel around unity and less
    towards the foot, which is silence, and the value is read in decibels while
    it stays a gain in what it sends::

        slider(level, min=0.0, max=2.0, warp="fader", vertical=True, ruler="left")

    ``ruler`` stands a scale beside the groove, ``"left"`` or ``"right"`` of a
    vertical slider and ``"top"`` or ``"bottom"`` of a horizontal one: a fader's
    levels in decibels, or the values of a plain range. ``readout=False`` draws
    no value under the groove. A vertical fader is drawn with a cap, in the
    theme's neutral ``cap``, and with no ``ruler`` it marks its levels beside
    the groove, unity the longest.

    ``step`` is the grid a **drag** lands on, in the value's own units --
    ``step=1.0`` over ``0..127`` is the integers a MIDI note number wants, and
    a FaustDef's parameter arrives with the one its ``hslider`` declared. It is
    counted from ``min`` and never leaves the range: a grid that does not
    divide it (``0..10`` by ``3``) stops on the last whole step, ``9``, rather
    than on an off-grid ``10``, and a reversed range (``min > max``) steps from
    its own ``min`` downward. A value *you* send
    (``value=``, or `clausters.gui.handle.WidgetHandle.set`) is drawn as sent:
    the step is a rule about the hand, not a constraint on the document.

    ``default`` is the value a **double click** puts back -- a fader's unity,
    a pan's centre -- reported as any change is; built from a def's control,
    it is the control's default. Without one, a double click is a press.

    ``suffix`` is written after the value, a unit: ``"x"``, ``" Hz"``."""
    extra = _drop_none(label=label, min=min, max=max, curve=curve, step=step,
                       warp=warp, value=value, default=default,
                       ruler=ruler, readout=readout, suffix=suffix,
                       text_size=text_size, color=color)
    if control is not None:
        extra = _from_control(control, extra, props, needs_range=True)
    if vertical:
        extra["vertical"] = True
    return _built_from(node("slider", id=id, **extra, **props), control)


def number(control=None, *, label: str | None = None,
           label_w: "Length | None" = None, min: float | None = None,
           max: float | None = None, curve: float | None = None, step: float | None = None,
           warp: str | None = None, value: float | None = None,
           default: float | None = None,
           stepper: bool | None = None,
           ruler: int | None = None, start: float | None = None,
           end: float | None = None, shows: str | None = None,
           change: bool | None = None, mixed: bool | None = None,
           exact: bool | None = None, suffix: str | None = None,
           text_size: "TextSize | None" = None, color: str | None = None,
           id: int | None = None, **props) -> View:
    """A draggable numeric read-out over a range. ``text_size`` scales its
    label and value. A vertical drag moves it one ``step`` a pixel (a
    thousandth of the range without one), ten with Shift and a tenth with
    Alt.

    Takes a def's control positionally, like `knob`. ``step=1.0`` is what makes
    it a whole-number entry; ``curve`` bends its drag, as on `slider`.
    ``stepper`` adds a pair of arrows at the field's right edge that move the
    value one ``step`` each -- the same step the arrow keys take when the field
    holds the focus. ``exact`` takes a figure typed as it is, where without it
    the figure goes to the nearest ``step``. ``suffix`` is written after the
    figure, a unit (``"x"``, ``" Hz"``), and may be typed or left out.

    ``label_w`` puts the ``label`` beside the field, at its left, in a column
    that wide: a length, a size role (``"caption_w"``) so that the fields of a
    form line up, or ``"fit"`` for the caption's own width. Without one, or at
    ``0``, it stands over the field.

    **``ruler`` makes it a time**: the id of a `timeruler`, or of any view with
    a time axis, whose unit, tempo and bars it is written in -- ``3:2.500``,
    ``1:02.500``, a sample count, a timecode -- and follows as they change.
    Its value is **seconds** whatever the unit, from ``min`` (0) with no upper
    end unless ``max`` gives one. Each part of it (the bar, the beat, the
    milliseconds) is clicked, typed, dragged and turned with the wheel by
    itself; with none in hand what is typed is the whole time. ``step`` is then
    the arrows' in clock time.

    A **length** says where it lies, in seconds: ``start`` where it begins or
    ``end`` where it ends, since its bars and beats depend on it under a tempo
    that changes. It is counted from zero, a place from one::

        view(timeruler(id=1, ruler="beats", sample_rate=sr, tempo=2.0),
             number(name="at", ruler=1, value=4.75),              # 3:2.500
             number(name="length", ruler=1, value=2.0, start=4.75))  # 1:0.000

    ``shows`` makes it **a mark of that axis** and not a value of its own:
    ``"playhead"`` the clock (the play cursor while it runs, else the position
    cursor), ``"sel_start"``, ``"sel_end"`` and ``"sel_len"`` the selection's
    edges and length. The host keeps it where the mark stands, and a time typed
    into it moves the mark, told by the **ruler** as a hand on it is: its
    ``"locate"`` or its ``"selection"``, never a value of the field's.

    **A field over several things** that do not share a value says so with one
    of two switches, live as every prop. ``change`` makes the value **how far
    they are moved**: it is shown with its sign, ``+0`` for none, over a range
    that goes both ways, and a time that is one is a length counted from
    ``start`` or ``end`` on the side it goes to (``+1:0.000``, a bar later).
    ``mixed`` shows **no value** (``--``): there is nothing to step or drag, and
    the figure typed is reported and shown from there on.
    """
    extra = _drop_none(label=label, label_w=label_w, min=min, max=max,
                       curve=curve, step=step,
                       warp=warp, value=value, default=default, ruler=ruler,
                       start=start, end=end, shows=shows, suffix=suffix,
                       text_size=text_size, color=color)
    for name, on in (("stepper", stepper), ("change", change), ("mixed", mixed),
                     ("exact", exact)):
        if on is not None:
            extra[name] = 1 if on else 0
    if control is not None:
        extra = _from_control(control, extra, props, needs_range=True)
    return _built_from(node("number", id=id, **extra, **props), control)


def button(control=None, *, label: str | None = None, mode: str | None = None,
           on: float | None = None, off: float | None = None,
           icon: str | None = None, flat: bool | None = None, menu: list | None = None,
           verb: str | None = None, default: bool | None = None,
           variant: str | None = None, size: str | None = None,
           chord: str | None = None,
           text_size: "TextSize | None" = None, color: str | None = None,
           id: int | None = None, **props) -> View:
    """A push ``button``, whose **press is the event**. ``text_size`` scales its
    face label.

    ``mode`` says which of the two pointer primitives reaches the server:

    - ``"gate"`` (the default) sends ``on`` at the press and ``off`` when the
      button is let go, so the value lasts exactly as long as the button is
      held -- what an `clausters.defs.ugens.env_gen` gate reads, and what a
      trigger control ignores the tail of by definition.
    - ``"press"`` sends ``on`` at the press and nothing after it: the bang.

    Pass a **def's control** positionally and the button is built from it, like
    `knob` -- a gate needs no range, so none is required here::

        gate = control("gate", 0.0)
        trig = control("trig", 0.0, rate="tr")

        button(gate, label="hold")                  # 1 while held, 0 on release
        button(trig, mode="press", label="fire")    # one message, the bang

    **A widget cannot make a value instantaneous**: what is sent is held by
    whoever receives it. So ``mode="press"`` against a def's control is only a
    bang where the control returns to zero on its own -- a ``rate="tr"``, which
    the server resets after one block -- and building it over any other control
    raises, since it would leave ``on`` standing forever. A button that drives
    no control has no such trouble: it emits a ``/gui_event`` and one message
    *is* an event.

    ``on``/``off`` are the two values it sends (``1``/``0`` by default). A
    button driving an amplitude sends that amplitude::

        button(amp, on=0.7, off=0.0, label="duck")

    Press and release are the primitives, and a **click** -- a press and a
    release that landed inside -- is a composed gesture rather than a mode.

    ``icon`` is drawn before the label, or in its place when there is none:
    the name of an icon the host carries (a Lucide name: ``"play"``,
    ``"eraser"``, ``"chevron-right"``; the widget protocol lists them), or
    else one character, a glyph (`clausters.gui.guidef.ICON` names the ones
    the host's own face draws). ``flat`` draws no box until the pointer is over the button --
    the look a row of tools wants, and like a tool it takes no focus. ``menu``
    is a `menu` tree: the button then
    opens it under itself instead of firing, and what it reports is the entry
    picked, as ``("menu", verb)``.

    ``verb`` makes the button a **tool**: a click performs that verb as the
    key bound to it would -- ``"cut"``, ``"play"``, ``"select_all"`` -- on
    what the window's focus is on, or on the view the window names as its
    ``main``, and the window's owner hears it where the host performs no such
    verb. A tool reports nothing of its own and takes no focus.

    ``variant`` says what the button is for, as the design system's:
    ``"default"`` (the primary fill: what a form is for), ``"outline"``
    (an edge and a shadow, what a button naming none is), ``"secondary"``
    (the quiet fill, the panel's own ground), ``"ghost"``
    (no fill until the pointer is over it, as ``flat``), ``"destructive"`` or
    ``"link"``. ``size`` is its height:
    ``"default"``, ``"sm"``, ``"xs"`` or ``"lg"``; an icon alone makes it
    square.

    ``default`` marks the **default action** of the dialog the button is in:
    the keys go to it as the dialog comes up, when the dialog has no field to
    give them to, and Enter in one of the dialog's single-line fields presses
    it, as a form submits.

    ``chord`` is the keys that press it while the dialog it is in is up
    (``"Ctrl+L"``), whichever of the dialog's widgets has the keys: a
    dialog's own keys, since the window's are behind it. A chord the field
    being typed in edits with (``Ctrl+A``) stays the field's."""
    if mode is not None and mode not in ("gate", "press"):
        raise ValueError(
            f"unknown button mode {mode!r}; use \"gate\" (on while held) or "
            "\"press\" (one message, the bang)")
    if variant is not None and variant not in BUTTON_VARIANTS:
        raise ValueError(f"unknown button variant {variant!r}; use one of {BUTTON_VARIANTS}")
    if size is not None and size not in BUTTON_SIZES:
        raise ValueError(f"unknown button size {size!r}; use one of {BUTTON_SIZES}")
    extra = _drop_none(label=label, mode=mode, on=on, off=off, icon=icon, menu=menu,
                       verb=verb, text_size=text_size, color=color, variant=variant, size=size,
                       chord=chord)
    if flat is not None:
        extra["flat"] = 1 if flat else 0
    if default is not None:
        extra["default"] = 1 if default else 0
    if isinstance(control, Param):
        raise TypeError("a button holds no value, so it is no view of a parameter")
    if control is not None:
        if mode == "press" and getattr(control, "rate", None) not in ("tr", "trigger"):
            raise ValueError(
                f"button(mode=\"press\") drives {getattr(control, 'name', control)!r}, "
                "which holds what it is sent: the press would leave it at `on` "
                "forever. Declare the control a trigger (rate=\"tr\"), which the "
                "server resets after one block, or use the default gate mode")
        extra = _from_control(control, extra, props, needs_range=False)
        # A button holds no value between presses, so the control's default has
        # nothing to seed here: `on`/`off` are what it sends, and its own name
        # is what the binding addresses.
        for gone in ("min", "max", "step", "value"):
            extra.pop(gone, None)
    return _built_from(node("button", id=id, **extra, **props), control)


def toggle(control=None, *, label: str | None = None, value: bool | None = None,
           on: float | None = None, off: float | None = None,
           view: str | None = None, icon: str | None = None,
           variant: str | None = None, lit: str | None = None,
           ring: float | None = None,
           text_size: "TextSize | None" = None, color: str | None = None,
           id: int | None = None, **props) -> View:
    """A boolean ``toggle``. ``value`` is its state; what it *sends* is ``on``
    or ``off``, ``1``/``0`` by default (OSC has no bool). ``text_size`` scales
    its label.

    Takes a def's control positionally, like `knob` -- a 0/1 control (a Faust
    ``checkbox``, a `clausters.defs.control` with no range) needs none, so no
    range is required here.

    The state is a boolean; **the two values it stands for need not be**. A
    bypass lives at ``0.0``/``0.7`` and a mode at ``1``/``2``, and neither is a
    span a widget could be drawn over -- which is why they are a pair and not a
    ``min``/``max``::

        toggle(bypass, on=0.7, off=0.0, label="wet")

    ``view`` is the picture, over the same state: ``"check"`` (the default, a
    box that is filled or empty), ``"switch"`` (a track with a knob at one end
    or the other) or ``"button"`` (a button that stays pressed). ``icon`` is an
    icon's name or one character drawn with the label, as on `button`.

    ``variant="outline"`` stands the button view in a box with an edge while it
    is off, and ``lit`` is the color that fills it while it is on, a role of
    the theme or a ``"#rrggbb"`` -- a mixer's mute and solo::

        toggle(label="M", view="button", variant="outline", lit="mute")

    ``ring`` is how strong a border in that color it has, on or off, from ``0``
    (none, the default) to ``1``: there is something behind it."""
    if view is not None and view not in ("check", "switch", "button"):
        raise ValueError(
            f"unknown toggle view {view!r}; use \"check\", \"switch\" or \"button\"")
    if variant is not None and variant not in ("default", "outline"):
        raise ValueError(
            f"unknown toggle variant {variant!r}; use \"default\" or \"outline\"")
    extra = _drop_none(label=label, on=on, off=off, view=view, icon=icon,
                       variant=variant, lit=lit, ring=ring,
                       text_size=text_size, color=color)
    if value is not None:
        extra["value"] = _flag(value)
    if control is not None:
        extra = _from_control(control, extra, props, needs_range=False)
        extra.pop("min", None)
        extra.pop("max", None)
        extra.pop("step", None)
        extra["value"] = _flag(extra.get("value"))
    return _built_from(node("toggle", id=id, **extra, **props), control)


def text(*, value: str | None = None, label: str | None = None,
         label_w: "Length | None" = None, text_size: "TextSize | None" = None,
         multiline: bool | None = None, lines: int | None = None, invalid: bool | None = None,
         placeholder: str | None = None, select=None, color: str | None = None,
         id: int | None = None, **props) -> View:
    """An editable ``text`` field. The user types into it and the entered string
    is emitted as a ``/gui_event`` (or forwarded to the server when bound) on
    **every** edit -- like a slider's value, never gated on Enter. ``multiline``
    allows embedded newlines (Enter inserts one) and a growing field; ``value``
    seeds the initial contents (and ``/gui_set value`` sets it live). ``text_size``
    scales the field text and its label. ``invalid=True`` says what it holds is
    refused: its edge is drawn in the destructive role until it is set off.
    ``placeholder`` is what the field shows, quieter, while it holds nothing.
    ``lines`` makes a multiline field that many lines tall.

    ``label_w`` puts the ``label`` beside the field, at its left, in a column
    that wide: a length, a size role (``"caption_w"``) so that the fields of a
    form line up, or ``"fit"`` for the caption's own width. Without one, or at
    ``0``, it stands over the field.

    ``select`` gives what is selected, ``(start, end)`` in characters, or one
    offset for the caret alone: a field opening with a name selects what is
    typed over (``select=(0, 4)`` over ``"take.wav"``). Set live, it is
    carried out once and kept nowhere, as a key is."""
    extra = _drop_none(value=value, label=label, label_w=label_w, lines=lines,
                       text_size=text_size, color=color, placeholder=placeholder,
                       select=list(select) if isinstance(select, (tuple, list)) else select)
    if multiline is not None:
        extra["multiline"] = bool(multiline)
    if invalid is not None:
        extra["invalid"] = 1 if invalid else 0
    return node("text", id=id, **extra, **props)


def row(*cells, depth: int | None = None, open: bool | None = None,
        dim: bool | None = None, check: bool | None = None,
        color: str | None = None) -> dict:
    """One row of a `table`: its cells, and -- in a tree -- how deep it is and,
    for a **branch**, whether the rows under it are shown. ``dim`` draws it in
    the dim ink: a row that is there and not in force. ``check`` puts a check
    before its first cell, on or off, and ``color`` (``"#rrggbb"`` or a theme role) a swatch.

    A row with none of them is a plain row, and a plain list of its cells says
    the same thing."""
    out: dict = {"cells": [str(c) for c in cells]}
    if depth is not None:
        out["depth"] = int(depth)
    if open is not None:
        out["open"] = bool(open)
    if dim is not None:
        out["dim"] = bool(dim)
    if check is not None:
        out["check"] = bool(check)
    if color is not None:
        out["color"] = str(color)
    return out


def table(*, rows=None, columns=None, selected=None, multiple: bool | None = None,
          sort=None, label: str | None = None, text_size: "TextSize | None" = None,
          fit: bool | None = None, lines: int | None = None,
          carry: dict | None = None,
          drops: str | None = None, type_ahead: bool | None = None,
          ruler: int | None = None, shows: str | None = None,
          item_menu: list | None = None, list_menu: list | None = None,
          deletes: bool | None = None,
          color: str | None = None, id: int | None = None, **props) -> View:
    """Rows of data: a ``table``, which is also a list and a tree.

    ``rows`` is a list of rows, each a list of its cells or a `row`; ``columns``
    names the columns (a title, or ``{"title": ..., "w": ...}`` for one of a
    fixed width -- a length, a size role, or ``"fit"`` for its title's and its
    widest cell's -- and the others share what is left), and a list with none
    is one column with no header. A row with a ``depth`` sits under the row above it
    that is less deep, and one with ``open`` is a **branch** that folds the rows
    under it. Only the rows on screen are drawn, and the wheel scrolls the rest.
    The rows travel with every ``set`` of them, which the host takes inside a
    frame up to fifty thousand; a longer list is one to page -- hold it here
    and send the stretch a reader is in.

    It reports what a hand did, in the owner's terms: ``("select", i, ...)``
    with the indices now selected (Ctrl adds, Shift ranges, when ``multiple``);
    ``("activate", i)`` on a double click or Enter; ``("open", i, 1|0)`` when a
    branch folds or unfolds and ``("check", i, 1|0)`` when a row's check is
    pressed, each drawn at once; and ``("sort", column, "up"|"down")`` when a
    header is pressed of a table given ``sort``. **Ordering the rows is yours** --
    the host moves the mark and asks; send the rows back in the new order.
    ``selected`` and ``sort`` (``[column, "up"|"down"]``, or ``[]`` for no order
    yet) set what is selected and which column carries the mark; without
    ``sort`` the headers are titles and a press on one does nothing. With the focus, the arrows walk the
    rows, Left and Right fold and unfold, Enter activates, and a name typed
    selects the first row whose cell in the first titled column starts with
    it; with ``type_ahead`` off a letter is left to the window's shortcuts.

    A table is as tall as the room it is given; with ``fit`` it is as tall as
    its rows, for a few fields listed in a column, and with ``lines`` as tall
    as that many rows under its header, whatever it holds (with both, at least
    that many). With ``carry`` --
    ``{"kind": ..., "items": [...], "icon": ..., "name": column}`` -- its rows
    are dragged out of it as a carry of that kind, holding the selected rows'
    items, to whatever element takes it (a ``multitrack`` takes ``"sources"``).
    With ``drops``, a kind of carry, its rows take one between them, their own
    to be put in order: the gap is marked, and let go it reports ``("dropped",
    kind, items, {"row": i})``, the row it lands before (as many as there are
    for after the last).

    Its secondary button opens ``item_menu`` over a row, which it selects first
    unless it is already selected, and ``list_menu`` over the header or the
    space under the rows, which leaves the selection as it is: each a menu of
    the window's verbs, as a `menubar`'s. With neither it opens nothing.

    With ``deletes``, Delete with the focus on the table is about the rows
    selected and not about what else the window holds: it reports
    ``("delete", i, ...)``, and removing them is yours.

    ``shows="markers"`` with ``ruler``, the id of a `timeruler` or of any view
    with a ruler, makes it **the list of that ruler's markers**: the number,
    the name and the time of each, in the ruler's unit, with no ``rows`` of
    yours. A click puts the position cursor at a marker; a double click or F2
    types over its name or its time, and Delete removes the ones chosen. The
    ruler reports each as the same edit on its strip, ``("markers", ...)`` or
    ``("locate", at)``, and the list reports nothing."""
    extra = _drop_none(rows=None if rows is None else list(rows),
                       columns=None if columns is None else list(columns),
                       selected=None if selected is None else list(selected),
                       sort=None if sort is None else list(sort),
                       label=label, text_size=text_size, color=color, carry=carry,
                       lines=lines, drops=drops, ruler=ruler, shows=shows,
                       item_menu=item_menu, list_menu=list_menu)
    if multiple is not None:
        extra["multiple"] = 1 if multiple else 0
    if fit is not None:
        extra["fit"] = 1 if fit else 0
    if type_ahead is not None:
        extra["type_ahead"] = 1 if type_ahead else 0
    if deletes is not None:
        extra["deletes"] = 1 if deletes else 0
    return node("table", id=id, **extra, **props)


def files(path: str = ".", *, filter=None, multiple: bool = False, parent: bool | None = None,
          sort=None, show_hidden: bool | None = None, tools=None,
          tree: bool | None = None, actions=None,
          text_size: "TextSize | None" = None, color: str | None = None, id: int | None = None,
          **props) -> View:
    """A **file chooser**: the entries of directory ``path``, drawn by the host.

    The host lists the directory itself -- the disk when it is a window, the
    page's own storage when it is a tab, where a path is a path in that storage
    and ``/`` its root -- so the same tree chooses a file in both. ``filter``
    is the extensions a file must have to be listed (``["wav", "f32"]``).

    Its **value** is the path of the file selected, so a `text` field bound to
    it follows the selection, and ``("select", *paths)`` reports the files
    selected whether or not the value is bound, with ``("entry", *paths)``,
    the entry selected last, a file or a directory (empty for none), then the
    others selected. A double click or Enter on a file reports ``("pick", path)``, and on a directory goes into it, reported
    as ``("path", directory)``; the ``..`` row goes up (``parent=False``
    leaves it out, for an owner with a control of its own that goes up).

    With ``multiple=True`` it selects as a file explorer does: Ctrl (Command
    on a Mac) adds or takes away an entry, Shift selects a range, Ctrl+A
    selects every entry, and a press on an entry of a selection of several
    keeps it for a drag, and a drag from no entry sweeps a marquee that
    selects the entries it crosses (with Ctrl, adding them);
    ``("pick", *paths)`` accepts the files selected, directories excluded.
    The value remains the last path. Without it a press on no entry selects
    none.

    Its columns are the name, the size and the date each entry was last
    changed, in local time. A press on a header orders the entries by it,
    directories first, and reports ``("sort", column, "up"|"down")``;
    ``sort`` (``[column, "up"|"down"]``, the columns counted from the name)
    sets the order. The hidden entries are left out unless ``show_hidden``,
    and a name typed over the rows selects the entry it starts.

    **It changes the storage it lists**, with the ``tools`` its owner enables,
    none by default: ``"new_file"``, ``"new_folder"``, ``"cut"``, ``"copy"``,
    ``"paste"``, ``"rename"`` and ``"delete"``, and in a page ``"upload"``,
    ``"upload_folder"`` and ``"download"``.
    A delete is asked of the owner: picked in the chooser's menu, or by the
    window's delete key while it has the focus, it reports
    ``("delete", *paths)``, every entry selected, and does nothing, for the
    owner to ask the reader once and then set ``change``. Setting ``tool`` to
    one of the others uses it on what is selected, F2 renames (one entry),
    and the window's cut, copy and paste are the tools while it has the
    focus. A cut or a copy holds the entries selected and a paste puts them
    in the folder selected (or the one the file selected is in), moved or
    copied. An entry, a file or a folder, is dragged with the selection it
    is in as a carry of kind ``"files"``, its name beside the pointer, which
    another element may take; where ``"cut"`` is enabled the chooser takes
    its own onto a folder, to move them there, and where ``"paste"`` is enabled it
    takes files from outside its folder (the desktop's among them) onto a
    folder, to copy each there. Nothing is
    written over: a move to a name taken is refused, a copy beside its
    original takes a name of its own, and a folder never goes into itself.
    The name of a new file or folder is typed in a row of
    its own and a rename over the entry, while the chooser
    has the focus (``focus=1``): Enter gives the name, Escape gives it up, and
    one that cannot be given reports ``("refused", tool, why)``, and
    ``("unrefused", tool)`` once it is typed again. An owner that has the
    paths sets ``change`` to one change, or a list of them carried out one
    after the other: ``{"op": "make_folder", "path": ...}``, ``{"op": "make_file", "path":
    ...}`` (an empty file), ``{"op": "rename", "path": ..., "to": ...}`` (a
    rename, or a move into another folder), ``{"op": "copy", "path": ...,
    "to": ...}`` (a file or a folder whole) or ``{"op": "remove", "path":
    ...}``, which moves a file or a
    folder of the disk to the desktop's trash, or leaves it where it is when it
    cannot go there (a page has no trash: a file or a folder of its storage
    goes for good, with what it holds) -- and in a page ``{"op": "upload", "path": folder}``,
    ``{"op": "upload_folder", "path": folder}`` or
    ``{"op": "download", "path": ...}``, the copies to and from the disk (a
    folder is downloaded as a zip of it, and an upload takes the place of no
    file that is there) -- has the host carry it out once;
    the chooser then reports ``("changed", why)``, ``why`` empty when it went
    well, and lists its folder again, the entries made, moved or copied
    selected and the folder they went into open, reports a rename or a move as
    ``("renamed", path, to)`` too, and a file made as ``("made", path)``, for
    its owner to open. In a
    page it also says how much of the page's storage is used.

    With ``tree`` its folders **open in place** under the one it is on, the
    names its one column: a folder is opened and closed by its mark, a double
    click or the arrows, and a new one is made in the folder selected. Setting
    ``refresh`` lists again what is shown, what is open and selected kept, and
    so does its window coming to the front.

    ``actions`` are what else its owner does to a file, each a
    ``{"label", "name", "filter"}`` for the extensions of ``filter`` (none,
    every file), or a ``{"label", "filter", "menu"}``, a submenu of more of
    them, left out where none of its own is offered on the file: they are in
    the menu the secondary button opens over an entry, with the tools, and
    report ``("action", name, path)``."""
    extra = _drop_none(path=path, filter=None if filter is None else list(filter),
                       multiple=1 if multiple else None,
                       parent=None if parent is None else int(parent),
                       sort=None if sort is None else list(sort),
                       show_hidden=None if show_hidden is None else int(show_hidden),
                       tools=None if tools is None else list(tools),
                       tree=None if tree is None else int(tree),
                       actions=None if actions is None else list(actions),
                       text_size=text_size, color=color)
    return node("files", id=id, **extra, **props)


def path_bar(path: str = "/", *, root: str | None = None, chord: str | None = None,
             id: int | None = None, **props) -> View:
    """**Where a folder is**: a ``path_bar``, one button per folder of
    ``path`` from the root to it, as a platform's file dialog shows the folder
    it lists. ``root`` is what the root is called (``"/"`` by default).

    A click on a folder reports ``("go", path)``, the path up to it, and a
    double click anywhere on the bar ``("edit",)``, for whoever owns the bar
    to give the path to a field; ``chord`` (``"Ctrl+L"``) reports it too
    while the dialog the bar is in is up. It goes nowhere itself: set its ``path`` to the
    folder shown. A path wider than the bar is cut from the left behind a
    ``...`` that goes to the folder before the first shown, so the folder
    shown is always there."""
    extra = _drop_none(path=path, root=root, chord=chord)
    return node("path_bar", id=id, **extra, **props)


def file_dialog(path: str = ".", *, mode: str = "open", kinds=None,
                all_files: bool | None = None, multiple: bool = False,
                title: str | None = None, accept: str | None = None,
                open: bool = False, id: int | None = None, **props) -> View:
    """A **file dialog**: the host's, which an application asks a file of and
    hears one report from.

    ``mode`` is what it chooses: ``"open"`` (a file, or several with
    ``multiple=True``), ``"save"`` (the file to write), ``"folder"``, or
    ``"manage"``, which chooses nothing and shows the storage with its tools.
    ``kinds`` are the kinds of file it reads or writes, each a name and its
    extensions (``[("WAV", ["wav", "wave"]), ("FLAC", ["flac"])]``), the
    first chosen; an open also offers them all at once and every file, and a
    save offers every file only with ``all_files=True``, for what writes any
    name. ``path`` is where it starts: a folder, or for a save the file it
    writes, whose name is then typed.

    It is up while ``open`` is true, set on it to open and close it. The host
    draws it (where it is as a `path_bar` with back, forward and up, the
    chooser with the storage's tools, the name, the file type, the buttons)
    and answers all of it, so what reaches the owner is
    ``("chosen", kind, *paths)``, a save's path named with the kind's
    extension, or ``("cancel",)``; either takes it down. ``Ctrl+L`` gives the
    path to a field, where Enter goes and Escape gives the folders back. A
    save opens with the name's stem selected, and one over a file the folder
    holds asks before it replaces it. Beside the chooser are the places: the
    root, the user's folder natively, and the folders the host's dialogs
    chose in lately. A folder's dialog chooses the folder selected, or the one
    typed, and the one shown with neither; an open goes into a folder
    selected. The chooser orders by the header pressed, shows the
    hidden files on asking (its eye, or ``Ctrl+H``), and keeps both for the
    next opening.

    One that opens sound files, or any file, says what the sound file selected
    is (its rate, depth, channels and length) and plays it, by its button or
    ``Ctrl+Space``, at a level of its own: on the host's own engine, whatever
    server a script plays on, and its owner hears nothing of it."""
    extra = _drop_none(
        path=path, mode=mode,
        kinds=None if kinds is None else [[name, list(exts)] for name, exts in kinds],
        all_files=None if all_files is None else (1 if all_files else 0),
        multiple=1 if multiple else None, title=title, accept=accept,
        open=1 if open else None)
    return node("file_dialog", id=id, **extra, **props)


#: The presentations of a `choice`.
CHOICE_VIEWS = ("combo", "radio", "segmented", "tabs", "pager", "list")


def choice(options=(), *, index: int | None = None, label: str | None = None,
           label_w: "Length | None" = None,
           view: str | None = None, values=None,
           text_size: "TextSize | None" = None,
           color: str | None = None, id: int | None = None, **props) -> View:
    """One of several: a ``choice`` over ``options`` (a list of strings),
    emitting the chosen ``index`` -- or, with ``values`` (a number per option),
    the number the chosen option stands for, which is what a list of a
    plugin's parameter writes (``choice(["Room", "Hall"], values=[0.0, 1.0])``);
    a ``value`` set on it lands on the option nearest.

    ``view`` is how it is presented, and nothing else about it changes -- the
    data, the value and the event are the same in all of them:

    - ``"combo"`` (the default) -- a field showing the chosen option, with a
      list that opens under it. A press opens the list over the window and a
      press on a row picks it; a press anywhere else dismisses it.
    - ``"radio"`` -- every option on a row of its own, a mark beside the chosen
      one.
    - ``"segmented"`` -- the options side by side in one bar.
    - ``"tabs"`` -- the options as tabs, each as wide as its name; the ones
      that do not fit gather under a last one, whose list holds them.
    - ``"pager"`` -- two arrows and the position between them.
    - ``"list"`` -- every option on a row of its own, the chosen one lit.

    Because the value is the index in every view, a choice **bound** to a
    `stack`'s ``index`` is tabs or a pager with nothing new on the wire -- which
    is what `tabs` and `pager` build. The list is the host's, so a bound choice
    drives its target with no round trip through this script. With the focus,
    the arrows move the choice and Enter opens a combo's list. ``text_size``
    scales the options and the label.

    ``label_w`` puts the ``label`` beside the field, at its left, in a column
    that wide: a length, a size role (``"caption_w"``) so that the fields of a
    form line up, or ``"fit"`` for the caption's own width. Without one, or at
    ``0``, it stands over the field.

    It was called ``menu``. That name is the tree of entries now (`menu`): a
    menu reports verbs, and this reports a value, like every other control."""
    if view is not None and view not in CHOICE_VIEWS:
        raise ValueError(
            f"unknown choice view {view!r}; use one of {', '.join(CHOICE_VIEWS)}")
    extra = _drop_none(index=index, label=label, label_w=label_w, view=view,
                       text_size=text_size, color=color)
    if values is not None:
        values = [float(v) for v in values]
        if len(values) != len(list(options)):
            raise ValueError(f"{len(values)} values for {len(list(options))} options")
        extra["values"] = values
    return node("choice", id=id, options=list(options), **extra, **props)


def entry(label: str, verb: str | None = None, *, checked: bool | None = None,
          group: str | None = None, enabled: bool | None = None,
          icon: str | None = None, aside: str | None = None,
          short: str | None = None, menu: list | None = None,
          recent: list[str] | str | None = None,
          midi_inputs: bool | None = None,
          midi_outputs: str | None = None) -> dict:
    """One entry of a `menu`.

    ``verb`` is what a pick reports -- the entry's ``label`` when it names none.
    What the entry *is* follows from what else it carries:

    - nothing more -- an **action**: a pick reports the verb.
    - ``checked`` -- a **check**: a pick flips it and reports the verb with the
      new state (``1`` or ``0``) after it.
    - ``group`` -- **one of several**: the entries of one list that share a
      group name. A pick turns this one on and the rest of its group off, and
      reports the verb. ``checked`` says which one starts on.
    - ``menu`` -- a **submenu**: a `menu` of its own, opened beside the entry.
    - ``recent`` -- an **Open Recent**: a submenu the host fills as it opens,
      with the files used recently whose extension is one of these (every
      file for none), each named with its folder beside it. A pick reports
      ``open_recent`` and the file's path; the host's list of what was used
      is every application's, kept across runs. ``"projects"`` in place of
      the kinds lists the projects the host has been in, a pick reporting
      ``open_recent_project`` and the project's folder.
    - ``midi_inputs`` -- the **MIDI inputs there are**: a submenu the host
      fills as it opens, every input and then each one by name, the one the
      verb's action reads marked. A pick reports the verb and the name, empty
      for every input.
    - ``midi_outputs`` -- the same with the **MIDI outputs there are**, its
      value the label of the row that names none.

    ``enabled=False`` leaves the entry in its list and out of reach. ``icon`` is
    an icon's name or one character drawn before the label, as on `button`.
    ``aside`` is what the entry says beside its label, smaller and quieter and
    cut first: a recent file's folder after its name. ``short`` is what the
    button that opens the list shows while this entry is the choice in force,
    in place of its own ``label``.

    The state an entry holds is a prop like any other: the host flips it where
    it is drawn, reports it, and a query reads it back -- it is whoever owns the
    window that keeps it."""
    out: dict = {"label": str(label)}
    if verb is not None:
        out["verb"] = str(verb)
    if checked is not None:
        out["checked"] = bool(checked)
    if group is not None:
        out["group"] = str(group)
    if enabled is not None:
        out["enabled"] = bool(enabled)
    if icon is not None:
        out["icon"] = str(icon)
    if aside is not None:
        out["aside"] = str(aside)
    if short is not None:
        out["short"] = str(short)
    if menu is not None:
        out["menu"] = list(menu)
    if recent is not None:
        out["recent"] = ("projects" if recent == "projects"
                         else [str(k) for k in recent])
    if midi_inputs is not None:
        out["midi_inputs"] = bool(midi_inputs)
    if midi_outputs is not None:
        out["midi_outputs"] = str(midi_outputs)
    return out


def menu(*entries) -> list:
    """A **menu**: a tree of entries, as the value of a ``menu`` or a
    ``context`` prop.

    Each argument is an `entry`, the string ``"-"`` for a separator, or a plain
    string for the shortest action -- one whose label is its verb::

        menu(entry("Open", "open"), "-", "Quit")

    A menu is not a node: it opens over the tree, in the host's popup layer,
    so it is the value of a prop and is shown in the three places a prop puts
    it -- ``view(menu=...)`` is the window's menu bar, ``button(menu=...)`` the
    list under a button, and ``context=...`` on any widget the menu the
    secondary button opens there."""
    out = []
    for item in entries:
        if isinstance(item, (str, dict)):
            out.append(item)
        else:
            raise TypeError(
                f"a menu holds entries, \"-\" or plain strings, got {item!r}")
    return out


class _Icons:
    """The characters the host's own face draws as symbols -- what an ``icon``
    prop names with no typeface loaded. Written as escapes: a source file is
    ASCII, and these are not."""

    check = "\u2713"
    close = "\u2715"
    left = "\u2190"
    up = "\u2191"
    right = "\u2192"
    down = "\u2193"
    play = "\u25b6"
    stop = "\u25a0"
    record = "\u25cf"
    pause = "\u23f8"
    loop = "\u21bb"
    menu = "\u2261"
    bullet = "\u2022"
    point_up = "\u25b4"
    point_right = "\u25b8"
    point_down = "\u25be"
    point_left = "\u25c2"


#: The symbol set of the host's embedded face: ``ICON.play``, ``ICON.check``,
#: ... Any other character is an icon too wherever a typeface that has it is
#: loaded; these are the ones that draw with none.
ICON = _Icons()


def separator(*, line: bool | None = None, id: int | None = None, **props) -> View:
    """A ``separator``: a line between two groups of a strip.

    It has one thickness and no orientation of its own -- in a row it stands,
    in a column it lies; the cell it is given says which. With a ``weight`` it
    is the **spring** that takes the strip's leftover and pushes what follows
    it to the far edge. ``line=False`` keeps the space and draws no line."""
    extra = {}
    if line is not None:
        extra["line"] = 1 if line else 0
    return node("separator", id=id, **extra, **props)


def progress(value: float | None = None, *, label: str | None = None,
             text_size: "TextSize | None" = None, color: str | None = None,
             id: int | None = None, **props) -> View:
    """A ``progress`` bar over ``value`` in ``0..1``.

    With no value it is **indeterminate**: a band sweeping the bar, which says
    "working" without claiming how far. That is the only time it asks the
    window to keep repainting; a bar that shows a fraction is a still picture
    until the next ``set(value=...)``."""
    extra = _drop_none(value=value, label=label, text_size=text_size, color=color)
    return node("progress", id=id, **extra, **props)


def code(text: str = "", *, language: str | None = None,
         indent: "int | str | None" = None, line_numbers: bool | None = None,
         paragraph: bool | None = None, text_size: "TextSize | None" = None,
         base: str | None = None, id: int | None = None, **props) -> View:
    """A ``code`` editor: ``text`` in the monospaced face, with its line
    numbers, the line the caret is on, a selection and the caret, scrolled on
    both axes.

    It edits as a code editor does: by grapheme, word and line, Shift
    extending; two clicks a word, three a line, a press on a line's number the
    line; cut, copy and paste through the host's clipboard; undo and redo
    with a run of typing as one step. ``indent`` is a level -- a number of
    spaces (4 by default) or ``"tab"``: **Tab** inserts one or indents the
    lines selected, Shift+Tab takes one off, Backspace in a line's leading
    spaces goes back one, and Enter keeps the line's indentation, a level
    more after a line that opens a block in ``language`` (``"python"`` or
    ``"javascript"``), which also colors the text by its syntax, in the
    theme's ``syntax_`` roles. Tab stays in the editor; Ctrl+Tab moves the
    focus on.
    ``line_numbers=False`` takes the numbers away.

    It types code as code is typed: a bracket or a quote brings the one that
    closes it, which is typed over, and Ctrl+/ comments the lines selected or
    uncomments them. The bracket by the caret is marked with its pair, and the
    other places the selected text stands are marked too. Ctrl+F opens a bar
    to find and replace (case, a regular expression, a whole word), Ctrl+Alt+G
    one to go to a line, and F3 or Ctrl+G finds the next match, with Shift
    the previous; the editor's commands ``find``, ``find_next``,
    ``find_previous``, ``replace_all``, ``go_to_line`` and ``toggle_comment``
    do the same for a menu or a verb.

    It evaluates by telling whoever owns the window, which runs the code:
    Shift+Enter reports the line or the selection and Ctrl+Enter the block
    (the cell between ``# %%`` markers, else the top-level statement under
    the caret, or with ``paragraph=True`` the statements no blank line
    separates), moving the caret past it, each as the event ``"evaluate"``
    with the code and its first line (from 1); what was evaluated flashes.
    Ctrl+. reports ``"interrupt"``; the commands ``evaluate_line``,
    ``evaluate_block``, ``interrupt`` and ``restart`` report the same for a
    menu or a verb.

    Its language help is asked of the owner the same way and drawn over the
    window: a name begun, a dot or Ctrl+Space reports ``"complete"`` with
    the text, a line (from 1) and a column (from 0), answered by
    ``set(completions=[{"name", "kind", "typed"}, ...])``, a list walked by
    Up and Down and taken by Enter; a ``(`` or a ``,`` reports
    ``"signatures"`` while the call is followed, answered by
    ``set(signature={"name", "params", "index", "bracket", "doc"})``; the
    pointer resting on a name reports ``"inspect"``, answered by
    ``set(inspected={"name", "kind", "signature", "doc"})``; Ctrl+D reports
    ``"help"`` with the name.

    Its text is reported by `query` (``text``, with ``line``, ``column``,
    ``selected``, ``dirty``, the bar's query ``find`` and how many matches it
    has, ``found``), and the event ``"dirty"`` with ``1`` or ``0``
    says when the text stops or starts again being the one last marked
    saved -- by ``set(saved=1)``, or by a ``set(text=...)`` that replaces it;
    ``set(saved=0)`` marks it as one no file holds. After ``set(kept=1)``,
    which says its owner holds the text as it is, the next change reports
    ``"dirty"`` again although it was dirty already.
    ``set(read_again=text)`` puts a file's text in as one step of the
    history, so an undo takes it back to what the editor had, and marks it
    saved: the file read again after another program changed it.

    Files dragged over its text are taken: the caret is drawn where their
    paths would go, and let go they are inserted there as plain text, one a
    line, as a paste is, each relative to ``base`` for a file inside that
    folder and absolute for any other."""
    extra = _drop_none(language=language, indent=indent, text_size=text_size,
                       base=base)
    if text:
        extra["text"] = text
    if line_numbers is not None:
        extra["line_numbers"] = 1 if line_numbers else 0
    if paragraph is not None:
        extra["paragraph"] = 1 if paragraph else 0
    return node("code", id=id, **extra, **props)


def docs(*, books=None, documents=None, roots=None, folder: str | None = None,
         text_size: "TextSize | None" = None, id: int | None = None, **props) -> View:
    """A ``docs`` panel: the documentation of a set of books, read as an
    editor's documentation panel reads it.

    ``books`` are their tables of contents, each
    ``{"prefix", "title", "parts": [{"title", "chapters": [...]}]}`` with a
    chapter ``{"title", "path", "children"}``, and ``documents`` the Markdown
    of each document by its path (a set of ``documents`` adds to those held,
    a path set to ``None`` takes one away). The panel draws it all: a start
    page listing every book, a book's contents, a document with its headings,
    lists, tables and code (Python and JavaScript in the colors of their
    syntax, each block with a copy button) and its pictures, back and
    forward along a strip that says where the page is.

    ``roots`` says where the documents were read from: a dict from the
    prefix a document's path starts with to its directory
    (``{"": "/books/main"}``). A picture a document names (a PNG or a JPEG)
    is read from there by the host, relative to the document, and drawn at
    its own size, narrowed to the page; one it cannot read is written as its
    description.

    ``folder`` names the verb that chooses the documentation's folder: the
    strip then ends in a folder button, after find, and a press on it asks
    for that verb as a menu entry naming it would.

    Ctrl+F finds in the page and Ctrl+Shift+F searches every document. A
    link to another document opens it, at its heading; a link out of the
    documentation is reported as the event ``"link"`` with its address, for
    the program to open. ``set(open="path#anchor")`` goes to a document
    (``""`` to the start page), and ``set(help={"name", "qualname",
    "fullname", "text", "source"})`` opens the section that is the name
    asked about, a document named after it, or the section that says it
    most; else ``text``, a session's own help for it. Its query reports the
    ``page`` shown, a search's ``results`` and the matches ``found`` in the
    page."""
    extra = _drop_none(books=books, documents=documents, roots=roots,
                       folder=folder, text_size=text_size)
    return node("docs", id=id, **extra, **props)


def post(*, keep: int | None = None, wrap: bool | None = None,
         autoscroll: bool | None = None, tools: bool | None = None,
         text_size: "TextSize | None" = None,
         id: int | None = None, **props) -> View:
    """A ``post`` window: the lines a session writes, as it writes them.

    Written to by a set of its kind -- ``set(out=text)`` for output,
    ``err`` for an error, ``result`` for a value (shown ``-> value`` on a
    line of its own), ``info`` for a notice (always on a new line) -- and
    emptied by ``set(clear=1)``. Output and errors continue the line left
    open, so two writes with no line's end between them share a line. Each
    kind is drawn in a role of the theme.

    It keeps ``keep`` lines (20000 by default; the oldest go), wraps a long
    line at its width unless ``wrap=False``, and follows the newest line
    while the reader is at the end: scrolling up stops following and coming
    back down resumes it, and ``autoscroll=False`` never follows. A hand
    selects by dragging (two clicks a word, three a line) and copies with
    the platform's key; its menu copies, selects all, clears and switches
    the autoscroll. Only the rows seen are measured and drawn, so a large
    write costs the write.

    ``tools=True`` gives it a strip of tools along its top: clear (which
    reports ``"clear"``) and autoscroll (which reports ``"autoscroll" 1``
    or ``0``). A window that names it as its ``header`` draws that strip in
    its header, in a dock its panel's bar or a row under its tabs."""
    extra = _drop_none(keep=keep, text_size=text_size)
    if wrap is not None:
        extra["wrap"] = 1 if wrap else 0
    if autoscroll is not None:
        extra["autoscroll"] = 1 if autoscroll else 0
    if tools is not None:
        extra["tools"] = 1 if tools else 0
    return node("post", id=id, **extra, **props)


def tabs(*pages, titles, index: int | None = None, id: int | None = None,
         **props) -> View:
    """**Tabs**: a row of ``titles`` over the ``pages`` they show, one at a time.

    A shortcut onto the model -- a `choice` in its ``"tabs"`` view and the
    ``index`` of a `stack` over one `param` -- so it adds nothing to the wire:
    the hidden pages keep their place in the tree, and flipping one costs no
    round trip through this script. ``index`` is the page shown first, or a
    `param` of the script's, which is then what reads and sets the page."""
    if len(titles) != len(pages):
        raise ValueError(
            f"tabs: {len(titles)} titles for {len(pages)} pages -- one title per page")
    page, own = _page_of(index)
    built = panel(choice(list(titles), view="tabs", index=page),
                  stack(*pages, index=page),
                  flow="col", margin=0, gap=0, id=id, **props)
    built._params = own
    return built


def _page_of(index) -> tuple:
    """The parameter a strip and its pages share, and the list of it where it is
    theirs: the script's own, or one each copy of the view has."""
    if isinstance(index, Param):
        return index, []
    page = param(0 if index is None else index)
    return page, [page]


def pager(*pages, index: int | None = None, id: int | None = None, **props) -> View:
    """A **pager**: the ``pages`` one at a time, over two arrows and the
    position between them.

    The same composition as `tabs`, in the ``"pager"`` view of the `choice`."""
    page, own = _page_of(index)
    built = panel(stack(*pages, index=page),
                  choice([str(n + 1) for n in range(len(pages))], view="pager", index=page),
                  flow="col", margin=0, gap=0, id=id, **props)
    built._params = own
    return built


def toolbar(*children, id: int | None = None, **props) -> View:
    """A **toolbar**: a row of tools as tall as the tools are.

    A shortcut onto a hugging, **packed** ``row`` -- each tool as wide as what
    it says: put flat buttons in it (``flat=True``), a `separator` between the
    groups, and a ``separator(weight=1)`` where the rest should go to the far
    edge."""
    return panel(*children, flow="row", hug=True, pack=True, id=id, **props)


def dialog(*children, title: str | None = None, description: str | None = None,
           alert: bool | None = None, wide: bool | None = None,
           large: bool | None = None, popover: bool | None = None,
           open: bool | None = None,
           flow: str | None = None, id: int | None = None, **props) -> View:
    """A **dialog**: a `layout` that stands over the window and takes every
    press while it exists.

    It is drawn as a card centred over the window -- over the whole dock, for
    a window docked in one -- rather than placed by its parent's flow, as
    wide as a dialog is (``wide`` for one of settings, which is wider) or as
    its content needs, and as tall as its content, with the window dimmed
    behind it; nothing behind it can be reached, by the pointer or by Tab,
    which comes round inside it. ``title`` heads it, and ``description`` is a
    sentence under the title, quieter. As it comes up the keys go to its
    first field, or else to its button marked ``default``; as it goes they
    go back to what had them.

    It is up from the moment it is defined until it is **freed** -- which is
    how it is closed (`clausters.gui.handle.WidgetHandle.free`) -- or until
    its ``open`` is set false. ``open=False`` defines it closed: it is in the
    window, numbered, and takes no room and is not drawn until its ``open``
    is set true, which is how a window holds a dialog from the start and
    brings it up and down with no node defined or freed. Escape, its close
    button and a press beside it ask it to go: the dialog reports
    ``("cancel",)``, and freeing it, or setting its ``open`` false, is
    yours. ``alert`` makes it an **alert
    dialog**, which asks before something is done: it has no close button,
    a press beside it does nothing, and only Escape and its own buttons
    answer it. ``large`` makes it a dialog that holds a browser (a file
    dialog's): as large as the window lets it, a margin round it, up to its
    most, and what in it has a ``weight`` shares the height it gets, so a
    smaller window shortens that part rather than cutting the dialog.
    ``popover`` makes it a **popover**: it stands where the press that
    brought it up was, its corner there as a context menu's is, narrower
    than a dialog, with no close button and nothing dimmed behind it; a
    press beside it asks it to go, as beside any dialog."""
    extra = _drop_none(description=description)
    if alert is not None:
        extra["alert"] = 1 if alert else 0
    if wide is not None:
        extra["wide"] = 1 if wide else 0
    if large is not None:
        extra["large"] = 1 if large else 0
    if popover is not None:
        extra["popover"] = 1 if popover else 0
    if open is not None:
        extra["open"] = 1 if open else 0
    return layout(*children, title=title, flow=flow, modal=True, hug=not large,
                  id=id, **extra, **props)


def waveform(*, autofit: bool | None = None,
             data=None, blob: int | None = None, buffer: int | None = None, segments: dict | None = None,
             path: str | None = None, cache: str | None = None, channels: int | None = None,
             base_bucket: int | None = None, overlay: bool | None = None, folded=None, edited=None,
             layers=None, measure: str | None = None, fills: bool | None = None,
             loudness_target: float | None = None, loudness_scale: float | None = None,
             loudness_ruler: bool | None = None, loudness_stats: bool | None = None,
             ruler: str | None = None,
             ruler_y: str | None = None, bit_depth: int | None = None,
             min: float | None = None, max: float | None = None,
             sample_rate: float | None = None, tempo: float | None = None, tempo_map=None,
             beat_at: float | None = None, quant: float | None = None,
             sel_start: float | None = None, sel_len: float | None = None,
             sel_min: float | None = None, sel_max: float | None = None,
             sel_mask=None,
             playhead_at: float | None = None, playhead: float | None = None,
              cursor: float | None = None,
             playhead_loop_start: float | None = None, playhead_loop_len: float | None = None,
             y_start: float | None = None,
             y_len: float | None = None, link: int | None = None, markers=None, axes: dict | None = None,
             color: str | None = None, id: int | None = None, **props) -> View:
    """The heavy ``waveform`` view, fed its samples one of several ways (in the
    host's precedence order):

    - ``cache`` -- a path to a prebuilt peak-pyramid file (see `peaks_cache_file`)
      the host memory-maps and renders directly; the raw samples are never
      loaded. The most compact **bulk path**: nothing rides OSC. A cache built
      with ``channels > 1`` holds every channel in the one file.
    - ``path`` -- a path to a file of raw little-endian ``f32`` samples (see
      `samples_to_file`, or the server's ``/buffer_export``) the host reads; a
      **multi-megabyte buffer renders with no OSC and no re-send**.
    - ``buffer`` -- a server buffer number; the host fetches its samples from the
      audio server over OSC (it must be started with ``--server``). The async
      fallback when a shared file is not available.
    - ``data`` -- a small list of floats embedded inline in the JSON;
    - ``blob`` -- the index of a binary blob carried beside the JSON in the same
      ``/gui_def`` message (see `samples_to_blob` and `GuiHost.define`).

    ``channels`` is the interleaved channel count of ``path``/``data``/``blob``
    (default 1): **every** channel is kept and drawn -- stacked lanes sharing the
    time axis by default, or per-color overlaid traces with ``overlay=True``.

    ``layers`` is the stack the picture is, back to front -- ``"peak"`` (the
    envelope), ``"rms"`` (the level body), ``"signal"`` (the reconstruction
    between the samples), the loudness curves, ``"spectrogram"`` (the texture),
    as one space-separated string or as a list whose entries may say what a
    layer does with itself (``alpha``, ``visible``, ``solo``, ``y``). The
    default is ``"peak rms"``, and ``measure`` is the same prop under its
    older name; the whole of it is in `signal`. A stack is a prop of *one* view
    and not two views layered -- a view paints its own field before it draws, so
    the second would hide the first.
    ``base_bucket`` sets the peak-pyramid bucket size (default 256); for ``path``
    it also keys the sibling cache the host writes beside the file.

    The rulers (each in its own strip beside the view, each independently
    switchable off, all live via ``GuiHost.set`` -- so a menu or button in the
    same GUI can retune them): ``ruler`` labels the time axis -- ``"time"``
    (the default; clock time, using ``sample_rate`` or the rate the source
    brings), ``"samples"``, ``"beats"`` (musical time: ``tempo`` in beats per
    second, or ``tempo_map`` for a tempo that changes, ``beat_at`` the beat
    position of sample 0, ``quant`` the beats per bar, labels ``bar:beat``), or
    ``"off"``. Those are the **ruler's configuration**, like the units of
    ``ruler_y``: over data that is in beats (a timeline) they are read from the
    data -- its map -- and over data that is not they are a presentation choice,
    never a tempo the data holds.
    ``ruler_y`` labels the amplitude axis -- ``"norm"`` (the default;
    normalized [-1, 1]), ``"db"`` (dBFS), ``"bits"`` (integer sample values at
    the ``bit_depth`` resolution, default 16), ``"percent"`` (0-100% of full
    scale), or ``"off"``. It **labels** the axis and does not map it: the
    picture is linear in amplitude whichever unit is named, and ``"db"`` is a
    ladder of rungs drawn at the amplitudes those decibels are. So what a
    reading names and what an edit writes at a height are one value, and editing
    is in linear amplitude and only there.

    ``min``/``max`` are the **value domain** the trace is drawn over, ``[-1,
    1]`` (full-scale audio) when omitted. A named domain is **ruled with its
    own numbers** whatever ``ruler_y`` says, since ``"db"``, ``"bits"`` and
    ``"percent"`` are units of full scale.

    A column is the **min/max of what the signal did in that pixel**, never
    extended to the zero line: the solid body of a zoomed-out waveform is the
    data filling it, not a fill the drawing adds -- which is why a subsonic
    signal (a 1 Hz curve, whose samples do not fit the screen either) draws as
    the curve it is. Zoom in far enough that consecutive samples stand apart
    and each one is **marked with a dot**: the line between them is
    interpolation, the dots are the data.

    The rest of the editor chrome: ``sel_start``/``sel_len`` set the selection
    in samples (dragging on the view updates it and emits
    ``/gui_event id "selection" start len``; Shift+drag pans, the wheel zooms).
    A selection is a **count of samples**: ``sel_len`` is how many it holds and
    ``sel_start`` is the first, snapped whether set from here or swept with the
    pointer -- never a band of pixels standing between two samples. A sweep takes
    the samples it passed over, so one joins when the cursor reaches it.
    ``sel_min``/``sel_max`` restrict it on the **value axis**, in the domain's
    own units: a sweep with height reports them as two further arguments
    (``"selection" start len min max``) and draws the band as the rectangle it
    is, while a sweep along one height reports the two numbers it always did.
    An empty or inverted pair is no restriction, which is the default.
    ``sel_mask`` is a **shape** inside that rectangle, as the ``lasso`` step
    draws one: ``{"cols", "rows", "bits"}``, a grid of cells whose bits run
    along each row, the first the lowest, eight to a byte from the least
    significant. ``""`` is none.
    ``playhead_at`` draws a playhead tracking the engine sample clock: pass the
    ``/clock_query`` sample value that corresponds to buffer position 0 (negative or
    omitted = no playhead). ``playhead`` is the **static** counterpart -- a
    position in samples where a located, stopped transport parks the line
    (negative = none); it stands still while ``playhead_at`` is off, so a
    paused cursor does not drift with the clock.

    ``cursor`` is the **other line**: the **position cursor**, in samples
    (negative = none), where a playback starts and where a paste lands. It is
    the one a hand *places* -- by a click that landed on **nothing**: the time
    ruler, the slack between boxes, a grid nothing is drawn on. A click *on*
    something is that thing's and moves no line. The two playhead props, by
    contrast, are one line in two states and both say where the *music* is. So the content never moves it, playing never moves
    it, and it stays where it was put; a click that lands mid-playback moves
    the mark and leaves the sound alone. Group-wide like the rest of the axis'
    state, and reported as ``/gui_event id "locate" position`` when a click
    places it.
    ``playhead_loop_start``/``playhead_loop_len`` (in
    samples) make that sweep **wrap** inside the region instead of running
    straight past it -- what a looping playback does, so playing a selection on
    a loop can be followed on the same one anchor and still costs no message
    per frame; a non-positive length is the straight pass. ``y_start``/``y_len`` set the **vertical view
    window** -- the visible slice of the amplitude axis, in normalized display
    units where ``0, 1`` (the default) is the full axis: the wheel over the
    y-ruler strip zooms it, dragging the strip pans it, and every change is
    reported as ``/gui_event id "view_y" y_start y_len`` (a non-positive
    ``y_len`` resets to the full axis). The zoom is **symmetric about zero** --
    it keeps the window's centre, so on a multichannel file every channel's
    zero line stays at the centre of its own lane and the traces grow and
    shrink in place; drag the strip to reach an off-centre region.

    ``link`` puts the view in a shared **navigation group**: every timeline
    view (waveform or spectrogram, in any window) declaring the same ``link``
    id shares one horizontal view, selection and playhead -- a zoom, pan or
    drag-selection on any member moves all of them, and setting
    ``view_start``/``view_len`` (samples; a non-positive ``view_len`` resets
    to the whole timeline), ``sel_start``/``sel_len`` or ``playhead_at`` via
    ``GuiHost.set`` on any member applies group-wide. Events still emit once,
    with the interacted member's id. Membership is live: set ``link`` to
    another group id to move the view, or to a negative value to unlink it
    (it keeps the view it had). Only the vertical window ``y_start``/``y_len``
    stays per-view."""
    extra = _drop_none(data=_samples_arg(data),
                       blob=blob, buffer=buffer, segments=segments, path=path, cache=cache,
                       channels=channels, base_bucket=base_bucket, folded=_channel_list(folded),
                       edited=_channel_list(edited),
                       layers=layers, measure=measure,
                       loudness_target=loudness_target, loudness_scale=loudness_scale,
                       color=color)
    extra.update(_axes(axes, markers=_held(markers, _flat_markers), ruler=ruler, ruler_y=ruler_y, bit_depth=bit_depth,
                       min=min, max=max, autofit=autofit,
                       sample_rate=sample_rate, tempo=tempo,
                       tempo_map=_tempo_map(tempo_map), beat_at=beat_at,
                       quant=quant, sel_start=sel_start, sel_len=sel_len,
                       sel_min=sel_min, sel_max=sel_max, sel_mask=_mask_arg(sel_mask),
                       playhead_at=playhead_at, playhead=playhead, cursor=cursor,
                       playhead_loop_start=playhead_loop_start,
                       playhead_loop_len=playhead_loop_len,
                       y_start=y_start, y_len=y_len, link=link))
    for key, flag in (("overlay", overlay), ("fills", fills),
                      ("loudness_ruler", loudness_ruler),
                      ("loudness_stats", loudness_stats)):
        if flag is not None:
            extra[key] = 1 if flag else 0
    return node("signal", id=id, view="trace", **extra, **props)


def spectrogram(*, autofit: bool | None = None,
                data=None, blob: int | None = None, buffer: int | None = None, segments: dict | None = None,
                path: str | None = None, cache: str | None = None, channels: int | None = None,
                folded=None, edited=None, window_size: int | None = None, hop: int | None = None,
                sample_rate: float | None = None, db_floor: float | None = None,
                db_ceil: float | None = None, freq_scale: str | None = None,
                log_freq: bool | None = None, colormap: int | None = None,
                wintype: int | None = None, normalize: bool | None = None,
                interpolate: bool | None = None, tuning: float | None = None,
                layers=None,
                ruler: str | None = None, ruler_y: str | None = None, tempo: float | None = None, tempo_map=None,
                beat_at: float | None = None, quant: float | None = None,
                sel_start: float | None = None, sel_len: float | None = None,
                sel_min: float | None = None, sel_max: float | None = None,
                sel_mask=None, brush: float | None = None, edit_window: int | None = None,
                playhead_at: float | None = None, playhead: float | None = None,
              cursor: float | None = None,
                playhead_loop_start: float | None = None,
                playhead_loop_len: float | None = None, y_start: float | None = None,
                y_len: float | None = None, link: int | None = None, markers=None, axes: dict | None = None,
                color: str | None = None, id: int | None = None, **props) -> View:
    """The heavy ``spectrogram`` (STFT time-frequency) view, fed like the
    `waveform`: a ``path`` of raw little-endian ``f32``, a server
    ``buffer``, inline ``data``/``blob``, or a prebuilt single-channel STFT
    ``cache`` file (`spectrogram_cache_file` writes one). ``channels``
    de-interleaves the source (default 1); each channel gets its own analysis,
    drawn as stacked lanes sharing the time axis.

    The analysis: ``window_size`` is the FFT size (a power of two, default
    1024) and ``hop`` the frame advance (default ``window_size // 2``; raised
    only for a take longer than a transform keeps, some six minutes at the
    defaults -- the host shows the stretch on screen at the detail the screen
    can show, so a take's length does not coarsen it). ``sample_rate``
    places the frequency axis for ``path``/inline sources (a fetched ``buffer``
    brings its own rate). The display is live (``GuiHost.set``): the dB window
    ``[db_floor, db_ceil]`` (default ``-90``/``0``) controls contrast,
    ``freq_scale`` picks the frequency axis, ``"log"`` (the default),
    ``"linear"``, ``"mel"``, ``"bark"`` or ``"note"`` (``log_freq`` is the
    legacy boolean alias for the first two), and ``colormap`` picks 0
    viridis / 1 magma / 2 grayscale. ``"note"`` spans the MIDI notes 0 to
    127 with an even step a semitone (about 8 Hz to 12.5 kHz), its ruler
    naming the equal-tempered notes at ``tuning``, the reference A4 in hertz
    (default 440). ``wintype`` is the analysis window's shape, as
    an FFT's: ``0`` Hann (the default), ``-1`` rectangular, ``1`` sine, ``2``
    Welch, ``3`` Hamming, ``4`` Blackman. ``normalize`` draws each frequency
    band at its own scale, its loudest at the top of the colours, so a band
    with little energy is not left dim beside a loud one. Every pixel shows
    a magnitude the analysis measured, a bin or a column larger than a pixel
    drawn as a block; ``interpolate`` draws it smooth instead, a curve
    through the bins and a line between the columns, which shows between
    them values nothing measured.

    The rulers ride their own strips beside the view: ``ruler_y`` (``"hz"``,
    the default, or ``"off"``) draws the frequency ruler, its tick positions
    following ``freq_scale``; ``ruler`` labels the time axis exactly as on the
    `waveform` (``"time"``/``"samples"``/``"beats"`` with
    ``tempo`` (beats per second), ``beat_at`` and ``quant`` (**beats per bar**, the grid a ``bar:beat`` label counts on -- not a length in samples), or ``"off"``). The rest of the editor
    chrome (``sel_start``/``sel_len``, ``playhead_at``/``playhead`` and their
    ``playhead_loop_start``/``playhead_loop_len`` region, drag-to-select /
    Shift+drag pan / wheel zoom) also works exactly as on the `waveform` --
    ``sel_min``/``sel_max`` restricting the selection to a band of the value
    axis, which here is a band of **frequencies**, in hertz, whole bins of the
    analysis; ``sel_mask`` a shape inside it, and ``brush`` how wide the
    ``brush`` step paints, in pixels (``edit_window`` is the analysis window
    an edit of the region is made with, where it is not the picture's: the
    status bar says how far past the region it reaches) --
    including the vertical view window ``y_start``/``y_len``, which here
    slices the **frequency display axis** (normalized, ``0, 1`` = the full
    axis, whatever the ``freq_scale``): wheel over the Hz-ruler strip zooms,
    dragging it pans, changes emit ``/gui_event id "view_y" y_start y_len``.

    ``link`` joins a shared navigation group exactly as on the `waveform` --
    the classic composition is a waveform lane and a spectrogram lane of the
    same render under one ``link``, scrolling and selecting in lockstep.

    ``layers`` puts the texture in a **stack** with everything else a signal
    view can draw, which is how the wave goes *over* the spectrogram rather
    than beside it: ``layers=["spectrogram", {"draw": "peak", "y": "box"}]`` is
    one element, one time axis, one selection, one playhead. The prop is
    documented whole in `signal`; the ``y`` is what keeps two quantities off
    one vertical."""
    extra = _drop_none(data=_samples_arg(data),
                       blob=blob, buffer=buffer, segments=segments, path=path, cache=cache,
                       channels=channels, folded=_channel_list(folded),
                       edited=_channel_list(edited), window_size=window_size, hop=hop,
                       db_floor=db_floor, db_ceil=db_ceil, freq_scale=freq_scale,
                       colormap=colormap, wintype=wintype, tuning=tuning,
                       layers=layers, brush=brush, edit_window=edit_window, color=color)
    extra.update(_axes(axes, markers=_held(markers, _flat_markers), ruler=ruler, ruler_y=ruler_y, sample_rate=sample_rate,
                       tempo=tempo, tempo_map=_tempo_map(tempo_map),
                       beat_at=beat_at, quant=quant, autofit=autofit,
                       sel_start=sel_start, sel_len=sel_len,
                       sel_min=sel_min, sel_max=sel_max, sel_mask=_mask_arg(sel_mask),
                       playhead_at=playhead_at, playhead=playhead, cursor=cursor,
                       playhead_loop_start=playhead_loop_start,
                       playhead_loop_len=playhead_loop_len,
                       y_start=y_start, y_len=y_len, link=link))
    if log_freq is not None:
        extra["log_freq"] = 1 if log_freq else 0
    if normalize is not None:
        extra["normalize"] = 1 if normalize else 0
    if interpolate is not None:
        extra["interpolate"] = 1 if interpolate else 0
    return node("signal", id=id, view="spectrogram", **extra, **props)


def meter(bus: int = 0, *, rate: str = "audio", channels: int | None = None,
          scale: str | None = None, floor_db: float | None = None,
          bits: int | None = None, hold: float | None = None,
          decay: float | None = None, clip: int | None = None,
          source: "str | int | None" = None,
          ruler: "bool | str | None" = None, readout: bool | None = None,
          reading: bool | None = None, peak: str | None = None,
          min: float | None = None,
          max: float | None = None, origin: str | None = None,
          zones: "bool | list[tuple[float, str] | tuple[float, str, str | float]] | None" = None,
          view: str | None = None, frame: bool | None = None,
          label: str | None = None, color: str | None = None,
          id: int | None = None, **props) -> View:
    """A level ``meter`` on ``bus``, read from the audio server's shared-memory
    segment each frame (zero OSC messages; the host must be started with
    ``--shm`` pointing at the server's segment).

    At ``rate="audio"`` (the default) it meters an **audio** bus -- bus 0 is the
    first hardware output, so ``meter()`` is the console meter on the left out
    -- reading the level the server publishes per block. That level is the
    **peak of every sample of the block**, held with a decay, so a transient is
    caught even though the display refreshes far slower than the engine. At
    ``rate="control"`` it reads a control bus's current value instead: pair that
    with the `meter` UGen, which applies the same ballistics to any signal.
    ``channels`` meters that many **adjacent** buses, one column each.

    **The scale.** An audio level is an amplitude, so it is drawn in
    **decibels**; a control bus carries whatever the script put there, so it is
    drawn over ``min``..``max`` (default ``0``/``1``). ``scale="db"`` or
    ``"linear"`` settles it either way. A decibel meter bottoms out at
    ``floor_db`` (-60 dB, the strip a mix is read on) or at the dynamic range of
    a resolution -- ``bits=16`` is -96 dB, ``bits=24`` is -144, and a 32-bit
    float carries a 24-bit significand so it takes 24 as well. ``ruler`` puts
    the numbers on the ``"left"`` (the default for a decibel meter) or the
    ``"right"``, and ``False`` leaves the column bare; a meter with no room for
    them drops them by itself.

    **The peak mark** is the hairline across the column: the loudest reading,
    held ``hold`` seconds (1.5 by default) and then falling at ``decay``
    decibels per second (20, the field's rate). ``hold=0`` draws no mark.

    **The clip lamp** sits over the column and stays lit once the signal was
    flattened, through a pause and a stop, until it is clicked or the transport
    the window reads starts to roll again. It is the lamp of what the bus
    carries: another ``bus`` puts it out, unless ``source`` names what the
    meter is of (a file, a track), and then another ``source`` does and the
    bus may change under it. What counts as an
    over is a **run** of samples at full scale, which only something walking
    samples can see: point ``clip`` at the first of ``channels`` control buses
    written by the `clip_count` UGen and the widget differences the count. With
    no such bus it lights on the level alone reaching the top of the scale,
    which is exact for exceeding full scale and blind to how many samples did.
    The lamp takes a share of the meter's height, so it grows with it, and how
    far past full scale the signal went is written inside it, in decibels: with
    as many decimals as fit, not at all where no readable figure fits, and
    whole in the meter's tip.

    ``readout=False`` drops **every number the meter writes** -- the level at
    its foot and the lamp's figure -- and ``ruler=False`` drops the ladder. The
    two together are a **bare column**, which is a meter and not a degraded one:
    it is what a strip of them down the edge of a track header is, where there
    is no room for either and the picture is the whole of what it has to say.
    The level at the foot is written only where ``reading=True`` asks for it:
    the columns and the ladder already say it. A lamp is a box of a fixed
    size, so its figure (two decimals, ``+1.11``) is written smaller to fit
    it rather than widening the meter, as a ruler's labels are.

    **Sample peak or true peak.** ``peak`` says what the level on the bus is:
    ``"sample"`` (the default, the block's largest sample, which is what an
    audio bus publishes) or ``"true"``, the peak of the reconstructed signal a
    `true_peak` UGen writes to a control bus. A true peak is read against the
    **-1 dBTP** ceiling rather than full scale, so the lamp lights where a
    delivery specification says the signal is too hot. It takes effect with
    ``rate="control"``: an audio meter reads the published sample peak and
    stays a sample meter whatever it is told.

    **A range across zero is a signed value, not a level.** With ``min`` below
    zero and ``max`` above it, the column stands on the zero and runs up or
    down from it, there is no peak mark, and the reading at its foot is the
    channel furthest from zero, sign and all.

    **What is taken away hangs from the top**: ``origin="top"`` turns a plain
    range over, so the column comes down from ``max`` to the value -- a
    compressor's gain reduction, ``meter(bus, rate="control", min=-24, max=0,
    origin="top")``. It is empty at ``max``, one colour, and reads the channel
    most is taken from.

    **The colours** are ``zones``. By default a level is graded -- green is
    headroom, amber is using it, red is about to run out -- and a range across
    zero is one colour. ``zones=True`` grades any meter, a range across zero by
    distance from the zero, the same on both sides; ``zones=False`` is one
    colour. A list of ``(value, colour)`` or ``(value, colour, shape)`` stops
    sets the zones yourself, in the axis' own units (decibels on a decibel
    meter, the value itself on a plain one): each colour starts at its value
    and the first also covers everything below it. ``shape`` is how the colour
    passes to the next stop's: ``"step"`` (the default) holds it to an edge,
    ``"lin"`` blends straight across, and a number bends the blend the way a
    knob's ``curve`` bends its travel. A colour is ``"#rrggbb"`` or the name of
    a theme role (``"meter_low"``, ``"meter_mid"``, ``"meter_high"``), which
    follows the theme. ``[(-1, "#d04040"), (0, "#40c060")]`` colours a signed
    value by its sign, and ``[(-60, "meter_low"), (-18, "meter_low", "lin"),
    (-17, "meter_mid"), (-7, "meter_mid", "lin"), (-6, "meter_high")]`` is
    the level scale itself.

    The meter is **thin**: it asks for one narrow column per channel and its
    ladder's strip, and stays elastic on the height, since a level is read by
    how far up it goes. ``w`` widens it like any other widget.

    ``view="figure"`` writes the level and draws no column: one line, the
    ``label`` at its left and the reading at its right, in the colour of its
    zone where ``zones`` lists them, which is how a mixer says a loudness.

    ``frame=True`` stands the meter on a ground of its own with rounded
    corners, its contents inset from it, which sets it apart from what is
    beside it.
    """
    if view is not None and view not in ("columns", "figure"):
        raise ValueError(
            f"unknown meter view {view!r}; use \"columns\" or \"figure\"")
    extra = _drop_none(channels=channels, view=view, scale=scale, floor_db=floor_db,
                       bits=bits, hold=hold, decay=decay, clip=clip,
                       source=None if source is None else str(source), peak=peak,
                       min=min, max=max, origin=origin, label=label, color=color)
    if readout is not None:
        extra["readout"] = 1 if readout else 0
    if reading is not None:
        extra["reading"] = 1 if reading else 0
    if frame is not None:
        extra["frame"] = 1 if frame else 0
    if isinstance(zones, bool):
        extra["zones"] = 1 if zones else 0
    elif zones is not None:
        extra["zones"] = [[float(stop[0]), *stop[1:]] for stop in zones]
    extra.update(_strips(ruler=ruler))
    return node("meter", bus=bus, rate=rate, **extra, **props, id=id)


def scope(bus: int = 0, *, rate: str = "audio", channels: int | None = None,
          overlay: bool | None = None, layers=None, measure: str | None = None,
          loudness_target: float | None = None, loudness_scale: float | None = None,
          loudness_ruler: bool | None = None, loudness_stats: bool | None = None,
          window_ms: float | None = None,
          trigger: float | None = None, hold: bool | None = None, min: float | None = None,
          max: float | None = None, ruler: "bool | str | None" = None,
          ruler_y: "bool | str | None" = None, label: str | None = None, color: str | None = None,
          axes: dict | None = None, id: int | None = None, **props) -> View:
    """A time-domain ``scope`` over ``channels`` **adjacent** buses starting at
    ``bus`` (bus 0 is the first hardware output), in one of two rates.

    At ``rate="audio"`` (the default) it is a real **oscilloscope**: a
    ``window_ms`` display window (default 20 ms) of each bus's samples, re-read
    every frame and aligned on a rising crossing of ``trigger`` found in the
    **first** channel (default level ``0.0``, with hysteresis; free-running
    when the signal never crosses), so a periodic signal draws a stable trace
    and the channels keep their true relative phase -- a lock/free read-out
    names which mode it is in. Asking to see an audio bus is all a script does:
    the GUI host has the server record it and stops when nothing draws it.

    At ``rate="control"`` it plots the recent history of the control buses
    instead, one sample per frame tick.

    Channels draw as stacked lanes, or as color-coded traces in one field with
    ``overlay``. ``layers`` is the stack drawn on the window, the same prop
    `signal` documents (``measure`` is its older name). ``hold`` freezes the trace. The audio-rate form carries axis
    rulers: ``ruler`` (x, in milliseconds of the window) and ``ruler_y`` (value
    over ``[min, max]``), both shown by default and hidden with ``False`` (or
    ``"off"``). Natively the host reads the samples out of the ``--shm``
    segment with zero messages; in the browser it subscribes ``/bus_tapStream``
    over the server leg. ``min``/``max`` set the vertical range (default the
    bipolar ``-1``/``1``).
    """
    extra = _drop_none(channels=channels, window_ms=window_ms,
                       trigger=trigger, layers=layers, measure=measure,
                       loudness_target=loudness_target, loudness_scale=loudness_scale,
                       label=label, color=color)
    for key, flag in (("hold", hold), ("overlay", overlay),
                      ("loudness_ruler", loudness_ruler),
                      ("loudness_stats", loudness_stats)):
        if flag is not None:
            extra[key] = 1 if flag else 0
    extra.update(_axes(axes, min=min, max=max, **_strips(ruler=ruler, ruler_y=ruler_y)))
    return node("signal", bus=bus, rate=rate, view="trace", **extra, **props, id=id)


def phasescope(bus: int = 0, *, window_ms: float | None = None, hold: bool | None = None,
               label: str | None = None, color: str | None = None,
               id: int | None = None, **props) -> View:
    """A ``phasescope`` (goniometer) of the stereo pair ``bus`` (left) and
    ``bus + 1`` (right) -- the adjacent-channel layout the whole family uses --
    drawn as the 45-degree Lissajous figure: vertical is the mid
    ``(L + R)/sqrt(2)``, horizontal the side ``(R - L)/sqrt(2)``, the audio-engineering
    convention where mono reads as a vertical line, anti-phase as horizontal,
    the left alone leans up to the left, the right alone up to the right, and a
    wide field fills the lozenge. Each pair fades off the trail in
    ``window_ms`` (default 100 ms, at most two seconds; what is older than the
    newest 4800 pairs is drawn as separate points) and a **correlation**
    read-out (Pearson's r over the last 0.6 s, whatever the trail) sits under
    the field. ``hold`` freezes both. Audio rate only. Reads the segment natively (zero
    messages) and ``/bus_tapStream`` in the browser, like the oscilloscope."""
    extra = _drop_none(window_ms=window_ms, label=label, color=color)
    if hold is not None:
        extra["hold"] = 1 if hold else 0
    return node("signal", bus=bus, view="phase", **extra, **props, id=id)


def spectrum(bus: int = 0, *, channels: int | None = None, fft_size: int | None = None,
             db_floor: float | None = None, db_ceil: float | None = None,
             freq_scale: str | None = None, log_freq: bool | None = None,
             averaging: float | None = None, peak_hold: bool | None = None,
             navigable: bool | None = None,
             bands: "list[dict] | None" = None, band_range: float | None = None,
             view_start: float | None = None, view_len: float | None = None,
             ruler: "bool | str | None" = None, ruler_y: "bool | str | None" = None,
             label: str | None = None, color: str | None = None, axes: dict | None = None, id: int | None = None, **props
             ) -> View:
    """A live ``spectrum`` (spectroscope) over ``channels`` **adjacent**
    audio buses starting at ``bus``: one forward FFT per channel per frame of
    the newest ``fft_size`` window (default 2048), magnitudes in dB over
    ``[db_floor, db_ceil]`` (default ``-100``/``0``), the frequency axis on
    ``freq_scale`` -- ``"log"`` (the default), ``"linear"``, ``"mel"`` or
    ``"bark"`` (``log_freq`` is the legacy boolean alias). The channels overlay
    as color-coded curves in one field. ``averaging`` (0..1, default 0.5)
    exponentially smooths each bin so the curve does not flicker; ``peak_hold``
    overlays a slowly decaying peak trace per channel. ``ruler`` (x, in hertz
    on the active scale) and ``ruler_y`` (y, in dB) are shown by default and
    hidden with ``False`` (or ``"off"``). Audio rate only; asking for the bus
    is all a script does, the host has the server record it. The analysis
    reuses the shared-core FFT and Hann window, so it agrees with the
    spectrogram exactly.

    ``navigable`` turns the **frequency axis** into one you can move: drag it
    to pan, wheel over it to zoom under the cursor, ``R`` to see all of it
    again. It needs no history behind it -- unlike a live time axis, every bin
    is there every frame -- so it is one window the view carries alone, in
    normalized units over ``[0, Nyquist]``: ``view_start``/``view_len``
    (``0, 1`` = the whole axis), live via `GuiHost.set` and reported as a
    ``"view_x"`` event. It is off by default; without it this is the watching
    spectroscope it has always been.

    ``bands`` draws an **equalizer's curve** over the spectrum, with a point per
    band that a hand drags: across is its frequency, up and down its gain, and
    the wheel over it its width. Each band is a dict of ``name``, ``freq`` (Hz),
    ``gain`` (dB), ``width`` in the ``unit`` it is said in (``"q"``, the default,
    ``"rq"``, ``"octaves"`` or ``"rs"``), ``shape`` (``"peak"``, the default,
    ``"low_shelf"``, ``"high_shelf"``, ``"low_pass"``, ``"high_pass"``,
    ``"band_pass"``, ``"notch"`` or ``"mid"``), ``on``, and the ends its values
    are held to (``freq_range``, ``gain_range``, ``width_range``). What a hand
    moved is reported as ``"band"``, the band's name and each part that moved
    with its value: ``"band", "low", "freq", 180.0, "gain", -3.0``. The strip on
    the left then rules the gain, ``band_range`` dB each way from zero (24 by
    default), and a ``bus`` of ``-1`` draws the curve with nothing behind it.
    """
    extra = _drop_none(channels=channels, fft_size=fft_size,
                       db_floor=db_floor, db_ceil=db_ceil,
                       freq_scale=freq_scale, averaging=averaging, label=label, color=color,
                       bands=bands, band_range=band_range)
    if log_freq is not None:
        extra["log_freq"] = 1 if log_freq else 0
    if peak_hold is not None:
        extra["peak_hold"] = 1 if peak_hold else 0
    if navigable is not None:
        extra["navigable"] = 1 if navigable else 0
    extra.update(_axes(axes, view_start=view_start, view_len=view_len,
                       **_strips(ruler=ruler, ruler_y=ruler_y)))
    return node("signal", bus=bus, view="spectrum", **extra, **props, id=id)


def nodetree(*, group: int = 0, controls: bool | None = None, label: str | None = None,
             color: str | None = None, id: int | None = None, **props) -> View:
    """A live ``nodetree`` view of the audio server's node tree rooted at ``group``
    (default the root group ``0``). The host mirrors the server's tree over its
    client leg (it must be started with ``--server``), refreshing on node
    creation/removal and a low-rate poll, so group/synth changes and ``/node_set``
    edits show live. ``controls`` (default true) shows each synth's control
    name/value pairs. A read-only view."""
    extra = _drop_none(label=label, color=color)
    if controls is not None:
        extra["controls"] = 1 if controls else 0
    return node("nodes", id=id, group=group, **extra, **props)


def bpf(*, points=None, min: float | None = None, max: float | None = None,
        duration: float | None = None, exp: bool | None = None,
        warp: str | None = None, label: str | None = None,
        color: str | None = None, axes: dict | None = None, id: int | None = None, **props) -> View:
    """A drawable ``bpf`` break-point function -- the envelope editor.

    Breakpoints ``(time, value)`` plus a per-segment shape using the server's
    own envelope shape numbers, evaluated host-side through the same shared
    math the server's ``EnvGen`` plays -- what you draw is what you hear.
    ``points`` accepts either the flat quad list ``[t, v, shape, curve, ...]``
    (the wire form: shapes int, everything else float) or a list of tuples
    ``(time, value)`` / ``(time, value, shape)`` where ``shape`` is an
    `Env`-style curve spec -- a name (``"lin"``, ``"exp"``, ``"sin"``,
    ``"step"``, ``"hold"``, ...) or a numeric curvature. Omitting ``points``
    draws a flat, immediately editable line. See `env_to_points` /
    `points_to_env` for the round trip with `clausters.defs.Env`.

    The widget is general on purpose (the automation-lane shape): values live in
    ``[min, max]`` -- unipolar (the ``0``/``1`` default), bipolar, or any
    parameter span; an on/off lane is the ``"hold"`` shape over ``0``/``1``
    (each point's value held until the next point -- ``"step"``, per the
    SuperCollider semantics, instead jumps to the *target* level at segment
    start, so a step segment shows the next point's value);
    ``exp=True`` gives frequency-like ranges a geometric display scale
    (requires ``0 < min < max``), and ``warp="fader"`` reads a gain from 0 up
    by a `slider`'s fader, in decibels. Times span ``[0, duration]`` (omitting
    ``duration`` fits the last point).

    It is a **view** as well as a picture. Given an axis pair it draws its own
    field with a time strip under it and a value strip left of it
    (``axes={"y": {"unit": "value"}}`` is the plain 1-2-5 ladder a parameter's
    values want, as against the amplitude ones), and it joins the navigation
    group ``link`` names -- so a curve stacked with a `timeruler` shares that
    ruler's window and gutter, and the ruler rules the curve. Both strips
    default **off**, so a bare ``bpf`` is the bare envelope it has always been.

    Editing (drag a point -- times stay monotonic; drag a segment vertically to
    bend its curvature; Ctrl+click adds a point, Ctrl+click on one removes it)
    flows back per the **edit-back pattern**:
    ``/gui_event <id> "points" <t v shape curve ...>`` to the script -- or, when
    the widget is bound (`GuiHost.bind` or an inline ``bind``), the flat list
    is forwarded straight to the audio server after the binding's prefix.
    Setting is live too: ``GuiHost.set(id, points=json.dumps(flat))`` replaces
    the whole list (a ``/gui_set`` value is a scalar, so the array rides as its
    JSON string)."""
    if isinstance(points, Param):
        points._written_as(_flat_points)
    extra = _drop_none(points=_held(points, _flat_points),
                       duration=duration, warp=warp, label=label, color=color)
    extra.update(_axes(axes, min=min, max=max))
    if exp is not None:
        extra["exp"] = 1 if exp else 0
    return node("curve", id=id, **extra, **props)


def _flat_points(points) -> list:
    """Normalizes a `bpf` ``points`` argument to the flat quad list: a flat
    number list is kept (validated to whole quads, shapes coerced int), tuples
    become ``t, v, shape, curve`` with the shape resolved like an `Env` curve
    spec (default linear)."""
    points = list(points)
    if not points:
        return []
    if not isinstance(points[0], (tuple, list)):
        if len(points) % 4 != 0:
            raise ValueError("a flat points list must be [t, v, shape, curve, ...] quads")
        return [int(x) if i % 4 == 2 else float(x) for i, x in enumerate(points)]
    from ..defs.ugens import _resolve_curve  # lazy: keep guidef import-light

    out: list = []
    for p in points:
        t, v = float(p[0]), float(p[1])
        shape, curve = _resolve_curve(p[2]) if len(p) > 2 else (1, 0.0)
        out += [t, v, int(shape), float(curve)]
    return out


def _flat_notes(notes) -> list:
    """Normalizes a ``notes`` argument to the flat **quintuple** wire form
    ``start dur pitch velocity channel`` (the canonical form the host reads for
    both the ``pianoroll`` and the ``clip`` roll). Each note is a
    ``(start, dur, pitch[, velocity[, channel]])`` tuple; a missing velocity
    defaults to 100, a missing channel to 0. ``velocity``/``channel`` stay ints
    so the JSON keeps them integral (the host distinguishes them from the float
    time/pitch)."""
    out: list = []
    for n in notes:
        n = list(n)
        start, dur, pitch = float(n[0]), float(n[1]), float(n[2])
        velocity = int(n[3]) if len(n) > 3 else 100
        channel = int(n[4]) if len(n) > 4 else 0
        out += [start, dur, pitch, velocity, channel]
    return out


def _flat_boxes(boxes) -> list:
    """A patcher's ``boxes`` as the list the wire carries -- each box its own
    ``{"def": name, "inlets": [...], "outlets": [...], "x": ..., "y": ...}`` dict,
    kept verbatim (the schema is the host's, not this client's to reshape)."""
    return list(boxes)


def _flat_cords(cords) -> list:
    """A patcher's ``cords`` as the flat ``[from_box, outlet, to_box, inlet,
    ...]`` int list."""
    return [int(x) for x in cords]


#: The keys of an engraved page the host reads: everything the engraving walk
#: produced except ``notes``, which is the client's own layer. One list, read
#: by the definition, by a live ``display_list`` replacement
#: (`page_json`) and by a source's expansion, so a key
#: the walk adds reaches the host by every path or by none.
SCORE_PAGE = ("vb", "glyphs", "prims", "cursors", "step", "elements",
              "systems", "kinds")


def _score_props(display_list) -> dict:
    """An engraved page as the props a **definition** carries it in: the wire
    spells a `score`'s drawing as one key per part of the display list
    (`SCORE_PAGE`), and `GuiHost.set` spells the same page as the one
    ``display_list``.

    Three of them are not drawing layers but what the engraving walk knows and
    a renderer cannot re-derive -- to the host an id is an id, and a staff's
    lines carry the staff's: ``elements``, the ids that name a **sounding
    element**, which lets a press on blank paper say which element it fell
    after; ``systems``, which tells a grand staff from two systems; and
    ``kinds``, what each id is, which decides what a hand may do to it."""
    dl = dict(display_list or {})
    return _drop_none(**{key: dl.get(key) for key in SCORE_PAGE})


#: The **structure** props a `Source` may stand in for: for each one, how a
#: value of it normalizes to the props a definition carries, and the node keys
#: that expansion occupies (all but the engraved page write the prop they are
#: named by). A structure has one way to travel -- its own prop -- so unlike the
#: sample carriers there is nothing to choose, and what the source adds is that
#: the payload stays addressable after the definition is written.
_STRUCTURES = {
    "points": (lambda v: {"points": _flat_points(v)}, ("points",)),
    "notes": (lambda v: {"notes": _flat_notes(v)}, ("notes",)),
    "osc": (lambda v: {"osc": _flat_osc(v)}, ("osc",)),
    "boxes": (lambda v: {"boxes": _flat_boxes(v)}, ("boxes",)),
    "cords": (lambda v: {"cords": _flat_cords(v)}, ("cords",)),
    "display_list": (_score_props, SCORE_PAGE),
}

#: The structure prop names, in the order a message names them.
STRUCTURE_PROPS = tuple(_STRUCTURES)


def _held(value, flatten):
    """A structure argument as it goes into the node: a `Source` passes through
    untouched (`node` expands it into the props it carries), anything else is
    normalized here -- the same call the source would have made."""
    if value is None or isinstance(value, (Source, Param)):
        return value
    return flatten(value)


def _flat_markers(markers) -> list:
    """Normalizes a ``markers`` argument to the flat ``time, label, color``
    triples the host reads.

    Each marker is ``(time, label, color)``, ``(time, label)`` or a bare
    ``time``; a missing label is ``""`` (the host numbers one it adds itself)
    and a missing colour ``""`` (the theme's flag)."""
    out: list = []
    for m in markers:
        if isinstance(m, (tuple, list)):
            time = float(m[0])
            label = str(m[1]) if len(m) > 1 and m[1] is not None else ""
            color = str(m[2]) if len(m) > 2 and m[2] is not None else ""
        else:
            time, label, color = float(m), "", ""
        out += [time, label, color]
    return out


def _flat_osc(osc) -> list:
    """Normalizes an ``osc`` argument to the flat ``time, label`` pairs the host
    reads. Each event is a ``(time, label)`` tuple or a bare ``time`` (no
    label); the label is coerced to a string (``""`` = none)."""
    out: list = []
    for e in osc:
        if isinstance(e, (tuple, list)):
            time = float(e[0])
            label = str(e[1]) if len(e) > 1 and e[1] is not None else ""
        else:
            time, label = float(e), ""
        out += [time, label]
    return out


def plot(*, data=None, blob: int | None = None,
                 path: str | None = None, cache: str | None = None,
                 buffer: int | None = None, channels: int | None = None, view: str | None = None,
                 overlay: bool | None = None, layers=None, measure: str | None = None,
                 sample_rate: float | None = None,
                 min: float | None = None, max: float | None = None, ruler: str | None = None,
                 ruler_y: str | None = None, fft_size: int | None = None,
                 db_floor: float | None = None, db_ceil: float | None = None,
                 freq_scale: str | None = None, label: str | None = None, color: str | None = None,
                 navigable: bool | None = None,
                 axes: dict | None = None, id: int | None = None, **props) -> View:
    """A ``plot`` of a signal: x/y rulers, multichannel lanes and a hover
    readout over the catalog's "plot of an NRT-generated signal/file".
    Still by default, with no zoom, pan or edit; ``navigable=True`` makes it the
    `waveform`'s view, which zooms and pans its time axis with the audio
    editor's rulers and gestures (and a spectrum, its frequency axis). Its
    samples come from:

    - ``path`` -- a file of raw little-endian ``f32`` (see `samples_to_file`, or
      an NRT render written out) the host reads; the **bulk path**, no
      OSC. ``channels`` (default 1) de-interleaves it -- **every** channel is
      drawn, as stacked lanes or as ``overlay=True`` per-color traces.
    - ``cache`` -- a peaks cache written beside the take, and ``buffer`` -- a
      server buffer the host fetches over its own leg. The same two sources the
      `waveform` reads: a plot and a waveform are one element seen with and
      without navigation, so they take the same sources.

    ``layers`` is the stack drawn on the field, exactly as on the `waveform`
    (``measure`` is its older name); a plot is the same element without
    navigation, so it draws the same layers.
    - ``data`` -- a small list of floats inline in the JSON;
    - ``blob`` -- the index of a binary blob carried beside the JSON (see
      `samples_to_blob` and `GuiHost.define`).

    ``view`` picks the presentation (the set is host-extensible; live via
    ``GuiHost.set``):

    - ``"signal"`` (default) -- value against time/index. The whole sequence is
      always drawn (a polyline when it fits the width, a min/max envelope per
      pixel column when it does not -- no visual aliasing). The value axis is
      ``[min, max]``; **omit either side and it auto-fits to the data** (the
      arbitrary-range sequence case, e.g. the values of a ``pwhite``); set a
      side back to auto live with ``GuiHost.set(id, min="auto")``. Navigable,
      an omitted side is full scale over audio and fitted to the data on a
      value axis (``ruler_y="value"``).
    - ``"spectrum"`` -- the averaged magnitude spectrum of the (short) signal,
      one curve per channel: dB over ``[db_floor, db_ceil]`` (an omitted side
      fits the levels the analysis reached, and ``"auto"`` releases one live)
      against frequency on ``freq_scale`` -- ``"log"`` (the
      default), ``"linear"``, ``"mel"`` or ``"bark"`` -- analyzed host-side at
      ``fft_size`` (a power of two, default 2048) with the same shared-core
      FFT the spectrogram uses, so the two agree bin for bin.

    The rulers sit in their own strips and are live: ``ruler`` labels the x
    axis -- ``"samples"`` (index counts; what an unknown rate falls back to),
    ``"time"`` (the default; clock time when ``sample_rate`` is given) or
    ``"off"`` -- and ``ruler_y`` (``"off"`` to hide) labels the value axis (dB
    on the spectrum view). ``ruler_y="value"`` says the samples are plain
    values rather than audio, such as a sequence or an envelope: no marks past
    full scale and no curve reconstructed between the samples, which belong to
    audio. ``sample_rate`` also places the spectral frequency
    axis. Hovering the body shows a hairline plus the exact value under the
    cursor: sample index/time and the **sample's value** on the signal view,
    the bin's frequency (per the scale) and level in dB on the spectrum view.
    """
    extra = _drop_none(data=_samples_arg(data),
                       blob=blob, path=path, cache=cache, buffer=buffer,
                       channels=channels, fft_size=fft_size,
                       db_floor=db_floor, db_ceil=db_ceil, freq_scale=freq_scale,
                       layers=layers, measure=measure, label=label, color=color)
    extra.update(_axes(axes, ruler=ruler, ruler_y=ruler_y, sample_rate=sample_rate,
                       min=min, max=max))
    if overlay is not None:
        extra["overlay"] = 1 if overlay else 0
    # A plot is the trace (or the spectrum) of a signal; whether it
    # navigates is a capability, not a different element.
    return node("signal", id=id, view=_PLOT_VIEW.get(view or "signal", view),
                navigable=1 if navigable else 0, **extra, **props)


def score(*, display_list: dict | None = None, playhead: float | None = None,
          playhead_at: float | None = None, playhead_loop_start: float | None = None,
          playhead_loop_len: float | None = None, sample_rate: float | None = None,
          selected: str | None = None, editable: bool | None = None,
          entry: bool | None = None, edit_cursor: dict | str | None = None,
          color: str | None = None, id: int | None = None, **props) -> View:
    """An engraved music-notation ``score`` page.

    The host is only the renderer: it fits the engraved page into the widget
    and tessellates every primitive into the same triangle mesh the rest of the
    chrome uses (glyph outlines and engraving fills through a fill tessellator,
    staff lines and stems as thick-line quads), so notation draws through one
    pipeline natively and in the browser.

    ``display_list`` is the semantic engraving the host consumes, a dict with
    ``vb`` (the ``[width, height]`` page-unit viewBox), ``glyphs`` (a SMuFL
    codepoint-to-outline table) and ``prims`` (the placed glyphs, lines and
    fills). Build it from a score with `clausters.notation.engrave`, which
    drives verovio -- an optional dependency the host never needs.

    Every primitive carries the MEI ``xml:id`` it was engraved from, and that id
    is what a **click** reports: pressing the page emits an ``"element"`` event
    carrying the id under the cursor (the smallest one, so a notehead wins over
    the staff line it sits on), and an empty id when the press lands on blank
    paper. The clicked element is highlighted; ``selected`` sets or clears that
    highlight from the script (``GuiHost.set(score_id, selected="")`` clears
    it). Since the id is the client's own, a driver resolves it straight back to
    the note in its score -- the seam the editing round trip is built on.

    **Editing is opt-in** with ``editable=True``. On an editable score a drag on
    an element moves it up or down the staff in whole diatonic steps, drawn as it
    goes, and the release emits ``"transpose" <xml:id> <position>`` -- the staff
    position the note **reaches**, in whole steps from its staff's top line,
    positive upward. It is absolute rather than a displacement, so a resend
    cannot move the note twice and one arriving after the page was re-engraved
    still lands where it says. The host owns
    no score, so that event is a request, not a result -- the driver applies it
    (`clausters.notation.Score.transpose_to` takes exactly those two
    arguments)
    and sends the re-engraved page back with
    ``GuiHost.set(score_id, display_list=page_json(dl))``, which
    replaces the drawing in place. The displacement stays drawn until that page
    arrives, so the note never flicks back to its old pitch; the playhead and
    the selection survive it, so the edited note stays selected. **Default (a
    plain view): a drag does nothing** -- the host cannot fulfil an edit the
    driver will not apply, so a read-only page must not offer the gesture.
    Selection and the ``"element"`` click are *not* gated by ``editable``:
    inspecting a page (clicking a note to hear it) is not editing it. Toggle it
    live with ``GuiHost.set(score_id, editable=True)``.

    **Note entry is a mode**, ``entry=True``, and its own flag rather than a
    second meaning for ``editable`` because it takes over the page's every
    press. In it a plain press on a staff -- a line, a space, a note or a rest
    -- emits ``"enter" <xml:id> <position> <staff>``: the sounding element
    whose column the press fell in (empty on a staff with nothing on it), the
    staff position in whole steps from the top line, and which staff, counted
    from the top of its system. It selects nothing and never drags; a press
    with Ctrl or Shift still selects. The host names a *place* and nothing
    more: a staff position is not a pitch until something knows the clef and
    the key, and a duration is a choice nobody made by clicking. Both are the
    driver's, which is the same line every other score gesture draws -- and
    `clausters.notation.enter` is what turns the three into an operation
    (``item=``, ``position=``, ``staff=``).

    ``edit_cursor`` draws where note entry writes next, as the driver keeps
    it: ``{"at": xml_id, "staff": n}`` covers that element's column on staff
    ``n`` of its system, ``"end": True`` stands just past it -- where a voice
    that has run out goes on --, ``"into": share`` stands that share (0 to 1)
    of the way from it to what is drawn next -- a time inside a long rest --
    and ``""`` draws none.

    The **playback cursor** rides the display list's ``cursors`` track (the
    engraved timemap: musical time in ms to the placed x of the event sounding
    then), and it is driven exactly like the timeline views':

    - ``playhead_at`` -- the engine sample-clock value at score time 0. Set it
      once when a pass starts (``server.request("/clock_query", ...)``) and the cursor
      *sweeps* on its own, since the host reads the clock every frame; a
      negative value stops it. ``sample_rate`` converts clock to musical time
      (omitted / ``0`` = the server's own rate).
    - ``playhead`` -- a **static** time in ms, for a stopped transport located on
      a note (negative = no cursor). It stands still while ``playhead_at`` is
      off, so a paused cursor does not drift with the clock.
    - ``playhead_loop_start``/``playhead_loop_len`` -- a **loop region** in ms:
      the sweep wraps inside it instead of running off the page, so a repeated
      passage keeps the cursor on it. A non-positive length is the straight
      pass.

    All are settable live with ``GuiHost.set(score_id, playhead_at=...)``.
    """
    extra = _drop_none(color=color, playhead=playhead, playhead_at=playhead_at,
                       playhead_loop_start=playhead_loop_start,
                       playhead_loop_len=playhead_loop_len,
                       sample_rate=sample_rate, selected=selected,
                       editable=editable, entry=entry, edit_cursor=edit_cursor)
    if isinstance(display_list, Source):
        extra["display_list"] = display_list   # `node` expands it into the five
    else:
        extra.update(_score_props(display_list))
    return node("score", id=id, **extra, **props)


def score_view(display_list, *, scroll_id: int | None = None,
               score_id: int | None = None, name: str | None = None,
               scroll_name: str | None = None,
               width: float = 1000.0, zoom: bool = True,
               sample_rate: float | None = None,
               editable: bool | None = None,
               entry: bool | None = None) -> dict:
    """Wrap an engraved ``display_list`` in a `scroll` sized to the page, ready
    to drop into a window. The page is a dict, or a
    `clausters.gui.guidef.Source` holding one so a re-engrave reaches the
    definition and every window at once (``source(display_list=...)``). The content area is ``width`` wide and as tall as the
    page's aspect needs, so a multi-system score scrolls down the systems.

    ``zoom`` enables cursor-anchored zoom to read a dense passage, and it also
    decides the pan axes: **zoomed in, the page is wider than the view**, so x
    has to pan too (``axis="both"``); without zoom the page always fits the
    width and only y can move (``axis="y"``, a plain vertical scroll view).

    ``sample_rate`` is the rate the playback cursor reads the engine clock
    through (omitted = the server's own). ``editable`` opts the page into pitch
    editing (`clausters.gui.guidef.score`): left off, a drag does nothing and the
    view is read-only, which is what a plain plot of a score wants; a driver that
    applies the ``"transpose"`` round trip passes ``editable=True``. ``entry``
    puts it in **note entry**: a press on a staff reports
    ``"enter" <xml:id> <position> <staff>`` -- the element whose column it fell
    in, a place and not a note, since the pitch needs the clef and the key and
    the duration is nobody's until a driver chooses one.

    Returns the `scroll` node. ``scroll_id``/``score_id`` name the two widgets by
    hand; left ``None`` the host assigns them when the tree is opened. ``name``
    tags the inner `score` so a driver can address it by name -- the page the
    transport anchors, and the one a re-engrave pushes back -- instead of tracking
    its id (``win[name].set(display_list=...)``). ``scroll_name`` tags the
    **scroll**, which a driver needs for one thing: **the page is drawn to fit
    the box it is given**, so an edit that adds a system would shrink the whole
    engraving to keep it inside. Growing the box with the page instead keeps the
    drawn size fixed and lets the scroll do what it is for::

        h = round(width * vb[1] / vb[0], 1)
        win[name].set(h=h)
        win[scroll_name].set(content_h=h)

    Left out, the view fits whatever it is sent, which is what a page that is
    never edited wants."""
    # The scroll is sized from the page, so the size has to be readable here
    # whether the page arrived as a dict or as a `clausters.gui.guidef.Source`
    # holding one -- the source's own expansion is what a definition carries.
    page = display_list.props() if isinstance(display_list, Source) else display_list
    vb = page.get("vb") or [1.0, 1.0]
    aspect = (vb[1] / vb[0]) if vb[0] else 1.0
    height = round(width * aspect, 1)
    return scroll(
        score(id=score_id, name=name, display_list=display_list,
              sample_rate=sample_rate, editable=editable, entry=entry,
              x=0.0, y=0.0, w=width, h=height),
        id=scroll_id, name=scroll_name, axis="both" if zoom else "y", zoom=zoom,
        content_w=width, content_h=height,
    )


def page_json(display_list: dict) -> str:
    """The **drawing** layers of ``display_list`` as the JSON string a live
    ``GuiHost.set(score_id, display_list=...)`` takes -- how a re-engraved page
    replaces the one on screen after an edit, without redefining the window.

    The same layers `clausters.gui.guidef.score` sends when it builds the
    widget, so the widget looks the same either way: the client-side ``notes``
    stay here, and so does the host's own chrome (the playhead and the
    selection survive the replacement, which is what keeps the edited note
    selected across the round trip).
    """
    return json.dumps({k: display_list[k] for k in SCORE_PAGE
                       if k in display_list})

def timeruler(*, h: float | None = None, autofit: bool | None = None, cursor: float | None = None,
              ruler: str | None = None, dir: str | None = None, sample_rate: float | None = None,
              tempo: float | None = None, tempo_map=None, beat_at: float | None = None, quant: float | None = None,
              link: int | None = None, theme: dict | None = None, color: str | None = None,
              markers=None, axes: dict | None = None, id: int | None = None, **props) -> View:
    """A free-standing **time ruler**: the shared axis drawn as a strip the
    document places -- a DAW's ruler above its tracks.

    A view's own ``ruler`` is a strip reserved out of *that view's* height, so
    ruling a stack of views means choosing one to carry it and to pay for it,
    and the strip then sits wherever that view sits -- between two of them,
    unless it is the last. This widget has a box of its own instead: put it
    above the views and none of them loses a pixel.

    It reads the axis of the navigation group named by ``link``, so it labels
    exactly what those lanes show and moves with them. With **no** ``link`` it
    joins the window's lanes on its own -- a free-standing ruler exists to rule
    them -- so a ruler dropped under a stack needs nothing said; pass a ``link``
    id only to follow a group that is not this window's lanes. ``ruler`` is the unit (``"time"`` the default, ``"samples"``,
    ``"beats"``), with ``sample_rate`` labelling real time and
    ``tempo`` (beats per second), ``beat_at`` and ``quant`` (**beats per bar**, the grid a ``bar:beat`` label counts on -- not a length in samples) labelling beats, exactly as on a lane. Its
    ticks are indented by the **group's** gutter -- the widest any member asks
    for -- so they stand over the samples they label when it is stacked with the
    lanes. (``link`` names a navigation
    group, not a widget: it is its own small namespace, unrelated to the ids the
    host assigns.)

    ``markers`` are the **labelled points on the time axis**: ``(time, label,
    color)`` triples (label and colour optional), drawn in a **lane of their
    own** beside the ticks, each a numbered tag pointing at its time with a
    line from it down the views the ruler rules, as the position cursor's,
    and its label after the tag up to the next one. Tags keep their size at
    every zoom and overlap when zoomed out. A ruler given ``markers``, even
    none, keeps that lane, so the first one added moves nothing; one given
    none has no lane and takes no marker by hand. A label cut at the next
    tag shows whole on a tab of the marker's colour as the pointer reaches
    it. **Ctrl+click** on the ruler adds one with no text, its number alone
    on its tag, or removes the one under the pointer, and the list flows
    back at once as a flat ``"markers"`` event (``time label color ...``),
    what the owner keeps against its own document. A **double click** on
    one opens its card over its tag (its text and its time typed in place,
    Tab between them, and a row of colours), and Enter reports the edit the
    same way; a **click** puts the transport at the exact
    time it was placed at rather than at the pixel the hand landed on. What
    is clicked is the tag, or its text, in the markers' lane, and a drag
    from a tag carries the marker along the axis, reported the same way
    when the hand lets go.

    **The ruler is where the time range is swept.** Two selections live at once
    over a stack of lanes or a roll -- the **data** one (the clips, the boxes,
    the notes a rectangle covered: what gets edited) and the **time range** (a
    span the group keeps, drawn as a band, looped by the transport: what gets
    played) -- and they are told apart by where the gesture began, not by a mode:
    the body sweeps the first, the ruler the second. So a **drag scrolls** the
    axis, **Shift+drag sweeps the range**, the wheel zooms, and a **click places
    the position cursor** (emitting ``"locate"``) -- a drag that never left the
    slop is where the hand pointed. **The ruler is the only place it is
    placed**, which is what makes it the reader's mark rather than a side
    effect of pointing at something. On a signal the range is not a second thing: the frames
    and the span are one selection there, so the ruler is another hand onto the
    one the view already has. And a lane's own ``ruler``, a roll's and a
    signal's are **strips** rather than widgets -- the press lands on the view --
    so the table is read from where the press landed: the bottom of a view that
    has a ruler answers with the ruler's table, whoever drew it. ``h`` is this
    one's thickness in logical pixels; left out, it is the host's: the row of
    its ticks and a lane for each kind its axis states.

    ``dir`` says **which side its content is on**, and the ticks and numbers
    hug that edge so a tick touches the pixels it names: ``"down"`` (the
    default here -- a ruler placed above the lanes draws along its bottom) or
    ``"up"`` for one placed below them. A strip a view reserves under its own
    body is always ``"up"``, and nothing has to say so::

        panel(timeruler(link=1, ruler="beats", tempo=2.0),
              track(clip(offset=0, dur=4, data=take), link=1),
              layout="col")
    """
    extra = _drop_none(h=h, theme=theme, color=color)
    extra.update(_axes(axes, markers=_held(markers, _flat_markers), ruler=ruler, dir=dir, sample_rate=sample_rate,
                       tempo=tempo, tempo_map=_tempo_map(tempo_map), cursor=cursor,
                       beat_at=beat_at, quant=quant, link=link, autofit=autofit))
    return node("field", id=id, **extra, **props)

def valueruler(rules: int, *, dir: str | None = None, theme: dict | None = None,
               color: str | None = None, id: int | None = None, **props) -> View:
    """A free-standing **value ruler**: the vertical of the view whose id is
    ``rules``, drawn as a strip the document places beside it -- the time
    ruler (`timeruler`) turned on its side.

    The view keeps its own unit, window and rows -- amplitude, decibels or
    hertz, zoomed or not, one row per channel, the folded ones named -- and
    the ruler draws them, at the heights of the view's rows, wherever it
    stands: a tick and the sample it names agree to the pixel. Name a
    ``pane`` and it rules the body in hand, as the pane's own strip does.
    Its secondary button opens ``item_menu`` where it is given one, a menu
    of the window's verbs as a `waveform`'s is, and not the view's.
    The view beside it should keep no strip of its own:
    ``axes={"y": {"strip": False}}`` on the view, as ``strip`` on its ``x``
    axis does under a `timeruler`.

    **It is the view's vertical to the hand**: a drag on it pans the view's
    vertical window, the wheel zooms it, and a press on a folded channel's
    name unfolds it -- the gestures of the view's own strip.

    ``dir`` says **which side its view is on**, so the marks hug that edge:
    ``"left"`` for a ruler standing on the view's right, ``"right"`` (the
    default, where a view's own strip stands) for one on its left. Its width
    is fixed and its labels shrink to fit it, so a zoom never moves the view
    beside it; give it a ``weight`` to stand as tall as the view::

        panel(waveform(data=take, id=3, axes={"y": {"strip": False}}, weight=1),
              valueruler(3, dir="left"),
              layout="row")
    """
    extra = _drop_none(theme=theme, color=color)
    return node("field", id=id, axes={"y": _drop_none(rules=rules, dir=dir)},
                **extra, **props)

def overview(overviews: int, *, h: float | None = None, theme: dict | None = None,
             id: int | None = None, **props) -> View:
    """The **overview** of the view whose id is ``overviews``: a strip that
    shows everything on that view's time axis, with a rectangle over the part
    the view shows.

    The view draws itself into it in small: a take its envelope, a
    `multitrack` its boxes, a thin row per track in their colors, a
    `pianoroll` its notes. Name a ``pane`` and every body of it is drawn.

    **The rectangle is the view's window to the hand**: dragging it scrolls,
    dragging an edge of it zooms, a press outside it goes there, and the wheel
    zooms about the place under the pointer (with Shift it scrolls). Everything on the view's
    ``link`` moves with it, and the view reports it as its own ``"view" start
    len``.

    It is two rows of a ruler tall unless ``h`` says otherwise, and stands
    over the view's body, as wide as it: nothing of it is over the headers of
    the tracks or a roll's keys::

        panel(overview(3),
              waveform(data=take, id=3, weight=1))
    """
    extra = _drop_none(h=h, theme=theme)
    return node("field", id=id, axes={"x": {"overviews": overviews}},
                **extra, **props)


def piano(*, min: int | None = None, max: int | None = None, active_min: int | None = None,
          active_max: int | None = None, pan: bool | None = None, overview: bool | None = None,
          velocity: int | None = None, channel: int | None = None, voice: str | None = None,
          voice_args=None, label: str | None = None, color: str | None = None,
          id: int | None = None, **props) -> View:
    """The playable ``piano`` virtual keyboard: keys laid out with real piano
    proportions (equal white keys, narrower/shorter black keys distributed as on
    the physical instrument), resizing freely with the widget.

    Range and navigation:

    - ``min``/``max`` -- the visible MIDI range (default 36-96; ``min`` snaps
      down to a white key so the keyboard starts on a full key).
    - ``overview`` -- the strip above the keys showing the full 0-127 range with
      the visible window marked: drag it to pan, drag an edge of it or wheel
      over it to zoom, press outside it to go there (wheel over the keys pans
      by white keys). On by default.
    - ``pan`` -- set ``False`` to disable all range navigation (the keyboard
      stays fixed on ``min``/``max``). Range changes flow back as a
      ``"range" min max`` event and are settable via ``set`` (the browser's
      path).
    - ``active_min``/``active_max`` -- the mapped range: keys outside it draw
      grayed and are inert, visualizing what the instrument answers to.

    Playing emits **MIDI-shaped** note events -- ``"note" pitch velocity state
    channel`` (ints; ``state`` 1 on press, 0 on release), so a consumer can
    translate them 1:1 to MIDI note-on/note-off. Dragging across keys
    glissandos (off + on). ``velocity`` fixes the press velocity; unset, it
    maps from the press height (striking nearer the front edge plays louder).
    ``channel`` (0-15, default 0) rides in every event.

    Mapping to server instruments, two ways:

    - **Programmed (events)** -- leave the widget unbound and map ``"note"``
      events to voices in the script: ``state 1`` spawns a synth (`clausters.defs.Synth`
      with ``freq``/``amp`` from pitch/velocity), ``state 0`` sends its
      ``gate=0``. Fully programmable, like driving any GuiDef.
    - **Host voices** -- set ``voice`` to a SynthDef name and the *host* manages
      one server voice per held key: ``/synth_new <voice> ... freq <hz> amp <vel/127>
      gate 1`` on press, ``gate 0`` on release. The def must have
      ``freq``/``amp``/``gate`` controls and free itself on release (an
      ``Env.adsr`` with ``FREE_SELF``). ``voice_args`` is an iterable of extra
      ``(name, value)`` control pairs for the ``/synth_new``. This path needs no
      script in the loop -- a saved GuiDef bundle plays standalone."""
    extra = _drop_none(min=min, max=max, active_min=active_min,
                       active_max=active_max, velocity=velocity,
                       channel=channel, voice=voice,
                       voice_args=[x for kv in voice_args
                                   for x in (str(kv[0]), _value(kv[1]))]
                       if voice_args is not None else None,
                       label=label, color=color)
    if pan is not None:
        extra["pan"] = 1 if pan else 0
    if overview is not None:
        extra["overview"] = 1 if overview else 0
    return node("keys", id=id, **extra, **props)


def patch(*, boxes=None, cords=None, label: str | None = None, color: str | None = None,
          id: int | None = None, **props) -> View:
    """A ``patch`` **patcher**: a directed, typed signal graph (a level-1
    `clausters.defs.GraphPatch`, compiling to a `clausters.defs.GraphDef`), drawn
    as boxes with **inlets on top and outlets on the bottom** and a **cord** per
    ``outlet -> inlet`` connection. The buses are not drawn -- a cord *is* a bus.

    ``boxes`` and ``cords`` are the widget's split schema, exactly what
    `GraphPatch.to_widget` produces -- pass it straight through (the model is
    conventionally ``p`` so it does not shadow this ``patch`` builder):

        patch(**p.to_widget(geometry), name="patch")

    - ``boxes`` -- each ``{"def": name, "inlets": [...], "outlets": [...],
      "x"?, "y"?}``; a port is a bare name (audio) or ``{"name", "rate"}``
      (control), and ``x``/``y`` place the box (absent, it auto-stacks).
    - ``cords`` -- a flat ``[from_box, outlet, to_box, inlet, ...]`` list, the
      indices within each box's inlet/outlet lists.

    A box is drawn as three bands: a top strip of **inlet cells** and a bottom
    strip of **outlet cells** (both green, ``port_strip``), the def name in the
    wider middle (blue, ``object_fill``). Each port is a labelled square holding
    its name -- the square a cord connects to -- so a box reads like its signal flow
    (an edge with no ports keeps its strip, empty). The band, port, and cord colors
    are theme roles (``port_strip``, ``port``, ``object_fill``, ``cord``),
    configurable per widget through the ``theme`` prop like any other color.

    The patch is a **pan/zoom canvas**, so put it in a `scroll` workspace: a plain
    drag on empty canvas sweeps the marquee box-selection, and **Shift+drag pans**
    (wheel zooms, anchored at the cursor) -- the heavy-view convention. A box drags
    freely (moving a selected box moves the whole selection), each move flowing
    back as ``/gui_event <id> "move" <index> <x> <y>`` (canvas units) so the
    driver owns the geometry.

    Dragging an outlet onto an inlet (either grab order) **draws a cord**,
    refusing a rate mismatch; the edit flows back as ``/gui_event <id> "wire"
    <src_box> <outlet> <dst_box> <inlet>`` (the ports by name), so a driver adds
    the cord to its `GraphPatch` and re-renders -- the clips' edit-back pattern.
    """
    extra = _drop_none(
        boxes=_held(boxes, _flat_boxes),
        cords=_held(cords, _flat_cords),
        label=label, color=color)
    return node("plane", id=id, **extra, **props)


def canvas(shader: str | None = None, *, params=None, buses=None, label: str | None = None,
           color: str | None = None, id: int | None = None, **props) -> View:
    """A ``canvas`` running a script-supplied WGSL shader over the widget area --
    custom visuals (ShaderToy-style).

    ``shader`` is the body of a ``shade`` function the host wraps and runs::

        fn shade(uv: vec2<f32>, frag: vec4<f32>) -> vec4<f32> { ... }

    Inside it, the host exposes ``u.resolution`` (the viewport size in px),
    ``u.time`` (seconds), and ``u.params`` (a ``vec4<f32>`` of four values). The
    four params are driven two ways, which is the point of the widget:

    - from the **script** -- ``GuiHost.set(id, param0=...)`` sends an OSC value
      that lands in ``u.params.x`` (``param0``..``param3`` -> ``.x``..``.w``);
    - from a **control bus**, read straight from the audio server's shared memory
      each frame (zero messages) -- ``buses=[busA, busB, ...]`` maps each control
      bus onto the param of the same index; a ``-1`` (or absent) slot stays
      script-driven. Needs the host started with ``--shm`` (like `meter`).

    So a shader can animate from OSC parameters and from live server audio at
    once. Omitting ``shader`` uses a default moving color field. ``params`` is an
    optional initial list of floats."""
    extra = _drop_none(shader=shader, label=label,
                       params=[_value(x) for x in params] if params is not None else None,
                       buses=[_value(b, int) for b in buses] if buses is not None else None,
                       color=color)
    return node("canvas", id=id, **extra, **props)


#: The model's names for the three elements the catalog named after the thing
#: they show rather than for what they are. The same builder under both names,
#: since the rename is the whole of the difference: a break-point envelope is a
#: **curve**, the server's graph is **nodes** and a keyboard is **keys**.
curve = bpf
nodes = nodetree
keys = piano


def to_json(tree: dict) -> str:
    """Serializes a GuiDef tree to the JSON string carried in ``/gui_def``.

    The client-only ``name`` key (a stable handle name -- see
    `clausters.gui.host.GuiHost.open`) is stripped from every node: it labels
    the widget for the host client's ``name -> handle`` map and never rides the
    wire.

    A `param` the tree names is listed at the root, under the id it was given;
    one with none has an id only once `GuiHost.open` assigns it."""
    listed: dict = {}
    out = _wire_form(tree, listed)
    if listed:
        out["params"] = [*out.get("params", ()), *listed.values()]
    return json.dumps(out)


def _wire_form(node: dict, listed: dict) -> dict:
    """A shallow copy of ``node`` (and its subtree) without the client-only
    ``name`` key -- so serialization never leaks it to the host, whether or not
    the tree went through `clausters.gui.host.GuiHost`'s id/name walk -- and
    with each parameter named by its id, its document in ``listed``."""

    def named(value):
        if isinstance(value, Param):
            if value.id is None:
                raise ValueError(
                    "this tree names a parameter with no id (a `param`, or the "
                    "page of `tabs` or `pager`), which gets one when the tree is "
                    "opened -- open or define it rather than serializing it "
                    "directly, or give the parameter an id")
            listed[value.id] = value._document(value.id)
            return {"param": value.id}
        if isinstance(value, dict):
            return {key: named(held) for key, held in value.items()}
        return value

    out = {k: named(v) if k == "axes" or isinstance(v, Param) else v
           for k, v in node.items() if k != "name"}
    children = node.get("children")
    if children:
        out["children"] = [_wire_form(c, listed) for c in children]
    return out


#: Packs an iterable of floats into a little-endian ``f32`` blob, the bulk form
#: a ``waveform`` reads via ``blob``. Re-exported from `clausters.base.bulk`,
#: which is where the convention lives: every path carrying samples uses the
#: same pack, so a ``waveform``'s blob and a ``/buffer_setRange`` run cannot
#: disagree about byte order.
samples_to_blob = _samples_to_blob


def samples_to_file(samples, path: str) -> str:
    """Writes `samples` to `path` as raw little-endian ``f32`` -- the **local
    shared resource** a ``waveform(path=...)`` reads. Unlike `samples_to_blob`
    (which rides the ``/gui_def`` message and so must fit a datagram), a file has
    no size limit: this is how a multi-megabyte buffer reaches the host without
    OSC. Returns `path`."""
    with open(path, "wb") as f:
        f.write(samples_to_blob(samples))
    return path


def peaks_cache_file(samples, path: str, base_bucket: int = 256, channels: int = 1) -> str:
    """Builds the peak-pyramid cache for `samples` (via the shared native core,
    so it is byte-identical to the host's own) and writes it to `path` -- the most
    compact bulk path, read by a ``waveform(cache=...)``. The host renders the
    overview without ever loading the raw samples. With ``channels > 1`` the
    samples are interleaved frames and the file is the **multichannel** cache
    (one resource, a pyramid per channel -- the editor-grade stacked lanes).
    Returns `path`."""
    from .._native import peaks_cache  # lazy: only needs the cdylib if used

    with open(path, "wb") as f:
        f.write(peaks_cache(samples, base_bucket, channels))
    return path


def spectrogram_cache_file(samples, path: str, window_size: int = 1024, hop: int = 512,
                           sample_rate: float = 48000.0) -> str:
    """Analyzes mono `samples` into the **spectrogram cache** (via the shared
    native core, so it is byte-identical to the host's own analysis) and
    writes it to `path` -- what a ``spectrogram(cache=...)`` reads. The host
    draws the take without loading its samples or analyzing them.

    `window_size` is the analysis window (a power of two from 256 to 4096),
    `hop` the samples between two columns, and `sample_rate` places the
    frequency axis. One channel a file: de-interleave a multichannel take and
    write one per channel. Returns `path`."""
    from .._native import stft_cache  # lazy: only needs the cdylib if used

    with open(path, "wb") as f:
        f.write(stft_cache(samples, window_size, hop, sample_rate))
    return path


def peaks_cache_update_file(path: str, samples, start: int, frames: int) -> str:
    """Rewrites the part of the cache at `path` that a **frame span** touched,
    from `samples` (the whole interleaved buffer as it now stands) -- the owner's
    half of an edit, so the picture drawn from this file follows without the
    take being re-summarized.

    Returns `path`. Raises `ValueError` when the samples are not the buffer the
    cache describes, which is a length change and therefore a rebuild
    (`peaks_cache_file`)."""
    from .._native import peaks_cache_update  # lazy: only needs the cdylib if used

    with open(path, "rb") as f:
        cache = f.read()
    updated = peaks_cache_update(cache, samples, start, frames)
    with open(path, "wb") as f:
        f.write(updated)
    return path


def peaks_cache_empty_file(path: str, frames: int, channels: int = 1,
                           base_bucket: int = 256) -> str:
    """Writes the cache of a take **allocated and not yet recorded into** to
    `path` -- `frames` frames of `channels` channels, every bucket a measured
    zero. The file a ``waveform(cache=...)`` reads before the recording starts,
    grown from there by `peaks_cache_stream_file`.

    Returns `path`."""
    from .._native import peaks_cache_empty  # lazy: only needs the cdylib if used

    with open(path, "wb") as f:
        f.write(peaks_cache_empty(frames, channels, base_bucket))
    return path


def peaks_cache_stream_file(path: str, start_frame: int, bucket: int, stats) -> str:
    """Folds a ``/buffer_stream.reply`` report into the cache at `path` -- the
    listener's half of a recording being drawn, for a client that hears about
    the samples rather than mapping it.

    `stats` is the reply's blob read as floats, **bucket-major and
    channel-minor**: for each bucket of `bucket` frames in order, for each
    channel, ``min``, ``max`` and mean square. `start_frame` is where the report
    begins on the buffer's own sample axis. Nothing is measured here -- the
    writer measured -- so a picture mapping this file grows as the take does,
    at about 2 kB/s per channel against the 190 the audio would cost.

    Returns `path`. Raises `ValueError` when the report is on another grid than
    the cache (a different bucket size, a start off a bucket boundary, or a run
    that does not fit)."""
    from .._native import peaks_cache_write_buckets  # lazy: only needs the cdylib if used

    with open(path, "rb") as f:
        cache = f.read()
    updated = peaks_cache_write_buckets(cache, start_frame, bucket, stats)
    with open(path, "wb") as f:
        f.write(updated)
    return path


def _value(x, cast=float):
    """``x`` coerced with ``cast``, unless it is a **bundle placeholder** --
    ``"@symbol"`` (an id the mount allocates) or ``"$param"`` (a value the tag
    supplies), which passes through untouched for the mount to fill.

    A hole is a legal value wherever a value goes; see `clausters.bundle`.
    """
    if isinstance(x, str) and x[:1] in ("@", "$"):
        return x
    return cast(x)


#: A `plot`'s ``view`` keyword as the model's presentation name. The static
#: plot spelled the same choice its own way, which is the clearest single sign
#: that the six view names were points of one product all along.
_PLOT_VIEW = {"signal": "trace", "spectrum": "spectrum"}


def _strips(**strips) -> dict:
    """The live views' ``ruler``/``ruler_y`` keywords, which accept a bool as
    well as a unit name (their x unit was never selectable, so only on/off was
    ever meaningful there), as the values an axis takes."""
    return {k: (v if isinstance(v, str) else (1 if v else "off"))
            for k, v in strips.items() if v is not None}


def _drop_none(**kwargs) -> dict:
    """Keeps only the keyword arguments that were actually given."""
    return {k: v for k, v in kwargs.items() if v is not None}


#: The axis each chrome keyword belongs to, and what it is called **on** that
#: axis: a property drops the axis marker once it is inside one, so the
#: keyword ``view_start`` is ``axes["x"]["start"]`` and ``ruler_y`` is
#: ``axes["y"]["unit"]``. Read by `_axes`, which is what every builder with an
#: axis pair packs its flat keywords through.
_X_AXIS = {
    "ruler": "unit", "dir": "dir", "view_start": "start", "view_len": "len",
    "tempo": "tempo", "tempo_map": "tempo_map",
    "beat_at": "beat_at", "quant": "quant",
    "sample_rate": "sample_rate", "link": "link", "autofit": "autofit",
    "sel_start": "sel_start", "sel_len": "sel_len",
    "playhead": "playhead", "playhead_at": "playhead_at", "cursor": "cursor",
    "playhead_loop_start": "playhead_loop_start",
    "playhead_loop_len": "playhead_loop_len",
    "markers": "markers",
}
_Y_AXIS = {
    "ruler_y": "unit", "y_start": "start", "y_len": "len",
    "min": "min", "max": "max", "bit_depth": "bit_depth",
    "sel_min": "sel_min", "sel_max": "sel_max", "sel_mask": "sel_mask",
}


def _mask_arg(mask):
    """A ``sel_mask`` keyword as the wire carries it: the JSON text of its
    ``{"cols", "rows", "bits"}``, which a string already is."""
    return json.dumps(mask) if isinstance(mask, dict) else mask


def _tempo_map(value):
    """A ``tempo_map`` keyword as the wire carries it: the JSON breakpoint list
    a `TempoMap` writes with ``dump``.

    A map or the string are both accepted because a script has one and a stored
    def has the other, and the axis means the same thing either way. Every
    structural prop travels as a string -- OSC carries no arrays, so a
    ``/gui_set`` of one could not be spelled otherwise.
    """
    if value is None or isinstance(value, str):
        return value
    return value.dump()


def _axes(_axes_given: dict | None = None, **flat) -> dict:
    """The ``axes`` prop the flat chrome keywords describe, or ``{}`` for none.

    The ruler, the navigation window, the selection, the playhead and the value
    range describe the **container's axes** rather than each element drawn
    against them, so they ride nested. The builders still take them flat --
    that is the shorthand a script types -- and this is where the two meet.
    ``_axes_given`` is an explicit ``axes`` argument, which wins over the flat
    keywords for any axis it names.
    """
    out = {}
    for axis, table in (("x", _X_AXIS), ("y", _Y_AXIS)):
        side = {name: flat[key] for key, name in table.items()
                if flat.get(key) is not None}
        if side:
            out[axis] = side
    for axis, side in (_axes_given or {}).items():
        out[axis] = {**out.get(axis, {}), **side}
    return {"axes": out} if out else {}
