"""An event sequence: events as concrete data, held by the document, each with
an identity of its own. The handle edits the Rust structure in place, and a
script reads and writes it through objects -- a `SeqEvent` per event, an
`Automation` per curve -- that these tests read back.

The web client's `tests/sequence.test.ts` is the same suite; keep them reading
alike.
"""

import pytest

from clausters.base import OscScore, TempoMap
from clausters.base._osclib import message
from clausters.seq import Event, EventSequence, OscItem


def _sequence():
    return EventSequence([(0.0, Event(midinote=60)), (1.0, Event(midinote=62)),
                          (2.0, Event(midinote=64))])


def test_events_are_held_in_beat_order():
    seq = EventSequence([(2.0, Event(midinote=64)), (0.0, Event(midinote=60))])
    assert len(seq) == 2
    assert [(beat, event.midinote()) for beat, event in seq] == [(0.0, 60), (2.0, 64)]
    assert [event.at for event in seq.events] == [0.0, 2.0]


def test_removing_an_event_leaves_its_neighbours_theirs():
    seq = _sequence()
    first, second, third = seq.events
    first.remove()
    second.at = 3.0
    assert second.at == 3.0 and second["midinote"] == 62
    assert third["midinote"] == 64 and list(seq.events) == [third, second]
    assert first.sequence is None
    with pytest.raises(ValueError, match="no longer holds"):
        first.at = 1.0


def test_an_add_answers_the_event_it_made():
    seq = _sequence()
    added = seq.events.add(5.0, {"midinote": 70})
    assert added is seq.events[-1] and added.at == 5.0 and added["midinote"] == 70
    again = seq.events.add(5.0, added)               # its keys, copied
    assert again is not added and seq.events.at(5.0) == [added, again]


def test_a_key_is_written_with_its_familys_coherence():
    seq = EventSequence([(0.0, Event(freq=440.0, midinote=69))])
    event, = seq.events
    event["midinote"] = 72
    assert event.event.freq() == pytest.approx(523.2511306)


def test_the_tempo_map_travels_with_the_events():
    seq = EventSequence([(0.0, {"midinote": 60, "sustain": 2.0})], tempo_map=TempoMap(2.0))
    assert seq.tempo_map.secs_at(4.0) == pytest.approx(2.0)
    seq.tempo_map = None
    assert seq.tempo_map is None
    assert seq.duration() == 2.0


def test_the_data_round_trips_ids_and_all():
    seq = _sequence()
    back = EventSequence.from_data(seq.data())
    assert back.data() == seq.data()
    assert EventSequence.from_data([{"at": 1.0, "data": {"midinote": 60}}]).events[0].at == 1.0


def test_the_events_are_objects_and_one_event_is_one_object():
    seq = EventSequence([(0.0, Event(midinote=60)), (1.0, Event(midinote=62)),
                         (1.0, Event(midinote=64)), (3.0, Event(midinote=67))])
    first = seq.events[0]
    assert first is seq.events[0] is next(iter(seq.events)), "the identity map"
    assert first.at == 0.0 and first["midinote"] == 60 and "midinote" in first
    assert first.event["midinote"] == 60 and isinstance(first.event, Event)
    assert [e["midinote"] for e in seq.events.at(1.0)] == [62, 64]
    assert [e["midinote"] for e in seq.events.range(0.5, 3.0)] == [62, 64], "half-open"
    assert seq.events[-1]["midinote"] == 67 and len(seq.events) == 4
    assert seq.events[:2] == [first, seq.events[1]] and seq.events[:2][0] is first, \
        "a slice is a list of the same objects"
    assert {first: "a key"}[seq.events[0]] == "a key"


def test_a_read_sees_what_the_sequence_holds_now():
    seq = _sequence()
    second = seq.events[1]
    seq._apply({"intent": "move", "id": 2, "at": 5.0})   # as a hand on the roll
    assert second.at == 5.0 and seq.events[-1] is second
    seq._apply({"intent": "remove", "id": 2})
    assert second.sequence is None
    with pytest.raises(ValueError, match="no longer holds"):
        _ = second.at


def test_the_curves_read_as_automation_with_their_holder():
    seq = _sequence()
    seq._apply({"intent": "automation", "automation": {
        "id": 0, "target": {"cc": 74}, "name": "brightness",
        "points": [{"at": 0.0, "value": 0.0}, {"at": 2.0, "value": 127.0}]}})
    seq._apply({"intent": "eventautomation", "id": 1, "automation": {
        "id": 0, "target": {"bend": True}, "points": [{"at": 0.0, "value": 1.0}]}})
    brightness, = seq.automation
    assert brightness.name == "brightness" and brightness.target == {"cc": 74}
    assert brightness.to_points()[:2] == [0.0, 0.0] and brightness.held
    bend = seq.events[0].automation[0]
    assert bend is seq.events[0].automation[0]
    assert bend.target == {"bend": True} and len(seq.events[1].automation) == 0


def test_a_history_asked_for_records_the_scripts_changes_and_brings_objects_back():
    seq = _sequence()
    first, second, third = seq.events
    history = seq.history
    first.at = 0.5
    added = seq.events.add(3.0, {"midinote": 70})
    assert history.undo_label == "add an event" and history.can_undo
    assert history.undo() and added.sequence is None and len(seq) == 3
    assert history.redo() and added.sequence is seq and seq.events[-1] is added, \
        "a redone add brings back the same event, and the same object"
    second.remove()
    assert history.undo() and second.sequence is seq and second["midinote"] == 62
    curve = seq.automation.add({"cc": 1}, [(0.0, 0.0)])
    assert history.undo() and not curve.held
    assert history.redo() and curve.held and curve is seq.automation[0]


def test_a_block_is_one_entry_and_nests():
    seq = _sequence()
    with seq.history("humanize"):
        for event in seq.events:
            event["velocity"] = 90
            with seq.history("inner"):
                event.at += 0.25
    assert seq.history.undo_label == "humanize"
    assert [event.at for event in seq.events] == [0.25, 1.25, 2.25]
    assert seq.history.undo() is True
    assert [event.at for event in seq.events] == [0.0, 1.0, 2.0]
    assert seq.events[0].get("velocity") is None and not seq.history.can_undo


def test_a_refused_edit_says_why():
    seq = _sequence()
    seq.set_midi("1.0")
    with pytest.raises(ValueError, match="MIDI 1.0"):
        seq.events[0].automation.add({"bend": True}, [(0.0, 0.0)])


def test_a_note_holds_a_written_length_only_where_one_was_written():
    seq = EventSequence([(0.0, {"midinote": 60, "sustain": 0.5}),
                         (1.0, {"midinote": 62, "sustain": 0.5, "dur": 1.0}),
                         (2.0, {"midinote": 64})])
    assert [e.get("dur") for e in seq.events] == [None, 1.0, 1.0]
    # read as a free event it is written as long as it sounds
    assert [e["dur"] for _, e in seq] == [0.5, 1.0, 1.0]
    assert seq.to_rows("dur") == [(0.5,), (1.0,), (1.0,)]
    # and a copy of it states no more than it did
    assert "dur" not in seq.events.add(3.0, seq.events[0])
    # a MIDI file says how long a note sounds, and no written length
    back = EventSequence.from_smf(seq.to_smf(ppq=96))
    assert all("dur" not in e for e in back.events)


def test_a_sequence_goes_to_a_midi_file_and_back():
    seq = EventSequence([(0.0, Event(midinote=60, velocity=100, sustain=1.0)),
                         (1.5, Event(midinote=64, velocity=80, sustain=0.5, channel=2))],
                        tempo_map=TempoMap(4.0))
    data = seq.to_smf(ppq=96)
    assert data[:4] == b"MThd"
    back = EventSequence.from_smf(data)
    assert [(beat, e["midinote"], e["velocity"], e["sustain"], e.get("channel"))
            for beat, e in back] == [(0.0, 60, 100, 1.0, None), (1.5, 64, 80, 0.5, 2)]
    assert back.tempo_map.secs_at(4.0) == pytest.approx(1.0)
    with pytest.raises(ValueError, match="not a MIDI file"):
        EventSequence.from_smf(b"nope")


def test_a_sequence_names_instants_its_midi_file_keeps():
    seq = EventSequence([(0.0, Event(midinote=60, sustain=1.0))])
    seq.markers = [(2.0, "verse", "#ff0000"), (0.5, None)]
    assert seq.markers == [(0.5, None, None), (2.0, "verse", "#ff0000")]
    # a MIDI file keeps no colour
    back = EventSequence.from_smf(seq.to_smf(ppq=96))
    assert back.markers == [(0.5, None, None), (2.0, "verse", None)]
    with pytest.raises(ValueError, match="from 0 on"):
        seq.markers = [(-1.0, "before")]


def test_a_sequence_is_counted_by_its_meters():
    seq = EventSequence([(0.0, Event(midinote=60, sustain=1.0))])
    assert seq.meters == []
    seq.meters = [(2, 7, 8), (0, 3, 4)]
    assert seq.meters == [(0, 3, 4), (2, 7, 8)]
    # and a file of it has them
    assert EventSequence.from_smf(seq.to_smf()).meters == seq.meters
    # with the key it is written in
    seq.reading = {"key": "Eb"}
    for back in (EventSequence.from_smf(seq.to_smf()), EventSequence.from_clip(seq.to_clip())):
        assert back.data()["notation"]["key"] == "Eb"
    assert EventSequence.from_clip(seq.to_clip()).meters == seq.meters
    with pytest.raises(ValueError, match="note value"):
        seq.meters = [(0, 4, 5)]
    seq.meters = []
    assert seq.meters == []


def test_a_timeline_renders_into_the_events_it_plays():
    from clausters.seq import OscItem, pbind, pseq, Timeline

    child = Timeline([(0.0, Event(midinote=72, dur=1.0, legato=1.0))], tempo=4.0)
    tl = Timeline([(0.0, Event(degree=0, dur=1.0, legato=0.5)),
                   (1.0, pbind(midinote=pseq([62, 64]), dur=0.5)),
                   (2.0, OscItem("/cue", 1)),
                   (3.0, child)], tempo=2.0)
    seq = tl.render_events()
    got = [(beat, e.get("type", "note"), e.get("midinote"), e.get("addr")) for beat, e in seq]
    assert got == [(0.0, "note", 60.0, None), (1.0, "note", 62, None),
                   (1.5, "note", 64, None), (2.0, "osc", None, "/cue"),
                   (3.0, "note", 72, None)]
    # The child's note lasts one of its beats: half a beat of the parent's.
    assert seq.events[-1]["sustain"] == pytest.approx(0.5)
    assert seq.tempo_map.secs_at(2.0) == pytest.approx(1.0), "the timeline's map rides along"
    assert tl.render_events(until=1.2).__len__() == 2


def test_a_pattern_renders_into_the_events_it_plays():
    from clausters.seq import pbind, pn, pseq

    seq = pbind(degree=pseq([0, 2, 4]), dur=0.5).render_events()
    assert [(beat, e["degree"]) for beat, e in seq] == [(0.0, 0), (0.5, 2), (1.0, 4)]
    assert len(pbind(degree=pn(0)).render_events(until=3.5)) == 4


def test_a_score_reads_into_a_sequence_and_a_sequence_engraves():
    from clausters import notation
    from clausters.seq import OscItem

    seq = EventSequence([(0.0, Event(midinote=60, dur=1.0)), (1.0, Event(midinote=64, dur=1.0)),
                         (1.5, OscItem("/cue"))])
    sheet = notation.sheet_from_timeline(seq)
    back = notation.to_sequence(sheet)
    assert [(beat, e["midinote"], e["dur"]) for beat, e in back] == [(0.0, 60, 1.0),
                                                                      (1.0, 64, 1.0)], \
        "the osc event has no pitch, so no note on the page"


def test_a_sequence_curve_and_a_notes_curve_are_curves_the_sequence_holds():
    seq = _sequence()
    first = seq.events[0]
    curve = seq.automation.add({"cc": 74}, [(0.0, 0.0), (2.0, 127.0)], name="brightness")
    bend = first.automation.add({"bend": True}, [(0.0, 0.0), (0.5, 1.0)])
    assert list(seq.automation) == [curve] and list(first.automation) == [bend]
    assert (curve.name, len(curve.points)) == ("brightness", 2)
    curve.points = [(0.0, 10.0), (4.0, 20.0)]               # written back whole
    assert seq.data()["automation"][0]["points"][1] == {"at": 4.0, "value": 20.0}
    assert curve is seq.automation[0], "it keeps its id, so it is the same object"
    bend.remove()
    curve.remove()
    assert not curve.held and len(seq.automation) == 0 and len(first.automation) == 0


def test_a_free_curve_becomes_the_view_once_added():
    from clausters.document import Automation

    level = Automation({"control": "amp"}, [(0.0, 0.1), (4.0, 0.5)], name="level")
    assert not level.held and level.id == 0
    assert _sequence().automation.add(level) is level and level.held
    level.name = "loudness"
    assert level.write()["name"] == "loudness" and level.id != 0
    with pytest.raises(ValueError, match="held already"):
        _sequence().automation.add(level)


def test_a_midi_spec_admits_the_curves_it_can_say():
    seq = _sequence()
    first = seq.events[0]
    assert seq.midi is None, "a sequence for the server"
    seq.set_midi("1.0")
    assert seq.midi == "1.0"
    first.automation.add({"pressure": True}, [(0.0, 0.5)])
    with pytest.raises(ValueError, match="MIDI 1.0"):
        first.automation.add({"bend": True}, [(0.0, 0.0)])
    seq.set_midi("mpe", members=7)
    assert seq.midi == "mpe"
    assert seq.data()["midi"] == {"mpe": {"upper": False, "members": 7}}
    first.automation.add({"bend": True}, [(0.0, 0.0)])
    with pytest.raises(ValueError, match="bend"):
        seq.set_midi("1.0")
    seq.set_midi(None)
    assert seq.midi is None


def test_a_sequence_states_its_parts_or_reads_one_per_staff():
    seq = EventSequence([(0.0, Event(midinote=72, channel=0)),
                         (0.0, Event(midinote=48, channel=1))])
    assert not seq.parts_stated
    assert seq.parts == [{"channels": [0]}, {"channels": [1]}]
    assert "parts" not in seq.data(), "derived parts are not written"
    seq.parts = [{"name": "Piano", "staves": 2, "channels": [0, 1]}]
    assert seq.parts_stated
    assert seq.parts == [{"name": "Piano", "staves": 2, "channels": [0, 1]}]
    with pytest.raises(ValueError, match="channel 1"):
        seq.parts = [{"channels": [1]}, {"channels": [1]}]
    seq.parts = []
    assert not seq.parts_stated


def test_a_sequence_keeps_the_reading_it_is_read_with():
    seq = _sequence()
    assert seq.reading is None
    seq.reading = {"meter": "3/4", "division": 8}
    assert seq.reading == {"meter": "3/4", "division": 8}
    assert seq.data()["notation"] == {"reading": {"meter": "3/4", "division": 8}}
    with pytest.raises(ValueError, match="reading"):
        seq.reading = {"division": "sixteen"}
    seq.reading = None
    assert seq.reading is None
    assert "notation" not in seq.data()


def test_notes_are_joined_and_unjoined_as_one_line():
    seq = EventSequence([(0.0, Event(midinote=60)), (1.0, Event(midinote=64)),
                         (2.0, Event(midinote=64)), (3.0, Event(midinote=67))])
    first, second, third, fourth = seq.events
    seq.join([first, second, third])
    joins = [e.get("joins") for e in seq.events]
    assert joins == [None, first._id, second._id, None]
    assert "notation" not in seq.data(), "a played line gains no slur"
    seq.unjoin([second])
    assert [e.get("joins") for e in seq.events] == [None, None, None, None]
    with pytest.raises(ValueError, match="two notes"):
        seq.join([fourth])
    # a line written as notation is slurred where it is joined
    written = EventSequence([(float(i), Event(midinote=m, staff=0, voice=0, value=[1, 4]))
                             for i, m in enumerate([60, 62, 64])])
    written.join(list(written.events))
    ends = [e._id for e in written.events]
    assert written.data()["notation"]["spanners"] == [
        {"kind": "slur", "from": ends[0], "to": ends[2], "join": True}]
    # and a note taken away leaves no join naming it
    written.events[1].remove()
    assert [e.get("joins") for e in written.events] == [None, None]


def test_a_performance_is_derived_from_what_is_written():
    seq = EventSequence([
        (0.0, Event(midinote=60, staff=0, voice=0, value=[1, 4], sustain=1.0,
                    articulations=["stacc"])),
        (1.0, Event(midinote=62, staff=0, voice=0, value=[1, 4], sustain=1.0)),
    ])
    seq.realize()
    staccato, plain = (e["sustain"] for e in seq.events)
    assert staccato < plain == 1.0, "the staccato is held short"
    assert [e["midinote"] for e in seq.events] == [60, 62], "what is written stays"
    seq.realize({"detach": 0.5})
    assert seq.events[1]["sustain"] == 0.5


def test_a_sequences_curves_go_to_a_midi_file_and_back():
    seq = EventSequence([(0.0, Event(midinote=60, velocity=100, sustain=1.0)),
                         (0.0, Event(midinote=64, velocity=100, sustain=1.0))])
    seq.set_midi("mpe")
    seq.automation.add({"cc": 7}, [(0.0, 100.0)])
    seq.events[0].automation.add({"bend": True}, [(0.0, 6.0)])
    messages = seq.midi_messages()
    assert messages[0] == (0.0, bytes([0xB0, 101, 0])), "the zone first"
    back = EventSequence.from_smf(seq.to_smf())
    assert back.midi == "mpe"
    assert [curve.target for curve in back.automation] == [{"cc": 7}], "the master's: the zone's"
    bent = next(e for e in back.events if len(e.automation))
    assert bent.automation[0].target == {"bend": True}
    assert bent.automation[0].points[0]["value"] == pytest.approx(6.0)


# The file of `test_a_sequence_for_the_server_has_a_file_of_its_own`, without its
# spaces: the same text in both suites, so both clients write the same one.
OWN_FILE = (
    '{"format":5,"metadata":{"application":"notes"},"sequence":{"automation":[{"i'
    'd":2,"points":[{"at":0,"value":0.5},{"at":2,"value":1}],"target":{"control":'
    '"cutoff"}}],"events":[{"at":0,"data":{"add_action":1,"amp":0.1,"has_'
    'gate":false,"instrument":"pluck","legato":0.8,"midinote":60,"octave":5,"pan"'
    ':-0.25,"root":0,"scale":[0,2,4,5,7,9,11],"stretch":1,"sustain":1,"target":0,'
    '"type":"note"},"id":1}],"format":"events","next_id":2,"tempo_map":[{"beats":0,"tempo":1.5}]}}'
)


def _sung_smf(key: int) -> bytes:
    """A format 0 file of one note under a lyric, "verse": what a sequence
    does not hold."""
    body = bytes([0, 0xFF, 5, 5]) + b"verse" + bytes(
        [0, 0x90, key, 100, 0x83, 0x60, 0x80, key, 0, 0, 0xFF, 0x2F, 0])
    return b"MThd\0\0\0\x06\0\0\0\x01\x01\xe0MTrk" + len(body).to_bytes(4, "big") + body


def test_a_sequence_saved_over_its_midi_file_keeps_what_the_file_holds(tmp_path):
    path = tmp_path / "song.mid"
    path.write_bytes(_sung_smf(60))
    seq = EventSequence.open(path)
    seq.events[0]["midinote"] = 62
    seq.save(path)
    assert b"verse" in path.read_bytes()
    assert EventSequence.open(path).events[0]["midinote"] == 62
    # another file is written whole
    other = tmp_path / "other.mid"
    seq.save(other)
    assert b"verse" not in other.read_bytes()


def test_a_sequence_for_the_server_has_a_file_of_its_own(tmp_path):
    seq = EventSequence(tempo_map=TempoMap(1.5))
    seq.events.add(0.0, {"instrument": "pluck", "midinote": 60, "sustain": 1.0, "pan": -0.25})
    seq.automation.add({"control": "cutoff"}, [(0.0, 0.5), (2.0, 1.0)])
    path = tmp_path / "line.clseq"
    assert seq.save(path) == str(path)
    assert "".join(path.read_text().split()) == OWN_FILE
    back = EventSequence.open(path)
    assert back.format == "events"
    assert back.data() == seq.data()
    # another kind of file is a copy, and says what it leaves out
    assert seq.left_out(path) == []
    midi = tmp_path / "line.mid"
    left = seq.left_out(midi)
    assert len(left) == 2 and left[1] == "a curve MIDI 1.0 has no word for"
    seq.save(midi)
    assert EventSequence.open(midi).format == "1.0"
    seq.save(tmp_path / "line.midi2")
    assert EventSequence.open(tmp_path / "line.midi2").format == "2.0"
    page = tmp_path / "line.mei"
    seq.save(page)
    assert "<mei" in page.read_text()
    assert back.data() == seq.data(), "the sequence is as it was"
    other = tmp_path / "other.clseq"
    other.write_text('{"format": 5, "metadata": {"application": "multitrack"}}')
    with pytest.raises(ValueError, match="multitrack application"):
        EventSequence.open(other)


def test_a_sequence_goes_to_a_midi2_clip_and_back():
    seq = EventSequence([(0.0, Event(midinote=60, velocity=100, sustain=1.0))])
    seq.set_midi("2.0")
    first = seq.events[0]
    first.automation.add({"bend": True}, [(0.0, 12.0)])
    first.automation.add({"cc": 1}, [(0.0, 64.0)])
    data = seq.to_clip()
    assert data[:8] == b"SMF2CLIP"
    back = EventSequence.from_clip(data)
    assert back.midi == "2.0"
    values = {list(c.target)[0]: c.points[0]["value"] for c in back.events[0].automation}
    assert values["bend"] == pytest.approx(12.0)
    assert values["cc"] == pytest.approx(64.0, abs=1e-3)
    with pytest.raises(ValueError, match="SMF2CLIP"):
        EventSequence.from_clip(b"MThd")


def test_a_sequence_curve_goes_to_its_notes_and_a_chord_gives_it_back():
    seq = EventSequence([(1.0, Event(midinote=m, sustain=2.0)) for m in (60, 64, 67)])
    curve = seq.automation.add({"bend": True, "channel": 0}, [(0.0, 0.0), (4.0, 4.0)])
    seq.automation.to_events(curve)
    assert len(seq.automation) == 0 and not curve.held
    for event in seq.events:
        points = [(p["at"], p["value"]) for p in event.automation[0].points]
        assert points == [(0.0, 1.0), (2.0, 3.0)]
    back = seq.automation.from_events({"bend": True})
    assert list(seq.automation) == [back]
    assert back.target == {"bend": True, "channel": 0}
    first, second = seq.events[0], seq.events[1]
    first.automation.add({"pressure": True}, [(0.0, 0.0), (2.0, 1.0)])
    second.automation.add({"pressure": True}, [(0.0, 0.0), (2.0, 0.5)])
    with pytest.raises(ValueError, match="cannot say both"):
        seq.automation.from_events({"pressure": True})


def test_a_sequence_is_read_as_rows_of_the_keys_chosen():
    seq = EventSequence([
        (0.0, Event(midinote=60, dur=1.0)),
        (1.0, Event(degree=2, dur=0.5, velocity=127)),
        (1.5, {"pitches": [{"step": "e", "alter": -1, "octave": 4}], "dur": 2.0}),
    ])
    assert seq.to_rows("midinote", "dur") == [(60.0, 1.0), (64.0, 0.5), (63.0, 2.0)]
    placed = seq.to_rows("at", "amp", "pan")
    assert placed[1] == (1.0, 1.0, None), "a velocity has an amp; a key it lacks is None"


def test_a_line_of_rows_plays_back_to_back_and_reads_back():
    rows = [(None, 0.5), (60.0, 1.0), ([64.0, 67.0], 1.5), (None, 1.0), (72.0, 2.0)]
    seq = EventSequence.from_rows(rows)
    assert [e.at for e in seq.events] == [0.5, 1.5, 1.5, 4.0]
    assert seq.to_rows("midinote", "dur", line=True) == rows
    # one row per event otherwise, and rows that name their places keep them
    assert seq.to_rows("midinote") == [(60.0,), (64.0,), (67.0,), (72.0,)]
    placed = EventSequence.from_rows([(2.0, 60), (0.0, 72)], ("at", "midinote"))
    assert placed.to_rows("at", "midinote") == [(0.0, 72.0), (2.0, 60.0)]
    with pytest.raises(ValueError, match="row 0"):
        EventSequence.from_rows([(60,)])


def test_a_sequence_is_separated_into_its_lines():
    seq = EventSequence([
        (0.0, Event(midinote=72, dur=1.0, staff=0, voice=0)),
        (0.0, Event(midinote=60, dur=2.0, staff=0, voice=1, channel=1)),
        (0.0, Event(midinote=48, dur=2.0, staff=1, voice=0, channel=2)),
    ])
    seq.set_midi("1.0")
    seq.automation.add({"cc": 11, "channel": 2}, [(0.0, 50.0)])
    voices = seq.separate()
    assert [part.to_rows("midinote") for part in voices] == [[(72.0,)], [(60.0,)], [(48.0,)]]
    assert [len(part.automation) for part in voices] == [0, 0, 1]
    kept = [row for part in voices for row in part.to_rows("id")]
    assert kept == seq.to_rows("id"), "an event keeps the id it had"
    bass = voices[2]
    assert bass.to_rows("staff", "channel") == [(0, 2)], "its staff is the top one"
    assert bass.midi == "1.0"
    assert len(seq.separate("staff")) == 2 and len(seq.separate("channel")) == 3
    assert len(seq) == 3, "the whole is not changed"
    # a line whose note bends on its own is a channel to each note
    bass.set_midi("2.0")
    bass.events[0].automation.add({"bend": True}, [(0.0, 0.0), (2.0, 2.0)])
    assert bass.separate("channel")[0].midi == "mpe"
    with pytest.raises(ValueError, match="separated by"):
        seq.separate("track")


def test_a_performance_is_written_as_its_page_in_place_or_in_a_copy():
    take = EventSequence([(0.03, Event(midinote=60, dur=0.97, instrument="bell")),
                          (1.01, Event(midinote=64, dur=0.5, instrument="bell"))])
    copy = take.notated({"meter": "3/4", "division": 8}, "ties")
    assert [e.get("value") for e in take.events] == [None, None], "the copy changes nothing"
    assert [e.at for e in copy.events] == [0.0, 1.0]
    assert copy.parts[0]["writing"]["polyphony"] == "ties"
    take.to_notation({"meter": "3/4"})
    assert take.events[0]["value"] == [1, 4] and take.events[0]["instrument"] == "bell"
    assert take.reading["meter"] == "3/4"
    with pytest.raises(ValueError, match="voices"):
        take.to_notation(writing="chords")


def test_a_note_is_split_in_two_with_its_keys_on_both_halves():
    seq = EventSequence([(0.0, Event(midinote=60, sustain=2.0, staccato=True)),
                         (2.0, Event(midinote=62, sustain=1.0))])
    first, after = seq.events
    seq.join([first, after])
    seq.split([first], 0.5)
    a, b, c = seq.events
    assert (a.at, b.at, c.at) == (0.0, 0.5, 2.0)
    assert a.get("sustain") == 0.5 and b.get("sustain") == 1.5
    assert a.get("staccato") and b.get("staccato")
    assert b.get("joins") is None and c.get("joins") == b._id
    with pytest.raises(ValueError, match="inside none"):
        seq.split([c], 5.0)


def test_the_pitch_line_is_a_run_from_each_attack():
    seq = EventSequence([(0.0, Event(midinote=60, sustain=1.0)),
                         (1.0, Event(midinote=62, sustain=1.0)),
                         (3.0, Event(midinote=64, sustain=1.0))])
    first, second, third = seq.events
    seq.join([first, second])
    runs = seq.pitch_line()
    assert [[e._id for e in run["notes"]] for run in runs] == [
        [first._id, second._id], [third._id]]
    assert runs[0]["points"] == [(0.0, 60.0), (1.0, 60.0), (1.0, 62.0), (2.0, 62.0)]
    assert runs[1]["points"] == [(3.0, 64.0), (4.0, 64.0)]


def test_a_sequence_is_an_osc_score_and_a_score_a_sequence():
    seq = EventSequence([
        (0.0, OscItem("/bus_set", 3, ["f", 1.0])),
        (0.0, Event(midinote=69, amp=0.5, sustain=1.0)),
        (1.0, Event(instrument="pluck", freq=220.0, amp=0.25, sustain=1.0, cutoff=800)),
        (4.0, Event(type="rest", dur=0.0)),
    ], tempo_map=TempoMap(2.0))
    score = seq.to_osc_score()
    assert isinstance(score, OscScore)
    assert [at for at, _ in score.bundles] == [0.0, 0.0, 0.5, 0.5, 1.0, 2.0]
    assert score.end == 2.0
    # a beat a second, and the same commands again
    back = EventSequence.from_osc_score(score)
    assert [(e.at, e.get("type")) for e in back.events] == [
        (0.0, "osc"), (0.0, "note"), (0.5, "note"), (2.0, "rest")]
    assert back.events[0].get("args") == [3, ["f", 1.0]]
    assert back.events[2].get("instrument") == "pluck"
    assert back.events[2].get("cutoff") == 800 and back.events[2].get("sustain") == 0.5
    assert back.to_osc_score().bytes() == score.bytes()
    assert EventSequence.from_osc_score(score.bytes()).data() == back.data()
    with pytest.raises(ValueError):
        EventSequence.from_osc_score(b"\x00\x00\x00\x08nothing")


def test_an_argument_says_its_type_where_its_value_would_not():
    assert message("/a", ["f", 1], ["h", 2], ["b", [1, 2]]) == message(
        "/a", 1.0, ["h", 2], b"\x01\x02")
    with pytest.raises(TypeError, match="unsupported"):
        message("/a", ["q", 1])
