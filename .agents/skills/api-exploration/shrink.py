#!/usr/bin/env python3
"""The fewest steps of a walk that still break its rule.

    shrink.py SCRIPT NAME [-- FLAGS OF THE WALK]

SCRIPT is the walk (tree_walk.py), NAME the session that failed; the flags of
gui_walk.py begin with what it was doing (-- storm --host NAME). Drops runs of
steps, half at first and one by one at the end, and keeps what still breaks the
same rule when the walk replays it. Prints the steps left.
"""
import json
import os
import shutil
import subprocess
import sys
import uuid
from concurrent.futures import ThreadPoolExecutor

import rig

if len(sys.argv) < 3:
    sys.exit(__doc__)
script, name = sys.argv[1:3]
flags = sys.argv[4:]
second = "0" if not flags or flags[0].startswith("-") else flags.pop(0)
folder = rig.API / name
steps = json.loads((folder / "steps.json").read_text())
failures = json.loads((folder / "failures.json").read_text())
if not failures:
    sys.exit(f"{name} broke no rule")
rule = failures[0]["rule"]


def breaks(some: list) -> bool:
    own = f"shrink-{uuid.uuid4().hex[:8]}"
    made = rig.API / own
    made.mkdir()
    (made / "in.json").write_text(json.dumps(some))
    subprocess.run([sys.executable, str(rig.HERE / script), own, second, "--replay",
                    str(made / "in.json"), *flags], capture_output=True, timeout=120)
    found = made / "failures.json"
    broke = found.exists() and any(f["rule"] == rule for f in json.loads(found.read_text()))
    shutil.rmtree(made)  # made above, by a name of its own
    return broke


parts = 2
with ThreadPoolExecutor(int(os.environ.get("AT_ONCE", 6))) as pool:
    if not breaks(steps):
        sys.exit(f"'{rule}' is not broken when the walk is replayed: a race, or a rule of the walk's own")
    while len(steps) > 1:
        size = max(1, len(steps) // parts)
        tries = [steps[:i] + steps[i + size:] for i in range(0, len(steps), size)]
        shorter = next((t for t, broke in zip(tries, pool.map(breaks, tries)) if broke), None)
        if shorter is not None:
            steps, parts = shorter, max(2, parts - 1)
        elif size == 1:
            break
        else:
            parts = min(len(steps), parts * 2)
print(rule)
for step in steps:
    print("  ", json.dumps(step))
