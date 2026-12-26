"""**A handler of an application the GUI host holds**: what a script keeps while
a window of the host's has what it opened.

The roll and the score editor are applications of the host, as the audio editor
and the multitrack are: the window, what a gesture does, the history, the
engraver and the playback all run in the host's process
(`clausters.gui.host.GuiHost.open_app`). An editor here is the script's handle:
each member is one call to the application
(`clausters.gui.host.GuiHost.call_app`), and what it answers is read from there
each time rather than kept here.

**The script's structure is the window's while one is open.** An
`clausters.seq.EventSequence` or a `clausters.notation.Score` keeps its
identity and reads and writes what the window holds: a change is an edit of the
window's, undone by its Ctrl+Z. When the last window over it goes, it holds what
that window left it as.
"""

from .window_verbs import WindowVerbs


class MultitrackTransport:
    """**The multitrack's transport**, as a script plays it: each verb one
    call to the application, in the multitrack's seconds."""

    def __init__(self, editor):
        self._editor = editor

    @property
    def playing(self) -> bool:
        """Whether the transport rolls."""
        return bool(self._editor._do("playing"))

    def play(self, start: "float | None" = None, end: "float | None" = None,
             *, looping: bool = False) -> "MultitrackTransport":
        """**Roll**: over ``start``..``end`` seconds when both are given (and
        over and over with ``looping``), else from where it stands."""
        args = {"looping": bool(looping)}
        if start is not None and end is not None:
            args["range"] = [float(start), float(end)]
        self._editor._do("play", **args)
        return self

    def pause(self) -> "MultitrackTransport":
        """Hold where it is; a `play` goes on from there."""
        self._editor._do("pause")
        return self

    def stop(self, mark: float = 0.0) -> "MultitrackTransport":
        """Stop, and go back to ``mark`` seconds."""
        self._editor._do("stop", mark=float(mark))
        return self

    def locate(self, at: float) -> "MultitrackTransport":
        """Stand the transport at ``at`` seconds."""
        self._editor._do("locate", at=float(at))
        return self

    def wait(self, timeout: "float | None" = None) -> bool:
        """Block until the transport stops, or ``timeout`` seconds pass.
        Answers whether it stopped."""
        import time

        deadline = None if timeout is None else time.monotonic() + float(timeout)
        while self.playing:
            if deadline is not None and time.monotonic() >= deadline:
                return False
            time.sleep(0.05)
        return True


class _RemoteHandle:
    """**The multitrack while the application has it open**: each verb of
    the multitrack's handle (`clausters._native.MultitrackHandle`) asked of
    the application, which answers it over the multitrack its window holds."""

    def __init__(self, editor):
        self._editor = editor

    def call(self, verb: str, **args):
        """One verb: its answer. Raises `ValueError` for a refusal."""
        return self._editor._handle({"verb": verb, **args})


class _RemoteHistory:
    """**The window's history, as the script's multitrack reads it** while
    the application has it open: the undo order the window walks, which the
    script's changes are entries of."""

    def __init__(self, editor):
        self._editor = editor

    def __call__(self, label: str = "edit"):
        return self._editor._block(str(label))

    def undo(self) -> bool:
        """Step back over the last entry -- a script's or a window's -- and
        answer whether anything moved."""
        return bool(self._editor._do("undo"))

    def redo(self) -> bool:
        """Step forward again after `undo`; whether anything moved."""
        return bool(self._editor._do("redo"))

    def go_to_state(self, state: int) -> bool:
        """**Go to a state of the history**, in one step: the one after
        ``state`` of its entries (`entries`), ``0`` the one before them
        all. However many entries are between, what is drawn and what sounds
        change once. Whether anything moved."""
        return self._editor.go_to_state(state)

    @property
    def can_undo(self) -> bool:
        """Whether there is an entry to step back over."""
        return bool(self._editor._query("history").get("canUndo"))

    @property
    def can_redo(self) -> bool:
        """Whether there is an undone entry to step forward into."""
        return bool(self._editor._query("history").get("canRedo"))

    @property
    def undo_label(self) -> "str | None":
        """What an undo would take back, as a menu names it."""
        return self._editor._query("history").get("undoLabel")

    @property
    def redo_label(self) -> "str | None":
        """What a redo would bring back."""
        return self._editor._query("history").get("redoLabel")

    @property
    def entries(self) -> "list[str]":
        """**The entries of the history**, oldest first, by the text an undo
        names each with; the ones undone last, until a new edit drops them."""
        return list(self._editor._query("history").get("entries") or ())

    @property
    def state(self) -> int:
        """How many of its entries are done: where `go_to_state` goes back to."""
        return int(self._editor._query("history").get("state") or 0)

    def __repr__(self) -> str:
        return f"<UndoHistory, undo {self.undo_label!r}>"


class _Block:
    """A ``with multitrack.history(label):`` over the open window: every
    change inside it applied as it is made and recorded at the end as one
    entry."""

    def __init__(self, editor, label: str):
        self._editor = editor
        self._label = label

    def __enter__(self):
        editor = self._editor
        editor._depth += 1
        if editor._depth == 1:
            editor._legs = []
        return self

    def __exit__(self, *exc):
        editor = self._editor
        editor._depth -= 1
        if editor._depth == 0:
            legs, editor._legs = editor._legs, None
            if legs and not editor.closed:
                editor._handle({"verb": "record", "legs": legs}, label=self._label)
        return False


class _Held:
    """**A structure while windows have it**: the editors over it, the first
    still open answering for it, and what the last of them left."""

    def __init__(self):
        self.editors: list = []

    def live(self):
        """The editor whose window answers for the structure, or ``None``."""
        return next((editor for editor in self.editors if not editor.closed), None)

    def host(self):
        """The host its windows are on, or ``None`` with none open."""
        live = self.live()
        return None if live is None else live.host


class HostedEditor(WindowVerbs):
    """**The script's handle of a window the host holds**: its opening, its door,
    its history and its closing, which every application's handler shares (the
    audio editor, the multitrack, a roll, a page). An editor says which
    application it is (``_app``), how it opens (``_options``), what is the
    window's once it opens (``_take``) and what it takes back when a window
    goes (``_settle``).

    Args:
        title: the window's title.
        width, height: its size, in logical pixels; left out, the application's.
        chrome: ``False`` opens what is edited with none of the application's
            chrome around it, the keys kept.
    """

    _app = ""
    #: Whether the script keeps what the window edits, taking its structure
    #: back when the window goes (``_settle``): the window's close then loses
    #: nothing and asks nothing. An editor whose window alone writes its work
    #: (the audio editor's file) does not, and its window asks.
    _keeps = True

    def __init__(self, *, title: str, width: "int | None" = None,
                 height: "int | None" = None, chrome: bool = True):
        #: The window's title.
        self.title = str(title)
        self._size = (width, height)
        #: Whether the window carries the application's chrome.
        self.chrome = bool(chrome)
        #: Called with no arguments after any gesture that **changed the
        #: data**, in this window or another over the same structure, in
        #: every application: a hand's edit that renders is told once its
        #: render lands. ``None`` to be told nothing. It runs on the host's
        #: event loop, which a read through the window waits on, so it
        #: notes the change and the script reads (`read`) from its own
        #: thread.
        self.on_change = None
        self._dirty = False
        self._host = None
        self._window = None
        self._on_closed = None
        self._settled = True
        self._released = False
        self._depth = 0
        self._legs: "list | None" = None

    @property
    def dirty(self) -> bool:
        """Whether a hand has changed the data since this was last cleared."""
        return self._dirty

    @dirty.setter
    def dirty(self, value: bool) -> None:
        self._dirty = bool(value)

    # ---- the window ----

    def _has_window(self) -> bool:
        return not self.closed

    def _options(self, beside) -> dict:
        """What the application opens with; ``beside`` is the window it opens
        next to when another already has the structure."""
        raise NotImplementedError

    def _held(self) -> _Held:
        """What says who has this editor's structure."""
        raise NotImplementedError

    def _take(self) -> None:
        """The structure is the window's from now on."""

    def _settle(self, left: "dict | None", last: bool) -> None:
        """The window went, leaving ``left``; with ``last`` it was the last
        over the structure, which is the script's again."""

    def open(self, host=None):
        """**Ask the host to open this editor's window**, on ``host`` or the
        ambient one, and answer it. One already open answers the window it has.
        From then on the structure it was opened over is the window's (the
        module's docstring)."""
        if self._window is not None and not self.closed:
            return self._window
        from .application import _resolve_host

        if self._window is not None:
            # a window that went before its close was heard: what it left is
            # taken back first
            self._leave()
        host = _resolve_host(host, None)
        held = self._held()
        beside = held.live()
        if beside is not None and beside.host is not host:
            raise ValueError("this structure is open in a window of another host: "
                             "close it there first")
        options = {"title": self.title, **self._options(beside)}
        if options.get("path") is not None:
            options["path"] = host._sent(options["path"])
        if self._size[0] is not None:
            options["w"] = int(self._size[0])
        if self._size[1] is not None:
            options["h"] = int(self._size[1])
        if not self.chrome:
            options["chrome"] = False
        if beside is not None:
            options["over"] = int(beside.window)
        if self._keeps:
            options["keeps"] = True
        window = host.open_app(self._app, options)
        return self._hold(host, int(window))

    def _attach(self, host, window: int):
        """**The handler of a window open already**, taken by its id: one no
        client holds, which this script holds from then on. Nothing of the
        script's is the window's: what it holds is read (`read`)."""
        host.open_app(self._app, {"window": int(window)})
        return self._hold(host, int(window), take=False)

    def _hold(self, host, window: int, take: bool = True):
        """**The handler of ``window``** from now on, a window of ``host``'s
        this editor's application holds, opened by `open` or found by another
        editor (a box's roll). The structure is the window's unless another
        window of the script's has it already, or ``take`` is false."""
        from ..handle import WindowHandle

        take = take and self._held().live() is None
        self._host = host
        self._window = WindowHandle(host, window, {})
        self._settled = False
        self._released = False
        self._window.on_closed(self._closed)
        host._set_changed_handler(window, self._changed)
        host._set_released_handler(window, self._gave_up)
        self._held().editors.append(self)
        # the host's loop delivers the window's close from now on, and the
        # answers of what follows
        _ = host.loop
        if take:
            self._take()
        return self._window

    def _changed(self) -> None:
        """A hand moved what the window holds."""
        self._dirty = True
        if self.on_change is not None:
            self.on_change()

    def _closed(self) -> None:
        """The window went: the structure holds what it left it as."""
        self._leave()
        if self._on_closed is not None:
            self._on_closed()

    def _gave_up(self) -> None:
        """**The window let go of what this editor opened it over**: another
        document is in its place, or none. The structure holds what the
        window left it as and is the script's again; this handler goes on
        holding the window, whose document `read` reads, until it closes."""
        self._released = True
        self._hand_back(self._host._closed_snapshot(int(self._window)))

    def _hand_back(self, left: "dict | None") -> None:
        """The structure is the script's again, holding ``left``, once."""
        held = self._held()
        if self not in held.editors:
            return
        held.editors = [editor for editor in held.editors if editor is not self]
        self._settle(left, held.live() is None)

    def _leave(self, left: "dict | None" = None) -> None:
        if self._settled:
            return
        self._settled = True
        window = int(self._window)
        self._host._set_changed_handler(window, None)
        self._host._set_released_handler(window, None)
        # a structure the window let go of was handed back then
        if not self._released:
            self._hand_back(left if left is not None else self._host._closed_with(window))

    @property
    def host(self):
        """The `clausters.gui.host.GuiHost` it is open on, or ``None``."""
        return self._host

    @property
    def window(self):
        """The open window's handle, or ``None``."""
        return self._window

    @property
    def id(self):
        """The open window's id, or ``None``."""
        return None if self._window is None else int(self._window)

    @property
    def closed(self) -> bool:
        """Whether it is done with its window: the window is gone. A window
        that let go of what this handler opened it over is still its own."""
        return self._window is None or self._window.closed

    def wait(self, timeout: "float | None" = None) -> bool:
        """Hold the calling thread until the window is closed: ``True`` when it
        closed, ``False`` when ``timeout`` ran out first."""
        if self._window is None:
            return True
        done = self._window.wait(timeout)
        if done:
            self._leave()
        return done

    def on_closed(self, func):
        """Call ``func()`` when its window goes, and return ``self``. ``None``
        clears it."""
        self._opened()
        self._on_closed = func
        return self

    def release(self):
        """**Let go of the window, and leave it open**: the structure is the
        script's again, holding what the window left it as, as a close
        leaves it, and the window goes on as the host's own, with its work,
        asking before a close loses it, until a client takes it by its id
        (`clausters.gui.editing.open_app` with ``window``). The editor is
        `closed` from then on. A script's session ending in the code editor
        lets go of its applications' windows the same way."""
        if self.closed:
            return self
        self._host.release_app(int(self._window))
        self._leave()
        return self

    def close(self):
        """Close the window, and what plays it, without asking: what it edits
        is the script's, and is left as the window has it."""
        if not self.closed:
            self._do("close")
            self._host._wait_while(lambda: not self.closed, 5.0)
        if self._window is not None:
            self._leave()
        return self

    def _opened(self):
        if self._window is None:
            raise RuntimeError(f"open() the {self._app} editor first")
        return self._window

    # ---- the door ----

    def _app_call(self, call: dict):
        """One call to the application through the window's door, and its
        answer."""
        window = self._opened()
        return self._host.call_app(window, call)

    def _call(self, verb: str, **args) -> dict:
        """One verb of the window's editor, read; it changes nothing the window
        draws."""
        return self._app_call({"member": {"verb": verb, **args}}) or {}

    def _set(self, **args) -> None:
        """A setting of the window's, which then redraws it."""
        self._do("set", call={"verb": "sync", **args})

    def _query(self, name: str) -> dict:
        return self._app_call({"query": name}) or {}

    def _do(self, verb: str, **args):
        """One action of the application, carried to its end, and its result."""
        return self._app_call({"do": {"verb": verb, **args}})

    def _verb_with(self, verb: str, args: dict) -> bool:
        """**One verb of the window, with what it acts on named**, as the
        window's menu entry does it on what the hand holds; what is ``None``
        is left to the window. Answers whether anything changed."""
        if not self._has_window():
            return False
        named = {key: value for key, value in args.items() if value is not None}
        answer = self._do("event", addr="/gui_event",
                          args=[int(self._window), 0, 0, verb, named])
        self._taken()
        return bool(answer)

    def _sent(self, path) -> str:
        """``path`` as this window's application is told it."""
        # with no window the verb itself refuses
        return str(path) if self.host is None else self.host._sent(path)

    # ---- its panels ----

    @property
    def panels(self) -> dict:
        """**The window's panels**, by name, each with whether it is shown:
        the audio editor's ``files``, ``spectrogram_settings``,
        ``processes``, ``gain_envelope``, ``markers`` and ``history``; the multitrack's
        ``sources``, ``inspector``, ``effects``, ``arrange``, ``markers``,
        ``history``, ``mixer``, ``routing`` and ``links``; the roll's
        ``events``, ``display``, ``markers`` and ``history``; the score
        editor's ``history`` and its palettes (``notes``, ``accidentals``,
        ``articulations``, ...)."""
        return dict(self._call("panels"))

    def show_panel(self, name: str) -> bool:
        """**Show the panel** ``name`` (`panels`), as its View menu entry
        does; no edit. Answers once the window is drawn with it, and raises
        `ValueError` with the reason when the window has no panel by that
        name."""
        return self.verb(f"show_panel:{name}")

    def hide_panel(self, name: str) -> bool:
        """**Hide the panel** ``name``, as its close mark does; no edit.
        Raises `ValueError` when the window has no panel by that name."""
        return self.verb(f"hide_panel:{name}")

    def toggle_panel(self, name: str) -> bool:
        """**Show the panel** ``name`` **if it is hidden, hide it if it is
        shown**: what its View menu entry and its key do; no edit."""
        return self.verb(f"toggle_panel:{name}")

    # ---- the history its window walks ----

    def undo(self) -> bool:
        """Step back over the last entry of the history its window walks;
        whether anything moved."""
        return bool(self._do("undo"))

    def redo(self) -> bool:
        """Step forward again after `undo`; whether anything moved."""
        return bool(self._do("redo"))

    def go_to_state(self, state: int) -> bool:
        """**Go to a state of the history**, in one step: the one after
        ``state`` of its entries (`history_entries`), ``0`` the one before them
        all. However many entries are between, what is drawn and what sounds
        change once. Whether anything moved."""
        return bool(self._do("go_to_state", state=int(state)))

    @property
    def can_undo(self) -> bool:
        """Whether there is an edit to step back over."""
        return bool(self._query("history").get("canUndo"))

    @property
    def can_redo(self) -> bool:
        """Whether there is an undone edit to step forward into."""
        return bool(self._query("history").get("canRedo"))

    @property
    def undo_label(self) -> "str | None":
        """What an undo would be called, for a menu item."""
        return self._query("history").get("undoLabel")

    @property
    def redo_label(self) -> "str | None":
        """What a redo would be called, for a menu item."""
        return self._query("history").get("redoLabel")

    @property
    def history_entries(self) -> "list[str]":
        """**The entries of the history**, oldest first, by the text an undo
        names each with; the ones undone last, until a new edit drops them."""
        return list(self._query("history").get("entries") or ())

    @property
    def history_state(self) -> int:
        """How many of its entries are done: where `go_to_state` goes back to."""
        return int(self._query("history").get("state") or 0)

    # ---- what the window holds ----

    @property
    def version(self) -> int:
        """**The version of what the window holds now**: its editing
        context's, which every edit moves, a hand's or a script's, in this
        window or another of the same context. It is the version `read`
        answers with, so a structure read before can be told stale."""
        return int(self._query("version").get("version", 0))

    def read(self):
        """**What the window holds now, whole, and its version**:
        ``(structure, version)``, read in one turn, so no edit falls between
        two of its parts.

        The structure is a copy, of the kind the editor edits (the
        multitrack's `clausters.document.Multitrack`, a roll's
        `clausters.seq.EventSequence`, a page's `clausters.notation.Score`,
        or the sequence it reads), whoever made it: the one this editor was
        opened over, one the window was opened empty on, or one the hand
        opened in it. It is the script's, and the window does not change it
        afterwards; ``None`` when the window holds no document."""
        answer = self._app_call({"read": {}}) or {}
        return self._read_back(answer), int(answer.get("version", 0))

    def _read_back(self, held: dict):
        """The structure ``held`` names, as `read` answers it."""
        raise NotImplementedError

    #: What a window's time ruler counts in, by the verb that chooses it.
    def _ruler(self) -> str:
        """The unit the window's time ruler counts in, read off its actions:
        the name after ``ruler_`` of the one checked."""
        return self._chosen("ruler_")

    def _chosen(self, group: str) -> str:
        """Which of the window's verbs that begin with ``group`` is checked:
        its name after it."""
        for verb, reading in self.actions.items():
            if verb.startswith(group) and (reading or {}).get("checked"):
                return verb[len(group):]
        return ""

    def _set_ruler(self, unit: str) -> None:
        """Ask the window's ruler verb for ``unit``; `ValueError` for no unit
        the window offers."""
        self._choose("ruler_", unit)

    def _choose(self, group: str, unit: str) -> None:
        """Ask the window's verb for ``unit`` among those that begin with
        ``group``, a ruler's units; `ValueError` for none it offers."""
        if f"{group}{unit}" not in self.actions:
            units = sorted(v[len(group):] for v in self.actions if v.startswith(group))
            raise ValueError(f"a ruler counts in one of {units}, not {unit!r}")
        self.verb(f"{group}{unit}")

    _FOLLOW_MODES = ("off", "page", "continuous")

    @property
    def follow(self) -> str:
        """**How the window's views follow the playing cursor**: ``"off"``
        (they stay where they were left), ``"page"`` (a page at a time, turned
        when the cursor reaches the view's end) or ``"continuous"`` (the
        cursor still at the middle, the views moving under it). It is the
        View menu's Follow, the window's own and no edit, ``"off"`` until
        another is chosen; read off the window's actions. The host moves the
        views from the transport, so no message crosses a frame; a hand down
        on them while they play holds them until it lets go, and nothing else
        does: a zoom keeps the play cursor where it stands."""
        actions = self.actions
        for mode in self._FOLLOW_MODES:
            if (actions.get(f"follow_{mode}") or {}).get("checked"):
                return mode
        return ""

    @follow.setter
    def follow(self, mode: str) -> None:
        """Ask the window's follow verb for ``mode``; `ValueError` for no
        mode."""
        if mode not in self._FOLLOW_MODES:
            raise ValueError(f"a view follows 'off', 'page' or 'continuous', not {mode!r}")
        self.verb(f"follow_{mode}")

    @property
    def overview(self) -> bool:
        """**Whether the window shows its overview**: the strip over the views
        with everything on their time axis in small and a rectangle over the
        part they show, which a hand drags to scroll and stretches by an edge
        to zoom. It is the View menu's Overview, the window's own and no edit:
        on at first in the audio editor, and off in the multitrack and the
        roll until it is turned on, ``editor.overview = True``. A window with
        no chrome has none."""
        return bool((self.actions.get("overview") or {}).get("checked"))

    @overview.setter
    def overview(self, on: bool) -> None:
        if bool(on) != self.overview:
            self.verb("overview")

    @property
    def grid_lines(self) -> bool:
        """**Whether the grid's lines are drawn** down the multitrack's tracks
        or the roll: one where each bar starts and a fainter one at each step
        of the grid, fewer of them the farther out the view is. It is the View
        menu's Grid lines, the window's own and no edit; on at first,
        ``editor.grid_lines = False`` to hide them. A window with no grid
        refuses it."""
        return bool((self.actions.get("grid_lines") or {}).get("checked"))

    @grid_lines.setter
    def grid_lines(self, on: bool) -> None:
        if bool(on) != self.grid_lines:
            self.verb("grid_lines")

    @property
    def actions(self) -> dict:
        """**The window's actions as they read now**, by verb: what each
        addresses (``target``), whether it can be taken (``enabled``, and
        ``reason`` when not), a switch's or a choice's ``checked``."""
        return self._query("actions")

    def adopt(self) -> None:
        """Nothing to bring in step: what a script changes is the window's
        already, and every window over it is redrawn when it does."""


class HostedTransport(MultitrackTransport):
    """**The transport a roll or a page plays on**, as a script plays it, in
    beats: its window's own, each verb one call to the application."""

    def __init__(self, editor):
        super().__init__(editor)
        self._span = None
        self._looping = False

    @property
    def span(self) -> "tuple | None":
        """The time range the space bar plays, ``(start, end)`` in beats, which
        a Shift+drag on a roll's ruler sweeps; ``None`` with none. Set it to draw one."""
        written = self._editor._call("range").get("range")
        return None if written is None else (float(written[0]), float(written[1]))

    @span.setter
    def span(self, span) -> None:
        self._editor.show_span(span)

    def loop(self, start: "float | None" = None, end: "float | None" = None,
             *, on: bool = True) -> "HostedTransport":
        """The loop switch: over ``start``..``end`` beats when both are given,
        else over the span or every note, followed at once by a pass under
        way."""
        args = {"looping": bool(on)}
        if start is not None and end is not None:
            args["range"] = [float(start), float(end)]
        self._editor._do("loop", **args)
        return self
