#!/usr/bin/env python3
"""The two clients given the same program: they must say the same thing.

    client_walk.py NAME SEED [PROGRAMS] [--only pattern|def] [--without WORD,...]

Random programs, written as data and built by each client with its own names:
patterns nested in patterns, read for a few values from a seeded generator, and
graphs of UGens (lists for channels, controls, operators, defaults left out),
read as the def they send. client_walk.mjs is the web client's half.

  value   both give the same values, within an f32's last bits
  error   what one refuses the other refuses
  time    neither takes longer than it should: a program that never ends in one
          of them stops the walk with its name

--without leaves out the functions named. Prints one line a function: its
first disagreement, the shortest program that has it.
"""
import argparse
import inspect
import itertools
import json
import math
import operator
import queue
import random
import signal
import subprocess
import sys
import threading

from rig import API, HERE

sys.path.insert(0, str(HERE.parents[2] / "clients/python"))

SPECIAL = {"inf": float("inf"), "-inf": float("-inf"), "nan": float("nan")}
NUMBERS = [0, 1, 2, -1, 3, 0.5, -0.25, 7, 12, 0.1, 100]
#: What Python writes with an operator and the web client with a method.
SIGNS = {n: getattr(operator, o) for n, o in {"add": "add", "sub": "sub", "mul": "mul", "div": "truediv", "mod": "mod", "pow": "pow", "neg": "neg",
         "abs": "abs", "eq": "eq", "ne": "ne", "lt": "lt", "le": "le", "gt": "gt", "ge": "ge", "idiv": "floordiv", "bitand": "and_", "bitor": "or_", "bitxor": "xor"}.items()}
#: name -> what each argument is: v a value or a pattern, l a list of them, n a
#: small count, i an index pattern, w weights, f a fraction, inf a length.
PATTERNS = {
    "pseq": "lNo", "pser": "lNo", "pconst": "vN", "pseries": "vvN", "pgeom": "vvN", "pn": "pN", "prand": "lN", "pxrand": "lN",
    "pwrand": "3wN", "pshuffle": "lN", "pwhite": "vvN", "pexprand": "ggN", "plprand": "vvN", "phprand": "vvN", "pmeanrand": "vvN",
    "pbeta": "vvggN", "pcauchy": "vgN", "pgauss": "vgN", "ppoisson": "gN", "pbrown": "vvgN", "pgbrown": "ggfN", "pclump": "pN",
    "pdiff": "p", "pdrop": "pn", "plen": "pn", "pstutter": "pN", "pwrap": "pvv", "pflatten": "pn", "place": "LNo", "placep": "lNo",
    "ptuple": "lN", "pslide": "lNnnnB", "pswitch": "li", "pswitch1": "li", "pif": "Bpp", "platch": "pB", "pgate": "pN", "pdelta": "gp",
    "pvalue": "v", "pwalk": "li", "pseg": "lgcN", "pstep": "lgN", "pdur": "gp", "pprorate": "pf",
}
UNARY = ["neg", "abs", "floor", "ceil", "frac", "sign", "squared", "cubed", "sqrt", "exp", "reciprocal", "midicps", "cpsmidi", "midiratio",
         "ratiomidi", "dbamp", "ampdb", "octcps", "cpsoct", "log", "log2", "log10", "sin", "cos", "tan", "tanh", "distort", "softclip"]
BINARY = ["add", "sub", "mul", "div", "mod", "pow", "min", "max", "round", "trunc", "atan2", "hypot", "gcd", "lcm", "absdif", "thresh", "clip2",
          "fold2", "wrap2", "excess", "difsqr", "sumsqr", "sqrsum", "sqrdif", "idiv", "bitand", "bitor", "bitxor", "eq", "lt", "gt", "le", "ge", "ne"]


class Maker:
    def __init__(self, rng, without, ugens, seq):
        self.rng, self.without, self.ugens = rng, without, ugens
        self.needs = {n: sum(q.default is q.empty and q.name != "inval" for q in inspect.signature(getattr(seq, n)).parameters.values())
                      for n in PATTERNS}

    def number(self):
        return self.rng.choice(NUMBERS)

    def value(self, depth):
        return self.pattern(depth + 1) if depth < 3 and self.rng.random() < 0.35 else self.number()

    def argument(self, what, depth):
        r = self.rng
        if what in "lL":
            return [self.value(depth) if what == "l" or r.random() < 0.6 else [self.number() for _ in range(r.randrange(1, 3))] for _ in range(r.randrange(1, 5))]
        return {"v": lambda: self.value(depth), "p": lambda: self.pattern(depth + 1), "3": lambda: [self.value(depth) for _ in range(3)],
                "w": lambda: [r.choice([0, 1, 2, 0.5]) for _ in range(3)], "n": lambda: r.choice([0, 1, 2, 3]), "g": lambda: r.choice([0.5, 1, 2, 3, 0.25]),
                "N": lambda: {"n": "inf"} if r.random() < 0.03 else r.choice([1, 2, 3, 5, 0]), "o": lambda: r.choice([0, 1, 2, -1, 7]), "f": lambda: r.choice([0.1, 0.5, 0.25]),
                "i": lambda: {"p": "pseq", "a": [[r.randrange(-2, 6) for _ in range(4)], r.choice([1, 3])]}, "c": lambda: r.choice(["lin", "sin", "exp", -4, 0, 2.5]),
                "B": lambda: r.choice([True, False, {"p": "pseq", "a": [[True, False, True], {"n": "inf"}]}])}[what]()

    def pattern(self, depth=0):
        r = self.rng
        if r.random() < 0.25:
            one = r.random() < 0.5
            name = r.choice(UNARY if one else BINARY)
            return {"b": name, "a": [self.pattern(depth + 1)] if one else [self.pattern(depth + 1), self.value(depth)]}
        name = r.choice([n for n in PATTERNS if n not in self.without])
        given = [self.argument(w, depth) for w in PATTERNS[name]]
        # what has a default is left out at times
        least = max(1, self.needs[name])
        return {"p": name, "a": given[: r.randrange(least, len(given) + 1)] if len(given) > least else given}

    def graph(self) -> dict:
        r, body = self.rng, []

        def wire():
            what = r.random()
            if what < 0.45 and body:
                return {"ref": r.randrange(len(body))}
            if what < 0.55:
                return [r.choice([1.5, 200.0, 0.5]) if not body or r.random() < 0.5 else {"ref": r.randrange(len(body))} for _ in range(r.randrange(1, 4))]
            return r.choice([0.0, 0.5, 440.0, 1, -1.0, 2.0])
        for _ in range(r.randrange(2, 8)):
            what = r.random()
            if what < 0.12:
                body.append({"u": "control", "a": [f"c{len(body)}", r.choice([0.0, 440.0, 1])]})
            elif what < 0.4 and body:
                one = r.random() < 0.4
                body.append({"m": r.choice(UNARY if one else BINARY), "a": [{"ref": r.randrange(len(body))}] + ([] if one else [wire()])})
            else:
                name, least, most = r.choice(self.ugens)
                body.append({"u": name, "a": [wire() for _ in range(r.randrange(least, most + 1))]})
        body.append({"u": "out", "a": [r.choice([0.0, 0]), {"ref": len(body) - 1}]})
        return {"kind": "def", "body": body, "outs": [len(body) - 1]}


def reach():
    """The Python client's half: what each program gives."""
    from clausters import defs
    from clausters.base import builtins as b
    from clausters.base.main import main
    from clausters.defs import SynthDef
    from clausters import seq
    from clausters.defs import ugens

    def build(node, shared):
        if isinstance(node, list):
            return [build(x, shared) for x in node]
        if not isinstance(node, dict):
            # the web client has one number type: 2.0 is 2 there
            return int(node) if isinstance(node, float) and node.is_integer() else node
        if "n" in node:
            return SPECIAL[node["n"]]
        if "ref" in node:
            return shared[node["ref"]]
        args = [build(x, shared) for x in node["a"]]
        if "b" in node:
            return getattr(b, node["b"])(*args)
        if "p" in node:
            return getattr(seq, node["p"])(*args)
        if "u" in node:
            return (getattr(ugens, node["u"], None) or getattr(defs, node["u"]))(*args)
        # a comparison is the builtin's on both sides: Python's == says whether
        # two nodes are one, and of two numbers gives a bool
        if node["m"] in ("eq", "ne", "lt", "le", "gt", "ge"):
            return getattr(b, node["m"])(*args)
        return SIGNS[node["m"]](*args) if node["m"] in SIGNS else getattr(args[0], node["m"])(*args[1:])

    def plain(v):
        if isinstance(v, bool):
            return int(v)
        if isinstance(v, (int, float)):
            return v if math.isfinite(v) else str(float(v))
        if isinstance(v, (list, tuple)):
            return [plain(x) for x in v]
        if isinstance(v, seq.Event):
            return "an event"
        if isinstance(v, dict):
            return {str(k): plain(x) for k, x in v.items()}
        return "a pattern" if isinstance(v, seq.Pattern) else v

    def one(program):
        try:
            if program["kind"] == "pattern":
                main.seed(program["seed"])
                return {"ok": [plain(x) for x in itertools.islice(iter(build(program["body"], [])), program["take"])]}
            shared = []
            for x in program["body"]:
                shared.append(build(x, shared))
            return {"ok": plain(json.loads(json.dumps(SynthDef("d", *[shared[i] for i in program["outs"]]).spec())))}
        except Exception as e:  # noqa: BLE001 -- what a program refuses is what is compared
            return {"error": f"{type(e).__name__}: {e}"[:200]}
    return one, ugens, seq


HANG = {"error": "never ends"}


def web(path) -> list:
    """The web client's half, begun again after each program that never ends."""
    out: list = []
    many = len(json.loads(path.read_text()))
    while len(out) < many:
        run = subprocess.Popen(["node", "--no-warnings", str(HERE / "client_walk.mjs"), str(path), str(len(out))], stdout=subprocess.PIPE,
                               stderr=open(path.with_name("web.log"), "w"), text=True)
        lines: queue.Queue = queue.Queue()
        threading.Thread(target=lambda run=run, lines=lines: [lines.put(x) for x in itertools.chain(run.stdout, [None])], daemon=True).start()
        wait = 8.0  # the core is loaded before the first
        while True:
            try:
                line = lines.get(timeout=wait)
            except queue.Empty:
                out.append(HANG)
                break
            if line is None:
                if len(out) < many:
                    out.append({"error": "the process ended"})
                break
            wait = 1.5
            out.append(json.loads(line))
        run.kill()
        run.wait()
    return out


def timed(one):
    def late(*_):
        raise TimeoutError("never ends")
    signal.signal(signal.SIGALRM, late)

    def bounded(program):
        signal.setitimer(signal.ITIMER_REAL, 1.5)
        try:
            return one(program)
        finally:
            signal.setitimer(signal.ITIMER_REAL, 0)
    return bounded


def same(a, b) -> bool:
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return a == b or abs(a - b) <= 4e-7 * max(abs(a), abs(b), 100.0)
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(map(same, a, b))
    if isinstance(a, dict) and isinstance(b, dict):
        return a.keys() == b.keys() and all(same(a[k], b[k]) for k in a)
    return a == b


def names(node) -> list:
    if isinstance(node, list):
        return [n for x in node for n in names(x)]
    if isinstance(node, dict):
        own = [node[k] for k in "pbum" if k in node]
        return own + [n for v in node.values() for n in names(v)]
    return []


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("name")
    p.add_argument("seed", type=int)
    p.add_argument("programs", type=int, nargs="?", default=3000)
    p.add_argument("--only", choices=["pattern", "def"])
    p.add_argument("--without", default="")
    o = p.parse_args()
    one, ugens, seq = reach()
    builders = []
    for name in dir(ugens):
        f = getattr(ugens, name)
        if name.startswith("_") or not inspect.isfunction(f) or name in o.without.split(","):
            continue
        ps = [q for q in inspect.signature(f).parameters.values() if q.kind in (q.POSITIONAL_OR_KEYWORD, q.POSITIONAL_ONLY)]
        # the web client takes what follows the inputs as options, so only inputs are given
        ps = [q for q in ps if q.default is q.empty or isinstance(q.default, (int, float)) and not isinstance(q.default, bool)]
        builders.append((name, sum(q.default is q.empty for q in ps), len(ps)))
    rng = random.Random(o.seed)
    make = Maker(rng, o.without.split(","), builders, seq)
    programs = []
    for k in range(o.programs):
        kind = o.only or ("pattern" if k % 2 else "def")
        programs.append({"kind": "pattern", "seed": k + 1, "take": 12, "body": make.pattern()} if kind == "pattern" else make.graph())
    folder = API / o.name
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "programs.json").write_text(json.dumps(programs))
    theirs = web(folder / "programs.json")
    one = timed(one)
    found, agreed, refused = {}, 0, 0
    for program, their in zip(programs, theirs):
        ours = one(program)
        if "error" in ours and "error" in their and ("never ends" in ours["error"]) == (their == HANG):
            refused += 1
            continue
        if "ok" in ours and "ok" in their and same(ours["ok"], their["ok"]):
            agreed += 1
            continue
        # a pattern or a list where a number goes: Python refuses it, JavaScript's arithmetic says NaN
        if "must be a string or a real number" in ours.get("error", "") or "a pattern" in str(ours.get("ok")):
            refused += 1
            continue
        rule = "value" if "ok" in ours and "ok" in their else "error"
        for n in {(names(program["body"]) or ["?"])[0] if program["kind"] == "pattern" else names(program["body"])[-2]}:
            size = len(json.dumps(program))
            if (rule, n) not in found or size < found[rule, n][0]:
                found[rule, n] = (size, program, ours, their)
    (folder / "found.json").write_text(json.dumps([[list(k), *v] for k, v in found.items()], indent=1))
    print(f"seed {o.seed}: {agreed} agree, {refused} refused, {len(programs) - agreed - refused} differ")
    for (rule, n), (_, program, ours, their) in sorted(found.items(), key=lambda x: x[1][0])[:40]:
        print(f"  FAIL {rule} {n}: {json.dumps(program['body'])[:260]}\n       python {json.dumps(ours)[:170]}\n       web    {json.dumps(their)[:170]}")
    return bool(found)


if __name__ == "__main__":
    sys.exit(main())
