"""C3 tests: Faust signal graphs, FaustDef payloads, resource allocators, the
Server round-trip (over a fake connection), and the end-to-end vertical slice
(build a graph -> /def_send faust -> /synth_new -> control -> render)."""

import struct
import json
import pytest

from clausters.errors import ReplyTimeout

from clausters.base.timebase import LogicalTimebase
from clausters.base import OscNrtInterface, Routine, TempoClock
from clausters.base import _osclib as osc
from clausters.defs import (
    AddAction,
    AudioBusAllocator,
    BufferAllocator,
    Bus,
    FaustDef,
    Group,
    NodeIdAllocator,
    NodeMap,
    Server,
    Synth,
    format_load,
    format_profile,
)
from clausters.defs import signals as sig


def test_plugin_scan_reassembles_chunks_and_rejects_missing_metadata():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    row = {"kind": "plugin", "plugin": {"id": "org.test.gain", "parameters": [{"id": 19}]}}
    payload = json.dumps(row).encode()
    iface._replies = [osc.message("/plugin_scan.reply", -1, 1, 0, 0, b""),
                     osc.message("/plugin_scan.reply", 0, 1, 1, 2, payload[17:]),
                     osc.message("/plugin_scan.reply", 0, 1, 0, 2, payload[:17]),
                     osc.message("/done", "/plugin_scan")]
    assert srv.scan_plugins("/plugins") == [row]
    assert iface.sent[-1] == ("/plugin_scan", ["/plugins"])
    iface._replies = [osc.message("/plugin_scan.reply", -1, 1, 0, 0, b""),
                     osc.message("/plugin_scan.reply", 0, 1, 0, 2, payload[:17]),
                     osc.message("/done", "/plugin_scan")]
    from clausters.errors import CommandError
    with pytest.raises(CommandError, match="incomplete catalogue"):
        srv.scan_plugins()


def _plugin_row(name, fmt, features, inputs=1):
    port = lambda i, n, main: {"id": i, "name": n, "channels": 2, "flags": int(main),
                               "main": main, "layout": "stereo", "active": True}
    return {"kind": "plugin", "plugin": {
        "format": fmt, "path": f"/plugins/{name}.{fmt}", "id": f"org.test.{name}",
        "name": name, "vendor": "Test", "version": "1", "features": features,
        "inputs": [port(10, "Main", True), port(11, "Side Chain", False)][:inputs],
        "outputs": [port(20, "Main", True)], "note_inputs": [], "note_outputs": [],
        "parameters": [{"id": 5, "name": "Volume", "module": "", "flags": 0,
                        "min": 0.0, "max": 1.0, "step": 0.0, "default": 0.5}],
        "latency": 0, "state": True, "editor": False}}


def test_a_plugin_catalog_is_searched_and_builds_defs_by_the_core():
    _ffi_or_skip()
    from clausters import Plugin, PluginCatalog, PluginDef
    iface = _FakeInterface()
    srv = Server(interface=iface)
    rows = [_plugin_row("Piano", "clap", ["instrument", "piano"]),
            _plugin_row("Piano", "vst3", ["Instrument", "Piano"]),
            _plugin_row("Hall", "clap", ["audio-effect", "reverb", "stereo"], inputs=2),
            {"kind": "error", "path": "/plugins/bad.clap", "error": "timeout"}]
    payloads = [json.dumps(row).encode() for row in rows]
    iface._replies = ([osc.message("/plugin_scan.reply", -1, len(rows), 0, 0, b"")]
                      + [osc.message("/plugin_scan.reply", i, len(rows), 0, 1, payload)
                         for i, payload in enumerate(payloads)]
                      + [osc.message("/done", "/plugin_scan")])
    catalog = srv.plugins("/plugins", rescan=True)
    assert iface.sent[-1] == ("/plugin_scan", [1, "/plugins"])
    assert isinstance(catalog, PluginCatalog) and len(catalog) == 3
    assert catalog.errors == [{"path": "/plugins/bad.clap", "error": "timeout"}]
    with pytest.raises(ValueError, match="2 plugins match"):
        catalog.find("piano")
    piano = catalog.find("piano", format="vst3")
    assert isinstance(piano, Plugin) and piano.kind == "instrument" and piano.tags == ("piano",)
    assert piano.key == "vst3:/plugins/Piano.vst3#org.test.Piano"
    hall = catalog.find(tag="reverb")
    assert hall.channels == "stereo" and hall.kind == "effect"
    assert hall.controls == {"in": "in:10", "in_side_chain": "in:11", "out": "out:20",
                             "volume": "param:5"}
    assert [p.name for p in catalog.instruments()] == ["Piano", "Piano"]
    assert catalog.effects() == [hall]
    # The def's ports are routed by the core: outputs from bus 0 and inputs
    # unconnected unless routed, by a first bus or port by port.
    recipe = PluginDef("hall", hall)
    assert [p["bus"] for p in recipe.reference["inputs"]] == [-1, -1]
    assert recipe.reference["outputs"] == [{"id": 20, "channels": 2, "bus": 0}]
    assert recipe.reference["path"] == "/plugins/Hall.clap"
    assert [p["bus"] for p in PluginDef("h", hall, inputs=4).reference["inputs"]] == [4, -1]
    named = PluginDef("h", hall, inputs={"in_side_chain": 8}, outputs=2, state=b"\x01")
    assert [p["bus"] for p in named.reference["inputs"]] == [-1, 8]
    assert named.reference["outputs"][0]["bus"] == 2 and named.reference["state"] == [1]
    with pytest.raises(ValueError, match="in_side_chain"):
        PluginDef("h", hall, inputs={"in_aux": 8})
    with pytest.raises(ValueError, match="routes its own ports"):
        PluginDef("h", recipe.reference, inputs=4)
    recipe.send(srv, wait=False)
    assert iface.sent[-1] == ("/def_send", ["plugin", "hall", json.dumps(recipe.reference)])


def _ffi_or_skip():
    try:
        from clausters import _native
        _native.lib()
    except OSError as e:
        pytest.skip(f"clausters-ffi not built: {e}")


# ---- signals: lowercase callables compose the JSON signal tree ----

def test_signal_functions_and_operators_build_the_tree():
    freq = sig.hslider("freq", 330.0, 20.0, 20000.0, 0.01)
    expr = sig.sin(freq * 2.0) * 0.5
    node = expr.to_json()
    assert node == {
        "op": "mul",
        "in": [
            {"op": "sin", "in": [{"op": "mul", "in": [
                {"op": "hslider", "label": "freq", "init": 330.0,
                 "min": 20.0, "max": 20000.0, "step": 0.01},
                2.0]}]},
            0.5,
        ],
    }


def test_recursion_and_self():
    phasor = sig.rec(lambda s: (s + 0.01) % 1.0)
    node = phasor.to_json()
    assert node["op"] == "recursion"
    assert node["in"][0]["op"] == "rem"          # `% 1.0`
    assert node["in"][0]["in"][0]["in"][0] == {"op": "self"}


def test_foreign_constant_and_sample_rate():
    # fconst/fvar carry ctype/name/file; sr() is the ma.SR clamp built on them.
    assert sig.fconst("int", "fSamplingFreq", "<math.h>").to_json() == {
        "op": "fconst", "ctype": "int", "name": "fSamplingFreq", "file": "<math.h>"}
    assert sig.fvar("real", "x").to_json() == {
        "op": "fvar", "ctype": "real", "name": "x", "file": ""}
    sr = sig.sr().to_json()
    assert sr["op"] == "min"                      # min(192000, max(1, fconst))
    assert sr["in"][0] == 192000.0
    inner = sr["in"][1]
    assert inner["op"] == "max" and inner["in"][0] == 1.0
    assert inner["in"][1] == {
        "op": "fconst", "ctype": "int", "name": "fSamplingFreq", "file": "<math.h>"}


def test_pi_and_tau_are_plain_literals():
    # PI/TAU are floats (ma.PI is a literal too), becoming constants in graphs.
    assert sig.TAU == pytest.approx(2.0 * sig.PI)
    assert (sig.sin(sig.TAU) * 1.0).to_json()["in"][0]["in"][0] == pytest.approx(sig.TAU)


# ---- FaustDef payloads and controls ----

def test_faustdef_signal_dump_and_controls():
    import json

    freq = sig.hslider("freq", 330.0, 20.0, 20000.0, 0.01)
    fdef = FaustDef.from_signals("d", sig.sin(freq) * 0.2)
    payload = json.loads(fdef.dump_def())
    assert list(payload) == ["signals"] and len(payload["signals"]) == 1
    assert fdef.control_names() == ["freq"]
    assert fdef.reserved == ("out", "in")


def test_faustdef_source_dump():
    fdef = FaustDef.from_source("s", "process = _;")
    assert fdef.dump_def() == "process = _;"


# ---- resource allocators ----

def _spaces(**shape):
    """A client's id spaces over a server of this shape."""
    from clausters import _native
    base = dict(max_nodes=1, audio_buses=128, outputs=2, control_buses=128,
                buffers=4)
    base.update(shape)
    return _native.IdSpaces(**base)


def test_node_id_allocator_recycles_and_never_wraps():
    # max_nodes=1 gives the partition's client range 4 ids from 1000.
    a = NodeIdAllocator(_spaces(max_nodes=1))
    assert (a.alloc(), a.alloc()) == (1000, 1001)
    # Every freed id becomes allocatable again: with frees keeping pace the
    # space never exhausts, however many ids pass through.
    for _ in range(100):
        a.free(a.alloc())
    assert a.in_use == 2
    # Exhaustion is an explicit error, never a wrapped counter.
    a.alloc(), a.alloc()
    with pytest.raises(RuntimeError, match="out of node ids"):
        a.alloc()
    # Foreign ids (the server's ranges, other clients) are ignored quietly:
    # every /node_end on the server is reported here, not only ours.
    a.free(999)
    a.free(1004)


def test_node_id_allocator_unbounded_for_scores():
    a = NodeIdAllocator(_spaces(max_nodes=1, score=True))   # the NRT/score variant
    assert all(a.alloc() == 1000 + i for i in range(10_000))


def test_audio_bus_allocator_reserves_outputs_and_graph_top():
    a = AudioBusAllocator(_spaces(outputs=2))
    b2 = a.alloc(2)
    assert b2.index == 2 and b2.channels == 2     # above the 2 hardware outs
    assert a.alloc(1).index == 4
    a.free(b2)
    # Next-fit rotates: fresh space first, the freed run again on wrap.
    assert a.alloc(2).index == 5
    assert a.alloc(57).index == 7                  # rest of the free space
    assert a.alloc(2).index == 2                   # wrapped onto the freed run
    # The GraphDef private range is the **top half** of the space, never handed
    # out: 128 - 2 reserved - 64 = 62 allocatable. A share and not a fixed
    # count, so a server booted with more buses gives both sides more -- which
    # is the whole reason the count is configurable.
    a2 = AudioBusAllocator(_spaces(outputs=2))
    assert a2.alloc(62).index == 2
    with pytest.raises(RuntimeError, match="out of audio buses"):
        a2.alloc(1)


def test_the_audio_space_starts_above_the_servers_own_outputs():
    """The outputs reserved are the server's count, not a default of two."""
    assert AudioBusAllocator(_spaces(outputs=6)).alloc(1).index == 6
    # The inputs stand right above the outputs, and are the server's too.
    assert AudioBusAllocator(_spaces(outputs=2, inputs=2)).alloc(1).index == 4


def test_a_node_fault_is_logged_as_a_warning(caplog):
    """A UGen that refuses what it was given plays silence and the server
    tells its clients with ``/node_fault``: the client logs the server's
    sentence as a warning, where a script's user sees it."""
    import logging

    srv = Server(interface=_FakeInterface())
    sentence = ("Conv: kernel buffer 1 has 4 partitions and this Conv holds 2; "
                "it plays silence (give the Conv partitions >= 4)")
    with caplog.at_level(logging.WARNING, logger="clausters"):
        srv._on_notice("/node_fault", [1000, "Conv", 2, sentence])
    assert [r.levelno for r in caplog.records] == [logging.WARNING]
    assert caplog.records[0].getMessage() == f"node 1000: {sentence}"


def test_a_device_lost_is_logged(caplog):
    """The server says what became of its audio device: a warning where
    another plays, an error where none does."""
    import logging

    srv = Server(interface=_FakeInterface())
    with caplog.at_level(logging.WARNING, logger="clausters"):
        srv._on_notice("/server_device", [1, "the audio device was lost: going on over Desk"])
        srv._on_notice("/server_device", [0, "no audio device"])
    assert [r.levelno for r in caplog.records] == [logging.WARNING, logging.ERROR]
    assert caplog.records[1].getMessage() == "no audio device"


def test_splitting_a_share_keeps_what_is_held_and_gives_away_the_second_half():
    """A launcher that starts a second client on this server splits its ids:
    the handle keeps the first half and every id it holds, and hands out the
    other."""
    from clausters.base.ids import IdShare

    srv = Server(interface=_FakeInterface())
    held = srv.nodes.alloc()
    other = srv.split_share()
    assert (srv.share, other) == (IdShare(0, 2), IdShare(1, 2))
    assert srv.ids.contains(srv.ids.NODES, held)
    assert srv.nodes.alloc() == held + 1


def test_bus_commands_go_through_the_bus():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    bus = Bus.control(server=srv)
    assert bus.server is srv and bus.rate == "control"
    bus.set(0.25)
    assert iface.sent[-1] == ("/bus_set", [bus.index, 0.25])
    iface.queue_reply("/bus_get.reply", bus.index, 0.25)
    assert bus.get() == 0.25
    bus.free()
    assert srv.control_buses.in_use == 0


def test_bus_watch_taps_the_bus():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    bus = Bus.audio(2, server=srv)
    bus.watch()
    assert iface.sent[-1] == ("/bus_tap", [bus.index, 1])
    bus.watch(False)
    assert iface.sent[-1] == ("/bus_tap", [bus.index, 0])


def test_bus_allocator_refuses_double_free():
    a = AudioBusAllocator(_spaces(outputs=2))
    b = a.alloc(2)
    a.free(b)
    with pytest.raises(RuntimeError, match="double free"):
        a.free(b)


def test_buffer_allocator():
    a = BufferAllocator(_spaces(buffers=4))
    assert (a.alloc(), a.alloc()) == (0, 1)
    a.free(0)
    for _ in range(100):                           # recycles, never exhausts
        a.free(a.alloc())
    a.alloc(), a.alloc(), a.alloc()
    with pytest.raises(RuntimeError, match="out of buffer slots"):
        a.alloc()
    with pytest.raises(RuntimeError, match="double free"):
        a.free(5)


# ---- Server over a fake communication interface ----

def _reply(addr, *args):
    """A reply as a server encodes it: `osc.message`, plus the one thing a
    server says and this client never does -- **nil** (`N`, no bytes), for a
    field it has no value for. Written here rather than taught to the encoder,
    which would be a surface nothing sends through."""
    tags, data = ",", b""
    for arg in args:
        if arg is None:
            tags += "N"
            continue
        # One argument on its own: "/x\0\0", then ",t\0\0", then its bytes.
        one = osc.message("/x", arg)
        tags, data = tags + chr(one[5]), data + one[8:]
    return osc._string(addr) + osc._string(tags) + data


class _FakeInterface:
    """A Server communication interface that records sent messages and replays
    queued replies -- the Server's comms surface, no socket."""

    time_mode = "unix"

    def __init__(self):
        self.sent = []          # decoded (addr, args)
        self._replies = []      # queued reply packets (bytes)

    def queue_reply(self, addr, *args):
        self._replies.append(_reply(addr, *args))

    def send_msg(self, target, addr, *args):
        self.sent.append((addr, list(args)))

    def send_bundle(self, target, when, *messages):
        for m in messages:
            self.sent.append((m[0], list(m[1:])))

    def recv(self, timeout):
        return self._replies.pop(0) if self._replies else None

    def close(self):
        pass


def test_synth_new_builds_s_new_correctly():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    synth = Synth("foo", {"freq": 440.0}, target=0, action=AddAction.TAIL,
                      server=srv)
    assert synth.id == 1000 and synth.defname == "foo" and synth.server is srv
    assert iface.sent[-1] == ("/synth_new", ["foo", 1000, 1, 0, "freq", 440.0])


def test_node_commands_go_through_the_node():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    node = Synth("foo", server=srv)
    node.set({"freq": 220.0})
    assert iface.sent[-1] == ("/node_set", [node.id, "freq", 220.0])
    node.free()
    assert iface.sent[-1] == ("/node_free", [node.id])


def test_group_new_and_graph_build_their_own_message():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    group = Group(server=srv)
    assert iface.sent[-1] == ("/group_new", [group.id, 1, 0])
    inst = Group.graph("chain", {"gain": 0.8}, server=srv)
    assert iface.sent[-1] == ("/graph_new", ["chain", inst.id, 1, 0, "gain", 0.8])
    voice = inst.voice({"freq": 440.0})
    assert iface.sent[-1] == ("/graph_newVoice", [inst.id, voice.id, "freq", 440.0])
    other = Group.graph("chain", server=srv)
    slot = inst.add_slot("clips")
    assert slot.move_slot(other) is slot
    assert iface.sent[-1] == ("/graph_moveSlot", [slot.id, other.id])


def test_a_group_orders_and_parallelizes_itself():
    # The two modes the server's own analysis drives, and the shape they share:
    # a flag on the group, answered by the group so it chains onto the
    # constructor. Both were reachable only by spelling the message until they
    # became verbs -- a client test doing `send_msg` was the tell.
    iface = _FakeInterface()
    srv = Server(interface=iface)
    group = Group(server=srv)

    assert group.auto_order() is group
    assert iface.sent[-1] == ("/group_sortMode", [group.id, 1])
    group.auto_order(False)
    assert iface.sent[-1] == ("/group_sortMode", [group.id, 0])
    assert group.compensate() is group
    assert iface.sent[-1] == ("/group_sortMode", [group.id, 2])

    assert group.parallel() is group
    assert iface.sent[-1] == ("/group_parallel", [group.id, 1])
    group.parallel(False)
    assert iface.sent[-1] == ("/group_parallel", [group.id, 0])

    # Chained onto the creation, which is how a script reads: one expression
    # that makes the group and says how it runs.
    band = Group(server=srv).parallel()
    assert iface.sent[-2] == ("/group_new", [band.id, 1, 0])
    assert iface.sent[-1] == ("/group_parallel", [band.id, 1])


def test_the_manual_moves_are_verbs_and_they_chain():
    # The other half of placement: `AddAction` puts a node somewhere when it is
    # made, and these five move one afterwards. Each answers a node, so a move
    # reads as one expression.
    iface = _FakeInterface()
    srv = Server(interface=iface)
    group = Group(server=srv)
    voice = Synth.from_id(1000, "beep", srv)
    verb = Synth.from_id(1001, "verb", srv)
    limiter = Synth.from_id(1002, "limiter", srv)

    assert verb.after(voice) is verb
    assert iface.sent[-1] == ("/node_after", [verb.id, voice.id])
    assert voice.before(verb) is voice
    assert iface.sent[-1] == ("/node_before", [voice.id, verb.id])

    # A target is a handle or a bare id, as everywhere else.
    verb.after(voice.id)
    assert iface.sent[-1] == ("/node_after", [verb.id, voice.id])

    # One message for the chain, so the order it is written in is the order it
    # arrives in -- the reason this is not three `after` calls.
    assert voice.order(verb, limiter) is voice
    assert iface.sent[-1] == ("/node_order", [int(AddAction.AFTER), voice.id,
                                              verb.id, limiter.id])
    group.order(voice, verb, action=AddAction.HEAD)
    assert iface.sent[-1] == ("/node_order", [int(AddAction.HEAD), group.id,
                                              voice.id, verb.id])

    # REPLACE frees what it replaces, which is not a move; and a move with
    # nothing to move sends nothing rather than a malformed message.
    with pytest.raises(ValueError):
        voice.order(verb, action=AddAction.REPLACE)
    sent = len(iface.sent)
    assert voice.order() is voice
    assert group.head() is group
    assert len(iface.sent) == sent

    assert group.tail(voice, verb) is group
    assert iface.sent[-1] == ("/group_tail", [group.id, voice.id,
                                              group.id, verb.id])
    group.head(limiter)
    assert iface.sent[-1] == ("/group_head", [group.id, limiter.id])


def test_a_wait_for_done_ignores_another_commands_done():
    """A ``/done`` names the command it closes, so one left in flight by an
    earlier async send is not the next wait's to take.

    This is the bug that shape prevents: a def send answers ``/done`` and
    nobody waited for it, a buffer alloc waits for ``/done`` and takes that
    one, and the write that follows lands on a buffer the server has not
    allocated yet -- with no error anywhere to say why."""
    iface = _FakeInterface()
    srv = Server(interface=iface)
    # The def send's, still in flight, then this command's own.
    iface.queue_reply("/done", "/def_send", "graph")
    iface.queue_reply("/done", "/buffer_alloc", 5)
    addr, args = srv.request("/buffer_alloc", 5, 64, 1, expect=("/done", "/fail"))
    assert (addr, args[0]) == ("/done", "/buffer_alloc"), \
        "the wait went past the def send's done and took its own"


def test_a_fail_is_reported_to_whoever_is_waiting():
    """The rule stops at ``/done``: an error still ends the wait whatever
    command it names, which is what lets a batched write close on one barrier
    and still raise instead of losing the failure."""
    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/fail", "/buffer_setRange", "no buffer allocated at 5")
    addr, args = srv.request("/server_sync", 1,
                             expect=("/server_sync.reply", "/fail"))
    assert (addr, args[0]) == ("/fail", "/buffer_setRange")


def test_faustdef_send_waits_for_done_and_raises_on_fail():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    fdef = FaustDef.from_source("ok", "process = _;")

    iface.queue_reply("/done", "/def_send", "faust", "ok")
    assert fdef.send(srv) == "ok"
    assert iface.sent[-1][0] == "/def_send"

    iface.queue_reply("/fail", "/def_send", "faust", "boom")
    with pytest.raises(RuntimeError):
        fdef.send(srv)

    # wait=False is fire-and-forget: sends /def_send faust without expecting a reply.
    assert fdef.send(srv, wait=False) == "ok"
    assert iface.sent[-1][0] == "/def_send"


def test_server_sync_round_trips_synced_id():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/server_sync.reply", 1)
    assert srv.sync() == 1
    assert iface.sent[-1][0] == "/server_sync"
    assert iface.sent[-1][1] == [1]


def test_node_map_and_set_layout():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    node = Synth("foo", server=srv)
    node.set({"in": 4.0, "out": 0.0})             # reserved controls via dict
    assert iface.sent[-1] == ("/node_set", [1000, "in", 4.0, "out", 0.0])
    bus = Bus.audio(1, server=srv)
    node.map("in", bus, audio=True)
    assert iface.sent[-1] == ("/node_mapAudio", [1000, "in", bus.index])


def test_server_stream_buses_subscribes_and_cancels():
    # /bus_stream: periodic /bus_set snapshots of control buses (the network
    # counterpart of the shared-memory segment, e.g. browser meters).
    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/done", "/bus_stream")
    addr, args = srv.stream_buses(33, 10, Bus.control(server=srv))
    assert addr == "/done" and args[0] == "/bus_stream"
    assert iface.sent[-1] == ("/bus_stream", [33, 10, 0])
    # period <= 0 (or no buses) cancels the subscription.
    iface.queue_reply("/done", "/bus_stream")
    srv.stream_buses(0)
    assert iface.sent[-1] == ("/bus_stream", [0])


def test_server_stream_levels_subscribes_to_audio_buses():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/done", "/bus_levelStream")
    bus = Bus.audio(2, server=srv)
    srv.stream_levels(33, 0, bus)
    assert iface.sent[-1] == ("/bus_levelStream", [33, 0, bus.index])


def test_node_run_pause_resume_emit_n_run():
    # S4: /node_run pauses (flag 0) / resumes (flag 1) a node.
    iface = _FakeInterface()
    srv = Server(interface=iface)
    node = Synth("foo", server=srv)
    node.pause()
    assert iface.sent[-1] == ("/node_run", [1000, 0])
    node.resume()
    assert iface.sent[-1] == ("/node_run", [1000, 1])
    Group.from_id(1234, srv).run(False)                   # a handle for a reported id
    assert iface.sent[-1] == ("/node_run", [1234, 0])


def test_building_a_node_creates_it_and_from_id_only_names_one():
    # Building a Synth or a Group *is* creating it: the id comes from the
    # allocator and the command goes out. from_id names one that already
    # exists, and sends nothing.
    iface = _FakeInterface()
    srv = Server(interface=iface)
    group = Group(server=srv)
    assert iface.sent[-1] == ("/group_new", [group.id, 1, 0])
    synth = Synth("blip", {"freq": 440}, target=group, server=srv)
    assert iface.sent[-1] == ("/synth_new", ["blip", synth.id, 1, group.id, "freq", 440.0])

    before = len(iface.sent)
    handle = Synth.from_id(4242, "blip", srv)
    assert (handle.id, handle.defname, handle.server) == (4242, "blip", srv)
    assert Group.from_id(99, srv).id == 99
    assert len(iface.sent) == before


def test_a_target_is_a_node_or_its_id():
    # target=group and target=group.id are the same thing.
    iface = _FakeInterface()
    srv = Server(interface=iface)
    group = Group(server=srv)
    Synth("blip", target=group, server=srv)
    by_object = iface.sent[-1]
    Synth("blip", target=group.id, server=srv)
    by_id = iface.sent[-1]
    assert by_object[1][2:] == by_id[1][2:]


def test_the_governed_group_is_a_node_or_its_id():
    # transport_group used to be the one call that took the bare integer, so
    # `server.transport_group(monitor)` raised a TypeError where every other
    # place a node is named accepts the object.
    iface = _FakeInterface()
    srv = Server(interface=iface)
    group = Group(server=srv)
    iface.queue_reply("/done", "/transport_group")
    srv.transport_group(group)
    assert iface.sent[-1] == ("/transport_group", [0, group.id]), "transport 0 first"
    iface.queue_reply("/done", "/transport_group")
    srv.transport_group(None)
    assert iface.sent[-1] == ("/transport_group", [0, -1])


def test_a_chain_of_spans_is_set_and_cleared():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    sent = lambda: (iface.sent[-1][0], [getattr(a, "value", a) for a in iface.sent[-1][1]])  # noqa: E731
    iface.queue_reply("/done", "/transport_chain")
    srv.transport_chain([(0, 100), (300, 400), (0, 100)], repeat=True)
    assert sent() == ("/transport_chain", [0, 1, 0, 100, 300, 400, 0, 100])
    iface.queue_reply("/done", "/transport_chain")
    srv.transport_chain()
    assert iface.sent[-1] == ("/transport_chain", [0])


def test_the_end_mark_is_set_cleared_and_read_back():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/done", "/transport_end")
    sent = lambda: (iface.sent[-1][0], [getattr(a, "value", a) for a in iface.sent[-1][1]])  # noqa: E731
    srv.transport_end(100, 10)
    assert sent() == ("/transport_end", [0, 100, 10]), "transport 0, then two int64s"
    iface.queue_reply("/done", "/transport_end")
    srv.transport_end(200)
    assert sent() == ("/transport_end", [0, 200])
    iface.queue_reply("/done", "/transport_end")
    srv.transport_end()
    assert iface.sent[-1] == ("/transport_end", [0])

    base = [0, 0.0, 0, 0, 0.0, -1, 0, 0, 0, 0]
    iface.queue_reply("/transport_query.reply", *base, 100, 10, 0)
    assert srv.transport_state()["end"] == (100, 10)
    iface.queue_reply("/transport_query.reply", *base, 200, -1, 0)
    assert srv.transport_state()["end"] == (200, None)
    iface.queue_reply("/transport_query.reply", *base, -1, -1, 0)
    assert srv.transport_state()["end"] is None


def test_an_event_lane_is_made_on_its_transport_set_amended_and_freed():
    import json

    iface = _FakeInterface()
    srv = Server(interface=iface)
    two = srv.transport_at(2)
    iface.queue_reply("/done", "/lane_new")
    two.lane_new(7, 400)
    assert iface.sent[-1] == ("/lane_new", [2, 7, 400]), "the transport first"
    data = {"notes": [[0, 4800, "default", {"freq": 440.0}, "gate"]]}
    iface.queue_reply("/done", "/lane_set")
    srv.lane_set(7, data)
    addr, args = iface.sent[-1]
    assert addr == "/lane_set" and args[0] == 7 and json.loads(args[1]) == data
    changed = {"notes": [[0, 9600, "default", {"freq": 330.0}, "gate", None, 0]],
               "removed": [1]}
    iface.queue_reply("/done", "/lane_amend")
    srv.lane_amend(7, changed)
    addr, args = iface.sent[-1]
    assert addr == "/lane_amend" and args[0] == 7 and json.loads(args[1]) == changed
    iface.queue_reply("/done", "/lane_free")
    srv.lane_free(7)
    assert iface.sent[-1] == ("/lane_free", [7])


def test_transport_at_names_its_transport_and_reads_only_its_replies():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    assert srv.transport_at(0).id == 0, "the one the server's own methods address"
    two = srv.transport_at(2)
    assert two.id == 2 and two.server is srv
    assert srv.transport_at(2) is two, "one transport, one object"
    iface.queue_reply("/done", "/transport_play")
    two.play()
    assert iface.sent[-1] == ("/transport_play", [2])
    two.sched_clear()
    assert iface.sent[-1] == ("/sched_clear", ["transport", 2])

    # Another transport's push arrives first and is not this query's answer.
    base = [0, 0.0, 0, 1, 0.0, -1, 0, 0, 0, 0, -1, -1]
    iface.queue_reply("/transport_query.reply", *base, 0)
    iface.queue_reply("/transport_query.reply", *base[:5], 300, *base[6:], 2)
    state = two.state()
    assert state["transport"] == 2 and state["group"] == 300
    assert state["follow"] is None
    assert iface.sent[-1] == ("/transport_query", [2])
    iface.queue_reply("/done", "/transport_follow")
    two.follow(400)
    assert iface.sent[-1] == ("/transport_follow", [2, 400])
    assert state["fade"] == 0, "a reply with no ramp field: none"
    iface.queue_reply("/done", "/transport_fade")
    two.fade(240)
    addr, args = iface.sent[-1]
    assert addr == "/transport_fade" and args[0] == 2 and args[1].value == 240
    iface.queue_reply("/transport_query.reply", *base[:5], 300, *base[6:], 2, -1, 240)
    assert two.state()["fade"] == 240


def test_records_print_readably_and_agree_with_their_container():
    # str is the readable line, repr stays the dataclass form -- and a Tree
    # draws a synth by printing its own NodeInfo, so the two cannot drift.
    from clausters.defs import BufferInfo, ControlInfo, DefInfo, NodeInfo, NodeMap, Tree

    node = NodeInfo(id=7, defname="beep", controls={"freq": 440.0, "amp": 0.2},
                    maps=[NodeMap(control=1, bus=3)])
    assert str(node) == "7 beep  freq=440 amp<-c3"
    assert str(Tree(NodeInfo(id=0, is_group=True, head=7), [Tree(node)])) == (
        "group 0\n  7 beep  freq=440 amp<-c3")
    assert "NodeInfo(" in repr(node)

    assert str(NodeInfo(id=9, is_group=True)) == "group 9 (empty)"
    assert str(NodeInfo(id=9, exists=False)) == "9 (gone)"
    assert str(BufferInfo(bufnum=2, frames=100, channels=1,
                          sample_rate=48000.0)) == "buffer 2: 100 frames x 1 ch @ 48000 Hz"
    assert str(BufferInfo(bufnum=2, frames=0, channels=0, sample_rate=0.0,
                          exists=False)) == "buffer 2 (empty)"
    assert str(DefInfo("beep", "synth", [ControlInfo("freq", 440.0)])) == (
        "beep (synth): freq=440 kr")
    assert str(DefInfo("nope", "", [], exists=False)) == "nope (not loaded)"


def test_done_action_full_set():
    # S4: the client mirrors scsynth's full 0-15 done-action enum.
    from clausters.defs import DoneAction

    assert (DoneAction.NONE, DoneAction.PAUSE_SELF, DoneAction.FREE_SELF) == (0, 1, 2)
    assert DoneAction.FREE_SELF_AND_NEXT == 4
    assert DoneAction.FREE_ALL_IN_GROUP == 13
    assert DoneAction.FREE_GROUP == 14
    assert DoneAction.FREE_SELF_RESUME_NEXT == 15


# ---- end-to-end vertical slice: graph -> /def_send faust -> /synth_new -> control -> render ----

def _sine_def(name="c3sine", default_freq=330.0):
    freq = sig.hslider("freq", default_freq, 20.0, 20000.0, 0.01)
    phasor = sig.rec(lambda s: (s + freq / 48000.0) % 1.0)
    return FaustDef.from_signals(name, sig.sin(phasor * 6.283185307179586) * 0.2)


def test_faustdef_renders_through_the_seam():
    _ffi_or_skip()
    fdef = _sine_def()
    server = Server(interface=OscNrtInterface())   # NRT mode (no live server)
    clock = TempoClock(tempo=1.0, timebase=LogicalTimebase())

    def play():
        # def first, then instantiate (same beat; score keeps insertion order)
        server.send_bundle(("/def_send", "faust", fdef.name, fdef.dump_def()))
        server.send_bundle(("/synth_new", fdef.name, 1000, 1, 0))
        yield 0.5
        server.send_bundle(("/node_set", 1000, "freq", 660.0))  # control by clock
        yield 0.5
        server.send_bundle(("/node_free", 1000))
        server.send_bundle(("/node_free", 0))                   # closes the render

    clock.play(Routine(play))
    clock.render()
    try:
        _st0 = server.render(sample_rate=48_000.0, channels=2)
        samples, frames = _st0.samples, _st0.frames
    except (OSError, RuntimeError, AttributeError) as e:
        pytest.skip(f"embed+faust library not built/usable: {e}")
    assert frames > 0
    assert max(abs(s) for s in samples) > 0.0


if __name__ == "__main__":
    import traceback

    for name, fn in sorted(globals().items()):
        if name.startswith("test_") and callable(fn):
            try:
                fn()
                print(f"ok   {name}")
            except BaseException as e:  # noqa: BLE001 -- smoke harness
                kind = type(e).__name__
                skip = kind in ("Skipped", "OutcomeException")
                print(f"{'skip' if skip else 'FAIL'} {name}: {e}")
                if not skip:
                    traceback.print_exc()


# ---- node-tree reply parsers (server-free) ----

def test_parse_query_tree():
    from clausters.defs.info import parse_query_tree
    # detail=2; root 0 -> group 1000 "voices" -> synth 1001 (beep, freq
    # mapped to c5). Every entry is id, childCount, name -- and at this detail
    # a group's name is followed by the two modes it runs under, the root's
    # included. "voices" is auto-ordered and sequential.
    args = [2, 0, 1, "", 0, 0, 1000, 1, "voices", 1, 0, 1001, -1, "beep", 2,
            "freq", 330.0, "amp", 0.2, 1, 0, 5, 0, "-", "0"]
    tree = parse_query_tree(args)
    assert tree.id == 0 and tree.info.is_group and tree.info.head == 1000
    group = tree.children[0]
    assert group.info.is_group and group.info.parent == 0
    assert (group.info.head, group.info.tail) == (1001, 1001)
    # The modes are read, not inferred: the group is the auto-ordered one and
    # the root is neither.
    assert (group.info.auto_order, group.info.parallel) == (True, False)
    assert (tree.info.auto_order, tree.info.parallel) == (False, False)

    # Every entry is a full NodeInfo: what the tree adds is the nesting, and
    # the siblings and head/tail follow from it.
    synth = group.children[0].info
    assert synth.id == 1001 and synth.defname == "beep" and synth.parent == 1000
    assert synth.controls == {"freq": 330.0, "amp": pytest.approx(0.2)}
    assert synth.maps == [NodeMap(control=0, bus=5, audio=False)]
    assert (synth.reads, synth.writes) == ("-", "0")
    assert [i.id for i in tree.walk()] == [0, 1000, 1001]
    assert tree.find(1001).info is synth

    # repr identifies, str draws.
    assert repr(tree) == "Tree(0 group, 1 children)"
    assert group.info.name == "voices"
    assert str(tree).splitlines() == [
        "group 0",
        '  group 1000 "voices" (auto)',
        "    1001 beep  freq<-c5 amp=0.2",
    ]


def test_parse_query_tree_siblings_and_empty_group():
    from clausters.defs.info import parse_query_tree
    # detail=0: no controls on the wire, three children of the root.
    args = [0, 0, 3, "", 1001, -1, "a", 1002, -1, "b", 100, 0, ""]
    tree = parse_query_tree(args)
    a, b, empty = (t.info for t in tree.children)
    assert (a.prev, a.next) == (-1, 1002)
    assert (b.prev, b.next) == (1001, 100)
    assert empty.is_group and (empty.head, empty.tail) == (-1, -1)
    assert str(tree).splitlines()[-1] == "  group 100 (empty)"


def test_parse_n_info_synth_group_and_absent():
    from clausters.defs.info import parse_n_info
    synth = [1001, 1000, -1, -1, 0, "beep", 1, "freq", 330.0, 1, 0, 5, 0, "-", "0"]
    info = parse_n_info(synth)
    assert info.id == 1001 and info.parent == 1000 and not info.is_group
    assert info.exists
    assert info.defname == "beep" and info.controls == {"freq": pytest.approx(330.0)}
    assert info.maps == [NodeMap(control=0, bus=5, audio=False)]
    assert info.reads == "-" and info.writes == "0"

    # A group's record ends with the two modes it runs under, which is the one
    # place they are readable: the wire sets them and nothing else reports them.
    group = [1000, 0, -1, -1, 1, 1001, 1001, "voices", 1, 1]
    g = parse_n_info(group)
    assert g.is_group and g.head == 1001 and g.tail == 1001 and g.exists
    assert g.name == "voices"
    assert (g.auto_order, g.parallel) == (True, True)
    assert str(g) == 'group 1000 "voices" (auto, parallel)'

    # isGroup = -1: the node is not there. A state, not an exception.
    gone = parse_n_info([4242, -1, -1, -1, -1])
    assert gone.id == 4242 and not gone.exists


def test_quit_drops_the_connection_so_the_next_boot_is_reachable():
    # The sequence that used to strand a handle: quit the server, boot another
    # on the same address, ask it anything. The carrier held a connection to
    # the process that had stopped, so the first request timed out and the next
    # raised BrokenPipeError -- with every command, not just the new one.
    class _Carrier(_FakeInterface):
        disconnects = 0

        def disconnect(self):
            type(self).disconnects += 1

    iface = _Carrier()
    # a fake answers nothing, which a quit waits for and takes as stopping
    srv = Server(interface=iface, timeout=0.05)
    srv.quit()
    assert iface.sent[-1][0] == "/server_quit"
    assert _Carrier.disconnects == 1, "the handle says so; no socket can tell it"


def test_a_carrier_without_the_verb_is_not_broken_by_it():
    # Asked, not required -- the same posture the event loop takes to `gone`:
    # a carrier with no connection to drop (a score, an in-process engine, one
    # this module never heard of) is handed nothing it must implement.
    iface = _FakeInterface()
    assert not hasattr(iface, "disconnect")
    Server(interface=iface, timeout=0.05).quit()
    assert iface.sent[-1][0] == "/server_quit"


def test_load_differences_a_window_of_its_own():
    # The server's counters are cumulative since boot, so the first call has no
    # interval to measure and every one after it reports the share of the time
    # since *this* client's previous call -- which is what lets two clients
    # poll one server without disturbing each other.
    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/server_load.reply", 10.0, 3,
                      "audio", 0, 1.0, 100, "dsp", 0, 0.2, 40, "net", 0, 0.5, 40)
    first = srv.load()
    assert [row.name for row in first] == ["audio", "dsp 0", "net"]
    assert all(row.share is None for row in first)

    iface.queue_reply("/server_load.reply", 12.0, 3,
                      "audio", 0, 1.4, 130, "dsp", 0, 0.2, 40, "net", 0, 0.6, 55)
    second = srv.load()
    assert second[0].share == pytest.approx(0.2)    # 0.4 s of work in 2 s
    assert second[1].share == pytest.approx(0.0)    # a worker that took no stage
    assert second[2].share == pytest.approx(0.05)
    assert second[0].calls == 130 and second[0].busy == pytest.approx(1.4)

    block = format_load(second)
    assert block.splitlines()[0] == "server load"
    assert "dsp 0" in block and "20.0%" in block


def test_a_server_with_no_clock_reports_no_time_and_still_counts():
    # An engine in a page cannot time a block, and says so: a nil where a
    # second would be, not a zero that would read as an idle role. The counts
    # are real -- a run is counted, not timed -- and no share is ever derived,
    # however many readings are taken.
    iface = _FakeInterface()
    srv = Server(interface=iface)
    for calls in (100, 230):
        iface.queue_reply("/server_load.reply", None, 2,
                          "audio", 0, None, calls, "net", 0, None, 12)
        rows = srv.load()
        assert [row.busy for row in rows] == [None, None]
        assert [row.share for row in rows] == [None, None]
        assert rows[0].calls == calls
    block = format_load(rows)
    assert block.splitlines() == [
        "server load: not available (this server cannot time itself)",
        "  audio    230 calls",
        "  net      12 calls",
    ]

    # And a timed reading after it starts over: no baseline was kept.
    iface.queue_reply("/server_load.reply", 4.0, 1, "audio", 0, 1.0, 10)
    assert srv.load()[0].share is None


def _profile_reply(uptime, phases, synths, defs, commands, replies, jobs):
    args = [uptime, 1]
    for rows in (phases, synths, defs, commands, replies, jobs):
        args.append(len(rows))
        for row in rows:
            args.extend(row)
    return args


def test_profile_reads_the_window_between_two_reports():
    # The verb asks for the synth timing, reads, waits, reads again and gives
    # the timing back: four messages, and the profile is the difference.
    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/done", "/server_profile")
    iface.queue_reply("/server_profile.reply", *_profile_reply(
        10.5,
        [["audio", "nodes", 1.5, 100], ["net", "streams", 0.1, 50]],
        [[1000, "tone", 0.5, 100]],
        [["tone", 0.5, 100, 1], ["click", 0.2, 10, 4]],
        [["/node_set", 0.01, 10, 240]],
        [["/done", 3, 48]],
        [["/buffer_read", 0.3, 1, 0.1]],
    ))
    iface.queue_reply("/server_profile.reply", *_profile_reply(
        12.5,
        [["audio", "nodes", 1.9, 200], ["net", "streams", 0.1, 50]],
        [[1000, "tone", 0.9, 200], [1001, "tone", 0.1, 50]],
        [["tone", 1.25, 250, 2], ["click", 0.2, 10, 4]],
        [["/node_set", 0.02, 14, 336], ["/synth_new", 0.001, 1, 32]],
        [["/done", 5, 80]],
        [["/buffer_read", 0.3, 1, 0.1]],
    ))
    iface.queue_reply("/done", "/server_profile")
    profile = srv.profile(seconds=0)
    assert [m[0] for m in iface.sent] == ["/server_profile"] * 4
    assert [m[1] for m in iface.sent] == [[1], [], [], [0]]

    assert profile.seconds == pytest.approx(2.0)
    assert profile.timed_synths
    # What did not move in the window is not listed.
    assert [(r.role, r.name) for r in profile.phases] == [("audio", "nodes")]
    nodes = profile.phases[0]
    assert nodes.busy == pytest.approx(0.4) and nodes.count == 100
    assert nodes.share == pytest.approx(0.2)
    # A synth new in the window starts from nothing; costliest first.
    assert [(r.node, r.name) for r in profile.synths] == [(1000, "tone"), (1001, "tone")]
    assert profile.synths[0].busy == pytest.approx(0.4)
    assert [r.name for r in profile.defs] == ["tone"]
    assert profile.defs[0].nodes == 2 and profile.defs[0].count == 150  # 1000 throughout, 1001 new
    assert [r.name for r in profile.commands] == ["/node_set", "/synth_new"]
    assert profile.commands[0].bytes == 96 and profile.commands[0].count == 4
    assert profile.replies[0].busy is None and profile.replies[0].bytes == 32
    assert profile.jobs == []

    report = format_profile(profile)
    assert report.splitlines()[0] == "server profile over 2.00 s"
    assert "audio nodes" in report and "node 1001" in report


def test_profile_gives_the_timing_back_when_a_read_fails():
    # A report that never comes still ends with the `0`, or the server would
    # keep timing every synth for a client that has stopped asking.
    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/done", "/server_profile")
    with pytest.raises(ReplyTimeout):
        srv.profile(seconds=0, timeout=0.01)
    assert iface.sent[-1] == ("/server_profile", [0])


def test_a_status_with_no_clock_has_no_cpu_figures():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/server_status.reply", 12, 3, 2, 5, None, None,
                      48_000.0, 48_000.0, None)
    status = srv.status()
    assert (status.synths, status.defs) == (3, 5)
    assert status.avg_cpu is None and status.peak_cpu is None
    assert status.late_blocks is None
    assert str(status).splitlines()[-1] == (
        "  dsp     not available (this server cannot time itself)")

    iface.queue_reply("/server_status.reply", 12, 3, 2, 5, 1.5, 4.0,
                      48_000.0, 48_000.0, 2)
    assert str(srv.status()).splitlines()[-1] == "  dsp     1.5% avg, 4.0% peak, 2 late"


def test_a_nil_argument_decodes_as_none_and_keeps_its_place():
    # `N` carries no bytes, so a decoder that skipped it would shift every
    # argument after it one place to the left.
    packet = (osc._string("/server_load.reply") + osc._string(",NisNh")
              + struct.pack(">i", 1) + osc._string("audio")
              + struct.pack(">q", 7))
    assert osc.decode(packet) == ("/server_load.reply", [None, 1, "audio", None, 7])


def test_defs_query_collects_until_done():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    # Two /def_query.reply replies then the /done terminator that closes the batch.
    iface.queue_reply("/def_query.reply", "one", "synth", 1,
                      "freq", 440.0, "kr", 0.0, 0.0, 0.0, "", "", "", "", 0, 0, "")
    iface.queue_reply("/def_query.reply", "two", "graph", 0)
    iface.queue_reply("/done", "/def_query")

    infos = srv.query_defs()
    assert iface.sent[-1] == ("/def_query", [])
    assert [d.name for d in infos] == ["one", "two"]
    assert [d.family for d in infos] == ["synth", "graph"]
    assert infos[0].controls[0].name == "freq"
    assert infos[0].controls[0].default == 440.0
    assert infos[0].controls[0].rate == "kr"


def test_defs_query_passes_names_and_flags_unknown():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/def_query.reply", "nope", "", 0)
    iface.queue_reply("/done", "/def_query")

    infos = srv.query_defs("nope")
    assert iface.sent[-1] == ("/def_query", ["nope"])
    # An unknown def is reported, not raised: one bad name never fails a batch.
    assert infos[0].exists is False
    assert infos[0].controls == []


def test_parse_def_info_reads_one_record_in_every_family():
    from clausters.defs.info import parse_def_info as _parse_def_info

    # Every control is one record: name, default, rate, the range, the step,
    # the warp and the unit, the label, the group, the flags and a list's
    # labels, and what it is of an equalizer's band -- an empty text and an
    # equal min/max being "not declared".
    synth = _parse_def_info(["s", "synth", 2,
                             "freq", 440.0, "kr", 20.0, 2000.0, 0.0, "exp", "Hz", "", "", 0, 0,
                             "low freq",
                             "amp", 0.1, "kr", 0.0, 0.0, 0.0, "", "", "", "", 0, 0, ""])
    freq, amp = synth.controls
    assert (freq.min, freq.max, freq.warp, freq.unit) == (20.0, 2000.0, "exp", "Hz")
    assert freq.step is None and freq.label is None and freq.group == ""
    assert amp.range is None and amp.warp is None
    assert (freq.band, amp.band) == ("low freq", None)

    plugin = _parse_def_info(["p", "plugin", 1,
                              "param:7", 0.0, "kr", 0.0, 2.0, 1.0, "", "", "Mode", "Main",
                              65537, 3, "Room", "Hall", "Plate", ""])
    mode = plugin.controls[0]
    assert (mode.label, mode.group, mode.flags) == ("Mode", "Main", 65537)
    assert mode.labels == ("Room", "Hall", "Plate") and mode.step == 1.0

    # ...and a graph port appends its target count and the tuples it drives.
    graph = _parse_def_info(
        ["g", "graph", 1, "gain", 0.5, "kr", 0.0, 0.0, 0.0, "", "", "", "", 0, 0, "", 2,
         0, "level", 1.0, 0.0,
         1, "amp", 0.5, 0.25]
    )
    port = graph.controls[0]
    assert port.default == 0.5
    assert port.targets == ((0, "level", 1.0, 0.0), (1, "amp", 0.5, 0.25))
    assert port.min is None


def test_ugens_query_parses_signatures():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/ugen_query.reply", "Sine", 1, "ar", "kr,ar", "normal", "", 0, "", "",
                      1, "freq", 440.0)
    iface.queue_reply("/ugen_query.reply", "EnvGen", -1, "ar", "ar", "normal", "", 0, "", "",
                      2, "gate", 1.0, "level_scale", 1.0)
    iface.queue_reply("/done", "/ugen_query")

    ugens = srv.query_ugens()
    assert iface.sent[-1] == ("/ugen_query", [])
    sine, env = ugens
    assert sine.arity == 1 and sine.variadic is False
    assert sine.rates == ("kr", "ar") and sine.default_rate == "ar"
    assert [(i.name, i.default) for i in sine.inputs] == [("freq", 440.0)]
    # A variadic kind names only its fixed head.
    assert env.variadic is True and env.arity == -1
    assert [i.name for i in env.inputs] == ["gate", "level_scale"]


def test_buffers_query_lists_allocated_slots():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/buffer_query.reply", 0, 50, 1, 48000.0, 3, 100, 2, 44100.0)

    bufs = srv.query_buffers()
    assert iface.sent[-1] == ("/buffer_query", [])
    assert [(b.bufnum, b.frames, b.channels) for b in bufs] == [(0, 50, 1), (3, 100, 2)]
    assert bufs[1].sample_rate == 44100.0


def test_introspection_batch_raises_on_fail():
    from clausters.errors import CommandError

    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/fail", "/def_query", "expected string def names")
    with pytest.raises(CommandError):
        srv.query_defs()


def test_midi_bindings_go_out_as_the_server_reads_them():
    from clausters.defs import AddAction

    iface = _FakeInterface()
    srv = Server(interface=iface)
    srv.midi_bind(0, "default", target=1001, action=AddAction.TAIL)
    srv.midi_bind_zone(15, 0, "mpe_voice")
    srv.midi_bind(3, 5)
    srv.midi_bind_zone(0, 7, 6)
    srv.midi_map(0, "cc74", "cutoff")
    srv.midi_map(15, "timbre", "bright", cc=71)
    srv.midi_unbind(0)
    assert iface.sent[-7:] == [
        ("/midi_bind", [0, "default", 1001, 1]),
        ("/midi_bindZone", [15, 0, "mpe_voice", 0, 0]),
        ("/midi_bind", [3, 5]),
        ("/midi_bindZone", [0, 7, 6]),
        ("/midi_map", [0, "cc74", "cutoff"]),
        ("/midi_map", [15, "timbre", "bright", 71]),
        ("/midi_unbind", [0]),
    ]


def test_midi_ump_words_keep_their_bits_as_int32():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    # A MIDI 2.0 note-on: its first word's top bit is clear, the velocity
    # word's is set -- it goes out as the int32 with the same bits.
    srv.midi_ump(0x4090_3C00, 0xFFFF_0000)
    assert iface.sent[-1] == ("/midi_ump", [0x4090_3C00, 0xFFFF_0000 - (1 << 32)])


def test_a_midi_recording_goes_out_with_its_position_and_its_tempo():
    from clausters import TempoMap
    from clausters.errors import CommandError

    iface = _FakeInterface()
    srv = Server(interface=iface)
    for command in ["/midi_record"] * 2 + ["/midi_recordStop"] * 2:
        iface.queue_reply("/done", command)
    srv.midi_record(7)
    srv.midi_record(8, 48_000, transport=2)
    srv.midi_record_stop(7)
    srv.midi_record_stop(8, "/takes/a.mid", tempo=TempoMap(1.5), late=480)
    sent = iface.sent[-4:]
    assert sent[0] == ("/midi_record", [7, 0])
    assert sent[1][1][:2] == [8, 2]
    assert sent[1][1][2].value == 48_000
    assert sent[2][1][:3] == [7, "", ""]
    assert sent[3][1][:2] == [8, "/takes/a.mid"]
    assert TempoMap.load(sent[3][1][2]).tempo_at(0.0) == 1.5
    assert sent[3][1][3].value == 480

    iface.queue_reply("/fail", "/midi_record", "recording 7 is under way")
    with pytest.raises(CommandError):
        srv.midi_record(7)


def test_midi_query_reads_channels_and_zones_by_channel():
    iface = _FakeInterface()
    srv = Server(interface=iface)
    iface.queue_reply("/midi_query.reply", "channel", 1, 0, "default", 0, 0, 1,
                      "note", "freq", "vel", "amp", "gate", "gate", "cc7", "level",
                      "bus", 40, "node", 2000)
    iface.queue_reply("/midi_query.reply", "zone", 0, 15, "mpe_voice", 0, 0, 1,
                      "note", "freq", "vel", "amp", "gate", "gate",
                      "pressure", "pressure", "timbre", "timbre", "timbreCc", 74)
    iface.queue_reply("/midi_query.reply", "none", 9)
    iface.queue_reply("/done", "/midi_query")

    bindings = srv.midi_query(1, 0, 9)
    assert iface.sent[-1] == ("/midi_query", [1, 0, 9])
    assert sorted(bindings) == [0, 1]
    channel, zone = bindings[1], bindings[0]
    assert channel.kind == "channel" and channel.gate is True
    assert channel.controls["cc7"] == "level"
    assert channel.timbre_cc is None
    assert (channel.bus, channel.node) == (40, 2000)
    assert zone.bus is None and zone.node is None
    assert zone.kind == "zone" and zone.members == 15
    assert zone.controls["timbre"] == "timbre" and zone.timbre_cc == 74
    assert str(zone).startswith("zone on 0 (15 members): mpe_voice")


def test_voices_and_the_event_buses_go_out_as_the_server_reads_them():
    from clausters import Voices

    iface = _FakeInterface()
    srv = Server(interface=iface)
    bus = srv.event_buses.alloc()
    assert bus == 0 and srv.event_buses.in_use == 1
    keys = Voices("default", 8, {"notes": bus}, server=srv)
    assert iface.sent[-1] == ("/voices_new", ["default", keys.id, 1, 0, 8, "notes", 0])
    keys.voice_map("cc74", "cutoff")
    assert iface.sent[-1] == ("/voices_map", [keys.id, "cc74", "cutoff"])
    srv.bus_event(bus, {"kind": "note_on", "key": 60, "velocity": 0.5})
    addr, args = iface.sent[-1]
    assert (addr, args[0]) == ("/bus_event", bus)
    assert json.loads(args[1]) == {"kind": "note_on", "key": 60, "velocity": 0.5}
    keys.node_event({"kind": "note_off", "key": 60}, {"kind": "choke"})
    addr, args = iface.sent[-1]
    assert (addr, args[0]) == ("/node_event", keys.id)
    assert len(json.loads(args[1])) == 2
    srv.event_buses.free(bus)
    with pytest.raises(RuntimeError):
        srv.event_buses.free(bus)
    for _ in range(32):
        srv.event_buses.alloc()
    with pytest.raises(RuntimeError, match="event buses"):
        srv.event_buses.alloc()


def test_an_event_on_a_node_is_a_note_of_it():
    from clausters import Event, Voices

    iface = _FakeInterface()
    srv = Server(interface=iface)
    keys = Voices("default", 4, server=srv)
    first = Event(instrument=keys, midinote=60.25, cutoff=900.0).play(srv)
    assert first["node"] == keys.id and first["note_id"] == 1
    start, end = iface.sent[-2:]
    assert start[0] == "/node_event" and start[1][0] == keys.id
    events = json.loads(start[1][1])
    assert events[0]["kind"] == "note_on" and events[0]["key"] == 60
    assert events[0]["note_id"] == 1
    assert {"kind": "expression", "expression": "tuning", "note_id": 1,
            "value": 0.25} in events
    assert {"kind": "control", "control": "cutoff", "note_id": 1,
            "value": 900.0} in events
    assert json.loads(end[1][1]) == {"kind": "note_off", "note_id": 1}
    second = Event(instrument={"node": keys.id}, continues=1, held=True).play(srv)
    assert second["note_id"] == 2
    start = iface.sent[-1]
    assert json.loads(start[1][1])[0]["joins"] == 1
    second.release()
    assert json.loads(iface.sent[-1][1][1]) == {"kind": "note_off",
                                                             "note_id": 2}
    from clausters.document import Automation
    with pytest.raises(ValueError, match="curves"):
        Event(instrument=keys, automation=[Automation({"control": "amp"})]).play(srv)


@pytest.mark.parametrize("plugin_format", ["clap", "vst3"])
def test_plugin_reference_control_info_and_restart_wire(plugin_format):
    from clausters import PluginDef, Synth
    from clausters.defs.info import parse_def_info
    iface = _FakeInterface()
    srv = Server(interface=iface)
    reference = {"format": plugin_format, "path": f"/plugins/test.{plugin_format}", "id": "test",
                 "inputs": [], "outputs": [{"id": 0, "channels": 1, "bus": 0}]}
    recipe = PluginDef("test", reference)
    recipe.send(srv, wait=False)
    assert iface.sent[-1] == ("/def_send", ["plugin", "test", json.dumps(reference)])
    info = parse_def_info(["test", "plugin", 1, "param:17", 0.5, "kr", 0.0, 1.0, 0.0,
                           "", "", "Gain", "", 0, 0, ""])
    assert info.controls[0].range == (0.0, 1.0)
    iface._replies = [osc.message("/done", "/plugin_restart", 42)]
    node = Synth.from_id(42, "test", server=srv)
    assert node.restart_plugin() is node
    assert iface.sent[-1] == ("/plugin_restart", [42])


def test_persistent_plugin_events_are_addressed_to_one_node():
    from clausters.defs import Node
    iface = _FakeInterface()
    server = Server(interface=iface)
    node = Node(42, server)
    events = [{"kind": "note_on", "source": 1, "note_id": 1, "key": 60, "value": 0.5},
              {"kind": "expression", "source": 1, "note_id": 1, "id": 6, "value": 0.3},
              {"kind": "note_off", "source": 1, "note_id": 1, "key": 60, "value": 0.0}]
    for event in events:
        assert node.plugin_event(event) is node
    assert iface.sent == [("/plugin_event", [42, json.dumps(event)]) for event in events]


def test_plugin_state_chunks_load_and_failure_wire():
    from clausters.defs import Node
    from clausters.errors import CommandError
    iface = _FakeInterface()
    node = Node(42, Server(interface=iface))
    iface._replies = [osc.message("/plugin_saveState.reply", 42, 1, 2, b"last"),
                      osc.message("/plugin_saveState.reply", 42, 0, 2, b"first"),
                      osc.message("/done", "/plugin_saveState", 42)]
    assert node.save_plugin_state() == b"firstlast"
    assert iface.sent[-1] == ("/plugin_saveState", [42])
    iface._replies = [osc.message("/done", "/plugin_loadState", 42)]
    assert node.load_plugin_state(b"firstlast") is node
    assert iface.sent[-1] == ("/plugin_loadState", [42, b"firstlast"])
    for rows in [[], [(42, 0, 2, b"a")], [(42, 0, 1, b"a"), (42, 0, 1, b"b")],
                 [(43, 0, 1, b"a")], [(42, 0, 0, b"")]]:
        iface._replies = [osc.message("/plugin_saveState.reply", *row) for row in rows]
        iface._replies.append(osc.message("/done", "/plugin_saveState", 42))
        with pytest.raises(CommandError):
            node.save_plugin_state()
    iface._replies = [osc.message("/fail", "/plugin_loadState", "invalid state")]
    with pytest.raises(CommandError):
        node.load_plugin_state(b"bad")
    iface._replies = [osc.message("/plugin_saveState.reply", 42, 0, 1, b""),
                      osc.message("/done", "/plugin_saveState", 42)]
    assert node.save_plugin_state() == b""


def test_live_plugin_state_rejects_osc_scores():
    from clausters.defs import Node
    from clausters.errors import CommandError
    from clausters.base._oscinterface import OscNrtInterface
    node = Node(42, Server(interface=OscNrtInterface()))
    with pytest.raises(CommandError, match="OSC score"):
        node.save_plugin_state()
    with pytest.raises(CommandError, match="OSC score"):
        node.load_plugin_state(b"state")


def test_native_plugin_editor_wire_state_and_score_rejection():
    from clausters.defs import Node
    from clausters.errors import CommandError
    iface = _FakeInterface()
    server = Server(interface=iface)
    node = Node(42, server)
    for command, operation, payload in [
        ("/plugin_openEditor", node.open_plugin_editor, []),
        ("/plugin_resizeEditor", lambda: node.resize_plugin_editor(480, 280), [480, 280]),
        ("/plugin_closeEditor", node.close_plugin_editor, []),
    ]:
        iface._replies = [osc.message("/done", command, 42, '{}')]
        assert operation() is node
        assert iface.sent[-1] == (command, [42, *payload])
    state = {"open": True, "width": 480, "height": 280}
    iface._replies = [osc.message("/done", "/plugin_queryEditor", 42, json.dumps(state))]
    assert node.query_plugin_editor() == state
    with pytest.raises(ValueError):
        node.resize_plugin_editor(0, 100)
    for operation in (node.open_plugin_editor, node.close_plugin_editor, node.query_plugin_editor):
        node.server = Server(interface=OscNrtInterface())
        with pytest.raises(CommandError, match="OSC score"):
            operation()


def test_a_boolean_and_the_types_no_reply_carries_keep_their_places():
    # A selection the host's hand released ends in an OSC `T`: a decoder that
    # skipped it lost the release, and one that skipped a typed argument with
    # bytes (a char, a color, a MIDI message) read the rest of the message
    # shifted. Each is read as the web client reads it.
    packet = (osc._string("/gui_event") + osc._string(",isTcF[ii]Imh")
              + struct.pack(">i", 3) + osc._string("selection")
              + struct.pack(">i", 65) + struct.pack(">ii", 1, 2)
              + b"\x00\x90\x3c\x40" + struct.pack(">q", 7))
    assert osc.decode(packet) == (
        "/gui_event", [3, "selection", True, None, False, None, None, None, 7])
    with pytest.raises(ValueError):
        osc.decode(osc._string("/x") + osc._string(",z"))


def test_a_malformed_packet_is_refused_as_the_core_refuses_it():
    # Read in part, these handed a responder a blob, a string or an address
    # the sender never wrote; the core's decoder, the one every other reader
    # of the wire goes through, refuses each.
    for packet in (
        osc._string("/x") + osc._string(",b") + struct.pack(">i", 12) + b"\x01\x02\x03\x04",
        osc._string("/x") + osc._string(",b") + struct.pack(">i", -4) + b"\x01\x02\x03\x04",
        osc._string("/x") + osc._string(",s") + b"ab\x00",
        osc._string("x") + osc._string(","),
    ):
        with pytest.raises(ValueError):
            osc.decode_packet(packet)
    # A bundle's element that runs past the end ends the bundle there.
    bundle = (osc._string("#bundle") + bytes(8) + struct.pack(">i", 40)
              + osc._string("/x") + osc._string(","))
    assert osc.decode_packet(bundle) == []


def test_a_short_def_reply_reads_what_it_did_not_reach_as_absent():
    """A def's control may end after its step, where a server that knew fewer
    of a control's fields stops; any other short reply is refused."""
    from clausters.defs.info import parse_def_info, parse_n_info, parse_query_tree
    info = parse_def_info(["p", "plugin", 1, "gain", 0.5, "kr", 0.0, 1.0, 0.0])
    gain = info.controls[0]
    assert gain.range == (0.0, 1.0)
    assert (gain.warp, gain.unit, gain.label) == (None, None, None)
    assert (gain.group, gain.flags, gain.labels) == ("", 0, ())
    graph = parse_def_info(["g", "graph", 1, "amp", 0.1, "kr", 0.0, 0.0, 0.0])
    assert graph.controls[0].targets == ()
    with pytest.raises((IndexError, ValueError)):
        parse_query_tree([0, 0, 1, ""])
    with pytest.raises((IndexError, ValueError)):
        parse_n_info([1000, 0, -1, -1, 0, "sine", 2, "freq", 440.0])
