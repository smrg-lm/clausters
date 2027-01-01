#!/usr/bin/env python3
"""Run the Python examples as scripts, with nobody at the machine: the client's
and the server's.

    scripts/run-examples.py                 # every example
    scripts/run-examples.py views/ editors/patch   # those whose path has one of these
    scripts/run-examples.py server/         # the server's own
    scripts/run-examples.py --list          # what would run

Each of the client's is a notebook of ``# %%`` cells and a script too, and this runs
the script: its cells in order, to its last line. It passes when it ends by
itself, with no error raised in any of its threads. Where it holds a window
open, the window is captured into ``clients/python/examples/out/look/`` and the
wait ends (``scripts/look.py --script``, which this runs, one process each).

Nothing is seen or heard: the GUI host draws offscreen, and on Linux the audio
server plays on a card that is not there, kept at the pace of a real one
(``.agents/skills/app-exploration/pace.c``). Every example has a home, a
configuration and ports of its own, so several run at once and none meets a
server that is already up.

It needs the client importable and its binaries fresh
(``scripts/refresh-bin.sh``), or named by ``CLAUSTERS_BIN``,
``CLAUSTERS_GUI_BIN`` and ``CLAUSTERS_FFI_LIB``. An example that needs what the
machine has not got says so in one line and ends well.
"""

import argparse
import concurrent.futures
import os
import re
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = ROOT / "clients" / "python" / "examples"
#: The server's, which are scripts that boot the servers they need.
SERVER = ROOT / "crates" / "clausters-server" / "examples"
WORK = ROOT / "target" / "examples"
CARD = ROOT / ".agents" / "skills" / "app-exploration"
#: An error a thread of the example, the host or the server printed and
#: nothing raised in the script's own, and the client's word at the end that
#: routines were left on a clock nobody started: what they play was not heard.
FAULT = re.compile(r"^(Traceback \(most recent|Exception in thread|thread '.*' panicked"
                   r"|clausters: this program ends with routines queued)", re.M)


def ports(count: int) -> "list[int]":
    """``count`` ports free now, over TCP and UDP both."""
    held, found = [], []
    while len(found) < count:
        tcp, udp = socket.socket(), socket.socket(type=socket.SOCK_DGRAM)
        held += [tcp, udp]
        tcp.bind(("127.0.0.1", 0))
        try:
            udp.bind(tcp.getsockname())
        except OSError:
            continue
        found.append(tcp.getsockname()[1])
    for one in held:
        one.close()
    return found


def silent_card() -> dict:
    """The environment that plays on no card, on Linux with a C compiler."""
    if not sys.platform.startswith("linux") or not shutil.which("cc"):
        return {}
    library = WORK / "pace.so"
    source = CARD / "pace.c"
    if not library.exists() or library.stat().st_mtime < source.stat().st_mtime:
        subprocess.run(["cc", "-shared", "-fPIC", "-O2", "-o", str(library), str(source),
                        "-lasound", "-ldl", "-lm"], check=True)
    return {"LD_PRELOAD": str(library), "ALSA_CONFIG_PATH": str(CARD / "null-alsa.conf")}


def named(example: Path) -> Path:
    """What an example is called here: its folder and its file, the server's
    under `server`."""
    if SERVER in example.parents:
        return Path("server") / example.name
    return example.relative_to(EXAMPLES)


def run(example: Path, card: dict, limit: float) -> "tuple[str, float, str]":
    """How one example ended: ``ok`` or what went wrong, the seconds it took
    and the last of what it printed."""
    name = named(example).with_suffix("")
    home = WORK / str(name).replace(os.sep, "-")
    (home / "config" / "clausters").mkdir(parents=True, exist_ok=True)
    server, front = ports(2)
    # the reader's layer of the configuration, which `look.py`'s own adds to
    (home / "config" / "clausters" / "config.toml").write_text(
        f"[server]\nport = {server}\n" + ('host = "alsa"\noutputs = 2\n' if card else "")
        + f"[client]\nport = {server}\n[gui]\nhost_port = {front}\n")
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("PIPEWIRE_", "PULSE_", "XDG_"))
           and k not in ("CLAUSTERS_ENGINE_SHM", "CLAUSTERS_GUI_HOST")}
    env |= card | {"HOME": str(home), "XDG_CONFIG_HOME": str(home / "config"),
                   "XDG_DATA_HOME": str(home / "data"), "XDG_CACHE_HOME": str(home / "cache"),
                   "XDG_STATE_HOME": str(home / "state"), "XDG_RUNTIME_DIR": str(home),
                   "PYTHONUNBUFFERED": "1", "PYTHONDONTWRITEBYTECODE": "1",
                   "PYTHONPATH": str(ROOT / "clients" / "python")}
    begun = time.monotonic()
    log = home / "log.txt"
    with open(log, "w") as out:
        child = subprocess.Popen(
            [sys.executable, str(example)] if SERVER in example.parents else
            [sys.executable, str(ROOT / "scripts" / "look.py"), "--script", str(example)],
            cwd=home, env=env, stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
            start_new_session=True)
        try:
            code = child.wait(limit)
            ended = "ok" if code == 0 else f"exit {code}"
        except subprocess.TimeoutExpired:
            ended = f"did not end in {limit:.0f} s"
        finally:
            # the server and the host it left, if any: its own group and no other
            try:
                os.killpg(child.pid, 9)
            except ProcessLookupError:
                pass
            child.wait()
    said = log.read_text(errors="replace")
    if ended == "ok" and FAULT.search(said):
        ended = "an error in a thread"
    return ended, time.monotonic() - begun, said


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("names", nargs="*", help="a part of the path of the ones to run")
    parser.add_argument("--jobs", type=int, default=4, help="how many run at once (4)")
    parser.add_argument("--timeout", type=float, default=90.0, help="seconds each may take (90)")
    parser.add_argument("--lines", type=int, default=6,
                        help="how much of what a failing one printed to show (6)")
    parser.add_argument("--list", action="store_true", help="name them and run nothing")
    args = parser.parse_args()
    chosen = [e for e in sorted(EXAMPLES.glob("*/*.py")) + sorted(SERVER.glob("*.py"))
              if not args.names or any(n in str(named(e)) for n in args.names)]
    if not chosen:
        parser.error("no example has that in its path")
    if args.list:
        print("\n".join(str(named(e)) for e in chosen))
        return 0
    WORK.mkdir(parents=True, exist_ok=True)
    card, failed = silent_card(), []
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        runs = {pool.submit(run, e, card, args.timeout): e for e in chosen}
        for done in concurrent.futures.as_completed(runs):
            name = named(runs[done])
            ended, took, said = done.result()
            print(f"{'ok  ' if ended == 'ok' else 'FAIL'} {took:5.1f} s  {name}"
                  + ("" if ended == "ok" else f": {ended}"), flush=True)
            if ended != "ok":
                failed.append(name)
                print("\n".join("      " + line for line in said.splitlines()[-args.lines:]), flush=True)
    print(f"{len(chosen) - len(failed)} of {len(chosen)} ran to their end")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
