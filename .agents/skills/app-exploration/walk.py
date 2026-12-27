#!/usr/bin/env python3
"""Random editing of the multitrack, held against rules that are always true.

    walk.py NAME SEED [STEPS] [--host HOST] [--replay FILE]

The walk is the session NAME of target/explore/. Every eighth step, and at the
end:
  look     letting go of what is held and saving changes nothing
  picture  the window looks as a new one over the file it would save does
and after the walk:
  undo     undoing every entry gives back the multitrack that was opened
  redo     redoing them gives back the multitrack the walk ended with
  file     saved and opened again it is the same multitrack
  alive    the host answered to the end
A failure prints one line and leaves the steps (steps.json, which --replay
takes and shrink.py shortens), failures.json and the pictures in the folder.
"""
import json
import random
import shutil
import sys
import time
from pathlib import Path

import hand

args = sys.argv[1:]
host_name = "host"
if "--host" in args:
    i = args.index("--host")
    host_name = args[i + 1]
    del args[i:i + 2]
replay = None
if "--replay" in args:
    i = args.index("--replay")
    replay = json.loads(Path(args[i + 1]).read_text())
    del args[i:i + 2]
OUT = hand.WORK / args[0]
SEED = int(args[1])
STEPS = int(args[2]) if len(args) > 2 else 40

OUT.mkdir(parents=True, exist_ok=True)
if not (OUT / "files").exists():
    shutil.copytree(hand.WORK / "material", OUT / "files")
hand.isolate(OUT, host_name)
from clausters import open_app  # noqa: E402
from clausters.gui.host import GuiHost  # noqa: E402

rng = random.Random(SEED)
hand.warm(OUT / "files")
host = GuiHost(port=hand.free_port()).boot(extra_args=("--headless", "--no-project"))
FILE = OUT / "files/multitrack/edit_multitrack.clmt"
window = host.open_app("multitrack", {"path": str(FILE)})
ed = open_app(window=window, host=host)

#: Verbs that open something, leave the window or start a render.
AVOID = ("close", "quit", "open", "save", "new", "import", "export", "record", "render",
         "mixdown", "stems", "freeze", "unfreeze", "undo", "redo", "play", "stop", "loop",
         "analy", "help", "about", "preferences", "template", "dialog", "strip_silence",
         "repeat", "snapshot", "keys", "docs", "manual", "file", "recent", "project",
         "process", "panel", "ruler", "overview", "theme", "view_", "zoom", "follow", "rewind", "locate",
         "flatten", "crop_to", "collect",
         "header_", "grid")  # what a header and the grid show is the view's, not the file's
KEYS = [("e", ""), ("j", ""), ("q", ""), ("m", ""), ("Delete", ""), ("c", "ctrl"), ("v", "ctrl"),
        ("x", "ctrl"), ("d", "ctrl"), ("a", "ctrl"), ("Left", "alt"), ("Right", "alt"),
        ("g", "ctrl"), ("g", "ctrl+shift"), ("g", ""), ("z", "ctrl"),
        ("y", "ctrl"), ("r", ""), ("Home", ""), ("End", "")]


def model(e=None) -> str:
    """The multitrack as its file writes it, through a copy of its own."""
    from clausters.gui.editing import MultitrackFile
    path = FILE.with_name("walk-state.json")
    held = (e or ed).read()[0]
    MultitrackFile(multitrack=held).save(str(path))
    data = json.loads(path.read_text())
    path.unlink()
    held = data.get("multitrack", data)
    held.pop("version", None)  # a counter of edits, not the contents
    return json.dumps(held, sort_keys=True)


def shot(name: str) -> bytes:
    path = OUT / f"{name}.png"
    host.capture(window, str(path), 20.0)
    return path


def pixels(path):
    import numpy
    from PIL import Image
    return numpy.asarray(Image.open(path).convert("RGB")).astype(int)


def choose() -> list:
    kind = rng.random()
    W, H = SIZE
    def at():
        return [rng.randrange(4, W - 4), rng.randrange(70, H - 30)]
    if kind < 0.35:
        return ["drag", *at(), *at(), rng.choice(["", "", "", "shift", "ctrl", "alt"])]
    if kind < 0.55:
        return ["click", *at(), rng.choice(["", "", "shift", "ctrl"])]
    if kind < 0.65 and BOXES:
        return ["click", *rng.choice(BOXES), rng.choice(["", "", "ctrl"])]
    if kind < 0.80:
        return ["key", *rng.choice(KEYS)]
    verbs = sorted(v for v, a in ed.actions.items()
                   if a.get("enabled") and not any(x in v for x in AVOID))
    return ["verb", rng.choice(verbs)]


def act(step: list) -> None:
    verb, *a = step
    if verb == "click":
        ed.click(a[0], a[1], a[2])
    elif verb == "drag":
        ed.drag((a[0], a[1]), (a[2], a[3]), a[4])
    elif verb == "key":
        ed.press_key(a[0], a[1])
    elif verb == "verb":
        try:
            ed.verb(a[0])
        except (ValueError, RuntimeError) as e:
            step.append(f"refused: {e}")


def fail(rule: str, detail: str) -> None:
    failures.append({"rule": rule, "at": len(steps), "detail": detail})
    print(f"seed {SEED} FAIL {rule} at step {len(steps)}: {detail[:400]}", flush=True)


def differences(a: str, b: str) -> str:
    """Where two multitracks part, as paths."""
    found = []
    def walk(x, y, path):
        if len(found) > 6:
            return
        if type(x) is not type(y):
            found.append(f"{path}: {str(x)[:60]} != {str(y)[:60]}")
        elif isinstance(x, dict):
            for k in sorted(set(x) | set(y)):
                if k not in x or k not in y:
                    found.append(f"{path}.{k}: only in {'first' if k in x else 'second'}")
                else:
                    walk(x[k], y[k], f"{path}.{k}")
        elif isinstance(x, list):
            if len(x) != len(y):
                found.append(f"{path}: {len(x)} items != {len(y)}")
            for i, (p, q) in enumerate(zip(x, y)):
                walk(p, q, f"{path}[{i}]")
        elif x != y and not (isinstance(x, float) and abs(x - y) < 1e-9):
            found.append(f"{path}: {x} != {y}")
    walk(json.loads(a), json.loads(b), "")
    return "; ".join(found)


def boxes() -> list:
    """Points inside the boxes on screen, by the color of a box's ground."""
    im = pixels(shot("now"))
    out = []
    for y in range(140, im.shape[0] - 40, 13):
        for x in range(225, im.shape[1] - 10, 23):
            r, g, b = im[y, x]
            if max(r, g, b) - min(r, g, b) > 25 and g < 120:
                out.append([x, y])
    return out


def plain(e, w: int, name: str):
    """The window with nothing held, at the start, whole, its rows as made."""
    if name == "edited":
        try:
            e.verb("stop")
        except (ValueError, RuntimeError):
            pass
    e.click(SIZE[0] - 8, 170)  # a press on the ruler, under the overview, lets a time range go
    for verb in ("unselect", "to_start", "reset_heights", "view_all"):
        try:
            getattr(e, verb)()
        except (ValueError, RuntimeError):
            pass
    time.sleep(0.6)  # what the engine reads for the cursor arrives after it moves
    path = OUT / f"{name}.png"
    host.capture(w, str(path), 20.0)
    return pixels(path)


def compare() -> str:
    """The window against its document: a copy of what it would save, opened in
    a window of its own, must look the same. Answers the copy as a model."""
    import numpy
    global checks
    checks += 1
    before = model()
    # pictured before the save, which has the owner state the window again
    host.capture(window, str(OUT / "drawn.png"), 20.0)  # laid out once drawn
    a = plain(ed, window, "edited")
    saved = FILE.with_name("walk-saved.clmt")
    ed.save(str(saved))
    after = model()
    if after != before and (d := differences(before, after)):
        fail("look", "letting go and saving changed the document: " + d)
    # another name: a file already open is answered with the window it is in
    copy = saved.with_name(f"walk-copy{checks}.clmt")
    shutil.copy(saved, copy)
    second = host.open_app("multitrack", {"path": str(copy)})
    assert second != window
    other = open_app(window=second, host=host)
    host.capture(second, str(OUT / "first.png"), 20.0)  # laid out once drawn
    b = plain(other, second, "reopened")
    if a.shape != b.shape:
        fail("picture", f"sizes {a.shape} {b.shape}")
    else:
        # the cursor is at the start: its column is where the headers end,
        # wherever a drag left that edge
        r, g, blue = a[137:-26].transpose(2, 0, 1)
        left = int(((r > 200) & (g > 110) & (g < 190) & (blue < 130)).sum(axis=0).argmax()) + 1
        d = numpy.abs(a - b).max(axis=2)[95:-26, left:] > 12
        if d.sum() > 30:
            ys, xs = numpy.where(d)
            for n in ("edited", "reopened"):
                shutil.copy(OUT / f"{n}.png", OUT / f"differs-{len(steps):03d}-{n}.png")
            fail("picture", f"{d.sum()} px, x {xs.min()+left}..{xs.max()+left} y {ys.min()+95}..{ys.max()+95}")
    answer = model(other)
    other.close()
    return answer


checks = 0
BOXES = []
steps, failures = [], []
try:
    SIZE = pixels(shot("open")).shape[1::-1]
    first = model()
    began = time.time()
    for n in range(len(replay) if replay else STEPS):
        step = replay[n] if replay else choose()
        steps.append(step)
        act(step)
        if n % 6 == 0:
            BOXES[:] = boxes()
        if n % 8 == 7:
            compare()
            if any(f["rule"] == "picture" for f in failures):
                break
    if not failures:
        compare()
    last = model()
    n = 0
    while ed.can_undo and n < 500:
        ed.undo()
        n += 1
    if n >= 500:
        fail("undo", "never reached the first entry")
    back = model()
    if back != first and (d := differences(first, back)):
        fail("undo", d)
    m = 0
    while ed.can_redo and m < n:  # not past where the walk stood
        ed.redo()
        m += 1
    again = model()
    if again != last and (d := differences(last, again)):
        fail("redo", d)
    reopened = compare()
    if reopened != again and (d := differences(again, reopened)):
        fail("file", d)
except Exception as e:  # noqa: BLE001
    fail("alive", repr(e))
finally:
    try:
        host.stop()
    except Exception:  # noqa: BLE001
        pass
(OUT / "steps.json").write_text(json.dumps(steps))
(OUT / "failures.json").write_text(json.dumps(failures))
if not failures:
    print(f"seed {SEED} ok: {len(steps)} steps, {n} undone", flush=True)
