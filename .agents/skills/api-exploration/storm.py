#!/usr/bin/env python3
"""Commands with arguments nobody should send, and the server going on.

    storm.py NAME SEED [STEPS] [--server BINARY] [--only WORD] [--without ADDR,...]

Each step is a command of the protocol written as it should be, with one or
two of its arguments replaced: the ends of an integer, a NaN, an empty or long
text, a blob of noise, another type, one argument less or more. One step in
twenty is bytes that are no OSC at all.

  alive   after each, the server answers a /server_sync and its clock moves
  slow    ... within two seconds: the commands of every client wait on one

A server that dies is booted again and the storm goes on, so one run names
every death it meets, each once, by where the server panicked. The commands
that load a plugin of the machine or end the server are left out.
"""
import argparse
import json
import random
import sys
import time

import rig
from rig import Float64, Int64

JSON_DEF = json.dumps({"name": "d", "controls": [{"name": "a", "default": 0.0}], "ugens": [
    {"kind": "DC", "inputs": [{"control": 0}]}, {"kind": "OutCtl", "inputs": [{"const": 50}, {"ugen": 0}]}]})
JSON_GRAPH = json.dumps({"name": "g", "buses": [{"name": "m", "rate": "audio", "channels": 1}],
                         "members": [{"def": "d"}, {"def": "d", "slot": "v"}],
                         "surface": {"p": [{"member": 0, "control": "a"}], "q": [{"member": 1, "control": "a"}]}})
NOTE = json.dumps({"kind": "note_on", "key": 60, "note_id": 7, "velocity": 0.8})
LANE = json.dumps({"notes": [[0, 4800, "d", {"a": 1.0}]], "messages": [[100, "/bus_set", 1, 2.0]],
                   "midi": [[10, 144, 60, 100], [900, 128, 60, 0]]})
AMEND = json.dumps({"notes": [[0, 9600, "d", {"a": 0.5}, "gate", None, 0], [50, 90, "d", {}, "free", 0, 1]]})
GOOD = [
    ("/buffer_alloc", 1, 64, 2), ("/buffer_allocRead", 2, "x.wav", 0, 0), ("/buffer_read", 1, "x.wav", 0, -1, 0),
    ("/buffer_allocReadChannel", 2, "x.wav", 0, -1, 0), ("/buffer_readChannel", 1, "x.wav", 0, -1, 0, 0, 1),
    ("/buffer_write", 1, "x.wav", "wav", "float", -1, 0), ("/buffer_zero", 1), ("/buffer_free", 2),
    ("/buffer_gen", 1, "sine1", 7, 1.0, 0.5), ("/buffer_gen", 1, "sine3", 5, 1.0, 1.0, 0.0),
    ("/buffer_gen", 1, "cheby", 7, 1.0, 0.2), ("/buffer_gen", 1, "copy", 0, 1, 0, -1),
    ("/buffer_gen", 1, "env", 0.0, 1.0, 0.5, 1, 0.0, 0.0, 0.5, 5, -4.0), ("/buffer_fill", 1, 0, 8, 1.0),
    ("/buffer_spectral", 3, "gain", 0, -1, 100.0, 5000.0, -6.0, 256), ("/buffer_spectral", 3, "fill", 500, 300, 0.0, 24000.0, 0.0, 256),
    ("/buffer_spectral", 3, "erase", 500, 300, 100.0, 900.0, 0.0, 256, 2, 2, b"\x05"), ("/buffer_set", 1, 0, 1.0),
    ("/buffer_setRange", 1, 0, b"\0" * 16), ("/buffer_setChannel", 1, 0, 0, 1.0), ("/buffer_setRangeChannel", 1, 1, 0, b"\0" * 16),
    ("/buffer_attach", 1), ("/buffer_touch", 1, 0, 0, 8), ("/buffer_close", 1), ("/buffer_query", 1), ("/buffer_get", 1, 0),
    ("/buffer_getRange", 1, 0, 16), ("/buffer_export", 1, "x.raw"), ("/buffer_stream", 20, 256, 1),
    ("/bus_set", 1, 1.0), ("/bus_setRange", 1, 2, 1.0, 2.0), ("/bus_fill", 1, 4, 1.0), ("/bus_get", 1), ("/bus_getRange", 1, 4),
    ("/bus_stream", 20, 1, 2), ("/bus_levelStream", 20, 0, 1), ("/bus_tap", 0, 1), ("/bus_tapStream", 20, 256, 0), ("/bus_event", 0, NOTE), ("/clock_query",),
    ("/def_send", "synth", JSON_DEF), ("/def_send", "graph", JSON_GRAPH), ("/def_free", "none"), ("/def_load", "d.json"),
    ("/def_loadDir", "."), ("/def_query", "d"), ("/ugen_query", "Sine"), ("/graph_new", "g", -1, 0, 0, "p", 1.0),
    ("/graph_addSlot", 1300, "v", -1, "q", 1.0), ("/graph_newVoice", 1300, -1), ("/graph_map", 1300, "p", 3, 0),
    ("/graph_moveSlot", 1301, 1300), ("/group_new", 1500, 0, 1000, "n"), ("/group_deepFree", 1500), ("/group_freeAll", 1500),
    ("/group_head", 1000, 1001), ("/group_tail", 1000, 1001), ("/group_name", 1000, "nn"), ("/group_parallel", 1000, 1),
    ("/group_sortMode", 1000, 1), ("/group_query", "/1000"), ("/group_queryTree", 0, 2), ("/group_dumpGraph", 0),
    ("/lane_new", 0, 1, 1000), ("/lane_set", 1, LANE), ("/lane_amend", 1, AMEND), ("/lane_free", 1), ("/midi_bind", 1, "d", 1000, 0, 1), ("/midi_bind", 2, 3),
    ("/midi_unbind", 1), ("/midi_map", 1, "cc74", "a"), ("/midi_bindZone", 0, 5, 4), ("/midi_query",), ("/midi_query", 1),
    ("/midi_ump", 0x20903C64), ("/midi_ump", 0x40903C00, 0x7FFF0000), ("/midi_record", 1, 0, 0), ("/midi_recordStop", 1, "m.mid", "", 0),
    ("/node_set", 1001, "a", 1.0), ("/node_setRange", 1001, "a", 1, 1.0), ("/node_fill", 1001, "a", 1, 1.0),
    ("/node_map", 1001, "a", 3), ("/node_mapAudio", 1001, "a", 3), ("/node_mapRange", 1001, "a", 3, 1),
    ("/node_mapAudioRange", 1001, "a", 3, 1), ("/node_run", 1001, 1), ("/node_before", 1001, 1002), ("/node_after", 1001, 1002),
    ("/node_order", 0, 1000, 1001, 1002), ("/node_query", 1001), ("/node_trace", 1001), ("/node_free", 1600),
    ("/node_ugenCmd", 1001, 0, "window", 1.0), ("/node_setText", 1001, "a", "3"), ("/node_event", 1700, NOTE),
    ("/synth_new", "d", -1, 0, 1000, "a", 1.0), ("/synth_new", "d", 1600, 0, 1000), ("/synth_get", 1001, "a"),
    ("/synth_getRange", 1001, "a", 1), ("/synth_getText", 1001, "a"), ("/synth_forgetId", 1001),
    ("/voices_new", "d", 1701, 0, 1000, 4), ("/voices_map", 1700, "cc74", "a"),
    ("/sched_at", Int64(100), rig.message("/bus_set", 1, 1.0)), ("/sched_atTransport", 0, Int64(100), rig.message("/node_set", 1001, "a", 1.0)),
    ("/sched_clear",), ("/sched_clear", "transport", 0), ("/server_cmd", "ping"), ("/server_errorMode", 0), ("/server_load",),
    ("/server_notify", 1), ("/server_profile", 1), ("/server_profile",), ("/server_query",), ("/server_seed", 5), ("/server_status",),
    ("/server_sync", 5), ("/server_verbosity", 0), ("/server_dumpOsc", 0),
    ("/transport_set", 0, Int64(0), Float64(2.0)), ("/transport_play", 0, Float64(1.0)), ("/transport_play", 0), ("/transport_stop", 0),
    ("/transport_locate", 0, Float64(3.0)), ("/transport_locateSample", 0, Int64(480)), ("/transport_loop", 0, Int64(0), Int64(4800)),
    ("/transport_end", 0, Int64(9600), Int64(0)), ("/transport_group", 0, 1000), ("/transport_follow", 0, 1500),
    ("/transport_fade", 0, Int64(480)), ("/transport_query", 0),
    ("/plugin_event", 1001, NOTE), ("/plugin_queryEditor", 1001), ("/plugin_saveState", 1001), ("/plugin_restart", 1001),
]
INTS = [-1, 0, 1, 2, 63, 64, 255, 256, 1023, 1024, 4096, 16384, 1 << 24, (1 << 31) - 1, -(1 << 31)]
LONGS = [Int64(x) for x in (-1, 0, 1 << 32, (1 << 63) - 1, -(1 << 63))]
FLOATS = [float("nan"), float("inf"), float("-inf"), -0.0, 1e-40, 3e38, -3e38, 0.5]
# relative names only: a text lands where a path is asked for
TEXTS = ["", " ", "a", "d", "g", "x" * 5000, "\u00e9\u4e2d", "1000", "{", "[]", "{}", "null", "tmp_z", "nan", "-1"]
BLOBS = [b"", b"\0", b"\xff" * 7, b"#bundle\0" + b"\0" * 8, b"/a\0\0,\0\0\0", b"\x7f" * 400]
ANY = INTS + LONGS + [Float64(x) for x in FLOATS] + FLOATS + TEXTS + BLOBS


def spoil(rng, step: tuple) -> list:
    addr, *a = step
    for _ in range(rng.choice([1, 1, 2])):
        what = rng.random()
        if not a or what < 0.08:
            a.insert(rng.randrange(len(a) + 1), rng.choice(ANY))
        elif what < 0.16:
            a.pop(rng.randrange(len(a)))
        else:
            at = rng.randrange(len(a))
            old = a[at]
            same = (INTS if isinstance(old, int) else FLOATS if isinstance(old, float) else LONGS
                    if isinstance(old, Int64) else [Float64(x) for x in FLOATS] if isinstance(old, Float64)
                    else TEXTS if isinstance(old, str) else BLOBS)
            a[at] = rng.choice(same if rng.random() < 0.75 else ANY)
            if isinstance(old, str) and old.startswith("{\"") and rng.random() < 0.8:
                a[at] = spoil_json(rng, old)
    return [addr, *a]


def spoil_json(rng, text: str) -> str:
    """One leaf of it replaced, or dropped, or one part repeated."""
    try:
        root = json.loads(text)
    except ValueError:
        return text
    spots = []

    def visit(x):
        for k, v in list(x.items() if isinstance(x, dict) else enumerate(x)):
            spots.append((x, k))
            if isinstance(v, (dict, list)):
                visit(v)
    visit(root)
    x, k = rng.choice(spots)
    what = rng.random()
    if what < 0.15:
        del x[k]
    elif what < 0.25 and isinstance(x, list):
        x.extend([x[k]] * rng.choice([1, 300]))
    else:
        x[k] = rng.choice([-1, 0, 1, 1e38, -1e38, 1 << 31, 1 << 53, 1 << 63, "", "a", "m", None, [], {}, True, 0.5])
    return json.dumps(root)


def shown(step) -> str:
    return str([getattr(a, "value", a) if not isinstance(a, (str, bytes)) or len(a) < 60 else a[:200] for a in step])


def setup(s) -> None:
    for step in [("/buffer_alloc", 1, 64, 2), ("/buffer_alloc", 3, 4096, 1), ("/buffer_gen", 3, "sine1", 5, 1.0),
                 ("/buffer_write", 1, "x.wav", "wav", "float"), ("/def_send", "synth", JSON_DEF),
                 ("/def_send", "graph", JSON_GRAPH), ("/group_new", 1000, 0, 0), ("/group_new", 1500, 0, 0),
                 ("/synth_new", "d", 1001, 0, 1000), ("/synth_new", "d", 1002, 0, 1000), ("/graph_new", "g", 1300, 0, 1000),
                 ("/graph_addSlot", 1300, "v", 1301), ("/voices_new", "d", 1700, 0, 1000, 2), ("/server_notify", 1)]:
        s.ask(*step)
        s.sync()
    (s.folder / "d.json").write_text(JSON_DEF)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("name")
    p.add_argument("seed", type=int)
    p.add_argument("steps", type=int, nargs="?", default=1500)
    p.add_argument("--server", default="server")
    p.add_argument("--only", default="")
    p.add_argument("--without", type=lambda s: set(s.split(",")), default=set())
    o = p.parse_args()
    rng = random.Random(o.seed)
    good = [g for g in GOOD if o.only in g[0] and g[0] not in o.without]
    found: dict = {}
    s, boots, last = None, 0, []
    end = time.time() + 55
    n = 0
    try:
        while n < o.steps and time.time() < end:
            if s is None:
                s = rig.Server(rig.API / o.name / f"{boots:02d}", o.server)
                boots += 1
                setup(s)
                last = []
            n += 1
            step = spoil(rng, rng.choice(good))
            if rng.random() < 0.05 and not o.only:
                step = ["raw", bytes(rng.randrange(256) for _ in range(rng.randrange(1, 60)))]
            last.append(step)
            began = time.time()
            try:
                if step[0] == "raw":
                    s.raw(step[1])
                else:
                    try:
                        s.send(*step)
                    except (ValueError, TypeError):
                        continue
                s.sync(12.0)
                took = time.time() - began
                if took > 2.0:
                    found.setdefault(f"slow {step[0]}", f"{took:.1f} s: {shown(step)}")
                    s.stop()  # what it left behind would be blamed on the next
                    s = None
                    continue
                if n % 10 == 0:
                    s.settle(4)
                if s.panicked():
                    raise rig.Dead("panicked")
            except rig.Dead:
                time.sleep(0.2)
                why = s.panicked() or f"{s.process.poll()} {s.tail(2)}"
                key = why.split("panicked at")[-1].split("\n")[0].strip()
                if key not in found:
                    found[key] = f"{why[:300]}\n    after {shown(step)}\n    before it {shown(last[-2]) if len(last) > 1 else ''}"
                s.stop()
                s = None
    finally:
        if s:
            s.stop()
    print(f"seed {o.seed}: {n} commands, {boots} boots, {len(found)} findings")
    for key, what in found.items():
        print(f"  {'' if key.startswith('slow') else 'FAIL alive '}{key[:120]}\n    {what[:900]}")
    return bool(found)


if __name__ == "__main__":
    sys.exit(main())
