"""Automatic widget-id allocation and the handle layer.

The client owns the GUI's id namespace the way it owns node ids: a recycling
allocator (`GuiIdAllocator`), ids filled in place for id-less widgets, freed
subtrees returned to the pool, and a name -> handle map so a script never writes
or matches an integer. Pure-unit -- a stub OSC interface captures the wire; no
live host.
"""

from clausters.gui import GuiHost, WidgetHandle, guidef
from clausters.gui.guidef import button, knob, panel, window
from clausters.gui.ids import GuiIdAllocator


class _Recorder:
    """A stub OSC interface capturing what GuiHost would send."""

    def __init__(self):
        self.sent = []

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


def _host() -> GuiHost:
    host = GuiHost("127.0.0.1", 57990)
    host._osc = _Recorder()
    return host


# ---- the allocator ----

def test_allocator_recycles_within_a_bounded_window():
    # A small window makes the recycling observable: ids stay in [base, base+cap)
    # and a freed id is reused once the high-water mark reaches the top.
    a = GuiIdAllocator(base=1000, capacity=3)
    ids = [a.alloc() for _ in range(3)]
    assert ids == [1000, 1001, 1002]
    assert a.in_use == 3
    a.free(1001)
    assert a.in_use == 2
    assert a.alloc() == 1001  # the window is full, so the freed id comes back
    assert a.in_use == 3


def test_allocator_exhaustion_raises():
    import pytest

    a = GuiIdAllocator(base=1000, capacity=2)
    a.alloc()
    a.alloc()
    with pytest.raises(RuntimeError):
        a.alloc()


def test_allocator_ignores_ids_it_never_handed_out():
    a = GuiIdAllocator()
    a.alloc()
    a.free(5)          # a hand-picked id below the base: not ours
    a.free(999_999_999)  # above the window: not ours
    assert a.in_use == 1


# ---- ids assigned per instance, freed subtree recycled ----

def test_close_returns_the_whole_subtree_to_the_pool():
    host = _host()
    win = host.open(window(panel(button())))
    assert host._alloc.in_use == 3          # the window, the panel, the button
    host.close(win)
    assert host._alloc.in_use == 0
    assert int(win) not in host._open


def test_redefine_recycles_the_old_subtree_instead_of_climbing():
    host = _host()
    win = host.open(window(panel(button(), button())))
    in_use = host._alloc.in_use
    # Re-define the same window with an equally sized tree: the old subtree's
    # ids return to the pool first, so the count does not climb.
    host.define(int(win), window(panel(button(), button())))
    assert host._alloc.in_use == in_use


# ---- the name -> handle map ----

def test_names_resolve_to_handles_and_never_ride_the_wire():
    host = _host()
    k = knob(name="cutoff", label="freq")
    win = host.open(window(k))
    # Subscript and attribute both resolve to the assigned id.
    assert isinstance(win["cutoff"], WidgetHandle)
    assert win["cutoff"].id >= 1000 and win["cutoff"].id != int(win)
    assert win.cutoff.id == win["cutoff"].id
    assert "cutoff" in win and win.names() == ["cutoff"]
    assert "id" not in k, "the id is the instance's, not the document's"
    # The client-only name is stripped from the /gui_def JSON.
    addr, _id, js = host._osc.sent[0][0], host._osc.sent[0][1], host._osc.sent[0][2]
    assert addr == "/gui_def"
    assert '"name"' not in js and "cutoff" not in js


def test_missing_name_is_a_keyerror_listing_the_names():
    host = _host()
    win = host.open(window(knob(name="cutoff")))
    try:
        win["nope"]
    except KeyError as e:
        assert "cutoff" in str(e)
    else:
        raise AssertionError("expected KeyError for an unknown name")


# ---- the handle delegates to the host ----

def test_handle_set_and_bind_delegate_to_the_host():
    host = _host()
    win = host.open(window(knob(name="k")))
    host._osc.sent.clear()
    win["k"].set(value=3.0).bind("/node_set", 1001, "freq")
    kinds = [msg[0] for msg in host._osc.sent]
    assert kinds == ["/gui_set", "/gui_bind"]
    assert host._osc.sent[0][1] == win["k"].id  # addressed by the resolved id


def test_handle_free_recycles_and_leaves_no_dangling_edge():
    host = _host()
    win = host.open(window(knob(name="k"), button(name="b")))
    kid = win["k"].id
    win["k"].free()
    assert not host._alloc._registry.contains(kid) or host._alloc.in_use == 2
    # The other widget still resolves.
    assert win["b"].id != kid


# ---- event dispatch to the handle callbacks ----

def test_dispatch_routes_event_and_close_to_the_callbacks():
    host = _host()
    win = host.open(window(button(name="go")))
    seen = []
    win["go"].on_event(lambda *payload: seen.append(payload))
    closed = []
    win.on_closed(lambda: closed.append(True))

    # ``<id> <seq> <version> <payload...>``: the stamp and the version the gesture
    # was made against are the second and third arguments of every event, and a
    # callback is handed the payload -- those two are the host's bookkeeping,
    # answered by `ack` rather than by a widget's handler.
    assert host.dispatch("/gui_event", [win["go"].id, 3, 7, 1]) is True
    assert seen == [(1,)]
    assert host.last_seq == 3
    assert host.last_version == 7
    # A view's tagged edit-back forwards the tag and the flat values.
    host.dispatch("/gui_event", [win["go"].id, 4, 7, "points", 0.0, 1.0])
    assert seen[-1] == ("points", 0.0, 1.0)
    assert host.last_seq == 4

    assert host.dispatch("/gui_closed", [int(win)]) is True
    assert closed == [True]
    assert int(win) not in host._open


def test_dispatch_ignores_an_unregistered_id():
    host = _host()
    host.open(window(button(name="go")))
    assert host.dispatch("/gui_event", [999_999, 1]) is False


def test_clearing_an_event_handler_with_none():
    host = _host()
    win = host.open(window(button(name="go")))
    seen = []
    h = win["go"]
    h.on_event(lambda *p: seen.append(p))
    h.on_event(None)
    assert host.dispatch("/gui_event", [h.id, 1]) is False
    assert seen == []


def test_every_widget_builder_takes_a_name_without_an_id():
    # A named widget must never require an id positionally -- the whole point of
    # naming it. This guards every builder at once (a missing default surfaces as
    # a TypeError only at call time, not at import).
    from clausters.gui import guidef as g

    # (builder, extra required kwargs) -- every one takes a name alone
    # and nothing else.
    cases = [
        (g.label, {}), (g.knob, {}), (g.slider, {}), (g.number, {}),
        (g.button, {}), (g.toggle, {}), (g.text, {}), (g.choice, {}),
        (g.waveform, {}), (g.spectrogram, {}), (g.meter, {}),
        (g.scope, {}), (g.phasescope, {}), (g.spectrum, {}), (g.nodetree, {}),
        (g.bpf, {}), (g.plot, {}), (g.canvas, {}), (g.score, {}), (g.piano, {}),
        (g.patch, {}), (g.panel, {}), (g.scroll, {}),
    ]
    host = _host()
    children = [b(name=f"w{i}", **kw) for i, (b, kw) in enumerate(cases)]
    win = host.open(window(*children))
    for i in range(len(cases)):
        assert win[f"w{i}"].id >= 1000, cases[i][0].__name__
    assert '"name"' not in host._osc.sent[0][2]


def test_to_json_strips_names_even_without_the_host_walk():
    # A direct serialization (no GuiHost) must not leak the client-only name.
    js = guidef.to_json(window(knob(name="cutoff"), panel(button(name="b"))))
    assert "name" not in js and "cutoff" not in js


def test_the_quit_hooks_answer_the_hosts_question():
    """The host asks the quit; the client's hooks do its own end: `save`
    is answered with ``saved`` on the dock, `quit` ends, `unsaved` hears what
    the applications would lose, and `own_unsaved` declares the client's."""
    import json

    host = _host()
    ended, told, asked = [], [], []

    def save(document):
        asked.append(document)
        return False

    host._on_quit = (lambda: ended.append(True), save, told.append)
    declared = [{"window": 4, "title": "a.py"}, "notes"]
    host.own_unsaved(declared)
    assert host._osc.sent[-1][0] == "/gui_dock"
    assert json.loads(host._osc.sent[-1][2]) == {"verb": "own_unsaved", "unsaved": declared}
    host.own_kept({"text": "x = 1"})
    assert json.loads(host._osc.sent[-1][2]) == {"verb": "own_kept", "kept": {"text": "x = 1"}}
    left = []
    host._on_left = left.append
    assert host.dispatch("/gui_dock_left", ['{"kept": [{"text": "x = 1"}]}'])
    assert left == [[{"text": "x = 1"}]]
    listed = [{"window": 7, "title": "Audio"}]
    assert host.dispatch("/gui_dock_unsaved", [json.dumps({"unsaved": listed})])
    assert told == [listed]
    call = {"do": "save", "window": 4, "title": "a.py"}
    assert host.dispatch("/gui_dock_quit", [json.dumps(call)])
    assert asked == [{"window": 4, "title": "a.py"}]
    assert json.loads(host._osc.sent[-1][2]) == {"verb": "saved", "saved": False}
    assert not ended
    assert host.dispatch("/gui_dock_quit", ['{"do": "quit"}'])
    assert ended == [True]
