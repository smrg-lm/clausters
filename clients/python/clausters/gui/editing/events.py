"""Editing an event sequence on a roll: the notes editor.

What it opens is a `clausters.seq.EventSequence` -- events as concrete data,
each with an id. `clausters.gui.edit` opens a `clausters.seq.Timeline` by
rendering it first (`Timeline.render_events`): the roll edits the events the
timeline produced, never the timeline.

**The roll is an application of the GUI host's**, as the audio editor and the
multitrack are: the window, what each gesture does to the sequence, the entry it
leaves, and the playback all run in the host's process, and this is its handler
(`clausters.gui.editing.HostedEditor`). The script's sequence is the window's
while one is open, and when the last window over it goes it holds what that
window left it as.

**It sounds in the application**: the sequence is the data of an event lane on
a transport of the window's own, so playing it moves no multitrack and no other
window, and a pause, a stop and a locate are the transport's. An edit sends the
lane its new data, so a note moved ahead of the line is heard where it lands,
and what is sounding keeps its release. The space bar over the window plays and
pauses. A note names the def it plays with, ``default`` with none named: the
application's engine has the defs kept in the project and in the user's
folder, so one a script sent to its own server on this machine plays, as it is
when the play starts. One nobody kept (a server that keeps none, one on another
machine) is sent to the engine itself, over ``Session.live(engine=host)``; a
name that is nowhere is said on the window's status line.
"""

from typing import Any

from ...seq.sequence import EventSequence, _writing
from ...seq.timeline import Timeline
from .counting import Counting
from .hosted import HostedEditor, HostedTransport, _Block, _Held, _RemoteHistory
from .marking import Marking


class _RemoteSequence:
    """**The sequence while a window has it**: each verb of the sequence's
    handle (`clausters._native.SequenceHandle`) asked of the application."""

    def __init__(self, held: _Held, local):
        self._held = held
        #: The handle it had, read again when the last window goes.
        self.local = local

    def call(self, verb: str, **args):
        """One verb: its answer. Raises for a refusal."""
        return self._held.live()._handle({"verb": verb, **args})


def _held_of(sequence) -> _Held:
    """Who has ``sequence``: made once, per sequence."""
    held = sequence.__dict__.get("_windows")
    if held is None:
        held = sequence.__dict__["_windows"] = _Held()
    return held


class SequenceHandler(HostedEditor):
    """**A window that shows a sequence**, a roll or a page over one: the
    sequence the window's from when the first opens, and the changes a script
    makes through its objects entries of the history the window walks."""

    #: The sequence the window shows, or ``None``.
    _shown: Any = None

    def _held(self) -> _Held:
        return _held_of(self._shown)

    def _take(self) -> None:
        self._shown._seq = _RemoteSequence(self._held(), self._shown._seq)

    def _let_go(self, left: "dict | None") -> None:
        """The last window over the sequence went: it holds what that window
        left it as."""
        from ... import _native

        handle = self._shown._seq
        if not isinstance(handle, _RemoteSequence):
            return
        written = (left or {}).get("sequence")
        self._shown._seq = handle.local if written is None else _native.SequenceHandle(written)

    def _handle(self, call: dict, *, label: "str | None" = None):
        """One verb of the sequence's handle, asked of the window's."""
        args = {"call": call}
        if label is not None:
            args["label"] = label
        return self._do("handle", **args)

    def _script_edit(self, sequence, intent: dict, label: str) -> dict:
        """A change the script's sequence makes: an edit of the window's,
        under ``label``, or a leg of the ``with sequence.history(...)`` block
        open over it."""
        if self._legs is None:
            return self._handle({"verb": "apply", "intent": intent, "inverse": False},
                                label=label)
        answer = self._do("handle", record=False,
                          call={"verb": "apply", "intent": intent, "inverse": True})
        if answer.get("applied"):
            self._legs.append({"forward": answer["forward"],
                               "backward": answer["current"]})
        return answer

    def _block(self, label: str) -> _Block:
        return _Block(self, label)

    def _read_back(self, held: dict):
        written = held.get("sequence")
        return EventSequence.from_data(written) if written is not None else None

    @property
    def _history(self) -> _RemoteHistory:
        return _RemoteHistory(self)


class NotesEditor(Marking, SequenceHandler, Counting):
    """**An event sequence on a roll, in the GUI host's application, and this
    script its handler.**

    **What is marked** (`selected`, `select`, `unselect`) is the events on
    the roll -- by a click, Shift+click or a marquee -- as the
    `clausters.seq.SeqEvent` objects they are, in beat order. The window's,
    not the sequence's: it enters no history and each window has its own, and
    it is empty with no window open. (The time range a sweep leaves is the
    transport's `HostedTransport.span`.)

    Args:
        sequence: the `clausters.seq.EventSequence` to edit. It is the edited
            one: read it after any gesture.
        editable: ``False`` for a roll a hand may look at and not edit -- the
            notes of a rendering.
        y_axis: what the roll's vertical axis is: ``"midi"``, MIDI notes on
            the keys, snapped to semitones; or ``"hz"``, frequency on a log
            scale, ruled in hertz, where a note moves continuously and writes
            its ``freq``.
        title: the window's title.
        width, height: the window's size; left out, the application's.
        chrome: ``False`` opens the roll with no menu bar and no toolbar, the
            keys kept.
        midi_in: ``True`` for a roll that **paints what is played**: the host
            writes each note that comes in at its MIDI inputs (every device
            connected, and its own input ports for other programs) into the
            roll -- at the play cursor while the transport rolls, held as long as the
            key, or on the step cursor while it is stopped. Each one is an
            edit of the sequence, like a note a hand drew: recorded, and
            undone with the rest.
    """

    _app = "notes"

    def __init__(self, sequence, *, editable: bool = True, y_axis: str = "midi",
                 title: str = "Notes", width: "int | None" = None,
                 height: "int | None" = None, chrome: bool = True,
                 midi_in: bool = False):
        super().__init__(title=title, width=width, height=height, chrome=chrome)
        #: The sequence the roll edits, the one the editor was opened over.
        self.structure = sequence
        self._shown = sequence
        self.editable = bool(editable)
        #: Whether the roll paints incoming MIDI into the sequence.
        self.midi_in = bool(midi_in)
        #: The roll's vertical axis, ``"midi"`` or ``"hz"``.
        self.y_axis = str(y_axis)
        #: The timeline a play to a destination of its own (a MIDI port) runs.
        self._elsewhere = None
        #: Where a pass ends (`end`).
        self._end = None

    def _options(self, beside) -> dict:
        options = {"domain": self.y_axis, "editable": self.editable,
                   "midi_in": self.midi_in}
        if beside is None:
            options["sequence"] = self.structure.data()
        return options

    def _settle(self, left: "dict | None", last: bool) -> None:
        if last:
            self._let_go(left)

    @property
    def sequence(self) -> EventSequence:
        """The sequence the roll edits -- the one the editor was opened over."""
        return self.structure

    def tempo_map(self):
        """The sequence's own tempo map, which the roll's axis is drawn
        through."""
        return self.structure.tempo_map

    # ---- its document ----

    def new_file(self) -> None:
        """**A new, empty sequence in the window**, as its File > New puts
        one there. The document is another one, not an edit: the window lets
        go of the sequence it was opened over, which holds what the window
        left it as, as a close leaves it, and the window goes on as the
        host's own. A roll over another window's sequence has no file of its
        own, and this raises."""
        self._do("new_file")

    def open_file(self, path) -> None:
        """**The sequence in the file at ``path`` in the window** (a Standard
        MIDI File, a Clip File, a sequence's own, MEI), as its File > Open opens one, letting
        go of the sequence it was opened over as `new_file` does. A file
        that does not read raises and leaves everything as it was."""
        self._do("open_file", path=self._sent(path))

    def close_file(self) -> None:
        """**No sequence in the window**, as its File > Close File leaves it,
        letting go of the one it was opened over as `new_file` does."""
        self._do("close_file")

    def save(self, path: "str | None" = None) -> str:
        """**Write the window's sequence to its file** -- ``path``, which is
        then the window's, or the one it was opened from or last saved to --
        and answer the path. The File menu's Save, as a method: the
        application writes it, so the window's unsaved mark goes and its Save
        goes on naming this file. With no ``path``, a window with no file
        raises, and so does a file another program changed since it was read:
        naming the path, this one included, writes it.
        (`clausters.seq.EventSequence.save` writes the script's sequence, not
        the window's.)"""
        args = {} if path is None else {"path": self._sent(path)}
        return (self._do("save", **args) or {}).get("destination")

    # ---- playing it ----

    @property
    def transport(self) -> HostedTransport:
        """**The transport the window plays on** (`HostedTransport`), as the
        object a script plays, its verbs about this window's pass and in the
        sequence's beats -- the span is the band a Shift+drag sweeps on the
        roll's ruler, the loop switch is `L`, and each side reads what the other set.
        Each window over the sequence has its own, given back with it."""
        return HostedTransport(self)

    @property
    def end(self):
        """**Where a pass ends**, as on a multitrack's transport: ``None`` by
        default -- the transport rolls on past the last note until it is
        stopped -- or ``"contents"``, where the last note ends (its onset and
        its length), or a beat, an **end marker**; either of the last two goes
        back to the position cursor. A note's release rings out past the end,
        since a stop releases the notes rather than freezing them."""
        return self._end

    @end.setter
    def end(self, end) -> None:
        self._end = end
        self._do("end", end=end)

    def play(self, beat: "float | None" = None, destination=None, *,
             range=None, looping: bool = False) -> "NotesEditor":
        """**Play the sequence** from ``beat`` -- or from the position cursor,
        or the start -- on its window's transport. Returns ``self``.

        It is the audio editor's pass: ``range`` -- ``(start, end)`` in beats,
        a time range a sweep left -- plays from its start to its end, going
        back to ``beat``; ``looping`` loops the range, or with none every note;
        with neither the pass ends where `end` says.

        ``destination`` is a MIDI port of this client's (a
        `clausters.base.MidiServer`), apart from the application's
        (`set_midi_output`): the sequence is played on this client's clock to
        that destination instead of on the window's transport, as the MIDI messages a file
        of it holds (`clausters.seq.EventSequence.midi_messages`) -- its
        automation and its notes' included -- and an edit is heard from the
        next play."""
        if destination is not None:
            from ...seq.event import MidiItem

            played = Timeline([(at, MidiItem(message))
                               for at, message in self.structure.midi_messages()])
            if self.structure.tempo_map is not None:
                played.map = self.structure.tempo_map
            played.play(at=float(beat if beat is not None else 0.0), destination=destination)
            self._elsewhere = played
            return self
        args = {"looping": bool(looping)}
        if beat is not None:
            args["beat"] = float(beat)
        if range is not None:
            args["range"] = [float(range[0]), float(range[1])]
        self._do("play", **args)
        return self

    def pause(self) -> "NotesEditor":
        """Pause where it stands: a `resume` carries the notes on."""
        if self._elsewhere is not None:
            self._elsewhere.pause()
            return self
        self._do("pause")
        return self

    def resume(self) -> "NotesEditor":
        """Roll again from where it paused."""
        if self._elsewhere is not None:
            self._elsewhere.play()
            return self
        self._do("resume")
        return self

    def stop(self) -> "NotesEditor":
        """Stop, free what sounds, and go back to where it started."""
        if self._elsewhere is not None:
            self._elsewhere.stop()
            self._elsewhere = None
            return self
        self._do("stop")
        return self

    @property
    def playing(self) -> bool:
        """Whether the sequence is sounding, as the engine answers -- a pass
        that ended on its mark stopped without anybody here saying so."""
        if self.closed:
            return False
        return bool(self._do("playing"))

    def locate(self, at: float) -> None:
        """The position cursor to beat ``at``: a stopped transport is cued
        there, so the play cursor goes with it and the next play starts from
        the mark; a rolling pass moves with it."""
        self._do("locate", at=float(at))

    def split(self) -> bool:
        """Split what is held at the cursor -- the window's ``split`` (`verb`)."""
        return self.verb("split")

    def join(self) -> bool:
        """Join what is selected -- the window's ``join`` (`verb`): notes of
        one pitch that touch become one note, as a split's two halves do, and
        any other selection of a line is joined, each note going on into the
        next without a new attack (`clausters.seq.EventSequence.join`)."""
        return self.verb("join")

    def stop_at_end(self) -> bool:
        """Switch whether a pass stops where the notes end, or rolls on
        past them: the window's ``stop_at_end`` (`verb`, Shift+L)."""
        return self.verb("stop_at_end")

    def metronome(self) -> bool:
        """Turn the metronome on or off: a click on every beat of the meter
        while the transport rolls, a higher one where a bar starts -- the
        window's ``metronome`` (`verb`, K). It goes straight to the device, so
        no meter shows it and no render has it."""
        return self.verb("metronome")

    def record(self) -> bool:
        """**Record what is played at the MIDI input into the sequence**, or
        end the recording under way: the window's ``record`` (`verb`, Ctrl+R).
        It begins where the pass does, or where a rolling one is, and arms the
        roll (`arm`), so what is played is heard through what the sequence's
        notes play. Any move of the transport ends it.

        Each note lands at the beat it was heard over, beside what was there,
        and over a loop each pass adds to the ones before. Landing is one
        edit. A sequence written as notation is refused."""
        return self.verb("record")

    @property
    def recording(self) -> bool:
        """**Whether a recording is being written**."""
        return bool(self._call("recording").get("recording"))

    def arm(self, on: "bool | None" = None) -> None:
        """**Arm the roll for recording**, or let it go; the other state when
        ``on`` is not given: the window's ``arm`` (`verb`, Alt+A). Armed, what
        comes in at the MIDI input is heard. The window's state, so no edit.

        Raises:
            ValueError: The sequence is written as notation."""
        on = not self.armed if on is None else bool(on)
        answer = self._do("set", call={"verb": "sync", "armed": on}) or {}
        if answer.get("refused"):
            raise ValueError(answer["refused"])

    @property
    def armed(self) -> bool:
        """**Whether the roll is armed** (`arm`)."""
        return bool(self._call("recording").get("armed"))

    def set_midi_input(self, name: "str | None" = None) -> None:
        """**The MIDI input the roll records, hears and paints from**, by its
        name (`clausters.gui.GuiHost.midi_inputs`), or every one when ``name``
        is not given (Transport > MIDI input). The window's state, so no
        edit."""
        self._do("set", call={"verb": "sync", "midi_input": name or ""})

    @property
    def midi_input(self) -> "str | None":
        """**The MIDI input the roll takes** (`set_midi_input`), ``None`` for
        every one."""
        return self._call("recording").get("midi_input")

    def set_midi_output(self, name: "str | None" = None) -> None:
        """**The MIDI output the roll's notes go out of**, by its name
        (`clausters.gui.GuiHost.midi_outputs`), in place of their instruments,
        or the instruments again when ``name`` is not given (Transport > MIDI
        output). What the armed roll hears goes out of it too. The window's
        state, so no edit."""
        self._do("set", call={"verb": "sync", "midi_output": name or ""})

    @property
    def midi_output(self) -> "str | None":
        """**The MIDI output the roll plays out of** (`set_midi_output`),
        ``None`` for the notes' instruments."""
        return self._call("recording").get("midi_output")

    def unjoin(self) -> bool:
        """Take the joins among what is selected away -- the window's
        ``unjoin`` (`verb`, Shift+J), `clausters.seq.EventSequence.unjoin`
        over the roll's selection."""
        return self.verb("unjoin")

    def step_up(self) -> bool:
        """Move what is selected up -- every note the roll takes when nothing
        is: a semitone in events mode, a step of the key in notation mode, the
        letter after with the sign the key writes on it. The window's
        ``step_up`` (`verb`, Up); one entry of the history."""
        return self.verb("step_up")

    def step_down(self) -> bool:
        """Move what is selected down, as `step_up` moves it up -- the
        window's ``step_down`` (`verb`, Down)."""
        return self.verb("step_down")

    def octave_up(self) -> bool:
        """Move what is selected up an octave, every note the roll takes when
        nothing is, its letters kept -- the window's ``octave_up`` (`verb`,
        Ctrl+Up)."""
        return self.verb("octave_up")

    def octave_down(self) -> bool:
        """Move what is selected down an octave -- the window's
        ``octave_down`` (`verb`, Ctrl+Down)."""
        return self.verb("octave_down")

    def select_pitch(self) -> bool:
        """Select every note the roll takes that shares its pitch with a
        selected one -- the window's ``select_pitch`` (`verb`); it edits nothing."""
        return self.verb("select_pitch")

    def select_channel(self) -> bool:
        """Select every note the roll takes that shares its channel with a
        selected one -- the window's ``select_channel`` (`verb`); it edits nothing."""
        return self.verb("select_channel")

    def select_voice(self) -> bool:
        """Select every note the roll takes that shares its staff and voice with a
        selected one -- the window's ``select_voice`` (`verb`); it edits nothing."""
        return self.verb("select_voice")

    def select_staff(self) -> bool:
        """Select every note the roll takes that shares its staff with a
        selected one -- the window's ``select_staff`` (`verb`); it edits nothing."""
        return self.verb("select_staff")

    def quantize(self) -> bool:
        """Quantize what is selected to the grid -- the window's ``quantize`` (`verb`)."""
        return self.verb("quantize")

    @property
    def grid(self) -> float:
        """**The grid a note lands on, in beats** -- ``0.25`` for a
        sixteenth, its default, and ``0`` for none. A grid is a length in
        beats, read through the tempo map, so its lines move with the tempo:
        what a drag snaps to and `quantize` writes into the sequence. The
        window's own, like its zoom: setting it is no edit. Set it to choose
        another: ``editor.grid = 0.5``."""
        return float(self._call("grid").get("grid", 0.0))

    @grid.setter
    def grid(self, beats: float) -> None:
        self._set(grid=float(beats))

    @property
    def snap_to_grid(self) -> bool:
        """**Whether a hand snaps to the grid** -- the snap-to-grid switch,
        on until it is turned off. Off, a drag, a paste and a split land where
        the hand puts them; `quantize` still moves onto the grid. The window's
        own, like its grid: G in the window and the View menu flip it, and
        setting it is no edit: ``editor.snap_to_grid = False``."""
        return bool(self._call("grid").get("snap", True))

    @snap_to_grid.setter
    def snap_to_grid(self, on: bool) -> None:
        self._set(snap=bool(on))

    @property
    def monophonic(self) -> bool:
        """**Whether the roll edits one note at a time in a line** -- off
        until it is turned on. On, a gesture never leaves two notes of one
        line (a staff and voice, else a channel) overlapping: a note lengthened
        or moved over the next shortens it from its start, removes it where it
        covers it whole, and shortens the one before it to its onset, all in
        the gesture's one edit. A length that reaches the next note does not
        join them. The window's own, like its grid: M in the window and the
        Edit menu flip it, and setting it is no edit:
        ``editor.monophonic = True``."""
        return bool(self._call("editing").get("monophonic", False))

    @monophonic.setter
    def monophonic(self, on: bool) -> None:
        self._set(monophonic=bool(on))

    @property
    def keep_to_box(self) -> "bool | None":
        """**Whether the roll keeps to the box it was opened from**, on until
        it is turned off, and ``None`` for a roll opened from no box of a
        multitrack. On, the roll edits the notes that begin in what the box
        plays of its sequence -- one pass of a recording under a loop, one half
        of a box split -- marks where that part starts and ends, and draws the
        rest faint: no gesture takes them, and a verb with nothing selected
        leaves them. Off, it edits the whole sequence. The window's own, like
        its grid: the Edit menu flips it, and setting it is no edit:
        ``roll.keep_to_box = False``. Raises for a roll of no box."""
        return self._call("editing").get("keep_to_box")

    @keep_to_box.setter
    def keep_to_box(self, on: bool) -> None:
        self._set(keep_to_box=bool(on))

    @property
    def ruler(self) -> str:
        """**What the window's time ruler counts in**: ``"beats"`` (bars and
        beats, through the tempo map), ``"time"`` (minutes and seconds),
        ``"samples"``, or a timecode at a standard frame rate,
        ``"timecode_"`` and its rate (``"timecode_25"``,
        ``"timecode_29_97_drop"``; `clausters.timecode` writes one) -- the
        View menu's Ruler, the window's own and no edit. The roll's ruler is over it, bars and beats until
        another is chosen."""
        return self._ruler()

    @ruler.setter
    def ruler(self, unit: str) -> None:
        self._set_ruler(unit)

    @property
    def tool(self) -> str:
        """**What a plain press on the roll's grid does**, the ``"select"``
        pointer until another is chosen: with it a click selects a note, a
        drag moves it or, by an edge, resizes it, a drag over empty grid
        sweeps a selection and a double click there makes a note. ``"draw"``
        makes a note where it is pressed, the drag its length; ``"erase"``
        takes away every note pressed or crossed; ``"split"`` cuts the note
        clicked where it is clicked; ``"stretch"`` scales the selection in
        time from its first onset. Every tool keeps the modifiers: Ctrl adds
        or erases, Alt and Shift with a click add a note to the selection or
        take it out, Shift and a vertical drag is the velocity. The keys 1 to
        5, the toolbar and the Edit menu's Tool choose it; setting it is no
        edit, and a name no tool has raises `ValueError`."""
        return str(self._call("editing").get("tool", "select"))

    @tool.setter
    def tool(self, tool: str) -> None:
        answer = self._do("set", call={"verb": "sync", "tool": str(tool)}) or {}
        if isinstance(answer, dict) and answer.get("refused"):
            raise ValueError(answer["refused"])

    @property
    def display(self) -> dict:
        """**How the roll draws what the sequence holds beyond its boxes**,
        the window's own and no edit: ``slurs`` (``"none"``, ``"arc"``,
        ``"dashed"`` -- an arc dashed where the slur attacks its notes --
        ``"bracket"`` or ``"band"``), ``marks`` (a note's articulations:
        ``"none"``, ``"stacked"`` at its start or in a ``"row"`` along it) and
        ``marks_place`` (``"above"`` the box or ``"inside"`` it) -- the two a
        page's, drawn in notation mode alone -- ``pitch_line`` (the line
        between the boxes), ``note_curves`` (the notes' own curves),
        ``velocities`` (their lane drawn as a ``"curve"``, as every other lane
        is, or as ``"bars"``, one a note), ``lane_height`` (the lane's, in
        pixels, which the divider over it sets; ``0`` for its share of the
        roll) and ``hidden_lanes`` (the lanes not offered as tabs, by name)."""
        return dict(self._call("editing").get("display") or {})

    def set_display(self, **settings) -> None:
        """Change the display settings named (`display`), the others kept;
        ``lanes={"velocity": False}`` takes a lane off the tabs and ``True``
        puts it back. `ValueError` for a value none of them takes, which
        changes nothing."""
        answer = self._do("set", call={"verb": "sync", "display": settings}) or {}
        if isinstance(answer, dict) and answer.get("refused"):
            raise ValueError(answer["refused"])

    # ---- the roll's mode ----

    @property
    def mode(self) -> str:
        """**The roll's mode**: ``"events"``, the notes as they are played --
        on and off, velocities, channels, curves, joins -- or ``"notation"``,
        the page the sequence reads as: each note on a staff and a voice, as
        long as it is written with what it sounds inside it, a velocity shown
        and edited as a dynamic. It is the window's, and nothing of the
        sequence: a sequence written as a page opens in notation mode and any
        other in the events mode, and `notation_mode` goes from one to the
        other. One written for MIDI has the events mode alone (`to_events`
        makes a sequence of it)."""
        return str(self._call("editing").get("mode", "events"))

    def notation_mode(self, on: bool = True, *, meter: "str | None" = None,
                      key: "str | None" = None, division: "int | None" = None,
                      tuplets: "list[int] | None" = None,
                      writing: "str | dict | None" = None) -> bool:
        """**Turn the notation mode on or off**, as the Notation menu's
        *Notation mode* does. It changes no note: an edit there writes back to
        the sequence what it changed on the page and nothing else.

        What a page needs and a sequence may not say is said here, and kept in
        the sequence as one edit; what is left out is read from the notes, and
        no dialog asks for it, as the menu's does.

        Args:
            on: ``False`` for the events mode.
            meter: ``"3/4"``.
            key: the tonic of the major key whose signature it is: ``"Bb"``
                for two flats.
            division: the shortest value, ``16`` for a sixteenth.
            tuplets: the parts a beat may be divided in, ``[3]`` for triplets.
            writing: how each part writes its polyphony: ``"voices"`` or
                ``"ties"``, or the part's ``writing`` dict.

        Returns:
            Whether the roll is now in the mode asked for: a sequence written
            for MIDI has no notation mode, and where what is said does not
            read, as a meter that is none, the roll stays as it was."""
        self._verb_with("notation_mode", {
            "on": bool(on), "meter": meter, "key": key, "division": division,
            "tuplets": tuplets,
            "writing": None if writing is None else _writing(writing)})
        return self.mode == ("notation" if on else "events")

    def to_midi(self, spec: str = "1.0", *, upper: bool = False, members: int = 15):
        """**A copy of the sequence as its performance, written for ``spec``**
        (`clausters.seq.EventSequence.as_midi`): ``"1.0"``, ``"mpe"`` or
        ``"2.0"``. The sequence the roll edits is not changed. The window's
        *Convert to MIDI 1.0*, *to MPE* and *to MIDI 2.0* are the same
        conversions, and open the copy themselves."""
        return self.structure.as_midi(spec, upper=upper, members=members)

    def to_events(self):
        """**A copy of the sequence as its performance for the server**
        (`clausters.seq.EventSequence.as_events`). The sequence the roll edits
        is not changed. The window's *Convert to sequence* is the same
        conversion, and opens the copy itself."""
        return self.structure.as_events()

    @property
    def scope(self):
        """**What the roll shows in notation mode**: ``"system"``, every
        staff; ``("part", n)``, the staves of part ``n``; or ``("staff",
        n)``. The window's, like its zoom: setting it is no edit. The View's
        Notation menu has it as Show system, Show part or Show staff."""
        said = self._call("editing").get("scope") or {"show": "system"}
        if said.get("show", "system") == "system":
            return "system"
        return (said["show"], int(said.get("index", 0)))

    @scope.setter
    def scope(self, scope) -> None:
        if scope == "system":
            said = {"show": "system"}
        else:
            kind, index = scope
            if kind not in ("part", "staff"):
                raise ValueError(f"a roll shows the 'system', a 'part' or a 'staff', not {kind!r}")
            said = {"show": kind, "index": int(index)}
        self._set(scope=said)

    @property
    def voice(self) -> tuple:
        """**The voice the roll edits in notation mode**, ``(staff,
        voice)`` counted from 0: what a note drawn is written in, and the one
        voice a press takes -- the others are drawn faint. Ctrl+Alt+1 to 4
        choose the voice, and the Notation menu the staff. No edit."""
        staff, voice = self._call("editing").get("voice", [0, 0])
        return (int(staff), int(voice))

    @voice.setter
    def voice(self, voice) -> None:
        self._set(voice=[int(voice[0]), int(voice[1])])

    @property
    def channel(self) -> "int | None":
        """**The channel the roll edits in events mode**, counted from 0 as a
        note's ``channel`` is, or ``None`` for every channel (the default):
        what a note drawn or pasted and a channel's curve added land on, and
        the one channel a press, a selection and the velocity lane take --
        the others are drawn faint. The Edit menu's Channel chooses it. No
        edit. Setting one raises `ValueError`, changing nothing, where none
        is chosen: in notation mode (a page is edited a voice at a time) and
        under MPE (a channel is one note's)."""
        said = self._call("editing").get("channel")
        return None if said is None else int(said)

    @channel.setter
    def channel(self, channel: "int | None") -> None:
        said = None if channel is None else int(channel)
        answer = self._do("set", call={"verb": "sync", "channel": said}) or {}
        if isinstance(answer, dict) and answer.get("refused"):
            raise ValueError(answer["refused"])

    @property
    def lane(self) -> str:
        """**The lane shown under the roll**, chosen by the tabs there:
        ``"velocity"`` for the notes' velocities, or a curve of the sequence by
        its id. The window's, like its zoom: setting it is no edit."""
        return str(self._call("editing").get("lane", "velocity"))

    @lane.setter
    def lane(self, lane) -> None:
        self._set(lane=str(lane))

    def add_curve(self, name: str) -> bool:
        """**A curve of the channel edited** (`channel`), else of the channel
        of the first selected note (the first channel with none selected): ``"cc1"`` the modulation wheel, ``"cc11"``
        the expression, ``"bend"`` or ``"pressure"`` -- the window's
        ``curve_cc1``, ``curve_cc11``, ``curve_bend`` and ``curve_pressure``,
        the Edit menu's Curves. One point at the parameter's resting value;
        refused, with why, where the sequence's format cannot say it (under
        MPE a channel says its controllers alone). `ValueError` for another
        name."""
        if name not in ("cc1", "cc11", "bend", "pressure"):
            raise ValueError(f"no channel curve {name!r}: cc1, cc11, bend or pressure")
        return self.verb(f"curve_{name}")

    def add_note_curve(self, name: str) -> bool:
        """**A curve of each selected note** that has none of its kind:
        ``"bend"``, ``"pressure"`` or ``"timbre"`` -- the window's
        ``note_bend``, ``note_pressure`` and ``note_timbre``. Refused, with
        why, where the sequence's format cannot say it of one note.
        `ValueError` for another name."""
        if name not in ("bend", "pressure", "timbre"):
            raise ValueError(f"no note curve {name!r}: bend, pressure or timbre")
        return self.verb(f"note_{name}")

    def remove_curve(self) -> bool:
        """**The curve of the lane shown taken away** -- the window's
        ``curve_remove``; refused with the velocities shown."""
        return self.verb("curve_remove")

    @property
    def color_by(self) -> str:
        """**What a note's tint tells apart in notation mode**: ``"voice"``,
        ``"staff"`` or ``"part"`` -- the first of each untinted. The window's,
        like its zoom: setting it is no edit. The Notation menu has it as
        Color by voice, staff or part."""
        return str(self._call("editing").get("color_by", "voice"))

    @color_by.setter
    def color_by(self, color_by: str) -> None:
        if color_by not in ("voice", "staff", "part"):
            raise ValueError(f"a roll colors by 'voice', 'staff' or 'part', not {color_by!r}")
        self._set(color_by=color_by)

    @property
    def writing(self) -> str:
        """**How the sequence's parts write their polyphony**: ``"voices"``
        or ``"ties"`` -- the same music, written two ways. Setting it writes
        every part so, one edit of the parts that changes no event and nothing
        heard."""
        parts = self.structure.parts
        return str(parts[0].get("writing", {}).get("polyphony", "voices")) if parts else "voices"

    @writing.setter
    def writing(self, writing: str) -> None:
        if writing not in ("voices", "ties"):
            raise ValueError(f"a writing is 'voices' or 'ties', not {writing!r}")
        self.verb(f"write_{writing}")

    def slur(self) -> bool:
        """A slur over what is selected, from its first note to its last --
        the window's ``slur`` (S), in notation mode; joined where the roll
        edits monophonically, attacked otherwise. Again over the same notes,
        it is taken away."""
        return self.verb("slur")

    def slur_join(self) -> bool:
        """Turn the slurs on what is selected from joined to attacked, or
        back -- the window's ``slur_join`` (Shift+S)."""
        return self.verb("slur_join")

    def tie(self) -> bool:
        """Tie the selected notes of one pitch that touch into one -- the
        window's ``tie`` (T): a tied note is one event, which the page writes
        with ties."""
        return self.verb("tie")

    def staccato(self) -> bool:
        """A staccato on each selected note, or none where all have one --
        the window's ``staccato`` (.)."""
        return self.verb("staccato")

    def tenuto(self) -> bool:
        """A tenuto on each selected note, or none where all have one -- the
        window's ``tenuto`` (-)."""
        return self.verb("tenuto")

    def accent(self) -> bool:
        """An accent on each selected note, or none where all have one -- the
        window's ``accent`` (>)."""
        return self.verb("accent")

    def marcato(self) -> bool:
        """A marcato on each selected note, or none where all have one -- the
        window's ``marcato`` (^)."""
        return self.verb("marcato")

    def breath(self) -> bool:
        """A breath after each selected note, or none where all have one --
        the window's ``breath`` (,): the note is let go a little before the
        next attack, and heard so."""
        return self.verb("breath")

    def dynamic(self, name: "str | None") -> bool:
        """**The dynamic ``name`` written on each selected note** -- ``"pp"``,
        ``"p"``, ``"mp"``, ``"mf"``, ``"f"`` or ``"ff"`` -- or taken away with
        ``None``: the window's ``dynamic_pp`` to ``dynamic_ff`` and
        ``dynamic_none``, the Notation menu's. The level the notes are heard
        at is derived from it. `ValueError` for another name."""
        if name is not None and name not in ("pp", "p", "mp", "mf", "f", "ff"):
            raise ValueError(f"no dynamic {name!r}: pp, p, mp, mf, f or ff")
        return self.verb(f"dynamic_{name or 'none'}")

    def pedal(self) -> bool:
        """The pedal down from the first selected note to the last -- the
        window's ``pedal`` (P)."""
        return self.verb("pedal")

    # ---- the roll's two selections ----

    def show_span(self, span) -> None:
        """Draw ``span`` -- ``(start, end)`` in beats, or ``None`` -- as the
        roll's time range, the band a sweep leaves, and play it on the space
        bar."""
        written = None if span is None else [float(span[0]), float(span[1])]
        self._do("set", call={"verb": "span", "span": written})

    def _marked(self) -> list:
        """The events marked on the roll, by the ids the host holds."""
        if self.closed:
            return []
        marked = self._query("selected").get("selected") or []
        held = {event._id: event for event in self.structure.events}
        return [held[int(i)] for i in marked if int(i) in held]

    def _mark(self, events) -> None:
        """Mark ``events`` -- those of this sequence -- on the roll."""
        if self.closed:
            return
        self._do("select", regions=[
            int(event._id) for event in events or ()
            if getattr(event, "_sequence", None) is self.structure])


def is_events(structure) -> bool:
    """Whether `edit` opens this in the notes editor: an event sequence, or a
    timeline, which it renders into one."""
    return isinstance(structure, (EventSequence, Timeline))


__all__ = ["NotesEditor", "SequenceHandler", "is_events"]
