"""A parameter: one value that several widgets show (`clausters.gui.param`)."""

import json
import time

import pytest

from clausters.gui import GuiHost, bpf, guidef, knob, param, slider, stack, toggle, view


class _Recorder:
    """A carrier that keeps what is sent and hands over what it is given."""

    def __init__(self):
        self.sent = []
        self.waiting = []

    def start(self):
        return self

    def close(self):
        pass

    def fileno(self):
        return None

    def send_msg(self, target, *args):
        self.sent.append(args)

    def send_bundle(self, target, delay, *messages):
        self.sent.append(("#bundle", *messages))

    def recv(self, timeout=0.0):
        return self.waiting.pop(0) if self.waiting else None


def _host(port: int) -> GuiHost:
    host = GuiHost("127.0.0.1", port)
    host._osc = _Recorder()
    return host


def _event(wid: int, seq: int, *payload) -> bytes:
    from clausters.base import _osclib

    return _osclib.message("/gui_event", wid, seq, 0, *payload)


def _defs(host) -> list:
    return [json.loads(m[2]) for m in host._osc.sent if m[0] == "/gui_def"]


def test_a_def_lists_the_parameters_its_props_name():
    host = _host(57981)
    level = param(0.5, min=0.0, max=2.0, label="level")
    host.open(view(knob(level), slider(level, max=1.0), guidef.waveform(data=[0.0], max=level)))
    tree = _defs(host)[0]
    wid = level._ids[host]
    assert tree["params"] == [{"id": wid, "value": 0.5, "min": 0.0, "max": 2.0, "label": "level"}]
    dial, fader, wave = tree["children"]
    named = {"param": wid}
    assert dial["value"] == fader["value"] == wave["axes"]["y"]["max"] == named
    assert "max" not in dial and fader["max"] == 1.0, "what it does not say is the parameter's"
    assert ("/gui_set", wid, "answers", 1) in host._osc.sent
    # another window over it shows the value it has by then, under one id
    level.value = 0.75
    host.open(view(knob(level)))
    assert _defs(host)[1]["params"][0]["id"] == wid
    assert _defs(host)[1]["params"][0]["value"] == 0.75
    level.free()
    assert host._osc.sent[-1] == ("/gui_free", wid)


def test_a_view_opened_twice_has_a_page_of_its_own_in_each():
    host = _host(57982)
    book = guidef.tabs(guidef.label("one"), guidef.label("two"), titles=["A", "B"], index=1)
    host.open(view(book, book))
    tree = _defs(host)[0]
    pages = []
    for copy in tree["children"]:
        strip, shown = copy["children"]
        assert strip["view"] == "tabs" and strip["options"] == ["A", "B"]
        assert shown["flow"] == "stack" and strip["index"] == shown["index"]
        pages.append(strip["index"]["param"])
    assert pages[0] != pages[1]
    assert [p["value"] for p in tree["params"]] == [1, 1]
    with pytest.raises(ValueError, match="one title per page"):
        guidef.tabs(guidef.label("one"), titles=["A", "B"])
    with pytest.raises(ValueError, match="names a parameter"):
        guidef.to_json(book)
    # one the script holds is the same page wherever it is
    page = param(0)
    host.open(view(guidef.pager(guidef.label("x"), guidef.label("y"), index=page),
                   stack(guidef.label("x"), index=page)))
    assert len(_defs(host)[1]["params"]) == 1


def test_a_handler_is_the_owner_and_every_report_is_answered():
    host = _host(57983)
    level = param(0.5)
    host.open(view(knob(level, name="dial")))
    wid = level._ids[host]
    seen = []

    @level.on_change
    def snap(change):
        seen.append(change)
        level.value = round(level.value * 4) / 4

    host._osc.sent.clear()
    for item in [(1, "begin", 1001), (2, 0.6), (3, 0.75), (4, "end", 1001)]:
        host.deliver("/gui_event", [wid, item[0], 0, *item[1:]])
    assert [(c.phase, c.by) for c in seen] == [
        ("begin", "hand"), ("change", "hand"), ("change", "hand"), ("end", "hand")]
    assert [c.value for c in seen] == [0.5, 0.6, 0.75, 0.75]
    assert level.value == 0.75
    sent = host._osc.sent
    assert sent[1] == ("#bundle", ("/gui_set", wid, "value", 0.5), ("/gui_ack", 2)), "a snap"
    assert sent[2] == ("/gui_ack", 3), "taken as it was reported"

    def refuse(change):
        raise RuntimeError("no")

    level.on_change(None).on_change(refuse)
    with pytest.raises(RuntimeError):
        host.deliver("/gui_event", [wid, 5, 0, 0.1])
    assert level.value == 0.75
    assert sent[-1] == ("#bundle", ("/gui_set", wid, "value", 0.75), ("/gui_ack", 5))


def test_a_script_s_value_is_a_change_too_and_never_calls_itself():
    host = _host(57984)
    a, b = param(0.0), param(0.0)
    host.open(view(knob(a), knob(b)))
    seen = []
    a.on_change(lambda c: (seen.append(c.by), setattr(b, "value", c.value * 2)))
    b.on_change(lambda c: setattr(a, "value", c.value / 2))
    a.value = 0.25
    assert (a.value, b.value, seen) == (0.25, 0.5, ["script"])


def test_what_waits_is_read_before_any_of_it_and_the_newest_value_is_the_one_handed():
    host = _host(57985)
    level = param(0.0)
    win = host.open(view(knob(level), toggle(name="on")))
    wid, other = level._ids[host], win["on"].id
    seen = []
    level.on_change(lambda c: seen.append((c.phase, c.value)))
    # the host's own loop reads them, all at once
    host._osc.waiting = [
        _event(wid, 1, "begin", 5), _event(wid, 2, 0.1), _event(wid, 3, 0.2),
        _event(wid, 4, 0.3), _event(other, 5, 1), _event(wid, 6, 0.4),
        _event(wid, 7, "end", 5)]
    deadline = time.monotonic() + 10.0
    while not (seen and seen[-1][0] == "end") and time.monotonic() < deadline:
        time.sleep(0.005)
    assert [phase for phase, _ in seen] == ["begin", "change", "change", "end"]
    assert [value for _, value in seen] == pytest.approx([0.0, 0.3, 0.4, 0.4])


def test_a_curve_s_points_and_a_control_are_parameters():
    from clausters.defs import control

    shape = param([(0.0, 0.0), (1.0, 1.0)])
    host = _host(57986)
    host.open(view(bpf(points=shape), bpf(points=shape)))
    flat = _defs(host)[0]["params"][0]["value"]
    assert len(flat) == 8 and flat[0] == 0.0
    host.deliver("/gui_event", [shape._ids[host], 1, 0, "points", 0.0, 0.5, 1, 0.0])
    assert shape.value == [0.0, 0.5, 1, 0.0]

    freq = param(control("freq", 220.0, min=110.0, max=880.0))
    win = host.open(view(knob(freq), slider(freq)))
    listed = _defs(host)[1]["params"]
    assert listed[0]["label"] == "freq" and listed[0]["max"] == 880.0
    host._osc.sent.clear()
    win.bind(1000)
    assert host._osc.sent == [
        ("/gui_bind", freq._ids[host], "server", "/node_set", 1000, "freq")], "once"
    freq.bind(1001).bind(1002, "detune").bind("/bus_set", 3)
    assert [m[3:] for m in host._osc.sent[1:]] == [
        ("/node_set", 1001, "freq"), ("/node_set", 1002, "detune"), ("/bus_set", 3)]
    with pytest.raises(ValueError, match="one control of a node"):
        shape.bind(1000)
    with pytest.raises(TypeError, match="no view of a parameter"):
        guidef.button(freq)


def test_one_value_on_the_real_host():
    """The whole chain on a headless host: a hand drags one view, a handler
    snaps it, and every view and every prop that reads it stand at the snap."""
    host = GuiHost(port=57948)
    host.boot(extra_args=["--headless"], adopt_ambient=False)
    try:
        level = param(0.0, min=0.0, max=1.0)
        level.on_change(lambda c: setattr(level, "value", round(level.value * 4) / 4))
        win = view(slider(level, name="a"), slider(level, name="b"),
                   guidef.waveform(name="w", data=[0.0, 1.0], max=level),
                   w=400, h=300, status=False).open(host=host)
        win["a"].query(5.0)
        ended = []
        level.on_change(lambda c: ended.append(c.phase) if c.phase == "end" else None)
        host.pointer(win, "press", 60.0, 25.0)
        for x in range(60, 260, 20):
            host.pointer(win, "move", float(x), 25.0)
        host.pointer(win, "release", 250.0, 25.0)
        deadline = time.monotonic() + 10.0
        while not ended and time.monotonic() < deadline:
            time.sleep(0.01)
        assert ended and level.value in (0.25, 0.5, 0.75)
        # the answer to the end goes as its handlers return, so it may still
        # be on its way
        stands = None
        while time.monotonic() < deadline:
            stands = [win[n].query(5.0).props[p]
                      for n, p in (("a", "value"), ("b", "value"), ("w", "max"))]
            if stands == pytest.approx([level.value] * 3):
                break
        assert stands == pytest.approx([level.value] * 3)
    finally:
        host.stop()


def test_hands_a_handler_and_a_script_at_random_leave_one_value():
    """Two views of one value, dragged at random while a script writes it and a
    handler snaps it: whatever the order, the views, what reads it and the
    object end at one value, and no begin is left without its end."""
    import random

    host = GuiHost(port=57949)
    host.boot(extra_args=["--headless"], adopt_ambient=False)
    try:
        for seed in range(6):
            rng = random.Random(seed)
            level = param(0.0, min=0.0, max=1.0)
            acts = []

            def owner(change, level=level, acts=acts):
                if change.phase != "change":
                    acts.append(change.phase)
                if change.by == "hand":
                    level.value = round(level.value * 8) / 8
                    time.sleep(0.002)

            level.on_change(owner)
            win = view(slider(level, name="a"), slider(level, name="b"),
                       guidef.waveform(name="w", data=[0.0, 1.0], max=level),
                       w=400, h=300, status=False).open(host=host)
            win["a"].query(5.0)
            down = False
            for _ in range(60):
                act = rng.randrange(6)
                if act == 0:
                    level.value = rng.randrange(9) / 8
                elif act == 1:
                    host.pointer(win, "release" if down else "press",
                                 rng.uniform(40.0, 360.0), rng.choice((25.0, 75.0)))
                    down = not down
                else:
                    host.pointer(win, "move", rng.uniform(40.0, 360.0), 25.0)
            if down:
                host.pointer(win, "release", 200.0, 25.0)
            stands = None
            deadline = time.monotonic() + 10.0
            while time.monotonic() < deadline:
                stands = [win[n].query(5.0).props[p]
                          for n, p in (("a", "value"), ("b", "value"), ("w", "max"))]
                if stands == pytest.approx([level.value] * 3) and len(acts) % 2 == 0:
                    break
                time.sleep(0.01)
            assert stands == pytest.approx([level.value] * 3), f"seed {seed}"
            assert acts == ["begin", "end"] * (len(acts) // 2), f"seed {seed}: {acts}"
            win.close()
    finally:
        host.stop()


def test_a_script_s_write_is_not_overtaken_by_the_answer_to_a_hand():
    """A script writes while the host is being answered a hand's report: what
    the host is told last is the value the object has."""
    import threading

    level = param(0.0, min=0.0, max=1.0)
    told = []

    class Host:
        def set(self, _wid, **props):
            told.append(props["value"])

        def _answer_param(self, _seq, _wid, value):
            script = threading.Thread(target=setattr, args=(level, "value", 1.0))
            script.start()
            script.join(0.2)        # it has its time to come first
            told.append(value)
            scripts.append(script)

    scripts = []
    host = Host()
    level._ids[host] = 7

    def snaps(change):
        if change.by == "hand":
            level.value = 0.375

    level.on_change(snaps)
    level._reported(host, 7, 1, [0.4])
    scripts[0].join(5.0)
    assert (told[-1], level.value) == (1.0, 1.0), told


def test_a_saved_def_s_parameter_has_nobody_to_wait_for(tmp_path):
    """A GuiDef on disk with a parameter in it: the host moves every view of it
    with no client's object behind, and a value set later is taken."""
    level = param(0.0, min=0.0, max=1.0, id=50)
    tree = view(slider(level, id=10), slider(level, id=11),
                guidef.waveform(id=12, data=[0.0, 1.0], max=level),
                id=1, w=400, h=300, status=False)
    saved = tmp_path / "defs" / "guidefs"
    saved.mkdir(parents=True)
    (saved / "shared.json").write_text(f'{{"id": 1, "gui": {guidef.to_json(tree)}}}')
    host = GuiHost(port=57950)
    host.boot(extra_args=["--headless", "--data-dir", str(tmp_path)], adopt_ambient=False)
    try:
        host.load("shared")
        _ = host.clock      # its loop reads what comes: events and answers
        host.query(10, 5.0)
        host.pointer(1, "press", 60.0, 25.0)
        host.pointer(1, "move", 250.0, 25.0)
        host.pointer(1, "release", 250.0, 25.0)
        stood = host.query(50, 5.0).props["value"]
        assert stood > 0.3
        for wid, prop in ((10, "value"), (11, "value"), (12, "max")):
            assert host.query(wid, 5.0).props[prop] == pytest.approx(stood)
        host.set(50, value=0.125)
        assert host.query(11, 5.0).props["value"] == pytest.approx(0.125)
    finally:
        host.stop()
