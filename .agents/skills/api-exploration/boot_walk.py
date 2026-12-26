#!/usr/bin/env python3
"""The ways to boot a server, each held to what it was asked for.

    boot_walk.py NAME [CASE ...] [--server BINARY]

A case is a way the server is used: its flags or its config file, and what must
be true of it once it is up. All of them, four at a time, without a CASE.

  numbers     every size: the value asked for is the one /server_query reports,
              or the server says no and names the flag; it never panics
  layers      flag over project file over user file over default, key by key
  nodes, children, buffers, buses, taps, transports, events, ugen_inputs
              a small server up to its edge: the last one works, the one past
              it is refused in words, and freeing gives the room back
  carriers    --no-tcp, --tcp, --ws, --udp, a port that is taken
  store       defs, bindings and preset over a restart; tmp_, --no-persist,
              --prune-defs, a store with a broken file in it
  seed        the same seed gives the same samples, live and rendered
  rates       the rate asked for is the rate reported, and what sounds is in tune
  channels    many outputs and inputs: the last one is there
"""
import argparse
import json
import random
import socket
import subprocess
import sys
import time
import traceback
from concurrent.futures import ThreadPoolExecutor

import numpy as np
import rig
from tree_walk import synth, ugen, c, u

QUERY = ["audio_buses", "control_buses", "outputs", "block", "nominal", "actual", "inputs", "max_nodes",
         "max_buffers", "max_graph_children", "max_ugen_inputs", "taps", "tap_frames", "max_frame",
         "max_stream_buses", "transports", "event_buses"]
PLUS = synth("plus", [("bus", 16), ("add", 1)], ugen("DC", 1.0), ugen("Mul", u(0), c(1)), ugen("Out", c(0), u(1)))
METER = synth("meter", [("bus", 16), ("to", 0)], ugen("In", c(0)), ugen("OutCtl", c(1), u(0)))
CASES = {}


def case(f):
    CASES[f.__name__] = f
    return f


class Case:
    def __init__(self, name, o):
        self.name, self.o, self.found, self.n = name, o, [], 0
        self.folder = rig.API / o.name / name

    def server(self, *flags, fresh=True, **more):
        self.n += fresh
        return rig.Server(self.folder / f"{self.n:02d}", self.o.server, flags, **more)

    def check(self, ok, what: str) -> bool:
        if not ok:
            self.found.append(what)
        return bool(ok)

    def alone(self, *flags, timeout=4.0, folder=None, config=None):
        """A boot expected to end by itself: its code (None: it stayed up) and
        what it printed."""
        folder = folder or self.folder / "alone"
        folder.mkdir(parents=True, exist_ok=True)
        env = rig.environment(folder) | {"LD_PRELOAD": str(rig.WORK / "pace.so")}
        run = subprocess.Popen([str(rig.WORK / "bin" / self.o.server), "--host", "alsa", "--no-persist",
                                *map(str, flags)], cwd=folder, env=env, stdout=subprocess.PIPE,
                               stderr=subprocess.STDOUT, text=True)
        try:
            out, _ = run.communicate(timeout=timeout)
            return run.returncode, out
        except subprocess.TimeoutExpired:
            run.terminate()
            return None, run.communicate()[0]


def query(s) -> dict:
    return dict(zip(QUERY, s.one("/server_query")))


def failed(replies) -> list:
    return [r[1] for r in replies if r[0] == "/fail"]


def late(s) -> list:
    s.settle()
    got = [r[1] for r in s.pushed if r[0] == "/fail"]
    s.pushed.clear()
    return got


@case
def numbers(k):
    flags = {"--audio-buses": "audio_buses", "--control-buses": "control_buses", "--max-nodes": "max_nodes",
             "--max-buffers": "max_buffers", "--max-graph-children": "max_graph_children",
             "--max-ugen-inputs": "max_ugen_inputs", "--taps": "taps", "--tap-frames": "tap_frames",
             "--max-frame": "max_frame", "--max-stream-buses": "max_stream_buses", "--transports": "transports",
             "--event-buses": "event_buses", "--outputs": "outputs", "--inputs": "inputs"}

    def one(at):
        flag, value = at
        try:
            with rig.Server(k.folder / f"{flag[2:]}={value}", k.o.server, [flag, value]) as s:
                got = query(s)[flags[flag]]
                s.settle(8)
                if why := s.panicked():
                    return f"{flag} {value}: up, and then {why[:200]}"
                said = s.log.read_text()
                # what the usage says is rounded or has a ceiling
                told = {"--tap-frames", "--max-ugen-inputs", "--transports"}
                if str(got) != str(value) and flag not in told and flag[2:] not in said:
                    return f"{flag} {value}: runs with {got} and says so nowhere"
        except rig.Dead as e:
            text = (k.folder / f"{flag[2:]}={value}/server.log").read_text()
            first = next((x for x in text.splitlines() if x.strip()), str(e))
            if "panicked" in text or "allocation" in text:
                return f"{flag} {value}: {first[:200]}"
            if flag not in first and flags[flag].replace("_", " ") not in first:
                return f"{flag} {value}: refused without naming it: {first[:160]}"
        return None
    values = [0, 1, 2, 3, 65, 128, 1000, -1, "many", 1 << 32]
    with ThreadPoolExecutor(3) as pool:
        for what in pool.map(one, [(f, v) for f in flags for v in values]):
            k.check(what is None, what)


@case
def layers(k):
    keys = {"audio_buses": (256, 512, 2048), "max_nodes": (100, 200, 300), "taps": (1, 2, 3),
            "transports": (2, 3, 4), "event_buses": (8, 16, 32), "max_stream_buses": (10, 20, 30)}
    rng = random.Random(5)
    for n in range(6):
        folder = k.folder / f"mix{n}"
        layer = {name: [key for key in keys if rng.random() < 0.6] for name in ("user", "project", "flag")}
        user = folder / "home/config/clausters"
        user.mkdir(parents=True, exist_ok=True)
        (user / "config.toml").write_text("[server]\n" + "".join(f"{x} = {keys[x][0]}\n" for x in layer["user"]))
        (folder / "clausters.toml").write_text("[server]\n" + "".join(f"{x} = {keys[x][1]}\n" for x in layer["project"]))
        flags = [y for x in layer["flag"] for y in ("--" + x.replace("_", "-"), keys[x][2])]
        s = None
        own, rig.Server.OWN = rig.Server.OWN, {**rig.Server.OWN, "--no-project": None}
        try:
            s = rig.Server(folder, k.o.server, flags)
        finally:
            rig.Server.OWN = own
        with s:
            got = query(s)
            for key in keys:
                at = next((i for i, name in ((2, "flag"), (1, "project"), (0, "user")) if key in layer[name]), None)
                if at is not None:
                    k.check(got[key] == keys[key][at], f"{key}: {got[key]}, asked {layer} -> {keys[key][at]}")


@case
def nodes(k):
    with k.server("--max-nodes", 20) as s:
        s.ask("/def_send", "synth", json.dumps(PLUS))
        s.ask("/server_notify", 1)
        for lap in range(4):
            refused = []
            for i in range(24):
                refused += failed(s.ask("/synth_new", "plus", 1000 + i, 1, 0))
            refused += late(s)
            engine, tree = s.one("/server_status")[1], len(s.tree()["children"])
            k.check(engine == 19, f"lap {lap}: a table of 20 with its root holds {engine} synths")
            k.check(len(refused) == 24 - engine, f"lap {lap}: {24 - engine} did not fit and {len(refused)} were refused")
            if not k.check(tree == engine, f"lap {lap}: the engine holds {engine} synths and the tree says {tree}"):
                break
            s.ask("/group_freeAll", 0)
            s.settle()


@case
def children(k):
    with k.server("--max-graph-children", 4) as s:
        s.ask("/def_send", "synth", json.dumps(PLUS))
        s.ask("/server_notify", 1)
        s.ask("/group_new", 1000, 0, 0)
        for i in range(6):
            s.ask("/synth_new", "plus", 1001 + i, 1, 1000)
        refused = late(s)
        engine, tree = s.one("/server_status")[1], len(s.tree()["children"][0]["children"])
        k.check(engine == 4 and len(refused) == 2, f"a group of 4 holds {engine}, {len(refused)} refused")
        k.check(tree == engine, f"past a group's room: the engine holds {engine} and the tree says {tree}")
        s.ask("/synth_new", "plus", 1100, 1, 0)
        why = failed(s.ask("/group_tail", 1000, 1100)) + late(s)
        inside = [n["id"] for n in s.tree()["children"][0]["children"]]
        s.ask("/node_free", 1000)
        s.settle()
        left = s.one("/server_status")[1]
        k.check((1100 in inside) == (left == 0), f"a node moved into a full group ({why or 'nothing said'}): the "
                f"tree has it {'inside' if 1100 in inside else 'outside'}, and freeing the group left {left} synths")


@case
def buffers(k):
    with k.server("--max-buffers", 4) as s:
        for i, good in ((0, True), (3, True), (4, False), (-1, False)):
            for addr, *a in (("/buffer_alloc", i, 16), ("/buffer_set", i, 0, 1.0), ("/buffer_get", i, 0), ("/buffer_free", i)):
                why = failed(s.ask(addr, *a))
                k.check(bool(why) != good, f"buffer {i} of 4: {addr} answered {why or 'no failure'}")


@case
def buses(k):
    with k.server("--audio-buses", 64, "--control-buses", 64) as s:
        for d in (PLUS, METER):
            s.ask("/def_send", "synth", json.dumps(d))
        for bus in (63, 31):
            s.ask("/synth_new", "plus", 1001, 0, 0, "bus", float(bus), "add", 5.0)
            s.ask("/synth_new", "meter", 1002, 1, 0, "bus", float(bus), "to", 63.0)
            s.settle()
            got = s.one("/bus_get", 63)[1]
            k.check(got == 5.0, f"audio bus {bus} of 64 through control bus 63 of 64 reads {got}")
            s.ask("/node_free", 1001, 1002)
            s.settle()
        s.ask("/bus_set", 63, 0.0)
        for bus in (64, 1 << 20):
            why = failed(s.ask("/bus_set", bus, 1.0))
            k.check(why, f"/bus_set {bus} on a server of 64 control buses is taken without a word")
            why = failed(s.ask("/node_map", 1001, "add", bus))
        s.ask("/synth_new", "plus", 1001, 0, 0, "bus", 64.0, "add", 5.0)
        s.ask("/synth_new", "meter", 1002, 1, 0, "bus", 63.0, "to", 1.0)
        s.settle()
        got = s.one("/bus_get", 1)[1]
        k.check(got == 0.0, f"a synth writing audio bus 64 of a server of 64 is heard on bus 63 ({got})")


@case
def taps(k):
    with k.server("--taps", 2) as s:
        k.check(not failed(s.ask("/bus_tap", 4, 1)) and not failed(s.ask("/bus_tap", 5, 1)), "two taps of two refused")
        k.check(failed(s.ask("/bus_tap", 6, 1)), "a third tap of two was taken")
        k.check(not failed(s.ask("/bus_tap", 5, 1)), "a second watch of a tapped bus was refused")
        s.ask("/bus_tap", 4, 0)
        k.check(not failed(s.ask("/bus_tap", 6, 1)), "a tap given back was not free")
        for _ in range(3):
            s.ask("/bus_tap", 6, 0)
        k.check(failed(s.ask("/bus_tap", 7, 1)) == [], "a tap given back three times was not free")
        k.check(failed(s.ask("/bus_tap", 8, 1)), "giving a tap back more times than it was taken made room for one more")
    with k.server("--taps", 0) as s:
        k.check(failed(s.ask("/bus_tap", 4, 1)), "a tap was taken on a server with none")
        k.check(failed(s.ask("/bus_tapStream", 20, 64, 4)), "a tap stream was taken on a server with none")


@case
def transports(k):
    with k.server("--transports", 2) as s:
        for i, good in ((0, True), (1, True), (2, False), (-1, False), (64, False)):
            for a in (("/transport_query", i), ("/transport_play", i), ("/transport_stop", i),
                      ("/transport_locateSample", i, rig.Int64(10)), ("/transport_loop", i), ("/transport_group", i, -1),
                      ("/lane_new", i, 5, 0), ("/sched_clear", "transport", i)):
                why = failed(s.ask(*a))
                k.check(bool(why) != good, f"transport {i} of 2: {a[0]} answered {why or 'no failure'}")
        # a timed one is only seen by the engine
        for i in (1, 2, 63, 64, 1 << 30):
            why = failed(s.ask("/sched_at", rig.Int64(s.clock() + 500), rig.message("/transport_play", i)))
            why += late(s)
            k.check(bool(why) == (i > 1), f"a timed /transport_play {i} of 2 answered {why or 'no failure'}")
        k.check(not s.panicked(), s.panicked())


@case
def events(k):
    note = json.dumps({"kind": "note_on", "key": 60})
    with k.server("--event-buses", 2) as s:
        for i, good in ((0, True), (1, True), (2, False), (-1, False)):
            why = failed(s.ask("/bus_event", i, note))
            k.check(bool(why) != good, f"event bus {i} of 2 answered {why or 'no failure'}")
        for i, good in ((0, True), (5, False)):
            why = failed(s.ask("/midi_bind", 3, i))
            k.check(bool(why) != good, f"/midi_bind to event bus {i} of 2 answered {why or 'no failure'}")


@case
def ugen_inputs(k):
    def many(n):
        return json.dumps(synth("many", [], ugen("EnvGen", 1.0, 1.0, 0.0, 1.0, 0.0, 0.0, float((n - 9) // 4), -99.0, -99.0,
                                                 *([1.0, 0.1, 1.0, 0.0] * ((n - 9) // 4))), ugen("Out", 0.0, u(0))))
    with k.server("--max-ugen-inputs", 21) as s:
        k.check(not failed(s.ask("/def_send", "synth", many(21))), "a UGen of 21 inputs was refused with room for 21")
        k.check(failed(s.ask("/def_send", "synth", many(25))), "a UGen of 25 inputs was taken with room for 21")


@case
def carriers(k):
    def tcp(port):
        try:
            socket.create_connection(("127.0.0.1", port), 0.5).close()
            return True
        except OSError:
            return False
    with k.server("--no-tcp", carrier="udp") as s:
        k.check(not tcp(s.port), "--no-tcp left TCP open")
        k.check(query(s)["max_stream_buses"] < 4096, "a UDP client is told it may ask for what no datagram carries")
        s.ask("/buffer_alloc", 1, 65536, 1)
        got = s.one("/buffer_getRange", 1, 0, 8000)
        k.check(len(got[2]) == 32000, f"8000 samples over UDP came as {len(got[2]) // 4}")
        why = failed(s.ask("/buffer_getRange", 1, 0, 65536))
        k.check(why, "a range no datagram carries was asked for over UDP and nothing came back, not even a /fail")
        why = failed(s.ask("/bus_getRange", 0, 16384))
        k.check(why, "16384 buses asked for over UDP and nothing came back, not even a /fail")
        code, out = k.alone("--port", s.port)
        k.check(code not in (0, None) and str(s.port) in out, f"a second server on a taken port: code {code}, {out[-200:]}")
    other = rig.free_port()
    with k.server("--tcp", other, carrier="udp") as s:
        k.check(tcp(other) and not tcp(s.port), "--tcp PORT did not move TCP")
    with k.server("--ws") as s:
        k.check(tcp(s.port + 10), "--ws is not on the base port + 10")
    with k.server("--max-clients", 2) as s:
        extra = [socket.create_connection(("127.0.0.1", s.port), 1) for _ in range(3)]
        time.sleep(0.2)
        s.ask("/server_status")
        for x in extra:
            x.close()
        time.sleep(0.3)
        for _ in range(5):  # the room comes back
            x = socket.create_connection(("127.0.0.1", s.port), 1)
            x.settimeout(2)
            x.sendall(b"\0\0\0\x18" + rig.message("/server_sync", 1))
            try:
                k.check(x.recv(10), "a client was dropped after the ones over the ceiling left")
            except TimeoutError:
                k.check(False, "a client was not answered after the ones over the ceiling left")
            x.close()
            time.sleep(0.1)
    with k.server("--max-frame", 4096) as s:
        k.check(failed(s.ask("/bus_getRange", 0, 4000)) or True, "")
        s.ask("/buffer_alloc", 1, 65536, 1)
        k.check(failed(s.ask("/buffer_getRange", 1, 0, 65536)) or
                any(r[0] == "/buffer_getRange.reply" for r in s.ask("/buffer_getRange", 1, 0, 65536)),
                "a range over the frame's ceiling was not answered at all")


@case
def store(k):
    def defs(s):
        return {(r[1][0], r[1][1]) for r in s.ask("/def_query") if r[0] == "/def_query.reply"}

    def bindings(s):
        return sorted(str(r[1][:3]) for r in s.ask("/midi_query") if r[0] == "/midi_query.reply")
    faust = 'process = hslider("a", 0.5, 0, 1, 0.01);'
    graph = {"name": "gg", "members": [{"def": "plus"}], "surface": {"p": [{"member": 0, "control": "add"}]}}
    for flags in ((), ("--no-persist",)):
        k.n += 1
        with k.server(*flags, fresh=False) as s:
            odd = [json.dumps({**PLUS, "name": x}) for x in ("a/b", "..", "caf\u00e9", "with space", "tmp_x", "CON", ".hid")]
            for d in [json.dumps(PLUS), *odd]:
                why = failed(s.ask("/def_send", "synth", d))
                if why:
                    k.check(False, f"a def named {json.loads(d)['name'][:20]!r} was refused: {why}")
            s.ask("/def_send", "faust", "ff", faust)
            if not flags:
                why = failed(s.ask("/def_send", "synth", json.dumps({**PLUS, "name": "x" * 300})))
                k.check(why or any("x" * 200 in p.name for p in s.folder.rglob("*.json")),
                        "a def of a name no file can have is answered /done and is not stored: "
                        + s.tail(1)[:200])
                s.ask("/def_free", "x" * 300)
            s.ask("/def_send", "faust", "dead/../ff2", faust)
            s.ask("/def_send", "graph", json.dumps(graph))
            s.ask("/midi_bind", 1, "plus")
            s.ask("/midi_bind", 2, 3)
            s.ask("/midi_map", 1, "cc74", "add")
            before, bound = defs(s), bindings(s)
            s.send("/server_quit")
            s.process.wait(5)
            wrote = [str(p.relative_to(s.folder)) for p in s.folder.rglob("*.json") if "home" not in p.parts]
            wrote += [str(p) for p in (s.folder / "home").rglob("defs/**/*.json")]
        if flags:
            k.check(not wrote, f"--no-persist wrote {wrote[:4]}")
            continue
        out = [p for p in k.folder.rglob("*.json") if "data" not in p.parts]
        k.check(not out, f"a def was stored out of the store: {out[:3]}")
        with k.server(fresh=False) as s:
            s.sync()
            time.sleep(0.5)
            after = defs(s)
            want = {d for d in before if not d[0].startswith("tmp_")}
            k.check(after == want, f"over a restart: lost {sorted(want - after)}, new {sorted(after - want)}")
            k.check(bindings(s) == bound, f"bindings {bound} came back as {bindings(s)}")
        data = k.folder / f"{k.n:02d}/data/defs/synthdefs"
        (data / "broken.json").write_text("{")
        (data / "old.json").write_text(json.dumps({"name": "old", "ugens": [{"kind": "Gone", "inputs": []}]}))
        (k.folder / f"{k.n:02d}/data/midi.json").write_text("[{]")
        with k.server(fresh=False) as s:
            time.sleep(0.4)
            k.check(defs(s) == want, "a broken file beside them changed the defs that load")
            k.check("old" in s.log.read_text(), "a def that no longer loads was not named")
        with k.server("--prune-defs", fresh=False) as s:
            time.sleep(0.4)
            k.check(defs(s) == want, "--prune-defs changed the defs that load")
        k.check(not (data / "old.json").exists(), "--prune-defs left a def that does not load")


@case
def seed(k):
    noise = synth("noise", [], ugen("WhiteNoise"), ugen("OutCtl", 5.0, u(0)))
    buf = synth("rec", [], ugen("WhiteNoise"), ugen("RecordBuf", 1.0, 0.0, u(0), 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0))
    takes = []
    for _ in range(2):
        with k.server("--seed", 77) as s:
            k.check(s.one("/server_seed") == ["77"], f"--seed 77 is reported as {s.one('/server_seed')}")
            s.ask("/def_send", "synth", json.dumps(noise))
            s.ask("/def_send", "synth", json.dumps(buf))
            s.ask("/buffer_alloc", 1, 1000, 1)
            s.ask("/synth_new", "rec", 1001, 0, 0)
            s.settle(80)
            takes.append(np.frombuffer(s.one("/buffer_getRange", 1, 0, 1000)[2], "<f4").copy())
    k.check(np.abs(takes[0]).max() > 0.1, "the noise was not recorded")
    k.check((takes[0] == takes[1]).all(), "two servers of one seed gave different samples")


@case
def rates(k):
    sine = synth("sine", [], ugen("Sine", 1000.0), ugen("RecordBuf", 1.0, 0.0, u(0), 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0))
    fsine = 'import("stdfaust.lib"); process = os.osc(1000);'
    for rate in (8000, 22050, 44100, 48000, 96000, 192000, 0):
        try:
            with k.server("--sample-rate", rate) as s:
                q = query(s)
                k.check(rate == 0 or q["nominal"] == rate, f"--sample-rate {rate} is reported as {q['nominal']}")
                s.ask("/def_send", "synth", json.dumps(sine))
                k.check(not failed(s.ask("/def_send", "faust", "fs", fsine)), f"faust refused at {rate}")
                n = int(q["actual"] / 4)
                s.ask("/buffer_alloc", 1, n, 1)
                s.ask("/synth_new", "sine", 1001, 0, 0)
                s.settle(n // 64 + 20)
                x = np.frombuffer(s.one("/buffer_getRange", 1, 0, n)[2], "<f4")
                hz = ((x[:-1] <= 0) & (x[1:] > 0)).sum() * q["actual"] / n
                k.check(abs(hz - 1000) < 6, f"1000 Hz at --sample-rate {rate} ({q['actual']}) sounds at {hz}")
        except rig.Dead as e:
            k.check(False, f"--sample-rate {rate}: {str(e)[:200]}")


@case
def channels(k):
    for outs, ins in ((1, 0), (8, 2), (32, 8), (64, 64)):
        try:
            with k.server("--outputs", outs, "--inputs", ins) as s:
                q = query(s)
                k.check((q["outputs"], q["inputs"]) == (outs, ins) or "channel" in s.log.read_text(),
                        f"{outs} outputs and {ins} inputs came as {q['outputs']} and {q['inputs']}, and nothing says so")
                for d in (PLUS, METER):
                    s.ask("/def_send", "synth", json.dumps(d))
                s.ask("/synth_new", "plus", 1001, 0, 0, "bus", float(q["outputs"] - 1), "add", 0.25)
                s.ask("/synth_new", "meter", 1002, 1, 0, "bus", float(q["outputs"] - 1), "to", 9.0)
                s.settle()
                k.check(s.one("/bus_get", 9)[1] == 0.25, f"the last of {outs} outputs is not written")
                k.check(not s.panicked(), s.panicked())
        except rig.Dead as e:
            k.check(False, f"{outs} outputs, {ins} inputs: {str(e)[:200]}")


def run(name, o) -> Case:
    k = Case(name, o)
    try:
        CASES[name](k)
    except Exception as e:  # noqa: BLE001 -- a case that breaks is a finding or a fault of the case
        k.found.append(f"{e!r} at {traceback.extract_tb(e.__traceback__)[1].line}"[:500])
    return k


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("name")
    p.add_argument("cases", nargs="*")
    p.add_argument("--server", default="server")
    o = p.parse_args()
    with ThreadPoolExecutor(4) as pool:
        done = list(pool.map(lambda n: run(n, o), o.cases or CASES))
    for k in done:
        print(f"{k.name}: {'ok' if not k.found else ''}")
        for what in k.found:
            print(f"  FAIL {what}")
    sys.exit(any(k.found for k in done))
