#!/usr/bin/env python3
"""What a server says of itself: what it holds, how busy it is, and on what.

- `query_defs`, `query_buffers`, `query_ugens`: the defs with their controls,
  the buffers, and every UGen this build has, with its inputs;
- `status`: whether it is keeping up;
- `load`: how much of the time each **role** of the server was busy, since the
  last time this client asked;
- `profile`: what it did inside that, over some seconds: which synths, which
  commands, which jobs.

The node tree is read in ``nodes.py``. It boots its own server and needs an audio
device. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/basics/server_info.py
"""

# %%
import sys
import threading
import time

from clausters import Session
from clausters.defs import Buffer, SynthDef, control, format_load, format_profile, out, sine
from clausters.seq import INF, pbind, pseq, pwhite

# %% [markdown]
# ## A session with something to do
# `workers` are threads that take part in the audio block; each is a role of its
# own in the reading. The phrase has no end, so there is work in every reading.

# %%
session = Session.live(workers=2).activate()
session.clock.set_tempo(2.0)
session.start()
server = session.server
print(server.query_info())

SynthDef("beep", out(0.0, sine(control("freq", 440.0)) * control("amp", 0.1))).send()
table = Buffer.alloc(8192)
PARTIALS = [1.0 / (n + 1) for n in range(8)]

phrase = pbind(degree=pseq([0, 2, 4, 7, 9, 7, 4, 2], repeats=INF), dur=0.125,
               amp=pwhite(0.05, 0.12)).play()

# %% [markdown]
# ## What it holds
# A name it does not have is answered as well, as one that does not exist: a
# wrong name fails no question about the others. A UGen says its inputs with
# their defaults; a variadic one says only the fixed ones, at the front.

# %%
for d in server.query_defs("beep", "never_sent"):
    controls = ", ".join(f"{c.name}={c.default:g} ({c.rate})" for c in d.controls)
    print(f"{d.name}: {controls if d.exists else 'not here'}")

for b in server.query_buffers():
    print(f"buffer {b.bufnum}: {b.frames} frames, {b.channels} channel(s)")

ugens = server.query_ugens()
print(f"{len(ugens)} UGens, among them:")
for u in ugens:
    if u.name in ("Sine", "PlayBuf", "EnvGen", "Out"):
        inputs = ", ".join(f"{i.name}={i.default:g}" for i in u.inputs)
        print(f"  {u.name}({inputs}{', ...' if u.variadic else ''})  {'/'.join(u.rates)}")

# %% [markdown]
# ## How busy it is, and on what
# `load` counts from the last time it was asked **by this client**, so the first
# reading has no share. `audio` is the block; `net` the commands; `nrt` the jobs
# that touch files and fill buffers, which is where the `gen` below shows and
# nowhere else. The workers stay at zero: these voices all write the same
# outputs, so there is nothing to spread.

# %%
server.load()
for second in range(3):
    time.sleep(1.0)
    if second == 1:
        table.gen("sine1", 1, *PARTIALS)
    print(format_load(server.load()), "\n")
print(server.status())

# %% [markdown]
# ## What it did
# `profile` waits for its window, and the server times every synth while it
# lasts. In the report, the notes already freed are under their def, the
# pattern's `/synth_new` under the commands, and the `/buffer_gen` sent halfway
# under the jobs, with how long it waited. It is sent with ``wait=False``: it is
# `profile` that reads the replies meanwhile.

# %%
def profile(seconds: float = 3.0) -> None:
    threading.Timer(seconds / 2, lambda: table.gen("sine1", 1, *PARTIALS, wait=False)).start()
    print(format_profile(server.profile(seconds)))


profile()

# %%
phrase.stop()
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    session.close()
else:
    print("up - profile() to measure again, session.close() to end")
