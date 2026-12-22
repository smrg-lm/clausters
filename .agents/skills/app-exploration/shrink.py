#!/usr/bin/env python3
"""The fewest steps of a walk that still break a rule.

    shrink.py STEPS.json RULE [HOST]

Drops runs of steps, half the walk at first and one by one at the end, and
keeps what still fails RULE when walk.py replays it. Each try is a session of
its own under target/explore/shrink/. Prints the steps left.
"""
import json
import subprocess
import sys
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import hand

#: How many words of a step are its own; what follows is what it answered.
OWN = {"drag": 6, "click": 4, "key": 3, "verb": 2}


def breaks(steps: list) -> bool:
    name = f"shrink/{uuid.uuid4().hex[:8]}"
    folder = hand.WORK / name
    folder.mkdir(parents=True)
    given = folder / "in.json"
    given.write_text(json.dumps([s[:OWN[s[0]]] for s in steps]))
    subprocess.run([sys.executable, str(hand.HERE / "walk.py"), name, "0", "--host", host,
                    "--replay", str(given)], capture_output=True, timeout=90)
    failures = folder / "failures.json"
    return failures.exists() and any(f["rule"] == rule for f in json.loads(failures.read_text()))


if len(sys.argv) < 3:
    sys.exit(__doc__)
steps = json.loads(Path(sys.argv[1]).read_text())
rule = sys.argv[2]
host = sys.argv[3] if len(sys.argv) > 3 else "host"
parts = 2
with ThreadPoolExecutor(3) as pool:
    if not breaks(steps):
        sys.exit(f"the walk does not break '{rule}' when it is replayed")
    while len(steps) > 1:
        size = max(1, len(steps) // parts)
        tries = [steps[:i] + steps[i + size:] for i in range(0, len(steps), size)]
        still = list(pool.map(breaks, tries))
        shorter = next((t for t, broke in zip(tries, still) if broke), None)
        if shorter is not None:
            steps = shorter
            parts = max(2, parts - 1)
            print(len(steps), "steps", flush=True)
        elif size == 1:
            break
        else:
            parts = min(len(steps), parts * 2)
print(json.dumps(steps))
