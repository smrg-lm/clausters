"""Event sequences: events as concrete data, held by the document.

An `EventSequence` is what a notes editor edits and what a timeline renders
into. Where a `clausters.seq.Timeline` holds **playables** -- events, patterns,
routines, other timelines, each code that runs when it plays -- a sequence
holds **events**, each with an identity of its own, in beats, with the tempo
map that times them. The step from one to the other is a render, and it goes
one way: a timeline's generators, its nesting and its tempo curve become the
events they produced, and nothing rebuilds the timeline from them.

The sequence itself lives on the Rust side (the document's ``EventSequence``);
this object is a handle to it, so every client edits the same structure and a
notes editor opened on it edits it in place, with no copy to write back.
"""

import json
import weakref
from typing import overload

from .. import _native
from ..base._files import write_file
from .event import Event


class EventSequence:
    """A sequence of events in beats, each with an identity of its own.

    Built from ``(beat, event)`` pairs, like a `clausters.seq.Timeline`; an
    event is an `Event` or anything a dict of its keys. Iterating yields
    ``(beat, Event)`` pairs in beat order, as copies. **What a script reads
    and writes is objects**: `events` is the events as `SeqEvent`s, and
    `automation` the curves over the whole sequence, each a view of what the
    sequence holds -- so a change is made through the object it changes
    (``event.at = 2.0``, ``event["midinote"] = 62``, ``event.remove()``),
    and no call takes or answers an id.

    Args:
        events: ``(beat, event)`` pairs.
        tempo_map: the `clausters.base.TempoMap` that times the beats, or
            ``None``.
    """

    def __init__(self, events=(), *, tempo_map=None):
        data = {"events": [{"at": float(beat), "data": _keys(event)}
                           for beat, event in events]}
        if tempo_map is not None:
            data["tempo_map"] = json.loads(tempo_map.dump())
        self._seq = _native.SequenceHandle(data)

    @classmethod
    def from_data(cls, data) -> "EventSequence":
        """The sequence `data` wrote (or a bare list of ``{"at", "data"}``)."""
        sequence = cls.__new__(cls)
        sequence._seq = _native.SequenceHandle(data)
        return sequence

    def data(self) -> dict:
        """The sequence as plain data: its events with their ids, its tempo map
        and its automation -- what a session stores and `from_data` reads."""
        return self._seq.call("state")

    # ---- its structures, as objects ----

    @property
    def _objects(self) -> "weakref.WeakValueDictionary":
        """The identity map: ``(kind, id) ->`` the one object that represents
        that event or curve, while anything holds it."""
        objects = self.__dict__.get("_identity")
        if objects is None:
            objects = self.__dict__["_identity"] = weakref.WeakValueDictionary()
        return objects

    def _event(self, id: int) -> "SeqEvent":
        """The object of the event with this id -- the same one every time."""
        found = self._objects.get(("event", id))
        if found is None:
            found = SeqEvent._of(self, id)
            self._objects[("event", id)] = found
        return found

    def _curve_view(self, event: "int | None", id: int):
        """The object of curve ``id`` -- of the sequence when ``event`` is
        ``None``, else of that event -- the same one every time."""
        from ..document import Automation

        found = self._objects.get(("curve", id))
        if found is None:
            found = Automation._held_by(self, event, id)
            self._objects[("curve", id)] = found
        return found

    def _curves(self, event: "int | None") -> "list | None":
        """The curves as written -- the sequence's when ``event`` is ``None``,
        else that event's, and ``None`` when it holds no such event."""
        args = {} if event is None else {"id": int(event)}
        written = self._seq.call("automation", **args)
        return None if written is None else list(written.get("automation") or ())

    def _curve(self, event: "int | None", id: int) -> "dict | None":
        """Curve ``id`` as written, while the sequence -- or, with ``event``,
        that event -- holds it: the curve holder's read, as a multitrack's."""
        for written in self._curves(event) or ():
            if int(written.get("id", 0)) == int(id):
                return written
        return None

    def _remove_curve(self, event: "int | None", id: int) -> None:
        """Remove curve ``id`` from the sequence, or from ``event``."""
        if event is None:
            intent = {"intent": "removeautomation", "curve": int(id)}
        else:
            intent = {"intent": "removeeventautomation", "id": int(event), "curve": int(id)}
        self._edit(intent, "remove a curve")

    def _ids(self, **window) -> list:
        return [int(i) for i in self._seq.call("ids", **window)["ids"]]

    @property
    def events(self) -> "SeqEvents":
        """**The events, as objects**, in beat order: a live collection --
        iterate it, index it, ask it what is `SeqEvents.at` a beat or in a
        `SeqEvents.range` -- whose members are `SeqEvent`s, each a view of
        one event the sequence holds. The same event read twice is the same
        object."""
        return SeqEvents(self)

    @property
    def automation(self) -> "SeqAutomation":
        """**The curves over the whole sequence**: a live collection of
        `clausters.document.Automation` views, their points on the
        sequence's beats. The notes editor draws each as a row under the
        roll."""
        return SeqAutomation(self, None)

    # ---- reading ----

    def __len__(self) -> int:
        return int(self._seq.call("len")["len"])

    def __iter__(self):
        """``(beat, Event)`` pairs in beat order: copies of the keys, as a
        `clausters.seq.Timeline` iterates -- `events` is the events
        themselves."""
        for written in self.data().get("events", []):
            yield float(written["at"]), _event_of(written.get("data") or {})

    def duration(self) -> float:
        """Where the last event stops sounding, in beats."""
        return float(self._seq.call("duration")["duration"])

    @property
    def tempo_map(self):
        """The `clausters.base.TempoMap` that times the beats, or ``None``.
        Setting one is an edit."""
        written = self.data().get("tempo_map")
        return None if written is None else _native.TempoMap.load(json.dumps(written))

    @tempo_map.setter
    def tempo_map(self, value):
        written = None if value is None else json.loads(value.dump())
        self._edit({"intent": "tempo", "tempo_map": written}, "change the tempo map")

    @property
    def markers(self) -> list:
        """**The instants the sequence names**: ``(beat, name, color)``
        triples in beat order, ``name`` ``None`` for one with none and
        ``color`` (``"#rrggbb"``) ``None`` for one its place on the ruler
        colours. They are its MIDI file's markers, which keep no colour, and
        the ones the roll's ruler shows. Setting a list of such triples, or
        of ``(beat, name)`` pairs, in any order, is one edit."""
        return [(float(at), name, color)
                for at, name, color in self._seq.call("markers")["markers"]]

    @markers.setter
    def markers(self, value) -> None:
        said = [[float(m[0]), None if m[1] is None else str(m[1]),
                 None if len(m) < 3 or m[2] is None else str(m[2])] for m in value]
        self._edit({"intent": "markers", "markers": said}, "set the markers")

    @property
    def meters(self) -> list:
        """**The meters the sequence is counted by**: ``(measure, beats,
        unit)`` triples in order, each from its measure on, counted from zero
        -- ``(0, 3, 4)`` is 3/4 from the start. Empty where it states none,
        and it is then counted in 4/4. A page's measures are the same ones.
        Setting a list of such triples is one edit; `ValueError` for a meter
        that is none, and for a sequence written as notation, whose meters
        are its page's to write."""
        return [(int(m["measure"]), int(m["count"]), int(m["unit"]))
                for m in self._seq.call("meters")["meters"]]

    @meters.setter
    def meters(self, value) -> None:
        said = [{"measure": int(at), "count": int(beats), "unit": int(unit)}
                for at, beats, unit in value]
        self._edit({"intent": "setmeters", "meters": said}, "set the meter")

    @property
    def midi(self) -> "str | None":
        """**Which MIDI specification the sequence is written for**:
        ``"1.0"``, ``"mpe"`` or ``"2.0"`` -- or ``None``, a sequence for the
        server, where any curve is legal. It decides which curves the
        sequence can hold: per note, MIDI 1.0 says only pressure, MPE bend,
        pressure and timbre, 2.0 those and per-note controllers; over a channel
        a MIDI spec says a CC, the bend, pressure and timbre, never a bare
        ``control``. A file read is MIDI 1.0. Change it with `set_midi`."""
        written = self.data().get("midi")
        if isinstance(written, dict):
            return next(iter(written), None)
        return written

    def set_midi(self, spec: "str | None", *, upper: bool = False, members: int = 15) -> None:
        """Write the sequence for ``spec`` -- ``"1.0"``, ``"mpe"``, ``"2.0"`` or
        ``None`` -- an edit. An MPE zone is the lower one (master channel 1)
        unless ``upper``, with ``members`` member channels. A sequence for
        the server is then written in MIDI, which holds a note's ``sustain``
        and no ``dur``, and no join: a join into the same pitch is one note
        and any other an attack.
        `ValueError` when a curve the sequence holds has no spelling in that
        spec."""
        if spec == "mpe":
            written = {"mpe": {"upper": bool(upper), "members": int(members)}}
        else:
            written = spec
        self._edit({"intent": "midi", "midi": written}, "write it for another MIDI spec")

    @property
    def parts(self) -> list:
        """**The sequence's parts**, top to bottom: each a dict of what is
        written on which staves and played on which channels -- ``name``,
        ``abbr``, ``staves`` (how many consecutive staves), ``channels`` or an
        MPE ``zone``, ``writing`` (``{"polyphony": "voices" | "ties",
        "voices_per_staff": 1 | 2}``) and ``transpose``, in semitones. A
        sequence that states none reads as one part per staff, derived; see
        `parts_stated`. Setting the list is an edit, and ``[]`` goes back to
        the derived parts. `ValueError` when two parts claim a channel, or a
        part is on no staff or has more than two voices a staff."""
        return list(self._seq.call("parts")["parts"])

    @parts.setter
    def parts(self, value) -> None:
        self._edit({"intent": "setparts", "parts": [dict(p) for p in value]},
                   "set the parts")

    @property
    def parts_stated(self) -> bool:
        """Whether the sequence states its `parts`, rather than reading them
        as one part per staff."""
        return bool(self._seq.call("parts")["stated"])

    @property
    def reading(self) -> "dict | None":
        """**How the sequence is read into a page**: the options a score
        editor and a multitrack's box drawn as a page read it with -- ``meter``,
        ``key``, ``clef``, ``beat_unit``, ``division``, ``tuplets``,
        ``voices``, ``dynamics`` -- each left out at its default; ``None`` for
        the default reading. Setting it is an edit; `ValueError` when an
        option does not read."""
        notation = self.data().get("notation")
        if not isinstance(notation, dict):
            return None
        return notation.get("reading")

    @reading.setter
    def reading(self, value: "dict | None") -> None:
        written = None if value is None else dict(value)
        self._edit({"intent": "setreading", "reading": written}, "change the reading")

    def join(self, events) -> None:
        """**Join these notes**: in each line (a staff and voice, else a
        channel) each goes on into the next of them without a new attack --
        ``joins`` -- a chord into a chord of as many notes, low to high. Where
        the line is written as notation, its slurs are written again from the
        joins: a run of them is one slur that joins. Two notes of one pitch
        that touch become one note, their curves one curve (on a page, a
        tie); MIDI has no join, so in a MIDI format notes of one pitch become
        one note whether they touch or not. One edit. ``events``
        are `SeqEvent`s; `ValueError` when one is not a note, when no line
        holds two of them one after the other, or, in a MIDI format, when two
        it would join sound different pitches."""
        ids = [int(e._id) for e in events]
        self._edit({"intent": "join", "ids": ids}, "join")

    def split(self, events, at: float) -> None:
        """**Cut these notes in two at beat ``at``**, as a region is split:
        each that sounds across it keeps its event up to the cut, and the
        rest is a new event with its keys (its marks, its channel, its
        written keys), each of its curves cut at the point on both sides. The
        second half is a new attack: a note that went on from the cut one
        goes on from it. A note written as notation is cut on its written
        length and both halves' ``value`` written again. One edit.
        ``events`` are `SeqEvent`s; `ValueError` when ``at`` falls inside
        none of them."""
        ids = [int(e._id) for e in events]
        self._edit({"intent": "split", "ids": ids, "at": float(at)}, "split")

    def pitch_line(self) -> list:
        """**The pitch the sequence sounds over time**, line by line: a run
        from each attack, carried on across every note a join goes on into,
        each a dict of its ``notes`` (`SeqEvent`s, in the order they sound)
        and its ``points``, ``(beat, midinote)`` pairs in beat order. Over a
        note the pitch is its own plus its bend curve and its channel's bend,
        in semitones, added as the playback adds them; a note sounds to its
        end or to where the note it goes on into starts. A reading only: what
        the notes editor draws over its boxes, and nothing is written."""
        runs = self._seq.call("pitchline")["runs"]
        return [{"notes": [self._event(int(id)) for id in run["notes"]],
                 "points": [(float(b), float(p)) for b, p in run["points"]]}
                for run in runs]

    def unjoin(self, events) -> None:
        """**Take the joins among these notes away** -- for one note alone,
        the join into it and the one out of it -- and, where its line is
        written as notation, the slurs that joined them. One edit."""
        ids = [int(e._id) for e in events]
        self._edit({"intent": "unjoin", "ids": ids}, "unjoin")

    def to_notation(self, reading: "dict | None" = None, writing: "str | dict | None" = None) -> None:
        """**Write the sequence as the page it reads as**: it is read into a
        page with ``reading`` over its own (`reading`'s options: ``meter``,
        ``division``...), every part written as ``writing`` where it is given
        (``"voices"`` or ``"ties"``, or the part's ``writing`` dict), and the
        page rendered back into it -- its notes where they are written, each
        with its ``staff``, ``voice`` and written ``value``, and its
        ``notation`` section the page's. What plays each note (its
        ``instrument`` and every key that is not time, pitch, level or
        notation), the tempo map, the parts and the curves the page does not
        write are kept. A note held on into its own pitch (``joins``) is one
        note of the page, and a join between different notes a slur that
        joins. The times as played become the written ones: one edit, undone
        as one, and `notated` converts a copy instead.
        `ValueError` when an option does not read."""
        intent: dict = {"intent": "tonotation"}
        if reading is not None:
            intent["reading"] = dict(reading)
        if writing is not None:
            intent["writing"] = _writing(writing)
        self._edit(intent, "write as notation")

    def notated(self, reading: "dict | None" = None,
                writing: "str | dict | None" = None) -> "EventSequence":
        """**A copy of the sequence written as the page it reads as**, as
        `to_notation` would write it; this sequence is not changed. The copy
        sounds what is written on it, and how long each note was held stays
        here."""
        args: dict = {}
        if reading is not None:
            args["reading"] = dict(reading)
        if writing is not None:
            args["writing"] = _writing(writing)
        return type(self).from_data(self._seq.call("notated", **args)["sequence"])

    @property
    def format(self) -> str:
        """**The format the sequence states**: ``"notation"`` for a page, the
        MIDI spec it is written for -- ``"1.0"``, ``"mpe"`` or ``"2.0"`` -- or
        ``"events"`` for a sequence of events for the server, which is what a
        pattern renders. It is written in its `data` and no edit changes it;
        data that states none is a page where its notes say their written
        ``value``. **A format says which of a note's two lengths it holds**:
        ``dur``, the written one, the time from an attack to the next, and
        ``sustain``, what sounds. A page and a sequence for the server hold
        both, and MIDI ``sustain`` alone. A roll edits a sequence in the mode
        its format allows; going to another format is a conversion into a
        copy (`notated`, `as_midi`, `as_events`)."""
        return str(self._seq.call("format")["format"])

    def as_midi(self, spec: str = "1.0", *, upper: bool = False,
                members: int = 15) -> "EventSequence":
        """**A copy of the sequence as its performance, written for
        ``spec``** -- ``"1.0"``, ``"mpe"`` or ``"2.0"``, an MPE zone the lower
        one unless ``upper``, with ``members`` member channels: every notation
        key of its events and its ``notation`` section left out, and what
        sounds kept: a note's length is its ``sustain``, stated where its
        ``dur`` said it. MIDI has no join: a join into the same pitch is one note
        and any other an attack. This sequence is not changed. `ValueError`
        when a curve it holds has no spelling in that spec."""
        written = {"mpe": {"upper": bool(upper), "members": int(members)}} if spec == "mpe" else spec
        return type(self).from_data(self._seq.call("asmidi", midi=written)["sequence"])

    def as_events(self) -> "EventSequence":
        """**A copy of the sequence as its performance for the server**: a
        page's notation left out as `as_midi` leaves it, no MIDI spec stated,
        and both lengths of each note kept, ``dur`` and ``sustain``, with its
        joins and its curves. A note from MIDI states no ``dur``, and gets
        none. This sequence is not changed."""
        return type(self).from_data(self._seq.call("asevents")["sequence"])

    def realize(self, interpretation: "dict | None" = None) -> None:
        """**Derive the performance from what is written**: each note's held
        length (``sustain``), level and ``joins``, and the curves of its lines
        (the dynamics' controller, the pedal), written again from the page the
        sequence reads as -- a staccato short, a dynamic a level, a slur that
        joins one line. What is written stays: onsets, written lengths,
        pitches and the notation keys. ``interpretation`` is how a page is
        played (its fields as `clausters.notation` writes them); ``None``
        for the default. One edit. `ValueError` when the sequence cannot be
        read into a page."""
        intent: dict = {"intent": "realize"}
        if interpretation is not None:
            intent["interpretation"] = dict(interpretation)
        self._edit(intent, "derive the performance")

    # ---- editing ----

    def _apply(self, intent: dict, *, inverse: bool = True) -> dict:
        """Apply one edit in the sequence's vocabulary and answer
        ``{"applied", "forward"?, "current"?, "id"?}`` -- ``current`` the edit
        that puts it back and ``forward`` the one that makes it again, with the
        identities it was given, unless ``inverse`` is ``False``.
        `ValueError` when refused. The door the objects write through."""
        return self._seq.call("apply", intent=intent, inverse=bool(inverse))

    def _edit(self, intent: dict, label: str) -> dict:
        """**One change a script makes through an object**: applied, and
        answered as `_apply` answers. ``label`` is what an undo would call it.

        A sequence with a history -- one an editor is open on, or one a script
        asked for `history` -- takes the change as a turn of it: recorded, and
        every view over the sequence told. One with none just changes."""
        from ..document._history import ATTR
        from .playback import NotesPlayback

        window = self._window()
        if window is not None:
            return window._script_edit(self, intent, label)
        context = getattr(self, ATTR, None)
        if context is None:
            answer = self._apply(intent, inverse=False)
        else:
            answer = context.script_edit(self, intent, label)
        if answer.get("applied"):
            # Heard where it plays: the lane holding it takes it again, once
            # however many views over it asked.
            NotesPlayback.changed(self, None if context is None else context.version)
        return answer

    def _window(self):
        """The editor whose window has this sequence open, or ``None``."""
        held = getattr(self._seq, "_held", None)
        return None if held is None else held.live()

    def _handle_now(self):
        """**A handle of the Rust side's over the sequence as it is now**: its
        own, or, while a window has it, one over a copy of what the window
        holds."""
        if self._window() is None:
            return self._seq
        return _native.SequenceHandle(self.data())

    # ---- what a history asks of it ----

    def _script_key(self) -> tuple:
        """The key and the domain it joins a history under -- a notes
        editor's, so the two are one structure."""
        return f"sequence:{id(self)}", _native.EVENTS

    @property
    def history(self):
        """**The sequence's history** (`clausters.document.UndoHistory`): the undo
        order its editors share, made on first ask. From then on every change
        made through the sequence's objects is an entry of it, and a turn the
        windows over the sequence see; ``with seq.history("humanize"):`` makes
        everything inside it one entry. While a window of the GUI host's has
        the sequence it is that window's history, which its Ctrl+Z walks."""
        from ..document import UndoHistory

        window = self._window()
        if window is not None:
            return window._history
        return UndoHistory(self)

    def _write_curve(self, event: "int | None", written: dict, label: str) -> int:
        """Write a curve whole -- the sequence's when ``event`` is ``None``, else
        that event's -- and answer its id: the one it had, or a new one for a
        curve with ``id`` 0."""
        if event is None:
            intent = {"intent": "automation", "automation": written}
        else:
            intent = {"intent": "eventautomation", "id": int(event), "automation": written}
        return int(self._edit(intent, label)["id"])

    # ---- playing it ----

    def play(self, at: float = 0.0, server=None):
        """**Play the sequence on the server**, from beat ``at``: its events
        become an event lane's data on a transport of its own, which plays
        them by its position, and the pass ends where the last note does.
        Answers that `clausters.defs.Transport` -- its ``pause``, ``locate``,
        ``loop`` and ``stop`` speak this sequence's beats, and ``wait()``
        returns when the pass ends. A change made through the sequence's
        objects while it plays is heard from where the position is.

        **One transport per sequence**: two sequences played are two
        transports and sound together, and playing this one again answers the
        transport it already has. It is the sequence's until it is freed
        (``free()`` on what this answers), and a server has a fixed number of
        them -- with none left this raises, saying to free one or boot the
        server with more (``--transports``). With no ``server`` and none
        anywhere, the default session boots one."""
        from .playback import play_sequence

        return play_sequence(self, at, server)

    # ---- plain data, and parts ----

    def to_rows(self, *keys: str, line: bool = False) -> list:
        """**The sequence as plain data**: a list of tuples, each the values
        of ``keys`` in that order --

            sequence.to_rows("midinote", "dur")     # [(60.0, 1.0), (62.0, 0.5), ...]

        -- one row per event, in beat order. A key is read **as the event
        means it**, not as it happens to spell it: a note written by its
        ``degree``, its ``freq`` or only its ``pitches`` has a ``midinote``,
        one that states a ``velocity`` has an ``amp``, and ``sustain`` is read
        through ``dur`` and ``legato``. ``"at"`` is the event's beat and
        ``"id"`` its identity; any other key is the value the event holds, and
        a key it does not hold is ``None``.

        With ``line=True`` the rows are **one line played back to back**, the
        way a pattern writes one: notes that start together are one row, a key
        they differ in holding the list of their values (a chord); ``dur`` is
        the time to the next row; and a silence -- where a row's own length
        ends before the next one starts -- is a row of its own, every key
        ``None`` but its ``dur``. A sequence of several voices is one line a
        voice at a time (`separate`). `from_rows` reads either shape back."""
        read = self._seq.call("rows", keys=list(keys), line=bool(line))
        return [tuple(row) for row in read["rows"]]

    @classmethod
    def from_rows(cls, rows, keys=("midinote", "dur")) -> "EventSequence":
        """**A sequence from plain data**: rows of ``keys``, the way back from
        `to_rows` --

            EventSequence.from_rows([(60, 1), (None, 0.5), ([64, 67], 1.5)])

        Where ``"at"`` is among the keys each row is placed there; otherwise
        the rows play back to back, each lasting its ``dur`` (a beat where
        there is none). A row that states none of the pitch keys it was asked
        for is a silence: it takes its time and is no event. A key holding a
        list is a chord, a note to each value -- and ``pitches``, a note to
        each written pitch. ``None`` is a key the event does not state.
        `ValueError` for a row that is not as long as ``keys``."""
        sequence = cls()
        sequence._seq.call("loadrows", keys=list(keys),
                           rows=[list(row) for row in rows])
        return sequence

    def separate(self, by: str = "voice") -> "list[EventSequence]":
        """**The sequence in parts**: a new sequence for each voice
        (``"voice"``, the events' ``staff`` and ``voice``), each staff
        (``"staff"``) or each channel (``"channel"``) that has events, in
        that order. What a score rendered into one sequence
        (`clausters.notation.Score.render_events`) is taken apart with, a
        line to a sequence -- to read each as rows, or to put each on a track
        of its own.

        Each part holds the events of its line with the ids they had, the
        curves of the channels those events are on, the tempo map, and what
        the whole says of its page, cut to the part: by voice or by staff the
        part is a score of its own, whose staff is the top one. Where the
        whole names a MIDI specification each part names the narrowest that
        says what it holds: MIDI 1.0 where no note carries a curve of its
        own, MPE where one does and the part is one line (a channel to each
        note), MIDI 2.0 where it is several. This sequence is not changed.
        `ValueError` for another ``by``."""
        parts = self._seq.call("separate", by=str(by))["parts"]
        return [type(self).from_data(part) for part in parts]

    # ---- MIDI files ----

    def midi_messages(self, ppq: int = 960) -> list:
        """The sequence as the MIDI messages a file of it holds -- the render
        `to_smf` writes -- as ``(beat, bytes)`` pairs, in order, at ``ppq``
        ticks per beat. What a MIDI destination plays."""
        written = self._seq.call("midi", ppq=int(ppq))
        return [(tick / ppq, bytes(message)) for tick, message in written["events"]]

    def to_smf(self, ppq: int = 480) -> bytes:
        """The sequence as a Standard MIDI File, at ``ppq`` ticks per beat:
        every event's MIDI messages -- a note as its on and off, a ``"midi"``
        event as its message -- its automation as its channels' messages and
        its notes' as theirs, as its `midi` spec says them (MIDI 1.0
        when it names none; a 2.0 sequence as MPE), and the tempo map as the
        file's tempo, a beat a second when it has none. An ``"osc"`` event has no MIDI spelling and is left out,
        as is a curve the spec cannot say; a ramp is sampled where the MIDI
        value changes, and a tempo ramp is written as the step at its
        breakpoint, since a file's tempo only steps. Its `markers` are the
        file's markers, its `meters` its time signatures and its key the file's
        key signature."""
        from .. import _midi

        written = self._seq.call("midi", ppq=int(ppq))
        return _midi.write_smf_tempo(written["events"], ppq, written["tempo"],
                                     written["markers"], written["meters"],
                                     written["key"])

    @classmethod
    def from_smf(cls, data: bytes) -> "EventSequence":
        """The sequence a Standard MIDI File holds: its notes -- each note-on
        with the note-off that closes it -- its streams as curves (a channel's
        CC, bend and pressure as the sequence's automation; poly pressure, and
        an MPE zone's member channels, as the notes'), its other messages as
        ``"midi"`` events, in beats, with the file's tempo as the tempo map
        (its default 120 quarter notes a minute when it states none), its
        markers as its `markers`, its time signatures as its `meters` and its
        first key signature as its key. Its `midi` spec is MPE when the file
        declares a zone, else MIDI 1.0."""
        from .. import _midi

        read = _midi.read_smf(data)
        sequence = cls()
        sequence._seq.call("loadmidi", ppq=read["ppq"], events=read["events"],
                           tempo=read["tempo"], markers=read["markers"],
                           meters=read["meters"], key=read["key"])
        return sequence

    def to_clip(self, ppq: int = 480) -> bytes:
        """The sequence as a MIDI 2.0 Clip File (SMF2CLIP), at ``ppq`` ticks
        per beat: its notes at 16-bit velocity, its automation as 32-bit
        channel messages, its notes' as per-note ones -- per-note pitch
        bend, poly pressure, the registered per-note controller 74 for timbre
        and an assignable one for a CC --, its tempo map as Set Tempo messages
        its `meters` as Set Time Signature ones and its key as a Set Key
        Signature one. What its `midi` spec cannot say of one note is left out."""
        from .. import _midi

        written = self._seq.call("ump", ppq=int(ppq))
        return _midi.write_clip_ump(written["events"], ppq)

    @classmethod
    def from_clip(cls, data: bytes) -> "EventSequence":
        """The sequence a MIDI 2.0 Clip File holds: its notes, its channels'
        messages as its automation and its per-note messages as the notes',
        its Set Tempo messages as the tempo map (120 quarter notes a minute
        when it has none), its Set Time Signature ones as its `meters`, its
        Set Key Signature one as its key, and ``"2.0"`` as its `midi` spec."""
        from .. import _midi

        read = _midi.read_clip(data)
        sequence = cls()
        sequence._seq.call("loadump", ppq=read["ppq"], events=read["events"])
        return sequence

    # ---- OSC scores ----

    def to_osc_score(self, *, sample_rate: float = 48_000.0):
        """The sequence as an OSC score (`clausters.OscScore`): the commands an
        offline render runs to play it (`clausters.render.render_score`),
        beat 0 at second 0. **It is a copy that says less.** A note is the
        commands that start and release it, on a node of its own; a voice's
        line one node set again at each note; its curves and the sequence's
        the values a client would set, one a block at ``sample_rate``; an
        ``"osc"`` event its message, whatever command it is. What a score has
        no place for is left out: the beats and the `tempo_map`, a pitch as it
        was written, the page, the `markers`, the `meters`, and the
        ``"midi"`` events, which `to_smf` writes.

        A def or a buffer the server does not have is sent by the score as by
        anything else: as an ``"osc"`` event of the sequence
        (`clausters.seq.OscItem`). It ends with the last release, or with the
        rest after it; what rings on past that needs a later bundle.
        `from_osc_score` reads one back."""
        from ..base import OscScore

        answer = _native.document_value({"sequence_osc_score": self.data(),
                                         "sample_rate": float(sample_rate)})
        score = OscScore()
        for seconds, packet in answer["value"]["bundles"]:
            score.add(seconds, bytes(packet))
        return score

    @classmethod
    def from_osc_score(cls, score) -> "EventSequence":
        """The sequence an OSC score says, a beat a second: ``score`` is a
        `clausters.OscScore` or the bytes of its file. A synth, or a node's
        note, that is started and released is a note when that note plays as
        the very commands it was read from: with its pitch and its level
        (``freq`` and ``amp``) among its controls, and no other command naming
        its node. **Every other command is an ``"osc"`` event** with its
        message, at its time -- a def sent, a buffer allocated, a synth nobody
        releases, a note whose controls move while it sounds --, so what the
        sequence says is what the score did, and `to_osc_score` writes it
        again. A lane plays of those the ones a timed bundle takes.

        Raises:
            ValueError: bytes that are no score, or an argument of a type no
                command of the server takes.
        """
        data = score if isinstance(score, (bytes, bytearray)) else score.bytes()
        answer = _native.document_value({"osc_score_sequence": list(data)})
        return cls.from_data(answer["value"])

    # ---- its file ----

    @classmethod
    def open(cls, path) -> "EventSequence":
        """**The sequence the file at ``path`` holds**, as a sound file is
        opened: a Standard MIDI File or a MIDI 2.0 Clip File, told by its
        header and read as `from_smf` and `from_clip` read one, or a
        sequence's own file (`save`) -- the reading the applications do. The sequence remembers the file and what it held,
        so a session that names it (`clausters.document.Source.events`) saves
        it only when it was edited, and never over this file unless it is in
        the session's own folder.

        Raises:
            ValueError: a file of none of these, or another application's.
        """
        import os

        with open(path, "rb") as f:
            data = f.read()
        answer = _native.document_value({"sequence_read": list(data)})
        sequence = cls.from_data(answer["value"])
        sequence.__dict__["_opened"] = (os.path.abspath(str(path)), answer["value"])
        return sequence

    def save(self, path) -> str:
        """**Writes the sequence to a file** at ``path``, the kind its extension
        names, as the applications write one:

        - ``.clseq``, a sequence's own, JSON, which holds it whole: its
          `instrument`s, every key of every event, its automation, its page;
        - ``.mid``, a Standard MIDI File, and ``.midi2``, a MIDI 2.0 Clip File,
          of it as it is played;
        - ``.mei``, a score's file, of it as it is written on its page.

        A name of any other kind is written as the sequence's own: the MIDI
        file of its spec for one written for MIDI, and ``.clseq``'s for every
        other. **Another kind than its own is a copy**, and `left_out` says what
        that leaves out of it; its own is the sequence's file from then on
        (`open`). A MIDI file saved over the one it was opened from is merged
        into it: the file keeps its tracks, their names, its lyrics and
        everything else a sequence has no place for, as the notes editor keeps
        them. Answers the path."""
        import os

        request = {"sequence_write": self.data(), "path": str(path)}
        opened = self.__dict__.get("_opened")
        if opened is not None and opened[0] == os.path.abspath(str(path)):
            try:
                with open(path, "rb") as file:
                    request["over"] = list(file.read())
            except OSError:
                pass
        written = _native.document_value(request)["value"]
        write_file(path, bytes(written["bytes"]))
        if not written["copy"]:
            self.__dict__["_opened"] = (os.path.abspath(str(path)), self.data())
        return str(path)

    def left_out(self, path) -> "list[str]":
        """**What a file at ``path`` would leave out of the sequence**, a clause
        each, for the kind of file its extension names (`save`): a MIDI file has
        no word for its notation nor for the defs its notes play, and a score's
        for its curves, its markers and how each note was played. Empty where it
        holds all of it."""
        request = {"sequence_left_out": self.data(), "path": str(path)}
        return list(_native.document_value(request)["value"])

    def __repr__(self):
        return f"EventSequence({len(self)} events)"


class SeqEvent:
    """**One event of a sequence**, as an object: a live view of the event the
    sequence holds under its id, never a copy. Reading it asks the sequence,
    so after a hand moves the note in the roll the object reads where it now
    is.

    It is made by the sequence -- `EventSequence.events` hands them out, one
    object per event -- and is not built directly. Its keys read as a mapping
    (``event["midinote"]``); `event` answers a free `clausters.seq.Event`
    with the same keys, to play or to copy.

    An event the sequence no longer holds is **detached**: `sequence` is
    ``None`` and reading it raises `ValueError`. An undo that brings the event
    back brings this same object back with it.
    """

    __slots__ = ("_sequence", "_id", "__weakref__")

    @classmethod
    def _of(cls, sequence, id: int) -> "SeqEvent":
        event = cls.__new__(cls)
        event._sequence = sequence
        event._id = int(id)
        return event

    def _written(self) -> dict:
        written = self._sequence._seq.call("event", id=self._id)
        if written is None:
            raise ValueError("the sequence no longer holds this event")
        return written

    @property
    def sequence(self) -> "EventSequence | None":
        """The sequence that holds the event, or ``None`` once it holds it no
        more."""
        if self._sequence._seq.call("event", id=self._id) is None:
            return None
        return self._sequence

    def _held(self) -> "EventSequence":
        """The sequence, for a write -- which a detached event refuses."""
        if self.sequence is None:
            raise ValueError("the sequence no longer holds this event")
        return self._sequence

    @property
    def at(self) -> float:
        """Where the event sits, in the sequence's beats. Setting it moves the
        event, and it keeps its place among the events at the beat it goes
        to."""
        return float(self._written()["at"])

    @at.setter
    def at(self, beat: float) -> None:
        self._held()._edit({"intent": "move", "id": self._id, "at": float(beat)},
                           "move an event")

    def __getitem__(self, key: str):
        return (self._written().get("data") or {})[key]

    def __setitem__(self, key: str, value) -> None:
        """Write one key, with its family's coherence: a moved ``midinote``
        moves the ``freq``, the ``degree`` and the written ``pitches`` the
        event holds, and written ``pitches`` move what it sounds."""
        self._held()._edit({"intent": "set", "id": self._id, "key": str(key),
                            "value": value}, f"set {key}")

    def remove(self) -> None:
        """Remove the event from its sequence. This object is left detached,
        and an undo that brings the event back brings it back too."""
        self._held()._edit({"intent": "remove", "id": self._id}, "remove an event")

    def get(self, key: str, default=None):
        """One key of the event, or ``default`` when it has none."""
        return (self._written().get("data") or {}).get(key, default)

    def __contains__(self, key) -> bool:
        return key in (self._written().get("data") or {})

    def __iter__(self):
        return iter(list(self._written().get("data") or {}))

    @property
    def event(self) -> Event:
        """The event's keys as a free `clausters.seq.Event` -- a copy, to play
        or to add elsewhere; changing it changes nothing here."""
        return _event_of(self._written().get("data") or {})

    @property
    def automation(self) -> "SeqAutomation":
        """**The curves over this event alone** -- its own automation, as MPE
        gives a note its bend, pressure and timbre: a live collection of
        `clausters.document.Automation` views, each point's beat counted
        from the event's start and free to run past the note's end into its
        release."""
        return SeqAutomation(self._sequence, self._id)

    def __repr__(self) -> str:
        try:
            written = self._written()
        except ValueError:
            return "<SeqEvent, detached>"
        return f"<SeqEvent at {float(written['at']):g} {written.get('data') or {}}>"


class SeqEvents:
    """**A sequence's events, as a live collection** of `SeqEvent`s in beat
    order (`EventSequence.events`). It reads the sequence each time it is
    asked, so it is never out of date and never needs refreshing."""

    __slots__ = ("_sequence",)

    def __init__(self, sequence):
        self._sequence = sequence

    def _of(self, ids) -> "list[SeqEvent]":
        return [self._sequence._event(i) for i in ids]

    def __len__(self) -> int:
        return len(self._sequence)

    def __iter__(self):
        return iter(self._of(self._sequence._ids()))

    @overload
    def __getitem__(self, i: int) -> SeqEvent: ...
    @overload
    def __getitem__(self, i: slice) -> "list[SeqEvent]": ...

    def __getitem__(self, i):
        ids = self._sequence._ids()
        if isinstance(i, slice):
            return self._of(ids[i])
        return self._sequence._event(ids[i])

    def add(self, beat: float, event) -> SeqEvent:
        """**Add an event at** ``beat`` -- an `Event`, a dict of its keys, or
        another `SeqEvent`, whose keys are copied -- and answer the `SeqEvent`
        that is it. It goes after every event already at that beat."""
        keys = (dict(event._written().get("data") or {})
                if isinstance(event, SeqEvent) else event)
        answer = self._sequence._edit(
            {"intent": "add", "event": {"at": float(beat), "data": _keys(keys)}},
            "add an event")
        return self._sequence._event(int(answer["id"]))

    def at(self, beat: float) -> "list[SeqEvent]":
        """The events exactly at ``beat``, in the order they were placed."""
        return self._of(self._sequence._ids(at=float(beat)))

    def range(self, t0: float, t1: float) -> "list[SeqEvent]":
        """The events in the half-open beat window ``[t0, t1)``."""
        return self._of(self._sequence._ids(**{"from": float(t0), "to": float(t1)}))

    def __repr__(self) -> str:
        return f"<{len(self)} events>"


class SeqAutomation:
    """**Curves a sequence holds, as a live collection** of
    `clausters.document.Automation` views: the sequence's own
    (`EventSequence.automation`) or one event's (`SeqEvent.automation`)."""

    __slots__ = ("_sequence", "_event")

    def __init__(self, sequence, event: "int | None"):
        self._sequence = sequence
        self._event = event

    def _written(self) -> list:
        written = self._sequence._curves(self._event)
        if written is None:
            raise ValueError("the sequence no longer holds this event")
        return written

    def _views(self) -> list:
        return [self._sequence._curve_view(self._event, int(c["id"]))
                for c in self._written()]

    def __len__(self) -> int:
        return len(self._written())

    def __iter__(self):
        return iter(self._views())

    def __getitem__(self, i: int):
        return self._views()[i]

    def add(self, target, points=(), name: "str | None" = None):
        """**Add a curve** and answer it, held: the `clausters.document.
        Automation` that is now a view of what the sequence holds.

        ``target`` says what it moves -- ``{"cc": 74}`` (0 to 127), ``{"bend":
        True}`` (semitones), ``{"pressure": True}``, ``{"timbre": True}`` (0 to
        1) or ``{"control": "cutoff"}``, with ``min``/``max`` to override the
        range and, on the sequence's curves, ``channel`` for the one channel
        it acts on (counted from 0, as a note's; without it, every channel).
        ``points`` are ``(beat, value)`` pairs or the document's points;
        ``name`` labels it. Or ``target`` is a free `Automation`, which is
        added as it is and becomes the view.

        `ValueError` when the sequence's `EventSequence.midi` spec cannot say
        such a curve here."""
        from ..document._multitrack import Automation, _points

        if isinstance(target, Automation):
            curve = target
            if curve._holder is not None:
                raise ValueError("this curve is held already: add a copy of it "
                                 "(Automation.read(curve.write()))")
            written = {**curve.write(), "id": 0}
        else:
            curve = None
            written = {"id": 0, "target": dict(target), "points": _points(points)}
            if name is not None:
                written["name"] = str(name)
        if self._event is not None:
            self._written()
        id = self._sequence._write_curve(self._event, written, "add a curve")
        if curve is None:
            return self._sequence._curve_view(self._event, id)
        curve._bind(self._sequence, self._event, id)
        self._sequence._objects[("curve", id)] = curve
        return curve

    def to_events(self, curve) -> None:
        """**Give one of the sequence's curves to the notes it reaches**: each
        note on its channel (every note, for a curve that names none) takes
        the stretch of the curve its span covers as a curve of its own --
        sounding as it did, since a channel reaches a note from its on to its
        off -- and the sequence's goes, leaving ``curve`` detached. A note
        with its own curve over that control keeps it; over a bend, which
        adds, that is a `ValueError`, as is a curve the sequence's
        `EventSequence.midi` spec cannot say of one note."""
        if self._event is not None:
            raise ValueError("an event's curves are already its notes'")
        if getattr(curve, "_holder", None) != (self._sequence, None):
            raise ValueError("not one of this sequence's curves")
        self._sequence._edit({"intent": "automationtoevents", "curve": curve.id},
                             "give a curve to the notes")

    def from_events(self, target: dict, channel: "int | None" = None):
        """**Gather the notes' curves over** ``target`` **into one of the
        sequence's** -- of the notes on ``channel``, or of every note -- and
        answer it: each note's curve over its span, on the channel its notes
        share. The notes' curves go. It holds where the notes agree: two that
        sound at once with different curves are a `ValueError`, since one
        channel cannot say both -- a chord whose curve was given to its notes
        gives it back."""
        if self._event is not None:
            raise ValueError("an event's curves gather from nothing")
        intent = {"intent": "eventstoautomation", "target": dict(target)}
        if channel is not None:
            intent["channel"] = int(channel)
        answer = self._sequence._edit(intent, "gather the notes' curves")
        return self._sequence._curve_view(None, int(answer["id"]))

    def __repr__(self) -> str:
        return f"<{len(self)} curves>"


class _Recorder:
    """A destination that keeps what plays instead of sounding it: each event
    at the beat it plays on, in the beats of the structure being rendered.

    It stands where a `clausters.defs.Server` would -- an event plays on it
    through ``play_event``, a raw OSC message through ``send_bundle`` or
    ``send_msg``, raw MIDI through ``send_message`` -- and records each one
    as the event it is, with no node, no latency and no server behind it."""

    def __init__(self):
        #: ``(beat, keys, the event's own curves as written)``.
        self.events = []
        #: The channels' curves that played, as the sequence's own.
        self.curves = []
        #: ``(from, to)`` indices into `events`: the notes of a voice that went
        #: on into the next (`clausters.seq.patterns.eventpatterns.pvoice`).
        self.joins = []
        #: The node each recorded note was given, so the next note of its voice
        #: can say it continues it: an index into `events`, as a node.
        self._nodes = {}

    @staticmethod
    def _now(delay: float = 0.0):
        """The beat it is, and the function that carries a beat of the clock it
        was stamped on to the rendered structure's own: a child timeline plays
        in its own beats, and a sequence is in its root's."""
        from ..base.moment import Moment

        moment = Moment.current()
        root = getattr(moment.clock, "root_beat", None)
        to_root = root if callable(root) else (lambda beat: beat)
        return to_root(moment.beat + delay), moment.beat + delay, to_root

    def play_event(self, event):
        at, local, to_root = self._now()
        keys = {k: v for k, v in event.keys_data().items()
                if k not in ("node", "note_id", "server", "held", "continues")}
        if keys.get("type", "note") == "note":
            # How long it sounds, in the root's beats as well.
            keys["sustain"] = to_root(local + event.sustain()) - at
        # **Its curves travel with it**: each as the note's own curve in the
        # sequence, its beats counted from the note's start in the root's.
        curves = event.get("automation") or ()
        if not isinstance(curves, (list, tuple)):
            curves = (curves,)
        index = len(self.events)
        self.events.append((at, keys, [_moved(c, local, to_root, at) for c in curves]))
        continued = event.get("continues")
        if continued in self._nodes:
            self.joins.append((self._nodes[continued], index))
        # Its index, as the node a note of its voice continues.
        node = index + 1
        self._nodes[node] = index
        return node

    def play_automation(self, curve):
        """A channel's curve, played: one of the sequence's curves, its beats
        the root's."""
        at, local, to_root = self._now()
        self.curves.append(_moved(curve, local, to_root, 0.0))
        return None

    def send_bundle(self, *messages, delay_beats: float = 0.0, clock=None, at=None):
        beat = self._now(delay_beats)[0]
        for message in messages:
            self.events.append((beat, {"type": "osc", "addr": str(message[0]),
                                       "args": list(message[1:])}, []))

    def send_msg(self, addr, *args):
        self.send_bundle((addr, *args))

    def send_message(self, message):
        self.events.append((self._now()[0], _native.event_of_midi(bytes(message)), []))


def _moved(curve, local: float, to_root, zero: float) -> dict:
    """A played curve as a sequence writes it: its points, counted from the
    beat ``local`` it was played at on its own clock, carried to the root's
    beats and counted from ``zero`` there."""
    written = {**curve.write(), "id": 0}
    written["points"] = [{**point, "at": to_root(local + float(point["at"])) - zero}
                         for point in written.get("points") or ()]
    return written


def _rendered(start, until, tempo_map) -> EventSequence:
    """Plays ``start(recorder, clock)`` on an offline session's clock and
    answers what played as a sequence. ``until`` bounds it, in the clock's
    beats; with none it runs until nothing is due, and an endless source is
    refused rather than run forever."""
    from ..render import MAX_BOUNCED_EVENTS
    from ..session import Session

    session = Session.nrt()
    recorder = _Recorder()
    with session._active():
        stop = start(recorder, session.clock)
        try:
            session.clock.render(until, max_steps=None if until is not None else MAX_BOUNCED_EVENTS)
        except RuntimeError as exc:
            if until is not None:
                raise
            raise RuntimeError(f"render_events: it did not end after {MAX_BOUNCED_EVENTS} "
                               f"events -- pass until= to bound it") from exc
        finally:
            if stop is not None:
                stop()
    data: dict = {"events": []}
    for at, keys, curves in recorder.events:
        entry = {"at": float(at), "data": keys}
        if curves:
            entry["automation"] = curves
        data["events"].append(entry)
    if recorder.joins:
        _articulate(data, recorder.joins)
    if recorder.curves:
        data["automation"] = recorder.curves
    if tempo_map is not None:
        data["tempo_map"] = json.loads(tempo_map.dump())
    return EventSequence.from_data(data)


def _writing(writing) -> dict:
    """A part's ``writing`` as the document reads it: ``"voices"`` (two a
    staff) or ``"ties"``, or the dict itself."""
    if isinstance(writing, dict):
        return dict(writing)
    if writing not in ("voices", "ties"):
        raise ValueError(f"a writing is 'voices' or 'ties', not {writing!r}")
    return {"polyphony": writing, "voices_per_staff": 2 if writing == "voices" else 1}


def _articulate(data: dict, joins) -> None:
    """**A voice's legato, as what it plays.** Each note that went on into the
    next names the one it goes on from (``joins``), and that is all: it is
    MIDI data, a line played legato, and a page reads it as it likes. The
    events get their ids here, in order, so the joins can name them."""
    events = data["events"]
    for i, entry in enumerate(events):
        entry["id"] = i + 1
    for a, b in joins:
        events[b]["data"]["joins"] = a + 1


def render_timeline(timeline, until=None) -> EventSequence:
    """`clausters.seq.Timeline.render_events`."""
    if timeline.transport is not None:
        raise ValueError("render_events plays a timeline on its own clock: take it off the "
                         "transport (timeline.transport = None) first")

    def start(recorder, clock):
        timeline.play(at=0.0, destination=recorder)
        return timeline.stop

    # The session's clock runs at one beat a second, so the timeline's beats
    # reach it as the seconds its own map makes of them.
    bound = None if until is None else timeline._map.secs_at(float(until))
    return _rendered(start, bound, timeline._map)


def render_pattern(pattern, until=None) -> EventSequence:
    """`clausters.seq.EventPattern.render_events`."""

    def start(recorder, clock):
        player = pattern.play(clock, recorder)
        return getattr(player, "stop", None)

    return _rendered(start, None if until is None else float(until), None)


def _keys(event) -> dict:
    """An event's keys as the document stores them. A dict that says how long
    it sounds (``sustain``) and no ``dur`` keeps none: the written length is
    the caller's to state, and the default of an `Event` is a pattern's beat to
    the next one."""
    if isinstance(event, Event):
        return event.keys_data()
    if not isinstance(event, dict):
        return dict(event)
    keys = Event(event).keys_data()
    if "dur" not in event and event.get("sustain") is not None:
        keys.pop("dur", None)
    return keys


def _event_of(data: dict) -> Event:
    """A stored event as a free `Event`. One that states no written length is
    written as long as it sounds, which its ``dur`` says here."""
    if "dur" not in data and data.get("sustain") is not None:
        data = {**data, "dur": data["sustain"]}
    return Event(data)
