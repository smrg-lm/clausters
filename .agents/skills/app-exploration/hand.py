#!/usr/bin/env python3
"""A hand on an application, kept open between calls.

    hand.py serve NAME SCENE [HOST]   run in the background (up.sh does)
    hand.py do NAME STEP [STEP ...]   take steps, print a picture per step (do.sh)

A session is a folder of target/explore/, by its NAME: its copy of the
material, its home, its pictures and its journal. SCENE is a function of
scenes.py, HOST a build of the host that setup.sh left in bin/.

Steps (coordinates are pixels of the picture of the window acted on):

    look                        only take the picture
    click X Y [MODS]            MODS: shift, ctrl, alt, joined by +
    double X Y
    context X Y                 the secondary button
    hover X Y
    drag X0 Y0 X1 Y1 [MODS]
    press X Y [MODS] / move X Y [MODS] / release X Y [MODS]   a drag by parts
    path X Y X Y ... [MODS]     one drag through every point, in a line drawn by hand
    play NOTE@AT:LENGTH:VELOCITY ...   a MIDI keyboard, from now: 60@0:0.5 64@0.5:0.4:90 ;
                                cNUMBER=VALUE@AT a controller: c64=127@0 presses the pedal;
                                b=VALUE@AT a bend, from -1 to 1; p=VALUE@AT a pressure, to 127.
                                Each ends in /CHANNEL to be on another than 1, as a
                                keyboard of MPE plays: 60@0:1/2 b=0.1@0.3/2 p=90@0.4/2
                                Comes back at once, while it goes on playing
    key KEY [MODS]              key E ; key z ctrl ; key Delete ; key space
    type TEXT
    wait SECONDS
    window ID                   act on that window from now on
    stop                        end the session

After each step every open window is captured, and the step is written to the
session's journal.jsonl with its pictures.
"""
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
WORK = REPO / "target/explore"


def isolate(work: Path, host: str) -> None:
    """The process on a home, a sound card and binaries of the session's own."""
    home = work / "home"
    home.mkdir(parents=True, exist_ok=True)
    os.environ.update(
        HOME=str(home), XDG_CONFIG_HOME=str(home / ".config"),
        XDG_DATA_HOME=str(home / ".local/share"), XDG_CACHE_HOME=str(home / ".cache"),
        XDG_STATE_HOME=str(home / ".local/state"),
        ALSA_CONFIG_PATH=str(HERE / "null-alsa.conf"),
        CLAUSTERS_GUI_BIN=str(WORK / "bin" / host), RUST_BACKTRACE="1",
        LD_PRELOAD=str(WORK / "pace.so"))
    os.environ.pop("CLAUSTERS_PROJECT", None)
    os.environ.setdefault("CLAUSTERS_FFI_LIB",
                          str(WORK / "build-ffi/debug/libclausters_ffi.so"))
    sys.path.insert(0, str(REPO / "clients/python"))
    sys.path.insert(0, str(HERE))


def free_port() -> int:
    """A port no other session has, its UDP and TCP sides both free."""
    import random
    import socket
    while True:
        port = random.randrange(58000, 60000)
        try:
            for kind in (socket.SOCK_STREAM, socket.SOCK_DGRAM):
                with socket.socket(socket.AF_INET, kind) as s:
                    s.bind(("127.0.0.1", port))
            return port
        except OSError:
            continue


def phrase(words: list) -> bytes:
    """What `play` says, as a MIDI file of a millisecond a tick."""
    events = []
    for word in words:
        word, _, channel = word.partition("/")
        on = int(channel or 1) - 1
        what, _, when = word.partition("@")
        at, length, velocity = ([*when.split(":")] + ["", "", ""])[:3]
        start = round(float(at or 0.0) * 1000)
        name, _, value = what.partition("=")
        if name == "b":
            bend = max(0, min(16383, 8192 + round(float(value) * 8192)))
            events.append((start, bytes([0xE0 | on, bend & 0x7F, bend >> 7])))
        elif name == "p":
            events.append((start, bytes([0xD0 | on, int(value)])))
        elif name.startswith("c"):
            events.append((start, bytes([0xB0 | on, int(name[1:]), int(value)])))
        else:
            events.append((start, bytes([0x90 | on, int(what), int(velocity or 90)])))
            events.append((start + round(float(length or 0.4) * 1000), bytes([0x80 | on, int(what), 0])))

    def ticks(n: int) -> bytes:
        out = [n & 0x7F]
        while n := n >> 7:
            out.insert(0, 0x80 | n & 0x7F)
        return bytes(out)

    track, now = b"\x00\xff\x51\x03" + (500000).to_bytes(3, "big"), 0
    for at, message in sorted(events):
        track += ticks(at - now) + message
        now = at
    track += b"\x00\xff\x2f\x00"
    return (b"MThd" + (6).to_bytes(4, "big") + bytes([0, 0, 0, 1]) + (500).to_bytes(2, "big")
            + b"MTrk" + len(track).to_bytes(4, "big") + track)


def keyboard_port(pid: int) -> str:
    """The MIDI input of this session's host and of no other, as CLIENT:PORT."""
    listed = subprocess.run(["aconnect", "-l"], capture_output=True, text=True,
                            env=OUTSIDE).stdout
    client, mine = "", False
    for line in listed.splitlines():
        if line[:1] not in (" ", "\t"):
            client, mine = line.split(":")[0].split()[-1], f"pid={pid}]" in line
        elif mine and "clausters-gui" in line:
            return f"{client}:{line.split()[0]}"
    raise RuntimeError("no MIDI input is open: nothing in the program is armed or monitored")


#: The environment before a session's own, for the programs of the machine.
OUTSIDE = dict(os.environ)


def warm(files: Path) -> None:
    """Opens the multitrack once and lets it go, so its peaks are on disk."""
    from clausters.gui.host import GuiHost
    host = GuiHost(port=free_port()).boot(extra_args=("--headless", "--no-project"))
    host.open_app("multitrack", {"path": str(files / "multitrack/edit_multitrack.clmt")})
    peaks, end, seen = files / "multitrack/peaks", time.time() + 10, -1
    while time.time() < end:
        time.sleep(0.4)
        now = len(list(peaks.glob("*"))) if peaks.exists() else 0
        if now and now == seen:
            break
        seen = now
    host.stop()


class Hand:
    """The host, the editor and the steps."""

    def __init__(self, work: Path, scene: str, host: str):
        isolate(work, host)
        from clausters.gui.host import GuiHost
        import scenes
        self.work = work
        self.shots = work / "shots"
        self.shots.mkdir(parents=True, exist_ok=True)
        if scene.startswith("multitrack") and scene != "multitrack_new":
            warm(work / "files")
        self.host = GuiHost(port=free_port()).boot(extra_args=("--headless", "--no-project"))
        self.current = scenes.open_scene(scene, self.host, work / "files")
        self.n = 0

    def windows(self) -> list:
        """The applications' windows, and the ones a scene's script opened."""
        import scenes
        return [*self.host.app_windows(), *scenes.OWN]

    def settle(self) -> None:
        self.host.poll(0.05)

    def step(self, words: list) -> None:
        verb, *a = words
        w = self.current
        mods = ""
        host = self.host
        if verb in ("click", "double"):
            mods = a[2] if len(a) > 2 else ""
            for _ in range(2 if verb == "double" else 1):
                host.pointer(w, "press", float(a[0]), float(a[1]), mods)
                host.pointer(w, "release", float(a[0]), float(a[1]), mods)
        elif verb == "context":
            host.pointer(w, "context", float(a[0]), float(a[1]))
        elif verb == "hover":
            host.pointer(w, "move", float(a[0]), float(a[1]))
        elif verb == "drag":
            x0, y0, x1, y1 = map(float, a[:4])
            mods = a[4] if len(a) > 4 else ""
            host.pointer(w, "press", x0, y0, mods)
            for i in range(1, 11):
                t = i / 10
                host.pointer(w, "move", x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, mods)
                time.sleep(0.01)
            host.pointer(w, "release", x1, y1, mods)
        elif verb == "path":
            if len(a) % 2:
                mods = a.pop()
            points = [(float(x), float(y)) for x, y in zip(a[::2], a[1::2])]
            host.pointer(w, "press", *points[0], mods)
            for (x0, y0), (x1, y1) in zip(points, points[1:]):
                for i in range(1, 9):
                    host.pointer(w, "move", x0 + (x1 - x0) * i / 8, y0 + (y1 - y0) * i / 8, mods)
                    time.sleep(0.005)
            host.pointer(w, "release", *points[-1], mods)
        elif verb == "play":
            port = keyboard_port(host._process.proc.pid)
            self.phrases = getattr(self, "phrases", 0) + 1
            file = self.work / f"phrase-{self.phrases}.mid"
            file.write_bytes(phrase(a))
            subprocess.Popen(["aplaymidi", "-p", port, str(file)], env=OUTSIDE,
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        elif verb in ("press", "move", "release"):
            host.pointer(w, verb, float(a[0]), float(a[1]), a[2] if len(a) > 2 else "")
        elif verb == "key":
            host.press_key(w, a[0], a[1] if len(a) > 1 else "")
        elif verb == "type":
            host.type_text(w, " ".join(a))
        elif verb == "wait":
            end = time.time() + float(a[0])
            while time.time() < end:
                host.poll(0.05)
        elif verb == "window":
            self.current = int(a[0])
        elif verb != "look":
            raise ValueError(f"no such step: {verb}")
        self.settle()

    def look(self) -> list:
        self.n += 1
        out = []
        for w in self.windows():
            path = self.shots / f"{self.n:03d}-w{w['window']}.png"
            try:
                self.host.capture(w["window"], str(path), 20.0)
                out.append({"window": w["window"], "app": w["app"], "title": w["title"],
                            "path": str(path)})
            except Exception as e:  # noqa: BLE001 -- the report is the point
                out.append({"window": w["window"], "title": w["title"], "error": repr(e)})
        return out

    def take(self, line: str) -> dict:
        answer = {"step": line}
        try:
            self.step(line.split())
        except Exception as e:  # noqa: BLE001
            answer["error"] = repr(e)
        try:
            answer["pictures"] = self.look()
        except Exception as e:  # noqa: BLE001
            answer["look_error"] = repr(e)
        with open(self.work / "journal.jsonl", "a") as f:
            f.write(json.dumps(answer) + "\n")
        return answer


def serve(work: Path, scene: str, host: str) -> None:
    work.mkdir(parents=True, exist_ok=True)
    # A copy of the material, so no run edits another's.
    if not (work / "files").exists():
        shutil.copytree(WORK / "material", work / "files")
    box = work / "in"
    box.mkdir(exist_ok=True)
    (work / "outbox").mkdir(exist_ok=True)
    hand = Hand(work, scene, host)
    (work / "ready").write_text("ready")
    print("ready", hand.look(), flush=True)
    last = time.time()
    while time.time() - last < 3600:
        asks = sorted(box.glob("*.txt"))
        if not asks:
            hand.host.poll(0.03)
            continue
        last = time.time()
        for ask in asks:
            line = ask.read_text()
            name = ask.stem
            ask.unlink()
            answer = {"stopped": True} if line == "stop" else hand.take(line)
            tmp = work / "outbox" / f"{name}.tmp"
            tmp.write_text(json.dumps(answer))
            tmp.rename(work / "outbox" / f"{name}.json")
            if line == "stop":
                hand.host.stop()
                return
    hand.host.stop()


def do(work: Path, lines: list) -> int:
    if not (work / "ready").exists():
        print("not serving yet")
        return 1
    for line in lines:
        name = f"{time.time_ns()}"
        tmp = work / "in" / f"{name}.tmp"
        tmp.write_text(line)
        tmp.rename(work / "in" / f"{name}.txt")
        reply = work / "outbox" / f"{name}.json"
        end = time.time() + 60
        while not reply.exists():
            if time.time() > end:
                print(f"[{line}] NO ANSWER in 60 s (hung or crashed; see the serve log)")
                return 1
            time.sleep(0.02)
        answer = json.loads(reply.read_text())
        print(f"[{line}]" + (f" ERROR {answer['error']}" if "error" in answer else ""))
        for p in answer.get("pictures", []):
            print("   ", p["window"], p.get("app"), repr(p["title"]), p.get("path") or p["error"])
        if "look_error" in answer:
            print("    LOOK ERROR", answer["look_error"])
    return 0


if __name__ == "__main__":
    if len(sys.argv) < 4 or sys.argv[1] not in ("serve", "do"):
        sys.exit(__doc__)
    mode, name, *more = sys.argv[1:]
    if mode == "serve":
        serve(WORK / name, more[0], more[1] if len(more) > 1 else "host")
    else:
        sys.exit(do(WORK / name, more))
