"""The free-standing ``plot``: dispatch, window-tree building and the offline
render paths, without a GUI host process (a fake host captures the tree)."""

import itertools
import os

import pytest

from clausters.gui import guidef
from clausters.plot import PlotWindow, _sequence, plot
from clausters.seq import pseq, pwhite

SR = 48_000.0


def _embed_or_skip():
    try:
        from clausters import _native
        _native.lib()
    except OSError as e:
        pytest.skip(f"clausters-ffi not built: {e}")


class FakeHost:
    """Captures what plot() would send to a GuiHost."""

    def __init__(self):
        self.opened = []
        self.sets = []
        self.closed = []
        self.blobs = []
        self._spilled = {}
        self._ids = itertools.count(1000)

    def alloc_id(self):
        return next(self._ids)

    def open(self, tree, *blobs, id=None):
        self.opened.append(tree)
        self.blobs.append(blobs)
        return 1000

    def set(self, id, **props):
        self.sets.append((id, props))

    def close(self, id):
        self.closed.append(id)


def _plot_widget(tree: dict) -> dict:
    """The window's one child: the `signal` element a plot is -- a trace (or a
    spectrum) that navigates, the audio editor's view, which is the capability
    the wire names rather than a widget of its own."""
    assert tree["type"] == "window"
    (widget,) = tree["children"]
    assert widget["type"] == "signal" and widget["navigable"] == 1
    return widget


def test_guidef_plot_carries_the_new_props():
    w = guidef.plot(id=7, data=[0.0, 1.0], channels=2, view="spectrum",
                    overlay=True, sample_rate=48000.0, min=-2.0, max=2.0,
                    ruler="time", ruler_y="off", fft_size=1024,
                    db_floor=-90.0, db_ceil=-3.0, freq_scale="mel",
                    label="sig")
    assert w["type"] == "signal" and w["navigable"] == 0 and w["id"] == 7
    assert w["view"] == "spectrum" and w["freq_scale"] == "mel"
    assert w["overlay"] == 1 and w["channels"] == 2
    assert w["fft_size"] == 1024 and isinstance(w["fft_size"], int)
    assert (w["axes"]["y"]["min"], w["axes"]["y"]["max"]) == (-2.0, 2.0)
    assert (w["axes"]["x"]["unit"], w["axes"]["y"]["unit"]) == ("time", "off")
    # Omitted props do not ride the wire (auto-fit relies on their absence):
    # with no value range and no ruler named, there is no axis pair at all.
    lean = guidef.plot(id=8, data=[0.5])
    assert "axes" not in lean and lean["view"] == "trace"


def test_sequence_reads_lists_patterns_and_channels():
    # A plain list is one channel, index axis (rate 0).
    samples, channels, rate, label = _sequence([1.0, 2.0, 3.0], n=10)
    assert (samples, channels, rate) == ([1.0, 2.0, 3.0], 1, 0.0)
    assert label == "sequence"
    # A finite pattern is read to its end; an endless one caps at n.
    seq, _, _, _ = _sequence(pseq([1.0, 2.0], repeats=2), n=100)
    assert seq == [1.0, 2.0, 1.0, 2.0]
    capped, _, _, _ = _sequence(pwhite(0.0, 1.0), n=50)
    assert len(capped) == 50
    assert all(0.0 <= v <= 1.0 for v in capped)
    # A list of per-channel rows interleaves (truncated to the shortest).
    inter, channels, _, _ = _sequence([[1.0, 2.0, 3.0], [10.0, 20.0]], n=100)
    assert channels == 2
    assert inter == [1.0, 10.0, 2.0, 20.0]
    # Something with a length is read whole: `n` bounds only what may not end.
    whole, _, _, _ = _sequence([0.5] * 3000, n=1024)
    assert len(whole) == 3000


def test_plot_opens_one_window_with_inline_data():
    host = FakeHost()
    win = plot([40.0, 47.0, 60.0], host=host)
    assert isinstance(win, PlotWindow)
    assert win.id == 1000 and len(host.opened) == 1
    widget = _plot_widget(host.opened[0])
    assert widget["data"] == [40.0, 47.0, 60.0]
    # A sequence has no rate: the x ruler reads index counts. Its values are
    # not audio, which a value axis says, and its range is fitted to them by
    # the host (no min/max on the wire).
    assert widget["axes"]["x"]["unit"] == "samples"
    assert "sample_rate" not in widget["axes"]["x"]
    assert widget["axes"]["y"] == {"unit": "value"}
    # The handle drives the display live and closes its own window.
    win.set(view="spectrum")
    assert host.sets == [(widget["id"], {"view": "spectrum"})]
    win.close()
    assert host.closed == [1000]


def test_plot_passes_the_ruler_units_through():
    # An explicit ruler rides the wire and overrides the rate-less
    # "samples" default; ruler_y hides the value strip, and a sequence keeps
    # its value axis without one.
    host = FakeHost()
    plot([1.0, 2.0], ruler="off", ruler_y="off", host=host)
    widget = _plot_widget(host.opened[0])
    assert widget["axes"]["x"]["unit"] == "off"
    assert widget["axes"]["y"] == {"unit": "value", "strip": 0}


def test_each_plot_takes_a_fresh_widget_id():
    # Widget ids share the host's global namespace: two windows carrying the
    # same widget id would collide (the second is skipped at define time and
    # its handle would retune the first window's plot).
    host = FakeHost()
    a = plot([1.0, 2.0], host=host)
    b = plot([3.0, 4.0], host=host)
    assert a.widget_id != b.widget_id
    ids = [_plot_widget(t)["id"] for t in host.opened]
    assert ids == [a.widget_id, b.widget_id]


def test_plot_bulk_data_goes_through_a_mapped_file():
    host = FakeHost()
    big = [float(i % 100) for i in range(10_000)]
    plot(big, n=20_000, host=host)
    widget = _plot_widget(host.opened[0])
    assert "data" not in widget
    path = widget["path"]
    assert os.path.getsize(path) == 10_000 * 4, "raw f32, all samples"


def test_plot_spectrum_props_reach_the_widget():
    host = FakeHost()
    plot([0.0, 1.0] * 8, view="spectrum", freq_scale="bark", fft_size=512,
         db_floor=-80.0, host=host)
    widget = _plot_widget(host.opened[0])
    assert widget["view"] == "spectrum"
    assert widget["freq_scale"] == "bark"
    assert widget["fft_size"] == 512
    assert widget["db_floor"] == -80.0


def test_plot_renders_a_synthdef_offline():
    _embed_or_skip()
    from clausters.defs import SynthDef, control, out, sine

    freq = control("freq", 440.0)
    sd = SynthDef("plot_probe", out(0.0, sine(freq) * 0.5))
    host = FakeHost()
    win = plot(sd, dur=0.25, sample_rate=SR, channels=1, host=host)
    assert isinstance(win, PlotWindow)
    widget = _plot_widget(host.opened[0])
    # A def render is real audio: it rides the bulk file with its rate, and
    # is ruled in amplitude: full scale, with what leaves it marked.
    assert widget["axes"]["x"]["sample_rate"] == SR
    assert "y" not in widget["axes"]
    assert widget["label"] == "plot_probe"
    frames = os.path.getsize(widget["path"]) // 4
    assert abs(frames - 0.25 * SR) <= 128, f"~0.25 s rendered, got {frames}"


def test_plot_renders_an_env_through_the_engine():
    _embed_or_skip()
    from clausters.defs import Env

    env = Env(levels=[0.0, 1.0, 0.0], times=[0.1, 0.3])
    host = FakeHost()
    plot(env, sample_rate=SR, host=host)
    widget = _plot_widget(host.opened[0])
    assert widget["label"] == "env"
    # An envelope is values, not audio: no full scale to leave.
    assert widget["axes"]["y"] == {"unit": "value"}
    frames = os.path.getsize(widget["path"]) // 4
    assert abs(frames - 0.4 * SR) <= 128, f"~0.4 s (the curve's span), got {frames}"


def test_plot_renders_a_bare_ugen_expression():
    _embed_or_skip()
    from clausters.defs import sine

    host = FakeHost()
    win = plot(sine(440.0) * 0.5, dur=0.25, sample_rate=SR, host=host)
    assert isinstance(win, PlotWindow)
    widget = _plot_widget(host.opened[0])
    # A bare expression plots as wide as it writes: one lane, real audio.
    assert widget["label"] == "expr"
    assert widget["axes"]["x"]["sample_rate"] == SR
    assert widget.get("channels", 1) == 1
    frames = os.path.getsize(widget["path"]) // 4
    assert abs(frames - 0.25 * SR) <= 128, f"~0.25 s rendered, got {frames}"


def test_plot_derives_its_width_from_a_channel_list():
    # Plot configures its render for what is being looked at, so a stereo
    # pair shows two lanes without being told.
    _embed_or_skip()
    from clausters.defs import chans, sine

    host = FakeHost()
    plot(chans(sine(440.0) * 0.5, sine(660.0) * 0.5), dur=0.1,
         sample_rate=SR, host=host)
    assert _plot_widget(host.opened[0])["channels"] == 2

    # An explicit count still wins.
    host = FakeHost()
    plot(sine(440.0).dup(3), dur=0.1, sample_rate=SR, channels=1, host=host)
    assert _plot_widget(host.opened[0]).get("channels", 1) == 1


def test_plot_renders_a_bpf_curve():
    # A `Bpf` is an `Env` in the other basis, so it draws the same way and
    # through the same engine render -- labelled with the curve's own name.
    _embed_or_skip()
    from clausters.defs import Bpf

    curve = Bpf([(0.0, 200.0), (0.1, 4000.0), (0.4, 200.0)])
    host = FakeHost()
    plot(curve, sample_rate=SR, host=host, label="cutoff")
    widget = _plot_widget(host.opened[0])
    assert widget["label"] == "cutoff"
    frames = os.path.getsize(widget["path"]) // 4
    assert abs(frames - 0.4 * SR) <= 128, f"~0.4 s (sum of times), got {frames}"


def test_plot_renders_a_graphdef_offline():
    _embed_or_skip()
    from clausters.defs import GraphDef, SynthDef, control, out, sine

    freq = control("freq", 330.0)
    member = SynthDef("plot_gsrc", out(0.0, sine(freq) * 0.25))
    g = GraphDef("plot_chain")
    g.add("plot_gsrc")
    host = FakeHost()
    # A GraphDef's member defs ride along via `defs` (the ephemeral offline
    # session starts empty).
    win = plot(g, defs=[member], dur=0.1, sample_rate=SR, channels=1, host=host)
    assert isinstance(win, PlotWindow)
    widget = _plot_widget(host.opened[0])
    assert widget["label"] == "plot_chain"
    frames = os.path.getsize(widget["path"]) // 4
    assert abs(frames - 0.1 * SR) <= 128, f"~0.1 s rendered, got {frames}"


def test_a_registered_ambient_host_wins_over_booting_one():
    """The seam an out-of-process front (a canvas over a carrier of the
    caller's own, a test double) comes
    in through: `plot` with no `host=` resolves the registered one instead of
    booting a `clausters-gui` process, and the verb itself is unchanged."""
    from clausters.gui import ambient_host, set_ambient_host
    from clausters.plot import _ambient_host

    host = FakeHost()
    previous = set_ambient_host(host)
    try:
        assert ambient_host() is host
        assert _ambient_host() is host
        # A server argument does not send it looking elsewhere: a registered
        # host's client leg is its registrar's business, not plot's.
        assert _ambient_host(server=object()) is host
        plot([0.0, 1.0, 0.5], sample_rate=SR)
        assert len(host.opened) == 1
    finally:
        set_ambient_host(previous)
    assert ambient_host() is None


def test_unregistering_restores_the_ordinary_resolution():
    from clausters.gui import ambient_host, set_ambient_host

    first, second = FakeHost(), FakeHost()
    assert set_ambient_host(first) is None
    assert set_ambient_host(second) is first
    assert set_ambient_host(None) is second
    assert ambient_host() is None


def test_bulk_maps_a_file_the_host_can_read():
    host = FakeHost()
    samples = [i / 5000.0 for i in range(5000)]
    plot(samples, n=len(samples), sample_rate=SR, host=host)
    widget = _plot_widget(host.opened[0])
    assert "blob" not in widget
    assert os.path.getsize(widget["path"]) == len(samples) * 4


def test_an_owned_host_is_pointed_at_a_server_and_kept(monkeypatch):
    """A host this module booted with no client leg is pointed at the server
    a later verb needs (``/gui_server``), never booted again: the windows on
    it -- an application opened before a `scope` -- stay where they are."""
    import types

    import importlib

    plot_module = importlib.import_module("clausters.plot")
    from clausters.base.main import default_session, main

    class Owned:
        def __init__(self):
            self.pointed = []
            self.stopped = False

        def server(self, addr, *, shm=None, id_share=None):
            self.pointed.append((addr, shm, id_share))

        def stop(self):
            self.stopped = True

    server = types.SimpleNamespace(
        target=types.SimpleNamespace(host="127.0.0.1", port=57110),
        shm="/clausters-test", split_share=lambda: "share")
    owned = Owned()
    monkeypatch.setattr(plot_module, "_own_host", owned)
    monkeypatch.setattr(plot_module, "_own_host_server", None)
    for session in (main.current_session, default_session):
        if session is not None:
            monkeypatch.setattr(session, "_gui", None, raising=False)
    assert plot_module._ambient_host(server) is owned
    assert owned.pointed == [("127.0.0.1:57110", "/clausters-test", "share")]
    assert not owned.stopped
    # the same server again asks nothing more of it
    assert plot_module._ambient_host(server) is owned
    assert plot_module._ambient_host() is owned
    assert len(owned.pointed) == 1


def test_notes_open_on_a_roll_nobody_edits_or_on_a_continuous_page(monkeypatch):
    # Notes are no signal: plot opens them through `edit`, on a roll that
    # does not edit, or on the page they are read into, laid out continuous.
    import importlib

    from clausters import Event, EventSequence

    editing = importlib.import_module("clausters.gui.editing.edit")

    opened = []
    pages = []

    class Page:
        layout = "page"

    def fake_edit(structure, **options):
        opened.append(options)
        pages.append(Page())
        return pages[-1]

    monkeypatch.setattr(editing, "edit", fake_edit)
    melody = EventSequence([(0, Event(midinote=60, dur=1.0))])
    plot(melody, title="melody")
    assert opened[0]["editable"] is False and opened[0]["title"] == "melody"
    assert pages[0].layout == "page", "a roll has no layout to set"
    plot(melody, view="score")
    assert opened[1]["view"] == "score" and opened[1]["editable"] is False
    assert pages[1].layout == "continuous"
