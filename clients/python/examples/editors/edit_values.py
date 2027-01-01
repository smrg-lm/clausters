#!/usr/bin/env python3
"""Editing a value: a curve, an envelope and a node's controls.

`edit` opens whatever it is given in the window that what it holds asks for, and
what is edited is the object itself, which the program goes on reading:

- a break-point curve, drawn over its range;
- an envelope, which is the same curve with a button that plays it;
- a running node, whose controls are drawn as its def says.

A press on a curve makes a point, a drag moves one, Alt and a drag bends a
segment, a right click removes one; Ctrl+Z undoes. Needs a display and a sound
card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/editors/edit_values.py
"""

# %%
import sys
import time

from clausters import Session, Synth, SynthDef, edit
from clausters.defs import Bpf, DoneAction, Env, control, env_gen, out, sine
from clausters.defs.ugens import lpf, pan2, saw
from clausters.gui import ICON, button

session = Session.live().activate()
session.gui()

# %% [markdown]
# ## A curve
# Each point is a time, a value and the shape of the line that leaves it. `min`
# and `max` are the range the window draws, and the curve is read where it always
# was: in `curve`.

# %%
curve = Bpf([(0.0, 200.0, "lin"), (0.5, 4000.0, "exp"), (2.0, 800.0), (3.0, 200.0)])
drawn = edit(curve, title="A cutoff, in hertz", min=20.0, max=5000.0)


def read():
    points = curve.to_points()
    for t, value, shape, bend in (points[i:i + 4] for i in range(0, len(points), 4)):
        print(f"{t:6.3f} s  {value:8.2f}  shape {int(shape)}  bend {bend:+.2f}")


read()

# %% [markdown]
# ## An envelope, heard as it is drawn
# `extra` adds widgets to the window. The button's `verb` is what the editor calls
# when it is pressed: `on_play`, which makes a def of the envelope as it is at that
# moment.
#
# A change made from here is shown with `adopt`.

# %%
env = Env([0.0, 1.0, 0.4, 0.0], [0.05, 0.3, 1.2], ["exp", -4.0, "sin"])


def play():
    sig = sine(440.0) * env_gen(env, done_action=DoneAction.FREE_SELF) * 0.3
    SynthDef("edit_values_voice", out(0, pan2(sig))).send()
    Synth("edit_values_voice")


shaped = edit(env, title="An envelope", min=0.0, max=1.0, start=0.0, end=2.0, extra=[
    button(name="play", verb="play", icon=ICON.play, flat=True, text_size=2.0, tip="Play")])
shaped.on_play = play
play()
time.sleep(1.6)

env.set_points(Env.perc(0.01, 1.2).to_points())
shaped.adopt()
play()
time.sleep(1.3)

# %% [markdown]
# ## A node
# A control says how it is drawn where the def is written: its range, its warp,
# its unit. One with no range gets one from its first value, and one with a step
# of the whole range is a switch. What is set from here is seen there, and
# `get_text` reads a value as the window writes it.

# %%
freq = control("freq", 660.0, min=220.0, max=1760.0, warp="exp", unit="Hz")
rate = control("rate", 5.0, min=0.5, max=12.0, warp="exp", unit="Hz")
depth = control("depth", 6.0, min=0.0, max=40.0, unit="Hz")
vibrato = control("vibrato", 1.0, min=0.0, max=1.0, step=1.0)
pitch = freq + sine(rate) * depth * vibrato
tone = lpf(saw(pitch), pitch * control("bright", 3.0)) * control("amp", 0.06)
SynthDef("edit_values_tone", out(0, pan2(tone))).send()
node = Synth("edit_values_tone")
session.server.sync()

controls = edit(node)
node.set({"freq": 880.0, "depth": 12.0})
print(node.get_text("freq", "depth"))
time.sleep(1.0)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    controls.wait()
    session.close()
else:
    print("up - draw, and read() for the curve; session.close() to end")
