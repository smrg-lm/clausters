#!/usr/bin/env python3
"""Recording: takes drawn while they are recorded.

A view of a buffer with ``fills`` draws as far as has been written and no further, so
a take being recorded grows with its sound:

- several at once, over one time axis;
- a part written over by somebody else, and drawn again.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/views/recording.py
"""

# %%
import sys
import time

from clausters import Buffer, Session, Synth, SynthDef
from clausters.defs import control, out, sine
from clausters.defs.ugens import line, record_buf
from clausters.gui import timeruler, view, waveform

# %% [markdown]
# ## As they are written
# A buffer is empty when it is allocated, which is not the same as silent: nothing is
# drawn of it. `record_buf` gives what it records, so the take is heard too. When it is
# done, ``fills`` off draws all there is.

# %%
session = Session.live().activate()
session.gui()

TAKES, SECONDS, RATE = 4, 4.0, 48_000
takes = [Buffer.alloc(int(SECONDS * RATE), 1) for _ in range(TAKES)]
glide = sine(line(control("start", 440.0, "ir"), control("end", 880.0, "ir"), SECONDS))
SynthDef("recording_glide", out(0, record_buf(
    control("buf", 0.0, "ir"), 0.0, glide * line(0.02, 0.2, SECONDS), done_action=2))).send()
session.server.sync()

lanes = view(
    *(waveform(name=f"take{i}", buffer=take.bufnum, sample_rate=RATE, fills=True,
               ruler="off", ruler_y="off", link=1) for i, take in enumerate(takes)),
    timeruler(ruler="time", dir="up", sample_rate=RATE, link=1, h=22.0),
    title="Takes", w=900, h=420, layout="col").open()

for take, end in zip(takes, (330.0, 660.0, 880.0, 1320.0)):
    Synth("recording_glide", {"buf": take.bufnum, "end": end})
time.sleep(SECONDS + 0.3)
for i in range(TAKES):
    lanes[f"take{i}"].set(fills=False)

# %% [markdown]
# ## A part written over
# A buffer is the server's, and any program can write in it. ``touch`` says which part
# changed, and that part alone is read again.

# %%
third = takes[0].frames // 3
takes[0].fill((third, third, 0.0))
takes[0].touch(0, third, third)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    lanes.wait()
    session.close()
else:
    print("up - close the windows, or session.close() to end")
