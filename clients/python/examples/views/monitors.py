#!/usr/bin/env python3
"""Monitors: the levels of a server, its control buses and its nodes.

What a server is doing, in windows that ask it nothing and read its memory:

- meters in decibels, with the peak held, a lamp for what clipped and the peak
  between the samples;
- a control bus as a level and as a trace;
- the tree of its nodes, with their controls.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/views/monitors.py
"""

# %%
import math
import sys
import time

from clausters import AddAction, Bus, Group, Session, Synth, SynthDef
from clausters.defs import control, in_, out, sine
from clausters.defs.ugens import clip_count, out_ctl, true_peak
from clausters.gui import meter, nodetree, scope, view

# %% [markdown]
# ## Levels
# A meter falls slower than the sound does and holds its peak a while. The lamp
# is a count of the samples past full scale, kept on a control bus by a synth after
# the others, and a click on the meter turns it off. The last one reads the peak the
# signal has between its samples, which another synth finds.

# %%
session = Session.live().activate()
session.gui()

freq = control("freq", 440.0)
SynthDef("monitors_tone", out(0, [sine(freq) * control("gain", 0.03),
                                  sine(freq * 1.5) * control("gain", 0.03)])).send()
SynthDef("monitors_overs", out_ctl(control("out", 0.0), clip_count(in_(0))),
         out_ctl(control("out", 0.0) + 1.0, clip_count(in_(1)))).send()
SynthDef("monitors_peaks", out_ctl(control("out", 0.0), true_peak(in_(0))),
         out_ctl(control("out", 0.0) + 1.0, true_peak(in_(1)))).send()
session.server.sync()

tone = Synth("monitors_tone")
overs = Bus.control(2)
peaks = Bus.control(2)
Synth("monitors_overs", {"out": overs.index}, action=AddAction.TAIL)
Synth("monitors_peaks", {"out": peaks.index}, action=AddAction.TAIL)

levels = view(
    meter(0, channels=2, w=120.0, label="as it comes"),
    meter(0, channels=2, bits=24, ruler="right", clip=overs.index, w=120.0, label="of 24 bits"),
    meter(0, channels=2, ruler=False, readout=False, clip=overs.index, w=120.0, label="bare"),
    meter(peaks.index, rate="control", channels=2, scale="db", peak="true", w=120.0,
          label="true peak"),
    title="Levels", w=560, h=420, layout="row").open()
for gain in (0.3, 0.7, 1.2):
    tone.set({"gain": gain})
    time.sleep(0.05)
    tone.set({"gain": 0.03})
    time.sleep(0.5)

# %% [markdown]
# ## A control bus
# It has one value, which a program or a synth writes. At the ``control`` rate the
# meter and the scope take the range it moves in.

# %%
slow = Bus.control()
moving = view(
    meter(slow.index, rate="control", min=-1.0, max=1.0, w=80.0, label="now"),
    scope(slow.index, rate="control", min=-1.0, max=1.0, label="before"),
    title="A control bus", w=560, h=260, layout="row").open()
for step in range(60):
    slow.set(math.sin(step * 0.15))
    time.sleep(0.03)

# %% [markdown]
# ## The node tree
# The groups and synths of the server, in the order they run, with their controls
# as they are set. It follows what any program does to it.

# %%
group = Group()
tree = view(nodetree(group=0, controls=True), title="The node tree", w=420, h=420).open()
SynthDef("monitors_beep", out(0, sine(control("freq", 440.0)) * control("amp", 0.05))).send()
session.server.sync()
first = Synth("monitors_beep", target=group.id, action=AddAction.TAIL)
second = Synth("monitors_beep", {"freq": 660.0}, target=group.id, action=AddAction.TAIL)
time.sleep(0.5)
first.set({"freq": 550.0})
second.free()

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    tree.wait()
    session.close()
else:
    print("up - close the windows, or session.close() to end")
