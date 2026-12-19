"""A node's generic editor: the core's window from a def's controls, and the
text verbs it reads a value with."""

import socket
import time
from dataclasses import asdict

import pytest

from clausters import _native
from clausters.defs import Node, SynthDef, control, out, sine
from clausters.defs.info import ControlInfo
from clausters.gui import edit
from clausters.gui.editing import NodeEditor


def _rows(answer: dict) -> list:
    return [row for row in answer["contents"]["children"] if row["type"] == "layout"]


def test_a_def_s_controls_become_a_window_bound_to_the_node():
    """What a SynthDef declares is what the window draws: a slider over the
    declared range, a toggle for a switch, the conventional range for a name
    that declares none -- each bound straight to the node."""
    freq = control("freq", 660.0, min=220.0, max=1760.0, warp="exp", unit="Hz")
    gate = control("vibrato", 1.0, min=0.0, max=1.0, step=1.0)
    amp = control("amp", 0.1)
    sd = SynthDef("tone", out(0, sine(freq * gate) * amp))
    answer = _native.node_editor(7, "tone", [asdict(c) for c in sd.controls])
    assert answer["window"]["title"] == "tone (7)"
    widgets = {row["children"][1]["name"]: row["children"][1] for row in _rows(answer)}
    slider = widgets["control:freq"]
    assert (slider["type"], slider["min"], slider["max"], slider["warp"]) == (
        "slider", 220.0, 1760.0, "exp")
    assert slider["bind"] == ["/node_set", 7, "freq"]
    assert widgets["control:vibrato"]["type"] == "toggle"
    assert (widgets["control:amp"]["min"], widgets["control:amp"]["max"]) == (0.0, 1.0)
    texts = [row["children"][2] for row in _rows(answer)]
    assert texts[0]["text"] == "660 Hz"
    assert texts[0]["bind"] == ["/node_setText", 7, "freq"]


def test_a_search_and_a_page_are_the_core_s():
    controls = [asdict(ControlInfo(f"p{i}", 0.5, min=0.0, max=1.0)) for i in range(40)]
    first = _native.node_editor(7, "big", controls)
    assert first["pages"] == ["1-16 of 40", "17-32 of 40", "33-40 of 40"]
    last = _native.node_editor(7, "big", controls, page=99)
    assert last["page"] == 2 and len(_rows(last)) == 8
    found = _native.node_editor(7, "big", controls, query="P39")
    assert [row["children"][1]["name"] for row in _rows(found)] == ["control:p39"]


def test_edit_of_a_node_is_its_generic_editor():
    editor = edit(Node(42, server=object()), open=False, title="mine")
    assert isinstance(editor, NodeEditor)
    assert editor.closed and editor.window is None


class _Server:
    """Records what is sent and answers a request with one reply."""

    def __init__(self, reply=None):
        self.sent, self.reply = [], reply

    def send_msg(self, addr, *args):
        self.sent.append((addr, args))

    def request(self, addr, *args, **options):
        self.sent.append((addr, args))
        assert options["match"](self.reply[1])
        return self.reply


def test_the_text_verbs_are_the_wire_s():
    server = _Server(("/node_setText", [42, "freq", "880 Hz", "amp", "0.1"]))
    node = Node(42, server=server)
    node.set_text({"freq": "880 Hz"})
    assert node.get_text("freq", "amp") == {"freq": "880 Hz", "amp": "0.1"}
    assert server.sent == [("/node_setText", (42, "freq", "880 Hz")),
                           ("/synth_getText", (42, "freq", "amp"))]


def _live_or_skip(port: int):
    """A server of this test's own, or a skip where it cannot sound."""
    from clausters.defs import Server

    try:
        return Server("127.0.0.1", port).boot(adopt_default=False)
    except (OSError, RuntimeError) as error:
        pytest.skip(f"no live server here: {error}")


def test_every_view_of_a_node_s_control_agrees_whoever_writes_it():
    """The generic editor, a window of the script's over a parameter and a
    client of its own over one control of a running node: what any of them
    writes the others show, and a hand keeps what it holds until it leaves."""
    from clausters.base import _osclib
    from clausters.defs import Synth
    from clausters.gui import GuiHost, number, param, slider, view

    server = _live_or_skip(57972)
    host = GuiHost(port=57973)
    other = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        host.boot(server="127.0.0.1:57972", extra_args=["--headless"], adopt_ambient=False)
        freq = control("freq", 660.0, min=220.0, max=1760.0, unit="Hz")
        sd = SynthDef("agreed", out(0, sine(freq) * control("amp", 0.0)))
        sd.send(server)
        node = Synth("agreed", {}, server=server)
        server.sync()
        editor = edit(node, host=host)
        level = param(sd["freq"])
        win = view(slider(level, name="a"), number(level, name="b"),
                   w=400, h=200, status=False).open(host=host)
        level.bind(node)

        def agree(value, *names, within=10.0):
            """Waits for the views ``names`` to show ``value``."""
            views = {"editor": (editor.window["control:freq"], "value"),
                     "a": (win["a"], "value"), "b": (win["b"], "value")}
            deadline = time.monotonic() + within
            while True:
                stand = {n: views[n][0].query(5.0).props[views[n][1]] for n in names}
                if all(abs(v - value) < 0.01 for v in stand.values()):
                    return
                assert time.monotonic() < deadline, f"{stand}, not {value}"
                time.sleep(0.02)

        def node_has(value):
            deadline = time.monotonic() + 10.0
            while True:
                has = float(node.get_text("freq")["freq"].removesuffix(" Hz"))
                if abs(has - value) < 0.001 * value:    # four figures of it
                    return
                assert time.monotonic() < deadline, f"{has}, not {value}"
                time.sleep(0.02)

        agree(660.0, "editor", "a", "b")
        # the script's object, which is a writer as a hand is
        level.value = 880.0
        node_has(880.0)
        agree(880.0, "editor", "a", "b")
        # another client of the server
        other.sendto(_osclib.message("/node_set", node.id, "freq", 990.0), ("127.0.0.1", 57972))
        agree(990.0, "editor", "a", "b")
        # a hand on one view, with that client writing under it
        host.pointer(win, "press", 100.0, 25.0)
        host.pointer(win, "move", 300.0, 25.0)
        held = win["a"].query(5.0).props["value"]
        assert held > 1000.0
        agree(held, "editor", "b")
        node_has(held)
        other.sendto(_osclib.message("/node_set", node.id, "freq", 330.0), ("127.0.0.1", 57972))
        agree(330.0, "editor")
        assert win["a"].query(5.0).props["value"] == pytest.approx(held)
        host.pointer(win, "release", 300.0, 25.0)
        agree(330.0, "editor", "a", "b")
        assert editor.window["text:freq"].query(5.0).props["text"].endswith("Hz")
    finally:
        other.close()
        host.stop()
        server.close()
