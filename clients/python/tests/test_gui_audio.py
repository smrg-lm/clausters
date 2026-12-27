"""`AudioEditor`: the handler of the audio editor the GUI host holds.

What is checked is this client's half: which call each member makes through
the application door (`GuiHost.open_app`, `GuiHost.call_app`), and how it
reads the answer. What the application does with a call is the host's and is
tested there (`crates/clausters-gui/src/host/audio_editor.rs`), and what each gesture
does to the take is the crate's.
"""

import pytest

from clausters.gui import edit, open_app
from clausters.gui.editing import AudioEditor, reads_in_place
from clausters.segments import Segment
from clausters.soundfile import SoundFile

SR = 48_000.0


class FakeHost:
    """A host that answers the door from a table, and records the calls."""

    def __init__(self, answers=None):
        self.calls: list = []
        self.verbs: list = []
        self._open: set = set()
        self.answers = {
            "binding": {"rate": SR, "cursor": 4_800, "dirty": False,
                        "layers": ["waveform"]},
            "history": {"version": 3, "canUndo": True, "canRedo": False,
                        "undoLabel": "cut", "redoLabel": None},
            "transport": {"transport": 2, "span": [0.5, 1.0], "looping": False},
            **(answers or {}),
        }

    @property
    def loop(self):
        return None

    def _sent(self, path):
        return str(path)

    def open_app(self, app, options=None, timeout=None):
        self.calls.append(("open", app, dict(options or {})))
        self._open.add(7)
        return 7

    def call_app(self, window, call, timeout=None):
        self.calls.append(("call", int(window), call))
        if "member" in call:
            verb = call["member"]["verb"]
        elif "query" in call:
            verb = call["query"]
        else:
            verb = call["do"]["verb"]
        answer = self.answers.get(verb)
        if isinstance(answer, Exception):
            raise answer
        return answer(call) if callable(answer) else answer

    def verb(self, window, verb):
        self.verbs.append((int(window), verb))

    def _wait_while(self, pred, timeout=None):
        return not pred()

    def _set_changed_handler(self, window, func):
        self.changed_handler = (window, func)

    def _set_released_handler(self, window, func):
        self.released_handler = (window, func)

    def _closed_with(self, window):
        return None

    def _closed_snapshot(self, window):
        return None

    def _set_closed_handler(self, window, func):
        self.closed_handler = (window, func)

    def did(self) -> list:
        """The calls after the open, as their `do`, `member` or `query` names."""
        out = []
        for kind, *rest in self.calls:
            if kind != "call":
                continue
            call = rest[1]
            key = next(iter(call))
            out.append((key, call[key] if key == "query" else call[key]["verb"]))
        return out


def a_file(path="/takes/take.wav", codec="wav") -> SoundFile:
    return SoundFile(path, 48_000, 1, SR, codec, "float")


def opened(host=None, **answers):
    host = host or FakeHost(answers)
    opened = open_app(a_file(), host=host)
    assert isinstance(opened, AudioEditor)
    return opened, host


def test_open_app_opens_the_hosts_application_on_the_file():
    application, host = opened()
    assert host.calls[0] == ("open", "audio", {"title": "Audio", "path": "/takes/take.wav"})
    assert application.window == 7 and not application.closed
    # a second call over the same file is the editor already open
    assert open_app(a_file(), host=host) is application
    assert len([c for c in host.calls if c[0] == "open"]) == 1


def test_edit_opens_the_take_alone_beside_the_application():
    host = FakeHost()
    view = edit(a_file(), host=host)
    assert host.calls[0] == ("open", "audio", {"title": "Audio", "path": "/takes/take.wav",
                                               "chrome": False})
    assert edit(a_file(), host=host) is view
    assert open_app(a_file(), host=host) is not view, "the application is another window"


def test_a_title_and_layers_are_the_opens():
    host = FakeHost()
    edit(a_file("/takes/other.wav"), host=host, title="other", layers=["spectrogram"])
    assert host.calls[0][2]["title"] == "other"
    assert host.calls[-1][2] == {"do": {"verb": "verb", "call": {
        "verb": "layers", "version": 3, "stack": ["spectrogram"]}}}


def test_a_buffer_is_not_edited():
    class Buffer:
        bufnum = 3

        def set_samples(self, *args):
            pass

    with pytest.raises(TypeError, match="sound files"):
        edit(Buffer(), host=FakeHost())


def test_silence_not_on_disk_opens_as_a_new_file_and_a_compressed_one_opens():
    host = FakeHost()
    open_app(SoundFile.empty(2, 100, SR), host=host)
    assert host.calls[0] == ("open", "audio", {"title": "Audio"})
    assert host.calls[-1][2] == {"do": {"verb": "newFile", "shape": {
        "channels": 2, "frames": 100, "rate": SR}}}
    assert not reads_in_place(a_file("/takes/take.mp3", "mp3"))
    edit(a_file("/takes/take.mp3", "mp3"), host=FakeHost(), open=False)


def test_what_the_editor_holds_is_read_from_the_application():
    editor, host = opened(
        file={"path": "/takes/take.wav", "frames": 24_000, "channels": 1, "rate": SR,
              "codec": "wav", "sample_format": "float"},
        segments={"parts": [{"path": "/takes/take.wav", "start": 0, "frames": 24_000}]})
    file = editor.file
    assert (file.path, file.frames, file.sample_rate) == ("/takes/take.wav", 24_000, SR)
    assert editor.parts == [{"path": "/takes/take.wav", "start": 0, "frames": 24_000}]
    assert editor.cursor == pytest.approx(0.1)
    assert editor.dirty is False
    assert editor.layers == ("waveform",)
    assert (editor.can_undo, editor.can_redo, editor.undo_label) == (True, False, "cut")
    assert ("member", "file") in host.did() and ("query", "history") in host.did()


def test_a_verb_that_needs_a_file_says_none_is_open():
    editor, _ = opened(file={"error": "no file is open"})
    with pytest.raises(ValueError, match="no file is open"):
        _ = editor.file


def test_a_save_waits_for_the_application_and_answers_the_path():
    editor, host = opened(save=lambda call: {"destination": {"path": call["do"]["request"]["path"]}})
    assert editor.save("/takes/out.wav", sample_format="int16") == "/takes/out.wav"
    assert host.calls[-1][2] == {"do": {"verb": "save",
                                        "request": {"format": "int16", "path": "/takes/out.wav"}}}


def test_what_the_application_raises_is_raised():
    editor, _ = opened(save=RuntimeError("the window closed"))
    with pytest.raises(RuntimeError, match="window closed"):
        editor.save()


def test_the_transport_is_the_applications():
    editor, host = opened(playing=True)
    t = editor.transport
    t.play(1.5)
    t.locate(0.25)
    t.loop(0.5, 1.0)
    assert t.span == (0.5, 1.0) and t.looping is False and t.playing is True
    assert [c[2]["do"] for c in host.calls if c[0] == "call" and "do" in c[2]][:5] == [
        {"verb": "play", "at": 1.5},
        {"verb": "locate", "at": 0.25},
        {"verb": "span", "show": True, "span": [0.5, 1.0]},
        {"verb": "looping", "on": True},
        {"verb": "playing"},
    ]


def test_what_is_marked_is_the_span_over_the_file():
    editor, host = opened(
        file={"path": "/takes/take.wav", "frames": 48_000, "channels": 1, "rate": SR,
              "codec": "wav", "sample_format": "float"})
    marked = editor.selected
    assert marked.start == 24_000 and marked.duration == pytest.approx(0.5)
    assert marked.source.path == "/takes/take.wav"
    editor.select(Segment(marked.source, 4_800, 0.2))
    assert host.calls[-1][2] == {"do": {"verb": "span", "show": True, "span": [0.1, 0.30000000000000004]}}
    editor.unselect()
    assert host.calls[-1][2] == {"do": {"verb": "span", "show": True, "span": None}}


def test_an_undo_is_the_windows_event_against_the_version_now():
    editor, host = opened()
    assert editor.undo() is True
    assert host.calls[-1][2] == {"do": {"verb": "event", "addr": "/gui_event",
                                        "args": [7, 0, 3, "undo"]}}
    # nothing to redo asks nothing of the take
    before = len(host.calls)
    assert editor.redo() is False
    assert all("do" not in c[2] for c in host.calls[before:])


def test_a_state_of_the_history_is_the_windows_event_too():
    editor, host = opened(history={
        "version": 5, "canUndo": True, "canRedo": True, "undoLabel": "cut",
        "redoLabel": "paste", "entries": ["cut", "paste"], "state": 1})
    assert (editor.history_entries, editor.history_state) == (["cut", "paste"], 1)
    assert editor.go_to_state(0) is True
    assert host.calls[-1][2] == {"do": {"verb": "event", "addr": "/gui_event",
                                        "args": [7, 0, 5, "go_to_state:0"]}}
    # the state it is in, and one past the last, which is the last
    assert editor.go_to_state(1) is False
    assert editor.go_to_state(9) is True


def test_the_windows_verbs_go_to_its_window():
    editor, host = opened()
    editor.cut()
    editor.reverse()
    assert host.verbs == [(7, "cut"), (7, "reverse")]


def test_a_channel_refused_is_raised():
    editor, _ = opened(verb={"reason": "the take has 1 channel"})
    with pytest.raises(ValueError, match="1 channel"):
        editor.fold_channel(3)


def test_the_channels_an_edit_acts_on_are_the_windows():
    editor, host = opened(edited_channels={"channels": [0, 1]}, verb={})
    assert editor.edited_channels == [0, 1]
    editor.edit_channels([1])
    assert host.calls[-1][2]["do"]["call"]["verb"] == "edit_channels"
    assert host.calls[-1][2]["do"]["call"]["channels"] == [1]
    editor.edit_channels()
    assert host.calls[-1][2]["do"]["call"]["channels"] == []


def test_how_the_take_is_listened_to_is_the_windows():
    editor, host = opened(listening={"listening": {"gain": 1.0, "speed": 1.5}}, verb={})
    assert editor.listening == {"gain": 1.0, "speed": 1.5}
    editor.set_listening(speed=2, gain=0.5)
    said = host.calls[-1][2]["do"]["call"]
    assert (said["verb"], said["speed"], said["gain"]) == ("set_listening", 2, 0.5)
    editor.next_view()
    assert host.calls[-1][2]["do"]["call"]["verb"] == "next_view"


def test_a_region_is_selected_and_edited():
    region = {"start": 1.0, "end": 2.0, "low": 300.0, "high": 600.0, "mask": None}
    editor, host = opened(region={"region": region}, spectral={"spectral": {"tool": "box"}},
                          verb={}, act={"changed": True})
    editor.set_spectral(tool="box", db=6)
    assert host.calls[-1][2]["do"]["call"]["tool"] == "box"
    assert editor.spectral == {"tool": "box"}
    editor.select_region(1, 2, 300, 600, mask=[[1, 0]])
    said = host.calls[-1][2]["do"]["call"]
    assert (said["low"], said["high"], said["mask"]) == (300.0, 600.0, [[True, False]])
    assert editor.region == region
    assert editor.spectral_attenuate(db=20) is True
    said = host.calls[-1][2]["do"]["call"]
    assert (said["verb"], said["db"]) == ("spectral_attenuate", 20)


def test_a_region_is_heard_alone_and_measured():
    statistics = {"channels": [{"channel": 0, "peak": 0.25, "rms": 0.1, "energy": 0.01}]}
    editor, host = opened(hearing_region={"on": True}, verb={},
                          measureRegion={"destination": {"statistics": statistics}})
    editor.hear_region(True)
    assert host.calls[-1][2]["do"]["call"]["verb"] == "hear_region"
    assert host.calls[-1][2]["do"]["call"]["on"] is True
    assert editor.hearing_region is True
    assert editor.measure_region() == statistics
    assert host.calls[-1][2] == {"do": {"verb": "measureRegion"}}


def test_the_envelope_is_one_action():
    editor, host = opened(act={"changed": True})
    assert editor.set_envelope([0, 1, 1, 0]) is True
    assert host.calls[-1][2] == {"do": {"verb": "act", "call": {
        "verb": "setautomation", "points": [0.0, 1.0, 1.0, 0.0]}}}


def test_the_process_in_hand_is_worked_by_its_verbs():
    from clausters.document import Effect

    editor, host = opened(act={"changed": True}, in_hand={
        "process": "processes", "hearing": True,
        "processes": [{"id": 3, "def": "darken", "values": {"freq": 600.0}}]})
    assert editor.in_hand == "processes"
    assert editor.hearing is True
    [effect] = editor.processes
    assert (effect.id, effect.def_name, effect.values) == (3, "darken", {"freq": 600.0})
    editor.processes = ["darken", Effect(def_name="echo")]
    written = host.calls[-1][2]["do"]["call"]
    assert written["verb"] == "set_processes"
    assert [(e["id"], e["def"]) for e in written["processes"]] == [(1, "darken"), (2, "echo")]
    editor.hear_process(False)
    assert host.calls[-1][2]["do"]["call"] == {"verb": "hear_process", "on": False}
    for act in (editor.apply, editor.reset_process, editor.cancel_process):
        assert act() is True
        assert host.calls[-1][2]["do"]["call"] == {"verb": act.__name__}


def test_the_markers_are_one_action():
    editor, host = opened(act={"changed": True})
    assert editor.set_markers([(0.5, "verse", "#ff0000"), (0.1, None)]) is True
    assert host.calls[-1][2] == {"do": {"verb": "act", "call": {
        "verb": "setmarkers",
        "markers": [[0.5, "verse", "#ff0000"], [0.1, None, None]]}}}


def test_what_a_hand_does_to_the_take_is_one_action_each():
    editor, host = opened(act={"changed": True})
    assert editor.draw([(10, 0.5), (14.2, -0.5)]) is True
    assert host.calls[-1][2]["do"]["call"] == {
        "verb": "draw", "channel": 0, "points": [[10, 0.5], [14, -0.5]]}
    assert editor.move_sample(40, 0.25, channel=1) is True
    assert host.calls[-1][2]["do"]["call"] == {
        "verb": "sample", "channel": 1, "frame": 40, "value": 0.25}
    other = SoundFile("/takes/other.wav", 96_000, 2, SR, "wav", "float")
    assert editor.insert(Segment(other, 4_800, 0.5), 100) is True
    assert host.calls[-1][2]["do"]["call"] == {"verb": "insert", "at": 100, "part": {
        "path": "/takes/other.wav", "start": 4_800, "frames": 24_000,
        "source_channels": 2, "source_frames": 96_000, "source_rate": SR}}
    with pytest.raises(ValueError, match="write the samples"):
        editor.insert(Segment(SoundFile.empty(1, 100, SR), 0, 0.001), 0)


def test_a_stroke_refused_is_raised():
    editor, _ = opened(act={"reason": "the stroke is outside the take"})
    with pytest.raises(ValueError, match="outside"):
        editor.draw([(0, 0.5)], channel=3)


def test_closing_asks_the_application_and_the_window_goes_when_it_says():
    editor, host = opened()
    editor.close()
    assert host.calls[-1][2] == {"do": {"verb": "close"}}
    assert not editor.closed, "the window goes when the host says so"
    host._open.discard(7)
    assert editor.closed
    before = len(host.calls)
    editor.close()
    assert len(host.calls) == before, "a closed editor asks nothing"


def test_an_editor_not_opened_says_so():
    editor = AudioEditor(a_file())
    assert editor.closed and editor.window is None
    with pytest.raises(RuntimeError, match="open"):
        _ = editor.file


def test_a_script_does_to_a_take_what_a_hand_does(gui_host, tmp_path):
    """Against a real host: a stroke, a sample moved and a span of a file put
    in, each the hand's own edit, read back as samples and undone a step
    each."""
    from array import array

    from conftest import opened as opened_in

    take = SoundFile.write(str(tmp_path / "take.wav"), array("f", [0.0] * 1000), 1, SR,
                           sample_format="float")
    other = SoundFile.write(str(tmp_path / "other.wav"), array("f", [0.75] * 200), 1, SR,
                            sample_format="float")
    editor = opened_in(gui_host, AudioEditor(take))
    assert editor.draw([(10, 0.5), (14, -0.5)])
    assert editor.move_sample(40, 0.25)
    assert editor.insert(Segment(other, 20, 30 / SR), 0)
    assert editor.parts[0]["path"] == other.path and editor.parts[0]["start"] == 20
    held = editor.read()[0].read()
    assert len(held) == 1030
    assert list(held[:30]) == [0.75] * 30
    assert [round(x, 3) for x in held[40:45]] == [0.5, 0.25, 0.0, -0.25, -0.5]
    assert held[70] == 0.25
    with pytest.raises(ValueError, match="outside the take"):
        editor.draw([(0, 0.5)], channel=3)
    for _ in range(3):
        assert editor.undo()
    assert len(editor.parts) == 1

    # the level of what is selected: nothing without a selection, and a
    # normalize to the loudest sample of the span alone
    for refused in (lambda: editor.gain(6.0), editor.normalize):
        with pytest.raises(ValueError, match="select the span"):
            refused()
    assert editor.draw([(10, 0.5), (14, -0.5)])
    assert editor.move_sample(400, 0.9)
    editor.transport.span = (0.0, 100 / SR)
    assert editor.normalize(-6.0)
    assert editor.history_entries[-1] == "normalize to -6 dB"
    held = editor.read()[0].read()
    assert max(map(abs, held[:100])) == pytest.approx(10 ** (-6 / 20), abs=1e-6)
    assert held[400] == pytest.approx(0.9), "what is not selected is as it was"
    assert not editor.normalize(-6.0) or abs(max(editor.read()[0].read()[:100])) < 0.502
    assert editor.gain(12.0)
    assert editor.history_entries[-1] == "gain +12 dB"
    assert max(editor.read()[0].read()[:100]) == pytest.approx(10 ** (6 / 20), abs=1e-5)
    editor.transport.span = (500 / SR, 600 / SR)
    entries = len(editor.history_entries)
    assert editor.normalize() is False, "a silent span has no gain"
    assert len(editor.history_entries) == entries
    editor.close()
