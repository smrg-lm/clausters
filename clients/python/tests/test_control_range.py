"""A widget is built from the control it drives, and the control may say how
it is drawn.

What a def knows about a control is its **name** (what `/node_set` addresses)
and its **default**; a widget built from one reads those instead of being handed
the same strings twice. How a knob is drawn is the control's to say only when
its def says it: a FaustDef's slider brings its range, a SynthDef's control may
declare one beside its default (`control("freq", 440, min=20, max=20000)`), and
otherwise the widget spells it. The range is display: nothing on the server
holds a `/node_set` to it.
"""

import pytest

from clausters.defs import FaustDef, GraphDef, SynthDef, control, out, sine
from clausters.defs.signals import checkbox, hslider
from clausters.gui import button, knob, number, slider, toggle, view


def _voice():
    freq = control("freq", 220.0)
    amp = control("amp", 0.2)
    return SynthDef("voice", out(0.0, sine(freq=freq) * amp)), freq, amp


# ---- the three families answer with one shape ----

def test_a_synthdefs_controls_are_a_name_and_a_default():
    sd, _, _ = _voice()
    assert [c.name for c in sd.controls] == ["freq", "amp"]
    assert sd["amp"].default == 0.2
    assert sd["freq"].range is None, "a graph control declares no range"


def test_a_faustdefs_controls_bring_their_range_from_the_dsp():
    """Faust declares init/min/max/step where the control is written, which is
    why this family was the only one filling the slot before."""
    fd = FaustDef.from_signals("f", [hslider("cutoff", 800.0, 20.0, 20_000.0, 1.0)
                                     * checkbox("go")])
    assert fd["cutoff"].range == (20.0, 20_000.0) and fd["cutoff"].step == 1.0
    assert fd["cutoff"].default == 800.0
    assert fd["go"].range == (0.0, 1.0), "a checkbox is a 0/1 control"


def test_a_graphdefs_ports_are_a_name_a_default_and_what_they_drive():
    g = GraphDef("g")
    m = g.add("voice")
    g.port("mix", m.amp, default=0.5)
    assert g["mix"].default == 0.5 and g["mix"].range is None
    assert g["mix"].targets == ((0, "amp", 1.0, 0.0),)


def test_a_missing_control_names_the_ones_there_are():
    sd, _, _ = _voice()
    with pytest.raises(KeyError, match="freq, amp"):
        sd["cutoff"]


def test_a_control_says_how_it_is_drawn_without_shadowing_its_operators():
    """`min`/`max` on a signal are the binary operators, so what a control says
    about its drawing lives in `display` and never in an attribute of either
    name."""
    c = control("freq", 220.0, min=20.0, max=2000.0, warp="exp", unit="Hz")
    assert c.display == {"min": 20.0, "max": 2000.0, "warp": "exp", "unit": "Hz"}
    assert c.min(2.0).kind == "BinaryOpUGen"
    assert c.max(2.0).kind == "BinaryOpUGen"


def test_what_a_control_says_rides_its_def():
    """The def carries the drawing to the server, which reports it back in
    `/def_query`; a control that says nothing sends nothing."""
    freq = control("freq", 440.0, min=30.0, max=18000.0, step=1.0, warp="exp", unit="Hz")
    spec = SynthDef("ranged", out(0, sine(freq) * control("amp", 0.1))).spec()
    assert spec["controls"][0] == dict(name="freq", default=440.0, min=30.0,
                                       max=18000.0, step=1.0, warp="exp", unit="Hz")
    assert set(spec["controls"][1]) <= {"name", "default", "rate", "lag", "lag_down"}


def test_a_widget_starts_from_the_range_its_control_declares():
    k = knob(control("freq", 440.0, min=20.0, max=2000.0, warp="exp"))
    assert (k["min"], k["max"], k["warp"]) == (20.0, 2000.0, "exp")


# ---- a widget built from a control ----

def test_a_knob_is_built_from_the_control_it_drives():
    _, freq, _ = _voice()
    k = knob(freq, min=110.0, max=880.0)
    assert k["name"] == "freq" and k["label"] == "freq"
    assert (k["min"], k["max"], k["value"]) == (110.0, 880.0, 220.0)
    assert k["default"] == 220.0, "what a double click puts back"


def test_a_widget_takes_a_control_off_any_def():
    sd, _, _ = _voice()
    assert slider(sd["amp"], min=0.0, max=1.0)["value"] == 0.2
    assert number(sd["freq"], min=110.0, max=880.0)["name"] == "freq"


def test_a_whole_surface_is_derived_from_the_def():
    sd, _, _ = _voice()
    knobs = [knob(c, min=0.0, max=1000.0) for c in sd.controls]
    assert [k["name"] for k in knobs] == ["freq", "amp"]


def test_a_keyword_wins_over_what_the_control_says():
    """The control says what it is; the call says how to draw it."""
    _, _, amp = _voice()
    assert slider(amp, label="level", min=0.0, max=1.0)["label"] == "level"
    fd = FaustDef.from_signals("f", [hslider("cut", 800.0, 20.0, 20_000.0, 1.0)])
    assert knob(fd["cut"], max=2.0)["max"] == 2.0, "the call wins over Faust's own"


def test_a_control_with_no_range_says_so_instead_of_being_guessed_at():
    """Which is every control but a Faust parameter: the widget spells it."""
    with pytest.raises(ValueError, match="no range to be drawn over"):
        knob(control("x", 0.0))
    assert knob(control("x", 0.0), min=0.0, max=1.0)["name"] == "x"


def test_a_toggle_needs_no_range():
    assert toggle(control("bypass", 0.0))["value"] == 0
    assert toggle(control("bypass", 1.0))["value"] == 1


# ---- what kind of thing a button is ----

def test_a_button_is_built_from_the_control_it_drives():
    """A gate is a control like any other: the button takes it positionally and
    reads the name `/node_set` addresses."""
    gate = control("gate", 0.0)
    b = button(gate, label="hold")
    assert b["name"] == "gate" and b["label"] == "hold"
    assert "value" not in b, "a button holds nothing between presses"
    assert "mode" not in b, "the gate is the default and rides as an absence"


def test_the_bang_is_a_press_against_a_trigger():
    """`press` sends `on` and nothing after it, which is a bang only where
    something returns to zero on its own."""
    trig = control("fire", 0.0, rate="tr")
    b = button(trig, mode="press")
    assert b["mode"] == "press" and b["name"] == "fire"


def test_a_press_button_refuses_a_control_that_holds_what_it_is_sent():
    """The one refusal this widget makes: the press would leave `on` standing
    forever, so the pair is a category error rather than a preference."""
    with pytest.raises(ValueError, match="would leave it at `on` forever"):
        button(control("gate", 0.0), mode="press")
    # A button driving no control has no such trouble: one `/gui_event` message
    # *is* an event, so nothing holds anything.
    assert button(mode="press", label="fire")["mode"] == "press"


def test_an_unknown_button_mode_says_which_two_there_are():
    with pytest.raises(ValueError, match="unknown button mode"):
        button(label="x", mode="click")


def test_the_two_values_a_switch_sends_are_a_pair_and_not_a_range():
    """A bypass lives at 0.0/0.7 and a mode at 1/2, and neither is a span a
    widget could be drawn over."""
    assert toggle(control("byp", 0.0), on=0.7, off=0.0)["on"] == 0.7
    b = button(control("duck", 0.0), on=0.7, off=0.0)
    assert (b["on"], b["off"]) == (0.7, 0.0)
    assert "min" not in b and "max" not in b


def test_something_that_is_not_a_control_is_refused():
    for build in (knob, toggle, button):
        with pytest.raises(TypeError, match="not a def's control"):
            build(7)


# ---- the binding is made against the control ----

def _bound_host(port):
    from clausters.gui import GuiHost

    host = GuiHost("127.0.0.1", port)
    host._osc = _Recorder()
    return host


class _Recorder:
    def __init__(self):
        self.sent = []

    def start(self):
        return self

    def send_msg(self, target, *args):
        self.sent.append(args)

    def fileno(self):
        # An interface with no descriptor -- the loop waits on it "blind",
        # through `recv`, exactly as `OscInterface` allows.
        return None

    def recv(self, timeout=0.0):
        import time as _time

        _time.sleep(timeout)            # a carrier that waits, and says nothing
        return None


# ---- what the hand did, as against what the widget is worth ----

def test_the_three_interface_verbs_route_by_tag():
    """`press`, `release` and `click` are the hand's three events, and each
    reaches its own verb."""
    host = _bound_host(57991)
    win = view(button(label="go", name="go")).open(host=host)
    seen = []
    win["go"].on_press(lambda: seen.append("press"))
    win["go"].on_release(lambda: seen.append("release"))
    win["go"].on_click(lambda: seen.append("click"))
    wid = win._names["go"]
    for tag in ("press", "release", "click"):
        host.dispatch("/gui_event", [wid, 1, 0, tag])
    assert seen == ["press", "release", "click"]


def test_a_press_the_hand_slid_off_never_reaches_on_click():
    """The cancellation: the host reports the release and not the click, so the
    command simply does not run."""
    host = _bound_host(57992)
    win = view(button(label="go", name="go")).open(host=host)
    ran = []
    win["go"].on_click(lambda: ran.append("clicked"))
    win["go"].on_release(lambda: ran.append("released"))
    wid = win._names["go"]
    host.dispatch("/gui_event", [wid, 1, 0, "press"])
    host.dispatch("/gui_event", [wid, 2, 0, "release"])
    assert ran == ["released"], "the press was abandoned, so nothing was commanded"


def test_on_event_is_the_raw_stream_and_still_sees_everything():
    """The two vocabularies are additive: a script may read the value, the
    hand's events, or both on one widget."""
    host = _bound_host(57993)
    win = view(button(label="go", name="go")).open(host=host)
    raw, clicks = [], []
    win["go"].on_event(lambda *payload: raw.append(payload))
    win["go"].on_click(lambda: clicks.append(1))
    wid = win._names["go"]
    host.dispatch("/gui_event", [wid, 1, 0, 1])          # the value
    host.dispatch("/gui_event", [wid, 2, 0, "click"])    # the command
    assert raw == [(1,), ("click",)]
    assert clicks == [1]


def test_a_redraw_keeps_the_interface_handlers():
    """A callback belongs to the widget the *name* points at, so a redrawn
    window is not a button that stopped working."""
    host = _bound_host(57994)
    win = view(button(label="go", name="go")).open(host=host)
    ran = []
    win["go"].on_click(lambda: ran.append(1))
    before = win._names["go"]
    host.define(int(win), view(button(label="go again", name="go")))
    assert win._names["go"] != before, "a redraw takes fresh ids, which is the point"
    host.dispatch("/gui_event", [win._names["go"], 1, 0, "click"])
    assert ran == [1]


def test_the_three_verbs_clear_with_none():
    host = _bound_host(57995)
    win = view(button(label="go", name="go")).open(host=host)
    ran = []
    win["go"].on_click(lambda: ran.append(1))
    win["go"].on_click(None)
    host.dispatch("/gui_event", [win._names["go"], 1, 0, "click"])
    assert ran == []


def test_the_whole_surface_binds_in_one_verb():
    """A widget built from a control already knows what it drives, so the
    binding stops being a string typed twice."""
    from clausters.gui import view

    sd, freq, amp = _voice()
    host = _bound_host(57988)
    w = view(knob(freq, min=110.0, max=880.0),
             slider(amp, min=0.0, max=1.0)).open(host=host)

    host._osc.sent.clear()
    w.bind(1001)
    assert sorted(host._osc.sent) == sorted([
        ("/gui_bind", w["freq"].id, "server", "/node_set", 1001, "freq"),
        ("/gui_bind", w["amp"].id, "server", "/node_set", 1001, "amp"),
    ])


def test_a_widget_named_apart_from_its_control_still_binds_the_control():
    """The name is the handle's index and the control is what the server is
    told; they are usually the same string and need not be."""
    from clausters.gui import view

    _, freq, _ = _voice()
    host = _bound_host(57987)
    w = view(knob(freq, name="pitch", min=110.0, max=880.0)).open(host=host)

    host._osc.sent.clear()
    w.bind(1002)
    assert host._osc.sent == [("/gui_bind", w["pitch"].id, "server",
                               "/node_set", 1002, "freq")]
    assert w.controls == {"pitch": "freq"}


def test_unbind_gives_every_control_widget_back_to_the_script():
    from clausters.gui import view

    _, freq, amp = _voice()
    host = _bound_host(57986)
    w = view(knob(freq, min=110.0, max=880.0),
             slider(amp, min=0.0, max=1.0)).open(host=host)

    host._osc.sent.clear()
    w.bind(1003).unbind()
    assert [m for m in host._osc.sent if len(m) == 2] == [
        ("/gui_bind", w["freq"].id), ("/gui_bind", w["amp"].id)]


def test_a_window_with_no_control_widget_says_so():
    from clausters.gui import label, view

    host = _bound_host(57985)
    w = view(label("nothing to bind")).open(host=host)
    with pytest.raises(ValueError, match="nothing to bind"):
        w.bind(1004)


def test_a_redraw_keeps_the_window_bindable():
    """The handle is refreshed in place on a redefine, and its controls with it
    -- a rebound window must not be wiring ids that recycled."""
    from clausters.gui import view

    _, freq, _ = _voice()
    host = _bound_host(57984)
    w = view(knob(freq, min=110.0, max=880.0)).open(host=host)
    host.define(int(w), view(knob(freq, min=110.0, max=880.0)))

    host._osc.sent.clear()
    w.bind(1005)
    assert host._osc.sent == [("/gui_bind", w["freq"].id, "server",
                               "/node_set", 1005, "freq")]


def test_bind_takes_a_node_or_a_bare_id():
    """A `Synth` is what a script holds; an id is what a responder reports."""
    from clausters.gui import view

    _, freq, _ = _voice()
    host = _bound_host(57983)
    w = view(knob(freq, min=110.0, max=880.0)).open(host=host)

    class _FakeNode:
        id = 2001

    host._osc.sent.clear()
    w.bind(_FakeNode())
    assert host._osc.sent[0][4] == 2001
