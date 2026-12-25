"""The score model: notation as data, and operations as data over it.

A **sheet** is a plain ``dict`` -- two durational structures that do not contain
each other, the metric layout (``grid``) and the content (``staves`` of voices
of items), with every duration an exact rational written ``[numerator,
denominator]``. It is data all the way: this module holds no handle, nothing has
to be freed, and composing operations creates no intermediate anybody owns.

**The logic is not here.** Every operation -- its arithmetic, its validation and
its refusals -- is `clausters_notation`, reached through the C ABI, and
this module is a shell of names that assembles the operation and hands it over.
That is not only the non-divergence rule: a **standalone host has no client
language in the process at all**, and a score it opens has to be editable there,
which is only true while the whole vocabulary lives on the Rust side. An
operation that worked because a client computed something first would be one a
standalone could not perform.

The same rule draws the line inside this file. Naming an operation is this
shell's; *resolving* one is not. ``transpose(sheet, 2, span=measures(3, 10))``
builds a payload and sends it; turning "measures 3 to 10" into a stretch of time
is arithmetic against the grid, it changes the moment a meter changes or a bar
is irregular, and it is done once, in Rust, for every client.

Three doors in and two out: `from_voice` lifts the v1 slot stream (which is what
a client's own reduction of its `Event`s and `Timeline`s produces) into a sheet,
`from_mei` reads a document the other way, `to_mei` writes a sheet out as MEI
for the engraver, `to_notes` reads it back
into what it *sounds* (under an `interpretation`, which is data and replaceable),
and `ops` lists the verbs this core knows -- the list each client is contrasted against, since operations
ride inside a payload and the binding table cannot see them.
"""

from __future__ import annotations

import json

from .. import _native
from ._abi import _MISSING, _text, _u8


def _unwrap(payload: str):
    """Read the envelope the sheet calls answer in.

    The C ABI answers ``{"ok": ...}`` or ``{"error": "..."}`` because a refusal has
    to keep its reason; Python raises instead, which is the same behaviour in
    the shape a caller expects. A refused operation changed nothing -- the sheet
    crossed by value, so the caller still holds what it sent.
    """
    envelope = json.loads(payload)
    if "error" in envelope:
        raise ValueError(envelope["error"])
    return envelope["ok"]


def _core():
    if not _native.has_notation():
        raise RuntimeError(_MISSING)
    return _native.lib()


def from_voice(voice: list, *, meter: str = "4/4", clef: str = "G2",
               key: str = "C") -> dict:
    """Lift a **voice** -- the flat slot stream, ``{"midis": [60], "ticks": 8}``
    per note or chord and ``{"ticks": 8}`` per rest -- into a sheet.

    The bridge a client crosses once. Reducing `clausters.seq` data to slots
    reads Python-native types and stays in this client; everything above the
    slot is the shared model. Ticks become exact durations and MIDI numbers
    become **spelled** pitches in the accidental world ``key`` implies -- the
    only choice a bare number leaves, and the reason the key is asked for here
    rather than at the end.

    A slot may also carry **what is written on the note**, each key optional and
    each a musical fact rather than an instruction to the engraver:
    ``articulations`` (``["stacc"]``), ``dynamic``, ``ornament``, ``grace``,
    ``stem``, ``sounding`` (how long it is held, in ticks, when no symbol says
    it), ``spelling`` (``"sharp"``/``"flat"``, against the key's own world),
    ``accidental`` (``"written"`` for a sign to be printed) and ``tie``. A slot
    carrying none of them produces exactly the item it always did, and an
    unknown key is refused rather than dropped.

    What a slot cannot say is anything that is not one note's -- a slur, a
    meter change, a title. Those are written *beside* the voice, with the verbs
    below, and the **nth slot becomes the item with id n + 1**, which is how a
    caller names its own notes to them.
    """
    raw = json.dumps(voice)
    return _unwrap(_text(_core().clausters_core_voice_to_sheet,
                         _u8(raw), len(raw.encode("utf-8")),
                         _u8(meter), len(meter.encode("utf-8")),
                         _u8(clef), len(clef.encode("utf-8")),
                         _u8(key), len(key.encode("utf-8"))))


def apply(sheet: dict, op: dict) -> dict:
    """Apply one operation to ``sheet``, returning the new sheet.

    ``op`` names the verb under ``"op"`` and carries its parameters beside it
    (``{"op": "transpose", "semitones": 2}``). The verb-shaped helpers below
    build these, and this is what they all call; reach for it directly to send
    an operation this shell has no helper for yet.

    Raises ``ValueError`` with the core's own sentence when the operation is
    refused -- a measure range that runs backwards, a parameter that is not
    readable. Nothing changes on a refusal.
    """
    a, b = json.dumps(sheet), json.dumps(op)
    return _unwrap(_text(_core().clausters_core_sheet_apply,
                         _u8(a), len(a.encode("utf-8")),
                         _u8(b), len(b.encode("utf-8"))))


def to_mei(sheet: dict) -> str:
    """Write ``sheet`` out as MEI -- what `engrave` and `Score` read.

    Raises ``ValueError`` with the emitter's reason when the model holds
    something MEI cannot be written for yet: a duration that is not an exact
    note value (a tuplet), an accidental past a double, or more than one voice.
    Each says which it is, so a caller knows whether it is wrong or early.
    """
    raw = json.dumps(sheet)
    return _unwrap(_text(_core().clausters_core_sheet_to_mei,
                         _u8(raw), len(raw.encode("utf-8"))))


def from_mei(mei: str) -> dict:
    """Read an MEI **document** into a sheet.

    The other return path, and not the one `to_notes` is: that one turns a score
    into sound, this turns a *document* into a score. A page opened from typed
    text -- ABC, MusicXML, a hand-written MEI -- is a document and nothing else
    until this reads one, which is why none of the verbs above can touch it
    before that.

    There is one input format rather than four: the engraver normalizes whatever
    it loaded to MEI, so hand it ``Score.mei()`` and every importer verovio has
    is covered.

    What the model does not hold is **what the engraver recomputes when nobody
    chose it** -- the line breaks that merely fit, the staff
    geometry -- so it is not read and is not loss. What a writer chose is held:
    the header, the barlines, the breaks, the beams. Ids written by this layer
    come back, so an item edited before a save is the same item after it; a
    document from anywhere else gets fresh ones, because an id means something
    only inside the model that minted it.

    Raises ``ValueError`` when the text is not readable XML or carries no score.
    """
    return _unwrap(_text(_core().clausters_core_mei_to_sheet,
                         _u8(mei), len(mei.encode("utf-8"))))


def interpretation() -> dict:
    """The default **reading** of a score: every number `to_notes` depends on.

    What a staccato does to a length, what ``mf`` is in amplitude, how far a
    crescendo travels, which positions in the bar are stressed. Read it, change
    what you disagree with, and pass it back to `to_notes` -- that is the whole
    of overriding an interpretation, and nothing in the core is edited to play a
    score in another style.

    It comes from Rust rather than being written here for the same reason the
    operations do: two clients each holding their own copy of the dynamics table
    play the same score at two amplitudes, and nothing compares them. It is also
    the **parity surface** for the reading, since the interpretation rides inside
    a payload and the binding table cannot see its fields.
    """
    return json.loads(_text(_core().clausters_core_interpretation))


def render_events(sheet: dict, interp: dict | None = None) -> dict:
    """Render ``sheet`` into **the data of a sequence**, one way: what
    `clausters.seq.EventSequence.from_data` reads.

    Every sounding note is an event -- a chord one event per note -- with what
    it sounds (``midinote``, ``dur``, ``sustain``, ``amp``) and what it is on
    the page, in the notation keys (``pitches``, ``value``, ``staff``,
    ``voice`` and its marks). Each voice renders on a ``channel`` of its own.
    A staff's dynamics and hairpins are a curve of its channels
    (``interp["dynamics_as"]``: ``"attack"``, ``"curve"`` or ``"both"``, the
    default; ``interp["dynamics_cc"]`` names the controller, 11), the lanes of
    a staff with several voices sharing a ``group`` in their target. What is
    no note's -- the grid, the key, the clefs, the header, the page, the
    rests, the spanners over event ids -- is the sequence's ``notation`` section.

    Nothing travels back: what a roll does to the sequence stays in it.
    `clausters.notation.Score.render_events` is this, for an open score.
    """
    a = json.dumps(sheet)
    b = json.dumps(interp if interp is not None else {})
    return _unwrap(_text(_core().clausters_core_sheet_render_events,
                         _u8(a), len(a.encode("utf-8")),
                         _u8(b), len(b.encode("utf-8"))))


def read_events(sequence, how: dict | None = None,
                interp: dict | None = None) -> dict:
    """Read **the data of a sequence** into a score -- the way back from
    `render_events` -- and answer ``{"sheet": ..., "items": [[event_id,
    item_id], ...]}``: the sheet, and which item each event became (a chord's
    events name one item).

    What the events say of their page is written as they say it -- the
    notation keys (`clausters.seq.event.NOTATION_KEYS`) and, in a sequence a
    score was rendered into, its ``notation`` section, so that one reads back
    as it was written. What they do not say is decided by ``how``, the
    transcription, every key of it optional:

    - ``meter`` (``"3/4"``): left out, the sequence's own, else 4/4. No meter
      is found in a performance.
    - ``key`` (``"Bb"``): left out, the sequence's own, else the signature
      most of its notes are in. A number is spelled by it, the spelling
      nearest the tonic on the line of fifths, or by the event's ``spelling``.
    - ``clef``: left out, the sequence's own, else chosen by each staff's
      register.
    - ``beat_unit`` (4): which written value a beat is.
    - ``division`` (16): the smallest written value an onset is snapped to,
      as its denominator.
    - ``tuplets``: the tuplets a beat may be read as, each the parts it is
      divided in -- ``[3]`` admits triplets, read in a beat whose onsets they
      fit clearly better, and ``[]`` none. Left out, the ones the notes start
      on exactly, as they do when they were written on a triplet grid; what a
      hand played has none.
    - ``voices`` (2): the most voices found on one staff. A staff is what the
      events say, else a channel -- in an MPE zone, where a channel is one
      note's, one staff for the zone -- and a note that starts under another
      goes to the next voice.
    - ``dynamics`` (``True``): whether levels are read back -- a curve of the
      staff's channel made of steps and straight ramps as dynamics and
      hairpins, else a dynamic where the level the notes state changes. A
      curve of any other shape was drawn by hand and is no hairpin.

    ``interp`` is the reading whose dynamics name a level. **The sequence is
    not changed**: what was played keeps the times that arrived, and reading
    it again with another ``how`` is all changing it takes.
    """
    a = json.dumps(sequence)
    b = json.dumps(how if how is not None else {})
    c = json.dumps(interp if interp is not None else {})
    return _unwrap(_text(_core().clausters_core_sheet_read_events,
                         _u8(a), len(a.encode("utf-8")),
                         _u8(b), len(b.encode("utf-8")),
                         _u8(c), len(c.encode("utf-8"))))


def to_notes(sheet: dict, interp: dict | None = None) -> list:
    """Read ``sheet`` into the notes it **sounds**, in time order.

    The path back out of the score, and the reason it is not a conversion: the
    symbols mean something. A staccato shortens the sound and moves no attack, a
    dynamic governs every note after it until the next one, a hairpin is a shape
    over a stretch of notes rather than a mark on any of them, and a tie is one
    sound of the summed length.

    Each note is a dict with **two lengths** -- ``dur``, what is written, and
    ``sustain``, what is heard -- in beats (a quarter is one beat by default,
    ``interp["beat_unit"]``); plus ``t``, ``pitch``, ``amp``, the ``staff`` and
    ``voice`` it was written on, and the model ``id`` it came from. The pair of
    lengths maps straight onto an `clausters.seq.event.Event`'s ``dur`` and
    ``sustain``, which is what `to_timeline` does.

    ``interp`` is the reading (`interpretation`); left out, the default. Any
    field left out of it keeps its default, so overriding one is a one-key dict.

    **The instrument is not in the notation** -- a staff does not say what plays
    it -- so the notes name their staff and the binding is made where the score
    is rendered.
    """
    a = json.dumps(sheet)
    b = json.dumps(interp if interp is not None else {})
    return _unwrap(_text(_core().clausters_core_sheet_perform,
                         _u8(a), len(a.encode("utf-8")),
                         _u8(b), len(b.encode("utf-8"))))


def ops() -> list:
    """Every operation the core knows, each naming its required and optional
    parameters.

    **The parity surface the binding table cannot provide.** Operations ride
    inside a payload through one symbol, so nothing fails when one client grows
    a verb the other lacks -- the same structural blindness that let five builder
    divergences stand. Both clients are read against this list instead.
    """
    return json.loads(_text(_core().clausters_core_sheet_ops))


def item_id(element_id: str) -> int | None:
    """Which **model item** the engraved element ``element_id`` belongs to, or
    ``None`` where it was not written from one.

    The step between a selection on the page and a verb on the model. The page
    names elements the way the emitter wrote them -- ``n7`` is the item,
    ``n7-2`` a part of it split across a barline, ``n7-p1`` one pitch of a
    chord -- and all three are item 7, which is what lets a gesture anywhere on
    a note reach the note.

    It comes from the core rather than being spelled out here, because the
    answer is the *emitter's*: a client reading the ids itself would disagree
    the first time a split or a chord was spelled differently.
    """
    raw = element_id.encode("utf-8")
    id = _core().clausters_core_item_id(_native.as_u8(raw), len(raw))
    return None if id < 0 else int(id)


# -- spans, and the verbs -----------------------------------------------------


def measures(first: int, last: int) -> dict:
    """The span of measures ``first`` to ``last``, **1-based and inclusive** --
    the numbers a reader says out loud.

    This only *names* the span. What stretch of time it covers is resolved by
    the core against the grid, because that answer changes with a meter change
    or an irregular bar and two clients computing it separately would disagree
    about which notes an edit touches.
    """
    return {"measures": [first, last]}


def transpose(sheet: dict, semitones: int, *, steps: int | None = None,
              span: dict | None = None) -> dict:
    """Move every note by an interval, keeping the spelling the interval
    implies: a major third up from C is E, not F-flat.

    ``semitones`` is the chromatic size, positive upward. ``steps`` is the
    diatonic size -- how many places the notehead moves on the staff -- and left
    out it is the ordinary reading of that many semitones (4 semitones is a
    major third, so 2 steps). Pass it to ask for the interval nobody's shorthand
    means, a diminished third over a major second.

    ``span`` limits what moves (`measures`); left out, everything moves.
    """
    op = {"op": "transpose", "semitones": semitones}
    if steps is not None:
        op["steps"] = steps
    if span is not None:
        op["span"] = span
    return apply(sheet, op)


def pitch(step: str, octave: int, alter: int = 0) -> dict:
    """A written pitch: the letter its notehead sits on, its scientific octave
    (``4`` is the octave of middle C) and how many semitones it is altered by.

    Naming a pitch, not deriving one. Spelling a MIDI number is a *rule* -- `F#`
    and `Gb` are one number and two notes -- so it happens in the core, on the
    way in through `from_voice`; a caller writing a note into a score names the
    note it means.
    """
    return {"step": step, "octave": octave, "alter": alter}


# -- the operators: what rearranges a whole score -----------------------------


def concat(sheet: dict, other: dict) -> dict:
    """``other`` after ``sheet``.

    Each voice continues the voice in the same position, with a rest filling any
    that ran short. The **grid is the first score's, continued**: when it ends on
    a barline, the second score's meters follow it, so a 4/4 section before a 3/4
    one is exactly that. When it ends mid-measure there is no barline for the
    second grid to start at, and a second score with a metric layout of its own
    is refused rather than silently re-barred.
    """
    return apply(sheet, {"op": "concat", "sheet": other})


def stack(sheet: dict, other: dict, *, as_staff: bool = False) -> dict:
    """``other`` at the same time as ``sheet``.

    ``as_staff=False`` writes its voices on the same staves -- counterpoint on one
    staff; ``as_staff=True`` appends staves below -- a second hand or instrument.
    Both are superposition; the difference is where the notes are written.

    Refused when the two grids differ: two scores cannot share a moment while
    disagreeing about where the barlines are.
    """
    return apply(sheet, {"op": "stack", "sheet": other, "as_staff": as_staff})


def repeat(sheet: dict, count: int, *, span: dict | None = None) -> dict:
    """A stretch played ``count`` times in a row -- ``2`` is one repeat, ``1``
    changes nothing.

    The copies go where the original is, pushing what follows later, and the grid
    grows by as many measures as the stretch spans. ``count=0`` is refused: that
    is a deletion, and it has its own verb.
    """
    return apply(sheet, _span_op({"op": "repeat", "count": count}, span))


def retrograde(sheet: dict, *, span: dict | None = None) -> dict:
    """The span's items in reverse order, voice by voice.

    The durations come back mirrored, so the stretch lasts exactly as long as it
    did and the grid is untouched. A tie travels with the pair it joined.
    """
    return apply(sheet, _span_op({"op": "retrograde"}, span))


def invert(sheet: dict, *, axis: dict | None = None,
           span: dict | None = None) -> dict:
    """Mirror the span's pitches about ``axis`` (`pitch`).

    Exact in both dimensions the model keeps apart: the notehead reflects across
    the axis on the staff and the sound reflects across it in semitones, with the
    accidental taking up what is left -- which is what an inversion written by
    hand looks like. Without an axis, the line turns about its own first note.
    """
    return apply(sheet, _span_op({"op": "invert", **({"axis": axis} if axis else {})}, span))


def stretch(sheet: dict, factor, *, span: dict | None = None) -> dict:
    """Multiply the span's written values. Augmentation is ``(2, 1)``, diminution
    ``(1, 2)``, and anything else is the same operation at another ratio.

    **The grid does not move**, which is the point: the phrase is re-barred
    against the barlines it already had, tying across them where a value now
    overruns one.
    """
    num, den = factor if isinstance(factor, (tuple, list)) else (factor, 1)
    return apply(sheet, _span_op({"op": "stretch", "factor": [num, den]}, span))


# -- the operators: what rearranges the metric layout --------------------------


def set_meter(sheet: dict, measure: int, count: int, unit: int) -> dict:
    """Put ``count``/``unit`` in force from ``measure`` (counting from 1).

    The grid alone changes: the same notes fall in different measures afterwards,
    which is what changing the meter of a score means.
    """
    return apply(sheet, {"op": "set_meter", "measure": measure,
                         "count": count, "unit": unit})


def insert_measures(sheet: dict, at: int, count: int) -> dict:
    """Open ``count`` empty measures before measure ``at``.

    Time is added, so both structures move: a rest of the new measures' length is
    written in, and every meter after the cut slides along with the music.
    """
    return apply(sheet, {"op": "insert_measures", "at": at, "count": count})


def remove_measures(sheet: dict, first: int, last: int) -> dict:
    """Take measures ``first`` to ``last`` out, with whatever was written in
    them. The other half of `insert_measures`, and the same rule."""
    return apply(sheet, {"op": "remove_measures", "first": first, "last": last})


# -- the edit verbs: what a hand does to one item ------------------------------


def insert(sheet: dict, dur, *, after: int | None = None, pitches: list | None = None,
           position: int | None = None, staff: int = 0, voice: int = 0) -> dict:
    """Write a new note, chord or rest into a voice.

    ``after`` names the item it follows (by id) and puts it in that item's own
    voice; without one it goes first, on ``staff``/``voice``. No ``pitches`` and
    no ``position`` is a rest. Everything after it moves later by ``dur``:
    writing a note into finished music adds time.

    ``position`` is a place on the staff -- whole diatonic steps from its **top
    line**, positive upward -- which is what a press on the page reports during
    note entry, since a renderer can measure a place and not a pitch. Given, the
    pitch is worked out from that staff's clef and the key, so clicking the
    middle line in E flat writes a B flat and no client has to know how to read
    a C clef. ``pitches`` wins where both are given.
    """
    num, den = dur if isinstance(dur, (tuple, list)) else (dur, 1)
    op = {"op": "insert", "dur": [num, den], "pitches": pitches or [],
          "staff": staff, "voice": voice}
    if after is not None:
        op["after"] = after
    if position is not None:
        op["position"] = position
    return apply(sheet, op)


def _whole(value) -> list:
    """A length in whole notes as the wire writes it: ``(num, den)``, or a
    whole number."""
    num, den = value if isinstance(value, (tuple, list)) else (value, 1)
    return [num, den]


def enter(sheet: dict, dur, *, at=None, item: int | None = None,
          pitches: list | None = None, position: int | None = None, staff: int = 0,
          voice: int = 0, chord: bool = False) -> dict:
    """Write a note, chord or rest over a stretch of one voice, as note entry
    does: ``dur`` from ``at`` in ``voice`` on ``staff`` becomes the new item,
    and **nothing else moves** -- not `insert`, which adds time.

    ``at`` is whole notes from the start, as ``(num, den)`` or a whole number;
    without it, ``item`` names the item whose time it starts at -- what a
    press on the page reports during note entry, the element whose column it
    fell in -- and with neither it is the start. What the stretch covered
    goes: a note it starts inside keeps the part before it, one it ends inside
    leaves a rest for the part after, a voice that ends before ``at`` is
    padded with a rest, and a voice the staff does not have yet is made --
    which is how a second voice is written. No ``pitches`` and no ``position``
    is a rest; ``position`` is a place on the staff, as for `insert`.

    With ``chord``, the one pitch joins the note that starts there instead,
    and nothing else changes; refused where no note starts there.

    ``dur`` is what the value lasts where it starts -- ``(1, 12)`` for an
    eighth of a triplet -- and it is distributed over what follows: past the
    end of a `tuplet` it goes on as a tied item, in the proportion there. What
    passes the end of the last measure is not written, and no measure is
    added: `insert_measures` is what adds one.
    """
    op = {"op": "enter", "dur": _whole(dur), "pitches": pitches or [],
          "staff": staff, "voice": voice, "chord": chord}
    if at is not None:
        op["at"] = _whole(at)
    if item is not None:
        op["item"] = item
    if position is not None:
        op["position"] = position
    return apply(sheet, op)


def tuplet(sheet: dict, id: int, num: int, numbase: int | None = None) -> dict:
    """Divide an item into ``num`` equal values in its own time: a tuplet as
    long as the item was, whose first value is the item and whose others are
    rests, to be written over with `enter`. Nothing after it moves.

    ``numbase`` is how many of the values it is in the time of, chosen as
    notation does without one: three in the time of two, five and seven in that
    of four. An item of a tuplet divided is a tuplet inside it, to any depth.
    ``remove_spanner(sheet, "tuplet", first, last)`` takes one away.
    """
    op = {"op": "tuplet", "id": id, "num": num}
    if numbase is not None:
        op["numbase"] = numbase
    return apply(sheet, op)


def excerpt(sheet: dict, ids: list) -> dict:
    """The passage the items ``ids`` are, as a sheet of its own: the stretch
    from the first to the last on the staves and in the voices they are in, a
    rest where one between them is not named, and a tuplet whole. What a copy
    takes, and `paste` writes.
    """
    return apply(sheet, {"op": "excerpt", "ids": list(ids)})


def paste(sheet: dict, passage: dict, *, at=None, item: int | None = None,
          staff: int = 0, voice: int = 0) -> dict:
    """Write ``passage`` (a sheet, as `excerpt` gives one) over the score: what
    it covers is replaced by its notes, its values and its marks, and
    **nothing else moves** -- not `concat`, which adds time. A `tuplet` under
    it goes whole, and a paste inside one starts where the tuplet does.

    ``at`` is whole notes from the start, without it ``item`` names the item
    whose time it starts at, and with neither it is the start. ``staff`` takes
    its top one; a passage of one line goes in ``voice``, and one of several
    keeps the voices it was taken from. What there is no room for, past the
    last measure or under the last staff, is left out.
    """
    op = {"op": "paste", "sheet": passage, "staff": staff, "voice": voice}
    if at is not None:
        op["at"] = _whole(at)
    if item is not None:
        op["item"] = item
    return apply(sheet, op)


def delete(sheet: dict, id: int) -> dict:
    """Take an item out; everything after it moves earlier by its value.

    Not `silence` -- that leaves a rest and nothing moves. Confusing the two is
    how a score comes out shorter than it was with no obvious sign of where.
    """
    return apply(sheet, {"op": "delete", "id": id})


def silence(sheet: dict, id: int) -> dict:
    """Turn an item into a rest of the same length. Nothing moves, and it is
    still the same item, so an id kept for it still names it."""
    return apply(sheet, {"op": "silence", "id": id})


def set_dur(sheet: dict, id: int, dur) -> dict:
    """Give an item a different length, ``dur`` being what it lasts where it
    is: `set_values` of one item."""
    return apply(sheet, {"op": "set_dur", "id": id, "dur": _whole(dur)})


def set_values(sheet: dict, values) -> dict:
    """Give items other written values, each written again where it is, as
    `enter` does: a longer one takes the place of what follows, up to the end
    of the last measure, a shorter one leaves a rest, and nothing else moves.

    ``values`` is ``(id, value)`` pairs, a value being as it is written:
    ``(1, 8)`` for an eighth of a triplet. Of several, each starts where it
    did, or where the one before it now ends when that is later. What moves the
    rest of the music along is `stretch`."""
    return apply(sheet, {"op": "set_values",
                         "values": [[id, _whole(value)] for id, value in values]})


def set_pitches(sheet: dict, id: int, pitches: list) -> dict:
    """Give an item different pitches -- one for a note, several for a chord, none
    to make it a rest. The value and the id are kept, so this is the same item
    newly spelled rather than a replacement."""
    return apply(sheet, {"op": "set_pitches", "id": id, "pitches": pitches})


def tie(sheet: dict, id: int, tied: bool = True) -> dict:
    """Tie an item into the one after it, or untie it.

    This is the tie you *write* -- the note goes on sounding through the next
    item. The ties added where a value crosses a barline are made when the page
    is written and are never stored, so the two compose.
    """
    return apply(sheet, {"op": "tie", "id": id, "tied": tied})


def to_voice(sheet: dict, ids: list, voice: int) -> dict:
    """Move items to another voice on their staff, leaving rests where they were.

    How two lines written as one come apart: the items keep their ids and their
    place in time, and a rest holds each gap open, so nothing around either line
    moves. Refused when the items are not all in one voice.
    """
    return apply(sheet, {"op": "to_voice", "ids": ids, "voice": voice})


def _span_op(op: dict, span: dict | None) -> dict:
    if span is not None:
        op["span"] = span
    return op


def marks(*, articulations: list | None = None, dynamic: str | None = None,
          ornament: str | None = None, fermata: bool = False,
          grace: str | None = None, stem: str | None = None,
          sounding=None) -> dict:
    """What a note carries beyond its pitch and value.

    ``articulations`` are MEI's names (``"stacc"``, ``"acc"``, ``"ten"``,
    ``"marc"``); ``dynamic`` is written under the staff at this note
    (``"pp"``...``"ff"``); ``ornament`` is ``"trill"``, ``"mordent"`` or
    ``"turn"``; ``fermata`` holds it, beside whatever ornament it has (an
    ``ornament`` of ``"fermata"`` is read as the fermata); ``grace`` makes it a
    grace note (``"acc"`` for an
    acciaccatura, ``"unacc"`` for an appoggiatura); ``stem`` forces ``"up"`` or
    ``"down"``; ``sounding`` is how long it **sounds** when that is not how long
    it is written -- a staccato quarter that sounds an eighth carries both, and
    the two are kept apart because a page that shortened the written value would
    be a different rhythm.

    Every one of them is a fact about the note, not an instruction to the
    engraver, which is what lets a player read them back.
    """
    out: dict = {}
    if articulations:
        out["articulations"] = articulations
    for key, value in (("dynamic", dynamic), ("ornament", ornament),
                       ("grace", grace), ("stem", stem)):
        if value is not None:
            out[key] = value
    if fermata:
        out["fermata"] = True
    if sounding is not None:
        num, den = sounding if isinstance(sounding, (tuple, list)) else (sounding, 1)
        out["sounding"] = [num, den]
    return out


def set_marks(sheet: dict, id: int, marks: dict) -> dict:
    """Give an item the marks it carries (`marks`).

    It **replaces** rather than merges: reading the marks, changing one and
    sending them back is two calls and no ambiguity, where a merge would leave
    no way to remove a mark at all. Refused on a rest, which has nothing to
    articulate.
    """
    return apply(sheet, {"op": "set_marks", "id": id, "marks": marks})


def add_spanner(sheet: dict, kind: str, from_id: int, to_id: int,
                join: "bool | None" = None) -> dict:
    """Write something between two notes: ``"slur"``, ``"crescendo"`` or
    ``"diminuendo"``.

    It cannot go on an item because it has two ends, so it goes on the sheet
    beside the staves. Adding the same one twice changes nothing; naming an item
    that is not there is refused, because a hairpin that never appears with no
    reason given is worse than an error. A slur's ``join`` says whether its
    notes sound as one line with no new attack (``True``) or each attacked
    (``False``); given again, it changes the slur already there.
    """
    op = {"op": "add_spanner", "kind": kind, "from": from_id, "to": to_id}
    if join is not None:
        op["join"] = bool(join)
    return apply(sheet, op)


def remove_spanner(sheet: dict, kind: str, from_id: int, to_id: int) -> dict:
    """Take back what `add_spanner` wrote. Removing one that is not there
    changes nothing rather than refusing, since the state asked for holds."""
    return apply(sheet, {"op": "remove_spanner", "kind": kind,
                         "from": from_id, "to": to_id})


def header(*, title: str = "", subtitle: str = "", composer: str = "",
           lyricist: str = "", arranger: str = "", translator: str = "",
           copyright: str = "", notes=(), places: "dict | None" = None) -> dict:
    """What is written on the page around the music, for `set_header`.

    Every field is optional because most of them are most of the time: a score
    built by operating on a motif is untitled until somebody names it, and that
    is a state rather than something missing. ``notes`` are the footnotes, one
    line each.

    Each field is written where the printed page puts it -- the title centred
    with its subtitle under it, the lyricist and the translator on the left,
    the composer and the arranger on the right, the copyright centred at the
    foot of the first page, the footnotes at the foot on the left. ``places``
    moves the ones named: ``{"composer": {"region": "head", "halign": "left",
    "valign": "bottom", "pages": "all"}}`` -- a region (``head``, ``foot``), a
    cell of its three by three (``left``/``center``/``right``,
    ``top``/``middle``/``bottom``) and the pages (``first``, ``all``);
    ``"note"`` names every footnote.
    """
    out = {}
    for key, value in (("title", title), ("subtitle", subtitle),
                       ("composer", composer), ("lyricist", lyricist),
                       ("arranger", arranger), ("translator", translator),
                       ("copyright", copyright)):
        if value:
            out[key] = value
    if notes:
        out["notes"] = [str(note) for note in notes]
    if places:
        out["places"] = dict(places)
    return out


def move_steps(sheet: dict, id: int, steps: int, pitch: int | None = None) -> dict:
    """Move an item along the staff by ``steps`` **diatonic** places, up when
    positive -- what dragging a note on the page is.

    The arrival takes the **key signature's** alteration for the letter it lands
    on, which is what reading in a key means: dragging a note onto a B in E flat
    gives a B flat, and nobody has to say so. That is the difference between
    this and `transpose`, which moves by a named *interval* and keeps the
    alteration the arithmetic implies.

    A chord moves whole, or only its pitch ``pitch`` -- its place among the
    item's pitches, from 0 -- where one is named. Refused on a rest, which has
    no pitch to move.
    """
    op: dict = {"op": "move_steps", "id": id, "steps": steps}
    if pitch is not None:
        op["pitch"] = int(pitch)
    return apply(sheet, op)


def set_header(sheet: dict, header: dict) -> dict:
    """Write what is above the music (`header`).

    It **replaces** rather than merges, as `set_marks` does: with a merge there
    would be no way to clear a field at all, since an omitted one and an emptied
    one look identical on the wire.
    """
    return apply(sheet, {"op": "set_header", "header": header})


def set_page(sheet: dict, page: "dict | None") -> dict:
    """Lay the score out on ``page`` -- ``{"width", "height", "margins",
    "staff"}``: the paper as it is turned and the margins (top, right, bottom,
    left) in tenths of a millimetre, and the height of a five-line staff in
    hundredths -- or on nothing anybody chose, with ``None``.

    A4 upright is ``{"width": 2100, "height": 2970}``; left out, the margins are
    half an inch and the staff 7.2 mm. The setup is the document's: it is
    written into the MEI and read back. A page the engraver could not take (a
    staff under 3.6 mm, margins that leave nothing) is refused.
    """
    return apply(sheet, {"op": "set_page", "page": page})


def set_barline(sheet: dict, measure: int, kind: str) -> dict:
    """Give ``measure`` (1-based) a right barline -- ``"end"``, ``"rptend"``,
    ``"rptboth"``, ``"dbl"``, ``"invis"`` -- or open a repeat at it,
    ``"rptstart"`` (its left barline, so a repeat can open the score); or
    ``"single"``, which takes the overrides back rather than storing one
    saying "ordinary".

    A repeat barline is **played** as it is drawn: the interpreter goes back
    to where the repeat opens, once, and takes the endings by their pass.
    Writing the passage out twice is `repeat`.
    """
    return apply(sheet, {"op": "set_barline", "measure": measure, "kind": kind})


def set_break(sheet: dict, measure: int, kind: str) -> dict:
    """Break the ``"system"`` or the ``"page"`` before ``measure`` (1-based);
    ``"none"`` takes it back.

    This is layout, and it is an edit for the same reason a forced stem is one:
    the engraver breaks lines wherever they fit, and a break somebody *chose* is
    a statement about the page that no recomputation recovers.
    """
    return apply(sheet, {"op": "set_break", "measure": measure, "kind": kind})


def set_key(sheet: dict, measure: int, key: str) -> dict:
    """Change the key from ``measure`` (1-based) on to ``key``, a tonic name
    (``"D"``, ``"Bb"``); at measure 1 it is the score's own key, and ``"none"``
    takes a change back."""
    return apply(sheet, {"op": "set_key", "measure": measure, "key": key})


def set_clef(sheet: dict, at, clef: str, *, staff: int = 0) -> dict:
    """Change the clef of ``staff`` at ``at`` -- whole notes from the start,
    as ``(num, den)`` or a whole number -- to ``clef`` (``"G2"``, ``"F4"``,
    ``"C3"``); at the start it is the staff's own, and ``"none"`` takes a
    change back."""
    num, den = at if isinstance(at, (tuple, list)) else (at, 1)
    return apply(sheet, {"op": "set_clef", "staff": staff, "at": [num, den], "clef": clef})


def set_ending(sheet: dict, first: int, last: int, label: str = "") -> dict:
    """Mark measures ``first`` to ``last`` (1-based) as an ending played in
    the passes ``label`` names (``"1"``, ``"2"``, ``"1, 2"``); an empty label
    takes back the endings over them. The performance plays it out."""
    return apply(sheet, {"op": "set_ending", "first": first, "last": last, "label": label})


def set_mark(sheet: dict, measure: int, kind: str) -> dict:
    """Put a navigation mark on ``measure`` (1-based): ``"segno"``, ``"coda"``,
    ``"fine"``, ``"dacapo"``, ``"dalsegno"`` or ``"tocoda"``; ``"none"`` takes
    its marks away. The performance plays the jumps out."""
    return apply(sheet, {"op": "set_mark", "measure": measure, "kind": kind})


def set_repeat(sheet: dict, measure: int, on: bool = True) -> dict:
    """Write ``measure`` (1-based) as a repeat of the one before: what that one
    holds is written into it again and it is drawn as the measure-repeat sign.
    Off, it keeps what it holds and is drawn as itself."""
    return apply(sheet, {"op": "set_repeat", "measure": measure, "on": on})


def beam(sheet: dict, ids: list, how: str = "join") -> dict:
    """Beam the notes ``ids`` otherwise than their measure does: ``"join"``, one
    beam from the first to the last; ``"break"``, a beam that starts at each;
    ``"none"``, each with its flag; ``"meter"``, as the measure gives them again.

    Every edit writes the beams the groups of a measure give (`set_beam_groups`)
    and leaves a group where this wrote others as it is.
    """
    return apply(sheet, {"op": "beam", "ids": list(ids), "how": how})


def set_beam_groups(sheet: dict, measure: int, groups: "list | None" = None) -> dict:
    """Say the groups the measures are beamed by from ``measure`` (1-based) on,
    until the next that says others or changes the meter: their lengths in
    order, each a fraction of a whole note (``[3, 8]``), over again where they do
    not fill the measure; an empty list for every note loose; ``None`` for what
    the meter gives, which is a quarter each, or threes and then twos in a meter
    counted in eighths."""
    op: dict = {"op": "set_beam_groups", "measure": measure}
    if groups is not None:
        op["groups"] = [list(group) for group in groups]
    return apply(sheet, op)


def set_multirests(sheet: dict, on: bool = True) -> dict:
    """Draw runs of empty measures as one numbered rest each, as a part shows
    them -- or each as itself."""
    return apply(sheet, {"op": "set_multirests", "on": on})


def set_staff(sheet: dict, staff: int = 0, *, lines: int | None = None,
              label: str | None = None, abbr: str | None = None,
              transpose: int | None = None) -> dict:
    """Say what ``staff`` is: how many ``lines`` it has (``1`` for a percussion
    line, ``5`` the ordinary), what it is called (``label``, and ``abbr`` after
    the first system), and how many semitones it sounds from what it writes
    (``transpose``: ``-2`` for a clarinet in B flat). What is left out stays."""
    op: dict = {"op": "set_staff", "staff": staff}
    for key, value in (("lines", lines), ("label", label), ("abbr", abbr),
                       ("transpose", transpose)):
        if value is not None:
            op[key] = value
    return apply(sheet, op)


def set_groups(sheet: dict, groups: list) -> dict:
    """Group the staves, whole: each group a ``{"first", "last", "symbol"}``
    -- staves from zero, joined by a ``"brace"``, a ``"bracket"`` or a
    ``"line"`` -- and, where the group is one instrument, its name
    ``"label"`` and short name ``"abbr"``. None is the default, a brace over
    several staves."""
    return apply(sheet, {"op": "set_groups", "groups": list(groups)})


def add_control(sheet: dict, kind: str, on: int, text: str = "", *,
                bpm: float | None = None) -> dict:
    """Write a tempo mark (``"tempo"``, with its speed ``bpm`` in quarter notes
    a minute), a direction (``"dir"``) or a rehearsal mark (``"reh"``) at the
    item ``on``, which may be a rest. It replaces one of its kind there. A
    tempo mark is the tempo the score is played at from where it is heard."""
    op: dict = {"op": "add_control", "kind": kind, "on": on, "text": text}
    if bpm is not None:
        op["bpm"] = bpm
    return apply(sheet, op)


def remove_control(sheet: dict, kind: str, on: int) -> dict:
    """Take back what `add_control` wrote at ``on``."""
    return apply(sheet, {"op": "remove_control", "kind": kind, "on": on})
