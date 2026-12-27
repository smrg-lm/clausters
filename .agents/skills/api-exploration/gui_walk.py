#!/usr/bin/env python3
"""The GUI host by its protocol: what a window became, against what it is.

    gui_walk.py NAME props [KIND ...] [--host BINARY]
    gui_walk.py NAME tree --seed N [--steps N]
    gui_walk.py NAME tree --replay FILE
    gui_walk.py NAME storm --seed N

Two views made by different routes must be one picture and one answer:

  props   a widget given a property by /gui_set, beside one built with it: every
          property of every builder, with a few values each, from the default
          and from another value
  tree    a window after a random run of /gui_set, /gui_free and /gui_def on
          parts of it, against its document sent whole
  storm   hostile values, broken documents, and a pointer and a keyboard at
          random: the host does not end, a window is not blank, a picture is
          not slow. NAME-ended and NAME-blank are what shrink.py takes

The rules: `picture` (the pixels), `answer` (/gui_query), `alive`. A property
the reference says is read only when a widget is built is named in BUILT.
The host is headless and in a home of its own; nothing is shown and nothing
sounds.
"""
import argparse
import copy
import importlib.util
import inspect
import json
import random
import sys
import time

import numpy as np
from PIL import Image
from rig import API, HERE

spec = importlib.util.spec_from_file_location("hand", HERE.parent / "app-exploration/hand.py")
hand = importlib.util.module_from_spec(spec)
spec.loader.exec_module(hand)

KINDS = ["bpf", "button", "choice", "code", "knob", "label", "meter", "number", "overview", "panel", "patch",
         "path_bar", "phasescope", "piano", "plane", "plot", "post", "progress", "scope", "score", "scroll",
         "separator", "slider", "spectrogram", "spectrum", "stack", "table", "text", "timeruler", "toggle",
         "valueruler", "waveform"]
#: What a builder needs to be a widget with something in it.
MADE = {
    "bpf": {"points": [[0.0, 0.2], [0.5, 0.9], [1.0, 0.1]], "duration": 1.0},
    "button": {"label": "go"}, "toggle": {"label": "on"}, "knob": {"label": "freq", "min": 0.0, "max": 10.0, "value": 3.0},
    "slider": {"label": "amp", "min": 0.0, "max": 10.0, "value": 3.0}, "number": {"label": "n", "min": 0.0, "max": 10.0, "value": 3.0},
    "label": {"text": "some words"}, "choice": {"options": ["one", "two", "three"], "index": 1}, "code": {"text": "a = 1\nif a:\n    b"},
    "table": {"columns": ["a", "b"], "rows": [["1", "x"], ["2", "y"], ["3", "z"]]}, "text": {"value": "words"},
    "plot": {"data": [0.0, 0.5, -0.5, 1.0, -1.0, 0.2] * 20}, "waveform": {"data": [0.0, 0.5, -0.5, 1.0, -1.0, 0.2] * 200},
    "spectrogram": {"data": [0.0, 0.5, -0.5, 1.0, -1.0, 0.2] * 800}, "progress": {"value": 0.4}, "path_bar": {"path": "/usr/share"},
    "piano": {}, "post": {}, "overview": {"overviews": 1}, "valueruler": {"rules": 1},
    "patch": {"boxes": [{"id": 1, "x": 10, "y": 10, "label": "a"}]}, "timeruler": {},
}
HOLDS = {"panel", "plane", "scroll", "stack"}
#: Read when the widget is built and never after, as the reference says.
BUILT = {"id", "name", "control", "children", "props", "data", "blob", "path", "cache", "buffer"}
WORDS = {
    "flow": ["row", "col", "grid", "free", "stack"], "layout": ["row", "col", "grid", "free"], "align": ["start", "center", "end"],
    "variant": ["muted", "secondary", "outline", "ghost", "destructive"], "color": ["#ff3300", "success", "destructive"],
    "dot": ["success", "warning"], "peak": ["sample", "true"], "axis": ["both", "x", "y"], "dir": ["down", "up", "left", "right"],
    "freq_scale": ["log", "linear", "mel", "bark"], "language": ["python", "javascript"], "size": ["default", "sm", "xs", "lg"],
    "ruler": ["time", "samples", "beats", "off", "left", "right"], "ruler_y": ["norm", "db", "bits", "percent", "hz", "off"],
    "view": ["radio", "list", "switch", "bars", "peak", "rms", "signal", "spectrogram"], "warp": ["lin", "exp", "db"],
    "measure": ["signal", "loudness", "off"], "mode": ["gate", "press"], "anchor": ["top_left", "right", "center"],
    "scale": ["db", "linear"], "origin": ["left", "center"], "suffix": ["x", "Hz", ""], "chord": ["ctrl+k", "space"],
    "icon": ["play", "eraser"], "lit": ["success", "warning"], "indent": ["tab"], "voice": ["v"], "hidden": ["signal"],
}
SHAPED = {
    "points": [[[0.0, 0.0], [1.0, 1.0]], []], "options": [["a", "b"], ["one", "two", "three", "four"], []], "rows": [[["9", "q"]], []],
    "columns": [["c"], ["a", "b", "c"]], "selected": [[0], [1, 2], []], "zones": [[[0.0, "#00ff00"], [0.8, "#ff0000"]]],
    "select": [[0, 2]], "values": [[1.0, 2.0, 3.0]], "markers": [[[10, "m"]]], "theme": [{"text": "#00ff00", "surface": "#202060"}, {}],
    "boxes": [[{"id": 2, "x": 30, "y": 5, "label": "b"}]],
}


def values(name: str, of: str) -> list:
    if name in SHAPED:
        return SHAPED[name]
    out = []
    if "bool" in of:
        out += [True, False]
    if "int" in of:
        out += [1, 3, 0]
    if "float" in of:
        out += [0.5, 2.0, 0.0]
    if "TextSize" in of:
        out += [0.8, 1.5, 1.0]
    if "Length" in of:
        out += [0, 24, "button_h"]
    if "str" in of or name in WORDS:
        out += WORDS.get(name, ["other", "", "a much longer run of words than fits"])
    return out


def generic() -> dict:
    return {"w": [40, 200], "h": [12, 90], "min_w": [120], "max_w": [50], "max_h": [20], "anchor": WORDS["anchor"],
            "color": WORDS["color"], "opacity": [0.3, 1.0], "shown": [False, True], "radius": [0, 9]}


def plain(node: dict) -> dict:
    """The document of a builder's view, without what is the client's."""
    return json.loads(json.dumps(node, default=lambda x: x.tolist() if hasattr(x, "tolist") else str(x)))


class Session:
    def __init__(self, o):
        self.o, self.found, self.n = o, [], 0
        self.folder = API / o.name
        self.folder.mkdir(parents=True, exist_ok=True)
        hand.isolate(self.folder, o.host)
        from clausters.gui import guidef
        self.g = guidef
        self.boot()

    def boot(self):
        from clausters.gui.host import GuiHost
        self.host = GuiHost(port=hand.free_port()).boot(extra_args=("--headless", "--no-project", "--no-motion"))

    def make(self, kind: str, **more) -> dict:
        build, given = getattr(self.g, kind), {**MADE.get(kind, {}), **more}
        given = {k: v for k, v in given.items() if v is not None}
        kids = [self.g.label("in"), self.g.button(label="b")] if kind in HOLDS else []
        return plain(build(*kids, **given))

    def shot(self, window: int):
        path = self.folder / "shot.png"
        self.host.capture(window, str(path), timeout=3.0 if self.o.replay else 8.0)
        with Image.open(path) as im:
            return np.asarray(im.convert("RGB")).copy()

    def define(self, tree: dict):
        self.host._send("/gui_def", tree["id"], json.dumps(tree))

    def ask(self, i: int) -> dict:
        got = self.host.query(i, timeout=4.0)
        return {k: v for k, v in dict(got.props if got else {}).items()}

    def fail(self, rule, what):
        self.found.append({"rule": rule, "detail": what})
        print(f"  FAIL {rule}: {what[:420]}", flush=True)


def props(s: Session, kinds) -> None:
    done, end = 0, time.time() + s.o.seconds
    for kind in kinds:
        params = {k: values(k, str(p.annotation)) for k, p in inspect.signature(getattr(s.g, kind)).parameters.items() if k not in BUILT}
        for name, some in {**params, **generic()}.items():
            bad = {}
            for k, v in enumerate(some):
                for start in {None, json.dumps(some[k - 1])} if len(some) > 1 else {None}:
                    if time.time() > end:
                        print(f"stopped at {kind}.{name}: out of time")
                        return
                    try:
                        was = s.make(kind, **({name: json.loads(start)} if start else {}))
                        now = s.make(kind, **{name: v})
                    except (TypeError, ValueError):
                        continue  # the builder refuses it
                    if name not in now:
                        continue
                    for i, node in ((10, was), (20, now)):
                        node["id"] = i
                        for j, kid in enumerate(node.get("children", [])):
                            kid["id"] = i + 1 + j
                    cell = {"type": "layout", "flow": "free", "margin": 0, "w": 260}
                    s.host._send("/gui_free", 1)  # what a widget keeps over a redefinition is not asked here
                    s.define({"id": 1, "type": "window", "w": 520, "h": 150, "status": False, "flow": "row", "margin": 0, "gap": 0, "children": [
                        {**cell, "id": 2, "flow": "col", "children": [was]}, {**cell, "id": 3, "flow": "col", "children": [now]}]})
                    s.host.set(10, **{name: now[name]})
                    done += 1
                    try:
                        shot = s.shot(1)
                        a, b = s.ask(10), s.ask(20)
                    except Exception as e:  # noqa: BLE001 -- the host is gone or silent
                        s.fail("alive", f"{kind}.{name} = {v!r} from {start}: {e!r}")
                        s.host.stop()
                        s.boot()
                        continue
                    apart = np.abs(shot[:, 2:258].astype(int) - shot[:, 262:518]).max(axis=2) > 2  # not the edge they share
                    said = {q: (a.get(q), b.get(q)) for q in {*a, *b} if a.get(q) != b.get(q) and not (name == q and str(a.get(q))[:1] in "[{")}
                    if apart.sum() > 12:
                        bad.setdefault("picture", []).append(f"{v!r} from {start or 'unset'} ({int(apart.sum())} px)")
                        Image.fromarray(shot).save(s.folder / f"{kind}.{name}.png")
                    if said:
                        bad.setdefault("answer", []).append(f"{v!r} from {start or 'unset'}: {said}")
            for rule, which in bad.items():
                s.fail(rule, f"{kind}.{name}: {'; '.join(which[:4])}")
    print(f"{done} cases, {len(s.found)} properties fail")


def nodes_of(tree: dict) -> list:
    return [tree, *(x for kid in tree.get("children", []) for x in nodes_of(kid))]


def tree(s: Session) -> int:
    o = s.o
    rng, fresh, steps = random.Random(o.seed), [100], []
    kinds = [k for k in KINDS if k not in ("post", "overview", "valueruler", "score", "code", "path_bar") and k not in o.without.split(",")]

    def number(node):
        for x in nodes_of(node):
            if "id" not in x or x["id"] >= 1000 or x["id"] < 100:
                fresh[0] += 1
                x["id"] = fresh[0] % 800 + 100
        return node

    def some(depth=0) -> dict:
        if depth < 2 and rng.random() < 0.3:
            node = {"type": "layout", "flow": rng.choice(["row", "col", "grid"]), "children": [some(depth + 1) for _ in range(rng.randrange(1, 4))]}
        else:
            node = s.make(rng.choice(kinds))
            node.pop("id", None)
            for kid in node.get("children", []):
                kid.pop("id", None)
        return node

    def settable(node) -> dict:
        kind = {"layout": "panel"}.get(node["type"], node.get("_kind", node["type"]))
        build = getattr(s.g, kind, None)
        out = {**generic(), "weight": [0.5, 2.0]}
        if build and kind in KINDS:
            out |= {k: values(k, str(p.annotation)) for k, p in inspect.signature(build).parameters.items() if k not in BUILT}
        return {k: v for k, v in out.items() if v and k not in o.skip.split(",")}
    doc = number({"id": 1, "type": "window", "w": 480, "h": 360, "status": False, "flow": "col", "children": [some(), some(), some()]})
    doc["id"] = 1
    if o.replay:
        steps_in = json.loads(open(o.replay).read())
        doc = steps_in[0][1]
    else:
        steps_in = None
    steps.append(["def", copy.deepcopy(doc)])
    s.define(doc)

    def one():
        everything = nodes_of(doc)
        parent = {id(kid): x for x in everything for kid in x.get("children", [])}
        node = rng.choice(everything[1:])
        what = rng.random()
        if what < 0.75:
            name, vs = rng.choice(list(settable(node).items()))
            return ["set", node["id"], name, rng.choice(vs)]
        if what < 0.87 and len(everything) > 4:
            return ["free", node["id"]]
        return ["redef", node["id"], number({**some(), "id": node["id"]})] if id(node) in parent else None

    def apply(step):
        what, i, *a = step
        for x in nodes_of(doc):
            if what == "set" and x["id"] == i:
                x[a[0]] = a[1]
                s.host.set(i, **{a[0]: a[1]})
                return True
            for k, kid in enumerate(x.get("children", [])):
                if kid["id"] == i and what in ("free", "redef"):
                    if what == "free":
                        del x["children"][k]
                        s.host._send("/gui_free", i)
                    else:
                        x["children"][k] = copy.deepcopy(a[0])
                        s.define(a[0])
                    return True
        return False
    count = 0
    try:
        for k in range(len(steps_in) - 1 if steps_in else o.steps):
            step = steps_in[k + 1] if steps_in else one()
            if step and apply(step):
                steps.append(copy.deepcopy(step))
                count += 1
                if count % 5 == 0:
                    s.shot(1)
        shot, said = s.shot(1), {x["id"]: s.ask(x["id"]) for x in nodes_of(doc)[1:]}
        s.host._send("/gui_free", 1)
        s.define(doc)
        again, reply = s.shot(1), {x["id"]: s.ask(x["id"]) for x in nodes_of(doc)[1:]}
        if shot.shape != again.shape:
            s.fail("picture", f"the window is {shot.shape} and its document makes one of {again.shape}")
        elif (apart := np.abs(shot.astype(int) - again).max(axis=2) > 2).any():
            ys, xs = np.nonzero(apart)
            s.fail("picture", f"{int(apart.sum())} px from ({xs.min()}, {ys.min()}) to ({xs.max()}, {ys.max()})")
            Image.fromarray(np.vstack([shot, again])).save(s.folder / "apart.png")
        odd = {i: {q: (said[i].get(q), reply[i].get(q)) for q in {*said[i], *reply[i]} if said[i].get(q) != reply[i].get(q)
                   and str(said[i].get(q))[:1] not in "[{"} for i in said}
        odd = {i: v for i, v in odd.items() if v}
        if odd:
            s.fail("answer", str(odd))
    except Exception as e:  # noqa: BLE001 -- the host is gone or silent
        s.fail("alive", repr(e))
    (s.folder / "steps.json").write_text(json.dumps(steps))
    (s.folder / "failures.json").write_text(json.dumps(s.found))
    return count


NASTY = [0, -1, 1, 2**31 - 1, -2**31, 2**62, 1e-30, 1e30, -1e30, float("nan"), float("inf"), "", "nan", "[", "{}", "[[1]]", "null",
         "[1e400]", "x" * 5000, "\u00e9\u4e2d", [], {}, [[0, 0]], [1, 2, 3], [None], {"a": []}, True, 0.5]
KEYS = ["a", "z", "enter", "escape", "tab", "space", "backspace", "delete", "left", "right", "up", "down", "home", "end", "pageup", "pagedown", "f1"]


def storm(s: Session) -> int:
    """Windows of every widget, and whatever a careless program or hand sends."""
    o, count, end = s.o, 0, time.time() + s.o.seconds
    rng = random.Random(o.seed)
    kinds = [k for k in KINDS if k not in o.without.split(",")]
    from clausters.base._osclib import Float64, Int64
    log, first = [], True

    def window():
        some = rng.sample(kinds, 6)
        tree = {"id": 1, "type": "window", "w": 600, "h": 500, "flow": "grid", "children": [s.make(k) for k in some]}
        for i, node in enumerate(nodes_of(tree)[1:]):
            node["id"] = 10 + i
        return tree, some

    def carried(v):
        return Int64(v) if isinstance(v, int) and abs(v) > 2**31 else Float64(v) if isinstance(v, float) else int(v) if isinstance(v, bool) else v if isinstance(v, (int, str)) else json.dumps(v)
    if o.replay:
        s.host._send("/gui_free", 1)
        for step in json.loads(open(o.replay).read()):
            if step[0] == "def":
                s.define(step[1])
            else:
                s.host._send(*[Float64(a["d"]) if isinstance(a, dict) and "d" in a else Int64(a["h"]) if isinstance(a, dict) else a for a in step])
        try:
            s.shot(1)
        except Exception as e:  # noqa: BLE001 -- gone, silent, or a window that closed
            time.sleep(0.2)
            gone = s.host._process.proc.poll() is not None
            if gone or isinstance(e, TimeoutError):  # and not a window the steps left out
                s.fail("ended" if gone else "blank", repr(e))
        (s.folder / "failures.json").write_text(json.dumps(s.found))
        return 0
    while time.time() < end:
        if first or count % 60 == 0:  # just after a picture, so the log has all of it
            tree_, some = window()
            log, first = [["def", tree_]], False
            s.host._send("/gui_free", 1)
            s.define(tree_)
        all_, what = nodes_of(tree_), rng.random()
        node = rng.choice(all_)
        x, y = rng.randrange(-5, 610), rng.randrange(-5, 510)
        if what < 0.45:
            names = [k for k in node if k not in ("id", "type", "children")] + ["w", "h", "x", "y", "weight", "margin", "gap", "min_w", "max_h", "opacity", "radius", "text_size", "theme", "gestures"]
            for kind in some:
                names += [k for k in inspect.signature(getattr(s.g, kind)).parameters if k not in ("id", "name", "control", "children", "props", "path", "cache")]
            step = ["/gui_set", node["id"], rng.choice(names), carried(rng.choice(NASTY))]
            if step[2] in o.skip.split(","):
                continue
        elif what < 0.7:
            step = ["/gui_pointer", 1, rng.choice(["press", "move", "release", "context", "nonsense"]), Float64(x), Float64(y), rng.choice(["", "ctrl", "shift", "alt", "ctrl+shift"])]
        elif what < 0.82:
            step = ["/gui_keypress", 1, rng.choice(KEYS), rng.choice(["", "ctrl", "shift", "ctrl+shift", "alt"])]
        elif what < 0.86:
            step = ["/gui_text", 1, rng.choice(["abc", "", "1e999", "\u00e9", "-"])]
        elif what < 0.93:
            broken = copy.deepcopy(node)
            if node["id"] != 1:
                for k in rng.sample(list(broken), min(2, len(broken))):
                    if k != "id":
                        broken[k] = rng.choice([v for v in NASTY if not isinstance(v, float) or v == v and abs(v) < 1e300])
            step = ["/gui_def", node["id"], json.dumps(broken)]
        else:
            step = [rng.choice(["/gui_theme", "/gui_metrics", "/gui_keys", "/gui_style", "/gui_bind", "/gui_verb", "/gui_free", "/gui_query", "/gui_clipboard", "/gui_activity", "/gui_headClock", "/gui_ack", "/gui_app_call", "/gui_dock"]),
                    *[carried(rng.choice(NASTY)) for _ in range(rng.randrange(0, 4))]]
            if step[1:2] == [1] and step[0] == "/gui_free":
                continue
        log.append([{"d": a.value} if isinstance(a, Float64) else {"h": a.value} if isinstance(a, Int64) else a for a in step])
        s.host._send(*step)
        count += 1
        if count % 20 == 0:
            began = time.time()
            try:
                s.shot(1)
            except Exception as e:  # noqa: BLE001 -- gone, silent, or a window that closed
                gone = s.host._process is None or s.host._process.proc.poll() is not None
                rule = "ended" if gone else "blank"
                if not any(f["rule"] == rule for f in s.found):  # the first of each: the rest are the same until it is fixed
                    s.fail(rule, f"{e!r} after {len(log)} steps")
                    kept = s.folder.parent / f"{o.name}-{rule}"
                    kept.mkdir(exist_ok=True)
                    (kept / "steps.json").write_text(json.dumps(log))
                    (kept / "failures.json").write_text(json.dumps(s.found[-1:]))
                s.host.stop()
                s.boot()
                first = True
            else:
                if time.time() - began > 3:
                    s.fail("slow", f"a picture took {time.time() - began:.1f} s after {json.dumps(log[-20:])[:900]}")
                    first = True
    return count


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("name")
    p.add_argument("what", choices=["props", "tree", "storm"])
    p.add_argument("kinds", nargs="*")
    p.add_argument("--host", default="host")
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--steps", type=int, default=30)
    p.add_argument("--seconds", type=float, default=50.0)
    p.add_argument("--without", default="", help="kinds left out")
    p.add_argument("--skip", default="", help="properties left out, of a tree or a storm")
    p.add_argument("--replay")
    o = p.parse_args()
    s = Session(o)
    try:
        if o.what == "props":
            props(s, o.kinds or KINDS)
        else:
            count = {"tree": tree, "storm": storm}[o.what](s)
            print(f"seed {o.seed} {'FAIL' if s.found else 'ok'}: {count} steps")
    finally:
        s.host.stop()
    return bool(s.found)


if __name__ == "__main__":
    sys.exit(main())
