#!/usr/bin/env python3
"""Random commands on the node tree, held against rules that are always true.

    tree_walk.py NAME SEED [STEPS] [--server BINARY] [--replay FILE] [--without WHAT,...]

Every synth of the walk is an affine step on an audio bus (in * mul + add), so
the constant a bus ends at says which synths ran, in which order and with which
values: it is the engine's own account of its tree, against which the one the
server answers with is held.

  refused  a command answered /fail changed nothing
  model    the tree is the one the protocol's reference says the command makes
  sound    what is heard is what the tree says: same nodes, order and values
  count    the engine counts as many synths and groups as the tree has
  notice   /node_start and /node_end tell of the nodes the tree has
  freed    with everything freed the server is as it booted, and holds a graph
           that takes every bus kept for graphs
  score    the same commands rendered offline end at the same sound
  alive    the server answered to the end and nothing in it panicked

The first failure ends the walk, since what follows it is its consequence. It
prints one line and leaves steps.json (which --replay takes and shrink.py
shortens) and failures.json. --without leaves out what a known fault needs:
multi (a second target in one command), bad (ids that are not there), graph,
timed, map, unmap, range (a run of controls on a group), leak (the graphs'
buses at the end), reuse (an id just freed), faust, parallel, sort.
"""
import argparse
import json
import random
import subprocess
import sys

import rig
from rig import Int64, message

BUSES = range(16, 24)
VALUES = range(100, 106)  # control buses the client writes
PROBED = 8100
ARENA, PROBE = 1000, 999
MULS = [-1.0, 0.5, 1.0, -0.5]


def ugen(kind, *inputs):
    return {"kind": kind, "inputs": [{"const": float(i)} if isinstance(i, (int, float)) else i
                                     for i in inputs]}


def synth(name, controls, *ugens):
    return {"name": name, "controls": [{"name": n, "default": float(d)} for n, d in controls],
            "ugens": list(ugens)}


def c(i):
    return {"control": i}


def u(i):
    return {"ugen": i}


N = len(BUSES)
SYNTHS = [
    synth("aff", [("bus", 16), ("mul", 1), ("add", 0)],
          ugen("In", c(0)), ugen("MulAdd", u(0), c(1), c(2)), ugen("ReplaceOut", c(0), u(1))),
    # the same controls in another order: a value set by name must land by name
    synth("ffa", [("add", 0), ("bus", 16), ("mul", 1)],
          ugen("In", c(1)), ugen("MulAdd", u(0), c(2), c(0)), ugen("ReplaceOut", c(1), u(1))),
    synth("plus", [("bus", 16), ("add", 0)], ugen("DC", 1.0), ugen("Mul", u(0), c(1)),
          ugen("Out", c(0), u(1))),
    synth("copy", [("src", 16), ("bus", 17)], ugen("In", c(0)), ugen("ReplaceOut", c(1), u(0))),
    synth("probe", [], *[ugen("In", b) for b in BUSES],
          *[ugen("OutCtl", PROBED + i, u(i)) for i in range(N)],
          *[ugen("Out", i, u(i)) for i in range(N)]),
]
FAUST = ('mul = nentry("mul",1,-1000,1000,0.001); add = nentry("add",0,-1000,1000,0.001);'
         'process = *(mul) : +(add);')
GRAPHS = [
    {"name": "chain", "buses": [{"name": "mix", "rate": "audio", "channels": 1}],
     "members": [{"def": "plus", "controls": {"bus": "mix", "add": 3.0}},
                 {"def": "aff", "controls": {"bus": "mix", "mul": 0.5}},
                 {"def": "copy", "controls": {"src": "mix", "bus": 20.0}},
                 {"def": "plus", "slot": "more", "controls": {"bus": "mix", "add": 1.0}}],
     "surface": {"level": [{"member": 0, "control": "add", "mul": 2.0, "add": 1.0}],
                 "scale": [{"member": 1, "control": "mul"}],
                 "to": [{"member": 2, "control": "bus"}],
                 "extra": [{"member": 3, "control": "add"}]},
     "defaults": {"level": 2.0}},
    {"name": "nest", "buses": [{"name": "own", "rate": "audio", "channels": 1}],
     "members": [{"def": "chain", "kind": "graph"},
                 {"def": "plus", "controls": {"bus": "own", "add": 4.0}},
                 {"def": "copy", "controls": {"src": "own", "bus": 21.0}}],
     "surface": {"deep": [{"member": 0, "port": "level", "mul": 2.0}]}},
]


def whole_graph(audio: int, control: int) -> dict:
    """A graph that takes every private bus there is: made only if none leaked."""
    return {"name": "whole", "members": [{"def": "plus", "controls": {"bus": "a", "add": 0.0}}],
            "buses": [{"name": "a", "rate": "audio", "channels": audio},
                      {"name": "k", "rate": "control", "channels": control}], "surface": {}}


class Model:
    """The tree as the protocol's reference describes it, kept beside the server's."""

    def __init__(self, tree: dict):
        self.nodes, self.paused, self.graphs, self.freed = {}, set(), set(), []
        self.values = dict.fromkeys(VALUES, 0.0)
        # controls left at what an audio bus last gave, which nothing reads
        self.unread = set()
        self.adopt(tree)

    def adopt(self, tree: dict) -> None:
        self.nodes = {}

        def visit(n, parent):
            self.nodes[n["id"]] = n | {"parent": parent}
            if "children" in n:
                self.nodes[n["id"]]["children"] = [k["id"] for k in n["children"]]
                for k in n["children"]:
                    visit(k, n["id"])
        visit(tree, 0)
        self.paused &= set(self.nodes)
        self.graphs &= set(self.nodes)

    def under(self, i: int) -> list:
        n = self.nodes[i]
        return [i, *(x for k in n.get("children", ()) for x in self.under(k))]

    def is_group(self, i) -> bool:
        return i in self.nodes and "children" in self.nodes[i]

    def graphic(self, i) -> bool:
        """At, under or over a graph's node, whose own rules are not modelled."""
        if i not in self.nodes:
            return False
        up = i
        while up:
            if up in self.graphs:
                return True
            up = self.nodes[up]["parent"]
        return any(x in self.graphs for x in self.under(i))

    def drop(self, i: int) -> None:
        kin = self.nodes[self.nodes[i]["parent"]]["children"]
        kin.remove(i)
        for x in self.under(i):
            self.freed = [*self.freed[-60:], x]
            del self.nodes[x]
            self.paused.discard(x)
            self.graphs.discard(x)

    def place(self, action: int, target: int):
        """(group, index) where a node lands, or None where it cannot."""
        if action in (0, 1):
            if not self.is_group(target):
                return None
            return target, 0 if action == 0 else len(self.nodes[target]["children"])
        if target not in self.nodes or target == 0:
            return None
        parent = self.nodes[target]["parent"]
        return parent, self.nodes[parent]["children"].index(target) + (action == 3)

    def insert(self, node: dict, action: int, target: int) -> bool:
        spot = self.place(action, target) if action != 4 else self.place(2, target)
        if spot is None or node["id"] in self.nodes:
            return False
        if action == 4:
            self.drop(target)
        self.nodes[spot[0]]["children"].insert(spot[1], node["id"])
        self.nodes[node["id"]] = node | {"parent": spot[0]}
        return True

    def move(self, i: int, action: int, target: int) -> bool:
        spot = self.place(action, target)
        if i not in self.nodes or i in (0, target) or spot is None or spot[0] in self.under(i):
            return False
        self.nodes[self.nodes[i]["parent"]]["children"].remove(i)
        spot = self.place(action, target)
        self.nodes[spot[0]]["children"].insert(spot[1], i)
        self.nodes[i]["parent"] = spot[0]
        return True

    def key(self, n: dict, name):
        if isinstance(name, int):
            return name if 0 <= name < len(n["controls"]) else None
        return next((k for k, (own, _) in enumerate(n["controls"]) if own == name), None)

    def set(self, i: int, name, value: float) -> None:
        for x in self.under(i):
            n = self.nodes[x]
            if "def" in n and (k := self.key(n, name)) is not None:
                n["controls"][k] = (n["controls"][k][0], value)
                n["maps"] = [m for m in n["maps"] if m[0] != k]

    def map(self, i: int, name, bus: int, audio: int) -> None:
        for x in self.under(i):
            n = self.nodes[x]
            if "def" in n and (k := self.key(n, name)) is not None:
                old = next((m for m in n["maps"] if m[0] == k), None)
                n["maps"] = [m for m in n["maps"] if m[0] != k]
                if bus >= 0:
                    n["maps"].append((k, bus, audio))
                elif old and not old[2]:  # it keeps the last value it had
                    n["controls"][k] = (n["controls"][k][0], self.values.get(old[1], 0.0))

    def rows(self) -> dict:
        """What is compared: of a mapped control, the map and not the value."""
        out = {}
        for i, n in self.nodes.items():
            if "children" in n:
                kids = n["children"]
                out[i] = ("group", n["parent"], n["name"], n["sort"], n["parallel"],
                          sorted(kids) if n["sort"] == 1 else list(kids))
            else:
                mapped = {m[0] for m in n["maps"]}
                out[i] = ("synth", n["parent"], n["def"], sorted(map(tuple, n["maps"])),
                          [None if k in mapped else v for k, (_, v) in enumerate(n["controls"])])
        return out

    def heard(self) -> list | None:
        """What the probe hears of this tree, a block at a time from silence;
        None where a control holds a value nobody can read back."""
        self.unread = {(i, k) for i, k in self.unread if i in self.nodes}
        if self.unread:
            return None
        buses, out = {}, None

        def run(i):
            nonlocal out
            if i in self.paused:
                return
            n = self.nodes[i]
            for k in n.get("children", ()):
                run(k)
            if "children" in n:
                return
            if n["def"] == "probe":
                out = [buses.get(b, 0.0) for b in BUSES]
                return
            v = {name: value for name, value in n["controls"]}
            for k, bus, audio in n["maps"]:
                v[n["controls"][k][0]] = buses.get(bus, 0.0) if audio else self.values.get(bus, 0.0)
            d = n["def"]
            if d in ("aff", "ffa"):
                b = int(v["bus"])
                buses[b] = buses.get(b, 0.0) * v["mul"] + v["add"]
            elif d == "plus":
                buses[int(v["bus"])] = buses.get(int(v["bus"]), 0.0) + v["add"]
            elif d == "copy":
                buses[int(v["bus"])] = buses.get(int(v["src"]), 0.0)
            elif d == "faf":
                into, read = int(v["out"]), buses.get(int(v["in"]), 0.0)
                # an effect on a bus takes its place; onto another, it adds
                under = 0.0 if into == int(v["in"]) else buses.get(into, 0.0)
                buses[into] = under + read * v["mul"] + v["add"]
        run(0)
        return out


class Refused(Exception):
    """The reference says this command is answered /fail."""


def apply(m: Model, step: list) -> bool:
    """The command on the model. False where the model does not know its rule
    and takes the server's word for the tree."""
    addr, *a = step
    if addr == "/synth_new":
        name, i, action, target, *pairs = a
        if i == -1:
            return False
        controls = [[n, v] for n, v in DEFAULTS[name]]
        node = {"id": i, "def": name, "controls": controls, "maps": []}
        for k, v in zip(pairs[::2], pairs[1::2]):
            if (at := m.key(node, k)) is not None:
                controls[at][1] = v
        node["controls"] = [tuple(x) for x in controls]
        m.insert(node, action, target)
    elif addr == "/group_new":
        while a:
            i, action, target, *a = a
            name = a.pop(0) if a and isinstance(a[0], str) else ""
            spot = m.place(action if action != 4 else 2, target)
            if name and spot and any(m.nodes[k].get("name") == name or str(k) == name
                                     for k in m.nodes[spot[0]]["children"]):
                raise Refused
            m.insert({"id": i, "name": name, "sort": 0, "parallel": 0, "children": []}, action, target)
    elif addr == "/group_name":
        for i, name in zip(a[::2], a[1::2]):
            if not m.is_group(i):
                raise Refused
            kin = m.nodes[m.nodes[i]["parent"]]["children"]
            if name and any(m.nodes[k].get("name") == name for k in kin if k != i):
                raise Refused
            m.nodes[i]["name"] = name
    elif addr == "/node_free":
        for i in a:
            if i in m.nodes and i != 0:
                m.drop(i)
    elif addr in ("/group_freeAll", "/group_deepFree"):
        for g in a:
            if m.is_group(g):
                deep = addr == "/group_deepFree"
                for x in (m.under(g)[1:] if deep else list(m.nodes[g]["children"])):
                    if x in m.nodes and (not deep or "def" in m.nodes[x]):
                        m.drop(x)
    elif addr in ("/node_before", "/node_after"):
        for i, t in zip(a[::2], a[1::2]):
            into_sorted(m, m.nodes[t]["parent"] if t in m.nodes else None)
            m.move(i, 2 if addr == "/node_before" else 3, t)
    elif addr in ("/group_head", "/group_tail"):
        for g, i in zip(a[::2], a[1::2]):
            into_sorted(m, g)
            m.move(i, 0 if addr == "/group_head" else 1, g)
    elif addr == "/node_order":
        action, target, *ids = a
        for i in ids:
            into_sorted(m, target if action < 2 else m.nodes.get(target, {}).get("parent"))
            m.move(i, action, target)
            action, target = 3, i
    elif addr == "/node_run":
        for i, flag in zip(a[::2], a[1::2]):
            if i not in m.nodes:
                raise Refused
            (m.paused.discard if flag else m.paused.add)(i)
    elif addr in ("/node_set", "/node_setRange", "/node_fill", "/node_map", "/node_mapAudio",
                  "/node_mapRange"):
        i, *a = a
        if i not in m.nodes:
            raise Refused
        if m.graphic(i):
            return False
        if addr == "/node_set":
            for k, v in zip(a[::2], a[1::2]):
                m.set(i, k, v)
        elif addr in ("/node_map", "/node_mapAudio"):
            for k, b in zip(a[::2], a[1::2]):
                m.map(i, k, b, int(addr == "/node_mapAudio"))
        else:
            return False  # a range on a group of several defs is judged by the sound
    elif addr in ("/group_sortMode", "/group_parallel"):
        for g, mode in zip(a[::2], a[1::2]):
            if not m.is_group(g):
                raise Refused
            m.nodes[g]["sort" if addr == "/group_sortMode" else "parallel"] = mode
    elif addr == "/bus_set":
        m.values.update(zip(a[::2], a[1::2]))
    elif addr == "/bus_fill":
        m.values.update(dict.fromkeys(range(a[0], a[0] + a[1]), a[2]))
    else:
        return False
    return True


def into_sorted(m: Model, group) -> None:
    if group in m.nodes and m.nodes[group].get("sort") == 1:
        raise Refused


def choose(m: Model, rng, without: set) -> list:
    groups = [i for i in m.nodes if m.is_group(i) and i != 0]
    synths = [i for i, n in m.nodes.items() if "def" in n and i != PROBE]
    every = groups + synths

    def fresh():
        freed = [i for i in m.freed if i not in m.nodes]
        if "reuse" not in without and freed and rng.random() < 0.2:
            return freed[-1]
        return rng.choice([i for i in range(1001, 1200) if i not in m.nodes and i not in m.freed])

    def one(of):
        if "bad" not in without and rng.random() < 0.06:
            return rng.choice([fresh(), 4242])
        return rng.choice(of) if of else 4242

    def times():
        return 1 if "multi" in without or rng.random() < 0.6 else rng.randrange(2, 4)

    def number():
        return rng.choice([rng.choice(MULS), float(rng.randrange(-9, 10))])

    def pair():
        k = rng.choice(["mul", "add", "bus", "bus", "src", "in", "out", 0, 1, 2])
        # an index names whatever the def has there: a value every control takes
        return [k, rng.choice(MULS) if k == "mul" else float(rng.randrange(-9, 10)) if k == "add"
                else float(rng.choice(BUSES))]

    def flat(make, n=None):
        return [x for _ in range(n or times()) for x in make()]

    kinds = {"synth": 9 if len(synths) < 24 else 1, "group": 3 if len(groups) < 10 else 0,
             "free": 3, "freeall": 0.6, "move": 6, "order": 2, "run": 2.5, "set": 7, "range": 1.5,
             "name": 1, "bus": 2}
    kinds |= {k: v for k, v in {"map": 4, "sort": 1.2, "parallel": 1.2, "graph": 3}.items()
              if k not in without}
    kind = rng.choices(list(kinds), list(kinds.values()))[0]
    if kind == "synth":
        name = rng.choice(["aff", "aff", "ffa", "plus", "copy"] + ["faf"] * ("faust" not in without))
        i = -1 if rng.random() < 0.1 else one(every) if rng.random() < 0.05 and "bad" not in without else fresh()
        action = rng.choice([0, 1, 1, 2, 3, 4] if synths else [0, 1])
        target = one(groups) if action < 2 else one([x for x in every if x != ARENA] or every)
        # a FaustDef's buses are 0 until set, and those are the render's outputs
        own = ["in", 16.0, "out", 16.0] if name == "faf" else []
        return ["/synth_new", name, i, action, target, *own, *flat(pair, rng.randrange(0, 4))]
    if kind == "group":
        def group():
            action = rng.choice([0, 1, 1, 2, 3])
            made = [fresh(), action, one(groups if action < 2 else every)]
            return made + ([rng.choice("abcd")] if rng.random() < 0.3 else [])
        return ["/group_new", *flat(group)]
    if kind == "free":
        return ["/node_free", *(one([x for x in every if x != ARENA] or [4242]) for _ in range(times()))]
    if kind == "freeall":
        return [rng.choice(["/group_freeAll", "/group_deepFree"]), one(groups)]
    if kind == "move":
        addr = rng.choice(["/node_before", "/node_after", "/group_head", "/group_tail"])
        if addr.startswith("/node"):
            return [addr, *flat(lambda: [one(every), one(every)])]
        return [addr, *flat(lambda: [one(groups), one(every)])]
    if kind == "order":
        action = rng.randrange(4)
        return ["/node_order", action, one(groups if action < 2 else every),
                *(one(every) for _ in range(times()))]
    if kind == "run":
        return ["/node_run", *flat(lambda: [one(every), rng.choice([0, 0, 1])])]
    if kind == "set":
        return ["/node_set", one(every), *flat(pair)]
    if kind == "range":
        if "range" in without:
            every = [i for i in synths if m.nodes[i]["def"] != "copy"
                     and any(n == "mul" for n, _ in m.nodes[i]["controls"])] or [PROBE + 3000]
        if rng.random() < 0.5:
            return ["/node_fill", one(every), *flat(lambda: [rng.choice(["mul", "add"]), 1, rng.choice(MULS)])]
        return ["/node_setRange", one(every),
                *flat(lambda: [rng.choice(["mul", "add"]), 1, rng.choice(MULS)])]
    if kind == "map":
        audio = rng.random() < 0.3
        return ["/node_mapAudio" if audio else "/node_map", one(every),
                *flat(lambda: [rng.choice(["mul", "add"]),
                               rng.choice([*[-1] * ("unmap" not in without),
                                           *(BUSES if audio else VALUES)])])]
    if kind == "name":
        return ["/group_name", *flat(lambda: [one(groups), rng.choice(["", *"abcd"])])]
    if kind == "sort":
        return ["/group_sortMode", *flat(lambda: [one(groups), rng.choice([0, 1, 1, 2])])]
    if kind == "parallel":
        return ["/group_parallel", *flat(lambda: [one(groups), rng.choice([0, 1, 1])])]
    if kind == "bus":
        if rng.random() < 0.3:
            return ["/bus_fill", rng.choice(VALUES[:3]), rng.randrange(1, 4), number()]
        return ["/bus_set", *flat(lambda: [rng.choice(VALUES), number()])]
    graphs = sorted(m.graphs)
    what = rng.choice(["new", "slot", "set", "map", "move"] if graphs else ["new"])
    if what == "new" and len(graphs) < 6:
        return ["/graph_new", rng.choice(["chain", "nest"]), rng.choice([-1, fresh()]),
                rng.choice([0, 1]), one(groups), *(["level", 1.0] if rng.random() < 0.5 else [])]
    g = one(graphs or [4242])
    if what == "slot":
        return ["/graph_addSlot", g, "more", rng.choice([-1, fresh()]), "extra", number()]
    if what == "map":
        return ["/graph_map", g, rng.choice(["level", "scale", "deep"]), rng.choice([-1, *VALUES]), 0]
    if what == "move":
        return ["/graph_moveSlot", one(graphs or [4242]), one(graphs or [4242])]
    return ["/node_set", g, rng.choice(["level", "deep", "extra"]), number()]


DEFAULTS = {}


def close(a, b) -> bool:
    return all(abs(x - y) <= 1e-3 + 1e-3 * abs(y) for x, y in zip(a, b))


class Walk:
    def __init__(self, options):
        self.o = options
        self.folder = rig.API / options.name
        self.steps, self.taken, self.failure = [], [], None
        self.silent = {}

    def fail(self, rule: str, detail: str) -> None:
        if self.failure is None:
            self.failure = {"rule": rule, "at": len(self.steps), "detail": detail}
            last = self.steps[-1] if self.steps else ""
            print(f"seed {self.o.seed} FAIL {rule} at step {len(self.steps)} {last}: {detail[:600]}",
                  flush=True)

    def setup(self, s) -> None:
        self.start = [["/def_send", "synth", json.dumps(d)] for d in SYNTHS]
        self.start.append(["/def_send", "faust", "faf", FAUST])
        self.start += [["/def_send", "graph", json.dumps(g)] for g in GRAPHS]
        for step in self.start:
            for addr, a in s.ask(*step):
                if addr == "/fail":
                    raise RuntimeError(f"{step[:2]}: {a}")
        for i, d in enumerate([*(d["name"] for d in SYNTHS), "faf"], 900):
            s.ask("/synth_new", d, i, 0, 0)
            made = next(n for n in s.tree()["children"] if n["id"] == i)
            DEFAULTS[d] = made["controls"]
            s.ask("/node_free", i)
        s.settle()
        s.pushed.clear()
        s.ask("/server_notify", 1)
        self.nodes = [["/group_new", ARENA, 0, 0], ["/synth_new", "probe", PROBE, 1, 0]]
        for step in self.nodes:
            s.ask(*step)

    def step(self, s, m: Model, step: list, timed: bool) -> None:
        addr, *a = step
        before = m.rows()
        old = {i: ([tuple(c) for c in n["controls"]], list(n["maps"]))
               for i, n in m.nodes.items() if "def" in n}
        if timed:
            s.send("/sched_at", Int64(s.clock() + 1600), message(addr, *a))
            replies = s.sync()
            s.settle(60)
        else:
            replies = s.ask(addr, *a)
        refused = next((r[1] for r in replies if r[0] == "/fail"), None)
        tree = s.tree()
        now = Model(tree)
        if refused:
            if now.rows() != before:
                return self.fail("refused", f"{refused[1]!r} -- and yet {parted(before, now.rows())}")
            return  # judged by the sound too: the engine may have taken a part
        self.taken.append(step)
        ids = set(m.nodes)
        try:
            known = apply(m, step)
        except Refused:
            return self.fail("model", "taken where the reference says it is refused")
        if known:
            if m.rows() != now.rows():
                return self.fail("model", parted(m.rows(), now.rows(), "reference", "server"))
            aimed = {x for x in a if isinstance(x, int) and x >= ARENA}
            if m.rows() == before and aimed - ids and addr != "/node_free":
                self.silent.setdefault(addr, step)
        for i, n in now.nodes.items():
            for k, own in enumerate(n.get("controls", ())):
                gave = any(x[0] == k and x[2] for x in old.get(i, ((), ()))[1])
                if gave and not any(x[0] == k for x in n["maps"]) and "map" in addr:
                    m.unread.add((i, k))
                elif i in old and (old[i][0][k] != tuple(own) or any(x[0] == k for x in n["maps"])):
                    m.unread.discard((i, k))
        m.adopt(tree)
        if addr in ("/graph_new", "/graph_addSlot"):
            made = [i for i in m.nodes if i not in ids and m.is_group(i)]
            m.graphs |= set(made)

    def listen(self, s, m: Model) -> None:
        s.settle()
        want = m.heard()
        if want is not None:
            args = s.one("/bus_get", *range(PROBED, PROBED + N))
            if not close(args[1::2], want):
                self.fail("sound", f"heard {args[1::2]}, the tree says {want}")
        status = s.one("/server_status")
        synths = sum("def" in n for n in m.nodes.values())
        if (status[1], status[2]) != (synths, len(m.nodes) - synths):
            self.fail("count", f"the engine has {status[1]} synths and {status[2]} groups, "
                               f"the tree {synths} and {len(m.nodes) - synths}")
        for addr, a in s.pushed:
            if addr == "/node_start":
                self.told.add(a[0])
            elif addr == "/node_end":
                self.told.discard(a[0])
        s.pushed.clear()
        if self.told != set(m.nodes) - {0}:
            self.fail("notice", f"told and not there {sorted(self.told - set(m.nodes))}, "
                                f"there and not told {sorted(set(m.nodes) - {0} - self.told)}")
        if why := s.panicked():
            self.fail("alive", why)

    def freed(self, s) -> None:
        s.ask("/node_free", ARENA, PROBE)
        s.ask("/group_freeAll", 0)
        s.settle(80)
        status, tree = s.one("/server_status"), s.tree()
        if (status[1], status[2]) != (0, 1) or tree["children"]:
            return self.fail("freed", f"{status[1]} synths, {status[2]} groups, tree {tree}")
        if "leak" in self.o.without:
            return
        audio, control = s.one("/server_query")[:2]
        whole = whole_graph(audio // 2, control // 2)
        for step in (["/def_send", "graph", json.dumps(whole)], ["/graph_new", "whole", -1, 0, 0]):
            for r in s.ask(*step):
                if r[0] == "/fail":
                    self.fail("freed", f"a bus kept for graphs was not given back: {r[1]}")

    def score(self, heard: list) -> None:
        """The commands the server took, as an OSC score, one each 10 ms."""
        from clausters.base._osclib import score_bundle, timed_score
        timed = [(0.0, step) for step in [*self.start, *self.nodes]]
        timed += [(0.01 * (n + 1), step) for n, step in enumerate(self.taken)]
        end = 0.01 * (len(self.taken) + 10)
        timed.append((end, ["/node_free", PROBE]))
        path, out = self.folder / "score.osc", self.folder / "score.wav"
        path.write_bytes(timed_score((t, score_bundle(t, message(*step))) for t, step in timed))
        run = subprocess.run([str(rig.WORK / "bin" / self.o.server), "--nrt", str(path), str(out),
                              "--channels", str(N), "--format", "int32"], capture_output=True, text=True,
                             env=rig.environment(self.folder), cwd=self.folder, timeout=120)
        if run.returncode:
            return self.fail("score", (run.stderr or run.stdout).strip()[-400:])
        import numpy
        data = out.read_bytes()
        at = data.index(b"data") + 8
        last = numpy.frombuffer(data[at:at + (len(data) - at) // 4 * 4], "<i4")
        last = last[: len(last) // N * N].reshape(-1, N)[-8] / 2 ** 31
        clipped = numpy.clip(heard, -1, 1)
        if not numpy.allclose(last, clipped, atol=1e-3):
            self.fail("score", f"rendered {last.tolist()}, in real time {clipped.tolist()}")

    def run(self) -> None:
        o = self.o
        rng = random.Random(o.seed)
        replay = json.loads(open(o.replay).read()) if o.replay else None
        self.told = set()
        try:
            with rig.Server(self.folder, o.server, o.flags.split()) as s:
                self.setup(s)
                m = Model(s.tree())
                self.listen(s, m)
                for n in range(len(replay) if replay is not None else o.steps):
                    if replay is not None:
                        timed, step = replay[n]
                    else:
                        step = choose(m, rng, o.without)
                        timed = "timed" not in o.without and rng.random() < 0.15
                    self.steps.append([timed, step])
                    self.step(s, m, step, timed)
                    if not self.failure and (n % 3 == 2 or replay is not None):
                        self.listen(s, m)
                    if self.failure:
                        break
                if not self.failure:
                    self.listen(s, m)
                heard = m.heard()
                if not self.failure:
                    self.freed(s)
                if not self.failure and heard is not None:
                    self.score(heard)
                if why := s.panicked():
                    self.fail("alive", why)
        except rig.Dead as e:
            self.fail("alive", str(e))
        (self.folder / "steps.json").write_text(json.dumps(self.steps))
        (self.folder / "failures.json").write_text(json.dumps([self.failure] if self.failure else []))
        if not self.failure:
            print(f"seed {o.seed} ok: {len(self.steps)} commands, {len(self.taken)} taken", flush=True)
        for step in self.silent.values():
            print(f"    nothing changed and nothing was said: {step}")


def parted(a: dict, b: dict, first="before", second="now") -> str:
    out = []
    for i in sorted(set(a) | set(b)):
        if a.get(i) != b.get(i):
            out.append(f"node {i}: {first} {a.get(i)}, {second} {b.get(i)}")
    return "; ".join(out[:4])


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("name")
    p.add_argument("seed", type=int)
    p.add_argument("steps", type=int, nargs="?", default=60)
    p.add_argument("--server", default="server")
    p.add_argument("--replay")
    p.add_argument("--flags", default="", help="how the server is booted: --flags='--workers 0'")
    p.add_argument("--without", type=lambda s: set(s.split(",")), default=set())
    walk = Walk(p.parse_args())
    walk.run()
    sys.exit(walk.failure is not None)
