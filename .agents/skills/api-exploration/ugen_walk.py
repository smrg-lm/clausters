#!/usr/bin/env python3
"""Every UGen of the catalog with inputs at the ends of what a number can be.

    ugen_walk.py NAME SEED [TRIES] [--server BINARY] [--only KIND,...]

Each try is a synth of one UGen at one of its rates, its inputs drawn from the
catalog's defaults and from hostile numbers, played for some blocks beside
another synth that only holds a constant.

  alive   the server answers and its clock goes on
  beside  the other synth is still heard as it was
  slow    a block never takes longer than the time it lasts (at 2 % of the
          budget a UGen, that is fifty times what is expected)
  finite  what the UGen gives with the catalog's own defaults is a number

A UGen that opens a file or a plugin is left out.
"""
import argparse
import json
import random
import sys
import time

import rig
from tree_walk import ugen, u

HOSTILE = [0.0, -1.0, 1.0, 1e-9, -1e-9, 1e9, -1e9, 3e38, -3e38, 1e-40, 0.5, 2.0, 64.0, 65.0, 48000.0, 1e6, 2147483648.0, -2147483648.0]


def spec(name, entry, rate, inputs):
    made = {**ugen(entry["name"], *inputs), "rate": rate}
    if entry["op"]:
        made["op"] = entry["op"]
    out = ugen("OutCtl", 300.0, u(0)) if entry["name"] not in ("Out",) else ugen("DC", 0.0)
    return {"name": name, "controls": [], "ugens": [made, out]}


def catalog(s) -> list:
    out = []
    for addr, a in s.ask("/ugen_query"):
        if addr != "/ugen_query.reply":
            continue
        name, arity, default, rates, _exec, _bus, path, family, spectral, n = a[:10]
        pairs = a[10:10 + 2 * n]
        if path or not rates or spectral:
            continue
        ops = {"unary": ["neg", "log", "sqrt", "reciprocal", "midicps", "tan", "acos"],
               "binary": ["div", "mod", "pow", "hypot", "round", "trunc", "fold2", "gcd", "lcm"]}.get(family, [""])
        out += [{"name": name, "arity": arity, "rates": rates.split(","), "op": op,
                 "defaults": [float(d) for d in pairs[1::2]]} for op in ops]
    return out


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("name")
    p.add_argument("seed", type=int)
    p.add_argument("tries", type=int, nargs="?", default=2000)
    p.add_argument("--server", default="server")
    p.add_argument("--only", default="")
    o = p.parse_args()
    rng = random.Random(o.seed)
    found, refused, played, s, boots = {}, 0, 0, None, 0
    end = time.time() + 50

    def boot():
        nonlocal boots
        boots += 1
        made = rig.Server(rig.API / o.name / f"{boots:02d}", o.server)
        made.ask("/def_send", "synth", json.dumps({"name": "still", "ugens": [
            ugen("DC", 1.0), ugen("Out", 40.0, u(0)), ugen("In", 40.0), ugen("OutCtl", 301.0, u(2))]}))
        made.ask("/synth_new", "still", 1000, 1, 0)
        for b in (1, 2):
            made.ask("/buffer_alloc", b, 512, 1)
        return made
    s = boot()
    kinds = [k for k in catalog(s) if not o.only or k["name"] in o.only.split(",")]
    tidy = [(k, r, True) for k in kinds for r in k["rates"]]
    rng.shuffle(tidy)
    try:
        for n in range(o.tries):
            if time.time() > end:
                break
            if s is None:
                s = boot()
            if tidy and n % 2:
                entry, rate, plain = tidy.pop()
            else:
                entry = rng.choice(kinds)
                rate, plain = rng.choice(entry["rates"]), False
            inputs = list(entry["defaults"])
            if entry["arity"] < 0:
                inputs += [1.0] * rng.randrange(0, 9)
            if not plain:
                for k in range(len(inputs)):
                    if rng.random() < 0.45:
                        inputs[k] = rng.choice(HOSTILE)
            name = entry["name"] + (f".{entry['op']}" if entry["op"] else "")
            shown = f"{name}.{rate}{tuple(inputs)}"
            key = None
            try:
                if any(r[0] == "/fail" for r in s.ask("/def_send", "synth", json.dumps(spec("t", entry, rate, inputs)))):
                    refused += 1
                    continue
                played += 1
                s.one("/server_status")  # opens a window for the peak
                s.ask("/synth_new", "t", 1001, 0, 0)
                s.settle(12)
                got = s.one("/bus_get", 300, 301)
                load = s.one("/server_status")[5]
                if s.panicked():
                    raise rig.Dead("panicked")
                if got[3] != 1.0:
                    key, what = f"beside {name}", f"the other synth reads {got[3]}"
                elif load > 100.0:
                    key, what = f"slow {name}", f"a block took {load:.0f} % of its time"
                elif plain and not abs(got[1]) < 1e30:
                    key, what = f"finite {name}", f"gives {got[1]}"
                s.ask("/node_free", 1001)
                s.settle(3)
                s.ask("/bus_set", 300, 0.0)
            except rig.Dead as e:
                time.sleep(0.2)
                why = s.panicked() or str(e)
                key, what = "alive " + name, why[:260].replace("\n", " ")
                s.stop()
                s = None
            if key and key not in found:
                found[key] = f"{shown}: {what}"
    finally:
        if s:
            s.stop()
    print(f"seed {o.seed}: {played} played, {refused} defs refused, {boots} boots, {len(kinds)} kinds, {len(tidy)} plain ones left")
    for key, what in sorted(found.items()):
        print(f"  FAIL {key}: {what}")
    return bool(found)


if __name__ == "__main__":
    sys.exit(main())
