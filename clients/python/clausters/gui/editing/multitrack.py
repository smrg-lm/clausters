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

from .counting import Counting
from .hosted import HostedEditor, MultitrackTransport, _Block, _Held, _RemoteHandle, _RemoteHistory
from .marking import Marking

if TYPE_CHECKING:
    from .events import NotesEditor

# **What a window left each multitrack as**, by the multitrack: its contents,
# its file and its last save (a `/gui_app_open` snapshot), so that opening it
# again, from this handler or from a later `edit`, reads none of it from the
# file over changes the window left behind
_snapshots = weakref.WeakKeyDictionary()


class MultitrackEditor(Marking, HostedEditor, Counting):
    """**The multitrack the GUI host holds, and this script its handler.**

    `clausters.gui.edit` over a `clausters.gui.editing.MultitrackFile` that has a
    file, or over a `clausters.document.Multitrack`, answers one, open.
    Each member is a call to the application in the host's process,
    answered by it.

    **What is marked** (`selected`, `select`, `unselect`) is the boxes the
    hand holds -- a click, Ctrl+click, Shift+click or a marquee -- as the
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
        is undone from both, and the roll goes when the multitrack does. The
        roll keeps to what the box plays of its sequence (`NotesEditor.keep_to_box`):
        one already open over it, from another box, goes to this one's part.

        Answers the roll's `clausters.gui.editing.NotesEditor`, the one this
        handler answered before while that window is open. Its ``structure``
        is the `clausters.seq.EventSequence` the multitrack holds for the box, the
        window's while it is open as a notes editor's is.

        Raises `ValueError` for a box that holds no notes.
        """
        from ...seq import EventSequence
        from .events import NotesEditor

        named = (region.content.window or {}).get("source")
        named = named.get("source") if isinstance(named, dict) else None
        held = None if self._file is None or named is None else self._file.source(named)
        if held is not None and held.sequence is None:
            raise ValueError("the box holds no notes")
        window = int((self._app_call({"roll": int(region._id)}) or {})["window"])
        rolls = self.__dict__.setdefault("_rolls", [])
        rolls[:] = [roll for roll in rolls if not roll.closed]
        for roll in rolls:
            if roll.id == window:
                return roll
        # one the window made or brought in, which the file as the script read
        # it has not: the roll gives the script what the window holds
        sequence = EventSequence() if held is None else held.sequence
        roll = NotesEditor(sequence, title=f"notes {named}")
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

    def metronome(self) -> bool:
        """Turn the metronome on or off: a click on every beat of the meter
        while the transport rolls, a higher one where a bar starts -- the
        window's ``metronome`` (`verb`, K). It goes straight to the device, so
        no meter shows it and no render has it."""
        return self.verb("metronome")

    def record(self) -> bool:
        """**Record on the tracks armed** (`arm`), or end the recording under
        way: the window's ``record`` (`verb`, Ctrl+R). Each armed track writes
        the device inputs it names (`record_inputs`) into a file beside the
        multitrack's, which lands as a region where it was played: what the
        device takes to be heard and to be read is taken off. A multitrack
        that was never saved has nowhere to record into and is refused. A
        track of notes writes what is played at the MIDI input instead, and a
        box of notes lands.

        While the transport rolls it begins there and the pass rolls on. Over
        a loop each pass is a take lane of its own, the last one played, and
        with a punch (`punch`) what is kept is that span. Landing is one
        edit."""
        return self.verb("record")

    @property
    def recording(self) -> bool:
        """**Whether a recording is being written**."""
        return bool(self._call("recording").get("recording"))

    def arm(self, track=None, on: "bool | None" = None) -> None:
        """**Arm** ``track`` for the next recording, or let it go; the other
        state when ``on`` is not given. With no ``track``, the tracks held:
        the window's ``arm`` (`verb`, Alt+A). The window's state, so no edit;
        a track that plays a bus, a folder, and one frozen or record safe is
        not armed, which `armed` says."""
        self._timeline_verb("arm", on=on,
                            track=None if track is None else int(track._id))

    @property
    def armed(self) -> list:
        """**The tracks armed for recording**, as the
        `clausters.document.Track` of each, in the multitrack's order."""
        ids = set(self._call("recording").get("armed", []))
        if self.multitrack is None:
            return []
        return [t for t in self.multitrack.tracks if int(t._id) in ids]

    def count_in(self, bars: "int | None" = None) -> None:
        """**Count** ``bars`` **bars before a recording begins**, the
        multitrack waiting at its place; ``0`` counts none, and with nothing
        given it is turned on or off. The window's ``count_in`` (`verb`)."""
        self._timeline_verb("count_in", bars=bars)

    def pre_roll(self, bars: "int | None" = None) -> None:
        """**Play** ``bars`` **bars before the place a recording begins at**;
        ``0`` plays none, and with nothing given it is turned on or off. The
        window's ``pre_roll`` (`verb`)."""
        self._timeline_verb("pre_roll", bars=bars)

    def punch(self, start: "float | None" = None, end: "float | None" = None) -> bool:
        """**Keep what is recorded from** ``start`` **to** ``end``, in seconds,
        and nothing outside it. With neither, over the time range selected, or
        the punch there is taken away: the window's ``punch`` (`verb`). One
        edit; on the structure, `clausters.document.Multitrack.punch`."""
        return self._timeline_verb("punch", start=start, end=end)

    def reset_heights(self) -> bool:
        """Give every track its default height back: the window's
        ``reset_heights`` (`verb`)."""
        return self.verb("reset_heights")

    def compact_tracks(self) -> bool:
        """Draw every track as low as its header can be used: the window's
        ``compact_tracks`` (`verb`)."""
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

    @property
    def header_controls(self) -> list:
        """**What the tracks' headers show** after the name, in the order they
        are laid out: ``"gain"``, ``"mute"``, ``"solo"``, ``"automation"``,
        ``"effects"``, ``"arm"``, ``"monitor"``, ``"pan"``, ``"width"``,
        ``"lanes"`` and ``"meter"``. Where a header is too narrow for all of them, the last
        are not drawn. Set to the names to show; the View menu's Track Headers, the window's own."""
        return list(self._editor({"verb": "grid"}).get("headers") or [])

    @header_controls.setter
    def header_controls(self, names) -> None:
        for name in sorted(set(self.header_controls) ^ set(names)):
            self.verb(f"header_{name}")

    # ---- the area, and the policies every verb is passed ----

    def delete_time(self) -> bool:
        """**Delete the time range swept on the ruler**, over every track,
        closing the gap on each, and on the curves and the markers too while
        the ripple is ``"all"``. The window's ``delete_time`` (`verb`)."""
        return self.verb("delete_time")

    def insert_time(self) -> bool:
        """**Insert as much time as the range swept on the ruler**, at its
        start, over every track: the window's ``insert_time`` (`verb`)."""
        return self.verb("insert_time")

    def crop(self) -> bool:
        """**Crop to the range swept on the ruler**, over every track: the
        window's ``crop`` (`verb`)."""
        return self.verb("crop")

    # ---- the verbs over regions ----

    def _region_verb(self, verb: str, regions=None, /, **numbers) -> bool:
        """**One verb over regions**, as the window's menu entry would do it
        over the boxes held, or over ``regions`` when named, with the numbers
        the window would otherwise ask or read off what it shows. Answers
        whether anything changed."""
        named = None if regions is None else [int(r._id) for r in regions]
        return self._verb_with(verb, {**numbers, "regions": named})

    @property
    def nudge_value(self) -> float:
        """**How far a nudge and a slip move**, in seconds; ``0`` is one step
        of the grid where the regions are, the default. The window's own."""
        return float(self._editor({"verb": "grid"}).get("nudge", 0.0))

    @nudge_value.setter
    def nudge_value(self, seconds: float) -> None:
        self._editor({"verb": "sync", "nudge": float(seconds)})

    def nudge(self, by: "float | None" = None, *, earlier: bool = False,
              regions=None) -> bool:
        """**Move the regions** by ``by`` seconds (signed), or by the nudge
        value, later or ``earlier``: the window's ``nudge_later`` and
        ``nudge_earlier`` (Alt+Right, Alt+Left). A group moves whole and a
        region whose position is locked stays."""
        if by is not None:
            return self._region_verb("nudge", regions, at=float(by))
        return self._region_verb("nudge_earlier" if earlier else "nudge_later", regions)

    def spot(self, at: "float | None" = None, *, regions=None) -> bool:
        """**Put the regions' start at** ``at`` seconds, or at the position
        cursor, keeping how they lie to one another: the window's ``spot``."""
        return self._region_verb("spot", regions, at=at)

    def spot_stamp(self, *, regions=None) -> bool:
        """**Put each region back where its source was recorded**, by the
        source's time stamp: the window's ``spot_stamp``."""
        return self._region_verb("spot_stamp", regions)

    def duplicate(self, *, regions=None) -> bool:
        """**A copy of the regions right after them**: the window's
        ``duplicate`` (Ctrl+D)."""
        return self._region_verb("duplicate", regions)

    def repeat(self, times: int = 1, *, linked: bool = False, regions=None) -> bool:
        """**``times`` copies of the regions, one after another**, independent
        or ``linked`` to them: the window's ``repeat``."""
        return self._region_verb("repeat", regions, times=int(times), linked=bool(linked))

    def fill(self, *, regions=None) -> bool:
        """**Copies of the regions up to the end of the time range**: the
        window's ``fill``."""
        return self._region_verb("fill", regions)

    def mute_regions(self, *, regions=None) -> bool:
        """**Mute the regions, or unmute them** if all are muted: the window's
        ``mute_regions`` (M)."""
        return self._region_verb("mute_regions", regions)

    def lock(self, what: str = "all", *, regions=None) -> bool:
        """**Lock the regions'** ``"position"``, ``"length"`` or ``"all"``:
        the window's ``lock_position``, ``lock_length`` and ``lock_all``."""
        return self._region_verb(f"lock_{what}", regions)

    def unlock(self, *, regions=None) -> bool:
        """**Unlock the regions**: the window's ``unlock``."""
        return self._region_verb("unlock", regions)

    def trim_to_range(self, *, regions=None) -> bool:
        """**Trim the regions to the time range**: the window's
        ``trim_to_range``."""
        return self._region_verb("trim_to_range", regions)

    def trim_start(self, at: "float | None" = None, *, regions=None) -> bool:
        """**Trim the regions' start to** ``at``, or to the position cursor:
        the window's ``trim_start``."""
        return self._region_verb("trim_start", regions, at=at)

    def trim_end(self, at: "float | None" = None, *, regions=None) -> bool:
        """**Trim the regions' end to** ``at``, or to the position cursor:
        the window's ``trim_end``."""
        return self._region_verb("trim_end", regions, at=at)

    def slip(self, by: "float | None" = None, *, earlier: bool = False,
             regions=None) -> bool:
        """**Slide what the regions show under them** by ``by`` seconds
        (signed), or by the nudge value, later or ``earlier``, the regions
        staying where they are: the window's ``slip_later`` and
        ``slip_earlier`` (Alt+Shift+Right, Alt+Shift+Left)."""
        if by is not None:
            return self._region_verb("slip", regions, at=float(by))
        return self._region_verb("slip_earlier" if earlier else "slip_later", regions)

    def align(self, edge: str = "start", at: "float | None" = None, *,
              regions=None) -> bool:
        """**Put each region's** ``"start"``, ``"end"`` or ``"snap"`` point at
        ``at``, or at the position cursor: the window's ``align_start``,
        ``align_end`` and ``align_snap``."""
        return self._region_verb(f"align_{edge}" if at is None else "align", regions,
                                 at=at, edge=edge)

    def snap_point(self, at: "float | None" = None, *, regions=None) -> bool:
        """**Set the first region's snap point at** ``at``, or at the
        position cursor: the window's ``snap_point``."""
        return self._region_verb("snap_point", regions, at=at)

    def split_grid(self, *, regions=None) -> bool:
        """**Split the regions at every line of the grid**: the window's
        ``split_grid``."""
        return self._region_verb("split_grid", regions)

    def split_transients(self, *, regions=None) -> bool:
        """**Split the regions where something starts in them**, read off
        their takes' peaks: the window's ``split_transients``."""
        return self._region_verb("split_transients", regions)

    def strip_silence(self, threshold: float = -48.0, shortest: float = 0.1,
                      pad: float = 0.01, *, regions=None) -> bool:
        """**Take out of the regions what is under ``threshold`` dB** for at
        least ``shortest`` seconds, keeping ``pad`` seconds at each edge of
        what stays: the window's ``strip_silence``."""
        return self._region_verb("strip_silence", regions, threshold=float(threshold),
                                 shortest=float(shortest), pad=float(pad))

    def reverse(self, *, regions=None) -> bool:
        """**Read the regions backwards**, or forwards again; linked copies
        follow. The window's ``reverse``."""
        return self._region_verb("reverse", regions)

    def stretch(self, factor: float, *, regions=None) -> bool:
        """**Stretch the regions** to ``factor`` times their length, each
        reading what it read at a playrate ``factor`` times slower and kept
        at its pitch; its fades, curves and snap point scale with it. A hand
        does it with Ctrl on an edge."""
        return self._region_verb("stretch", regions, factor=float(factor))

    def transpose(self, semitones: float, *, regions=None) -> bool:
        """**Transpose the regions to** ``semitones``, apart from what their
        playrate does to their pitch; linked copies follow. The inspector's
        Pitch."""
        return self._region_verb("transpose", regions, semitones=float(semitones))

    def fade_shape(self, side: str, shape: str, curve: float = 0.0, *,
                   regions=None) -> bool:
        """**Give the regions' fades a shape**: their fade ``"in"`` or
        ``"out"``, which keeps its length. ``shape`` is an envelope
        segment's, by name (``"wel"`` is equal power, ``"lin"``, ``"sin"``,
        ``"sqr"``, ``"cub"``), and ``curve`` the curvature a ``"curve"`` one
        has. The window's ``fade_in_*`` and ``fade_out_*``."""
        return self._region_verb("fade_shape", regions, edge=side, shape=shape,
                                 curve=float(curve))

    def keep_pitch(self, on: "bool | None" = None, *, regions=None) -> bool:
        """**Keep the regions at their pitch** when their speed changes, or
        read them as a tape again (``on=False``); with no ``on``, on unless
        every one has it. Linked copies follow. The window's
        ``keep_pitch``."""
        return self._region_verb("keep_pitch", regions, on=on)

    def keep_formants(self, on: "bool | None" = None, *, regions=None) -> bool:
        """**Keep the regions' formants** when they are transposed, or move
        them with the pitch (``on=False``); with no ``on``, on unless every
        one has it. Linked copies follow. The window's ``keep_formants``."""
        return self._region_verb("keep_formants", regions, on=on)

    def channels(self, mode: str, *, regions=None) -> bool:
        """**How the regions' channels reach their outputs**: ``"normal"``,
        ``"swap"``, ``"mono"``, ``"left"`` or ``"right"``; linked copies
        follow. The window's ``channels_*``."""
        return self._region_verb(f"channels_{mode}", regions)

    def polarity(self, channel: "int | None" = None, *, regions=None) -> bool:
        """**Invert the polarity** of the regions' ``channel``, or of every
        channel: the window's ``polarity``."""
        return self._region_verb("polarity", regions, channel=channel)

    def region_midi_output(self, name: "str | None" = None, *, regions=None) -> bool:
        """**The MIDI output boxes of notes play out of**, by its name
        (`clausters.gui.GuiHost.midi_outputs`), whichever track they are on,
        or their track's again when ``name`` is not given (Region > MIDI
        output): the window's ``region_midi_output``."""
        return self._region_verb("region_midi_output", regions, output=name or "")

    def normalize(self, target: float = 0.0, *, regions=None) -> bool:
        """**Set each region's level so its peak reaches ``target`` dB**,
        read off its take's peaks: the window's ``normalize``."""
        return self._region_verb("normalize", regions, target=float(target))

    def paste_attributes(self, facets=None, *, regions=None) -> bool:
        """**Write the copied box's attributes onto the regions**: by default
        its level, edges and curves; ``facets`` names others. The window's
        ``paste_attributes``."""
        return self._region_verb("paste_attributes", regions,
                                 facets=None if facets is None else list(facets))

    def propagate(self, facets=None, kin: str = "source", *, regions=None) -> bool:
        """**Write the first region's attributes onto its kin**: the regions
        over the same ``"source"``, or of the same ``"name"``. The window's
        ``propagate``."""
        return self._region_verb("propagate", regions, kin=kin,
                                 facets=None if facets is None else list(facets))

    def replace_source(self, source: "int | None" = None, *, everywhere: bool = False,
                       regions=None) -> bool:
        """**Read ``source`` instead**, or the source chosen in the list: in
        the regions, or ``everywhere`` their source is read. The window's
        ``replace_source`` and ``replace_source_all``."""
        verb = "replace_source_all" if everywhere else "replace_source"
        return self._region_verb(verb, regions, source=source)

    def group(self, *, regions=None) -> bool:
        """**Make the regions one group**: the window's ``group`` (Ctrl+G)."""
        return self._region_verb("group", regions)

    def ungroup(self, *, regions=None) -> bool:
        """**Undo the regions' groups**: the window's ``ungroup``
        (Ctrl+Shift+G)."""
        return self._region_verb("ungroup", regions)

    def regroup(self) -> bool:
        """**Make the group last undone one group again**: the window's
        ``regroup``."""
        return self._region_verb("regroup")

    def link(self, *, regions=None) -> bool:
        """**Link the regions as copies of one another**: the window's
        ``link``."""
        return self._region_verb("link", regions)

    def unique(self, *, regions=None) -> bool:
        """**Make the regions independent of their copies**: the window's
        ``unique``."""
        return self._region_verb("unique", regions)

    def timebase(self, base: str, *, regions=None) -> bool:
        """**What a tempo change does to the regions**: ``"time"``,
        ``"beats"`` or ``"stretched"``. The window's ``timebase_*``."""
        return self._region_verb(f"timebase_{base}", regions)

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
        beats, through the tempo map), ``"time"`` (minutes and seconds),
        ``"samples"``, or a timecode at a standard frame rate,
        ``"timecode_"`` and its rate (``"timecode_25"``,
        ``"timecode_29_97_drop"``; `clausters.timecode` writes one) -- the
        View menu's Ruler, the window's own and no edit. The multitrack's ruler is over its tracks, bars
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
        file and as wide as it. One entry of the history: one undo takes its
        boxes back and leaves the files in the list of sources.

        A file is read where it is, and never written. With ``copy`` it is
        copied into the multitrack's ``audio/`` folder first, and the multitrack
        reads the copy; a compressed file (FLAC, Ogg, MP3...) is always
        decoded there, since a box reads its samples in place. Either needs
        a multitrack with a folder: an untitled one outside a project
        refuses them, saying so.

        With ``place`` off the files are only the multitrack's sources, on
        no track: its list of sources (the ``sources`` panel) shows them, to be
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

    def add_notes(self, track=None, start: "float | None" = None,
                  end: "float | None" = None) -> int:
        """**An empty box of notes**, to write a part into, as Track > Add notes
        box makes one: from ``start`` to ``end`` (seconds), a bar long
        with no ``end``, and over the window's time range, or from its mark
        on, with neither. It goes on ``track`` (a `clausters.document.Track`;
        the track held when not given) and takes its name; with no track held
        either, on a new one at the end.

        Its sequence counts from the bar the box starts in, by the
        multitrack's tempo and meter. One entry of the history. Answers the
        source the sequence became.
        """
        args: "dict[str, object]" = {"kind": "notes"}
        if track is not None:
            args["track"] = int(track._id)
        if start is not None:
            args["at"] = float(start)
        if end is not None:
            args["end"] = float(end)
        answer = self._do("import", **args) or {}
        return int(answer["sources"][0])

    # ---- the sources ----

    def _effects_verb(self, verb: str, owner=None, **numbers) -> bool:
        """**One verb over a chain**, as the effects' panel does it, over the
        chain of ``owner`` (``"master"``, a `clausters.document.Track` or a
        `clausters.document.Region`) or the one the panel shows."""
        args = {key: value for key, value in numbers.items() if value is not None}
        if owner is not None:
            args["owner"] = _chain_owner(owner)
        if "into" in args:
            args["into"] = _chain_owner(args["into"])
        return self._region_verb(verb, None, **args)

    def show_effects(self, owner, *, processes: bool = False) -> bool:
        """**Show the chain of** ``owner`` in the effects' panel, opened
        if it is not shown, as the ``E`` of a track's header and of a box
        does: the master (``"master"``), a track or a region. With ``processes``, the
        processes of the region ``owner`` instead
        (`clausters.document.Region.processes`), which a render sets and the
        panel shows to be read. No edit."""
        if processes:
            from clausters.document import Region
            if not isinstance(owner, Region):
                raise TypeError("only a Region has processes")
            return self._region_verb("show_effects", None, owner={"processes": int(owner._id)})
        return self._effects_verb("show_effects", owner)

    def insert_effect(self, def_name: str, *, owner=None, at: "int | None" = None,
                      name: "str | None" = None) -> bool:
        """**Insert an effect of the def** ``def_name`` at the end of the
        chain, or at place ``at`` from its first: one edit."""
        return self._effects_verb("insert_effect", owner, to=at, name=name, **{"def": def_name})

    def remove_effect(self, effect: int, *, owner=None) -> bool:
        """**Remove the effect** whose id in its chain is ``effect``: one
        edit."""
        return self._effects_verb("remove_effect", owner, effect=int(effect))

    def move_effect(self, effect: int, to: int, *, owner=None) -> bool:
        """**Move the effect** ``effect`` to place ``to`` of its chain."""
        return self._effects_verb("move_effect", owner, effect=int(effect), to=int(to))

    def bypass_effect(self, effect: int, bypass: "bool | None" = None, *,
                      owner=None) -> bool:
        """**Bypass the effect** ``effect``, or not; the other state when
        ``bypass`` is not given. It is heard as what it is given, faded."""
        return self._effects_verb("bypass_effect", owner, effect=int(effect), bypass=bypass)

    def bypass_effects(self, bypass: "bool | None" = None, *, owner=None) -> bool:
        """**Bypass every effect of a chain**, or let them be heard again as
        they were: one bypassed by itself before stays so. The other state
        when ``bypass`` is not given; **Bypass Effects** in the menu of a
        track and of a box. One edit."""
        return self._effects_verb("bypass_effects", owner, bypass=bypass)

    def set_effect(self, effect: int, control: str, value: float, *, owner=None) -> bool:
        """**Set control** ``control`` of the effect ``effect`` to ``value``,
        as its panel's widget does: one edit."""
        return self._effects_verb("set_effect", owner, effect=int(effect), control=control,
                                  value=float(value))

    def set_sidechain(self, effect: int, *, bus: "int | None" = None, track=None,
                      owner=None) -> bool:
        """**Say what the effect** ``effect`` **listens to** beside what it
        processes, where its def has a sidechain: the bus ``bus``, or the
        track ``track``, which is sent to one before its fader (to a bus it
        is sent to already that feeds no track, or to a new one). With
        neither it listens to what it is given, and a plugin to what it does
        with nothing connected. One edit."""
        fed = {}
        if bus is not None:
            fed["bus"] = int(bus)
        elif track is not None:
            fed["track"] = int(track._id)
        return self._effects_verb("set_sidechain", owner, effect=int(effect), **fed)

    def copy_effects(self, into, *, owner=None) -> bool:
        """**Copy the chain** of ``owner`` (or the one shown) to the end of
        the chain of ``into``, each effect with its values: one edit."""
        return self._effects_verb("copy_effects", owner, into=into)

    def copy_effect(self, effect: int, *, owner=None) -> bool:
        """**Copy the effect** ``effect`` with its values and a plugin's own
        state, for `paste_effect` and `replace_effect`, as **Copy** in the
        effects' panel and in the menu of an effect of a strip do. The window
        keeps the last one copied. No edit."""
        return self._effects_verb("copy_effect", owner, effect=int(effect))

    def paste_effect(self, effect: "int | None" = None, *, owner=None,
                     at: "int | None" = None) -> bool:
        """**Put the effect copied in a chain** (`copy_effect`): after the
        effect ``effect``, at place ``at`` from its first, or at its end with
        neither. Any chain of the multitrack takes it; what it listens to
        beside what it processes goes with it. One edit."""
        return self._effects_verb("paste_effect", owner, to=at,
                                  effect=None if effect is None else int(effect))

    def replace_effect(self, effect: int, def_name: "str | None" = None, *, owner=None,
                       name: "str | None" = None) -> bool:
        """**Replace the effect** ``effect`` by one of the def ``def_name``,
        at its defaults, or by the one copied (`copy_effect`) with none. It
        stands in the same place and stays bypassed if the other was; the
        curves over the other's controls go with it. One edit."""
        return self._effects_verb("replace_effect", owner, effect=int(effect), name=name,
                                  **{"def": def_name})

    def presets(self, def_name: str) -> "list[str]":
        """**The presets of the def** ``def_name``, by name: the ones kept in
        the data folder, then a plugin's own programs."""
        return list(self._query("presets")["presets"].get(def_name, ()))

    def save_preset(self, effect: int, name: str, *, owner=None) -> None:
        """**Keep what the effect** ``effect`` **is set to as the preset**
        ``name`` of its def: every control's value and a plugin's own state,
        in the data folder, where every window finds it. One of that name is
        replaced. No edit."""
        self._effects_verb("save_preset", owner, effect=int(effect), preset=str(name))

    def load_preset(self, effect: int, name: str, *, owner=None) -> bool:
        """**Set the effect** ``effect`` **to the preset** ``name`` of its
        def (`presets`), one kept or a program of its plugin: one edit.
        A name its def does not have changes nothing, and the status bar
        says so."""
        return self._effects_verb("load_preset", owner, effect=int(effect), preset=str(name))

    def open_effect_editor(self, effect: int, *, owner=None) -> bool:
        """**Open the plugin's own editor** of the effect ``effect``, a
        window the plugin draws on the machine the engine runs on. What a
        hand moves there is an edit of the effect's values, a drag one
        entry of the history, as in the panel; opening it is no edit.
        Refused with the reason when the effect is not a plugin, is not
        heard, or the engine hosts no plugins."""
        return self._effects_verb("open_effect_editor", owner, effect=int(effect))

    def set_instrument(self, track, def_name: "str | None" = None, *,
                       name: "str | None" = None) -> bool:
        """**Set what plays the notes of** ``track``, as its strip's
        instrument does: the def ``def_name``, at its defaults, or the
        default instrument with none. One edit. In the chain's verbs a
        track's instrument is the effect ``0``: `set_effect` sets its
        controls and `open_effect_editor` opens a plugin's own editor."""
        return self._effects_verb("set_instrument", track, name=name, **{"def": def_name})

    def _mixer(self) -> dict:
        return self._call("mixer")

    @property
    def solo_exclusive(self) -> bool:
        """**Whether a solo is exclusive**: a track soloed, from a header or
        the mixer, lets go of every other solo. The window's mode, Track >
        Exclusive solo; no edit."""
        return bool(self._mixer().get("solo_exclusive", False))

    @solo_exclusive.setter
    def solo_exclusive(self, on: bool) -> None:
        if bool(on) != self.solo_exclusive:
            self.verb("solo_exclusive")

    def _mixer_verb(self, verb: str, track=None, **numbers) -> bool:
        """**One verb of the routing**, as the mixer does it, over ``track``
        (a `clausters.document.Track`)."""
        args = {key: value for key, value in numbers.items() if value is not None}
        if track is not None:
            args["track"] = int(track._id)
        return self._region_verb(verb, None, **args)

    def add_bus(self, channels: int = 2, name: "str | None" = None) -> bool:
        """**A new bus** of the session, ``channels`` wide: one edit."""
        return self._mixer_verb("add_bus", channels=int(channels), name=name)

    def set_output(self, track, bus: "int | str | None") -> bool:
        """**Where** ``track``'s **output goes**: the bus ``bus`` (an id), its
        parent with ``None`` (the group that sums it, or the master),
        ``"master"``, the master past its group, or ``"none"``, nowhere, the
        track heard by its sends alone. One edit."""
        return self._mixer_verb("set_output", track,
                                bus=bus if bus is None or isinstance(bus, str) else int(bus))

    def set_input(self, track, bus: "int | None") -> bool:
        """**What** ``track`` **is fed by**: the bus ``bus``, which makes it
        a bus track or a return, or its regions with ``None``. One edit,
        refused for a group, which is fed by the tracks it sums."""
        return self._mixer_verb("set_input", track, bus=None if bus is None else int(bus))

    def add_send(self, track, to: int, *, tap: "str | None" = None,
                 level: "float | None" = None, pan: "float | None" = None,
                 muted: "bool | None" = None) -> bool:
        """**A send of** ``track`` **to the bus** ``to``, at ``tap``
        (``"pre_effects"``, ``"pre_fader"``, ``"post_fader"``, the default),
        its level, pan and mute: one edit."""
        return self._mixer_verb("add_send", track, to=int(to), tap=tap, level=level, pan=pan,
                                muted=muted)

    def set_send(self, track, send: int, *, to: "int | None" = None, tap: "str | None" = None,
                 level: "float | None" = None, pan: "float | None" = None,
                 muted: "bool | None" = None) -> bool:
        """**Send** ``send`` **of** ``track`` changed, each value given: one
        edit."""
        return self._mixer_verb("set_send", track, send=int(send), to=to, tap=tap, level=level,
                                pan=pan, muted=muted)

    def remove_send(self, track, send: int) -> bool:
        """**Send** ``send`` **of** ``track`` removed: one edit."""
        return self._mixer_verb("remove_send", track, send=int(send))

    def new_bus(self, track, *, send: "int | None" = None, name: "str | None" = None) -> bool:
        """**A new bus from a send**: a bus, a track fed by it named
        ``name`` (``Bus N`` when none is named), and ``track``'s send
        ``send`` turned to it (a new send after the fader when none is
        named). One edit."""
        return self._mixer_verb("new_bus", track, send=send, name=name)

    def rename_track(self, track, name: str) -> bool:
        """**``track`` called ``name``** (a `clausters.document.Track`, a
        group or a folder alike); an empty name gives it its kind's default,
        ``Track N``, ``Group N`` or ``Folder N`` -- a header's name typed over
        after a double click. One edit."""
        return self._mixer_verb("rename_track", track, name=str(name))

    def comment_track(self, track, comment: "str | None") -> bool:
        """**Write** ``comment`` **about** ``track`` (a
        `clausters.document.Track`): free text, as the inspector's field over
        the track held writes it; none, or an empty one, takes it away
        (`clausters.document.Track.comment`). One edit."""
        return self._mixer_verb("comment_track", track, comment=comment)

    def add_track(self, beside, *, below: bool = False) -> bool:
        """**A new track beside** ``beside`` (a `clausters.document.Track`),
        at its level: right above it, or with ``below`` right below it and
        everything it holds, in the group that holds it -- a track's menu's
        *New Track*. One edit."""
        return self._mixer_verb("add_track", beside=int(beside._id), below=bool(below))

    def add_notes_track(self, beside=None, *, below: bool = False) -> bool:
        """**A new track of notes**, placed as `add_track` places a track, or
        under them all with no ``beside``: one with the server's own
        instrument, so it records what is played at the MIDI input and not the
        sound card. Another instrument is set in its chain. One edit."""
        return self._mixer_verb(
            "add_notes_track", beside=None if beside is None else int(beside._id),
            below=bool(below))

    def make_group(self, tracks=None, *, name: "str | None" = None,
                   beside=None, below: bool = False) -> bool:
        """**A group over** ``tracks`` (the tracks held when none are given,
        and an empty group when none is held): a track above the first of
        them, in the group that held it, that holds them and sums them
        through a bus of its own, so the tracks it holds that name no output
        are heard through it. With ``beside`` (and ``tracks=[]``) an empty
        group is made beside that track, as `add_track` places a track.
        Named ``Group N`` when ``name`` is not given. One edit."""
        ids = None if tracks is None else [int(t._id) for t in tracks]
        return self._mixer_verb(
            "make_group", tracks=ids, name=name,
            beside=None if beside is None else int(beside._id),
            below=bool(below) if beside is not None else None)

    def make_folder(self, tracks=None, *, name: "str | None" = None,
                    beside=None, below: bool = False) -> bool:
        """**A folder over** ``tracks``, as `make_group` makes a group, that
        does not sum: it only holds them, and has no strip. ``beside`` and
        ``below`` place an empty one as they do there. `folder_sum` turns it
        into a group. One edit."""
        ids = None if tracks is None else [int(t._id) for t in tracks]
        return self._mixer_verb(
            "make_folder", tracks=ids, name=name,
            beside=None if beside is None else int(beside._id),
            below=bool(below) if beside is not None else None)

    def set_folder(self, tracks=None, folder=None) -> bool:
        """**Put** ``tracks`` **in** ``folder``, a group or a folder (the
        tracks held when none are given), after the tracks it holds, or take
        each out of the one that holds it with no ``folder``, as Track > Remove
        from group does. A track whose group is among them goes with
        it. One edit."""
        ids = None if tracks is None else [int(t._id) for t in tracks]
        return self._mixer_verb(
            "set_folder", tracks=ids, folder=None if folder is None else int(folder._id))

    def folder_sum(self, folder=None, sum: "bool | None" = None) -> bool:
        """**Turn a folder into a group, or a group into a folder**: its sum
        on or off (the first group or folder held when none is given; the
        other state when ``sum`` is not given). On, a bus of its own feeds
        it and the tracks it holds that name no output go to it; off, it only
        holds them and has no strip, and its bus goes when nothing else uses
        it. One edit."""
        return self._mixer_verb("folder_sum", folder, sum=sum)

    def set_master_width(self, channels: int) -> bool:
        """**The master made** ``channels`` **wide**, one to eight, as the
        choice in its strip makes it (Mono, Stereo, 3.0, Quad, 5.0, 5.1, 7
        channels, 7.1): what every track's output is mixed into and a render
        writes (`clausters.document.Multitrack.channels`). One edit."""
        return self._mixer_verb("set_master_width", channels=int(channels))

    def set_meter_tap(self, track, tap: str) -> bool:
        """**Where** ``track`` **is metered**: ``"post_fader"``,
        ``"pre_fader"`` or ``"pre_effects"``, as its strip's choice under the
        meter sets it (`clausters.document.Track.meter_tap`). One edit."""
        return self._mixer_verb("set_meter_tap", track, tap=tap)

    def strip_section(self, owner, section: "str | None" = None) -> bool:
        """**Open a section of the strip of** ``owner`` (``"master"`` or a
        `clausters.document.Track`) in the mixer, over its pan and its fader:
        ``"input"``, ``"effects"`` or ``"sends"``, as the icon of its first
        line does. With no ``section``, the strip shows its fader again. The
        window's state, so no edit; the master has its effects alone, and a
        VCA none."""
        args: dict = {"owner": _chain_owner(owner)}
        if section is not None:
            args["section"] = section
        return self._region_verb("strip_section", None, **args)

    @property
    def strip_sections(self) -> list:
        """**The sections open in the mixer**, each as ``(owner, section)``:
        ``"master"`` or the `clausters.document.Track`, and the section's
        word."""
        tracks = {} if self.multitrack is None else {
            int(t._id): t for t in self.multitrack.tracks}
        return [("master" if owner == "master" else tracks.get(owner["track"]), section)
                for owner, section in self._mixer().get("strip_sections", [])]

    def fold(self, folder=None, folded: "bool | None" = None) -> bool:
        """**Fold** ``folder`` **or unfold it**: the tracks it holds hidden
        from the stack, or shown again; the other state when ``folded`` is
        not given. With no ``folder``, every folder is folded where any is
        open and unfolded where all are folded, as Track > Fold/Unfold
        folders does. The window's state, so no edit; a track that is
        not a folder is refused."""
        return self._mixer_verb("fold", folder, folded=folded)

    @property
    def folded(self) -> list:
        """**The folders this window folds**, as the
        `clausters.document.Track` of each, in the multitrack's order."""
        return self._mixer_tracks("folded")

    def folder_view(self, folder=None, view: "str | None" = None) -> bool:
        """**What the row of** ``folder`` **shows**: ``"sum"``, the sum of what
        the group or the folder holds, or ``"minimap"``, a strip per box in its
        track's band; the other one when ``view`` is not given. With no folder,
        those of the groups and folders held. The window's state, as a `fold`
        is, and no edit. A group opens on its sum and a folder on its
        minimap."""
        return self._mixer_verb("folder_view", folder, view=view)

    @property
    def summed(self) -> list:
        """**The groups and folders whose rows show their sums**, as the
        `clausters.document.Track` of each, in the multitrack's order."""
        return self._mixer_tracks("summed")

    def measure_sum(self, folder) -> dict:
        """**The sum of** ``folder`` **measured**: what reaches the group or
        the folder, rendered with every effect, curve and send of it, before
        the group's own effects and fader, and drawn on its row in place of the
        peaks added from the boxes. The file is the window's own, and no source
        of the multitrack. An edit that changes the sum puts the added peaks
        back until it is measured again, or undone. No edit."""
        return dict(self._do("measure_sum", track=int(folder._id)) or {})

    @property
    def measured(self) -> list:
        """**The groups and folders whose sum is measured** as the multitrack
        now is, as the `clausters.document.Track` of each."""
        return self._mixer_tracks("measured")

    def _mixer_tracks(self, name: str) -> list:
        """The tracks the window lists under ``name``."""
        ids = set(self._mixer().get(name, []))
        if self.multitrack is None:
            return []
        return [t for t in self.multitrack.tracks if int(t._id) in ids]

    @property
    def held_tracks(self) -> list:
        """**The tracks the hand holds**, as the `clausters.document.Track`
        of each, in the multitrack's order: those held by their headers, or
        with none those of the boxes held."""
        return self._mixer_tracks("held_tracks")

    def hold_tracks(self, tracks) -> bool:
        """**Hold** ``tracks`` **by their headers and bring them into view**,
        as a row chosen in the list of the tracks does: the boxes held are let
        go, and a folder folded over one of them is unfolded. No edit."""
        return self._mixer_verb("hold_tracks", tracks=[int(t._id) for t in tracks])

    def move_tracks(self, tracks=None, before=None) -> bool:
        """**Put** ``tracks`` (those held when none are given) **before the
        track** ``before``, in the order they are in and in the folder that
        holds it, or after every other and in no folder with none, as a row
        dragged in the list of the tracks goes. Each goes with what it holds.
        One edit."""
        ids = None if tracks is None else [int(t._id) for t in tracks]
        return self._mixer_verb(
            "move_tracks", tracks=ids, before=None if before is None else int(before._id))

    def hide_tracks(self, tracks=None, hidden: "bool | None" = None) -> bool:
        """**Hide** ``tracks`` (those held when none are given), or show them
        with ``hidden`` false; hidden where any of them is shown when it is
        not given. A track hidden takes no row and has no strip, nor does what
        it holds, and it sounds as it did (`clausters.document.Track.hidden`).
        One edit."""
        ids = None if tracks is None else [int(t._id) for t in tracks]
        return self._mixer_verb("hide_tracks", tracks=ids, hidden=hidden)

    def show_every_track(self) -> bool:
        """**Show every track hidden**, as Track > Show all tracks does. One
        edit."""
        return self._mixer_verb("show_every_track")

    def solo_safe(self, track, safe: "bool | None" = None) -> bool:
        """**Make** ``track`` **solo safe**, or not; the other state when
        ``safe`` is not given. A solo elsewhere never silences it."""
        return self._mixer_verb("solo_safe", track, safe=safe)

    @property
    def quick_link(self) -> bool:
        """**Whether the window's quick link is on**: a link set of every
        attribute over the tracks of the boxes held when it was turned on,
        never stored. Track > Quick link (``Alt+L``); setting it is no
        edit."""
        return bool(self._mixer().get("quick_link", False))

    @quick_link.setter
    def quick_link(self, on: bool) -> None:
        if bool(on) != self.quick_link:
            self.verb("quick_link")

    def _link_verb(self, verb: str, tracks=None, **numbers) -> bool:
        args = {key: value for key, value in numbers.items() if value is not None}
        if tracks is not None:
            args["tracks"] = [int(t._id) for t in tracks]
        return self._region_verb(verb, None, **args)

    def make_link(self, tracks=None, *, name: "str | None" = None, edit: "bool | None" = None,
                  mix=None, relative: "bool | None" = None,
                  height: "bool | None" = None, lanes: "bool | None" = None) -> bool:
        """**A link of** ``tracks`` (the tracks held when none are given),
        sharing the selection, its rows' height, its take lanes shown and
        every mix attribute, relative, unless ``edit``, ``height``,
        ``lanes``, ``mix`` (a list of ``"gain"``, ``"pan"``, ``"mute"``,
        ``"solo"``, ``"sends"``, ``"inserts"``) or ``relative`` say
        otherwise. A link carries no signal. One edit."""
        return self._link_verb("make_link", tracks, name=name, edit=edit, height=height,
                               lanes=lanes, mix=None if mix is None else list(mix),
                               relative=relative)

    def set_link(self, link: int, *, tracks=None, name: "str | None" = None,
                 edit: "bool | None" = None, mix=None, relative: "bool | None" = None,
                 active: "bool | None" = None, height: "bool | None" = None,
                 lanes: "bool | None" = None) -> bool:
        """**Link** ``link`` (its id) **changed**, each value given: its
        members, its name, what it shares, whether it acts. One edit."""
        return self._link_verb("set_link", tracks, link=int(link), name=name, edit=edit,
                               height=height, lanes=lanes,
                               mix=None if mix is None else list(mix),
                               relative=relative, active=active)

    def remove_link(self, link: int) -> bool:
        """**Link** ``link`` **removed**; its tracks stay. One edit."""
        return self._link_verb("remove_link", link=int(link))

    def make_vca(self, tracks=None, *, name: "str | None" = None) -> bool:
        """**A VCA over** ``tracks`` (those of the boxes held when none are
        given): a track of its own named ``name``, with no audio, whose
        fader, mute and curve scale theirs without moving their faders. One
        edit."""
        return self._link_verb("make_vca", tracks, name=name)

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

    def _source_verb(self, verb: str, sources, **numbers) -> bool:
        """**One verb over sources of the list**, as its menu does it over the
        ones chosen there. ``sources`` is an id or several."""
        named = [sources] if isinstance(sources, int) else list(sources)
        return self._verb_with(verb, {"sources": [int(s) for s in named], **numbers})

    def open_source(self, source: int) -> None:
        """**Open ``source`` in its editor**, as a double click on its row of
        the list does: a sound file in the audio editor, a file of notes in
        the piano roll."""
        self._source_verb("open_source", source)

    def select_source_boxes(self, sources) -> None:
        """**Hold every box that reads one of ``sources``** (an id or several),
        directly or through a join, and bring their tracks into view."""
        self._source_verb("select_source_boxes", sources)

    def find_source(self, source: int, path) -> bool:
        """**Read ``source``, whose file is missing, from ``path``**, where its
        file is now. The other missing files that are in the folder of
        ``path`` are found with it, since what moves is mostly a folder. A
        source whose file is there is refused, the window saying why, and so
        is a file that does not read.

        No edit: an undo leaves it found, and the file saved names the new
        place. Nothing on the disk is touched. Answers whether anything
        changed."""
        return self._source_verb("find_source", source, path=self._sent(path))

    def remove_sources(self, sources, *, boxes: bool = False) -> bool:
        """**Take ``sources`` (an id or several) out of the multitrack**: out of
        its list and of the file it saves. One that a box reads stays, the
        window saying why, unless ``boxes`` takes its boxes too, which is one
        edit; a hand on the window is asked instead. One a frozen track plays
        always stays, and with one of ``sources`` staying so do the others.

        The removal itself is no edit: an undo that puts back a box puts back
        the source it reads, and otherwise the file is imported again. The
        file on the disk is never touched. Answers whether anything
        changed."""
        return self._source_verb("remove_sources", sources, boxes=bool(boxes))

    def select_unused_sources(self) -> None:
        """**Choose in the list every source nothing reads.**"""
        self._verb_with("select_unused_sources", {})

    def remove_unused_sources(self) -> bool:
        """**Take every source nothing reads out of the multitrack**, as
        `remove_sources` does. Answers whether anything changed: ``False``
        when each one is in use."""
        return self._verb_with("remove_unused_sources", {})

    # ---- renders ----

    def render(self, *, scope: str = "session", tap: str = "master",
               destination: str = "file", originals: str = "kept", tail: float = 0.0,
               tracks=None, regions=None, span=None, path=None,
               format: "str | None" = None, sample_rate: "int | None" = None,
               dither: "str | None" = None, container: "str | None" = None,
               tier: str = "real_time") -> dict:
        """**The multitrack rendered**, by the four axes of Process >
        Render...'s form, in the server's offline render, of what plays:

        - ``scope``, what it takes in: ``"session"`` (everything, from the
          start to the end of the last region), ``"range"`` (everything over
          ``span``, a ``(from, to)`` pair of seconds), ``"tracks"`` (the
          `clausters.document.Track` s of ``tracks``) or ``"regions"`` (the
          `clausters.document.Region` s of ``regions``, over the span they
          cover on each track);
        - ``tap``, where the sound is taken: ``"source"`` (what the regions
          read, dry), ``"clip"`` (with their effects, fades and level),
          ``"pre_fader"`` (the track after its effects), ``"post_strip"``
          (after its fader and pan), ``"through_master"`` (its part of the
          mix) or ``"master"`` (the mix);
        - ``destination``, where it goes: ``"file"`` (one file at ``path``),
          ``"file_per_track"`` and ``"file_per_region"`` (into the folder
          ``path``, each named after what it renders), ``"in_place"`` (a
          region per track over the span, in place of what it rendered),
          ``"new_track"`` (a track below each) or ``"new_lane"`` (a take lane
          of each, made the one that plays);
        - ``originals``, what becomes of what it rendered where it lands:
          ``"kept"``, ``"muted"`` or ``"removed"``, and nothing that was not
          rendered with it.

        A render that lands on the multitrack is refused where a stage it was
        taken after would be heard twice: a track taken after its effects or
        its strip goes to a ``"new_track"``, and the ``"master"`` to one or to
        a file.

        ``tail`` renders that many seconds past the end, for what rings on.
        What a file is written in is asked of files alone, and refused where
        the render lands on the multitrack: ``format``, its sample format, any
        that `AudioEditor.save` writes (``"float"`` when none is given);
        ``sample_rate``, in whole hertz, the multitrack's when none is given;
        ``dither``, what ``"int16"`` and ``"int8"`` are rounded with, as
        `AudioEditor.convert_bit_depth` says it; and ``container``, the kind
        of the files written into a folder (``"wav"``, ``"w64"`` or
        ``"rf64"``), one file being of the kind its ``path`` ends in.

        ``tier`` says how a region whose pitch is not its speed is read: ``"real_time"``, as heard (the algorithm
        `clausters.document.Multitrack.real_time_stretch` chose), or
        ``"offline"``, the phase vocoder's offline variant, knowingly not
        what was heard. What lands on the multitrack is one entry of the
        history, the files the render made sources of the multitrack's
        folder. Answers the ``files`` written, the ``sources`` they are and
        what read what it stretched (``stretched``, ``None`` where nothing
        was): ``{"algorithm": "vocoder", "variant": "real_time"}`` or
        ``"offline"``, or ``{"algorithm": "wsola"}``.
        """
        if scope == "range":
            if span is None:
                raise ValueError("a range is rendered over a span")
            scoped = {"kind": "range", "from": float(span[0]), "to": float(span[1])}
        elif scope == "tracks":
            scoped = {"kind": "tracks", "tracks": _ids(tracks)}
        elif scope == "regions":
            scoped = {"kind": "regions", "regions": _ids(regions)}
        else:
            scoped = {"kind": "session"}
        args: dict = {"render": {"scope": scoped, "tap": tap, "destination": destination,
                                 "originals": originals, "tail": float(tail),
                                 "tier": tier}}
        if path is not None:
            args["path"] = self._sent(path)
        if format is not None:
            args["format"] = format
        if sample_rate is not None:
            args["sample_rate"] = sample_rate
        if dither is not None:
            args["dither"] = dither
        if container is not None:
            args["container"] = container
        return dict(self._do("render", **args) or {})

    def mixdown(self, path, *, tail: float = 0.0, format: "str | None" = None,
                sample_rate: "int | None" = None, dither: "str | None" = None) -> dict:
        """**The mix, to one file at** ``path``, from the start to the end of
        the last region and ``tail`` seconds past it: File > Export >
        Mixdown... (`render` of the master over the session)."""
        return self.render(tail=tail, path=path, format=format,
                           sample_rate=sample_rate, dither=dither)

    def stems(self, folder, *, tracks=None, format: "str | None" = None,
              sample_rate: "int | None" = None, dither: "str | None" = None,
              container: "str | None" = None) -> dict:
        """**Each track's part of the mix, a file each** in ``folder``,
        named after its track and aligned from the start: File > Export >
        Stems... over ``tracks``, every track when none are given."""
        if tracks is None:
            tracks = list(self.multitrack.tracks) if self.multitrack is not None else []
        return self.render(scope="tracks", tap="through_master",
                           destination="file_per_track", tracks=tracks, path=folder,
                           format=format, sample_rate=sample_rate,
                           dither=dither, container=container)

    def render_in_place(self, regions, *, tap: str = "clip") -> dict:
        """**``regions`` rendered where they are**, at ``tap``: a region per
        track over the span they cover, above them, and they muted (Edit >
        Render in place...)."""
        return self.render(scope="regions", tap=tap, destination="in_place",
                           originals="muted", regions=regions)

    def glue(self, regions) -> dict:
        """**``regions`` made one per track**, as their boxes sound, in
        their place (Edit > Glue)."""
        return self.render(scope="regions", tap="clip", destination="in_place",
                           originals="removed", regions=regions)

    def freeze(self, track, *, tail: float = 0.0) -> dict:
        """**``track`` played from a render of itself**, after its effects
        and before its fader, from the start and ``tail`` seconds past its
        end (the multitrack's where it has an effect or notes, which ring on
        past its last region): its regions and its effects are kept as they are, and are what
        `unfreeze` plays again. A group or a folder freezes every track it
        holds that plays something and is not frozen, its own effects and
        fader staying live. A track's menu's *Freeze*. One entry of the
        history."""
        return dict(self._do("freeze", track=int(track._id), tail=float(tail)) or {})

    def unfreeze(self, track) -> dict:
        """**``track`` played from its regions and its effects again**, or
        every frozen track a group or a folder holds; the render is
        forgotten. A track's menu's *Unfreeze*. One entry of the history."""
        return dict(self._do("unfreeze", track=int(track._id)) or {})

    def process(self, region, processes) -> dict:
        """**``processes`` applied to ``region`` offline**: the list of
        effects (`clausters.document.Effect`) rendered over the source it
        read before its first process, a second past each edge for what an
        edit reveals, and the region then reading the render. Its list is
        `clausters.document.Region.processes`; a list changed in the middle
        renders it again from that source, and an empty list puts the
        source back. In the window, the effects' panel's chain of the box's
        processes. One entry of the history."""
        from ...document import Effect
        from ...document._multitrack import _chain

        listed = [p if isinstance(p, Effect) else Effect(def_name=str(p)) for p in processes]
        return dict(self._do("process", region=int(region._id),
                             processes=_chain(listed)) or {})

    def clear_processes(self, region) -> dict:
        """**``region``'s processes forgotten**: it keeps reading their
        render, with nothing under it to render them again from. One entry
        of the history."""
        return dict(self._do("clear_processes", region=int(region._id)) or {})

    # ---- the timeline: tracks' axes and inputs, templates, snapshots,
    # sections, trims, curve regions and comping ----

    def _timeline_verb(self, verb: str, **args) -> bool:
        """**One of the window's timeline verbs**, with what it acts on
        named; what the hand holds where nothing is."""
        named = {k: v for k, v in args.items() if v is not None}
        return self._verb_with(verb, {"regions": None, **named})

    def track_timebase(self, base: str, tracks=None) -> bool:
        """**The axis ``tracks``' regions are fixed on** when the tempo map
        changes, each that states none of its own: ``"time"``, ``"beats"``
        or ``"stretched"`` (Track > Timebase); the tracks of the boxes held
        when none are named. One edit."""
        return self._timeline_verb(f"track_timebase_{base}",
                                   tracks=None if tracks is None else _ids(tracks))

    def record_inputs(self, track, inputs) -> bool:
        """**The device inputs** ``track`` **records**, counted from zero
        (Track > Record inputs..., which counts from one). One edit."""
        return self._timeline_verb("record_inputs", track=int(track._id),
                                   inputs=[int(i) for i in inputs])

    def midi_input(self, track, name: "str | None" = None) -> bool:
        """**The MIDI input** ``track`` **records and is heard from**, by its
        name (`clausters.gui.GuiHost.midi_inputs`), or every one when ``name``
        is not given (Track > MIDI input). One edit."""
        return self._timeline_verb("midi_input", track=int(track._id), input=name or "")

    def midi_output(self, track, name: "str | None" = None) -> bool:
        """**The MIDI output** ``track``**'s notes go out of**, by its name
        (`clausters.gui.GuiHost.midi_outputs`), in place of its instrument, or
        the instrument again when ``name`` is not given (Track > MIDI output).
        What comes in at the track's input goes out of it too while the track
        is monitored. One edit."""
        return self._timeline_verb("midi_output", track=int(track._id), output=name or "")

    def record_safe(self, track, safe: "bool | None" = None) -> bool:
        """**Keep** ``track`` **from being recorded on**, or not; the other
        state when ``safe`` is not given. One edit."""
        return self._timeline_verb("record_safe", track=int(track._id), on=safe)

    def monitor(self, track, way: "str | None" = None) -> bool:
        """**Whether** ``track``'s **input is heard**, through its level and
        pan: ``"off"``, ``"auto"`` (while the track is armed and does not play
        what it holds) or ``"on"``; the next of them when ``way`` is not given.
        One edit."""
        return self._timeline_verb("monitor", track=int(track._id), monitor=way)

    def automation_mode(self, mode: str, tracks=None) -> bool:
        """**What the curves of** ``tracks`` **do while the transport
        rolls**: ``"off"``, ``"read"``, ``"touch"``, ``"latch"``,
        ``"write"`` or ``"trim"`` (Track > Automation). In the modes that
        write, a hand on a control a curve moves writes into it as it plays.
        One edit."""
        return self._timeline_verb(f"automation_{mode}",
                                   tracks=None if tracks is None else _ids(tracks))

    def save_template(self, track, path, *, curves: bool = True) -> bool:
        """**``track`` saved as a template** at ``path``: its strip, effects,
        routing and, with ``curves``, its curves, with nothing placed. No
        edit (Track > Save as template...)."""
        return self._timeline_verb("save_template", track=int(track._id),
                                   path=self._sent(path), curves=bool(curves))

    def add_from_template(self, path, *, after=None, name: "str | None" = None) -> bool:
        """**A new track made from the template at** ``path``, after the
        track ``after`` (at the end when none), named ``name``; the buses it
        names found by name or added. One edit."""
        return self._timeline_verb("add_from_template", path=self._sent(path), name=name,
                                   tracks=None if after is None else [int(after._id)])

    def take_snapshot(self, name: "str | None" = None) -> bool:
        """**A mix snapshot of the strips as they are**, named ``name``
        (Track > Snapshots). One edit; read in `Multitrack.snapshots`."""
        return self._timeline_verb("take_snapshot", name=name)

    def recall_snapshot(self, snapshot=None, attributes=None) -> bool:
        """**``snapshot`` recalled** (the last when none): the strips set back
        as it holds them, only ``attributes`` when named (``"level"``,
        ``"pan"``, ``"width"``, ``"mute"``, ``"solo"``, ``"sends"``,
        ``"effects"``). One edit."""
        return self._timeline_verb(
            "recall_snapshot", snapshot=None if snapshot is None else _id_of(snapshot),
            attributes=None if attributes is None else list(attributes))

    def remove_snapshot(self, snapshot) -> bool:
        """**``snapshot`` removed** from the multitrack's. One edit."""
        return self._timeline_verb("remove_snapshot", snapshot=_id_of(snapshot))

    def add_section(self, start: "float | None" = None, end: "float | None" = None,
                    name: "str | None" = None) -> bool:
        """**A section** from ``start`` to ``end`` seconds, or over the
        selection, named ``name`` (Track > Sections). One edit; read in
        `Multitrack.sections`."""
        return self._timeline_verb("add_section", start=start, end=end, name=name)

    def copy_section(self, section, to: "float | None" = None) -> bool:
        """**``section`` copied to** ``to`` (the position cursor when none)
        **with everything it covers**: time opened there on every lane, the
        regions, curves and markers of its span written in. One edit."""
        return self._timeline_verb("copy_section", section=_id_of(section), to=to)

    def delete_section(self, section) -> bool:
        """**``section`` deleted with everything it covers**, the gap closed
        on every lane. One edit."""
        return self._timeline_verb("delete_section", section=_id_of(section))

    def set_chain(self, sections) -> bool:
        """**The chain**: the sections, in the order they play, a section as
        many times as it is listed. One edit."""
        return self._timeline_verb("set_chain", chain=[_id_of(s) for s in sections])

    def play_chain(self) -> bool:
        """Switch whether the transport plays the chain: a play over no
        selection then goes through the sections it lists, in its order and
        over the timeline as it is, and starts over at the end with the loop
        on -- the window's ``play_chain`` (`verb`). It is no edit
        (`flatten_chain` is), and a render is of the timeline. With no
        chain to play it is refused, a `ValueError` that says so."""
        return self.verb("play_chain")

    def flatten_chain(self) -> bool:
        """**The chain made the timeline**: each section it lists, with what
        it covers, one after another from the start. One edit."""
        return self._timeline_verb("flatten_chain")

    def enable_curve(self, curve, enabled: bool | None = None) -> bool:
        """**``curve`` turned on or off** (an
        `clausters.document.Automation` of a track, a box or the master):
        off, it stays where it is, drawn and edited, and drives nothing, so
        what it targets plays its own value. With no ``enabled``, the other
        state. One edit."""
        args = {"curve": int(curve.id)}
        if enabled is not None:
            args["enabled"] = bool(enabled)
        return self._timeline_verb("curve_enable", **args)

    def arm_curve(self, curve, on: "bool | None" = None) -> bool:
        """**Arm** ``curve`` (a track's `clausters.document.Automation`), or
        let it go; the other state when ``on`` is not given. While the
        multitrack plays, a hand on what an armed curve moves writes into it.
        The window's state, apart from `arm`, which is what a recording writes
        on. Arming turns the curve on, and gives one with no points the line
        it rests at."""
        return self._timeline_verb("curve_arm", curve=int(curve.id), on=on)

    @property
    def curves_armed(self) -> list:
        """**The curves a hand on their control writes into**, as the
        `clausters.document.Automation` of each: those armed, and every one of
        a track whose automation mode writes."""
        ids = set(self._call("recording").get("curves_armed", []))
        if self.multitrack is None:
            return []
        return [c for t in self.multitrack.tracks for c in t.automation if int(c.id) in ids]

    def remove_curve(self, curve) -> bool:
        """**``curve`` removed**, with its points and its regions: what it
        targeted plays its own value again. One edit."""
        return self._timeline_verb("curve_remove", curve=int(curve.id))

    def add_trim(self, curve) -> bool:
        """**A trim curve over** ``curve`` (a track's
        `clausters.document.Automation`): a second curve on its port, added
        to it. One edit."""
        return self._timeline_verb("add_trim", curve=int(curve.id))

    def coalesce_trims(self, curve) -> bool:
        """**The trim** ``curve`` **folded into the curve it trims**, and
        taken away. One edit."""
        return self._timeline_verb("coalesce_trims", curve=int(curve.id))

    def make_curve_region(self, curve, start: float, end: float) -> bool:
        """**A curve region over** ``start`` **to** ``end`` of ``curve``:
        the span made an object; nothing heard changes. One edit."""
        return self._timeline_verb("make_curve_region", curve=int(curve.id),
                                   start=float(start), end=float(end))

    def copy_curve_regions(self, regions, to: float, *, into=None) -> bool:
        """**Curve regions copied to** ``to``, on their curve or on ``into``:
        their points written there, each copy independent. One edit."""
        return self._timeline_verb("copy_curve_regions", regions=[_id_of(r) for r in regions],
                                   to=float(to), into=None if into is None else int(into.id))

    def link_curve_regions(self, regions) -> bool:
        """**Curve regions linked**: the hand's edit of the points in one
        reaches the others. One edit."""
        return self._timeline_verb("link_curve_regions", regions=[_id_of(r) for r in regions])

    def unlink_curve_regions(self, regions) -> bool:
        """**Curve regions made independent.** One edit."""
        return self._timeline_verb("unlink_curve_regions", regions=[_id_of(r) for r in regions])

    def dissolve_curve_regions(self, regions) -> bool:
        """**Curve regions dissolved**: the regions go, their points stay
        the curve's. One edit."""
        return self._timeline_verb("dissolve_curve_regions",
                                   regions=[_id_of(r) for r in regions])

    def promote(self, lane, start: float, end: float) -> bool:
        """**``start`` to ``end`` of take lane** ``lane`` **promoted into its
        track's comp**, the lane that plays: what the comp holds there taken
        out, the lane's regions there written in. One edit."""
        return self._timeline_verb("promote", lane=int(lane._id), start=float(start),
                                   end=float(end))

    def play_lane(self, lane) -> bool:
        """**Take lane** ``lane`` **made the one its track plays** (from the
        menu, the next lane of the track held). One edit."""
        return self._timeline_verb("play_lane", lane=int(lane._id))

    def next_alternate(self, region=None) -> bool:
        """**A box of the comp read from its next alternate**: the span of
        ``region`` (the box held when none) promoted from the next take lane
        that holds a region over the same span, so repeated calls cycle
        through the takes of that span (Track > Take lanes > Next
        alternate). One edit."""
        return self._timeline_verb(
            "next_alternate", regions=None if region is None else [int(region._id)])

    def move_seam(self, track, at: float, to: float) -> bool:
        """**The comp's seam at** ``at`` **moved to** ``to``: the region that
        ends there and the one that begins there, each reading on from its
        source. One edit."""
        return self._timeline_verb("move_seam", track=int(track._id), at=float(at),
                                   to=float(to))

    def explode_lanes(self, track) -> bool:
        """**``track``'s other take lanes made tracks of their own**, under
        it. One edit."""
        return self._timeline_verb("explode_lanes", track=int(track._id))

    def collapse_tracks(self, tracks) -> bool:
        """**``tracks`` collapsed into the first's take lanes**, the others
        gone. One edit."""
        return self._timeline_verb("collapse_tracks", tracks=_ids(tracks))

    def crop_to_comp(self, track) -> bool:
        """**``track``'s take lanes but the one it plays, gone.** One
        edit."""
        return self._timeline_verb("crop_to_comp", track=int(track._id))

    def show_lanes(self, track=None, shown: "bool | None" = None) -> bool:
        """**Show** ``track``'s **take lanes as rows under it, or hide them**;
        the other state when ``shown`` is not given. With no ``track``, the
        tracks of the boxes held, else every track that holds a lane it does
        not play, as Track > Take lanes > Show/Hide take lanes does. A
        link that shares its lanes shown brings its members. The window's
        state, so no edit; a track of one lane is refused."""
        return self._timeline_verb("show_lanes",
                                   track=None if track is None else int(track._id),
                                   shown=shown)

    @property
    def lanes_shown(self) -> list:
        """**The tracks whose take lanes this window shows** as rows, as the
        `clausters.document.Track` of each, in the multitrack's order."""
        ids = set(self._call("lanes").get("lanes_shown", []))
        if self.multitrack is None:
            return []
        return [t for t in self.multitrack.tracks if int(t._id) in ids]



def is_multitrack(structure) -> bool:
    """Whether ``structure`` is a `clausters.document.Multitrack`."""
    from ...document import Multitrack

    return isinstance(structure, Multitrack)


def _id_of(item) -> int:
    """An object's id, or a number taken as one."""
    return int(getattr(item, "id", item))


def _ids(items) -> list:
    """Tracks or regions as the ids a render names them by."""
    return [int(item) if isinstance(item, int) else int(item._id) for item in items or []]


def _chain_owner(owner):
    """A chain's owner as the window names it: ``"master"``,
    ``{"track": id}`` or ``{"region": id}``."""
    if owner == "master":
        return "master"
    from clausters.document import Region, Track
    if isinstance(owner, Track):
        return {"track": int(owner._id)}
    if isinstance(owner, Region):
        return {"region": int(owner._id)}
    raise TypeError("a chain's owner is \"master\", a Track or a Region")
