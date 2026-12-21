"""`edit(x)` and `open_app(x)`: the verbs, and what they open.

**`edit` opens the view; `open_app` opens the application.** `edit(x)` shows
what is edited -- the multitrack, the page, the roll, the take, the curve --
with none of its application's chrome: no menu bar, no toolbar, no status
line, the keys kept. In a dock it is a panel beside the code, and the code
goes on working with the structure, which is the edited one. `open_app(x)`
opens the application over it, chrome and all, which in a dock is a page of
its own with its menu in the dock's bar; `open_app(app="multitrack")` opens one
over nothing. Both answer the same handle.

**One call opens a window**, the way `clausters.plot` and `clausters.scope` do:
the ambient host is resolved here, the editor is opened on it and its event loop
takes over the draining, so a script that edits writes no loop at all --

    edit(curve)                 # the window is up
    print(curve.to_points())    # what the hand has left there, now

-- and what comes back is the editor, which is the handle the window is closed
and undone through. Reading is done on the structure itself: nothing is handed
back at the end because the object passed in *is* the edited one. A sound file
is the exception, and deliberately: the audio editor
(`clausters.gui.editing.AudioEditor`) is an application the GUI host holds,
which writes the file only when it is saved, as an audio editor does.

One call over the fundamental structures (a sound file, a break-point
curve, a timeline of events, and a **multitrack**), each of which is a
`clausters.gui.editing.Editor` with its own domain and its own view and nothing
else. It dispatches on **what the structure is** rather than on a keyword,
because that is the question a caller has already answered by holding one.

**A multitrack is the multitrack application's**, as a sound file is the
audio editor's: the GUI host opens it, over a saved multitrack's file or over a
`clausters.document.Multitrack` handed to it whole (an untitled multitrack),
and this script is its handler (`clausters.gui.editing.MultitrackEditor`).
The script's multitrack is the window's while it is open.

**A second call over a structure hands back the editor already open on it**
(of the same kind, and -- for a roll -- over the same axis), with its window as
it is: a view names its widgets by what they draw, so a second window of one
role over one structure would ask for the same widgets as the first and draw
on them. Views of different roles over one structure are separate windows and
**one stack** -- a roll in hertz beside one in MIDI notes -- since the editing
context is the data's (`clausters.document.Editing`), so an undo in either
updates both. That is not a feature of this verb -- it is what asking the data
for its history means, and `edit` inherits it for free.
"""

from dataclasses import dataclass
from typing import overload

from ..._paths import same as same_path
from ...defs.node import Node
from ...document import Editing
from ...seq.timeline import Timeline
from .controls import NodeEditor
from .events import NotesEditor, is_events
from .multitrack import MultitrackEditor, is_multitrack
from .points import PointsEditor, is_curve
from .audio import AudioEditor
from ...soundfile import SoundFile
from ...document import Multitrack
from .multitrack_file import MultitrackFile
from .score import ScoreEditor, is_score


@overload
def edit(structure: Node, *, sample_rate: float = 0.0, host=None,
         open: bool = True, **options) -> NodeEditor: ...


@overload
def edit(structure: SoundFile, *, sample_rate: float = 0.0, host=None,
         open: bool = True, **options) -> AudioEditor: ...


@overload
def edit(structure: "MultitrackFile | Multitrack", *, sample_rate: float = 0.0,
         host=None, open: bool = True, **options) -> MultitrackEditor: ...


@overload
def edit(structure, *, sample_rate: float = 0.0, host=None,
         open: bool = True, **options): ...


def edit(structure, *, sample_rate: float = 0.0,
         host=None, open: bool = True, **options):
    """**Open ``structure``'s view**, in an editor of its own kind, with none
    of its application's chrome: in a dock, a panel beside the code.
    `open_app` opens the application instead.

    Args:
        structure: what to edit: a `clausters.SoundFile` (in the audio
            editor, the GUI host's application, which writes the file only on
            `save`; a WAV, RF64 or W64 file on disk), a saved
            `clausters.gui.editing.MultitrackFile` (in the multitrack editor,
            the GUI host's application, over the file:
            `clausters.gui.editing.MultitrackEditor`), a
            `clausters.document.Multitrack` (in the same editor, untitled: its
            first save names its file), a curve (a `clausters.defs.Bpf`, an `clausters.defs.Env` or a
            `clausters.document.Automation`), a `clausters.seq.EventSequence`
            (its notes, in place), a `clausters.seq.Timeline` (rendered into a
            sequence first -- ``until=`` bounds one that does not end -- which
            the editor's ``sequence`` then holds; the timeline is not changed)
            or a `clausters.notation.Score` (a symbolic score, on its page, in
            place) -- or a running `clausters.defs.Node`, whose def's controls
            open in a generic editor (`clausters.gui.editing.NodeEditor`).
        sample_rate: the engine's rate, which fixes the data<->view bridge. A
            sound file needs none; anything else takes the
            ambient server's nominal rate -- the current session's, else the
            default session's, as a play resolves its server -- and 48 kHz
            with no server anywhere.
        host: the `clausters.gui.host.GuiHost` to open on; ``None`` -- the
            ordinary case -- resolves the ambient one, the rule
            `clausters.plot`, `clausters.scope` and
            `clausters.gui.guidef.View.open` all follow.
        open: whether to open the window. ``False`` builds the editor without
            one, for a caller composing a window out of several editors or
            inspecting the picture it would draw -- the only case the separate
            `clausters.gui.editing.Editor.open` was ever for.
        options: passed through to the editor -- ``title``, ``width``,
            ``height``, ``base_id``, ``extra`` (widgets of the caller's own,
            appended after the picture and resolved by name on
            `clausters.gui.editing.Editor.window`), and ``context`` for a view
            that joins an editing context the caller already has (which is what
            makes a composed window undo across several structures in one
            order). What the host's applications open (a sequence, a score)
            takes ``title``, ``width`` and ``height`` of these, their window
            being the application's. A curve, whose view is no application's
            and has no chrome, also takes ``min``/``max`` and ``start``/``end``,
            the ranges its values and its times are kept in
            (`clausters.gui.editing.PointsEditor`). A
            sequence (or a timeline, rendered into one) takes ``y_axis``, the
            roll's vertical axis: ``"midi"`` or ``"hz"``. A sequence and a
            score take ``editable``, ``False`` for a roll or a page a hand may
            look at and not edit. **``view`` chooses
            the presentation of a structure that has several**: a sequence is
            edited as a ``"roll"``, its default, or as a ``"score"`` -- the
            page it is read into, in the score editor, where an edit changes
            in the sequence only what it changed on the page and is one undo
            order with a roll over the same sequence
            (`clausters.gui.editing.ScoreEditor.over`). There it also takes
            the transcription's keys, which say how the sequence is read
            where its events do not (``meter``, ``key``, ``clef``,
            ``beat_unit``, ``division``, ``tuplets``, ``voices``,
            ``dynamics``), and ``interp``. A node takes ``title`` only, and a
            sound file ``title`` and ``layers``.

    Returns:
        The editor, **open** -- the one already open over ``structure``, when
        there is one of its kind (and, for a roll, over the same axis): then
        nothing is opened, and the options of this call are not applied. It is
        the handle the window is addressed by --
        `clausters.gui.editing.Editor.close`, `Editor.on_closed`, `undo`/`redo`
        -- and a caller who wants none of that may discard it: the host holds an
        open editor until its window closes, so ``edit(curve)`` on its own is a
        complete program. Reading the edited data is done on the structure that
        was passed in, which *is* the edited one, except a sound file, which the
        audio editor writes when it is saved (its ``file`` reads what it is
        now), and a timeline, whose rendered events are the editor's
        ``sequence``.

    Raises:
        TypeError: for something none of the three domains reads, naming what
            they are -- an unopenable structure is a question about the data,
            and answering it with a bare failure teaches nothing.
    """
    if isinstance(structure, Node):
        return _node_editor(structure, host, open, options)
    # **the view alone**, unless the caller (`open_app`) asks for the chrome
    options.setdefault("chrome", False)
    if open:
        opened = _already_open(structure, host, options)
        if opened is not None:
            return opened
    if isinstance(structure, SoundFile):
        # **The file is the application's**, opened by the host in a window
        # of its own; this is its handler
        editor = AudioEditor(structure, **options)
        if open:
            editor.open(host)
            _open_audio.append(editor)
        return editor
    if _is_saved_session(structure) or is_multitrack(structure):
        # **A multitrack is the multitrack application's**, opened by the
        # host over a multitrack's file or untitled; this is its
        # handler
        editor = MultitrackEditor(structure, **options)
        if open:
            editor.open(host)
            _open_multitracks.append(editor)
        return editor
    if _is_buffer(structure):
        raise TypeError(
            "the audio editor edits sound files, and a buffer is loaded on a server "
            "it does not reach: write it to a file (`buffer.write(path)`) and edit that")
    if is_curve(structure):
        editor = PointsEditor(structure, sample_rate=sample_rate or _ambient_rate(),
                              **options)
    elif is_events(structure):
        # **A timeline is rendered, and the roll edits what it produced**: the
        # events, as concrete data in the timeline's beats with its map. The
        # timeline itself is code and is left as it was; the sequence is the
        # editor's `sequence`.
        if isinstance(structure, Timeline):
            structure = structure.render_events(until=options.pop("until", None))
        # **A sequence has two presentations**, and `view` chooses: the roll,
        # which is its default, or its page -- the score it is read into,
        # where an edit changes in the sequence only what it changed there.
        view = _view(options, ("roll", "score"))
        if view == "score":
            editor = ScoreEditor.over(structure, **options)
        else:
            editor = NotesEditor(structure, **options)
        return _hosted(editor, host, open)
    elif is_score(structure):
        _view(options, ("score",))
        return _hosted(ScoreEditor(structure, **options), host, open)
    else:
        raise TypeError(
            f"nothing edits a {type(structure).__name__}: `edit` opens a SoundFile "
            f"(its samples), a curve (anything with to_points/set_points), "
            f"an EventSequence or a Timeline (its notes), "
            f"a Multitrack or a MultitrackFile (the multitrack editor) or a Score (its page)."
        )
    if open:
        editor.open(host)
    return editor


#: The audio editors this script opened, which a second `edit` of the same
#: file finds.
_open_audio: list = []

#: The rolls and the pages this script opened, which a second `edit` of the
#: same structure finds.
_open_hosted: list = []


def _hosted(editor, host, open: bool):
    """**A roll or a page, an application of the GUI host's**, opened and kept
    for a second `edit` to find."""
    if open:
        editor.open(host)
        _open_hosted.append(editor)
    return editor

#: The multitracks this script opened, which a second `edit` of the same
#: file, or of the same multitrack, finds.
_open_multitracks: list = []


def _is_saved_session(structure) -> bool:
    """Whether ``structure`` is a `clausters.gui.editing.MultitrackFile`."""
    from .multitrack_file import MultitrackFile

    return isinstance(structure, MultitrackFile)


def _is_buffer(structure) -> bool:
    """Whether ``structure`` is a server buffer, which the audio editor no
    longer opens."""
    return hasattr(structure, "bufnum") and hasattr(structure, "set_samples")


#: The node editors open, by server and node id: a running node's controls
#: are the server's and not a structure with an editing context, so the editor
#: already open over one is found here rather than among a context's views.
_open_nodes: dict = {}


def _node_editor(node, host, open: bool, options: dict) -> NodeEditor:
    """The generic editor of ``node``: the one already open over it, on the
    same host when one is named, or a new one."""
    key = (id(node._server()), node.id)
    for k, editor in list(_open_nodes.items()):
        if editor.closed:
            del _open_nodes[k]
    current = _open_nodes.get(key)
    if open and current is not None and (host is None or current.host is host):
        return current
    editor = NodeEditor(node, **options)
    if open:
        editor.open(host)
        _open_nodes[key] = editor
    return editor


def _view(options: dict, views: tuple) -> str:
    """The presentation ``options`` ask for among ``views``, the first of
    which is the structure's default -- taken out of the options."""
    view = options.pop("view", None) or views[0]
    if view not in views:
        raise ValueError(
            f"no view {view!r} of this structure: it is edited as "
            + " or ".join(repr(name) for name in views))
    return view


def _already_open(structure, host, options):
    """**The editor already open over ``structure``** that this call would
    open again -- the same kind, the same structure, the same axis for a roll,
    on the same host when one is named -- or ``None``.

    Found among the views of the structure's editing context, since every
    editor attaches there when it opens. A timeline is rendered into a new
    sequence by each call, so it never finds one."""
    # the view and the application over one structure are two windows
    chrome = bool(options.get("chrome", True))
    if isinstance(structure, SoundFile):
        _open_audio[:] = [e for e in _open_audio if not e.closed]
        return next((e for e in _open_audio
                     if e._file is not None and same_path(e._file.path, structure.path)
                     and e.chrome == chrome
                     and (host is None or e.host is host)), None)
    if _is_saved_session(structure) or is_multitrack(structure):
        _open_multitracks[:] = [e for e in _open_multitracks if not e.closed]
        return next((e for e in _open_multitracks
                     if (e.multitrack is structure or (
                         _is_saved_session(structure)
                         and same_path(e.path, structure.path)))
                     and e.chrome == chrome
                     and (host is None or e.host is host)), None)
    if is_events(structure) or is_score(structure):
        if isinstance(structure, Timeline):
            return None
        _open_hosted[:] = [e for e in _open_hosted if not e.closed]
        # a sequence's page is the score editor's, over that sequence
        page = is_score(structure) or options.get("view") == "score"
        axis = str(options.get("y_axis", "midi"))
        return next((e for e in _open_hosted
                     if e.structure is structure
                     and isinstance(e, ScoreEditor) == page
                     and (page or e.y_axis == axis)
                     and e.chrome == chrome
                     and (host is None or e.host is host)), None)
    if not is_curve(structure):
        return None
    context = options.get("context") or Editing.of(structure)
    for view in context.views():
        if (type(view) is PointsEditor and view.structure is structure
                and view.window is not None
                and (host is None or view._host is host)):
            return view
    return None


#: **The applications `open_app` opens over nothing**, by name: what each
#: opens over -- an empty sequence for the roll, no document for the score
#: editor, no file for the audio editor, a new, untitled multitrack for the
#: multitrack.
APPS = ("multitrack", "score", "notes", "audio")


@overload
def open_app(structure: SoundFile, *, app: None = None, sample_rate: float = 0.0,
             host=None, open: bool = True, **options) -> AudioEditor: ...


@overload
def open_app(structure: "MultitrackFile | Multitrack", *, app: None = None,
             sample_rate: float = 0.0, host=None, open: bool = True,
             **options) -> MultitrackEditor: ...


@overload
def open_app(structure=None, *, app: "str | None" = None,
             window: "int | AppWindow | None" = None, sample_rate: float = 0.0,
             host=None, open: bool = True, **options): ...


def open_app(structure=None, *, app: "str | None" = None,
             window: "int | AppWindow | None" = None, sample_rate: float = 0.0,
             host=None, open: bool = True, **options):
    """**Open the application over ``structure``**, chrome and all: its menu
    bar, its toolbar, its status line. In a dock it is a page of its own,
    its menu in the dock's bar while that page is shown. `edit` opens the
    view alone.

    Args:
        structure: what to edit, as `edit` takes it: a sound file, a
            multitrack or a saved multitrack, a sequence or a timeline (``view``
            choosing the roll or the page) or a symbolic score. ``None`` opens
            the application ``app`` names over nothing. A curve has no
            application: `edit` opens its view.
        app: with no ``structure``, which application: ``"multitrack"``,
            ``"score"``, ``"notes"`` (over an empty sequence, the editor's
            ``structure``) or ``"audio"``.
        window: **a window open already**, by its id or as `app_windows`
            lists it, which no client holds: whoever opened it -- a menu, a
            hand, a client that let it go -- it is this script's from then
            on, and the editor answered is its application's. Nothing of the
            script's is the window's: what it holds is read with ``read()``,
            and the window asks before a close loses its work.
        sample_rate, host, open, options: as `edit` takes them.

    Returns:
        The editor, open, as `edit` answers it.

    Raises:
        TypeError: for a running node and a curve, which have no application
            (`edit` opens them), and for what `edit` refuses.
        ValueError: for an ``app`` that names no application, for both
            ``structure`` and ``app``, for a ``window`` with either, and for
            a ``window`` that holds no application or that another client
            holds.
    """
    if window is not None:
        if structure is not None or app is not None:
            raise ValueError("`open_app(window=...)` takes a window open already: "
                             "its application is the window's")
        return _taken(int(getattr(window, "window", window)), host, **options)
    if structure is not None and app is not None:
        raise ValueError("`open_app` opens a structure or an application, not both: "
                         "the structure says which application edits it")
    if structure is None:
        if app not in APPS:
            raise ValueError(f"no application named {app!r}: `open_app` opens "
                             + ", ".join(repr(name) for name in APPS))
        options["chrome"] = True
        made, kept = _app_editor(app, **options)
        if open:
            made.open(host)
            kept.append(made)
        return made
    if isinstance(structure, Node):
        raise TypeError("a running node's controls have no application: "
                        "`edit(node)` opens them")
    if is_curve(structure):
        raise TypeError("a curve has no application: `edit(curve)` opens its view")
    options["chrome"] = True
    return edit(structure, sample_rate=sample_rate, host=host, open=open, **options)


@dataclass(frozen=True)
class AppWindow:
    """**An application's window the host holds**, as `app_windows` lists it."""

    #: The window's id, what ``open_app(window=...)`` takes.
    window: int
    #: Which application: ``"audio"``, ``"multitrack"``, ``"notes"`` or
    #: ``"score"``.
    app: str
    #: Its title, as the window says it.
    title: str
    #: Whether a client holds it: one that does is not taken.
    held: bool
    #: The file its document is in: a take's sound file, a multitrack's
    #: multitrack, a roll's or a page's file; ``None`` for a document in no
    #: file yet, or none.
    path: "str | None" = None


def app_windows(host=None) -> "list[AppWindow]":
    """**The applications' windows the host holds**, whoever opened them --
    this script, another client, a menu or a hand -- in the order they
    were opened: what ``open_app(window=...)`` takes, where no client holds
    it.

    Args:
        host: the `clausters.gui.host.GuiHost` to ask; ``None``, the ambient
            one, as `edit` resolves it.
    """
    from .application import _resolve_host

    return [AppWindow(int(w["window"]), str(w["app"]), str(w["title"]), bool(w["held"]),
                      None if w.get("path") is None else str(w["path"]))
            for w in _resolve_host(host).app_windows()]


def _taken(window: int, host, **options):
    """**The editor of window ``window``**, open already, taken by its id."""
    from .application import _resolve_host

    host = _resolve_host(host)
    listed = next((w for w in app_windows(host) if w.window == window), None)
    if listed is None:
        raise ValueError(f"window {window} holds no application")
    options.setdefault("title", listed.title)
    options.pop("chrome", None)
    made, kept = _app_editor(listed.app, **options)
    made._attach(host, window)
    kept.append(made)
    return made


def _app_editor(app: str, **options):
    """**The editor of application ``app`` over nothing of the script's**
    -- a new multitrack, no file, no document, an empty sequence for the roll --
    and the list a second `edit` finds it in once it is open."""
    if app == "multitrack":
        return MultitrackEditor(None, **options), _open_multitracks
    if app == "audio":
        return AudioEditor(None, **options), _open_audio
    if app == "score":
        return ScoreEditor(None, **options), _open_hosted
    from ...seq import EventSequence

    return NotesEditor(EventSequence(), **options), _open_hosted


def _ambient_rate() -> float:
    """The ambient server's nominal rate -- the current session's, else the
    default session's -- or 48 kHz with none, the rate a window drawn with no
    engine is laid out at."""
    from ...base.main import main

    try:
        server = main.resolve_server()
    except RuntimeError:
        return 48_000.0
    return float(server.query_info().nominal_sample_rate)
