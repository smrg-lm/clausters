"""`MultitrackEditor`: the handler of the multitrack the GUI host holds, over
a saved file or over a multitrack handed to it whole.

What is checked is this client's half: which call each member makes through
the application door (`GuiHost.open_app`, `GuiHost.call_app`), how it reads
the answer, and the script's multitrack reading and writing the window's while
it is open. What the application does with a call is the host's and is tested
there (`crates/clausters-gui/src/host/audio_editor.rs`).
"""

import time

import pytest

from clausters import _native
from clausters.gui import edit, open_app
from clausters.gui.editing import MultitrackEditor
from clausters.document import Multitrack, Region, Track
from clausters.gui.editing import MultitrackFile


class FakeHost:
    """A host that answers the door from a table, and records the calls. Its
    window holds a multitrack of its own, which a ``handle`` call reads and
    edits as the application's does."""

    def __init__(self, answers=None):
        self.calls: list = []
        self.verbs: list = []
        self._open: set = set()
        self.held = None
        self.path = None
        self.left = None
        self.snapshot = None
        self.recorded: list = []
        self.closed_handler = None
        self.released_handler = None
        self.answers = {
            "playing": True,
            "save": {"destination": "/songs/song.clmt"},
            "output": {"tracks": {"1": [0.5]}, "starved": 0},
            "history": {"canUndo": True, "canRedo": False, "undoLabel": "rename",
                        "redoLabel": None},
            **(answers or {}),
        }

    @property
    def loop(self):
        return None

    def _sent(self, path):
        return str(path)

    def open_app(self, app, options=None, timeout=None):
        options = dict(options or {})
        self.calls.append(("open", app, options))
        if "snapshot" in options:
            snapshot = options["snapshot"]
            self.bind(snapshot["file"].get("multitrack", {}), snapshot.get("path"))
        elif "path" in options or "multitrack" in options:
            self.bind(options.get("multitrack", {}), options.get("path"))
        else:
            self.bind(None)
        self._open.add(9)
        return 9

    def call_app(self, window, call, timeout=None):
        self.calls.append(("call", int(window), call))
        if "query" in call:
            return self.answers.get(call["query"])
        do = call["do"]
        if do["verb"] == "handle":
            asked = dict(do["call"])
            if asked["verb"] == "record":
                self.recorded.append((do.get("label"), asked["legs"]))
                return True
            answer = self.held.call(**asked)
            if asked["verb"] == "apply" and do.get("record", True):
                self.recorded.append((do.get("label"), [asked["intent"]]))
            return answer
        if do["verb"] == "close":
            self.close_window()
            return False
        if do["verb"] in ("new_file", "close_file") or (
                do["verb"] == "open" and "file" in do):
            # the window lets go of its file, as the host says it
            path = do.get("file")
            self.release(None if do["verb"] == "close_file" else Multitrack().write(), path)
            return None
        return self.answers.get(do["verb"])

    def bind(self, written, path=None):
        """The file the window shows, as the application holds it."""
        self.path = path
        self.held = None if written is None else _native.MultitrackHandle(written)

    def snapshot_of(self):
        """What the window hands back of its file: a ``/gui_app_open``
        snapshot."""
        if self.held is None:
            return None
        return {"file": {"format": MultitrackFile.format,
                            "multitrack": self.held.call("state"), "sources": {}},
                "path": self.path, "saved": None}

    def close_window(self):
        """The window goes, as the host says it: what it left the multitrack
        as rides with the close."""
        self.left = None if self.held is None else self.held.call("state")
        self.snapshot = self.snapshot_of()
        self._open.discard(9)
        if self.closed_handler is not None:
            self.closed_handler[1]()

    def release(self, written=None, path=None):
        """The hand put another file in the window (``/gui_app_released``):
        its opener is handed the first, and the window goes on."""
        self.snapshot = self.snapshot_of()
        self.bind(written, path)
        if self.released_handler is not None:
            self.released_handler[1]()

    def _closed_snapshot(self, window):
        snapshot, self.snapshot = self.snapshot, None
        return snapshot

    def _closed_with(self, window):
        left, self.left = self.left, None
        return left

    def verb(self, window, verb):
        self.verbs.append((int(window), verb))

    def _wait_while(self, pred, timeout=None):
        return not pred()

    def _set_changed_handler(self, window, func):
        self.changed_handler = (window, func)

    def _set_closed_handler(self, window, func):
        self.closed_handler = (window, func)

    def _set_released_handler(self, window, func):
        self.released_handler = (window, func)


def a_file(path="/songs/song.clmt") -> MultitrackFile:
    file = MultitrackFile()
    file.path = path
    return file


def test_open_app_opens_a_saved_file_in_the_multitrack_application():
    host = FakeHost()
    application = open_app(a_file(), host=host)
    assert isinstance(application, MultitrackEditor)
    assert host.calls[0] == ("open", "multitrack",
                             {"title": "song.clmt", "path": "/songs/song.clmt",
                              "keeps": True})
    assert application.window is not None and not application.closed
    assert open_app(a_file(), host=host) is application, "a second call finds it"


def test_open_app_opens_an_application_over_nothing_and_edit_the_view():
    host = FakeHost()
    empty = open_app(app="multitrack", host=host)
    assert isinstance(empty, MultitrackEditor)
    assert host.calls[-1] == ("open", "multitrack", {"title": "Multitrack", "keeps": True})
    with pytest.raises(ValueError, match="no application"):
        open_app(app="spreadsheet", host=host)
    with pytest.raises(ValueError, match="not both"):
        open_app(a_file(), app="multitrack", host=host)
    view = edit(a_file(), host=host)
    assert host.calls[-1] == ("open", "multitrack", {"title": "song.clmt",
                                                     "path": "/songs/song.clmt",
                                                     "chrome": False, "keeps": True})
    assert not view.chrome


def test_a_file_with_no_file_is_refused():
    with pytest.raises(ValueError, match="save it first"):
        MultitrackEditor(MultitrackFile())


def test_a_multitrack_opens_as_an_untitled_file():
    host = FakeHost()
    multitrack = Multitrack()
    multitrack.tracks.add("drums")
    editor = edit(multitrack, host=host)
    assert isinstance(editor, MultitrackEditor)
    _, app, options = host.calls[0]
    assert app == "multitrack" and options["title"] == "Untitled"
    assert options["multitrack"]["tracks"][0]["name"] == "drums"
    assert editor.path is None and editor.file is None
    assert edit(multitrack, host=host) is editor, "a second edit finds it"


def test_the_scripts_multitrack_is_the_windows_while_it_is_open():
    host = FakeHost()
    multitrack = Multitrack()
    track = multitrack.tracks.add("a")
    editor = edit(multitrack, host=host)
    # a read answers what the window holds
    host.held.call("apply", intent={"intent": "settracks", "tracks": [
        dict(multitrack.write()["tracks"][0], name="by hand")]})
    assert track.name == "by hand"
    # a change is an edit of the window's, recorded under its label
    track.name = "b"
    assert host.held.call("track", id=track._id)["name"] == "b"
    assert host.recorded[-1][0] is not None
    # a block is one entry, recorded when it ends
    with multitrack.history("tidy"):
        track.muted = True
        track.name = "c"
    label, legs = host.recorded[-1]
    assert label == "tidy" and len(legs) == 2
    assert multitrack.history.undo_label == "rename"
    assert multitrack.history.can_undo
    # the window goes, and the multitrack holds what it left it as
    host.held.call("apply", intent={"intent": "settracks", "tracks": [
        dict(host.held.call("state")["tracks"][0], name="last")]})
    host.close_window()
    assert editor.closed
    assert track.name == "last"
    track.name = "mine again"
    assert track.name == "mine again", "and it is the script's again"


def test_the_transport_and_the_save_are_calls_to_the_application():
    host = FakeHost()
    editor = MultitrackEditor(a_file("/songs/other.clmt"), title="mix")
    editor.open(host)
    editor.transport.play(1.0, 2.0, looping=True)
    assert host.calls[-1][2] == {"do": {"verb": "play", "looping": True,
                                        "range": [1.0, 2.0]}}
    editor.transport.stop(0.5)
    assert host.calls[-1][2] == {"do": {"verb": "stop", "mark": 0.5}}
    editor.transport.locate(3.0)
    assert host.calls[-1][2] == {"do": {"verb": "locate", "at": 3.0}}
    assert editor.transport.playing
    assert editor.output["starved"] == 0
    assert editor.save("/songs/song.clmt") == "/songs/song.clmt"
    assert host.calls[-1][2] == {"do": {"verb": "save", "path": "/songs/song.clmt"}}
    # an undo is a step of the window's history, carried to its end
    host.answers["undo"] = True
    assert editor.undo() and host.calls[-1][2] == {"do": {"verb": "undo"}}
    assert editor.split() and host.verbs[-1] == (9, "split")


def test_the_grid_is_the_windows():
    host = FakeHost({"verb": {"grid": 0.5, "snap": True}})
    editor = edit(a_file(), host=host)
    assert editor.grid == 0.5 and editor.snap_to_grid
    editor.grid = 0.25
    assert host.calls[-1][2] == {"do": {"verb": "verb", "call": {"verb": "sync", "grid": 0.25}}}
    editor.snap_to_grid = False
    assert host.calls[-1][2] == {"do": {"verb": "verb", "call": {"verb": "sync", "snap": False}}}


def test_what_the_headers_show_is_the_windows():
    host = FakeHost({"verb": {"headers": ["gain", "mute", "pan"]}})
    editor = edit(a_file(), host=host)
    assert editor.header_controls == ["gain", "mute", "pan"]
    editor.header_controls = ["mute", "gain", "solo"]
    assert host.verbs[-2:] == [(9, "header_pan"), (9, "header_solo")]


def test_a_verb_over_regions_is_the_window_s_event_with_its_numbers():
    """Each verb over regions is the window's event, its tag the verb's and
    its numbers in one object; a region named is its id, and what is not
    said is left for the window to read."""
    host = FakeHost({"event": True, "verb": {"nudge": 0.125}})
    editor = edit(Multitrack(), host=host)
    assert editor.nudge_value == 0.125
    editor.nudge_value = 0.5
    assert host.calls[-1][2] == {"do": {"verb": "verb", "call": {"verb": "sync", "nudge": 0.5}}}

    def sent():
        do = host.calls[-1][2]["do"]
        assert do["verb"] == "event" and do["addr"] == "/gui_event"
        return do["args"][3], do["args"][4]

    assert editor.nudge(earlier=True)
    assert sent() == ("nudge_earlier", {})
    editor.nudge(0.25)
    assert sent() == ("nudge", {"at": 0.25})
    editor.repeat(3, linked=True)
    assert sent() == ("repeat", {"times": 3, "linked": True})
    editor.fade_shape("in", "curve", 2.0)
    assert sent() == ("fade_shape", {"edge": "in", "shape": "curve", "curve": 2.0})
    editor.strip_silence(-40.0)
    assert sent() == ("strip_silence", {"threshold": -40.0, "shortest": 0.1, "pad": 0.01})
    editor.channels("swap")
    assert sent() == ("channels_swap", {})
    editor.polarity()
    assert sent() == ("polarity", {})
    # what a verb of the timeline is given by name is what it acts on
    class Named:
        _id = id = 7
    editor.next_alternate(Named())
    assert sent() == ("next_alternate", {"regions": [7]})
    editor.next_alternate()
    assert sent() == ("next_alternate", {})
    editor.link_curve_regions([Named(), Named()])
    assert sent() == ("link_curve_regions", {"regions": [7, 7]})
    editor.set_tempo(2.0, 8.0, ramp=True)
    assert sent() == ("set_tempo", {"tempo": 2.0, "beat": 8.0, "ramp": True})
    editor.set_meter(3, 4, to=12.0)
    assert sent() == ("set_meter", {"beats": 3, "unit": 4, "to": 12.0})
    editor.remove_tempo(8.0)
    assert sent() == ("remove_tempo", {"beat": 8.0})
    editor.remove_meter()
    assert sent() == ("remove_meter", {})
    editor.align("end", 2.0)
    assert sent() == ("align", {"at": 2.0, "edge": "end"})
    editor.align("snap")
    assert sent() == ("align_snap", {"edge": "snap"})
    editor.replace_source(4, everywhere=True)
    assert sent() == ("replace_source_all", {"source": 4})
    editor.timebase("stretched")
    assert sent() == ("timebase_stretched", {})
    editor.lock("position")
    assert sent() == ("lock_position", {})
    # the tracks held, moved and out of sight, by their ids
    drums, bass = (editor.multitrack._view(Track, i) for i in (3, 5))
    editor.hold_tracks([drums, bass])
    assert sent() == ("hold_tracks", {"tracks": [3, 5]})
    editor.move_tracks([bass], before=drums)
    assert sent() == ("move_tracks", {"tracks": [5], "before": 3})
    editor.hide_tracks([drums], hidden=False)
    assert sent() == ("hide_tracks", {"tracks": [3], "hidden": False})
    editor.hide_tracks()
    assert sent() == ("hide_tracks", {})
    editor.show_every_track()
    assert sent() == ("show_every_track", {})
    editor.rename_track(drums, "Kit")
    assert sent() == ("rename_track", {"track": 3, "name": "Kit"})
    editor.comment_track(drums, "mic 2")
    assert sent() == ("comment_track", {"track": 3, "comment": "mic 2"})
    editor.folder_view(drums, "minimap")
    assert sent() == ("folder_view", {"track": 3, "view": "minimap"})
    editor.strip_section(drums, "effects")
    assert sent() == ("strip_section", {"owner": {"track": 3}, "section": "effects"})
    editor.strip_section("master")
    assert sent() == ("strip_section", {"owner": "master"})
    # a chain is named by its owner, and a box's processes as the hand
    # chooses them in the effects' panel
    editor.show_effects("master")
    assert sent() == ("show_effects", {"owner": "master"})
    box = editor.multitrack._view(Region, 7)
    editor.show_effects(box, processes=True)
    assert sent() == ("show_effects", {"owner": {"processes": 7}})
    with pytest.raises(TypeError):
        editor.show_effects("master", processes=True)
    editor.set_sidechain(1, track=drums, owner="master")
    assert sent() == ("set_sidechain", {"effect": 1, "track": 3, "owner": "master"})
    editor.set_sidechain(1, bus=9, owner="master")
    assert sent() == ("set_sidechain", {"effect": 1, "bus": 9, "owner": "master"})
    editor.set_sidechain(1, owner="master")
    assert sent() == ("set_sidechain", {"effect": 1, "owner": "master"})
    editor.save_preset(1, "Big", owner=drums)
    assert sent() == ("save_preset", {"effect": 1, "preset": "Big", "owner": {"track": 3}})
    editor.load_preset(1, "Big", owner=drums)
    assert sent() == ("load_preset", {"effect": 1, "preset": "Big", "owner": {"track": 3}})


def test_what_the_hand_holds_is_the_windows():
    host = FakeHost({"selected": {"selected": []}})
    multitrack = Multitrack()
    editor = edit(multitrack, host=host)
    assert editor.selected == []
    host.answers["selected"] = {"selected": [7]}
    region = editor.selected[0]
    assert isinstance(region, Region) and region._id == 7
    assert editor.selected == [region]
    assert host.calls[-1][2] == {"query": "selected"}
    editor.select([region])
    assert host.calls[-1][2] == {"do": {"verb": "select", "regions": [region._id]}}
    editor.unselect()
    assert host.calls[-1][2] == {"do": {"verb": "select", "regions": []}}
    host.close_window()
    assert editor.selected == [], "nothing is marked with no window open"


def test_a_window_that_lets_go_of_the_file_hands_the_multitrack_back():
    host = FakeHost()
    original = Multitrack()
    track = original.tracks.add("original")
    editor = edit(original, host=host)
    track.name = "edited in the window"
    replacement = Multitrack()
    replacement.tracks.add("replacement")
    host.release(replacement.write(), "/songs/next.clmt")
    assert not editor.closed, "the handler still holds the window"
    assert editor.multitrack is original
    assert track.name == "edited in the window", "what the window left it as"
    asked = len(host.calls)
    track.name = "local again"
    assert len(host.calls) == asked, "the multitrack is the script's again"
    assert host.held.call("state")["tracks"][0]["name"] == "replacement"


def test_an_editor_can_open_without_a_file():
    host = FakeHost()
    editor = MultitrackEditor()
    editor.open(host)
    assert host.calls[0] == ("open", "multitrack", {"title": "Multitrack", "keeps": True})
    assert editor.multitrack is None
    assert editor.path is None
    host.close_window()
    assert editor.closed and editor.multitrack is None


def test_reopening_keeps_the_same_object_and_its_local_changes():
    host = FakeHost()
    original = Multitrack()
    track = original.tracks.add("original")
    editor = edit(original, host=host)
    host.close_window()
    track.name = "after close"
    editor.open(host)
    assert editor.multitrack is original
    assert track.name == "after close"
    assert "snapshot" in next(call for call in reversed(host.calls) if call[0] == "open")[2]
    host.close_window()
    assert track.name == "after close"


def test_the_windows_file_verbs_hand_the_file_back():
    host = FakeHost()
    original = Multitrack()
    original.tracks.add("original")
    editor = edit(original, host=host)
    editor.new_file()
    assert host.calls[-1][2] == {"do": {"verb": "new_file"}}
    assert not editor.closed and editor.multitrack is original
    editor.open_file("/songs/next.clmt")
    assert host.calls[-1][2] == {"do": {"verb": "open", "path": "/songs/next.clmt"}}
    assert not editor.closed, "the window is still the handler's"
    editor.close_file()
    assert host.calls[-1][2] == {"do": {"verb": "close_file"}}
    assert not editor.closed and host.held is None


def test_a_window_a_file_left_goes_on_answering_its_own_verbs(gui_host, tmp_path):
    """A window opened over nothing, on a real host: it holds a new, untitled
    file, opens one from a file, Close file hands that back and leaves the
    window empty, and its own close closes it."""
    path = str(tmp_path / "kept.clmt")
    MultitrackFile().save(path)
    editor = MultitrackEditor(None, title="empty")
    editor.open(gui_host)
    untitled = gui_host.call_app(editor.window, {"query": "file"})
    assert untitled["empty"] is False and untitled["path"] is None
    editor.open_file(path)
    assert gui_host.call_app(editor.window, {"query": "file"})["path"] == path
    window = int(editor.window)
    editor.close_file()
    gui_host.pump(0.2)
    assert not editor.closed, "the handler still holds the window"
    assert gui_host.call_app(window, {"query": "file"})["empty"] is True
    gui_host.verb(window, "close")
    deadline = time.monotonic() + 5.0
    while window in gui_host.windows and time.monotonic() < deadline:
        gui_host.pump(0.05)
    assert window not in gui_host.windows, "a window with no file still closes"


@pytest.mark.parametrize("app", ["audio", "multitrack", "score"])
def test_every_application_with_no_file_answers_its_window_verbs(gui_host, app):
    """**What a window with no file answers is the same in every application**:
    its close, whichever door it comes through, closes it."""
    window = gui_host.open_app(app, {"title": "nothing", "empty": True})
    assert gui_host.call_app(window, {"query": "history"})["canUndo"] is False
    gui_host.verb(window, "close")
    deadline = time.monotonic() + 5.0
    while window in gui_host.windows and time.monotonic() < deadline:
        gui_host.pump(0.05)
    assert window not in gui_host.windows


def test_the_file_of_a_sequence_for_the_server_is_imported_and_opened(gui_host, tmp_path):
    """**A sequence's own file goes where a MIDI file goes**, on a real host: a
    multitrack's import makes a box over it, which the saved file names, and a
    roll opens it and refuses the multitrack's."""
    from clausters.gui.editing import NotesEditor
    from clausters.seq import EventSequence
    from clausters.seq.event import Event

    notes = EventSequence([(0.0, Event(instrument="pluck", midinote=72, sustain=0.4, pan=0.5))])
    path = notes.save(tmp_path / "line.clseq")
    file = MultitrackFile()
    file.save(str(tmp_path / "work.clmt"))
    editor = MultitrackEditor(file, title="work")
    editor.open(gui_host)
    [source] = editor.import_midi(path)
    editor.save()
    editor.close()
    saved = MultitrackFile.open(str(tmp_path / "work.clmt"))
    assert saved.sources[source].path == "line.clseq"
    roll = NotesEditor(EventSequence())
    roll.open(gui_host)
    roll.open_file(path)
    with pytest.raises(Exception, match="multitrack application"):
        roll.open_file(tmp_path / "work.clmt")
    roll.close()


def test_a_missing_file_is_found_again(gui_host, tmp_path):
    """**A source whose file moved is read from where it is**, on a real host,
    with the other one that moved beside it, and the file saved names both."""
    import wave

    (tmp_path / "old").mkdir()
    (tmp_path / "new").mkdir()
    paths = [str(tmp_path / "old" / f"{name}.wav") for name in ("one", "two")]
    for path in paths:
        with wave.open(path, "wb") as out:
            out.setparams((1, 2, 48000, 0, "NONE", ""))
            out.writeframes(bytes(960))
    work = str(tmp_path / "work.clmt")
    MultitrackFile().save(work)
    editor = MultitrackEditor(MultitrackFile.open(work), title="work")
    editor.open(gui_host)
    one, two = editor.import_audio(paths, place=False)
    assert not editor.find_source(one, paths[0]), "its file is there"
    editor.save()
    editor.close()
    for name in ("one", "two"):
        (tmp_path / "old" / f"{name}.wav").rename(tmp_path / "new" / f"{name}.wav")

    editor = MultitrackEditor(MultitrackFile.open(work), title="work")
    editor.open(gui_host)
    assert not editor.find_source(one, tmp_path / "new" / "three.wav"), "no such file"
    assert editor.find_source(one, tmp_path / "new" / "one.wav")
    assert editor.file_info(two)["frames"] == 480, "found beside it"
    editor.save()
    sources = MultitrackFile.open(work).sources
    assert {str(source.path) for source in sources.values()} == {"new/one.wav", "new/two.wav"}
    editor.close()


def test_sources_are_removed_from_the_multitrack(gui_host, tmp_path):
    """**Sources taken out by name and all together**, on a real host: one a
    box reads stays and goes with its boxes when told, and the
    files saved are the ones left."""
    import wave

    paths = []
    for name in ("used", "loose", "spare"):
        paths.append(str(tmp_path / f"{name}.wav"))
        with wave.open(paths[-1], "wb") as out:
            out.setparams((1, 2, 48000, 0, "NONE", ""))
            out.writeframes(bytes(960))
    file = MultitrackFile()
    file.save(str(tmp_path / "work.clmt"))
    editor = MultitrackEditor(file, title="work")
    editor.open(gui_host)
    used, loose, spare = editor.import_audio(paths, place=False)
    editor.place(used, at=0.0)
    assert not editor.remove_sources(used), "a box reads it"
    assert editor.remove_sources(loose)
    editor.save()
    assert set(MultitrackFile.open(str(tmp_path / "work.clmt")).sources) == {used, spare}
    editor.select_unused_sources()
    assert editor.remove_unused_sources()
    assert not editor.remove_unused_sources(), "every one is in use"
    editor.select_source_boxes(used)
    assert editor.remove_sources([used], boxes=True)
    editor.save()
    assert not MultitrackFile.open(str(tmp_path / "work.clmt")).sources
    assert all((tmp_path / f"{name}.wav").exists() for name in ("used", "loose", "spare"))
    editor.close()


def test_a_part_is_begun_from_nothing(gui_host, tmp_path):
    """**A track of notes and an empty box on it**, on a real host: the box is
    where it was asked for, its sequence is empty and an undo takes it."""
    file = MultitrackFile()
    file.save(str(tmp_path / "work.clmt"))
    editor = MultitrackEditor(file, title="work")
    editor.open(gui_host)
    assert editor.add_notes_track()
    [track] = file.multitrack.tracks
    source = editor.add_notes(track, 1.0, 3.0)
    [region] = file.multitrack.regions()
    assert (region.position, region.length) == (1.0, 2.0)
    roll = editor.open_roll(region)
    assert len(roll.structure) == 0
    roll.close()
    editor.save()
    saved = MultitrackFile.open(str(tmp_path / "work.clmt"))
    assert saved.sources[source].path.endswith(".mid")
    editor.undo()
    assert not list(file.multitrack.regions())
    editor.close()


def test_a_box_of_notes_opens_its_roll_for_the_script(gui_host, tmp_path):
    """**A box's roll, asked by the script**, on a real host: `open_roll`
    answers the roll's notes editor -- the same one while its window is open --
    over the file's sequence, which reads the window's; an edit there is
    undone from the multitrack, a box of no notes is refused before anything
    opens, and the roll goes with the multitrack."""
    from clausters.document import Content, Source
    from clausters.seq import EventSequence
    from clausters.seq.event import Event

    def window(source):
        return Content.onto({"source": {"source": source, "lifetime": "session",
                                        "generation": 0},
                             "start": 0.0, "duration": 2.0})

    notes = EventSequence([(beat, Event(midinote=pitch, sustain=0.4))
                           for beat, pitch in [(0.0, 60), (0.5, 64)]])
    multitrack = Multitrack()
    keys = multitrack.tracks.add("keys")
    box = keys.active_take_lane.regions.add(0.0, 2.0, window(7), name="keys")
    other = keys.active_take_lane.regions.add(4.0, 2.0, window(3), name="take")
    file = MultitrackFile()
    file.multitrack = multitrack
    file.sources[7] = Source.events(notes)
    file.save(str(tmp_path / "notes.clmt"))
    editor = MultitrackEditor(file, title="notes")
    editor.open(gui_host)
    with pytest.raises(ValueError):
        editor.open_roll(other)
    roll = editor.open_roll(box)
    assert roll.structure is notes and not roll.closed
    assert editor.open_roll(box) is roll, "the window open is answered"
    roll.select([notes.events[0]])
    roll.octave_up()
    assert notes.events[0]["midinote"] == 72, "the script's sequence is the window's"
    editor.undo()
    assert notes.events[0]["midinote"] == 60, "undone from the multitrack"
    editor.close()
    deadline = time.monotonic() + 5.0
    while not roll.closed and time.monotonic() < deadline:
        gui_host.pump(0.05)
    assert roll.closed, "the roll goes with the multitrack"


def test_a_window_open_already_is_listed_and_taken_by_its_id(gui_host):
    """**A window the script did not open through an editor is found and
    taken by its id**: the list names its application, and `open_app` with
    the window answers that application's editor, which reads what the
    window holds."""
    from clausters.gui.editing import app_windows, open_app

    window = gui_host.open_app("multitrack", {"title": "raw"})
    listed = [w for w in app_windows(gui_host) if w.window == window]
    assert listed and listed[0].app == "multitrack" and listed[0].held
    assert listed[0].path is None, "a window over a new file is in no file"
    editor = open_app(window=listed[0], host=gui_host)
    assert isinstance(editor, MultitrackEditor) and int(editor.window) == window
    held, version = editor.read()
    assert held is not None and len(held.tracks) == 0, \
        "a window opened over nothing holds a new, empty file"
    assert version == editor.version
    with pytest.raises(ValueError):
        open_app(window=window, app="multitrack", host=gui_host)
    editor.close()
    assert window not in [w.window for w in app_windows(gui_host)]


def test_a_window_let_go_of_stays_open_and_is_taken_again(gui_host):
    """**A script lets go of a window and it stays open, with its work**: the
    script's multitrack holds what the window left, the window is no client's
    and another handle takes it by its id and reads that work."""
    from clausters.gui.editing import app_windows, open_app

    original = Multitrack()
    track = original.tracks.add("first")
    editor = edit(original, host=gui_host)
    window = int(editor.window)
    track.name = "named in the window"
    editor.release()
    assert editor.closed, "the handle let go of it"
    assert track.name == "named in the window", "the script's holds what the window left"
    listed = [w for w in app_windows(gui_host) if w.window == window]
    assert listed and not listed[0].held, "the window stays, no client's"
    again = open_app(window=window, host=gui_host)
    held, _ = again.read()
    assert [t.name for t in held.tracks] == ["named in the window"]
    again.close()


def test_a_handle_that_stops_lets_go_of_its_windows(gui_host):
    """**A script that goes lets go of what it holds**: a second handle on
    the host, attached rather than booted, opens an application and stops
    without `release`; the window stays, no client's, and is taken again."""
    from clausters.gui.editing import app_windows, open_app
    from clausters.gui.host import GuiHost

    other = GuiHost(port=gui_host.target[1]).attach(adopt_ambient=False)
    window = other.open_app("multitrack", {"title": "left behind"})
    listed = [w for w in app_windows(gui_host) if w.window == window]
    assert listed and listed[0].held
    other.stop()
    # the release goes from the other handle's socket, answered to nobody
    deadline = time.monotonic() + 5.0
    while time.monotonic() < deadline:
        listed = [w for w in app_windows(gui_host) if w.window == window]
        if listed and not listed[0].held:
            break
        time.sleep(0.02)
    assert listed and not listed[0].held, "let go of as the handle stopped"
    again = open_app(window=window, host=gui_host)
    again.close()


def test_a_handle_on_udp_renews_the_windows_it_holds(gui_host, monkeypatch):
    """**A handle on UDP renews its hold while it holds a window**, since the
    host is never told it went and lets go of the windows of one that stops
    renewing; once it holds none, it stops."""
    from clausters.gui import host as host_module
    from clausters.gui.editing import app_windows
    from clausters.gui.host import GuiHost

    monkeypatch.setattr(host_module, "RENEW_EVERY", 0.05)
    other = GuiHost(port=gui_host.target[1], transport="udp").attach(adopt_ambient=False)
    tcp = GuiHost(port=gui_host.target[1]).attach(adopt_ambient=False)
    sent = []
    send = other._send
    monkeypatch.setattr(other, "_send", lambda addr, *args: (sent.append(addr), send(addr, *args)))
    try:
        window = other.open_app("multitrack", {"title": "renewed"})
        tcp_window = tcp.open_app("multitrack", {"title": "connected"})
        deadline = time.monotonic() + 5.0
        while time.monotonic() < deadline and sent.count("/gui_app_renew") < 2:
            time.sleep(0.02)
        assert sent.count("/gui_app_renew") >= 2, sent
        assert tcp._renewing is None, "a connection's close is heard: it renews nothing"
        listed = [w for w in app_windows(gui_host) if w.window == window]
        assert listed and listed[0].held
        other.release_app(window)
        deadline = time.monotonic() + 5.0
        while time.monotonic() < deadline and other._renewing is not None:
            time.sleep(0.02)
        assert other._renewing is None, "holding nothing, it stops renewing"
        tcp.release_app(tcp_window)
    finally:
        other.stop()
        tcp.stop()
