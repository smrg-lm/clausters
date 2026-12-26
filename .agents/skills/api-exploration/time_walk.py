#!/usr/bin/env python3
"""Random events at exact samples, held against the signal they should make.

    time_walk.py NAME SEED [EVENTS] [--server BINARY] [--replay FILE] [--flags FLAGS]

A take of a third of a second is recorded into buffers while events scheduled
on the sample clock (/sched_at) fall on it: synths of a constant begin, change
and end; transport 0 plays and stops over a loop or an end mark; notes of a lane
play by its position. The take is compared, sample by sample, with what the
events say.

  events     a constant starts, changes and ends on the samples asked for
  position   the transport's position is the one its plays, stops, loop and end
             make, and a governed synth is frozen with it
  lane       the lane's notes are heard where the position is on them
  freed      what was made is gone when it was to be
  alive      the server answered to the end

--without leaves out a loop that starts after the position (before) or the
position while the transport is stopped (still).
"""
import argparse
import json
import random
import sys

import numpy as np
import rig
from rig import Int64, message
from tree_walk import c, synth, u, ugen

TAKE = 16000
VOICE = synth("voice", [("bus", 16), ("add", 0), ("gate", 1)], ugen("DC", 1.0), ugen("Mul", u(0), c(1)),
              ugen("Out", c(0), u(1)))
REC = synth("rec", [], *[ugen("In", float(b)) for b in (16, 17, 18)], ugen("TransportPos", 0.0),
            *[ugen("RecordBuf", float(k + 1), 0.0, u(k), 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0) for k in range(4)])
#: One more every sample it runs: a frozen one stands still and is silent.
COUNT = synth("count", [], ugen("Phasor", 0.0, 1.0, 1.0, 1e6, 0.0), ugen("Out", 17.0, u(0)))


def choose(rng, events: int, without=()) -> dict:
    ids, plan = [], []
    for _ in range(events):
        at = rng.choice([rng.randrange(TAKE), rng.randrange(TAKE // 64) * 64, *(e[0] for e in plan[-2:])])
        what = rng.random()
        if what < 0.4 or not ids:
            i = 2000 + len(ids)
            ids.append((i, at))
            plan.append([at, "new", i, float(rng.randrange(1, 50))])
        else:
            i, since = rng.choice(ids)
            at = max(at, since)
            plan.append([at, "set", i, float(rng.randrange(1, 50))] if what < 0.75 else [at, "free", i])
    rolls = sorted(rng.sample(range(100, TAKE - 100), rng.randrange(1, 6)))
    roll = [[at, "play" if k % 2 == 0 else "stop"] for k, at in enumerate(rolls)]
    # a pass shorter than a few of the server's turns (10 ms) outruns a lane's feed
    loop = [at := rng.randrange(0, 2500), at + rng.randrange(1500, 4000)] if rng.random() < 0.6 else None
    start = rng.choice([0, 0, 700]) if loop is None or "before" not in without else rng.randrange(*loop)
    end = rng.randrange(start + 500, 6000) if loop is None and rng.random() < 0.6 else None
    notes, at = [], 0
    while at < 5000 and rng.random() < 0.85:
        at += rng.randrange(1, 900)
        length = rng.randrange(1, 900)
        notes.append([at, at + length, float(rng.randrange(1, 50))])
        at += length
    return {"plan": plan, "roll": roll, "start": start, "loop": loop, "end": end, "notes": notes}


def expected(w: dict) -> dict:
    out = {"events": np.zeros(TAKE), "position": np.zeros(TAKE), "governed": np.zeros(TAKE), "lane": np.zeros(TAKE)}
    live, order = {}, sorted(range(len(w["plan"])), key=lambda k: (w["plan"][k][0], k))
    last = 0

    def fill(upto):
        nonlocal last
        out["events"][last:upto] = sum(live.values())
        last = max(last, upto)
    for k in order:
        at, what, i, *v = w["plan"][k]
        fill(at)
        if what == "new":
            live[i] = v[0]
        elif i in live:
            if what == "set":
                live[i] = v[0]
            else:
                del live[i]
    fill(TAKE)
    pos, rolling, count = w["start"], False, 0
    rolls = dict((at, what) for at, what in w["roll"])
    held = {}  # a note sounds a length of the transport's clock from its start
    for n in range(TAKE):
        if n in rolls:
            rolling = rolls[n] == "play"
            if not rolling:
                held.clear()
        if rolling and w["end"] is not None and w["loop"] is None and pos >= w["end"]:
            rolling, pos = False, w["end"]
            held.clear()
        if rolling and w["loop"] and pos == w["loop"][1]:
            pos = w["loop"][0]
            held.clear()  # the wrap releases what sounds
        out["position"][n] = pos
        if rolling:
            count += 1
            out["governed"][n] = count
            for k, (a, b, v) in enumerate(w["notes"]):
                if a == pos:
                    held[(k, n)] = [b - a, v]
            out["lane"][n] = sum(v for _, v in held.values())
            for key in list(held):
                held[key][0] -= 1
                if not held[key][0]:
                    del held[key]
            pos += 1
    return out


class Walk:
    def __init__(self, o):
        self.o, self.folder, self.found = o, rig.API / o.name, []

    def fail(self, rule, detail):
        self.found.append({"rule": rule, "detail": detail})
        print(f"seed {self.o.seed} FAIL {rule}: {detail[:500]}", flush=True)

    def run(self):
        o = self.o
        w = json.loads(open(o.replay).read()) if o.replay else choose(random.Random(o.seed), o.events, o.without.split(","))
        self.folder.mkdir(parents=True, exist_ok=True)
        (self.folder / "steps.json").write_text(json.dumps(w))
        try:
            with rig.Server(self.folder, o.server, o.flags.split()) as s:
                self.take(s, w)
                if why := s.panicked():
                    self.fail("alive", why)
        except rig.Dead as e:
            self.fail("alive", str(e))
        (self.folder / "failures.json").write_text(json.dumps(self.found))
        if not self.found:
            print(f"seed {o.seed} ok: {len(w['plan'])} events, {len(w['roll'])} rolls, {len(w['notes'])} notes, "
                  f"loop {w['loop']}, end {w['end']}")

    def take(self, s, w):
        def ask(*a):
            for r in s.ask(*a):
                if r[0] == "/fail":
                    self.fail("alive", f"{a[0]} refused: {r[1]}")
        for d in (VOICE, REC, COUNT):
            ask("/def_send", "synth", json.dumps(d))
        for k in range(4):
            ask("/buffer_alloc", k + 1, TAKE, 1)
        ask("/group_new", 1000, 1, 0, 1001, 1, 0, 1002, 1, 0)  # governed, notes and events, recorder
        ask("/synth_new", "count", 1500, 0, 1000)
        ask("/transport_group", 0, 1000)
        ask("/transport_locateSample", 0, Int64(w["start"]))
        if w["loop"]:
            ask("/transport_loop", 0, Int64(w["loop"][0]), Int64(w["loop"][1]))
        if w["end"] is not None:
            ask("/transport_end", 0, Int64(w["end"]))
        if w["notes"]:
            ask("/lane_new", 0, 1, 1001)
            ask("/lane_set", 1, json.dumps({"notes": [
                [a, b, "voice", {"bus": 18.0, "add": v}, "free"] for a, b, v in w["notes"]]}))
        s.settle(100)
        zero = s.clock() + 9600 + self.o.seed % 64  # anywhere in a block
        s.send("/sched_at", Int64(zero), message("/synth_new", "rec", 1600, 1, 1002))
        for at, what, i, *v in w["plan"]:
            packet = (message("/synth_new", "voice", i, 1, 1001, "bus", 16.0, "add", v[0]) if what == "new" else
                      message("/node_set", i, "add", v[0]) if what == "set" else message("/node_free", i))
            s.send("/sched_at", Int64(zero + at), packet)
        for at, what in w["roll"]:
            s.send("/sched_at", Int64(zero + at), message(f"/transport_{what}", 0))
        replies = [r[1] for r in s.sync() if r[0] == "/fail"]
        late = s.clock() - zero
        if late > -500:
            raise rig.Dead(f"the walk was too slow to schedule ({late} samples)")
        s.settle((TAKE + 9600) // 64 + 30)
        want = expected(w)
        freed = {i for at, what, i, *_ in w["plan"] if what == "free"}
        said = [r for r in replies if not any(str(i) in str(r) for i in freed)]
        if said:
            self.fail("events", f"refused: {said[:3]}")
        for k, (rule, of) in enumerate([("events", "events"), ("position", "governed"), ("lane", "lane"), ("position", "position")]):
            got = np.frombuffer(s.one("/buffer_getRange", k + 1, 0, TAKE)[2], "<f4")
            apart = np.abs(got - want[of]) > 1e-3
            if of == "position" and "still" in self.o.without.split(","):
                apart &= want["governed"] > 0
            wrong = np.flatnonzero(apart)
            if len(wrong):
                n = wrong[0]
                self.fail(rule, f"{of}: {len(wrong)} samples differ, the first at {n} (block offset "
                                f"{(zero + n) % 64}): {got[max(0, n - 1):n + 3].tolist()}, expected "
                                f"{want[of][max(0, n - 1):n + 3].tolist()}; start {w['start']} loop {w['loop']} "
                                f"end {w['end']} rolls {w['roll']}")
        ids = {n["id"] for n in s.tree()["children"][1]["children"]}
        kept = {i for i in ids if i >= 2000 and i < 3000}
        order = sorted(w["plan"], key=lambda e: e[0])
        alive = set()
        for _, what, i, *_ in order:
            alive.add(i) if what == "new" else alive.discard(i) if what == "free" else None
        if kept != alive:
            self.fail("freed", f"the tree has {sorted(kept)}, the events leave {sorted(alive)}")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("name")
    p.add_argument("seed", type=int)
    p.add_argument("events", type=int, nargs="?", default=25)
    p.add_argument("--server", default="server")
    p.add_argument("--flags", default="")
    p.add_argument("--replay")
    p.add_argument("--without", default="")
    walk = Walk(p.parse_args())
    walk.run()
    sys.exit(bool(walk.found))
