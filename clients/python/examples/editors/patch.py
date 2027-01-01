#!/usr/bin/env python3
"""The patcher: defs wired by buses, and what is inside a def.

The same widget draws two things:

- **between defs**: each box is a def, each cord a bus, and what is patched by
  hand becomes a `GraphDef`, which is heard;
- **inside a def**: each box is a UGen, each cord a signal, whether the def is a
  graph of UGens or of Faust.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/editors/patch.py
"""

# %%
import sys
import time

from clausters import Group, Session, SynthDef
from clausters.defs import (DefPatch, FaustDef, GraphPatch, control, in_, lag, out, signals,
                            sine)
from clausters.gui import button, panel, patch, scroll, view

session = Session.live().activate()
session.start()
session.gui()

# %% [markdown]
# ## Four defs, each with its buses as controls
# A control named `out` or `in` that carries a bus is a pin of the box. Nothing
# reads bus 64, so a box with no cord is silent. The last one writes the sound
# card itself: only what reaches it is heard.

# %%
NOWHERE = 64

source = SynthDef("patch_source", out(
    control("out", NOWHERE), sine(control("freq", 440.0)) * control("amp", 0.2)))
smooth = SynthDef("patch_smooth", out(
    control("out", NOWHERE), lag(in_(control("in", NOWHERE)), 0.0005) * control("gain", 1.0)))
tremolo = SynthDef("patch_tremolo", out(
    control("out", NOWHERE),
    in_(control("in", NOWHERE)) * (sine(control("rate", 5.0)) * 0.5 + 0.5)))
speaker = SynthDef("patch_speaker", out(0, in_(control("in", NOWHERE)) * control("amp", 0.4)))

# %% [markdown]
# ## The patch, as data
# `GraphPatch` is the boxes and the cords. `compile` decides the order and the
# buses, and refuses a cord that cannot be.

# %%
wiring = GraphPatch()
boxes = []
for sdef in (source, smooth, tremolo, speaker):
    sdef.send()
    boxes.append(wiring.add(sdef))
for one, next_one in zip(boxes, boxes[1:]):
    wiring.connect(one, "out", next_one, "in")
plan = wiring.compile()
print(f"{len(plan['members'])} defs over {len(plan['buses'])} buses")

# %% [markdown]
# ## The patch, by hand
# A cord drawn from an outlet to an inlet arrives as a `wire` event, and is
# connected in `wiring`. Render makes a `GraphDef` of what is there and plays it
# in place of the one before.
#
# In the window: drag a box, drag from a pin to another to connect them, Shift and
# a drag to pan, the wheel to zoom.

# %%
win = view(
    scroll(patch(name="patch", **wiring.to_widget(), label="patch"), name="space"),
    panel(button(name="render", label="Render"), button(name="stop", label="Stop"),
          layout="row", h=48),
    layout="col", title="Defs wired by buses", w=720, h=560,
).open()

playing = None


def wired(tag, *payload):
    if tag == "wire":
        one, outlet, other, inlet = payload[:4]
        wiring.connect(int(one), outlet, int(other), inlet)
        print(f"{one}.{outlet} to {other}.{inlet}")


def render():
    global playing
    stop()
    wiring.to_graphdef("patch_graph").send()
    playing = Group.graph("patch_graph")


def stop():
    global playing
    if playing is not None:
        playing.free()
        playing = None


win["patch"].on_event(wired)
win["render"].on_click(render)
win["stop"].on_click(stop)
render()
time.sleep(1.5)
stop()

# %% [markdown]
# ## Inside a def
# `plot_def` draws a def as what it is made of. The weight of a cord says what it
# carries: a signal at audio rate, one at control rate or a number read once. It
# is a picture, and `DefPatch` is the data under it: the def can be made again
# from it.

# %%
freq = control("freq", 440.0)
detune = control("detune", 1.5, rate="ir")
slow = sine(control("lfo", 5.0)).at_rate("kr") * 0.5 + 0.5
wavering = SynthDef("patch_wavering", out(0, sine(freq * detune) * control("amp", 0.2) * slow))

inside = DefPatch.from_synthdef(wavering)
print(f"{len(inside.boxes)} boxes, {len(inside.cords)} cords; "
      f"the same def back: {inside.to_synthdef('patch_wavering').spec() == wavering.spec()}")
wavering.plot_def(title="Inside a SynthDef")

# %% [markdown]
# ## Inside a def of Faust
# It is drawn the same way, a box for each operation of its tree.

# %%
pitch = signals.hslider("freq", 440.0, 20.0, 2000.0, 0.1)
amp = signals.hslider("gain", 0.2, 0.0, 1.0, 0.01)
fm = FaustDef.from_signals("patch_fm", signals.sin(pitch + signals.sin(pitch * 3.0) * 40.0) * amp)
fm.plot_def(title="Inside a FaustDef")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    win.wait()
    session.close()
else:
    print("up - wire the boxes, render() and stop(); session.close() to end")
