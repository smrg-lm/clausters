#!/usr/bin/env python3
"""Random commands on the buffers, held against a copy of the samples.

    buffer_walk.py NAME SEED [STEPS] [--server BINARY] [--replay FILE] [--without past]

  refused  a command answered /fail left every buffer as it was
  model    every buffer holds what the protocol's reference says it does
  engine   a synth reading a buffer hears the sample the server answers with
  silent   a command that could not be done said so
  alive    the server answered to the end and nothing in it panicked

--without past leaves out reads of a file that land past a buffer's end.
"""
import argparse
import json
import random
import sys

import numpy as np
import rig

NUMS = range(1, 6)
READER = {"name": "reader", "controls": [{"name": "buf", "default": 0.0}, {"name": "at", "default": 0.0}],
          "ugens": [{"kind": "Index", "inputs": [{"control": 0}, {"control": 1}]},
                    {"kind": "OutCtl", "inputs": [{"const": 200.0}, {"ugen": 0}]}]}


def blob(values) -> bytes:
    return np.asarray(values, "<f4").tobytes()


#: What a known fault needs, left out by --without.
WITHOUT: set = set()


def choose(rng, held: dict) -> list:
    """A step: bytes are written as {"f32": [...]} so that a walk is JSON."""
    live = sorted(held)
    b = rng.choice(live) if live and rng.random() < 0.9 else rng.choice([*NUMS, 4095])
    frames, channels = held[b].shape if b in held else (8, 1)
    size = frames * channels

    def spot(limit, count=1):
        # mostly inside, now and then over an edge
        if rng.random() < 0.06:
            return rng.choice([-1, limit, limit - count + 1, limit + 100])
        return rng.randrange(0, max(1, limit - count + 1))

    def value():
        return round(rng.uniform(-1, 1), 3)

    def run(limit):
        n = rng.randrange(1, max(2, min(9, limit + 1))) if limit else 1
        return spot(limit, n), {"f32": [value() for _ in range(n)]}
    times = rng.choice([1, 1, 2, 3])
    kind = rng.choice(["alloc", "alloc", "set", "setRange", "setChannel", "setRangeChannel", "fill",
                       "zero", "free", "copy", "sine", "disk", "disk", "diskChannel"])
    if kind == "alloc":
        return ["/buffer_alloc", rng.choice(NUMS), rng.choice([1, 7, 64, 500]), rng.choice([1, 2, 3])]
    if kind == "set":
        return ["/buffer_set", b, *(x for _ in range(times) for x in (spot(size), value()))]
    if kind == "setRange":
        return ["/buffer_setRange", b, *(x for _ in range(times) for x in run(size))]
    if kind == "setChannel":
        return ["/buffer_setChannel", b, spot(channels),
                *(x for _ in range(times) for x in (spot(frames), value()))]
    if kind == "setRangeChannel":
        return ["/buffer_setRangeChannel", b, spot(channels), *(x for _ in range(times) for x in run(frames))]
    if kind == "fill":
        def one():
            n = rng.randrange(0, min(20, size) + 1)
            return spot(size, n), n, value()
        return ["/buffer_fill", b, *(x for _ in range(times) for x in one())]
    if kind in ("zero", "free"):
        return [f"/buffer_{kind}", b]
    if kind == "copy":
        source = rng.choice(live or [1])
        return ["/buffer_gen", b, "copy", spot(size), source,
                spot(held[source].size if source in held else 1), rng.choice([-1, 1, 5, 30])]
    if kind == "sine":
        return ["/buffer_gen", b, "sine1", rng.choice([0, 1, 4, 5]), *(value() for _ in range(times))]
    if kind == "disk":  # out to a file and back, into the same shape or another
        return ["file", b, rng.choice(["float", "double"]), rng.choice([-1, 3]), spot(frames),
                rng.choice(NUMS), rng.choice(["alloc", "read"]), rng.choice([0, 0, 1, 2]), rng.choice([-1, 4]),
                rng.choice([0] if "past" in WITHOUT else [0, 0, 2, 600])]
    return ["channels", b, rng.choice(NUMS), [spot(channels) for _ in range(times)]]


class Bad(Exception):
    """The reference says this command is answered /fail."""


def need(ok) -> None:
    if not ok:
        raise Bad


def apply(held: dict, step: list) -> None:
    addr, b, *a = step
    if addr == "/buffer_alloc":
        held[b] = np.zeros((a[0], a[1]), "f4")
        return
    if addr == "/buffer_free" and b not in held:
        return  # an empty slot is as free as it gets
    need(b in held)
    x = held[b].copy()
    flat = x.reshape(-1)
    if addr == "/buffer_set":
        for i, v in zip(a[::2], a[1::2]):
            need(0 <= i < flat.size)
            flat[i] = v
    elif addr == "/buffer_setRange":
        for i, run in zip(a[::2], a[1::2]):
            need(0 <= i and i + len(run["f32"]) <= flat.size)
            flat[i:i + len(run["f32"])] = run["f32"]
    elif addr in ("/buffer_setChannel", "/buffer_setRangeChannel"):
        k, *a = a
        need(0 <= k < x.shape[1])
        for i, v in zip(a[::2], a[1::2]):
            v = v["f32"] if isinstance(v, dict) else [v]
            need(0 <= i and i + len(v) <= x.shape[0])
            x[i:i + len(v), k] = v
    elif addr == "/buffer_fill":
        for i, n, v in zip(a[::3], a[1::3], a[2::3]):
            need(0 <= i and i + n <= flat.size)
            flat[i:i + n] = v
    elif addr == "/buffer_zero":
        x[:] = 0
    elif addr == "/buffer_free":
        del held[b]
        return
    elif addr == "/buffer_gen" and a[0] == "copy":
        to, source, start, n = a[1:]
        need(source in held and to >= 0 and start >= 0)
        s = held[source].reshape(-1)
        room = max(0, min(flat.size - to, s.size - start))
        n = room if n < 0 else min(n, room)
        flat[to:to + n] = s[start:start + n]
    elif addr == "/buffer_gen":
        raise NotImplementedError  # taken from the server: the shared math has tests of its own
    held[b] = x


class Walk:
    def __init__(self, o):
        self.o, self.folder, self.steps, self.failure = o, rig.API / o.name, [], None

    def fail(self, rule, detail) -> None:
        if self.failure is None:
            self.failure = {"rule": rule, "at": len(self.steps), "detail": detail}
            print(f"seed {self.o.seed} FAIL {rule} at step {len(self.steps)} "
                  f"{str(self.steps[-1])[:260]}: {detail[:500]}", flush=True)

    def read(self, s) -> dict:
        out = {}
        for r in s.ask("/buffer_query"):
            if r[0] == "/buffer_query.reply":
                for k in range(0, len(r[1]), 4):
                    b, frames, channels, _ = r[1][k:k + 4]
                    if frames >= 0:
                        got = s.one("/buffer_getRange", b, 0, frames * channels)
                        out[b] = np.frombuffer(got[2], "<f4").reshape(frames, channels)
        return out

    def send(self, s, step) -> tuple:
        """What it answered: the reasons of its /fail, and how many /done."""
        args = [blob(a["f32"]) if isinstance(a, dict) else a for a in step]
        replies = s.ask(*args)
        return [r[1] for r in replies if r[0] == "/fail"], sum(r[0] == "/done" for r in replies)

    def path(self) -> str:
        """A file of this step's own, gone if an earlier run left it."""
        path = self.folder / f"take-{len(self.steps)}.wav"
        path.unlink(missing_ok=True)
        return str(path)

    def file(self, s, held, step) -> list:
        """A step through the disk, as its commands with what each should leave."""
        if step[0] == "channels":
            _, b, to, picks = step
            path = self.path()
            out = [(["/buffer_write", b, path, "wav", "float"], None)]
            made = None
            if b in held and all(0 <= k < held[b].shape[1] for k in picks):
                made = {**held, to: held[b][:, picks]}
            return out + [(["/buffer_allocReadChannel", to, path, 0, -1, *picks], made)]
        _, b, fmt, count, start, to, how, file_start, n, into = step
        path = self.path()
        out = [(["/buffer_write", b, path, "wav", fmt, count, start], None)]
        if b not in held or not 0 <= start < held[b].shape[0]:
            return out
        wrote = held[b][start:][:None if count < 0 else count]
        part = wrote[file_start:][:None if n < 0 else n]
        if how == "alloc":
            made = {**held, to: part} if file_start < len(wrote) else "either"
            return out + [(["/buffer_allocRead", to, path, file_start, n if n > 0 else 0], made)]
        made = None
        if to in held and held[to].shape[1] == wrote.shape[1]:
            made = "either"
            if into < held[to].shape[0] and file_start < len(wrote):
                x = held[to].copy()
                part = part[:len(x) - into]
                x[into:into + len(part)] = part
                made = {**held, to: x}
        return out + [(["/buffer_read", to, path, file_start, n, into], made)]

    def step(self, s, held: dict, step: list) -> dict:
        if step[0] in ("file", "channels"):
            commands = self.file(s, held, step)
        else:
            want = dict(held)
            try:
                apply(want, step)
            except Bad:
                want = None
            except NotImplementedError:
                want = "either"
            commands = [(step, want)]
        for command, want in commands:
            failed, done = self.send(s, command)
            now = self.read(s)
            if failed and (why := differ(held, now)):
                self.fail("refused", f"{command[:2]} {failed}: {why}")
            elif not failed and not done:
                self.fail("silent", f"{command[:2]} was not answered")
            elif command[0] == "/buffer_write":
                if bool(failed) != (command[1] not in held):
                    # an odd start is left to the server to judge
                    if 0 <= command[-1] < len(held.get(command[1], ())) or not failed:
                        self.fail("model", f"{command[:7]} answered {failed or 'done'}")
            elif want is None and not failed:
                self.fail("silent", f"{str(command)[:200]} cannot be done and was answered done")
            elif isinstance(want, dict):
                if failed:
                    self.fail("model", f"{str(command)[:200]} was refused: {failed}")
                elif why := differ(want, now):
                    self.fail("model", f"{str(command)[:200]}: {why}")
            held = now
            if self.failure:
                break
        return held

    def hear(self, s, held, rng) -> None:
        full = [b for b in sorted(held) if held[b].size]
        if not full:
            return
        b = rng.choice(full)
        at = rng.randrange(held[b].size)
        s.ask("/node_set", 1000, "buf", float(b), "at", float(at))
        s.settle()
        got = s.one("/bus_get", 200)[1]
        if abs(got - float(held[b].reshape(-1)[at])) > 1e-6:
            self.fail("engine", f"buffer {b} at {at}: heard {got}, read {held[b].reshape(-1)[at]}")

    def run(self) -> None:
        o = self.o
        rng = random.Random(o.seed)
        replay = json.loads(open(o.replay).read()) if o.replay else None
        try:
            with rig.Server(self.folder, o.server) as s:
                s.ask("/def_send", "synth", json.dumps(READER))
                s.ask("/synth_new", "reader", 1000, 0, 0)
                held = self.read(s)
                for n in range(len(replay) if replay is not None else o.steps):
                    step = replay[n] if replay is not None else choose(rng, held)
                    self.steps.append(step)
                    held = self.step(s, held, step)
                    if n % 4 == 3 and not self.failure:
                        self.hear(s, held, rng)
                    if self.failure:
                        break
                if why := s.panicked():
                    self.fail("alive", why)
        except rig.Dead as e:
            self.fail("alive", str(e))
        (self.folder / "steps.json").write_text(json.dumps(self.steps))
        (self.folder / "failures.json").write_text(json.dumps([self.failure] if self.failure else []))
        if not self.failure:
            print(f"seed {o.seed} ok: {len(self.steps)} steps", flush=True)


def differ(a: dict, b: dict) -> str:
    for k in sorted(set(a) | set(b)):
        if k not in a or k not in b:
            return f"buffer {k} is only {'before' if k in a else 'after'}"
        if a[k].shape != b[k].shape:
            return f"buffer {k} of shape {b[k].shape}, expected {a[k].shape}"
        d = np.flatnonzero(np.abs(a[k] - b[k]).reshape(-1) > 1e-6)
        if len(d):
            return (f"buffer {k}: {len(d)} samples differ, first at {d[0]}: "
                    f"{b[k].reshape(-1)[d[0]]}, expected {a[k].reshape(-1)[d[0]]}")
    return ""


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("name")
    p.add_argument("seed", type=int)
    p.add_argument("steps", type=int, nargs="?", default=60)
    p.add_argument("--server", default="server")
    p.add_argument("--replay")
    p.add_argument("--without", type=lambda s: set(s.split(",")), default=set())
    options = p.parse_args()
    WITHOUT |= options.without
    walk = Walk(options)
    walk.run()
    sys.exit(walk.failure is not None)
