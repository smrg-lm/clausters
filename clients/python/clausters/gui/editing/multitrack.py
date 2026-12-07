"""The **multitrack**: its tracks read from their files and played by the
application the GUI host holds, and this script its handler.

The multitrack is one program, and it is not this one. The GUI host opens it
(`clausters.gui.host.GuiHost.open_app`) in a window of the host's, on an
engine of the application's own: over a saved multitrack, whose takes are read
where they are -- their headers when it opens, their samples as the transport
reads them, their peaks, kept in the multitrack's ``peaks/`` folder, as the
window draws them -- or over a `clausters.document.Multitrack` handed to it
whole, an **untitled multitrack** with no file behind it until it is saved.
What a gesture does, the history, the playback and the save all run in the
host's process. Every member below is one call to the application
(`clausters.gui.host.GuiHost.call_app`), and what it answers is read from
there each time rather than kept here.

**The script's multitrack is the window's while it is open.** The
`clausters.document.Multitrack` it was opened over -- the file's, or the
one handed over -- reads and writes the multitrack the application holds: a
read answers what the window shows now, a change is an edit of the window's,
undone by its Ctrl+Z, and ``multitrack.history`` is the window's history.
When the window goes, the multitrack holds what the window left it as.

A box of notes plays the sequence the multitrack holds for it, and a double
click on one opens its roll in the same application, one history with the
multitrack.
"""

import os
import weakref
from typing import TYPE_CHECKING

from .hosted import HostedEditor, MultitrackTransport, _Block, _Held, _RemoteHandle, _RemoteHistory
from .marking import Marking

if TYPE_CHECKING:
    from .events import NotesEditor

# **What a window left each multitrack as**, by the multitrack: its contents,
# its file and its last save (a `/gui_app_open` snapshot), so that opening it
# again, from this handler or from a later `edit`, reads none of it from the
# file over changes the window left behind
_snapshots = weakref.WeakKeyDictionary()


class MultitrackEditor(Marking, HostedEditor):
    """**The multitrack the GUI host holds, and this script its handler.**

    `clausters.gui.edit` over a `clausters.gui.editing.MultitrackFile` that has a
    file, or over a `clausters.document.Multitrack`, answers one, open.
    Each member is a call to the application in the host's process,
    answered by it.

    **What is marked** (`selected`, `select`, `unselect`) is the boxes the
    hand holds -- a click, Alt+click or a marquee -- as the
    `clausters.document.Region` objects of the multitrack, in the order
    the boxes are drawn. The window's, not the multitrack's: it enters no
    history, and nothing is marked with no window open. (The time range a
    sweep leaves is the transport's.)

    Args:
        structure: ``None`` opens over a new, untitled multitrack, as File >
            New makes one. Otherwise, what to open: a `clausters.gui.editing.MultitrackFile`, by the
            file it was opened from or saved to; or a
            `clausters.document.Multitrack`, as an untitled multitrack whose
            first `save` names its file.
        title: the window's title; the file's name when not given,
            ``"Untitled"`` for a multitrack.
        chrome: ``False`` opens the multitrack alone, with none of the
            application's chrome around it (its transport row kept under it),
            the keys kept.

    Raises:
        ValueError: a multitrack with no file: save it first.
    """

    def __init__(self, structure=None, *, title: "str | None" = None,
                 chrome: bool = True):
        from ...document import Multitrack

        if structure is None:
            self._file = None
            self._multitrack = None
            self._path = None
            default = "Multitrack"
        elif isinstance(structure, Multitrack):
            self._file = None
            self._multitrack = structure
            self._path = None
            default = "Untitled"
        else:
            path = getattr(structure, "path", None)
            if path is None:
                raise ValueError(
                    "the multitrack editor opens a file, and this one has "
                    "none: save it first (`file.save(path)`)")
            self._file = structure
            self._multitrack = structure.multitrack
            self._path = str(path)
            default = os.path.basename(self._path)
        HostedEditor.__init__(self, title=str(title) if title is not None else default,
                              chrome=chrome)
        self._local = None
        self._holders = _Held()
        self._snapshot = _snapshots.get(self._multitrack) if self._multitrack is not None else None
        if self._snapshot is not None:
            self._path = self._snapshot.get("path")

    _app = "multitrack"

    # ---- the window ----

    def _held(self) -> _Held:
        return self._holders

    def _options(self, beside) -> dict:
        """Opened again after its window went, it is opened over what that
        window left it as (the module's docstring)."""
        if self._snapshot is not None:
            snapshot = dict(self._snapshot)
            snapshot["file"] = dict(snapshot["file"], multitrack=self._multitrack.write())
            return {"snapshot": snapshot}
        if self._path is not None:
            return {"path": self._path}
        if self._multitrack is not None:
            return {"multitrack": self._multitrack.write()}
        return {}

    def _take(self) -> None:
        # the script's multitrack reads and writes the window's from now on
        if self._multitrack is not None:
            self._local = self._multitrack._mt
            self._multitrack._mt = _RemoteHandle(self)

    def _settle(self, left: "dict | None", last: bool) -> None:
        """Hand the script's multitrack back, once the window is done with
        it: what the window left it as, and the file it was opened over
        brought to the same. A window that let go hands its snapshot over as
        ``left``; one that closed, the multitrack, with the snapshot beside
        it."""
        window = int(self._window)
        if self._released:
            snapshot, left = left, self._host._closed_with(window)
        else:
            snapshot = self._host._closed_snapshot(window)
        if self._local is None:
            return
        from ... import _native
        from .multitrack_file import MultitrackFile

        if snapshot is not None:
            left = snapshot["file"].get("multitrack", left)
        local, self._local = self._local, None
        self._multitrack._mt = _native.MultitrackHandle(left) if left is not None else local
        if snapshot is None:
            return
        _snapshots[self._multitrack] = snapshot
        self._snapshot = snapshot
        self._path = snapshot.get("path")
        if self._file is not None and self._multitrack is not None:
            restored = MultitrackFile.read(snapshot["file"])
            restored.multitrack = self._multitrack
            restored.path = self._path
            self._file.__dict__.update(restored.__dict__)

    @property
    def multitrack(self):
        """The `clausters.document.Multitrack` it was opened over: the
        window's while it is open, ``None`` for one opened over nothing."""
        return self._multitrack

    def _read_back(self, held: dict):
        from ...document import Multitrack

        written = held.get("multitrack")
        return Multitrack.read(written) if written is not None else None

    @property
    def file(self):
        """The `clausters.gui.editing.MultitrackFile` it was opened over, or ``None``
        for an untitled one."""
        return self._file

    @property
    def path(self) -> "str | None":
        """The file it opened or last saved, or ``None`` for an
        untitled one."""
        return self._path

    def open_roll(self, region) -> "NotesEditor":
        """**The roll of a box of notes**, as a double click on the box opens
        it: ``region``, a `clausters.document.Region` whose box reads a
        sequence of events, edited in a window of its own, opened if none is
        open over it, in the multitrack's history -- an edit in either window
        is undone from both, and the roll goes when the multitrack does.

        Answers the roll's `clausters.gui.editing.NotesEditor`, the one this
        handler answered before while that window is open. Its ``structure``
        is the `clausters.seq.EventSequence` the multitrack holds for the box, the
        window's while it is open as a notes editor's is.

        Raises `ValueError` for a box that holds no notes.
        """
        from .events import NotesEditor

        named = (region.content.window or {}).get("source")
        named = named.get("source") if isinstance(named, dict) else None
        held = None if self._file is None or named is None else self._file.source(named)
        if held is None or held.sequence is None:
            raise ValueError("the box holds no notes")
        window = int((self._app_call({"roll": int(region._id)}) or {})["window"])
        rolls = self.__dict__.setdefault("_rolls", [])
        rolls[:] = [roll for roll in rolls if not roll.closed]
        for roll in rolls:
            if roll.id == window:
                return roll
        roll = NotesEditor(held.sequence, title=f"notes {named}")
        # the host opened it for this client without a `/gui_app_open`
        self._host._hold_open(window)
        roll._hold(self._host, window)
        rolls.append(roll)
        return roll

    # ---- the door ----

    def _handle(self, call: dict, *, label: "str | None" = None):
        """One verb of the multitrack's handle, asked of the window's. An edit
        inside a ``with multitrack.history(...)`` block is applied now and
        recorded when the block ends."""
        if self.closed:
            if self._window is not None:
                self._leave()
            return self._multitrack._mt.call(**call)
        args = {"call": call}
        if label is not None:
            args["label"] = label
        block = self._legs is not None and call.get("verb") == "apply"
        if block:
            args["record"] = False
        answer = self._do("handle", **args)
        if block and isinstance(answer, dict) and answer.get("applied") \
                and "current" in answer:
            self._legs.append({"forward": call["intent"], "backward": answer["current"]})
        return answer

    def _edit(self, intent: dict, label: str) -> dict:
        """A change the script's multitrack makes: an edit of the window's,
        under ``label``."""
        return self._handle({"verb": "apply", "intent": intent}, label=label)

    def _block(self, label: str) -> _Block:
        return _Block(self, label)

    @property
    def _history(self) -> _RemoteHistory:
        return _RemoteHistory(self)

    # ---- the window's verbs ----

    def split(self) -> bool:
        """Split the box under the cursor: the window's ``split`` (`verb`)."""
        return self.verb("split")

    def join(self) -> bool:
        """Join the selected boxes: the window's ``join`` (`verb`)."""
        return self.verb("join")

    def quantize(self) -> bool:
        """Move the selected boxes onto the grid: the window's ``quantize``
        (`verb`)."""
        return self.verb("quantize")

    def stop_at_end(self) -> bool:
        """Switch whether a pass stops where the contents end: the window's
        ``stop_at_end`` (`verb`)."""
        return self.verb("stop_at_end")

    def reset_heights(self) -> bool:
        """Give every track its default height back: the window's
        ``reset_heights`` (`verb`)."""
        return self.verb("reset_heights")

    def compact_tracks(self) -> bool:
        """Fit every track into the window: the window's ``compact_tracks``
        (`verb`)."""
        return self.verb("compact_tracks")

    def view_wave(self) -> bool:
        """Draw every box of samples as its take's waveform, as the audio
        editor draws a take: the window's ``view_wave`` (`verb`)."""
        return self.verb("view_wave")

    def view_spectrogram(self) -> bool:
        """Draw every box of samples as its take's spectrogram, as the audio
        editor draws a take: the window's ``view_spectrogram`` (`verb`)."""
        return self.verb("view_spectrogram")

    # ---- the grid ----

    def _editor(self, call: dict):
        """One verb of the window's editor (``grid``, ``sync``), and its
        answer."""
        return self._do("verb", call=call) or {}

    @property
    def grid(self) -> float:
        """The grid a box snaps to and `quantize` moves it onto, in beats."""
        return float(self._editor({"verb": "grid"}).get("grid", 0.0))

    @grid.setter
    def grid(self, beats: float) -> None:
        self._editor({"verb": "sync", "grid": float(beats)})

    @property
    def snap_to_grid(self) -> bool:
        """Whether a box the hand moves snaps to the grid."""
        return bool(self._editor({"verb": "grid"}).get("snap"))

    @snap_to_grid.setter
    def snap_to_grid(self, on: bool) -> None:
        self._editor({"verb": "sync", "snap": bool(on)})

    @property
    def grid_relative(self) -> bool:
        """**Whether a box the hand moves goes by whole grid steps** from
        where it was, keeping how far off a line it sat, rather than onto a
        line: the View menu's ``grid_relative`` (`verb`), the window's own."""
        return bool(self._editor({"verb": "grid"}).get("relative"))

    @grid_relative.setter
    def grid_relative(self, on: bool) -> None:
        if bool(on) != self.grid_relative:
            self.verb("grid_relative")

    # ---- the area, and the policies every verb is passed ----

    def delete_time(self) -> bool:
        """**Delete the time range a sweep left**, over the rows it crossed,
        closing the gap per track, or over every track while the ripple is
        ``"all"``. The window's ``delete_time`` (`verb`)."""
        return self.verb("delete_time")

    def insert_time(self) -> bool:
        """**Insert as much time as the range a sweep left**, at its start,
        over the rows it crossed: the window's ``insert_time`` (`verb`)."""
        return self.verb("insert_time")

    def crop(self) -> bool:
        """**Crop to the range a sweep left**, over the rows it crossed: the
        window's ``crop`` (`verb`)."""
        return self.verb("crop")

    def _policies(self) -> dict:
        return self._editor({"verb": "policies"})

    @property
    def ripple(self) -> str:
        """**What closes up behind a delete** and moves for an insert:
        ``"off"``, ``"track"`` or ``"all"``: the Edit menu's Ripple, the
        window's own, passed to every verb."""
        return str(self._policies().get("ripple", "off"))

    @ripple.setter
    def ripple(self, ripple: str) -> None:
        self.verb(f"ripple_{ripple}")

    @property
    def overlap(self) -> str:
        """**What a box placed over another does to it**: ``"layer"``,
        ``"replace"`` or ``"crossfade"``, the Edit menu's Overlap. A layer
        and a crossfade are the multitrack's own default (`Multitrack.crossfade`,
        an edit); a replace is the window's."""
        return str(self._policies().get("overlap", "layer"))

    @overlap.setter
    def overlap(self, overlap: str) -> None:
        self.verb(f"overlap_{overlap}")

    @property
    def follows(self) -> bool:
        """**Whether automation follows the edits**: a box moved, copied or
        pasted takes the span of its track's curves under it: the Edit
        menu's entry, the window's own."""
        return bool(self._policies().get("follows"))

    @follows.setter
    def follows(self, on: bool) -> None:
        if bool(on) != self.follows:
            self.verb("follows")

    @property
    def paste_mode(self) -> str:
        """**What a paste does to what is under it**: ``"merge"``,
        ``"overwrite"`` or ``"insert"``: the Edit menu's Paste mode, the
        window's own."""
        return str(self._policies().get("paste", "merge"))

    @paste_mode.setter
    def paste_mode(self, mode: str) -> None:
        self.verb(f"paste_{mode}")

    @property
    def ruler(self) -> str:
        """**What the window's time ruler counts in**: ``"beats"`` (bars and
        beats, through the tempo map), ``"time"`` (minutes and seconds) or
        ``"samples"`` -- the View menu's Ruler, the window's own and no edit. The multitrack's ruler is over its tracks, bars
        and beats until another is chosen."""
        return self._ruler()

    @ruler.setter
    def ruler(self, unit: str) -> None:
        self._set_ruler(unit)

    # ---- what the hand holds ----

    def _marked(self) -> list:
        """The regions of the boxes the window holds."""
        if self.closed:
            return []
        from ...document import Region

        multitrack = self.multitrack
        if multitrack is None:
            return []
        held = self._query("selected").get("selected") or []
        return [multitrack._view(Region, int(region)) for region in held]

    def _mark(self, regions) -> None:
        """Hold the boxes of ``regions`` in the window."""
        if self.closed:
            return
        self._do("select", regions=[int(region._id) for region in regions or ()])

    # ---- the transport, and what is heard ----

    @property
    def transport(self) -> MultitrackTransport:
        """**The multitrack's transport** (`MultitrackTransport`)."""
        return MultitrackTransport(self)

    @property
    def output(self) -> dict:
        """**What the engine plays**: each track's meter levels by track id
        (``tracks``), and the samples played as silence for want of a frame
        read in time since the engine opened (``starved``)."""
        return self._query("output")

    # ---- saving ----

    def save(self, path: "str | None" = None) -> str:
        """**Write the multitrack as the edits have left it**: over the file it
        was opened from, or, given a ``path``, there, which a later `save`
        then writes over. An untitled one needs a ``path`` the first time.
        Every file inside the multitrack's folder, or inside its project
        (`clausters.Project`), is written relative to it.
        With no ``path``, a file another program changed since it was read,
        or one holding more than this writes, is not written over: the save
        raises an error that says why, and naming the path, this one
        included, writes it.
        Answers the path written."""
        args = {} if path is None else {"path": self._sent(path)}
        answer = self._do("save", **args) or {}
        written = answer.get("destination", args.get("path", self._path))
        if written is not None:
            self._path = str(written)
        return written

    # ---- the window's multitrack ----

    def new_file(self) -> None:
        """**A new, untitled multitrack in the window**, as its File > New puts
        one there. The window lets go of the multitrack it was opened over:
        this multitrack holds what the window left it as, as a close leaves
        it, and the window goes on as the host's own."""
        self._do("new_file")

    def open_file(self, path) -> None:
        """**The file at ``path`` in the window**, as its File > Open
        opens one, letting go of the multitrack it was opened over as
        `new_file` does. A multitrack another window of the host holds is not
        opened twice: that window comes forward and this raises."""
        self._do("open", path=self._sent(path))

    def close_file(self) -> None:
        """**No multitrack in the window**, as its File > Close file leaves
        it, letting go of the one it was opened over as `new_file` does."""
        self._do("close_file")

    # ---- importing ----

    def import_audio(self, paths, *, copy: bool = False, at: "float | None" = None,
                     track=None, place: bool = True) -> list:
        """**Sound files brought into the multitrack**, as File > Import >
        Audio file... brings them: each file a source of the multitrack, and a
        box of its whole length starting at ``at`` (seconds; the window's
        mark when not given). The first goes on ``track`` (a
        `clausters.document.Track`), on top of what it overlaps there; each
        further one on a new track of its own right below it. With no
        ``track`` every file goes on a new track at the end, named after its
        file and as wide as it. One entry of the history: one undo takes the
        whole import back.

        A file is read where it is, and never written. With ``copy`` it is
        copied into the multitrack's ``audio/`` folder first, and the multitrack
        reads the copy; a compressed file (FLAC, Ogg, MP3...) is always
        decoded there, since a box reads its samples in place. Either needs
        a multitrack with a folder: an untitled one outside a project
        refuses them, saying so.

        With ``place`` off the files are only the multitrack's sources, on
        no track: its list of sources (`sources_panel`) shows them, to be
        placed later with `place` or by dragging them onto the tracks.

        Answers the sources the files became, in order, once they are
        placed.
        """
        if isinstance(paths, (str, os.PathLike)):
            paths = [paths]
        args = {"kind": "audio", "paths": [self._sent(p) for p in paths], "copy": bool(copy),
                "place": bool(place)}
        if at is not None:
            args["at"] = float(at)
        if track is not None:
            args["track"] = int(track._id)
        answer = self._do("import", **args) or {}
        return [int(source) for source in answer.get("sources", [])]

    def import_midi(self, paths, *, split: bool = True, tempo: "bool | None" = None,
                    at: "float | None" = None, track=None) -> list:
        """**MIDI files brought into the multitrack**, as File > Import >
        MIDI file... brings them: a Standard MIDI File, a MIDI 2.0 Clip
        File or a sequence's own (`clausters.seq.EventSequence.save`), placed
        at ``at`` (seconds; the window's mark when not given) on ``track`` and
        below it, as `import_audio` places sound files, a box of notes as long
        as its sequence sounds.

        With ``split`` each MIDI track of a file that plays notes is a
        sequence of its own on a track of its own, named after it; without,
        the file is one box, and the multitrack names the file itself -- an
        edit of it is saved into the multitrack's folder, never over it.
        ``tempo`` says whether the multitrack takes the first file's tempo
        map; ``None`` takes it where the multitrack holds no region yet. One
        entry of the history, the tempo with it.

        Answers the sources the files' sequences became, in order.
        """
        if isinstance(paths, (str, os.PathLike)):
            paths = [paths]
        args = {"kind": "midi", "paths": [self._sent(p) for p in paths], "split": bool(split)}
        if tempo is not None:
            args["tempo"] = bool(tempo)
        if at is not None:
            args["at"] = float(at)
        if track is not None:
            args["track"] = int(track._id)
        answer = self._do("import", **args) or {}
        return [int(source) for source in answer.get("sources", [])]


    # ---- the sources ----

    @property
    def sources_panel(self) -> bool:
        """**Whether the list of the multitrack's sources is shown**, left
        of the tracks: every take of its table with how many regions read
        it and its shape, and the inspector of the one chosen under it. Its
        rows are dragged onto the tracks to place them, and a double click
        opens the file in the audio editor. View > Sources shows and hides
        it, and setting it is no edit: ``editor.sources_panel = True``."""
        return bool(self._call("sources_panel").get("shown", False))

    @sources_panel.setter
    def sources_panel(self, on: bool) -> None:
        if bool(on) != self.sources_panel:
            self.verb("sources_panel")

    @property
    def inspector_panel(self) -> bool:
        """**Whether the inspector of the boxes held is shown**, right of
        the tracks: where they are and how long, their level, pan, fades,
        mute and color, each field what the boxes held share or marked as
        varying. A value typed there moves each box held by what the shown
        value moved, or with *Relative* off is set on every one, in one
        entry of the history. View > Inspector shows and hides it, and
        setting it is no edit: ``editor.inspector_panel = True``."""
        return bool(self._call("inspector_panel").get("shown", False))

    @inspector_panel.setter
    def inspector_panel(self, on: bool) -> None:
        if bool(on) != self.inspector_panel:
            self.verb("inspector_panel")

    def place(self, sources, *, at: "float | None" = None, track=None) -> list:
        """**Sources of the multitrack placed on the tracks**, as dragging
        their rows of the list onto them places them: a region of each
        source's whole take starting at ``at`` (seconds; the window's mark
        when not given), the first on ``track`` (a
        `clausters.document.Track`) and each further one on the track below,
        a new track where there is none; with no ``track``, each on a new
        track at the end. One entry of the history. ``sources`` are the ids
        `import_audio` answers. Answers them."""
        if isinstance(sources, int):
            sources = [sources]
        args = {"sources": [int(s) for s in sources]}
        if at is not None:
            args["at"] = float(at)
        if track is not None:
            args["track"] = int(track._id)
        answer = self._do("place", **args) or {}
        return [int(source) for source in answer.get("sources", [])]

    def file_info(self, source: int) -> dict:
        """**What the inspector shows of ``source``**, a take of the
        multitrack: ``name``, ``path``, ``container``, ``sample_format``,
        ``rate``, ``channels``, ``frames``, ``seconds``, ``size`` (bytes on
        disk; ``missing`` when the file is not there), ``tags`` and
        ``statistics``, what `analyze` measured over the file it reads now,
        else ``None``. ``ValueError`` for a source that is no take."""
        info = self._call("file_info", source=int(source))
        if "refused" in info:
            raise ValueError(info["refused"])
        return dict(info)

    def analyze(self, source: int) -> dict:
        """**The statistics of ``source``'s file**, measured -- what
        Process > Analyze statistics and the inspector's button measure for
        the source chosen in the list: ``frames``, ``rate``, ``channels``
        (per channel ``min``, ``max``, ``peak``, ``true_peak``,
        ``dc_offset`` and ``rms``, linear) and ``loudness`` (``integrated``
        in LUFS, ``range`` in LU, ``momentary_max`` and
        ``short_term_max``). The multitrack is left as it was. Answers
        them, and the inspector shows them."""
        return dict((self._do("analyze", source=int(source)) or {})["statistics"])


def is_multitrack(structure) -> bool:
    """Whether ``structure`` is a `clausters.document.Multitrack`."""
    from ...document import Multitrack

    return isinstance(structure, Multitrack)
